//! Confined native local file tools for Gateway Chat, backed by `cap-std`.
//!
//! Every filesystem operation opens through a fresh `cap_std::fs::Dir` handle
//! rooted at the user-picked folder. Absolute paths, `..`, Windows reserved
//! device names, alternate data streams, and symlinks/junctions leaving the
//! folder are refused. Error messages never contain absolute folder paths.

use std::io::{Read, Write};
use std::path::Path;

use cap_std::ambient_authority;
use cap_std::fs::{Dir, OpenOptions};
use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::diff::{EditError, apply_edits, single_hunk_unified};
use super::folders::ChatToolFolder;
use super::{MAX_RESULT_BYTES, ToolClass};

pub const FILE_READ_TOOLS: &[&str] = &[
    "list_directory",
    "read_file",
    "search_files",
    "get_file_info",
];

pub const FILE_WRITE_TOOLS: &[&str] = &["write_file", "edit_file", "create_directory", "move_file"];

/// Maximum bytes read from disk for a single `read_file` / `edit_file` call (1 MiB).
pub const MAX_FILE_READ_BYTES: u64 = 1024 * 1024;
/// Maximum lines returned per `read_file` page.
pub const MAX_READ_LINES: usize = 2000;
/// Maximum directory entries returned per `list_directory` page.
pub const MAX_LIST_ENTRIES: usize = 500;
/// Maximum recursion depth for `search_files`.
const MAX_SEARCH_DEPTH: usize = 8;
/// Maximum matches returned by `search_files`.
const MAX_SEARCH_RESULTS: usize = 200;
/// Maximum directory entries visited by `search_files`.
const MAX_SEARCH_VISITED: usize = 10_000;
/// First 8 KiB scanned for NUL bytes to reject binary files.
const BINARY_SNIFF_BYTES: usize = 8192;

/// Content-free error returned by file tools (never includes absolute paths).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileToolError {
    InvalidPath {
        rel_path: String,
    },
    InvalidArgs {
        label: &'static str,
    },
    NotFound {
        rel_path: String,
    },
    AlreadyExists {
        rel_path: String,
    },
    BinaryOrNonUtf8 {
        rel_path: String,
    },
    FileTooLarge {
        rel_path: String,
    },
    ChangedSincePreview {
        rel_path: String,
    },
    EditFailed {
        rel_path: String,
        detail: String,
    },
    Io {
        label: &'static str,
        rel_path: String,
    },
    UnknownTool,
}

impl FileToolError {
    #[must_use]
    pub fn to_tool_message(&self) -> String {
        match self {
            Self::InvalidPath { rel_path } => {
                format!("invalid-path: refused relative path `{rel_path}`")
            }
            Self::InvalidArgs { label } => format!("invalid-arguments: {label}"),
            Self::NotFound { rel_path } => format!("not-found: `{rel_path}`"),
            Self::AlreadyExists { rel_path } => format!("already-exists: `{rel_path}`"),
            Self::BinaryOrNonUtf8 { rel_path } => {
                format!("binary-or-non-utf8: `{rel_path}` is not a UTF-8 text file")
            }
            Self::FileTooLarge { rel_path } => {
                format!("file-too-large: `{rel_path}` exceeds 1 MiB limit")
            }
            Self::ChangedSincePreview { rel_path } => {
                format!("changed-since-preview: `{rel_path}` changed after approval preview")
            }
            Self::EditFailed { rel_path, detail } => {
                format!("edit-failed: `{rel_path}`: {detail}")
            }
            Self::Io { label, rel_path } => format!("{label}: `{rel_path}`"),
            Self::UnknownTool => "unknown-file-tool".to_string(),
        }
    }
}

/// Preview variant sent to the shell in `chat_tool_approval_requested`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreviewKind {
    NewFile { content: String },
    Diff { unified: String },
    Mkdir,
    Move { to: String },
}

/// Approval preview produced before running a file write tool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilePreview {
    pub rel_path: String,
    pub kind: PreviewKind,
    pub base_sha256: Option<[u8; 32]>,
}

