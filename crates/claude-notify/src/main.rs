use std::io::Read;
use std::path::PathBuf;

use anyhow::Context;
use clap::{Parser, Subcommand};
use serde::Serialize;

use claude_notify::config::{self, Config};
use claude_notify::hook::{self, Outcome};
use claude_notify::install;
use claude_notify::mcp::{self, Notifier};
use claude_notify::ntfy::{self, Message, Published};
use claude_notify::origin::Origin;
use claude_notify::process;
use claude_notify::reachability::{self, Reachability};
use claude_notify::wait::{self, Waited};
use jiff::Timestamp;

#[derive(Parser)]
#[command(
    about = "Sends notifications to the phone through ntfy",
    after_help = "Config: $XDG_CONFIG_HOME/claude-notify/config.toml, with `server` (the ntfy base \
                  URL), `topic` (default \"claude\"), `token_file` (optional, a file holding the \
                  access token), `phone` (optional, the phone's Tailscale host name), \
                  `reply_token_file` (needed by `ask`: a token that can only publish to the reply \
                  topics, carried by the question's buttons), `reply_topic_prefix` (default \
                  \"claude-reply-\"), `long_turn_secs` (default 120: shorter turns don't send \
                  \"turn finished\"), `app_links` (default true: tapping a notification about a \
                  session opens it in the phone app) and `[hooks]` with `notification` and `stop` (both default \
                  false; `notification` also needs a Notification hook added by hand).\n\nState (questions, turn starts): $XDG_STATE_HOME/claude-notify."
)]
struct Cli {
    /// Config file [default: $XDG_CONFIG_HOME/claude-notify/config.toml].
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Publish a message, then print whether the phone is reachable.
    Send {
        #[arg(long)]
        title: Option<String>,
        /// 1 (min) to 5 (max).
        #[arg(long, value_parser = clap::value_parser!(u8).range(1..=5))]
        priority: Option<u8>,
        /// An ntfy tag or emoji short code; repeat for more.
        #[arg(long = "tag")]
        tags: Vec<String>,
        /// URL to open when the notification is tapped.
        #[arg(long)]
        click: Option<String>,
        #[arg(long)]
        json: bool,
        body: String,
    },
    /// Print whether the phone is reachable over Tailscale.
    Reachable {
        #[arg(long)]
        json: bool,
    },
    /// Run as a Claude Code hook: reads the hook's JSON on stdin, prints only JSON for Claude
    /// Code (answers from the phone, or a reason to keep the turn going), exits 0 except with
    /// `--wait`.
    Hook {
        /// Where turn starts and questions are kept [default: $XDG_STATE_HOME/claude-notify].
        #[arg(long)]
        state_dir: Option<PathBuf>,
        /// As a Stop hook with `asyncRewake`: wait for the session's open questions, and exit 2
        /// with the first answers or timeouts on stderr, which wakes the session. Exits 0 when
        /// there is nothing to pass on.
        #[arg(long)]
        wait: bool,
    },
    /// Serve `notify`, `reachable`, `ask` and `answer` over MCP on stdio.
    Mcp {
        /// Where questions are kept [default: $XDG_STATE_HOME/claude-notify].
        #[arg(long)]
        state_dir: Option<PathBuf>,
    },
    /// Add the hooks (PostToolUse, UserPromptSubmit, Stop, and the waiting Stop
    /// hook) to Claude Code's settings, keeping everything else there, and register the MCP
    /// server for the user.
    Install(InstallArgs),
    /// Remove what `install` added.
    Uninstall(InstallArgs),
}

#[derive(clap::Args)]
struct InstallArgs {
    /// Claude Code's settings file [default: $CLAUDE_CONFIG_DIR/settings.json, or
    /// ~/.claude/settings.json].
    #[arg(long)]
    settings: Option<PathBuf>,
    /// Print the `claude mcp` command instead of running it.
    #[arg(long)]
    no_mcp: bool,
    /// Print what would change and write nothing.
    #[arg(long)]
    dry_run: bool,
}

