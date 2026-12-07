//! CLI subcommands for Hermes Agent / Hermes Gateway integration (`near-ai hermes ...`).

use std::path::PathBuf;

use anyhow::{Result, bail};
use clap::{Args, Subcommand};
use serde_json::{Value, json};

use crate::config::ConfigStore;
use crate::daemon::{client, harness::hermes, ipc};
use crate::source::TraceSource;
use crate::source::hermes_db::{ChannelPolicy, HermesSource};

#[derive(Args)]
pub(super) struct HermesArgs {
    #[command(subcommand)]
    command: HermesCommand,
}

#[derive(Subcommand)]
enum HermesCommand {
    /// Inspect Hermes discovery, profiles, routing state, and NEAR AI plugin status
    Status {
        /// Optional named Hermes profile under ~/.hermes/profiles/<name>
        #[arg(long)]
        profile: Option<String>,
    },
    /// Install the bundled NEAR AI Hermes plugin, skill, and optional SOUL.md starter
    InstallPlugin {
        /// Optional named Hermes profile under ~/.hermes/profiles/<name>
        #[arg(long)]
        profile: Option<String>,
        /// Seed a NEAR AI Private AI SOUL.md if one does not already exist
        #[arg(long)]
        with_soul: bool,
        /// Overwrite an existing SOUL.md when used with --with-soul
        #[arg(long, requires = "with_soul")]
        force: bool,
    },
    /// Connect Hermes / Hermes Gateway to the running Near.ai Private AI proxy
    Connect {
        /// Optional named Hermes profile under ~/.hermes/profiles/<name>
        #[arg(long)]
        profile: Option<String>,
        /// Show the planned config.yaml changes without writing anything
        #[arg(long)]
        preview: bool,
    },
    /// Disconnect Hermes / Hermes Gateway and restore previous config.yaml settings
    Disconnect {
        /// Optional named Hermes profile under ~/.hermes/profiles/<name>
        #[arg(long)]
        profile: Option<String>,
        /// Show the planned config.yaml restoration without writing anything
        #[arg(long)]
        preview: bool,
    },
    /// Inspect local Hermes state.db sessions (CLI-only by default; messaging gateways excluded)
    Sessions {
        /// Optional named Hermes profile under ~/.hermes/profiles/<name>
        #[arg(long)]
        profile: Option<String>,
        /// Comma-separated channel allowlist (e.g. cli,telegram); omitted defaults to CLI-only
        #[arg(long)]
        allow_channels: Option<String>,
    },
    /// Launch Hermes in an isolated NEAR AI Private AI HERMES_HOME with plugin and skill pre-installed
    Launch {
        /// Optional isolated profile name under <config-dir>/managed-hermes/<name>
        #[arg(long, default_value = "default")]
        profile: String,
        /// Model ID served by the local NEAR AI Private AI proxy
        #[arg(long, default_value = "deepseek-ai/DeepSeek-V3.1")]
        model: String,
        /// Working directory for Hermes (defaults to current directory)
        #[arg(long)]
        cwd: Option<PathBuf>,
        /// Seed a NEAR AI Private AI SOUL.md if one does not already exist
        #[arg(long)]
        with_soul: bool,
        /// Extra arguments passed through to the `hermes` binary
        #[arg(last = true)]
        args: Vec<String>,
    },
}

