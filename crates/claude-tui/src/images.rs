//! Images in the TUI: whether the terminal can draw them inline, what to ask the hub for, decoding
//! what comes back, the chip shown instead, opening an image in the desktop viewer, and turning a
//! file or the clipboard into an attachment. The parts that touch the system are `open` and
//! `clipboard_image`; the rest is pure.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use claude_hub::protocol::{PromptImage, ServerMsg, ToolImageRef};
use claude_transcript::starts::Want;
use sha2::{Digest, Sha256};
use tuidom::image::ImageData;
use tuidom::spans::{Span, SpanStyle};
use tuidom::style::Color;
use tuidom::terminal::TerminalInfo;

use crate::render::Line;
use crate::requests::Reply;

/// Rows an inline image is given.
pub const IMAGE_ROWS: usize = 12;
/// Images in one prompt, as the hub allows.
pub const MAX_IMAGES: usize = 4;
/// One image, as the hub allows.
pub const MAX_BYTES: usize = 5 * 1024 * 1024;

/// How images are shown.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Mode {
    Inline,
    #[default]
    Chip,
}

/// `Inline` when tuidom's `ImageProtocol::Auto` would pick a real graphics protocol for `info`
/// (it falls back to half-blocks otherwise, which is not worth 12 rows). `setting` is
/// `CLAUDE_TUI_IMAGES`: `chip` or `inline` forces the mode.
pub fn mode_for(info: Option<&TerminalInfo>, setting: Option<&str>) -> Mode {
    match setting {
        Some("chip") => return Mode::Chip,
        Some("inline") => return Mode::Inline,
        _ => {}
    }
    match info {
        Some(i)
            if i.graphics.placeholders
                || (i.graphics.iterm2 && i.multiplexer.is_none())
                || i.graphics.sixel =>
        {
            Mode::Inline
        }
        _ => Mode::Chip,
    }
}

/// Where an image of a transcript item comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageSource {
    Prompt { path: String },
    Tool { index: u32 },
}

pub fn want(source: &ImageSource, session_id: &str, agent_id: Option<&str>, item_id: &str) -> Want {
    match source {
        ImageSource::Prompt { path } => Want::Image { path: path.clone() },
        ImageSource::Tool { index } => Want::ToolImage(ToolImageRef {
            session_id: session_id.to_string(),
            agent_id: agent_id.map(str::to_string),
            tool_use_id: item_id.to_string(),
            index: *index,
        }),
    }
}

/// The media type of PNG, JPEG, GIF and WebP data, from its first bytes.
pub fn sniff(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

fn extension(media_type: &str) -> &'static str {
    match media_type {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        _ => "img",
    }
}

fn format_name(media_type: &str) -> String {
    match media_type {
        "image/png" => "PNG".into(),
        "image/jpeg" => "JPEG".into(),
        "image/gif" => "GIF".into(),
        "image/webp" => "WEBP".into(),
        other => other.rsplit('/').next().unwrap_or(other).to_uppercase(),
    }
}

