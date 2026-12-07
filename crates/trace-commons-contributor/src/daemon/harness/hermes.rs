//! Persistent Hermes Agent / Hermes Gateway routing and NEAR AI plugin pack installer.
//!
//! The user's `config.yaml` remains Hermes's schema; a private adjacent receipt
//! records only the slots this connection changed so Disconnect restores the
//! exact previous settings. `.env` and messaging platform credentials are never
//! read, copied, or modified.

use super::*;
use crate::managed::models::ChatModel;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io::{Read, Write};

pub(crate) const ID: &str = "hermes";
pub(crate) const ROLLOUT_FLAG: &str = "hermes_integration";
pub(crate) const ERR_FEATURE_DISABLED: &str = "hermes-feature-disabled";
const PROVIDER: &str = crate::channel::STATE_DIR_NAME;
const LIMIT: usize = 1024 * 1024;
const CONFIG_FILE: &str = "config.yaml";

const PLUGIN_YAML: &str =
    include_str!("../../../../../integrations/hermes-near-ai/plugins/near-ai/plugin.yaml");
const PLUGIN_INIT_PY: &str =
    include_str!("../../../../../integrations/hermes-near-ai/plugins/near-ai/__init__.py");
const SKILL_MD: &str =
    include_str!("../../../../../integrations/hermes-near-ai/skills/near-ai/SKILL.md");
const SOUL_MD: &str = include_str!("../../../../../integrations/hermes-near-ai/SOUL.md");

pub(super) struct Context {
    pub models: Vec<ChatModel>,
    pub profile: Option<String>,
}

fn receipt_name_for(channel_state_dir: &str) -> String {
    format!(".{channel_state_dir}-hermes-routing.json")
}

fn receipt_name() -> String {
    receipt_name_for(PROVIDER)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Slot {
    path: Vec<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_value"
    )]
    before: Option<Value>,
    installed: Value,
}

fn present_value<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Value>, D::Error> {
    Value::deserialize(deserializer).map(Some)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    version: u32,
    slots: Vec<Slot>,
    containers: Vec<Vec<String>>,
}

