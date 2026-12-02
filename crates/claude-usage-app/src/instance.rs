//! One window at a time: the first process listens on a Unix socket, and a later one hands it
//! its request (show, or toggle) and exits.

use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::{env, fs};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Msg {
    /// Bring the window to the front.
    Show,
    /// Close the running window.
    Toggle,
}

impl Msg {
    fn as_str(self) -> &'static str {
        match self {
            Msg::Show => "show",
            Msg::Toggle => "toggle",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        match s.trim() {
            "show" => Some(Msg::Show),
            "toggle" => Some(Msg::Toggle),
            _ => None,
        }
    }
}

#[derive(Debug)]
pub enum Claim {
    /// Another instance is running and has the message.
    Sent,
    /// This is the only instance.
    Primary(UnixListener),
}

pub fn socket_path() -> PathBuf {
    match env::var_os("XDG_RUNTIME_DIR") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir).join("claude-usage-app.sock"),
        _ => {
            let user = env::var("USER").unwrap_or_default();
            env::temp_dir().join(format!("claude-usage-app-{user}.sock"))
        }
    }
}

/// Hands `msg` to the running instance, or becomes the running instance.
pub fn claim(path: &Path, msg: Msg) -> io::Result<Claim> {
    match UnixStream::connect(path) {
        Ok(mut s) => {
            writeln!(s, "{}", msg.as_str())?;
            return Ok(Claim::Sent);
        }
        // Nothing there, or a socket file left by an instance that died.
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ) => {}
        Err(e) => return Err(e),
    }
    match fs::remove_file(path) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    Ok(Claim::Primary(UnixListener::bind(path)?))
}

/// Calls `on` with each message other instances send, until the listener fails.
pub fn serve(listener: UnixListener, mut on: impl FnMut(Msg)) {
    for conn in listener.incoming() {
        let Ok(conn) = conn else { continue };
        let mut line = String::new();
        if BufReader::new(conn).read_line(&mut line).is_ok()
            && let Some(msg) = Msg::parse(&line)
        {
            on(msg);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    #[test]
    fn first_is_primary_and_later_ones_hand_over() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.sock");
        let Claim::Primary(listener) = claim(&path, Msg::Show).unwrap() else {
            panic!("first claim should be primary");
        };
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || serve(listener, move |m| tx.send(m).unwrap()));

        assert!(matches!(claim(&path, Msg::Toggle).unwrap(), Claim::Sent));
        assert!(matches!(claim(&path, Msg::Show).unwrap(), Claim::Sent));
        let t = Duration::from_secs(5);
        assert_eq!(rx.recv_timeout(t).unwrap(), Msg::Toggle);
        assert_eq!(rx.recv_timeout(t).unwrap(), Msg::Show);
    }

    #[test]
    fn a_stale_socket_file_is_taken_over() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.sock");
        drop(UnixListener::bind(&path).unwrap());
        assert!(path.exists());
        assert!(matches!(
            claim(&path, Msg::Toggle).unwrap(),
            Claim::Primary(_)
        ));
    }

    #[test]
    fn unknown_lines_are_ignored() {
        assert_eq!(Msg::parse("toggle\n"), Some(Msg::Toggle));
        assert_eq!(Msg::parse("show"), Some(Msg::Show));
        assert_eq!(Msg::parse("quit"), None);
    }
}
