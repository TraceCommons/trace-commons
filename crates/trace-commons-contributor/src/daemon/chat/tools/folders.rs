//! User-picked folder management for Gateway Chat local file tools.
//!
//! Path containment checks use case-insensitive comparison on macOS and Windows
//! (matching opencode's `permission/policy.ts`, MIT) and exact comparison on
//! other platforms.

use std::fs;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Maximum number of folders a user may configure for Chat file tools.
pub const MAX_CHAT_TOOL_FOLDERS: usize = 16;

/// One folder picked by the user in Settings for Gateway Chat file tools.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatToolFolder {
    pub id: Uuid,
    pub display_name: String,
    pub path: PathBuf,
}

/// Content-free folder validation error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderError {
    NotAbsolute,
    NotFoundOrNotDir,
    FilesystemRoot,
    HomeFolder,
    ForbiddenOverlap,
    TooManyFolders,
    InvalidPatch,
}

impl FolderError {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::NotAbsolute => "chat-folder-not-absolute",
            Self::NotFoundOrNotDir => "chat-folder-not-directory",
            Self::FilesystemRoot => "chat-folder-root-refused",
            Self::HomeFolder => "chat-folder-home-refused",
            Self::ForbiddenOverlap => "chat-folder-forbidden-overlap",
            Self::TooManyFolders => "chat-folder-limit-reached",
            Self::InvalidPatch => "chat-folder-invalid",
        }
    }
}

/// Short opaque identifier exposed to the model (first 8 lowercase hex chars of
/// the UUID). The model never sees or sends absolute paths.
#[must_use]
pub fn short_id(id: Uuid) -> String {
    let hex = id.simple().to_string();
    hex[..8].to_string()
}

/// Look up a configured folder by its 8-char `short_id` (or full UUID string).
#[must_use]
pub fn resolve<'a>(folders: &'a [ChatToolFolder], short: &str) -> Option<&'a ChatToolFolder> {
    let trimmed = short.trim();
    if trimmed.is_empty() {
        return None;
    }
    folders
        .iter()
        .find(|f| short_id(f.id).eq_ignore_ascii_case(trimmed) || f.id.to_string() == trimmed)
}

/// Canonicalize `path` and enforce confinement invariants:
/// - must be absolute;
/// - must exist and be a directory;
/// - must not be a filesystem root (`/` or `C:\`);
/// - must not be the home folder itself (a folder inside it is fine);
/// - must not equal, contain, or lie inside any path in `forbidden`.
pub fn validate_new_folder(path: &Path, forbidden: &[PathBuf]) -> Result<PathBuf, FolderError> {
    if !path.is_absolute() {
        return Err(FolderError::NotAbsolute);
    }
    let canon = fs::canonicalize(path).map_err(|_| FolderError::NotFoundOrNotDir)?;
    let meta = fs::metadata(&canon).map_err(|_| FolderError::NotFoundOrNotDir)?;
    if !meta.is_dir() {
        return Err(FolderError::NotFoundOrNotDir);
    }
    if is_filesystem_root(&canon) {
        return Err(FolderError::FilesystemRoot);
    }
    // Home usually overlaps the platform data dir below, but not when
    // XDG_DATA_HOME points elsewhere, so it is refused by name too.
    if let Some(home) = dirs::home_dir() {
        let home = fs::canonicalize(&home).unwrap_or(home);
        if normalized_components(&home) == normalized_components(&canon) {
            return Err(FolderError::HomeFolder);
        }
    }

    for forb in forbidden {
        let forb_canon = fs::canonicalize(forb).unwrap_or_else(|_| forb.clone());
        if paths_overlap(&canon, &forb_canon) {
            return Err(FolderError::ForbiddenOverlap);
        }
    }
    Ok(canon)
}

fn is_filesystem_root(path: &Path) -> bool {
    path.parent().is_none()
}

/// Return true if `a == b`, `a` is an ancestor of `b`, or `b` is an ancestor of `a`.
fn paths_overlap(a: &Path, b: &Path) -> bool {
    let ca = normalized_components(a);
    let cb = normalized_components(b);
    if ca.is_empty() || cb.is_empty() {
        return false;
    }
    ca.starts_with(&cb) || cb.starts_with(&ca)
}