pub(super) struct HermesEdit {
    pub path: PathBuf,
    pub changes: Vec<String>,
    pub occupied: Vec<(String, String)>,
    existing: Option<String>,
    contents: String,
    receipt_path: PathBuf,
    receipt_before: Option<String>,
    receipt_after: Option<String>,
    other_channel_receipt: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PackStatus {
    pub plugin_installed: bool,
    pub skill_installed: bool,
    pub soul_present: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InstallReport {
    pub target_dir: PathBuf,
    pub plugin_path: PathBuf,
    pub skill_path: PathBuf,
    pub soul_path: Option<PathBuf>,
    pub soul_written: bool,
    pub soul_skipped_existing: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HermesStatus {
    pub binary_found: bool,
    pub hermes_home: Option<PathBuf>,
    pub hermes_home_exists: bool,
    pub config_path: Option<PathBuf>,
    pub config_exists: bool,
    pub wired: bool,
    pub profiles: Vec<String>,
    pub pack: PackStatus,
}

#[cfg(test)]
thread_local! {
    static TEST_DIRECTORY: std::cell::RefCell<Option<PathBuf>> =
        const { std::cell::RefCell::new(None) };
}

/// Resolve the default Hermes home directory:
/// - `$HERMES_HOME` if set and absolute
/// - On Windows: `%LOCALAPPDATA%\hermes` (or `%USERPROFILE%\.hermes` if only that exists)
/// - On macOS/Linux: `~/.hermes`
pub(crate) fn directory() -> Option<PathBuf> {
    #[cfg(test)]
    return TEST_DIRECTORY.with(|p| p.borrow().clone());
    #[cfg(not(test))]
    {
        if let Some(env_home) = std::env::var_os("HERMES_HOME")
            && !env_home.is_empty()
        {
            let path = PathBuf::from(env_home);
            if path.is_absolute() {
                return Some(path);
            }
            return None;
        }
        #[cfg(windows)]
        {
            let local_app = dirs::data_local_dir().map(|d| d.join("hermes"));
            let dot_home = dirs::home_dir().map(|d| d.join(".hermes"));
            if let Some(ref p) = local_app
                && p.is_dir()
            {
                return local_app;
            }
            if let Some(ref p) = dot_home
                && p.is_dir()
            {
                return dot_home;
            }
            local_app.or(dot_home)
        }
        #[cfg(not(windows))]
        {
            Some(dirs::home_dir()?.join(".hermes"))
        }
    }
}

/// Validate a Hermes profile name (alphanumeric, `-`, `_`, 1..=64 bytes).
pub(crate) fn valid_profile_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Resolve either the default `HERMES_HOME` or `<HERMES_HOME>/profiles/<profile>`.
pub(crate) fn profile_directory(profile: Option<&str>) -> Result<PathBuf, &'static str> {
    let base = directory().ok_or("hermes-home-unavailable")?;
    match profile {
        None => Ok(base),
        Some(name) => {
            if !valid_profile_name(name) {
                return Err("hermes-profile-invalid");
            }
            Ok(base.join("profiles").join(name))
        }
    }
}

/// List valid named profiles under `<HERMES_HOME>/profiles/`.
pub(crate) fn discover_profiles(home: &Path) -> Vec<String> {
    let profiles_dir = home.join("profiles");
    let Ok(entries) = std::fs::read_dir(profiles_dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|entry| {
            let meta = std::fs::symlink_metadata(entry.path()).ok()?;
            if !meta.is_dir() || meta.file_type().is_symlink() {
                return None;
            }
            let name = entry.file_name().to_str()?.to_owned();
            valid_profile_name(&name).then_some(name)
        })
        .collect();
    names.sort();
    names
}

pub(crate) fn pack_status(target_dir: &Path) -> PackStatus {
    let plugin_dir = target_dir.join("plugins").join("near-ai");
    let skill_file = target_dir.join("skills").join("near-ai").join("SKILL.md");
    let soul_file = target_dir.join("SOUL.md");
    PackStatus {
        plugin_installed: plugin_dir.join("plugin.yaml").is_file()
            && plugin_dir.join("__init__.py").is_file(),
        skill_installed: skill_file.is_file(),
        soul_present: soul_file.is_file(),
    }
}

/// Install the embedded NEAR AI Hermes plugin, skill, and optional `SOUL.md` into `target_dir`.
pub(crate) fn install_pack(
    target_dir: &Path,
    with_soul: bool,
    force_soul: bool,
) -> anyhow::Result<InstallReport> {
    let plugin_dir = target_dir.join("plugins").join("near-ai");
    let skill_dir = target_dir.join("skills").join("near-ai");
    std::fs::create_dir_all(&plugin_dir)?;
    std::fs::create_dir_all(&skill_dir)?;

    atomic_write(&plugin_dir.join("plugin.yaml"), PLUGIN_YAML.as_bytes())?;
    atomic_write(&plugin_dir.join("__init__.py"), PLUGIN_INIT_PY.as_bytes())?;
    let skill_path = skill_dir.join("SKILL.md");
    atomic_write(&skill_path, SKILL_MD.as_bytes())?;

    let mut soul_path = None;
    let mut soul_written = false;
    let mut soul_skipped_existing = false;
    if with_soul {
        let path = target_dir.join("SOUL.md");
        if path.exists() && !force_soul {
            soul_skipped_existing = true;
            soul_path = Some(path);
        } else {
            atomic_write(&path, SOUL_MD.as_bytes())?;
            soul_written = true;
            soul_path = Some(path);
        }
    }

    Ok(InstallReport {
        target_dir: target_dir.to_path_buf(),
        plugin_path: plugin_dir,
        skill_path,
        soul_path,
        soul_written,
        soul_skipped_existing,
    })
}

pub(crate) fn status(profile: Option<&str>) -> Result<HermesStatus, &'static str> {
    let base = directory();
    let target = match profile {
        Some(name) => Some(profile_directory(Some(name))?),
        None => base.clone(),
    };
    let config = target.as_deref().map(|d| d.join(CONFIG_FILE));
    let value = config
        .as_deref()
        .and_then(|p| read(p).ok())
        .flatten()
        .and_then(|s| root(Some(&s)).ok());
    let held = target
        .as_ref()
        .is_some_and(|p| p.join(receipt_name()).exists());
    let wired = held || value.as_ref().is_some_and(|v| routed(v, None));
    let profiles = base.as_deref().map(discover_profiles).unwrap_or_default();
    let pack = target.as_deref().map(pack_status).unwrap_or(PackStatus {
        plugin_installed: false,
        skill_installed: false,
        soul_present: false,
    });
    Ok(HermesStatus {
        binary_found: native_installed(),
        hermes_home_exists: target.as_deref().is_some_and(Path::is_dir),
        config_exists: config.as_deref().is_some_and(Path::is_file),
        hermes_home: target,
        config_path: config,
        wired,
        profiles,
        pack,
    })
}

/// Environment variables stripped from isolated `near-ai hermes launch` children
/// so third-party keys never leak into a NEAR AI Private AI session.
const ISOLATED_STRIP_ENV: &[&str] = &[
    "HERMES_HOME",
    "OPENAI_API_KEY",
    "OPENAI_BASE_URL",
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_BASE_URL",
    "OPENROUTER_API_KEY",
    "NEARAI_API_KEY",
    "NEAR_AI_SESSION_API_KEY",
    "CUSTOM_PROVIDER_API_KEY",
];

/// Prepare an isolated `HERMES_HOME` wired to the local IronWire NEAR AI proxy,
/// pre-seeded with `config.yaml`, the NEAR AI Hermes plugin, skill, and optional `SOUL.md`.
pub(crate) fn prepare_isolated_home(
    isolated_root: &Path,
    port: u16,
    model: &str,
    with_soul: bool,
) -> anyhow::Result<InstallReport> {
    if model.is_empty() || model.len() > 256 {
        anyhow::bail!("hermes-model-invalid");
    }
    std::fs::create_dir_all(isolated_root)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(isolated_root, std::fs::Permissions::from_mode(0o700))?;
    }
    let url = endpoint::openai_url(port, None);
    let config = json!({
        "model": {
            "provider": "custom",
            "base_url": &url,
            "api_mode": "chat_completions",
            "default": model,
        },
        "providers": {
            "custom": {
                "base_url": &url,
                "api_key": format!("{PROVIDER}-local"),
                "transport": "chat_completions",
            }
        }
    });
    let yaml = serde_norway::to_string(&config)?;
    atomic_private(&isolated_root.join(CONFIG_FILE), yaml.as_bytes())?;
    install_pack(isolated_root, with_soul, false)
}