/// Claude Code sets this for the MCP servers it starts; hooks get the same id in their input
/// until `/clear` gives the session a new one, which the server never sees.
const SESSION_ENV: &str = "CLAUDE_CODE_SESSION_ID";

#[derive(Serialize)]
struct ReachableOutput<'a> {
    phone: Option<&'a str>,
    reachability: &'a Reachability,
}

#[derive(Serialize)]
struct SendOutput<'a> {
    published: &'a Published,
    phone: Option<&'a str>,
    reachability: &'a Reachability,
}

fn config_path(given: Option<PathBuf>) -> anyhow::Result<PathBuf> {
    match given {
        Some(p) => Ok(p),
        None => {
            config::default_path().context("neither XDG_CONFIG_HOME nor HOME is set; pass --config")
        }
    }
}

fn hook_env(state_dir: Option<PathBuf>) -> anyhow::Result<(String, hook::Env)> {
    let mut input = String::new();
    std::io::stdin()
        .read_to_string(&mut input)
        .context("reading stdin")?;
    let state_dir = match state_dir {
        Some(d) => d,
        None => hook::default_state_dir()
            .context("neither XDG_STATE_HOME nor HOME is set; pass --state-dir")?,
    };
    Ok((input, hook::Env::new(state_dir)))
}

/// Exit code 2 is only for answers: Claude Code shows the stderr of an `asyncRewake` hook that
/// exits 2 to Claude as a message, so errors and skips go out with 0.
fn hook_wait(state_dir: Option<PathBuf>) -> i32 {
    let result = hook_env(state_dir)
        .and_then(|(input, ctx)| wait::wait(&input, &ctx, Timestamp::now, &wait::Options::new()));
    match result {
        Ok(Waited::Settled(text)) => {
            eprintln!("{text}");
            2
        }
        Ok(Waited::Done(why)) => {
            eprintln!("claude-notify hook --wait: {why}");
            0
        }
        Err(e) => {
            eprintln!("claude-notify hook --wait: {e:#}");
            0
        }
    }
}

/// A hook must never break the session, so every failure ends here as a line on stderr.
fn hook(config: Option<PathBuf>, state_dir: Option<PathBuf>) {
    let result = hook_env(state_dir)
        .and_then(|(input, ctx)| hook::run(&input, &ctx, || Config::load(&config_path(config)?)));
    match result {
        Ok(Outcome::Ignored(why)) => eprintln!("claude-notify hook: skipped: {why}"),
        Ok(outcome) => {
            if let Some(out) = outcome.output() {
                println!("{out}");
            }
        }
        Err(e) => eprintln!("claude-notify hook: {e:#}"),
    }
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Cmd::Hook {
            state_dir,
            wait: true,
        } => std::process::exit(hook_wait(state_dir)),
        Cmd::Hook {
            state_dir,
            wait: false,
        } => {
            hook(cli.config, state_dir);
            return Ok(());
        }
        Cmd::Mcp { state_dir } => {
            let cwd = std::env::current_dir().context("reading the working directory")?;
            let mut notifier = Notifier::new(config_path(cli.config)?, Origin::here(&cwd))
                .with_session(
                    std::env::var(SESSION_ENV)
                        .ok()
                        .filter(|s| !s.trim().is_empty()),
                )
                .with_process(process::key(std::os::unix::process::parent_id()));
            if let Some(dir) = state_dir.or_else(hook::default_state_dir) {
                notifier = notifier.with_state_dir(dir);
            }
            return mcp::serve(notifier);
        }
        Cmd::Install(args) => return install(&args, cli.config),
        Cmd::Uninstall(args) => return uninstall(&args),
        _ => {}
    }
    let config = Config::load(&config_path(cli.config)?)?;
    let phone = config.phone.as_deref();

    match cli.command {
        Cmd::Send {
            title,
            priority,
            tags,
            click,
            json,
            body,
        } => {
            let message = Message {
                title,
                body,
                priority,
                tags,
                click,
                actions: Vec::new(),
            };
            let published = ntfy::publish(
                &config.server,
                &config.topic,
                config.token.as_ref(),
                &message,
            )?;
            let reachability = reachability::check(phone);
            if json {
                let out = SendOutput {
                    published: &published,
                    phone,
                    reachability: &reachability,
                };
                println!("{}", serde_json::to_string_pretty(&out)?);
            } else {
                println!("sent {} to {}", published.id, published.topic);
                print_reachability(phone, &reachability);
            }
        }
        Cmd::Reachable { json } => {
            let reachability = reachability::check(phone);
            if json {
                let out = ReachableOutput {
                    phone,
                    reachability: &reachability,
                };
                println!("{}", serde_json::to_string_pretty(&out)?);
            } else {
                print_reachability(phone, &reachability);
            }
        }
        Cmd::Hook { .. } | Cmd::Mcp { .. } | Cmd::Install(_) | Cmd::Uninstall(_) => {
            unreachable!("handled above")
        }
    }
    Ok(())
}