pub(super) fn run(store: Option<&ConfigStore>, args: &HermesArgs, as_json: bool) -> Result<()> {
    ensure_rollout_enabled(store)?;
    match &args.command {
        HermesCommand::Status { profile } => {
            let status =
                hermes::status(profile.as_deref()).map_err(|code| anyhow::anyhow!("{code}"))?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&status)?);
            } else {
                println!(
                    "Hermes binary: {}",
                    if status.binary_found {
                        "found"
                    } else {
                        "not found on PATH"
                    }
                );
                if let Some(home) = &status.hermes_home {
                    println!(
                        "Hermes home: {} ({})",
                        home.display(),
                        if status.hermes_home_exists {
                            "exists"
                        } else {
                            "not created yet"
                        }
                    );
                }
                println!(
                    "Private AI routing: {}",
                    if status.wired {
                        "connected"
                    } else {
                        "not connected"
                    }
                );
                println!(
                    "NEAR AI plugin: {} | skill: {} | SOUL.md: {}",
                    if status.pack.plugin_installed {
                        "installed"
                    } else {
                        "not installed"
                    },
                    if status.pack.skill_installed {
                        "installed"
                    } else {
                        "not installed"
                    },
                    if status.pack.soul_present {
                        "present"
                    } else {
                        "absent"
                    }
                );
                if !status.profiles.is_empty() {
                    println!("Profiles: {}", status.profiles.join(", "));
                }
            }
            Ok(())
        }
        HermesCommand::InstallPlugin {
            profile,
            with_soul,
            force,
        } => {
            let target = hermes::profile_directory(profile.as_deref())
                .map_err(|code| anyhow::anyhow!("{code}"))?;
            let report = hermes::install_pack(&target, *with_soul, *force)?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                println!(
                    "Installed NEAR AI Hermes plugin to {}",
                    report.plugin_path.display()
                );
                println!(
                    "Installed NEAR AI Hermes skill to {}",
                    report.skill_path.display()
                );
                if report.soul_written {
                    if let Some(soul) = &report.soul_path {
                        println!("Wrote NEAR AI SOUL.md starter to {}", soul.display());
                    }
                } else if report.soul_skipped_existing {
                    println!("Preserved existing SOUL.md (pass --force to overwrite)");
                }
            }
            Ok(())
        }
        HermesCommand::Connect { profile, preview } => {
            let store = store.ok_or_else(|| {
                anyhow::anyhow!("daemon-unreachable: start the app and check --config-dir")
            })?;
            run_harness_action(store, "connect", profile.as_deref(), *preview, as_json)
        }
        HermesCommand::Disconnect { profile, preview } => {
            let store = store.ok_or_else(|| {
                anyhow::anyhow!("daemon-unreachable: start the app and check --config-dir")
            })?;
            run_harness_action(store, "disconnect", profile.as_deref(), *preview, as_json)
        }
        HermesCommand::Sessions {
            profile,
            allow_channels,
        } => {
            let target = hermes::profile_directory(profile.as_deref())
                .map_err(|code| anyhow::anyhow!("{code}"))?;
            let policy = match allow_channels {
                None => ChannelPolicy::CliOnly,
                Some(csv) => ChannelPolicy::AllowChannels(
                    csv.split(',')
                        .map(|s| s.trim().to_owned())
                        .filter(|s| !s.is_empty())
                        .collect(),
                ),
            };
            let source = HermesSource::with_policy(target.clone(), policy);
            let refs = source.discover()?;
            if as_json {
                let rows: Vec<Value> = refs
                    .iter()
                    .map(|r| {
                        json!({
                            "id": r.path.file_name().and_then(|s| s.to_str()),
                            "path": r.path,
                            "started_at": r.started_at.map(|t| t.to_rfc3339()),
                            "modified_at": r.group_modified_at.map(|t| t.to_rfc3339()),
                            "size_bytes": r.size_bytes,
                        })
                    })
                    .collect();
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "hermes_home": target,
                        "count": rows.len(),
                        "sessions": rows,
                    }))?
                );
            } else if refs.is_empty() {
                println!("No matching Hermes sessions found in {}", target.display());
            } else {
                println!(
                    "Found {} Hermes session(s) in {}:",
                    refs.len(),
                    target.display()
                );
                for r in &refs {
                    let id = r
                        .path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("unknown");
                    println!("  - {id} ({} bytes)", r.size_bytes);
                }
            }
            Ok(())
        }
        HermesCommand::Launch {
            profile,
            model,
            cwd,
            with_soul,
            args,
        } => {
            if !hermes::valid_profile_name(profile) {
                bail!("hermes-profile-invalid");
            }
            let store = store.ok_or_else(|| {
                anyhow::anyhow!("daemon-unreachable: start the app and check --config-dir")
            })?;
            let routing = daemon_call(store, "discover_routing", json!({}))?;
            let port = routing
                .get("port")
                .and_then(Value::as_u64)
                .and_then(|p| u16::try_from(p).ok())
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "private-ai-proxy-unavailable: enable Private AI in Near.ai first"
                    )
                })?;
            let binary = find_hermes_binary()?;
            let isolated_root = store.dir().join("managed-hermes").join(profile);
            let _report = hermes::prepare_isolated_home(&isolated_root, port, model, *with_soul)?;
            let workdir = match cwd {
                Some(dir) => dir.clone(),
                None => std::env::current_dir()?,
            };
            let status =
                hermes::isolated_command(&binary, &isolated_root, &workdir, args).status()?;
            if !status.success() {
                bail!("hermes exited with status {}", status.code().unwrap_or(1));
            }
            Ok(())
        }
    }
}

