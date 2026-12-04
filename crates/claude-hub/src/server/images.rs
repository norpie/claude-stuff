//! Images a client attaches to a prompt: checked, decoded and written to a private folder, so the
//! prompt can name the file for Claude to read.

use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::protocol::PromptImage;

/// Images in one prompt.
pub const MAX_IMAGES: usize = 4;
/// One image, decoded.
pub const MAX_BYTES: usize = 5 * 1024 * 1024;
/// How long a file is kept.
pub const KEEP: Duration = Duration::from_secs(24 * 60 * 60);
/// Longest command id kept in a file name.
const NAME_MAX: usize = 64;

/// `images` beside the mod socket, so hubs with sockets of their own keep their files apart (for
/// the service that is `$XDG_RUNTIME_DIR/claude-hub/images`); under the state dir when the socket
/// has no folder.
pub fn default_dir(mod_socket: &Path, state_dir: &Path) -> PathBuf {
    match mod_socket.parent().filter(|p| !p.as_os_str().is_empty()) {
        Some(dir) => dir.join("images"),
        None => state_dir.join("images"),
    }
}

fn extension(media_type: &str) -> Option<&'static str> {
    match media_type {
        "image/png" => Some("png"),
        "image/jpeg" => Some("jpg"),
        "image/webp" => Some("webp"),
        "image/gif" => Some("gif"),
        _ => None,
    }
}

/// Standard base64 with padding.
pub fn encode_base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().fold(0u32, |n, b| (n << 8) | u32::from(*b)) << (8 * (3 - chunk.len()));
        for i in 0..=chunk.len() {
            out.push(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize] as char);
        }
        out.extend(std::iter::repeat_n('=', 3 - chunk.len()));
    }
    out
}

/// Standard base64 with padding; line breaks are ignored.
pub fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut acc, mut bits, mut pad) = (0u32, 0u32, 0usize);
    for b in text.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => {
                pad += 1;
                continue;
            }
            b'\r' | b'\n' => continue,
            _ => return None,
        };
        if pad > 0 {
            return None;
        }
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    // What is left must be the zero bits of a padded last group.
    let ok_pad = match bits {
        0 => pad == 0,
        4 => pad == 2,
        2 => pad == 1,
        _ => false,
    };
    (ok_pad && acc == 0).then_some(out)
}

/// A command id as a file name: plain characters only, cut short.
fn file_stem(command_id: &str) -> String {
    let stem: String = command_id
        .chars()
        .take(NAME_MAX)
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if stem.is_empty() { "_".into() } else { stem }
}

/// Checks `images` and writes each into `dir` (0700) as `<command id>-<n>.<ext>` (0600). Nothing
/// is written unless every image passes. `Err` is the reason the command is refused: `bad_image`
/// (too many, a type that isn't allowed, no data, or data that isn't base64) or `image_too_big`.
/// The result has paths and no data; a path a client sent is ignored.
pub fn store(
    dir: &Path,
    command_id: &str,
    images: &[PromptImage],
) -> Result<Vec<PromptImage>, &'static str> {
    if images.len() > MAX_IMAGES {
        return Err("bad_image");
    }
    let mut decoded = Vec::new();
    for image in images {
        let ext = extension(&image.media_type).ok_or("bad_image")?;
        let data = image.data.as_deref().ok_or("bad_image")?;
        if data.len() / 4 * 3 > MAX_BYTES + 3 {
            return Err("image_too_big");
        }
        let bytes = decode_base64(data).ok_or("bad_image")?;
        if bytes.is_empty() {
            return Err("bad_image");
        }
        if bytes.len() > MAX_BYTES {
            return Err("image_too_big");
        }
        decoded.push((ext, bytes));
    }
    if decoded.is_empty() {
        return Ok(Vec::new());
    }
    let fail = |what: &str, e: std::io::Error| {
        eprintln!("can't {what}: {e}");
        "bad_image"
    };
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(|e| fail("make the images folder", e))?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
        .map_err(|e| fail("protect the images folder", e))?;
    let stem = file_stem(command_id);
    let mut stored = Vec::new();
    for (n, (ext, bytes)) in decoded.into_iter().enumerate() {
        let path = dir.join(format!("{stem}-{}.{ext}", n + 1));
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&path)
            .map_err(|e| fail("write an image", e))?;
        file.write_all(&bytes)
            .map_err(|e| fail("write an image", e))?;
        stored.push(PromptImage {
            media_type: images[n].media_type.clone(),
            data: None,
            path: Some(path.display().to_string()),
        });
    }
    Ok(stored)
}