/// `512 B`, `240 KB`, `1.5 MB`.
pub fn human_size(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{} KB", bytes.div_ceil(1024))
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

/// The path in a transcript line `[Image: <path>]`.
pub fn marker_path(line: &str) -> Option<&str> {
    let inner = line.trim().strip_prefix("[Image:")?.strip_suffix(']')?;
    let path = inner.trim();
    (!path.is_empty()).then_some(path)
}

fn hex_byte(hi: u8, lo: u8) -> Option<u8> {
    let digit = |c: u8| (c as char).to_digit(16);
    Some((digit(hi)? * 16 + digit(lo)?) as u8)
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Some(v) = hex_byte(b[i + 1], b[i + 2])
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The file a typed line names: absolute, `~/…`, `file://…`, in single quotes, or with
/// backslash-escaped spaces, as terminals write a dropped file. None unless it is an existing
/// file with an image extension.
fn image_file(line: &str, home: Option<&Path>) -> Option<PathBuf> {
    let mut s = line.trim();
    if let Some(inner) = s.strip_prefix('\'').and_then(|r| r.strip_suffix('\'')) {
        s = inner.trim();
    }
    let path: PathBuf = if let Some(rest) = s.strip_prefix("file://") {
        PathBuf::from(percent_decode(rest))
    } else if let Some(rest) = s.strip_prefix("~/") {
        home?.join(rest.replace("\\ ", " "))
    } else {
        PathBuf::from(s.replace("\\ ", " "))
    };
    if !path.is_absolute() {
        return None;
    }
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp") {
        return None;
    }
    path.is_file().then_some(path)
}

/// `text` without the lines that are paths to image files, and those paths in order. A path
/// that names no existing file stays in the text.
pub fn prompt_image_paths(text: &str) -> (String, Vec<PathBuf>) {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    prompt_image_paths_in(text, home.as_deref())
}

fn prompt_image_paths_in(text: &str, home: Option<&Path>) -> (String, Vec<PathBuf>) {
    let mut rest = Vec::new();
    let mut paths = Vec::new();
    for line in text.split('\n') {
        match image_file(line, home) {
            Some(p) => paths.push(p),
            None => rest.push(line),
        }
    }
    if paths.is_empty() {
        return (text.to_string(), paths);
    }
    (rest.join("\n"), paths)
}

/// An attachment from the bytes of an image, or the reason it is refused.
pub fn attachment(bytes: &[u8]) -> Result<PromptImage, String> {
    if bytes.len() > MAX_BYTES {
        return Err("too big".into());
    }
    let media_type = sniff(bytes).ok_or("not an image")?;
    Ok(PromptImage {
        media_type: media_type.into(),
        data: Some(STANDARD.encode(bytes)),
        path: None,
    })
}

/// An image the hub answered, decoded.
#[derive(Clone)]
pub struct Decoded {
    pub media_type: String,
    pub bytes: Arc<Vec<u8>>,
    pub width: u32,
    pub height: u32,
    pub data: Arc<ImageData>,
}

/// How far an image has got.
#[derive(Clone, Default)]
pub enum State {
    #[default]
    Loading,
    /// The hub's `reason`, `no_answer`, `disconnected` or `can't decode`.
    Failed(String),
    Ready(Decoded),
    /// The hub can't serve images: the chip shows its label alone.
    Unavailable,
}

/// Two ready states are equal when they hold the same decoded image.
impl PartialEq for State {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (State::Loading, State::Loading) | (State::Unavailable, State::Unavailable) => true,
            (State::Failed(a), State::Failed(b)) => a == b,
            (State::Ready(a), State::Ready(b)) => Arc::ptr_eq(&a.data, &b.data),
            _ => false,
        }
    }
}

fn dim() -> SpanStyle {
    SpanStyle::default().color(Color::var("--muted-foreground"))
}

/// The one row an image takes as a chip.
pub fn chip_line(label: &str, state: &State) -> Line {
    let detail = match state {
        State::Unavailable => None,
        State::Loading => Some("loading".to_string()),
        State::Failed(reason) => Some(reason.clone()),
        State::Ready(d) => Some(format!(
            "{} {}×{} · {}",
            format_name(&d.media_type),
            d.width,
            d.height,
            human_size(d.bytes.len())
        )),
    };
    let mut text = format!("▣ {label}");
    if let Some(d) = detail {
        text.push_str(" · ");
        text.push_str(&d);
    }
    vec![Span::new(text, dim())]
}

/// A chip for an attachment not sent yet: `▣ shot.png · PNG 240 KB`, or `▣ x.png · too big`.
pub fn attachment_chip(label: &str, bytes: &[u8], refused: Option<&str>) -> Line {
    chip_text(label, sniff(bytes), bytes.len(), refused)
}