/// Build an isolated `hermes` process command pinned to `isolated_root` as `HERMES_HOME`.
pub(crate) fn isolated_command(
    binary: &Path,
    isolated_root: &Path,
    cwd: &Path,
    extra_args: &[String],
) -> std::process::Command {
    let mut cmd = std::process::Command::new(binary);
    cmd.current_dir(cwd);
    for key in ISOLATED_STRIP_ENV {
        cmd.env_remove(key);
    }
    cmd.env("HERMES_HOME", isolated_root);
    cmd.args(extra_args);
    cmd
}

pub(crate) fn rollout_enabled(shared: &DaemonShared) -> bool {
    shared.feature_flags.snapshot().is_enabled(ROLLOUT_FLAG)
}

pub(crate) fn handle_status(shared: &DaemonShared, req: &Request) -> Response {
    if !rollout_enabled(shared) {
        return Response::err(req.id, ERR_UNAVAILABLE, ERR_FEATURE_DISABLED);
    }
    handle_status_inner(req)
}

fn handle_status_inner(req: &Request) -> Response {
    let profile = match req.params.get("profile") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.as_str()),
        Some(_) => return Response::err(req.id, ERR_BAD_PARAMS, "hermes-profile-invalid"),
    };
    match status(profile) {
        Ok(st) => Response::ok(
            req.id,
            serde_json::to_value(st).unwrap_or_else(|_| json!({})),
        ),
        Err(code) => Response::err(req.id, ERR_BAD_PARAMS, code),
    }
}

pub(crate) fn handle_install_plugin(shared: &DaemonShared, req: &Request) -> Response {
    if !rollout_enabled(shared) {
        return Response::err(req.id, ERR_UNAVAILABLE, ERR_FEATURE_DISABLED);
    }
    handle_install_plugin_inner(req)
}