impl FilePreview {
    #[must_use]
    pub fn to_wire_json(&self) -> Value {
        const CAP: usize = 256 * 1024;
        match &self.kind {
            PreviewKind::NewFile { content } => json!({
                "kind": "file_new",
                "path": self.rel_path,
                "content": cap_preview(content, CAP),
            }),
            PreviewKind::Diff { unified } => json!({
                "kind": "file_diff",
                "path": self.rel_path,
                "diff": cap_preview(unified, CAP),
            }),
            PreviewKind::Mkdir => json!({
                "kind": "file_mkdir",
                "path": self.rel_path,
            }),
            PreviewKind::Move { to } => json!({
                "kind": "file_move",
                "from": self.rel_path,
                "to": to,
            }),
        }
    }
}

fn cap_preview(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_string();
    }
    let cut = super::super::stream::utf8_floor_boundary(s, max_bytes);
    format!("{}\n[preview cut at 256 KiB]", &s[..cut])
}

/// Classify a file tool name into its fixed [`ToolClass`].
#[must_use]
pub fn classify(name: &str) -> ToolClass {
    if FILE_READ_TOOLS.contains(&name) {
        ToolClass::Read
    } else if FILE_WRITE_TOOLS.contains(&name) {
        ToolClass::Write
    } else {
        ToolClass::NotOffered
    }
}

/// Validate a relative path for confinement and cross-platform safety on every OS.
///
/// Refuses empty paths, NUL bytes, absolute paths, `..`, `\\?\` or `\\.\`
/// prefixes, `:` in any component, Windows reserved device names (including
/// superscript `¹²³` digits and any extension), and components ending in `.`
/// or space.
pub fn check_relative_path(rel: &str) -> Result<(), FileToolError> {
    if rel.is_empty() || rel.contains('\0') {
        return Err(FileToolError::InvalidPath {
            rel_path: sanitize_rel_for_error(rel),
        });
    }
    if rel.starts_with('/')
        || rel.starts_with('\\')
        || rel.starts_with(r"\\?\")
        || rel.starts_with(r"\\.\")
    {
        return Err(FileToolError::InvalidPath {
            rel_path: sanitize_rel_for_error(rel),
        });
    }
    // Check drive-letter prefixes like `C:\x` or `C:foo`.
    if rel.len() >= 2 && rel.as_bytes()[0].is_ascii_alphabetic() && rel.as_bytes()[1] == b':' {
        return Err(FileToolError::InvalidPath {
            rel_path: sanitize_rel_for_error(rel),
        });
    }

    let parts: Vec<&str> = rel.split(['/', '\\']).collect();
    for part in parts {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            return Err(FileToolError::InvalidPath {
                rel_path: sanitize_rel_for_error(rel),
            });
        }
        if part.contains(':') {
            return Err(FileToolError::InvalidPath {
                rel_path: sanitize_rel_for_error(rel),
            });
        }
        if part.ends_with('.') || part.ends_with(' ') {
            return Err(FileToolError::InvalidPath {
                rel_path: sanitize_rel_for_error(rel),
            });
        }
        if is_windows_reserved_device_name(part) {
            return Err(FileToolError::InvalidPath {
                rel_path: sanitize_rel_for_error(rel),
            });
        }
    }
    Ok(())
}

/// Validate a relative path for directory-listing/searching where `"."` or `""`
/// refers to the folder root.
fn check_dir_relative_path(rel: &str) -> Result<String, FileToolError> {
    if rel.is_empty() || rel == "." {
        return Ok(".".to_string());
    }
    check_relative_path(rel)?;
    Ok(normalize_rel_slashes(rel))
}

fn normalize_rel_slashes(rel: &str) -> String {
    rel.split(['/', '\\'])
        .filter(|p| !p.is_empty() && *p != ".")
        .collect::<Vec<_>>()
        .join("/")
}

fn sanitize_rel_for_error(rel: &str) -> String {
    let trimmed: String = rel.chars().filter(|c| !c.is_control()).take(120).collect();
    if trimmed.is_empty() {
        "<empty>".to_string()
    } else {
        trimmed
    }
}

fn is_windows_reserved_device_name(component: &str) -> bool {
    // Strip any extension (everything from the first `.` onward) and trailing spaces.
    let stem = component
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end_matches(' ');
    let upper = stem.to_ascii_uppercase();
    if matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL") {
        return true;
    }
    if let Some(rest) = upper
        .strip_prefix("COM")
        .or_else(|| upper.strip_prefix("LPT"))
    {
        let mut chars = rest.chars();
        if let (Some(ch), None) = (chars.next(), chars.next()) {
            return matches!(ch, '1'..='9' | '\u{00B9}' | '\u{00B2}' | '\u{00B3}');
        }
    }
    false
}