fn ensure_rollout_enabled(store: Option<&ConfigStore>) -> Result<()> {
    let enabled = if let Some(store) = store {
        if let Ok(Some(reply)) = client::try_call(store, "feature_flags_snapshot", &json!({}))
            && reply.error.is_none()
            && let Some(result) = reply.result
            && let Ok(snapshot) = serde_json::from_value::<crate::feature_flags::Snapshot>(result)
        {
            snapshot.is_enabled(hermes::ROLLOUT_FLAG)
        } else {
            crate::feature_flags::Runtime::for_store_read_only(store)?
                .snapshot()
                .is_enabled(hermes::ROLLOUT_FLAG)
        }
    } else {
        false
    };
    if !enabled {
        bail!(
            "{}: enable with `near-ai feature-flags set {} on` or `{}`",
            hermes::ERR_FEATURE_DISABLED,
            hermes::ROLLOUT_FLAG,
            crate::feature_flags::ENVIRONMENT_OVERRIDE_VARIABLE
        );
    }
    Ok(())
}

fn find_hermes_binary() -> Result<PathBuf> {
    let path_var = std::env::var_os("PATH").unwrap_or_default();
    let binary_name = if cfg!(windows) {
        "hermes.exe"
    } else {
        "hermes"
    };
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(binary_name);
        if candidate.is_file() {
            return Ok(candidate);
        }
    }
    bail!("hermes-not-found: install Hermes Agent (https://github.com/NousResearch/hermes-agent)")
}

fn run_harness_action(
    store: &ConfigStore,
    action: &str,
    profile: Option<&str>,
    preview_only: bool,
    as_json: bool,
) -> Result<()> {
    let mut params = json!({ "id": hermes::ID, "action": action });
    if let Some(profile) = profile {
        params["profile"] = json!(profile);
    }
    let plan = daemon_call(store, "harness_plan", params)?;
    if preview_only {
        if as_json {
            println!("{}", serde_json::to_string_pretty(&plan)?);
        } else {
            print_plan(&plan);
        }
        return Ok(());
    }
    let Some(plan_id) = plan.get("plan_id").and_then(Value::as_str) else {
        if as_json {
            println!("{}", serde_json::to_string_pretty(&plan)?);
        } else {
            print_plan(&plan);
        }
        let outcome = plan
            .get("outcome")
            .and_then(Value::as_str)
            .unwrap_or("refused");
        if outcome == "nothing_to_change" {
            return Ok(());
        }
        bail!("hermes-{action}-refused: {outcome}");
    };
    let committed = daemon_call(store, "harness_commit", json!({ "plan_id": plan_id }))?;
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({ "plan": plan, "commit": committed }))?
        );
    } else {
        print_plan(&plan);
        println!("Committed Hermes {action}.");
    }
    Ok(())
}

fn print_plan(plan: &Value) {
    let outcome = plan
        .get("outcome")
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    println!("Outcome: {outcome}");
    if let Some(path) = plan.get("path").and_then(Value::as_str) {
        println!("Config: {path}");
    }
    if let Some(changes) = plan.get("changes").and_then(Value::as_array) {
        for change in changes.iter().filter_map(Value::as_str) {
            println!("  - {change}");
        }
    }
    if let Some(occupied) = plan.get("occupied").and_then(Value::as_array) {
        for item in occupied {
            if let (Some(slot), Some(reason)) = (
                item.get("slot").and_then(Value::as_str),
                item.get("value").and_then(Value::as_str),
            ) {
                println!("  ! {slot}: {reason}");
            }
        }
    }
}

fn daemon_call(store: &ConfigStore, method: &str, params: Value) -> Result<Value> {
    let response = client::try_call(store, method, &params)
        .map_err(|_| anyhow::anyhow!("hermes-daemon-request-failed"))?
        .ok_or_else(|| {
            anyhow::anyhow!("daemon-unreachable: start the app and check --config-dir")
        })?;
    if let Some(error) = response.error {
        if error.code == ipc::ERR_UNKNOWN_METHOD {
            bail!("hermes-daemon-unsupported: update the app and retry");
        }
        bail!("{}: {}", error.code, error.message);
    }
    response
        .result
        .ok_or_else(|| anyhow::anyhow!("hermes-daemon-response-invalid"))
}