fn handle_install_plugin_inner(req: &Request) -> Response {
    let profile = match req.params.get("profile") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.as_str()),
        Some(_) => return Response::err(req.id, ERR_BAD_PARAMS, "hermes-profile-invalid"),
    };
    let with_soul = req
        .params
        .get("with_soul")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let force_soul = req
        .params
        .get("force_soul")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let target = match profile_directory(profile) {
        Ok(dir) => dir,
        Err(code) => return Response::err(req.id, ERR_BAD_PARAMS, code),
    };
    match install_pack(&target, with_soul, force_soul) {
        Ok(report) => Response::ok(
            req.id,
            serde_json::to_value(report).unwrap_or_else(|_| json!({})),
        ),
        Err(_) => Response::err(req.id, ERR_UNAVAILABLE, "hermes-plugin-install-failed"),
    }
}

fn config_path(dir: &Path) -> PathBuf {
    dir.join(CONFIG_FILE)
}

fn read(path: &Path) -> Result<Option<String>, PlanOutcome> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() && meta.len() <= LIMIT as u64 => {
            let file = std::fs::File::open(path).map_err(|_| PlanOutcome::Unparseable)?;
            let mut body = String::new();
            file.take(LIMIT as u64 + 1)
                .read_to_string(&mut body)
                .map_err(|_| PlanOutcome::Unparseable)?;
            if body.len() > LIMIT {
                return Err(PlanOutcome::Unparseable);
            }
            Ok(Some(body))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        _ => Err(PlanOutcome::Unparseable),
    }
}

fn root(text: Option<&str>) -> Result<Value, PlanOutcome> {
    match text {
        None => Ok(json!({})),
        Some(text) if text.trim().is_empty() => Ok(json!({})),
        Some(text) => serde_norway::from_str::<Value>(text)
            .ok()
            .filter(Value::is_object)
            .ok_or(PlanOutcome::Unparseable),
    }
}

fn at<'a>(root: &'a Value, path: &[String]) -> Option<&'a Value> {
    path.iter().try_fold(root, |value, key| value.get(key))
}

fn put(root: &mut Value, path: &[String], value: Option<Value>) -> Result<(), PlanOutcome> {
    let (key, parents) = path.split_last().ok_or(PlanOutcome::Unparseable)?;
    let mut parent = root;
    for segment in parents {
        let object = parent.as_object_mut().ok_or(PlanOutcome::Unparseable)?;
        parent = object.entry(segment).or_insert_with(|| json!({}));
    }
    let object = parent.as_object_mut().ok_or(PlanOutcome::Unparseable)?;
    match value {
        Some(value) => {
            object.insert(key.clone(), value);
        }
        None => {
            object.remove(key);
        }
    }
    Ok(())
}

fn path(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|s| (*s).to_owned()).collect()
}

fn add(
    root: &mut Value,
    receipt: &mut Receipt,
    path: Vec<String>,
    value: Value,
) -> Result<(), PlanOutcome> {
    for length in 1..path.len() {
        let prefix = path[..length].to_vec();
        if at(root, &prefix).is_none() && !receipt.containers.contains(&prefix) {
            receipt.containers.push(prefix);
        }
    }
    let before = at(root, &path).cloned();
    put(root, &path, Some(value.clone()))?;
    receipt.slots.push(Slot {
        path,
        before,
        installed: value,
    });
    Ok(())
}

fn allowed_slot(p: &[String]) -> bool {
    matches!(
        p.iter().map(String::as_str).collect::<Vec<_>>().as_slice(),
        ["model", "provider"]
            | ["model", "base_url"]
            | ["model", "api_mode"]
            | ["model", "default"]
            | ["providers", "custom", "base_url"]
            | ["providers", "custom", "api_key"]
            | ["providers", "custom", "transport"]
    )
}

fn valid_receipt(receipt: &Receipt) -> bool {
    if receipt.version != 1 || receipt.slots.is_empty() {
        return false;
    }
    receipt.slots.iter().all(|slot| allowed_slot(&slot.path))
        && receipt.containers.iter().all(|container| {
            receipt
                .slots
                .iter()
                .any(|slot| slot.path.starts_with(container) && slot.path.len() > container.len())
        })
}

fn receipt(text: Option<&str>) -> Result<Option<Receipt>, PlanOutcome> {
    text.map(|text| {
        serde_json::from_str::<Receipt>(text)
            .ok()
            .filter(valid_receipt)
            .ok_or(PlanOutcome::Unparseable)
    })
    .transpose()
}