/// The media type of a file name `store` makes: `<command id chars>-<n>.<ext>`.
fn stored_name(name: &str) -> Option<&'static str> {
    let (stem, ext) = name.rsplit_once('.')?;
    let media_type = match ext {
        "png" => "image/png",
        "jpg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        _ => return None,
    };
    let (id, n) = stem.rsplit_once('-')?;
    let plain = !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    (plain && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).then_some(media_type)
}

/// Reads an image `store` wrote: only a file directly in `dir` with a name `store` makes, not a
/// symlink and at most `MAX_BYTES`. `Err` is `bad_path` or `not_found`.
pub fn load(dir: &Path, path: &str) -> Result<(&'static str, Vec<u8>), &'static str> {
    let path = Path::new(path);
    let media_type = path
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(stored_name)
        .filter(|_| path.parent() == Some(dir))
        .ok_or("bad_path")?;
    let meta = std::fs::symlink_metadata(path).map_err(|_| "not_found")?;
    if !meta.is_file() || meta.len() > MAX_BYTES as u64 {
        return Err("bad_path");
    }
    let bytes = std::fs::read(path).map_err(|_| "not_found")?;
    Ok((media_type, bytes))
}

/// Removes the files in `dir` last written more than `max_age` before `now`.
pub fn cleanup(dir: &Path, now: SystemTime, max_age: Duration) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .ok()
            .filter(|m| m.is_file())
            .and_then(|m| m.modified().ok())
            .is_some_and(|t| now.duration_since(t).is_ok_and(|age| age > max_age));
        if old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(media_type: &str, bytes: &[u8]) -> PromptImage {
        PromptImage {
            media_type: media_type.into(),
            data: Some(encode_base64(bytes)),
            path: None,
        }
    }

    #[test]
    fn the_default_folder_is_beside_the_mod_socket() {
        let state = Path::new("/state");
        assert_eq!(
            default_dir(Path::new("/run/user/1/claude-hub/mod.sock"), state),
            Path::new("/run/user/1/claude-hub/images")
        );
        assert_eq!(
            default_dir(Path::new("mod.sock"), state),
            Path::new("/state/images")
        );
    }

    #[test]
    fn base64_round_trips_and_refuses_what_is_not() {
        for len in 0..12u8 {
            let bytes: Vec<u8> = (0..len).map(|i| i.wrapping_mul(37)).collect();
            assert_eq!(decode_base64(&encode_base64(&bytes)), Some(bytes), "{len}");
        }
        assert_eq!(decode_base64("aGk=\n").as_deref(), Some(&b"hi"[..]));
        for bad in ["a", "aGk", "aG=k", "aGk*", "aGl=", "====", "aGk==="] {
            assert_eq!(decode_base64(bad), None, "{bad}");
        }
    }

    #[test]
    fn images_are_written_private_and_named_after_the_command() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("run/images");
        let images = [
            image("image/png", b"\x89PNG-one"),
            PromptImage {
                path: Some("/etc/passwd".into()),
                ..image("image/jpeg", b"jpeg-two")
            },
        ];
        let stored = store(&target, "cmd/../1", &images).unwrap();
        let paths: Vec<&str> = stored.iter().map(|i| i.path.as_deref().unwrap()).collect();
        assert_eq!(
            paths,
            [
                target.join("cmd____1-1.png").display().to_string(),
                target.join("cmd____1-2.jpg").display().to_string()
            ]
        );
        assert!(stored.iter().all(|i| i.data.is_none()));
        assert_eq!(std::fs::read(paths[1]).unwrap(), b"jpeg-two");
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&target), 0o700);
        assert_eq!(mode(Path::new(paths[0])), 0o600);
    }

    #[test]
    fn limits_refuse_before_anything_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("images");
        let ok = image("image/png", b"x");
        let big = image("image/png", &vec![1u8; MAX_BYTES + 1]);
        let edge = image("image/webp", &vec![1u8; MAX_BYTES]);
        let no_data = PromptImage {
            data: None,
            ..image("image/gif", b"x")
        };
        let bad_data = PromptImage {
            data: Some("***".into()),
            ..ok.clone()
        };
        let cases: [(&[PromptImage], &str); 6] = [
            (
                &[ok.clone(), ok.clone(), ok.clone(), ok.clone(), ok.clone()],
                "bad_image",
            ),
            (&[image("image/svg+xml", b"x")], "bad_image"),
            (&[ok.clone(), no_data], "bad_image"),
            (&[ok.clone(), bad_data], "bad_image"),
            (&[ok.clone(), big], "image_too_big"),
            (&[image("image/png", b"")], "bad_image"),
        ];
        for (images, reason) in cases {
            assert_eq!(store(&target, "c", images), Err(reason));
            assert!(!target.exists(), "{reason} wrote something");
        }
        assert_eq!(store(&target, "c", &[edge]).unwrap().len(), 1);
        assert_eq!(store(&target, "c2", &[]), Ok(Vec::new()));
    }

    #[test]
    fn only_a_stored_image_loads() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("images");
        let stored = store(&target, "c1", &[image("image/png", b"png-bytes")]).unwrap();
        let path = stored[0].path.clone().unwrap();
        assert_eq!(
            load(&target, &path),
            Ok(("image/png", b"png-bytes".to_vec()))
        );

        let elsewhere = dir.path().join("other");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::write(elsewhere.join("c1-1.png"), "x").unwrap();
        std::fs::write(target.join("notes.txt"), "x").unwrap();
        std::fs::write(target.join("c1-x.png"), "x").unwrap();
        std::os::unix::fs::symlink(elsewhere.join("c1-1.png"), target.join("c2-1.png")).unwrap();
        let here = |name: &str| target.join(name).display().to_string();
        let dotdot = target.join("..").join("other").join("c1-1.png");
        for (asked, reason) in [
            (dotdot.display().to_string(), "bad_path"),
            (elsewhere.join("c1-1.png").display().to_string(), "bad_path"),
            (here("notes.txt"), "bad_path"),
            (here("c1-x.png"), "bad_path"),
            ("c1-1.png".to_string(), "bad_path"),
            (here("c2-1.png"), "bad_path"),
            (here("c9-1.png"), "not_found"),
        ] {
            assert_eq!(load(&target, &asked), Err(reason), "{asked}");
        }
        let big = target.join("big-1.gif");
        std::fs::write(&big, vec![0u8; MAX_BYTES + 1]).unwrap();
        assert_eq!(load(&target, &big.display().to_string()), Err("bad_path"));
    }

    #[test]
    fn old_files_are_removed_and_young_ones_kept() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("old.png");
        let young = dir.path().join("young.png");
        std::fs::write(&old, "x").unwrap();
        std::fs::write(&young, "x").unwrap();
        let day_ago = SystemTime::now() - KEEP - Duration::from_secs(60);
        std::fs::File::options()
            .write(true)
            .open(&old)
            .unwrap()
            .set_modified(day_ago)
            .unwrap();
        cleanup(dir.path(), SystemTime::now(), KEEP);
        assert!(!old.exists());
        assert!(young.exists());
    }
}
