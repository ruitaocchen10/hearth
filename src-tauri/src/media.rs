//! Pictures and videos: ones you attach to a prompt, and ones agents point to
//! in their answers.
//!
//! Attached files are copied into `~/Hearth/attachments`, so the agent reads a
//! copy that stays put, and the task folder isn't filled with screenshots.

use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const IMAGES: [&str; 5] = ["png", "jpg", "jpeg", "gif", "webp"];
const VIDEOS: [&str; 4] = ["mp4", "mov", "m4v", "webm"];
/// Shown in answers, but not attachable: agents read SVG as text anyway.
const SHOW_ONLY: [&str; 1] = ["svg"];

/// Large enough for a screen recording, small enough not to choke an agent.
const MAX_BYTES: u64 = 100 * 1024 * 1024;
/// At most this many files are shown under one answer.
const MAX_SHOWN: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Image,
    Video,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    pub path: String,
    pub name: String,
    pub kind: Kind,
}

pub fn attachments_dir() -> PathBuf {
    crate::memory::hearth_home().join("attachments")
}

fn ext(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// Whether a file can be attached, and as what.
pub fn kind(path: &Path) -> Option<Kind> {
    let e = ext(path);
    if IMAGES.contains(&e.as_str()) {
        Some(Kind::Image)
    } else if VIDEOS.contains(&e.as_str()) {
        Some(Kind::Video)
    } else {
        None
    }
}

fn showable(path: &Path) -> bool {
    kind(path).is_some() || SHOW_ONLY.contains(&ext(path).as_str())
}

/// A file name without spaces or anything a shell or `@path` would trip on.
fn safe_name(name: &str) -> String {
    let base = Path::new(name)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file");
    let cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let cleaned = cleaned.trim_start_matches(['.', '-']);
    if cleaned.chars().count() <= 80 {
        return if cleaned.is_empty() { "file".into() } else { cleaned.into() };
    }
    // Keep the extension when shortening.
    let e = ext(Path::new(cleaned));
    let keep = 79usize.saturating_sub(e.len());
    format!("{}.{e}", cleaned.chars().take(keep).collect::<String>())
}

fn new_id() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{:08x}", (nanos ^ n.wrapping_mul(0x9E37_79B9_7F4A_7C15)) as u32)
}

fn check_kind(name: &str) -> Result<Kind, String> {
    kind(Path::new(name)).ok_or_else(|| {
        format!(
            "{name} isn't a picture or video Hearth can attach. Use {} or {}.",
            IMAGES.join(", "),
            VIDEOS.join(", ")
        )
    })
}

fn check_size(name: &str, len: u64) -> Result<(), String> {
    if len > MAX_BYTES {
        return Err(format!(
            "{name} is {} MB. Attachments can be up to {} MB.",
            len / (1024 * 1024),
            MAX_BYTES / (1024 * 1024)
        ));
    }
    Ok(())
}

fn destination(name: &str) -> Result<(PathBuf, String), String> {
    let dir = attachments_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
    let safe = safe_name(name);
    Ok((dir.join(format!("{}-{safe}", new_id())), safe))
}

/// Copies a file you dropped or picked.
pub fn store_file(path: &Path) -> Result<Attachment, String> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file")
        .to_string();
    let kind = check_kind(&name)?;
    let meta = std::fs::metadata(path).map_err(|e| format!("Could not open {name}: {e}"))?;
    if !meta.is_file() {
        return Err(format!("{name} is a folder, not a file."));
    }
    check_size(&name, meta.len())?;
    let (dest, _) = destination(&name)?;
    std::fs::copy(path, &dest).map_err(|e| format!("Could not copy {name}: {e}"))?;
    Ok(Attachment {
        path: dest.display().to_string(),
        name,
        kind,
    })
}

/// Saves a picture you pasted.
pub fn store_bytes(name: &str, bytes: &[u8]) -> Result<Attachment, String> {
    let kind = check_kind(name)?;
    check_size(name, bytes.len() as u64)?;
    let (dest, _) = destination(name)?;
    std::fs::write(&dest, bytes).map_err(|e| format!("Could not save {name}: {e}"))?;
    Ok(Attachment {
        path: dest.display().to_string(),
        name: name.to_string(),
        kind,
    })
}