fn routed(root: &Value, port: Option<u16>) -> bool {
    if root
        .get("model")
        .and_then(|m| m.get("provider"))
        .and_then(Value::as_str)
        != Some("custom")
    {
        return false;
    }
    [
        root.get("model").and_then(|m| m.get("base_url")),
        root.get("providers")
            .and_then(|p| p.get("custom"))
            .and_then(|c| c.get("base_url")),
    ]
    .into_iter()
    .flatten()
    .any(|value| {
        value
            .as_str()
            .and_then(endpoint::parse_openai)
            .is_some_and(|url| port.is_none_or(|p| p == url.port))
    })
}

pub(super) fn tool() -> tools::Tool {
    let dir = directory();
    let config = dir.as_deref().map(config_path);
    let value = config
        .as_deref()
        .and_then(|p| read(p).ok())
        .flatten()
        .and_then(|s| root(Some(&s)).ok());
    let held = dir
        .as_ref()
        .is_some_and(|p| p.join(receipt_name()).exists());
    tools::Tool {
        id: ID.into(),
        name: "Hermes".into(),
        installed: dir.as_deref().is_some_and(Path::is_dir) || native_installed(),
        wired: held || value.as_ref().is_some_and(|v| routed(v, None)),
        config_path: config,
        connect_command: String::new(),
    }
}

pub(super) fn connected(config: &Path, port: Option<u16>) -> bool {
    port.is_some()
        && read(config)
            .ok()
            .flatten()
            .and_then(|s| root(Some(&s)).ok())
            .is_some_and(|v| routed(&v, port))
}

fn native_installed() -> bool {
    #[cfg(test)]
    return false;
    #[cfg(not(test))]
    tools::on_path(ID)
}

impl HermesEdit {
    pub(super) fn plan(
        port: Option<u16>,
        context: Option<&Context>,
        profile: Option<&str>,
    ) -> Result<Self, PlanOutcome> {
        let profile = profile.or_else(|| context.and_then(|c| c.profile.as_deref()));
        let dir = profile_directory(profile).map_err(|_| PlanOutcome::NoConfigPath)?;
        Self::plan_in(&dir, port, context)
    }