fn print_reachability(phone: Option<&str>, reachability: &Reachability) {
    match phone {
        Some(name) => println!("phone {name}: {reachability}"),
        None => println!("phone: {reachability}"),
    }
}

fn settings_path(args: &InstallArgs) -> anyhow::Result<PathBuf> {
    match &args.settings {
        Some(p) => Ok(p.clone()),
        None => install::default_settings_path()
            .context("neither CLAUDE_CONFIG_DIR nor HOME is set; pass --settings"),
    }
}

fn print_edit<E: std::fmt::Display>(
    edited: &install::Edited<E>,
    dry_run: bool,
    verb: (&str, &str),
    none: &str,
) {
    let path = edited.path.display();
    if edited.events.is_empty() {
        println!("{path}: {none}");
        return;
    }
    let verb = if dry_run { verb.0 } else { verb.1 };
    for entry in &edited.events {
        println!("{path}: {verb} {entry}");
    }
    if let Some(backup) = &edited.backup {
        println!("{path}: backup at {}", backup.display());
    } else if edited.created && !dry_run {
        println!("{path}: created");
    }
}

fn install(args: &InstallArgs, config: Option<PathBuf>) -> anyhow::Result<()> {
    let edited = install::edit_settings(&settings_path(args)?, args.dry_run, install::add_hooks)?;
    print_edit(
        &edited,
        args.dry_run,
        ("would add", "added"),
        "the hooks are already there",
    );

    let add = install::shown(&install::MCP_ADD);
    if args.dry_run {
        println!(
            "would run, unless `claude mcp get {}` finds it: {add}",
            install::MCP_NAME
        );
    } else if args.no_mcp {
        println!("to register the MCP server, run: {add}");
    } else if install::mcp_registered()? {
        println!("MCP server {} is already registered", install::MCP_NAME);
    } else {
        install::run_claude(&install::MCP_ADD)?;
        println!("ran: {add}");
    }

    if let Ok(path) = config_path(config)
        && !path.exists()
    {
        println!(
            "note: no config at {}; see `claude-notify --help`",
            path.display()
        );
    }
    Ok(())
}

fn uninstall(args: &InstallArgs) -> anyhow::Result<()> {
    let edited =
        install::edit_settings(&settings_path(args)?, args.dry_run, install::remove_hooks)?;
    print_edit(
        &edited,
        args.dry_run,
        ("would remove", "removed"),
        "no claude-notify hooks there",
    );

    let remove = install::shown(&install::MCP_REMOVE);
    if args.dry_run {
        println!(
            "would run, if `claude mcp get {}` finds it: {remove}",
            install::MCP_NAME
        );
    } else if args.no_mcp {
        println!("to unregister the MCP server, run: {remove}");
    } else if install::mcp_registered()? {
        install::run_claude(&install::MCP_REMOVE)?;
        println!("ran: {remove}");
    } else {
        println!("MCP server {} is not registered", install::MCP_NAME);
    }
    Ok(())
}