fn open_folder_dir(folder: &ChatToolFolder) -> Result<Dir, FileToolError> {
    Dir::open_ambient_dir(&folder.path, ambient_authority()).map_err(|_| FileToolError::Io {
        label: "folder-open-failed",
        rel_path: ".".to_string(),
    })
}

fn read_utf8_capped(dir: &Dir, rel: &str) -> Result<(String, [u8; 32]), FileToolError> {
    let meta = dir.metadata(rel).map_err(|e| map_io_err(e, rel))?;
    if !meta.is_file() {
        return Err(FileToolError::Io {
            label: "not-a-regular-file",
            rel_path: rel.to_string(),
        });
    }
    if meta.len() > MAX_FILE_READ_BYTES {
        return Err(FileToolError::FileTooLarge {
            rel_path: rel.to_string(),
        });
    }
    let file = dir.open(rel).map_err(|e| map_io_err(e, rel))?;
    let mut buf = Vec::new();
    file.take(MAX_FILE_READ_BYTES + 1)
        .read_to_end(&mut buf)
        .map_err(|e| map_io_err(e, rel))?;
    if buf.len() as u64 > MAX_FILE_READ_BYTES {
        return Err(FileToolError::FileTooLarge {
            rel_path: rel.to_string(),
        });
    }
    let sniff_len = buf.len().min(BINARY_SNIFF_BYTES);
    if buf[..sniff_len].contains(&0) {
        return Err(FileToolError::BinaryOrNonUtf8 {
            rel_path: rel.to_string(),
        });
    }
    let sha: [u8; 32] = Sha256::digest(&buf).into();
    let text = String::from_utf8(buf).map_err(|_| FileToolError::BinaryOrNonUtf8 {
        rel_path: rel.to_string(),
    })?;
    Ok((text, sha))
}

fn map_io_err(err: std::io::Error, rel: &str) -> FileToolError {
    use std::io::ErrorKind;
    match err.kind() {
        ErrorKind::NotFound => FileToolError::NotFound {
            rel_path: rel.to_string(),
        },
        ErrorKind::AlreadyExists => FileToolError::AlreadyExists {
            rel_path: rel.to_string(),
        },
        ErrorKind::PermissionDenied => FileToolError::Io {
            label: "permission-denied",
            rel_path: rel.to_string(),
        },
        _ => FileToolError::Io {
            label: "file-io-failed",
            rel_path: rel.to_string(),
        },
    }
}

fn req_str<'a>(args: &'a Value, key: &'static str) -> Result<&'a str, FileToolError> {
    args.get(key)
        .and_then(Value::as_str)
        .ok_or(FileToolError::InvalidArgs { label: key })
}

fn parse_edits(args: &Value) -> Result<Vec<(String, String)>, FileToolError> {
    let arr = args
        .get("edits")
        .and_then(Value::as_array)
        .ok_or(FileToolError::InvalidArgs { label: "edits" })?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let old = item
            .get("old_text")
            .and_then(Value::as_str)
            .ok_or(FileToolError::InvalidArgs { label: "old_text" })?;
        let new = item
            .get("new_text")
            .and_then(Value::as_str)
            .ok_or(FileToolError::InvalidArgs { label: "new_text" })?;
        out.push((old.to_string(), new.to_string()));
    }
    Ok(out)
}