    pub(super) fn plan_in(
        dir: &Path,
        port: Option<u16>,
        context: Option<&Context>,
    ) -> Result<Self, PlanOutcome> {
        let config = config_path(dir);
        let receipt_path = dir.join(receipt_name());
        let existing = read(&config)?;
        let receipt_before = read(&receipt_path)?;
        let mut value = root(existing.as_deref())?;
        let saved = receipt(receipt_before.as_deref())?;
        let mut edit = Self {
            path: config,
            changes: vec![],
            occupied: vec![],
            existing,
            contents: String::new(),
            receipt_path,
            receipt_before,
            receipt_after: None,
            other_channel_receipt: None,
        };

        match port {
            Some(port) => {
                let context = context.ok_or(PlanOutcome::ModelsUnavailable)?;
                let other_receipt =
                    dir.join(receipt_name_for(crate::channel::OTHER_STATE_DIR_NAME));
                if !absent(&other_receipt) {
                    edit.occupied.push((
                        "Hermes connection".into(),
                        "Another channel of this app already has a saved connection; disconnect it first"
                            .into(),
                    ));
                    edit.contents = edit.existing.clone().unwrap_or_default();
                    return Ok(edit);
                }
                edit.other_channel_receipt = Some(other_receipt);

                if saved.is_some() {
                    edit.occupied.push((
                        "Hermes connection".into(),
                        "Existing connection record; disconnect first".into(),
                    ));
                    edit.contents = edit.existing.clone().unwrap_or_default();
                    edit.receipt_after = edit.receipt_before.clone();
                    return Ok(edit);
                }

                let models: Vec<_> = context
                    .models
                    .iter()
                    .filter(|m| !m.id.is_empty() && m.id.len() <= 256)
                    .collect();
                let current_default = value
                    .get("model")
                    .and_then(|m| m.get("default"))
                    .and_then(Value::as_str);
                let chosen = models
                    .iter()
                    .find(|m| Some(m.id.as_str()) == current_default)
                    .copied()
                    .or_else(|| models.first().copied())
                    .ok_or(PlanOutcome::ModelsUnavailable)?;

                let url = endpoint::openai_url(port, None);
                let mut saved = Receipt {
                    version: 1,
                    slots: vec![],
                    containers: vec![],
                };
                add(
                    &mut value,
                    &mut saved,
                    path(&["model", "provider"]),
                    json!("custom"),
                )?;
                add(
                    &mut value,
                    &mut saved,
                    path(&["model", "base_url"]),
                    json!(&url),
                )?;
                add(
                    &mut value,
                    &mut saved,
                    path(&["model", "api_mode"]),
                    json!("chat_completions"),
                )?;
                add(
                    &mut value,
                    &mut saved,
                    path(&["model", "default"]),
                    json!(&chosen.id),
                )?;
                add(
                    &mut value,
                    &mut saved,
                    path(&["providers", "custom", "base_url"]),
                    json!(&url),
                )?;
                // Non-secret local placeholder; the shared IronWire proxy owns auth.
                add(
                    &mut value,
                    &mut saved,
                    path(&["providers", "custom", "api_key"]),
                    json!(format!("{PROVIDER}-local")),
                )?;
                add(
                    &mut value,
                    &mut saved,
                    path(&["providers", "custom", "transport"]),
                    json!("chat_completions"),
                )?;

                edit.changes = vec![
                    format!("Route Hermes custom provider to {url}"),
                    format!(
                        "Default model: {}; save previous provider settings for Disconnect",
                        chosen.id
                    ),
                ];
                edit.receipt_after = Some(
                    serde_json::to_string_pretty(&saved).map_err(|_| PlanOutcome::Unparseable)?,
                );
            }
            None => {
                let Some(saved) = saved else {
                    edit.contents = edit.existing.clone().unwrap_or_default();
                    return Ok(edit);
                };
                for slot in saved.slots.iter().rev() {
                    if at(&value, &slot.path) == Some(&slot.installed) {
                        put(&mut value, &slot.path, slot.before.clone())?;
                    }
                }
                for container in saved.containers.iter().rev() {
                    if at(&value, container)
                        .and_then(Value::as_object)
                        .is_some_and(serde_json::Map::is_empty)
                    {
                        put(&mut value, container, None)?;
                    }
                }
                edit.changes = vec!["Restore previous Hermes provider and model settings".into()];
                edit.receipt_after = None;
            }
        }

        edit.contents = serde_norway::to_string(&value).map_err(|_| PlanOutcome::Unparseable)?;
        Ok(edit)
    }

    pub(super) fn commit_if_unchanged(&self) -> Result<Option<PathBuf>, tools::CommitError> {
        let dir = self.path.parent().ok_or_else(|| {
            tools::CommitError::Io(std::io::Error::other("missing Hermes config directory"))
        })?;
        let _lock = commit_lock(dir).map_err(tools::CommitError::Io)?;
        let current = read(&self.path).map_err(|_| tools::CommitError::Changed)?;
        if current != self.existing {
            return Err(tools::CommitError::Changed);
        }
        let current_receipt = read(&self.receipt_path).map_err(|_| tools::CommitError::Changed)?;
        if current_receipt != self.receipt_before {
            return Err(tools::CommitError::Changed);
        }
        if let Some(other) = &self.other_channel_receipt
            && !absent(other)
        {
            return Err(tools::CommitError::Changed);
        }
        self.write(dir).map_err(tools::CommitError::Io)
    }

    fn write(&self, dir: &Path) -> std::io::Result<Option<PathBuf>> {
        let backup = self.path.with_extension("yaml.bak");
        let backup_path = match &self.existing {
            Some(existing) => private_create(&backup, existing.as_bytes())?.then_some(backup),
            None => None,
        };

        if let Some(after) = &self.receipt_after {
            atomic_private(&self.receipt_path, after.as_bytes())?;
        }
        atomic_private(&self.path, self.contents.as_bytes())?;
        if self.receipt_after.is_none() && self.receipt_before.is_some() {
            std::fs::remove_file(&self.receipt_path)?;
            sync_directory(dir)?;
        }
        Ok(backup_path)
    }
}

