use agent_pi::convert::{entry_rows, slash_commands, tool_use};
use agent_pi::wire::{Entry, EntryKind, Message, Model, State, Stats};
use claude_hub::protocol::{Block, ResultImage, Role, Row, SlashCommand};
use serde_json::{Value, json};

const DOOR: &str = "little-coder";

fn lines(fixture: &str) -> Vec<Value> {
    let path = format!("{}/tests/fixtures/{fixture}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .collect()
}

fn entry(value: Value) -> Entry {
    serde_json::from_value(value).unwrap()
}

fn rows_of(entries: impl IntoIterator<Item = Value>) -> Vec<Row> {
    entries
        .into_iter()
        .flat_map(|e| entry_rows(&entry(e), DOOR))
        .collect()
}

/// The rows of a session file, without its header.
fn file_rows(fixture: &str) -> Vec<Row> {
    rows_of(lines(fixture).into_iter().skip(1))
}

/// The data of each reply to `command` in a recording.
fn replies(fixture: &str, command: &str) -> Vec<Value> {
    lines(fixture)
        .into_iter()
        .filter(|l| l["dir"] == "out" && l["msg"]["command"] == command)
        .map(|mut l| l["msg"]["data"].take())
        .collect()
}

fn row(id: &str, at_ms: u64, role: Role, blocks: Vec<Block>) -> Row {
    Row {
        uuid: id.into(),
        agent_id: None,
        at_ms,
        role,
        door: DOOR.into(),
        is_meta: false,
        name: None,
        blocks,
    }
}

fn text(text: &str) -> Block {
    Block::Text {
        text: text.into(),
        truncated: false,
    }
}

fn thinking() -> Block {
    Block::Thinking { summary: None }
}

fn call(id: &str, name: &str, input: Value) -> Block {
    Block::ToolUse {
        id: id.into(),
        name: name.into(),
        input,
    }
}

fn result(id: &str, output: &str, is_error: bool) -> Block {
    Block::ToolResult {
        tool_use_id: id.into(),
        is_error,
        text: output.into(),
        truncated: false,
        images: Vec::new(),
    }
}

/// The message of an entry `e` with these fields.
fn message(message: Value) -> Vec<Row> {
    rows_of([json!({
        "type": "message",
        "id": "e",
        "parentId": null,
        "timestamp": "1970-01-01T00:00:01.000Z",
        "message": message,
    })])
}

fn only_block(rows: Vec<Row>) -> (Role, Block) {
    assert_eq!(rows.len(), 1, "{rows:?}");
    let mut row = rows.into_iter().next().unwrap();
    assert_eq!(row.blocks.len(), 1);
    (row.role, row.blocks.remove(0))
}

#[test]
fn the_first_prompt_and_the_declined_command() {
    use Role::{Assistant, User};
    let write = "F77kf7GcLDs2phIzPGBTrwLAS02VfDN5";
    let wc = "G4QkAwSwoo61nsTY2Nfcj2tJWvONPd89";
    let touch = "jPBqMpcSK9P5hoBVCOk4TXa9FheQYeC2";
    let expected = vec![
        row(
            "286b917d",
            1797993209817,
            User,
            vec![text(
                "Use the write tool to create notes.txt holding the two lines alpha and beta. \
                 Then run `wc -l notes.txt` with bash. Then answer with just the number.",
            )],
        ),
        row(
            "933b8a68",
            1797993210518,
            Assistant,
            vec![
                thinking(),
                call(
                    write,
                    "Write",
                    json!({"file_path": "/work/notes.txt", "content": "alpha\nbeta\n"}),
                ),
            ],
        ),
        row(
            "cd6b246e",
            1797993210523,
            User,
            vec![result(
                write,
                "Successfully wrote to /work/notes.txt",
                false,
            )],
        ),
        row(
            "6d36623c",
            1797993210858,
            Assistant,
            vec![call(wc, "Bash", json!({"command": "wc -l notes.txt"}))],
        ),
        row(
            "3bbb8075",
            1797993210868,
            User,
            vec![result(wc, "2 notes.txt\n", false)],
        ),
        row("6406915b", 1797993210971, Assistant, vec![text("2")]),
        row(
            "efa974f4",
            1797993210976,
            User,
            vec![text(
                "Run `touch refused.txt` with bash once. If it is refused, just say so.",
            )],
        ),
        row(
            "2af50e4b",
            1797993211325,
            Assistant,
            vec![call(touch, "Bash", json!({"command": "touch refused.txt"}))],
        ),
        row(
            "a92864bc",
            1797993211327,
            User,
            vec![result(touch, "command cancelled by user", true)],
        ),
        row(
            "79f69d3c",
            1797993211819,
            Assistant,
            vec![
                thinking(),
                text(
                    "The command was cancelled by the user rather than refused by the whitelist \
                     — `refused.txt` was not created.",
                ),
            ],
        ),
    ];
    let rows = file_rows("session-main.jsonl");
    assert_eq!(rows[..expected.len()], expected);
}

#[test]
fn interrupts_and_a_compaction_in_full() {
    use Role::{Assistant, User};
    let sleep = "hsmkxFXDINfzlrClUazRzAirvT2zI72k";
    let echo = "fsucUrQmKr4XZ6KeE4t29SCXv4zyQHKA";
    let interrupted = "[Request interrupted by user]";
    let count = lines("session-stop.jsonl")[19]["message"]["content"][1]["text"]
        .as_str()
        .unwrap()
        .to_string();
    let expected = vec![
        row(
            "83ffcbb9",
            1797993348875,
            User,
            vec![text("Run `sleep 30; echo late > late.txt` with bash.")],
        ),
        row(
            "dcceed4f",
            1797993350124,
            Assistant,
            vec![
                thinking(),
                call(
                    sleep,
                    "Bash",
                    json!({"command": "sleep 30; echo late > /work/late.txt", "timeout": 60}),
                ),
            ],
        ),
        row(
            "2206af43",
            1797993351130,
            User,
            vec![result(sleep, "Command aborted", true)],
        ),
        row(
            "9ebdfd93",
            1797993351133,
            User,
            vec![text("Never mind, say hello.")],
        ),
        row("79b5a4be/end", 1797993351133, User, vec![text(interrupted)]),
        row(
            "392f5548",
            1797993351137,
            User,
            vec![text("Run `echo two` with bash.")],
        ),
        row(
            "88cf39a3",
            1797993351763,
            Assistant,
            vec![
                thinking(),
                call(echo, "Bash", json!({"command": "echo two"})),
            ],
        ),
        row(
            "a10baef5",
            1797993356764,
            User,
            vec![result(echo, "Operation aborted", true)],
        ),
        row("50dd23de/end", 1797993356766, User, vec![text(interrupted)]),
        row(
            "69e3afad",
            1797993356767,
            User,
            vec![text("Count from 1 to 200 in words.")],
        ),
        row("f331b0cc", 1797993356943, Assistant, vec![thinking()]),
        row("f331b0cc/end", 1797993356943, User, vec![text(interrupted)]),
        row(
            "084f4296",
            1797993362073,
            User,
            vec![text(
                "This session is being continued from a previous conversation",
            )],
        ),
        row("e6949223", 1797993362077, User, vec![text("Say ok.")]),
        row(
            "a98e047a",
            1797993369788,
            Assistant,
            vec![thinking(), text(&count)],
        ),
    ];
    assert_eq!(file_rows("session-stop.jsonl"), expected);
}

#[test]
fn entries_over_rpc_give_the_files_rows() {
    let last = replies("stop.jsonl", "get_entries").pop().unwrap();
    let entries = last["entries"].as_array().unwrap().clone();
    assert_eq!(rows_of(entries), file_rows("session-stop.jsonl"));
}

#[test]
fn state_stats_and_models_of_the_recordings() {
    let state: State =
        serde_json::from_value(replies("main.jsonl", "get_state").remove(0)).unwrap();
    assert_eq!(state.session_id, "01a2a0bf-1edf-757e-9844-84c7d954d659");
    assert_eq!(state.thinking_level, "low");
    assert_eq!(state.model.unwrap().context_window, Some(131072));

    let stats: Stats =
        serde_json::from_value(replies("main.jsonl", "get_session_stats").remove(0)).unwrap();
    assert_eq!(stats.tokens.total, 21851);
    assert_eq!(stats.context_usage.unwrap().tokens, Some(7324));

    let models = replies("dialogs.jsonl", "get_available_models").remove(0);
    let models: Vec<Model> = serde_json::from_value(models["models"].clone()).unwrap();
    assert_eq!(models.len(), 3);
    assert_eq!(models[1].provider, "ollama");
    assert_eq!(models[1].input, ["text"]);
}

#[test]
fn slash_commands_of_the_recording() {
    let data = replies("dialogs.jsonl", "get_commands").remove(0);
    let commands = slash_commands(&data);
    assert_eq!(commands.len(), data["commands"].as_array().unwrap().len());
    assert_eq!(
        commands[0],
        SlashCommand {
            name: "clear".into(),
            description: "Start a fresh session — clears history and reloads context, like \
                          relaunching"
                .into(),
            source: "extension".into(),
            plugin: None,
            skill: false,
        }
    );
    let skill = commands.iter().find(|c| c.source == "skill").unwrap();
    assert_eq!(skill.name, "skill:reverse-engineer-anything");
    assert!(skill.skill);
}

#[test]
fn tool_names_and_inputs() {
    let cases = [
        (
            "bash",
            json!({"command": "ls"}),
            "Bash",
            json!({"command": "ls"}),
        ),
        (
            "read",
            json!({"path": "/a", "limit": 2, "_rawJson": "{}"}),
            "Read",
            json!({"file_path": "/a", "limit": 2}),
        ),
        (
            "write",
            json!({"path": "/a", "content": "x"}),
            "Write",
            json!({"file_path": "/a", "content": "x"}),
        ),
        (
            "edit",
            json!({"path": "/a", "edits": [
                {"oldText": "one", "newText": "1"},
                {"oldText": "two", "newText": "2"},
            ]}),
            "Edit",
            json!({"file_path": "/a", "old_string": "one\ntwo", "new_string": "1\n2"}),
        ),
        (
            "edit",
            json!({"path": "/a", "oldText": "one", "newText": "1"}),
            "Edit",
            json!({"file_path": "/a", "old_string": "one", "new_string": "1"}),
        ),
        (
            "grep",
            json!({"pattern": "x"}),
            "Grep",
            json!({"pattern": "x"}),
        ),
        (
            "find",
            json!({"pattern": "x"}),
            "Glob",
            json!({"pattern": "x"}),
        ),
        (
            "glob",
            json!({"pattern": "x"}),
            "Glob",
            json!({"pattern": "x"}),
        ),
        ("ls", json!({"path": "/a"}), "LS", json!({"path": "/a"})),
        (
            "websearch",
            json!({"prompt": "rust"}),
            "WebSearch",
            json!({"query": "rust"}),
        ),
        (
            "webfetch",
            json!({"url": "u"}),
            "WebFetch",
            json!({"url": "u"}),
        ),
        (
            "dispatch",
            json!({"task": "t"}),
            "dispatch",
            json!({"task": "t"}),
        ),
        (
            "read",
            json!("not an object"),
            "Read",
            json!("not an object"),
        ),
    ];
    for (name, arguments, known, input) in cases {
        assert_eq!(
            tool_use(name, &arguments),
            (known.to_string(), input),
            "{name}"
        );
    }
}

#[test]
fn images_and_string_content() {
    let image = json!({"type": "image", "data": "aGVsbG8=", "mimeType": "image/png"});
    let (role, block) = only_block(message(json!({
        "role": "user",
        "content": [{"type": "text", "text": "a"}, image, {"type": "text", "text": "b"}],
    })));
    assert_eq!((role, block), (Role::User, text("a\nb\n[Image]")));

    let (_, block) = only_block(message(json!({
        "role": "toolResult",
        "toolCallId": "c",
        "content": [{"type": "text", "text": "seen"}, image],
        "isError": false,
    })));
    assert_eq!(
        block,
        Block::ToolResult {
            tool_use_id: "c".into(),
            is_error: false,
            text: "seen".into(),
            truncated: false,
            images: vec![ResultImage {
                media_type: "image/png".into(),
                bytes: 5,
            }],
        }
    );

    let (_, block) = only_block(message(json!({"role": "user", "content": "plain"})));
    assert_eq!(block, text("plain"));
}

#[test]
fn a_failed_response_leaves_its_calls_unrun() {
    let rows = message(json!({
        "role": "assistant",
        "content": [
            {"type": "text", "text": "  "},
            {"type": "toolCall", "id": "c1", "name": "bash", "arguments": {"command": "a"}},
            {"type": "toolCall", "id": "c2", "name": "ls", "arguments": {}},
        ],
        "stopReason": "error",
        "errorMessage": "boom",
    }));
    assert_eq!(
        rows,
        [
            row(
                "e",
                1000,
                Role::Assistant,
                vec![
                    call("c1", "Bash", json!({"command": "a"})),
                    call("c2", "LS", json!({})),
                ],
            ),
            row(
                "e/unrun",
                1000,
                Role::User,
                vec![result("c1", "Not run", true), result("c2", "Not run", true),],
            ),
            row(
                "e/end",
                1000,
                Role::User,
                vec![text("<local-command-stderr>boom</local-command-stderr>")],
            ),
        ]
    );
}

#[test]
fn a_users_bash_command() {
    let run = |exit_code: Value, output: &str, cancelled: bool| {
        message(json!({
            "role": "bashExecution",
            "command": "make",
            "output": output,
            "exitCode": exit_code,
            "cancelled": cancelled,
        }))
    };
    assert_eq!(
        run(json!(2), "bad", false),
        [
            row(
                "e",
                1000,
                Role::Assistant,
                vec![call("e", "Bash", json!({"command": "make"}))],
            ),
            row(
                "e/result",
                1000,
                Role::User,
                vec![result("e", "Exit code 2\nbad", true)],
            ),
        ]
    );
    assert_eq!(
        run(json!(0), "ok", false)[1].blocks,
        [result("e", "ok", false)]
    );
    assert_eq!(
        run(Value::Null, "", true)[1].blocks,
        [result("e", "", true)]
    );
}

#[test]
fn messages_of_extensions_and_branches() {
    let custom = |display: bool| {
        rows_of([json!({
            "type": "custom_message",
            "id": "e",
            "timestamp": "1970-01-01T00:00:01.000Z",
            "content": "note",
            "display": display,
        })])
    };
    let notice = text("<local-command-stdout>note</local-command-stdout>");
    assert_eq!(only_block(custom(true)), (Role::User, notice.clone()));
    assert!(custom(false).is_empty());

    let shown = message(json!({
        "role": "custom",
        "content": [{"type": "text", "text": "note"}],
        "display": true,
    }));
    assert_eq!(only_block(shown), (Role::User, notice));
    assert!(message(json!({"role": "custom", "content": "x", "display": false})).is_empty());

    let branch = rows_of([json!({
        "type": "branch_summary",
        "id": "e",
        "fromId": "a",
        "summary": "s",
    })]);
    let went_back =
        text("<local-command-stdout>Went back to an earlier message</local-command-stdout>");
    assert_eq!(only_block(branch), (Role::User, went_back));
}

#[test]
fn unknown_roles_types_and_shapes() {
    let (role, block) = only_block(message(json!({"role": "oracle", "content": 3})));
    assert_eq!(
        (role, block),
        (
            Role::Assistant,
            Block::Other {
                kind: "oracle".into()
            }
        )
    );
    assert!(message(json!({"role": "system", "content": ""})).is_empty());

    for value in [
        json!({"type": "hologram", "id": "e"}),
        json!({"type": "message", "id": "e"}),
        json!({"type": "model_change", "id": "e", "provider": 3}),
    ] {
        let entry = entry(value);
        assert!(matches!(entry.kind, EntryKind::Other(_)), "{entry:?}");
        assert!(entry_rows(&entry, DOOR).is_empty());
    }
    assert!(matches!(
        entry(json!({"type": "message", "message": {"role": "oracle"}})).kind,
        EntryKind::Message {
            message: Message::Unknown(_)
        }
    ));
}

#[test]
fn long_texts_and_inputs_are_cut() {
    let long = "é".repeat(9000);
    let (_, block) = only_block(message(json!({"role": "user", "content": long})));
    assert_eq!(
        block,
        Block::Text {
            text: "é".repeat(8000),
            truncated: true,
        }
    );

    // A surrogate pair isn't split.
    let pairs = "😀".repeat(1001);
    let rows = message(json!({
        "role": "assistant",
        "content": [{"type": "toolCall", "id": "c", "name": "bash",
                     "arguments": {"command": pairs}}],
    }));
    assert_eq!(
        only_block(rows).1,
        call("c", "Bash", json!({"command": "😀".repeat(1000)}))
    );
}