/// Build an approval preview for a write file tool before execution.
pub fn preview(
    folder: &ChatToolFolder,
    name: &str,
    args: &Value,
) -> Result<FilePreview, FileToolError> {
    let dir = open_folder_dir(folder)?;
    match name {
        "write_file" => {
            let rel_raw = req_str(args, "path")?;
            check_relative_path(rel_raw)?;
            let rel = normalize_rel_slashes(rel_raw);
            let content = req_str(args, "content")?;
            if content.len() > MAX_FILE_READ_BYTES as usize {
                return Err(FileToolError::FileTooLarge { rel_path: rel });
            }
            match read_utf8_capped(&dir, &rel) {
                Ok((existing, sha)) => {
                    let unified = single_hunk_unified(&rel, &existing, content);
                    Ok(FilePreview {
                        rel_path: rel,
                        kind: PreviewKind::Diff { unified },
                        base_sha256: Some(sha),
                    })
                }
                Err(FileToolError::NotFound { .. }) => Ok(FilePreview {
                    rel_path: rel,
                    kind: PreviewKind::NewFile {
                        content: content.to_string(),
                    },
                    base_sha256: None,
                }),
                Err(other) => Err(other),
            }
        }
        "edit_file" => {
            let rel_raw = req_str(args, "path")?;
            check_relative_path(rel_raw)?;
            let rel = normalize_rel_slashes(rel_raw);
            let edits = parse_edits(args)?;
            let (existing, sha) = read_utf8_capped(&dir, &rel)?;
            let updated = apply_edits(&existing, &edits).map_err(|e| map_edit_err(&rel, e))?;
            let unified = single_hunk_unified(&rel, &existing, &updated);
            Ok(FilePreview {
                rel_path: rel,
                kind: PreviewKind::Diff { unified },
                base_sha256: Some(sha),
            })
        }
        "create_directory" => {
            let rel_raw = req_str(args, "path")?;
            check_relative_path(rel_raw)?;
            let rel = normalize_rel_slashes(rel_raw);
            Ok(FilePreview {
                rel_path: rel,
                kind: PreviewKind::Mkdir,
                base_sha256: None,
            })
        }
        "move_file" => {
            let from_raw = req_str(args, "from")?;
            let to_raw = req_str(args, "to")?;
            check_relative_path(from_raw)?;
            check_relative_path(to_raw)?;
            let from = normalize_rel_slashes(from_raw);
            let to = normalize_rel_slashes(to_raw);
            // Verify source exists and destination does not.
            let _ = dir.metadata(&from).map_err(|e| map_io_err(e, &from))?;
            if dir.symlink_metadata(&to).is_ok() {
                return Err(FileToolError::AlreadyExists { rel_path: to });
            }
            Ok(FilePreview {
                rel_path: from,
                kind: PreviewKind::Move { to },
                base_sha256: None,
            })
        }
        _ => Err(FileToolError::UnknownTool),
    }
}

fn map_edit_err(rel: &str, err: EditError) -> FileToolError {
    match err {
        EditError::NotFound { hint: Some(h) } => FileToolError::EditFailed {
            rel_path: rel.to_string(),
            detail: format!("old_text not found. {h}"),
        },
        EditError::NotFound { hint: None } => FileToolError::EditFailed {
            rel_path: rel.to_string(),
            detail: "old_text not found".to_string(),
        },
        EditError::Ambiguous { count } => FileToolError::EditFailed {
            rel_path: rel.to_string(),
            detail: format!("old_text matched {count} times; provide more surrounding context"),
        },
        EditError::NoChange => FileToolError::EditFailed {
            rel_path: rel.to_string(),
            detail: "edit produced no change".to_string(),
        },
    }
}

/// Execute a read or write file tool inside `folder`.
pub fn run(
    folder: &ChatToolFolder,
    name: &str,
    args: &Value,
    approved: Option<&FilePreview>,
) -> Result<String, FileToolError> {
    let dir = open_folder_dir(folder)?;
    match name {
        "list_directory" => run_list_directory(&dir, args),
        "read_file" => run_read_file(&dir, args),
        "search_files" => run_search_files(&dir, args),
        "get_file_info" => run_get_file_info(&dir, args),
        "write_file" => run_write_file(&dir, args, approved),
        "edit_file" => run_edit_file(&dir, args, approved),
        "create_directory" => run_create_directory(&dir, args),
        "move_file" => run_move_file(&dir, args),
        _ => Err(FileToolError::UnknownTool),
    }
}