/// [`attachment_chip`] from what is known of the image without its bytes.
pub fn chip_text(label: &str, media: Option<&str>, len: usize, refused: Option<&str>) -> Line {
    let text = match refused {
        Some(why) => format!("▣ {label} · {why}"),
        None => format!(
            "▣ {label} · {} {}",
            media.map(format_name).unwrap_or_default(),
            human_size(len)
        ),
    };
    vec![Span::new(text, dim())]
}

/// The media type from the first bytes of a file, and its size.
pub fn file_head(path: &Path) -> std::io::Result<(Option<&'static str>, usize)> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let len = file.metadata()?.len() as usize;
    let mut head = [0u8; 12];
    let n = file.read(&mut head)?;
    Ok((sniff(&head[..n]), len))
}

/// Decoded images, kept so a render returns the same `Arc` as the one before. `key` names the
/// (hub, want) pair.
#[derive(Default)]
pub struct Cache {
    map: HashMap<String, State>,
}

impl Cache {
    pub fn state(&mut self, key: &str, reply: Option<&Reply>) -> State {
        if let Some(s @ (State::Ready(_) | State::Failed(_))) = self.map.get(key)
            && matches!(reply, Some(Reply::Answered(_)))
        {
            return s.clone();
        }
        let state = match reply {
            None | Some(Reply::Waiting) => return State::Loading,
            Some(Reply::Failed(why)) => return State::Failed(why.clone()),
            Some(Reply::Answered(msg)) => decode_reply(msg),
        };
        self.map.insert(key.to_string(), state.clone());
        state
    }
}

fn decode_reply(msg: &ServerMsg) -> State {
    let ServerMsg::Image(d) = msg else {
        return State::Failed("no_answer".into());
    };
    if let Some(reason) = &d.reason {
        return State::Failed(reason.clone());
    }
    let cant = || State::Failed("can't decode".into());
    let Some(Ok(bytes)) = d.data.as_deref().map(|s| STANDARD.decode(s)) else {
        return cant();
    };
    let Some(media_type) = d
        .media_type
        .as_deref()
        .or_else(|| sniff(&bytes))
        .map(str::to_string)
    else {
        return cant();
    };
    match ImageData::from_bytes(&bytes) {
        Ok(data) => State::Ready(Decoded {
            media_type,
            width: data.width(),
            height: data.height(),
            bytes: Arc::new(bytes),
            data: Arc::new(data),
        }),
        Err(_) => cant(),
    }
}

fn open_dir() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("claude-tui-images")
}

/// Writes the image under a name from a hash of its bytes and opens it in the viewer.
pub fn open(bytes: &[u8], media_type: &str) -> Result<(), String> {
    let dir = open_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let hash: String = Sha256::digest(bytes)
        .iter()
        .take(8)
        .map(|b| format!("{b:02x}"))
        .collect();
    let path = dir.join(format!("{hash}.{}", extension(media_type)));
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    crate::queue_ui::open_url(&path.to_string_lossy())
}

/// The clipboard's image: the command in `CLAUDE_TUI_CLIPBOARD_IMAGE` if set, else `wl-paste`
/// under Wayland, else `xclip`.
pub fn clipboard_image() -> Result<Vec<u8>, String> {
    let mut cmd = if let Ok(script) = std::env::var("CLAUDE_TUI_CLIPBOARD_IMAGE") {
        let mut c = Command::new("sh");
        c.arg("-c").arg(script);
        c
    } else if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        let mut c = Command::new("wl-paste");
        c.args(["--no-newline", "--type", "image/png"]);
        c
    } else {
        let mut c = Command::new("xclip");
        c.args(["-selection", "clipboard", "-t", "image/png", "-o"]);
        c
    };
    let mut child = cmd
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut stdout = child.stdout.take().ok_or("no output")?;
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut stdout, &mut bytes).map(|_| bytes)
    });
    let deadline = std::time::Instant::now() + CLIPBOARD_WAIT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("the clipboard didn't answer".into());
            }
            Err(e) => return Err(e.to_string()),
        }
    };
    let bytes = reader
        .join()
        .map_err(|_| "no output".to_string())?
        .map_err(|e| e.to_string())?;
    if !status.success() || bytes.is_empty() {
        return Err("no image on the clipboard".into());
    }
    Ok(bytes)
}