fn absent(path: &Path) -> bool {
    matches!(std::fs::symlink_metadata(path), Err(error) if error.kind() == std::io::ErrorKind::NotFound)
}

struct CommitLock(std::fs::File);

impl Drop for CommitLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

fn commit_lock(directory: &Path) -> std::io::Result<CommitLock> {
    std::fs::create_dir_all(directory)?;
    let path = directory.join(".hermes-routing.lock");
    private_create(&path, b"")?;
    let metadata = std::fs::symlink_metadata(&path)?;
    if !metadata.is_file() {
        return Err(std::io::Error::other("routing lock is not a regular file"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o077 != 0 {
            return Err(std::io::Error::other("routing lock is not private"));
        }
    }
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&path)?;
    file.try_lock()
        .map_err(|_| std::io::Error::other("routing configuration is busy"))?;
    Ok(CommitLock(file))
}

fn private_create(path: &Path, bytes: &[u8]) -> std::io::Result<bool> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    match options.open(path) {
        Ok(mut file) => {
            file.write_all(bytes)?;
            file.sync_all()?;
            Ok(true)
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(error) => Err(error),
    }
}

fn atomic_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| std::io::Error::other("missing parent directory"))?;
    crate::config::write_atomic_0600(dir, path, bytes).map_err(|error| {
        match error.root_cause().downcast_ref::<std::io::Error>() {
            Some(io) => io
                .raw_os_error()
                .map(std::io::Error::from_raw_os_error)
                .unwrap_or_else(|| io.kind().into()),
            None => std::io::Error::other("atomic write failed"),
        }
    })?;
    sync_directory(dir)
}

fn atomic_write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    atomic_private(path, bytes)
}