fn normalized_components(path: &Path) -> Vec<String> {
    let case_insensitive = cfg!(any(target_os = "macos", target_os = "windows"));
    path.components()
        .filter_map(|c| match c {
            Component::Prefix(p) => {
                let s = p.as_os_str().to_string_lossy().into_owned();
                Some(if case_insensitive {
                    s.to_lowercase()
                } else {
                    s
                })
            }
            Component::RootDir => Some("/".to_string()),
            Component::Normal(n) => {
                let s = n.to_string_lossy().into_owned();
                Some(if case_insensitive {
                    s.to_lowercase()
                } else {
                    s
                })
            }
            Component::CurDir | Component::ParentDir => None,
        })
        .collect()
}

/// Directories a picked folder may not equal, contain, or lie inside: the
/// running daemon's own state dir (`state_dir`, which `--config-dir` can put
/// anywhere), the platform default state dir, and the platform data and
/// config dirs. `None` (the running daemon's state dir is not known) fails
/// closed with `ForbiddenOverlap`, so no folder can be added.
///
/// The parent of `state_dir` is not listed: with `--config-dir ~/tc-state`
/// it would be the home folder and refuse every folder in it. The default
/// state dir's parent is a platform data or config dir, listed on its own.
pub fn forbidden_dirs(state_dir: Option<&Path>) -> Result<Vec<PathBuf>, FolderError> {
    let state_dir = state_dir.ok_or(FolderError::ForbiddenOverlap)?;
    let mut dirs = vec![state_dir.to_path_buf()];
    if let Ok(store) = crate::config::ConfigStore::resolve_existing(None) {
        dirs.push(store.dir().to_path_buf());
    }
    for dir in [
        dirs::data_dir(),
        dirs::data_local_dir(),
        dirs::config_dir(),
        dirs::config_local_dir(),
    ]
    .into_iter()
    .flatten()
    {
        if !is_filesystem_root(&dir) {
            dirs.push(dir);
        }
    }
    Ok(dirs)
}