/// How long the clipboard command may take.
const CLIPBOARD_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

/// Whether the first line of `text` is the path of an existing image file.
pub fn first_line_is_image_path(text: &str) -> bool {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    text.lines()
        .next()
        .is_some_and(|line| image_file(line, home.as_deref()).is_some())
}

/// A command's text without its `[Image:]` lines, then ` · N image(s)` when it had any.
pub fn command_text(text: &str) -> String {
    let mut n = 0;
    let kept: Vec<&str> = text
        .split('\n')
        .filter(|l| {
            let marker = marker_path(l).is_some();
            n += usize::from(marker);
            !marker
        })
        .collect();
    let kept = kept.join("\n");
    let kept = kept.trim_end();
    match n {
        0 => text.to_string(),
        1 if kept.is_empty() => "1 image".to_string(),
        n if kept.is_empty() => format!("{n} images"),
        1 => format!("{kept} · 1 image"),
        n => format!("{kept} · {n} images"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use claude_hub::protocol::ImageData as Wire;
    use tuidom::terminal::Graphics;

    const PNG: &[u8] = &[
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f,
        0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8,
        0xcf, 0xc0, 0xf0, 0x1f, 0x00, 0x05, 0x00, 0x01, 0xff, 0x89, 0x99, 0x3d, 0x1d, 0x00, 0x00,
        0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];

    fn info(g: Graphics, tmux: bool) -> TerminalInfo {
        let mut i = TerminalInfo::default();
        i.graphics = g;
        if tmux {
            let mut mux =
                tuidom::terminal::Multiplexer::new(tuidom::terminal::MultiplexerKind::Tmux);
            mux.passthrough = true;
            i.multiplexer = Some(mux);
        }
        i
    }

    fn text(line: &Line) -> String {
        line.iter().map(|s| s.text.as_str()).collect()
    }

    #[test]
    fn mode_follows_the_auto_rule() {
        let sixel = {
            let mut g = Graphics::default();
            g.sixel = true;
            g
        };
        let iterm = {
            let mut g = Graphics::default();
            g.iterm2 = true;
            g
        };
        let placeholders = {
            let mut g = Graphics::default();
            g.placeholders = true;
            g.kitty = true;
            g
        };
        assert_eq!(mode_for(None, None), Mode::Chip);
        assert_eq!(
            mode_for(Some(&info(Graphics::default(), false)), None),
            Mode::Chip
        );
        assert_eq!(mode_for(Some(&info(sixel, true)), None), Mode::Inline);
        assert_eq!(mode_for(Some(&info(iterm, false)), None), Mode::Inline);
        assert_eq!(mode_for(Some(&info(iterm, true)), None), Mode::Chip);
        assert_eq!(
            mode_for(Some(&info(placeholders, true)), None),
            Mode::Inline
        );
    }

    #[test]
    fn setting_forces_the_mode() {
        let sixel = info(
            {
                let mut g = Graphics::default();
                g.sixel = true;
                g
            },
            false,
        );
        assert_eq!(mode_for(Some(&sixel), Some("chip")), Mode::Chip);
        assert_eq!(mode_for(None, Some("inline")), Mode::Inline);
        assert_eq!(mode_for(Some(&sixel), Some("other")), Mode::Inline);
    }

    #[test]
    fn wants_by_source() {
        let p = ImageSource::Prompt {
            path: "/a.png".into(),
        };
        assert_eq!(
            want(&p, "s", None, "i"),
            Want::Image {
                path: "/a.png".into()
            }
        );
        let t = ImageSource::Tool { index: 2 };
        assert_eq!(
            want(&t, "s", Some("ag"), "tu"),
            Want::ToolImage(ToolImageRef {
                session_id: "s".into(),
                agent_id: Some("ag".into()),
                tool_use_id: "tu".into(),
                index: 2
            })
        );
    }

    #[test]
    fn sniffs_the_four_types() {
        assert_eq!(sniff(PNG), Some("image/png"));
        assert_eq!(sniff(&[0xff, 0xd8, 0xff, 0xe0]), Some("image/jpeg"));
        assert_eq!(sniff(b"GIF89a.."), Some("image/gif"));
        assert_eq!(sniff(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
        assert_eq!(sniff(b"hello"), None);
        assert_eq!(sniff(b""), None);
    }

    #[test]
    fn sizes() {
        assert_eq!(human_size(512), "512 B");
        assert_eq!(human_size(240 * 1024), "240 KB");
        assert_eq!(human_size(1536 * 1024), "1.5 MB");
    }

    #[test]
    fn percent_decoding_survives_multibyte_text() {
        assert_eq!(percent_decode("/tmp/%é.png"), "/tmp/%é.png");
        assert_eq!(percent_decode("/a%2"), "/a%2");
        assert_eq!(percent_decode("/a%20b%C3%A9"), "/a bé");
        assert_eq!(prompt_image_paths_in("file:///tmp/%é.png", None).1.len(), 0);
    }

    #[test]
    fn command_text_counts_its_image_lines() {
        assert_eq!(command_text("go"), "go");
        assert_eq!(command_text("go\n[Image: /a.png]"), "go · 1 image");
        assert_eq!(
            command_text("go\n[Image: /a.png]\n[Image: /b.png]"),
            "go · 2 images"
        );
        assert_eq!(command_text("[Image: /a.png]"), "1 image");
    }

    #[test]
    fn a_clipboard_that_does_not_answer_fails_in_about_two_seconds() {
        #[allow(unsafe_code)]
        // Each test runs in its own process under nextest.
        unsafe {
            std::env::set_var("CLAUDE_TUI_CLIPBOARD_IMAGE", "sleep 5");
        }
        let began = std::time::Instant::now();
        assert_eq!(
            clipboard_image().unwrap_err(),
            "the clipboard didn't answer"
        );
        let took = began.elapsed();
        assert!(
            took >= CLIPBOARD_WAIT && took < std::time::Duration::from_secs(4),
            "{took:?}"
        );
    }

    #[test]
    fn marker_lines() {
        assert_eq!(marker_path("[Image: /tmp/a b.png]"), Some("/tmp/a b.png"));
        assert_eq!(marker_path("[Image: ]"), None);
        assert_eq!(marker_path("text"), None);
    }

    #[test]
    fn path_lines_are_taken_out_when_the_file_exists() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a b.png");
        let b = dir.path().join("b.JPG");
        std::fs::write(&a, PNG).unwrap();
        std::fs::write(&b, PNG).unwrap();
        let note = dir.path().join("n.txt");
        std::fs::write(&note, "x").unwrap();
        let text = format!(
            "look\n'{}'\nfile://{}/b.JPG\n{}\n/nope/missing.png\nend",
            a.display(),
            dir.path().display(),
            note.display()
        );
        let (rest, paths) = prompt_image_paths_in(&text, None);
        assert_eq!(paths, vec![a.clone(), b]);
        assert_eq!(
            rest,
            format!("look\n{}\n/nope/missing.png\nend", note.display())
        );

        let escaped = format!("{}", a.display()).replace(' ', "\\ ");
        assert_eq!(prompt_image_paths_in(&escaped, None).1, vec![a.clone()]);
        let home = format!("~/{}", "a b.png");
        assert_eq!(prompt_image_paths_in(&home, Some(dir.path())).1, vec![a]);
        assert_eq!(
            prompt_image_paths_in("a.png", None).1,
            Vec::<PathBuf>::new()
        );
    }

    #[test]
    fn attachments_are_checked_and_encoded() {
        let ok = attachment(PNG).unwrap();
        assert_eq!(ok.media_type, "image/png");
        assert_eq!(STANDARD.decode(ok.data.unwrap()).unwrap(), PNG);
        assert_eq!(attachment(b"text").unwrap_err(), "not an image");
        let big = vec![0u8; MAX_BYTES + 1];
        assert_eq!(attachment(&big).unwrap_err(), "too big");
    }

    #[test]
    fn chips() {
        assert_eq!(text(&chip_line("a.png", &State::Unavailable)), "▣ a.png");
        assert_eq!(
            text(&chip_line("a.png", &State::Loading)),
            "▣ a.png · loading"
        );
        assert_eq!(
            text(&chip_line("a.png", &State::Failed("not_found".into()))),
            "▣ a.png · not_found"
        );
        assert_eq!(
            text(&attachment_chip("x.png", PNG, None)),
            format!("▣ x.png · PNG {}", human_size(PNG.len()))
        );
        assert_eq!(
            text(&attachment_chip("x.png", b"", Some("too big"))),
            "▣ x.png · too big"
        );
    }

    fn answer(data: Option<String>, reason: Option<&str>) -> Reply {
        Reply::Answered(Box::new(ServerMsg::Image(Wire {
            path: "/a.png".into(),
            media_type: None,
            data,
            reason: reason.map(str::to_string),
            tool: None,
        })))
    }

    #[test]
    fn cache_decodes_once() {
        let mut cache = Cache::default();
        assert!(matches!(cache.state("k", None), State::Loading));
        assert!(matches!(
            cache.state("k", Some(&Reply::Failed("disconnected".into()))),
            State::Failed(r) if r == "disconnected"
        ));
        let reply = answer(Some(STANDARD.encode(PNG)), None);
        let State::Ready(first) = cache.state("k", Some(&reply)) else {
            panic!("not ready");
        };
        assert_eq!((first.width, first.height), (1, 1));
        assert_eq!(first.media_type, "image/png");
        let State::Ready(second) = cache.state("k", Some(&reply)) else {
            panic!("not ready");
        };
        assert!(Arc::ptr_eq(&first.data, &second.data));
        assert_eq!(
            text(&chip_line("a.png", &State::Ready(second))),
            format!("▣ a.png · PNG 1×1 · {}", human_size(PNG.len()))
        );
    }

    #[test]
    fn cache_reports_failures() {
        let mut cache = Cache::default();
        let reason = answer(None, Some("not_found"));
        assert!(matches!(cache.state("a", Some(&reason)), State::Failed(r) if r == "not_found"));
        let bad = answer(Some(STANDARD.encode(b"junk")), None);
        assert!(matches!(cache.state("b", Some(&bad)), State::Failed(r) if r == "can't decode"));
    }

    #[test]
    fn open_writes_the_bytes_and_runs_the_opener() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("arg");
        let script = dir.path().join("opener.sh");
        std::fs::write(
            &script,
            format!("#!/bin/sh\nprintf %s \"$1\" > {}\n", out.display()),
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        // Each test runs in its own process under nextest.
        #[allow(unsafe_code)]
        unsafe {
            std::env::set_var("XDG_RUNTIME_DIR", dir.path());
            std::env::set_var("CLAUDE_TUI_OPENER", &script);
        }
        open(PNG, "image/png").unwrap();
        for _ in 0..100 {
            if out.exists() && std::fs::metadata(&out).unwrap().len() > 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let arg = std::fs::read_to_string(&out).unwrap();
        assert!(
            arg.starts_with(
                &dir.path()
                    .join("claude-tui-images")
                    .to_string_lossy()
                    .to_string()
            )
        );
        assert!(arg.ends_with(".png"));
        assert_eq!(std::fs::read(&arg).unwrap(), PNG);
    }
}