fn run_list_directory(dir: &Dir, args: &Value) -> Result<String, FileToolError> {
    let rel = check_dir_relative_path(req_str(args, "path")?)?;
    let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;

    let read_dir = if rel == "." {
        dir.entries().map_err(|e| map_io_err(e, &rel))?
    } else {
        dir.read_dir(&rel).map_err(|e| map_io_err(e, &rel))?
    };

    let mut entries: Vec<(String, &'static str)> = Vec::new();
    for entry in read_dir {
        let entry = entry.map_err(|e| map_io_err(e, &rel))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let kind = match entry.file_type() {
            Ok(ft) if ft.is_dir() => "dir",
            Ok(ft) if ft.is_symlink() => "symlink",
            Ok(ft) if ft.is_file() => "file",
            _ => "other",
        };
        entries.push((name, kind));
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));

    let total = entries.len();
    let start = offset.min(total);
    let end = (start + MAX_LIST_ENTRIES).min(total);
    let mut out = String::new();
    for (name, kind) in &entries[start..end] {
        if *kind == "dir" {
            out.push_str(&format!("{name}/\n"));
        } else {
            out.push_str(&format!("{name} ({kind})\n"));
        }
    }
    if end < total {
        out.push_str(&format!("[next: offset {end}]\n"));
    }
    Ok(out.trim_end().to_string())
}

fn run_read_file(dir: &Dir, args: &Value) -> Result<String, FileToolError> {
    let rel_raw = req_str(args, "path")?;
    check_relative_path(rel_raw)?;
    let rel = normalize_rel_slashes(rel_raw);
    let offset = args
        .get("offset")
        .and_then(Value::as_u64)
        .unwrap_or(1)
        .max(1) as usize;
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .map(|v| (v as usize).clamp(1, MAX_READ_LINES))
        .unwrap_or(MAX_READ_LINES);

    let (text, _) = read_utf8_capped(dir, &rel)?;
    let lines: Vec<&str> = text
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();
    let total = lines.len();
    let start_idx = offset.saturating_sub(1).min(total);
    let max_idx = (start_idx + limit).min(total);

    // Reserve space for the `[next: offset N]` footer so the whole page stays
    // strictly inside `MAX_RESULT_BYTES` on a whole-line boundary.
    const NEXT_RESERVE: usize = 64;
    let budget = MAX_RESULT_BYTES.saturating_sub(NEXT_RESERVE);

    let mut out = String::new();
    let mut next_idx = start_idx;
    for (i, line) in lines[start_idx..max_idx].iter().enumerate() {
        let line_no = start_idx + i + 1;
        let formatted = format!("{line_no}: {line}\n");
        if !out.is_empty() && out.len() + formatted.len() > budget {
            break;
        }
        out.push_str(&formatted);
        next_idx = start_idx + i + 1;
    }

    if next_idx < total {
        out.push_str(&format!("[next: offset {}]", next_idx + 1));
    }
    Ok(out.trim_end_matches('\n').to_string())
}

fn run_search_files(dir: &Dir, args: &Value) -> Result<String, FileToolError> {
    let rel = check_dir_relative_path(req_str(args, "path")?)?;
    let pattern = req_str(args, "pattern")?;
    if pattern.is_empty() || pattern.len() > 256 {
        return Err(FileToolError::InvalidArgs { label: "pattern" });
    }

    let mut results = Vec::new();
    let mut visited = 0usize;
    let start_dir = if rel == "." {
        dir.try_clone().map_err(|e| map_io_err(e, &rel))?
    } else {
        dir.open_dir(&rel).map_err(|e| map_io_err(e, &rel))?
    };
    let prefix = if rel == "." { String::new() } else { rel };
    search_walk(&start_dir, &prefix, pattern, 0, &mut visited, &mut results);
    results.sort();
    Ok(results.join("\n"))
}