/// Merge a `chat_tool_folders` settings patch:
/// - `{"add": {"path": "..."}}`
/// - `{"remove": "<uuid>"}`
pub fn apply_patch(
    folders: &mut Vec<ChatToolFolder>,
    value: &serde_json::Value,
    forbidden: &[PathBuf],
) -> Result<(), &'static str> {
    let obj = value.as_object().ok_or(FolderError::InvalidPatch.label())?;
    let mut touched = false;

    if let Some(remove_val) = obj.get("remove") {
        touched = true;
        let id_str = remove_val
            .as_str()
            .ok_or(FolderError::InvalidPatch.label())?;
        let id = Uuid::parse_str(id_str).map_err(|_| FolderError::InvalidPatch.label())?;
        folders.retain(|f| f.id != id);
    }

    if let Some(add_val) = obj.get("add") {
        touched = true;
        let add_obj = add_val
            .as_object()
            .ok_or(FolderError::InvalidPatch.label())?;
        let path_str = add_obj
            .get("path")
            .and_then(|v| v.as_str())
            .ok_or(FolderError::InvalidPatch.label())?;
        let canon = validate_new_folder(Path::new(path_str), forbidden).map_err(|e| e.label())?;
        let already_present = folders.iter().any(|f| {
            let existing = fs::canonicalize(&f.path).unwrap_or_else(|_| f.path.clone());
            normalized_components(&existing) == normalized_components(&canon)
        });
        if !already_present {
            if folders.len() >= MAX_CHAT_TOOL_FOLDERS {
                return Err(FolderError::TooManyFolders.label());
            }
            let display_name = canon
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| "Folder".to_string());
            folders.push(ChatToolFolder {
                id: Uuid::new_v4(),
                display_name,
                path: canon,
            });
        }
    }

    if !touched {
        return Err(FolderError::InvalidPatch.label());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The home folder itself is refused even with nothing else forbidden.
    #[test]
    fn the_home_folder_itself_is_refused() {
        let home = dirs::home_dir().expect("home dir");
        assert_eq!(
            validate_new_folder(&home, &[]),
            Err(FolderError::HomeFolder)
        );
    }

    /// The daemon may run on a state dir other than the platform default
    /// (`--config-dir`). Picking a folder that holds it must be refused
    /// through both settings paths, and an add with no known state dir is
    /// refused outright.
    #[test]
    fn folder_holding_the_running_daemons_state_dir_is_refused() {
        use crate::daemon::ipc::{DaemonShared, Request, handle_request};

        let base = tempfile::tempdir().unwrap();
        let state = base.path().join("tc-state");
        let sibling = base.path().join("work");
        fs::create_dir_all(&sibling).unwrap();
        let store = crate::config::ConfigStore::open(state.clone()).unwrap();
        let shared = DaemonShared::load(store).unwrap();
        let call = |method: &str, path: &Path| {
            handle_request(
                &shared,
                &Request {
                    id: 1,
                    method: method.to_string(),
                    params: serde_json::json!({
                        "chat_tool_folders": { "add": { "path": path } }
                    }),
                },
            )
        };

        for method in ["preview_settings", "set_settings"] {
            for refused in [base.path(), state.as_path()] {
                let resp = call(method, refused);
                assert_eq!(
                    resp.error.as_ref().map(|e| e.message.as_str()),
                    Some(FolderError::ForbiddenOverlap.label()),
                    "{method} {refused:?}"
                );
            }
        }
        assert!(forbidden_dirs(Some(&state)).unwrap().contains(&state));
        assert_eq!(forbidden_dirs(None), Err(FolderError::ForbiddenOverlap));
        // A sibling of the state dir is still accepted. Not on Windows, where
        // the temp dir lies inside %LOCALAPPDATA%, itself forbidden.
        #[cfg(not(windows))]
        assert!(call("set_settings", &sibling).error.is_none());

        // No state dir known: an add is refused, a remove still works.
        let mut settings = crate::daemon::settings::DaemonSettings::default();
        assert_eq!(
            crate::daemon::settings::apply_settings_object(
                &mut settings,
                &serde_json::json!({ "chat_tool_folders": { "add": { "path": sibling } } }),
            ),
            Err(FolderError::ForbiddenOverlap.label())
        );
        assert!(
            crate::daemon::settings::apply_settings_object(
                &mut settings,
                &serde_json::json!({
                    "chat_tool_folders": { "remove": "00000000-0000-0000-0000-000000000000" }
                }),
            )
            .is_ok()
        );
    }

    #[test]
    fn validate_new_folder_refuses_state_dir_overlap_and_root() {
        let base = tempfile::tempdir().unwrap();
        let state_dir = base.path().join("state");
        let state_child = state_dir.join("nested");
        let sibling = base.path().join("workspace");
        fs::create_dir_all(&state_child).unwrap();
        fs::create_dir_all(&sibling).unwrap();

        let forbidden = vec![state_dir.clone()];

        // Filesystem root is refused.
        #[cfg(unix)]
        assert_eq!(
            validate_new_folder(Path::new("/"), &forbidden),
            Err(FolderError::FilesystemRoot)
        );
        #[cfg(windows)]
        assert_eq!(
            validate_new_folder(Path::new(r"C:\"), &forbidden),
            Err(FolderError::FilesystemRoot)
        );

        // State dir itself, its parent, and its child are each refused.
        assert_eq!(
            validate_new_folder(&state_dir, &forbidden),
            Err(FolderError::ForbiddenOverlap)
        );
        assert_eq!(
            validate_new_folder(base.path(), &forbidden),
            Err(FolderError::ForbiddenOverlap)
        );
        assert_eq!(
            validate_new_folder(&state_child, &forbidden),
            Err(FolderError::ForbiddenOverlap)
        );

        // Sibling folder is accepted.
        let ok = validate_new_folder(&sibling, &forbidden).unwrap();
        assert_eq!(ok, fs::canonicalize(&sibling).unwrap());

        // Relative path is refused.
        assert_eq!(
            validate_new_folder(Path::new("relative/dir"), &forbidden),
            Err(FolderError::NotAbsolute)
        );

        // Symlink to state dir is refused once canonicalized.
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let link = base.path().join("link-to-state");
            symlink(&state_dir, &link).unwrap();
            assert_eq!(
                validate_new_folder(&link, &forbidden),
                Err(FolderError::ForbiddenOverlap)
            );
        }

        // Case-insensitive overlap check on macOS and Windows.
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        {
            let upper = base.path().join("STATE");
            assert_eq!(
                validate_new_folder(&upper, &forbidden),
                Err(FolderError::ForbiddenOverlap)
            );
        }
    }
}