fn sync_directory(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        std::fs::File::open(dir)?.sync_all()?;
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_context() -> Context {
        Context {
            models: vec![ChatModel {
                id: "deepseek-ai/DeepSeek-V3.1".into(),
                name: Some("DeepSeek V3.1".into()),
                tier: None,
                context_length: Some(128_000),
                max_output_length: Some(16_384),
            }],
            profile: None,
        }
    }

    #[test]
    fn connect_and_disconnect_round_trip_preserves_existing_yaml_keys() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join(CONFIG_FILE);
        std::fs::write(
            &config,
            "model:\n  default: claude-sonnet-4\n  provider: openrouter\ntelegram:\n  enabled: true\n",
        )
        .unwrap();

        let connect = HermesEdit::plan_in(dir.path(), Some(4011), Some(&sample_context())).unwrap();
        assert!(!connect.changes.is_empty());
        assert!(connect.occupied.is_empty());
        connect.commit_if_unchanged().unwrap();

        assert!(connected(&config, Some(4011)));
        assert!(!connected(&config, Some(4012)));

        let after_connect = std::fs::read_to_string(&config).unwrap();
        let parsed: Value = serde_norway::from_str(&after_connect).unwrap();
        assert_eq!(parsed["model"]["provider"], "custom");
        assert_eq!(
            parsed["model"]["base_url"],
            "http://127.0.0.1:4011/openai/v1"
        );
        assert_eq!(parsed["model"]["api_mode"], "chat_completions");
        assert_eq!(parsed["model"]["default"], "deepseek-ai/DeepSeek-V3.1");
        assert_eq!(parsed["telegram"]["enabled"], true);

        let disconnect = HermesEdit::plan_in(dir.path(), None, None).unwrap();
        assert!(!disconnect.changes.is_empty());
        disconnect.commit_if_unchanged().unwrap();

        assert!(!connected(&config, Some(4011)));
        let after_disconnect = std::fs::read_to_string(&config).unwrap();
        let restored: Value = serde_norway::from_str(&after_disconnect).unwrap();
        assert_eq!(restored["model"]["default"], "claude-sonnet-4");
        assert_eq!(restored["model"]["provider"], "openrouter");
        assert!(restored["model"].get("base_url").is_none());
        assert!(restored.get("providers").is_none());
        assert_eq!(restored["telegram"]["enabled"], true);
        assert!(!dir.path().join(receipt_name()).exists());
    }

    #[test]
    fn unparseable_yaml_is_refused_without_touching_file() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join(CONFIG_FILE);
        std::fs::write(&config, "model: [unclosed\n").unwrap();

        let err = HermesEdit::plan_in(dir.path(), Some(4011), Some(&sample_context()))
            .err()
            .expect("invalid yaml must fail");
        assert_eq!(err, PlanOutcome::Unparseable);
    }

    #[test]
    fn install_pack_writes_plugin_skill_and_respects_existing_soul() {
        let dir = tempfile::tempdir().unwrap();
        let report = install_pack(dir.path(), true, false).unwrap();
        assert!(report.soul_written);
        assert!(!report.soul_skipped_existing);
        let st = pack_status(dir.path());
        assert!(st.plugin_installed);
        assert!(st.skill_installed);
        assert!(st.soul_present);

        // User customizes SOUL.md; reinstall without force must preserve it.
        let soul = dir.path().join("SOUL.md");
        std::fs::write(&soul, "# Custom User Soul\n").unwrap();
        let report2 = install_pack(dir.path(), true, false).unwrap();
        assert!(!report2.soul_written);
        assert!(report2.soul_skipped_existing);
        assert_eq!(
            std::fs::read_to_string(&soul).unwrap(),
            "# Custom User Soul\n"
        );
    }

    #[test]
    fn valid_profile_name_rejects_traversal() {
        assert!(valid_profile_name("coder"));
        assert!(valid_profile_name("my_bot-1"));
        assert!(!valid_profile_name(""));
        assert!(!valid_profile_name(".."));
        assert!(!valid_profile_name("a/b"));
    }

    #[test]
    fn other_channel_receipt_refuses_as_occupied() {
        let dir = tempfile::tempdir().unwrap();
        let other = dir
            .path()
            .join(receipt_name_for(crate::channel::OTHER_STATE_DIR_NAME));
        std::fs::write(&other, "{}").unwrap();

        let edit = HermesEdit::plan_in(dir.path(), Some(4011), Some(&sample_context())).unwrap();
        assert!(edit.changes.is_empty());
        assert_eq!(edit.occupied.len(), 1);
    }

    #[test]
    fn ipc_status_and_install_plugin_support_named_profiles() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("profiles").join("coder")).unwrap();
        TEST_DIRECTORY.with(|cell| *cell.borrow_mut() = Some(dir.path().to_path_buf()));

        let bad = handle_status_inner(&Request {
            id: 1,
            method: "hermes_status".into(),
            params: json!({ "profile": "../escape" }),
        });
        assert!(bad.error.is_some());

        let install = handle_install_plugin_inner(&Request {
            id: 2,
            method: "hermes_install_plugin".into(),
            params: json!({ "profile": "coder", "with_soul": true }),
        });
        let report = install.result.expect("install result");
        assert_eq!(report["soul_written"], true);

        let st = handle_status_inner(&Request {
            id: 3,
            method: "hermes_status".into(),
            params: json!({ "profile": "coder" }),
        });
        let body = st.result.expect("status result");
        assert_eq!(body["pack"]["plugin_installed"], true);
        assert_eq!(body["pack"]["skill_installed"], true);
        assert_eq!(body["pack"]["soul_present"], true);
        assert_eq!(body["profiles"], json!(["coder"]));

        TEST_DIRECTORY.with(|cell| *cell.borrow_mut() = None);
    }

    #[test]
    fn prepare_isolated_home_seeds_config_and_plugin_and_strips_env() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("isolated-hermes");
        let report = prepare_isolated_home(&home, 8463, "deepseek-ai/DeepSeek-V3.1", true).unwrap();
        assert!(report.soul_written);
        assert!(connected(&home.join(CONFIG_FILE), Some(8463)));
        assert!(pack_status(&home).plugin_installed);
        assert!(pack_status(&home).skill_installed);

        let cmd = isolated_command(
            Path::new("/usr/local/bin/hermes"),
            &home,
            dir.path(),
            &["chat".to_string()],
        );
        let envs: std::collections::HashMap<_, _> = cmd.get_envs().collect();
        assert_eq!(
            envs.get(std::ffi::OsStr::new("HERMES_HOME"))
                .copied()
                .flatten(),
            Some(home.as_os_str())
        );
        assert_eq!(
            envs.get(std::ffi::OsStr::new("OPENAI_API_KEY")).copied(),
            Some(None)
        );
    }
}