fn search_walk(
    dir: &Dir,
    prefix: &str,
    pattern: &str,
    depth: usize,
    visited: &mut usize,
    results: &mut Vec<String>,
) {
    if depth > MAX_SEARCH_DEPTH
        || *visited >= MAX_SEARCH_VISITED
        || results.len() >= MAX_SEARCH_RESULTS
    {
        return;
    }
    let Ok(entries) = dir.entries() else { return };
    for entry in entries.flatten() {
        if *visited >= MAX_SEARCH_VISITED || results.len() >= MAX_SEARCH_RESULTS {
            break;
        }
        *visited += 1;
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(ft) = entry.file_type() else { continue };
        let child_path = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };

        // Never follow symlinked directories; symlinks to files are checked by
        // name only (and never followed outside the folder).
        if ft.is_symlink() {
            continue;
        }
        if glob_match(pattern, &name) {
            results.push(child_path.clone());
        }
        if ft.is_dir() && depth < MAX_SEARCH_DEPTH {
            if let Ok(sub) = dir.open_dir(&name) {
                search_walk(&sub, &child_path, pattern, depth + 1, visited, results);
            }
        }
    }
}

/// Inline `*` and `?` filename glob matcher (no external crate).
fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0, 0);
    let (mut star_pi, mut star_ti) = (None, 0);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star_pi = Some(pi);
            star_ti = ti;
            pi += 1;
        } else if let Some(sp) = star_pi {
            pi = sp + 1;
            star_ti += 1;
            ti = star_ti;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

fn run_get_file_info(dir: &Dir, args: &Value) -> Result<String, FileToolError> {
    let rel_raw = req_str(args, "path")?;
    let rel = if rel_raw.is_empty() || rel_raw == "." {
        ".".to_string()
    } else {
        check_relative_path(rel_raw)?;
        normalize_rel_slashes(rel_raw)
    };
    let meta = dir
        .symlink_metadata(&rel)
        .map_err(|e| map_io_err(e, &rel))?;
    let kind = if meta.is_dir() {
        "directory"
    } else if meta.is_symlink() {
        "symlink"
    } else if meta.is_file() {
        "file"
    } else {
        "other"
    };
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.into_std().duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|d| DateTime::<Utc>::from_timestamp(d.as_secs() as i64, 0))
        .map(|dt| dt.to_rfc3339());

    #[cfg(unix)]
    let link_count: Option<u64> = {
        use cap_std::fs::MetadataExt;
        Some(meta.nlink())
    };
    #[cfg(not(unix))]
    let link_count: Option<u64> = None;

    Ok(json!({
        "path": rel,
        "kind": kind,
        "size": meta.len(),
        "modified": modified,
        "link_count": link_count,
    })
    .to_string())
}

fn run_write_file(
    dir: &Dir,
    args: &Value,
    approved: Option<&FilePreview>,
) -> Result<String, FileToolError> {
    let rel_raw = req_str(args, "path")?;
    check_relative_path(rel_raw)?;
    let rel = normalize_rel_slashes(rel_raw);
    let content = req_str(args, "content")?;
    if content.len() > MAX_FILE_READ_BYTES as usize {
        return Err(FileToolError::FileTooLarge { rel_path: rel });
    }

    if let Ok(sym_meta) = dir.symlink_metadata(&rel) {
        if sym_meta.is_symlink() {
            // Verify symlink target stays inside the confined directory.
            dir.metadata(&rel).map_err(|e| map_io_err(e, &rel))?;
        }
    }

    let replacing = match approved {
        Some(prev) => {
            if let Some(expected_sha) = prev.base_sha256 {
                let (_, current_sha) = read_utf8_capped(dir, &rel)?;
                if current_sha != expected_sha {
                    return Err(FileToolError::ChangedSincePreview { rel_path: rel });
                }
                true
            } else {
                // Approved as NewFile: refuse if a file appeared in the meantime.
                if dir.symlink_metadata(&rel).is_ok() {
                    return Err(FileToolError::AlreadyExists { rel_path: rel });
                }
                false
            }
        }
        None => dir.symlink_metadata(&rel).is_ok(),
    };

    atomic_write(dir, &rel, content.as_bytes(), replacing)?;
    Ok(format!("Wrote {} bytes to `{rel}`.", content.len()))
}

fn run_edit_file(
    dir: &Dir,
    args: &Value,
    approved: Option<&FilePreview>,
) -> Result<String, FileToolError> {
    let rel_raw = req_str(args, "path")?;
    check_relative_path(rel_raw)?;
    let rel = normalize_rel_slashes(rel_raw);
    let edits = parse_edits(args)?;
    let (existing, current_sha) = read_utf8_capped(dir, &rel)?;

    if let Some(expected_sha) = approved.and_then(|p| p.base_sha256) {
        if current_sha != expected_sha {
            return Err(FileToolError::ChangedSincePreview { rel_path: rel });
        }
    }

    let updated = apply_edits(&existing, &edits).map_err(|e| map_edit_err(&rel, e))?;
    atomic_write(dir, &rel, updated.as_bytes(), true)?;
    Ok(format!("Applied {} edit(s) to `{rel}`.", edits.len()))
}