/// The attachments of a turn, checked: each must be a picture or video that
/// Hearth stored, so a run is never pointed at some other file.
pub fn check(paths: &[String]) -> Result<Vec<(PathBuf, Kind)>, String> {
    if paths.is_empty() {
        return Ok(vec![]);
    }
    let dir = attachments_dir()
        .canonicalize()
        .map_err(|_| "The attached files are gone.".to_string())?;
    paths
        .iter()
        .map(|p| {
            let real = Path::new(p)
                .canonicalize()
                .map_err(|_| format!("An attached file is gone: {p}"))?;
            if !real.starts_with(&dir) {
                return Err(format!("{p} isn't one of Hearth's attachments."));
            }
            let k = kind(&real).ok_or_else(|| format!("{p} isn't a picture or video."))?;
            Ok((real, k))
        })
        .collect()
}

/// What the agent is told about the files, after the prompt. Gemini CLI loads
/// `@path` references itself, videos included; the others open the files.
pub fn prompt_note(agent: &str, files: &[(PathBuf, Kind)]) -> String {
    if files.is_empty() {
        return String::new();
    }
    let mut note = String::from("\n\nAttached files (look at them before you answer):");
    for (path, k) in files {
        let what = match k {
            Kind::Image => "image",
            Kind::Video => "video",
        };
        let at = if agent == "gemini" { "@" } else { "" };
        note.push_str(&format!("\n- {at}{} ({what})", path.display()));
    }
    let video = files.iter().any(|(_, k)| *k == Kind::Video);
    if video && agent != "gemini" {
        note.push_str("\nIf you can't watch a video, say so rather than guessing what is in it.");
    }
    note
}

/// The picture and video files an answer mentions that exist, as full paths.
/// `candidates` are paths as written: full, `~/…`, or relative to `cwd`.
pub fn find(cwd: &Path, candidates: &[String]) -> Vec<PathBuf> {
    let home = crate::memory::home_dir();
    let mut found: Vec<PathBuf> = Vec::new();
    for c in candidates {
        let c = c.trim().trim_start_matches("file://");
        if c.is_empty() || c.contains("://") {
            continue;
        }
        let raw = if let Some(rest) = c.strip_prefix("~/") {
            home.join(rest)
        } else if Path::new(c).is_absolute() {
            PathBuf::from(c)
        } else {
            cwd.join(c)
        };
        let Ok(real) = raw.canonicalize() else {
            continue;
        };
        if real.is_file() && showable(&real) && !found.contains(&real) {
            found.push(real);
            if found.len() == MAX_SHOWN {
                break;
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(safe_name("Screen Shot 2026.png"), "Screen-Shot-2026.png");
        assert_eq!(safe_name("../../etc/passwd.png"), "passwd.png");
        assert_eq!(safe_name(".hidden.jpg"), "hidden.jpg");
        let long = format!("{}.mp4", "a".repeat(200));
        let s = safe_name(&long);
        assert!(s.ends_with(".mp4") && s.chars().count() <= 80, "{s}");
    }

    #[test]
    fn kinds() {
        assert_eq!(kind(Path::new("a.PNG")), Some(Kind::Image));
        assert_eq!(kind(Path::new("a.mov")), Some(Kind::Video));
        assert_eq!(kind(Path::new("a.svg")), None);
        assert_eq!(kind(Path::new("a.txt")), None);
        assert!(check_kind("notes.txt").is_err());
        assert!(check_size("big.mp4", MAX_BYTES + 1).is_err());
    }

    #[test]
    fn notes() {
        let files = vec![
            (PathBuf::from("/h/a.png"), Kind::Image),
            (PathBuf::from("/h/b.mp4"), Kind::Video),
        ];
        let g = prompt_note("gemini", &files);
        assert!(g.contains("- @/h/a.png (image)") && !g.contains("can't watch"));
        let c = prompt_note("claude", &files);
        assert!(c.contains("- /h/b.mp4 (video)") && c.contains("can't watch"));
        assert_eq!(prompt_note("claude", &[]), "");
    }

    #[test]
    fn finds_files() {
        let dir = std::env::temp_dir().join(format!("hearth-media-{}", new_id()));
        std::fs::create_dir_all(dir.join("out")).unwrap();
        std::fs::write(dir.join("out/chart.png"), b"x").unwrap();
        std::fs::write(dir.join("notes.txt"), b"x").unwrap();
        let found = find(
            &dir,
            &[
                "out/chart.png".into(),
                "./out/chart.png".into(),
                "missing.png".into(),
                "notes.txt".into(),
                "https://example.com/a.png".into(),
            ],
        );
        assert_eq!(found, vec![dir.join("out/chart.png").canonicalize().unwrap()]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