fn atomic_write(dir: &Dir, rel: &str, bytes: &[u8], replacing: bool) -> Result<(), FileToolError> {
    let path = Path::new(rel);
    let file_name =
        path.file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| FileToolError::InvalidPath {
                rel_path: rel.to_string(),
            })?;
    let parent_rel = path.parent().and_then(|p| p.to_str()).unwrap_or("");
    let parent_dir = if parent_rel.is_empty() || parent_rel == "." {
        dir.try_clone().map_err(|e| map_io_err(e, rel))?
    } else {
        dir.open_dir(parent_rel).map_err(|e| map_io_err(e, rel))?
    };

    // A replaced file keeps its permissions (a 0600 secret stays private, a
    // 0755 script stays executable). Read through a link, as `edit_file` reads
    // the content. A new file keeps the default. Elsewhere the only kept bit
    // is read-only, and a read-only file is refused rather than replaced.
    let keep_permissions = if replacing {
        parent_dir.metadata(file_name).ok().map(|m| m.permissions())
    } else {
        None
    };
    if !cfg!(unix) && keep_permissions.as_ref().is_some_and(|p| p.readonly()) {
        return Err(map_io_err(
            std::io::Error::from(std::io::ErrorKind::PermissionDenied),
            rel,
        ));
    }
    let keep_permissions = keep_permissions.filter(|_| cfg!(unix));

    let tmp_name = format!(".{file_name}.tc-tmp-{}", Uuid::new_v4().simple());
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    let mut tmp = parent_dir
        .open_with(&tmp_name, &opts)
        .map_err(|e| map_io_err(e, rel))?;
    // Set the mode before writing, so the bytes of a private file never sit
    // in a more open temporary file.
    let written = keep_permissions
        .map_or(Ok(()), |p| tmp.set_permissions(p))
        .and_then(|()| tmp.write_all(bytes))
        .and_then(|()| tmp.sync_all());
    if let Err(e) = written {
        drop(tmp);
        let _ = parent_dir.remove_file(&tmp_name);
        return Err(map_io_err(e, rel));
    }
    drop(tmp);

    let commit_res = if replacing {
        parent_dir.rename(&tmp_name, &parent_dir, file_name)
    } else {
        // Exclusive create: `hard_link` fails with AlreadyExists if target exists.
        let link_res = parent_dir.hard_link(&tmp_name, &parent_dir, file_name);
        let _ = parent_dir.remove_file(&tmp_name);
        link_res
    };

    if let Err(e) = commit_res {
        let _ = parent_dir.remove_file(&tmp_name);
        return Err(map_io_err(e, rel));
    }
    Ok(())
}

fn run_create_directory(dir: &Dir, args: &Value) -> Result<String, FileToolError> {
    let rel_raw = req_str(args, "path")?;
    check_relative_path(rel_raw)?;
    let rel = normalize_rel_slashes(rel_raw);
    dir.create_dir_all(&rel).map_err(|e| map_io_err(e, &rel))?;
    Ok(format!("Created directory `{rel}`."))
}

fn run_move_file(dir: &Dir, args: &Value) -> Result<String, FileToolError> {
    let from_raw = req_str(args, "from")?;
    let to_raw = req_str(args, "to")?;
    check_relative_path(from_raw)?;
    check_relative_path(to_raw)?;
    let from = normalize_rel_slashes(from_raw);
    let to = normalize_rel_slashes(to_raw);
    if dir.symlink_metadata(&to).is_ok() {
        return Err(FileToolError::AlreadyExists { rel_path: to });
    }
    dir.rename(&from, dir, &to)
        .map_err(|e| map_io_err(e, &from))?;
    Ok(format!("Moved `{from}` to `{to}`."))
}

#[cfg(test)]
#[path = "files_tests.rs"]
mod tests;
