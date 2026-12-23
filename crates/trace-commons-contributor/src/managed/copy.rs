//! Shared wording for every managed-session shell.
//!
//! The buttons `launch`, `use_default`, `reconnect` and `save_login`:
//! Approved 2026-10-08 (button rule). `launch_title` keeps the launch dialog's full title.
//!
//! Sessions on the NEAR AI sign-in. Approved 2026-10-12:
//! - `start_claude` "Start Claude Code"
//! - `start_codex` "Start Codex"
//! - `start_opencode` "Start OpenCode" -- Approved 2026-10-16. Shown only
//!   while the snapshot's `tools` row for `opencode` says it is installed.
//! - `guide_title`, `guide_body`, `guide_step_earn`, `guide_step_start` and
//!   `guide_step_use` -- the Private AI tab's step-by-step card, first on
//!   the tab and closed with its X. Approved by the product owner
//!   2026-10-28, with `sign_in_title` and `title` "My Private AI sessions".
//!   On 2026-11-02 the card took the Insights getting-started layout, each
//!   step a title over one line: `guide_step_earn_title`,
//!   `guide_step_start_title` and `guide_step_use_title` are new, and
//!   `guide_step_use` lost its "Work as usual." to its title. Those four
//!   are DRAFT, NEEDS APPROVAL.
//! - `red_team_setup_title`, `red_team_setup_line`, `red_team_setup_action`,
//!   `red_team_setup_dismiss`, `red_team_settings_line`,
//!   `red_team_installed` and `red_team_not_installed` -- the Private AI
//!   tab's dismissable Red Team setup card and Settings' Red Team row
//!   (owner request 2026-11-19). DRAFT, NEEDS APPROVAL.
//! - `red_team_enable_action` "Enable Red Team", `red_team_enable_explain`
//!   "Turns on Hyper-V and adds you to Hyper-V Administrators. Needs admin
//!   once.", `red_team_home_unsupported`, `red_team_enable_sign_out`,
//!   `red_team_enable_restart`, `red_team_enable_declined` and
//!   `red_team_enable_failed` -- Red Team's one-click enable on Windows.
//!   Approved by the owner 2026-11-22.
//! - `sign_in_title` "Start a Private AI session" -- the launch card's
//!   title on the Private AI tab (approved 2026-10-28).
//! - `sign_in_scope` "Uses your NEAR AI sign-in." Shortened and approved by
//!   the owner 2026-10-29 (it named the terminal and the folder). Shells
//!   still replace a `{destination}` if the line ever carries one.
//! - `open_tool` "Open {tool}" -- the launch dialog's button once a folder
//!   is chosen (owner, 2026-10-19: "Open Claude"). Shells fill `{tool}`
//!   with the tool's name.
//! - `sign_in_needed` "Sign in to NEAR AI to start a session." Also the line
//!   a shell shows for the refusal `managed-near-ai-sign-in-required`.
//! - `sign_in_near_ai` "Sign in" -- the button that starts the NEAR AI
//!   sign-in.
//! - `sign_in_near_ai_accessibility` "Sign in to NEAR AI" -- its accessible
//!   name.
//!
//! The terminal choice, in Settings > Private AI on every shell. Approved by
//! the design owner 2026-10-14 (#1406):
//! - `terminal_choice` "Open sessions in" -- the Settings picker's label,
//!   and its accessible name. Its options are the app names the snapshot
//!   sends in `capabilities.terminal_choices`.
//! - `terminal_not_found` "{terminal} wasn't found on this computer.
//!   Choose another in Settings." The line a shell shows for the refusal
//!   `managed-terminal-not-found` ("not found", never "not installed");
//!   it fills `{terminal}` from `capabilities.launch_destination` for a
//!   launch (herdr while sessions are grouped there) and from
//!   `capabilities.terminal_destination` for tool setup.
//! - `herdr_socket_untrusted` "herdr's connection file can't be trusted.
//!   Remove it or check its permissions." Owner-approved wording,
//!   2026-11-03. The line a shell shows for the refusal
//!   `managed-herdr-socket-untrusted`: something at herdr's socket path
//!   that this account cannot trust.
//! - `rex_not_ready` "Rex didn't open in time. Try again." Owner-approved
//!   wording, 2026-11-03. The line a shell shows for the refusal
//!   `managed-rex-not-ready`: Rex is installed but its app did not connect
//!   in time. A Rex call that fails before the ticket is sent
//!   (`managed-terminal-call-failed`) shows the general `action_failed`
//!   line, never the unsupported-version one.
//! - `herdr_grouping` "Group sessions in herdr" -- the switch under the
//!   picker, and its accessible name (owner decision D4, 2026-11-03,
//!   `docs/superpowers/specs/2026-11-03-rex-herdr-terminal-integration.md`).
//!   Drawn while `capabilities.herdr_available`, and while
//!   `capabilities.herdr_grouping` is on even when herdr is no longer found,
//!   so it can be turned off; on when `capabilities.herdr_grouping`;
//!   written with `set_managed_herdr`.
//!
//! A session row's actions (Ron, #1407, 2026-10-14):
//! - `show` "Show" and `stop` "Stop" -- the row menu's items and the row's
//!   accessibility actions. Clicking a running row also shows it.
//! - `stop_question` "Stop this session?" and `stop_description` "{tool}
//!   stops what it's doing in {folder}." -- the confirmation, with `cancel`
//!   and `stop`. Shells fill `{tool}` with the tool's name and `{folder}`
//!   with the row's folder name.
//! - `start_again` "Start again" -- an ended row's glass button when it
//!   has no `resume`; otherwise an item in the row's menu. `dismiss` is that
//!   row's menu item too, unless neither `resume` nor `start_again` is
//!   offered; then it is a link, even when the menu holds
//!   `copy_resume_command`. A row stuck unknown (its launcher gone before
//!   its first report) that says `can_dismiss` offers `dismiss` alone, as
//!   the link (owner, 2026-11-02).
//!
//! Resuming a session (design agreed 2026-10-31,
//! `docs/superpowers/specs/2026-10-31-managed-session-resume-design.md`):
//! - `resume` "Resume" -- an ended row's primary button when the row says
//!   `can_resume` and the snapshot says `capabilities.terminal_launch` and
//!   `capabilities.resume`; `start_again` and `dismiss` then move into the
//!   row's menu. It continues the session's conversation in a new
//!   session.
//! - `copy_resume_command` "Copy resume command" -- an item in the row's
//!   menu on an ended row that says `can_resume`, shown once the shell
//!   knows the config directory it passes. Copies the
//!   command line that resumes the session from any terminal.
//! - `resumed` "Resumed" -- a small secondary label on the status line of a
//!   row that continues an earlier session (the row says `resumed_from`).
//!   `resumed_from` "Continues {time}" -- the same label with the root
//!   row's start time; shells fill `{time}` with it, formatted as they
//!   format a row's own time.
//! - `copied` "Copied" -- the row's status text for about two
//!   seconds after the "Copy resume command" menu item copies, then it
//!   reverts. An in-place label change, not a notice.
//!
//! Installing a coding tool. Approved 2026-10-15 (#1419 review):
//! - `tools_title` "Coding tools", above the install block shown when no
//!   coding tool is installed.
//! - `tools_empty` "Install a coding tool to get started."
//! - `install` "Install"; its accessible name appends the tool's name.
//! - `tool_unavailable` "{tool} wasn't found on this computer." Shells fill
//!   `{tool}` with the tool's display name (`claude`, `codex`, `opencode`).
//! - `refresh` "Refresh": the refresh pill's word, tooltip and accessible
//!   name (a pill with its word since 2026-11-02; it was a bare glyph).
//!
//! A folder is optional in the launch dialog (owner, 2026-10-29): a session
//! with none runs in the person's home folder, which the daemon resolves.
//! - `pick_folder` "Pick a folder as context" -- the dialog's folder button.
//!   Approved by the owner 2026-10-29.
//! - `home_folder` "Home folder" and `clear_folder` "Use home" --
//!   what the launch dialog and the Launch sheet show while no folder is
//!   picked, and the button that clears a picked one. Approved by the owner
//!   2026-10-29.
//!
//! `folder_choice` (#1408) is gone: the launch dialog no longer explains the
//! folder choice (owner, 2026-10-29: "way too verbose"), so no shell reads it.
//!
//! Choosing the model of a NEAR AI session. Proposed 2026-10-16, not yet
//! approved:
//! - `model_choice` "Model" -- the Launch sheet's model picker label and
//!   accessible name, for Claude Code and Codex on a saved NEAR AI account.
//! - `model_default` "Default: {model}" -- the picker's first option, which
//!   names no model and lets the session take the tool's default. Shells
//!   fill `{model}` from `managed_model_catalogue`'s `default`; without one
//!   they show `model_default_unknown` "Default".
//! - `model_unavailable` "That model isn't available on NEAR AI. Choose
//!   another." The line a shell shows for the refusal
//!   `managed-model-unavailable`.
//!
//! Favorite models. Proposed 2026-10-29, not yet approved:
//! - `model_favorite_add` "Add to favorites" and `model_favorite_remove`
//!   "Remove from favorites" -- the accessible name and tooltip of the star
//!   beside the model picker, for the chosen model, while it is not and is a
//!   favorite. Favorites are listed first in the picker.
//! - `model_favorite_unavailable` "{model} is no longer available." -- a
//!   row beside the picker for each favorite NEAR AI stopped
//!   listing, with a `remove` button whose accessible name is
//!   `model_favorite_remove_named` "Remove {model} from favorites". Shells
//!   fill `{model}` with the model id.
//! - `favorites_title` "Favorite models" -- the card in Settings > Private
//!   AI that lists every favorite, each with `remove`; one NEAR AI stopped
//!   listing reads `model_favorite_unavailable` instead of its bare id.
//! - `folder_model_unavailable` changed from "The saved model is
//!   unavailable. Choose a model before launching." -- a saved model NEAR AI
//!   no longer lists now falls back to the default instead of holding the
//!   launch, and this line says so.
//!
//! The background model picker, under the model picker for Claude Code and
//! OpenCode on NEAR AI. Approved by the owner 2026-10-31:
//! - `background_model_title` "Background model" -- the field's visible
//!   label above the picker.
//! - `background_model_choice` "Model for background tasks" -- the
//!   picker's accessible name, apart from the model picker's `model_choice`.
//!   Its default row reuses `model_default` and `model_default_unknown`.
//! - `background_model_info` "A smaller, faster model the tool uses for
//!   quick work in the background, like naming the session and searching
//!   the code. Only models at least as private as your main model are
//!   listed." -- the text of the "i" beside the title (owner, 2026-11-11).
//!   Its accessible name is the first-run core's "More about {title}".
//!
//! The model picker's group headings, one per NEAR AI privacy tier
//! (`managed::models::ModelTier`). Named by the owner 2026-10-30; the
//! picker lists them most private first (owner, 2026-10-31):
//! - `model_group_near_ai` "NEAR AI private models" -- NEAR AI's own TEEs
//!   (its "Confidential TEE").
//! - `model_group_external` "External private models" -- a third party's
//!   TEE (its "3P Confidential TEE").
//! - `model_group_incognito` "Incognito models" -- a vendor's model on the
//!   vendor's servers, reached through NEAR AI's gateway (NEAR AI's
//!   term).
//!
//! Refusing a launch on the NEAR AI sign-in whose balance is too low for its
//! first calls. Proposed 2026-10-30, not yet approved:
//! - `balance_too_low` "Add funds to your NEAR AI balance to start a
//!   session." The line a shell shows for the refusal
//!   `managed-near-ai-balance-too-low`.
//!
//! A NEAR AI Claude Code launch and its project's model choices. Approved by
//! the owner with this wording, 2026-11-01:
//! - `project_chooses_model` "This project's Claude Code settings, agents,
//!   commands or skills choose a model. NEAR AI sessions use the session's
//!   models." The line a shell shows for the refusal
//!   `managed-project-chooses-model`; the CLI prints the same sentence.
//! - `project_sets_auto_mode_server` "Remove CLAUDE_CODE_AUTO_MODE_SERVER
//!   from this project's settings." Owner-approved wording, 2026-11-02. The
//!   line a shell shows for the refusal
//!   `managed-project-sets-auto-mode-server`; the CLI prints the same
//!   sentence.
//! - `project_workflows` "This project has Claude Code workflows. A workflow
//!   step can choose its own model, so it may not stay in this session's
//!   privacy tier." A notice the launcher prints in the session's terminal
//!   before Claude Code starts, on NEAR AI only; the session still starts.
//!   The macOS launch sheet also shows it as a caption under the model
//!   pickers, for a folder `managed_folder_settings_get` reports
//!   `project_workflows` for, on a NEAR AI session (owner, 2026-11-01).
//!
//! Settings copy pass 2. The JSON below cannot carry comments, so each
//! approval is recorded here:
//! - `cli_options_title` "CLI options". Approved by the owner 2026-11-04
//!   (Settings copy pass 2, P114).
//! - `cli_options_scope` "Used by new sessions you launch from this app."
//!   Approved by the owner 2026-11-04 (Settings copy pass 2, P95).
//! - `cli_options_tooltip` "Quote values that contain spaces. Choose the
//!   OpenCode model when you launch." -- the tooltip on the CLI options
//!   field. Approved by the owner 2026-11-04 (Settings copy pass 2, P95).
//! - `cli_options_invalid` "Check quotes. Account, profile, session and
//!   model flags can't be set here." Approved by the owner 2026-11-04
//!   (Settings copy pass 2, P100).
//! - `cli_options_unavailable` "Update the app to edit these options."
//!   Approved by the owner 2026-11-04 (Settings copy pass 2, P115).
//! - `action_failed` "That didn't work." -- the generic managed failure
//!   under a row, beside the control that retries. Approved by the owner
//!   2026-11-04 (Settings copy pass 2, P112).
//! - `global_scope` "Applies after you restart the tool." Approved by the
//!   owner 2026-11-04 (Settings copy pass 2, P211).
//! - `model_favorite_unavailable` "{model} is no longer available."
//!   Approved by the owner 2026-11-04 (Settings copy pass 2, P217).
pub fn copy() -> serde_json::Value {
    serde_json::from_str(
        // Raw JSON takes no macro, so the platform's word goes in here.
        &r#"{
            "title": "My Private AI sessions",
            "collection_account_busy": "Finish the existing session for this account before starting one with trace collection.",
            "collect_managed_trace": "Collect trace for review",
            "managed_collection_scope": "Saves this session’s trace locally after it ends. Your existing review and contribution settings still apply.",
            "folder_settings_scope": "Model, CLI options and trace collection are remembered for this folder and agent.",
            "folder_settings_loading": "Loading folder settings…",
            "folder_settings_failed": "Could not load folder settings. Try again.",
            "folder_settings_reset": "Reset",
            "folder_settings_reset_accessibility": "Reset {tool} folder settings",
            "folder_model_unavailable": "The saved model is no longer available, so the default is selected.",
            "cli_options_title": "CLI options",
            "cli_options_scope": "Used by new sessions you launch from this app.",
            "cli_options_tooltip": "Quote values that contain spaces. Choose the OpenCode model when you launch.",
            "cli_options_label": "CLI options",
            "cli_options_save": "Save",
            "cli_options_save_accessibility": "Save {tool} CLI options",
            "cli_options_invalid": "Check quotes. Account, profile, session and model flags can't be set here.",
            "cli_options_unavailable": "Update the app to edit these options.",
            "cli_options_read_failed": "Could not read managed session options. Try Refresh.",
            "provider_openai": "OpenAI",
            "provider_anthropic": "Anthropic",
            "provider_near_ai": "NEAR AI",
            "collection_off": "Trace collection off",
            "map_scope": "Session routes; model calls are unverified.",
            "collection_disabled": "Trace collection off",
            "model_required": "Enter a model ID to launch OpenCode.",
            "tools_title": "Coding tools",
            "tools_empty": "Install a coding tool to get started.",
            "install": "Install",
            "install_in_terminal": "Open {terminal} and run the official installer for {tool}.",
            "update_in_terminal": "Open {terminal} and update {tool}.",
            "tool_unavailable": "{tool} wasn't found on this computer.",
            "unsupported_version": "This tool version is not supported. Install a supported version, then try again.",
            "update": "Update",
            "description": "Start a session with a saved account. Your other sessions keep running.",
            "launch": "Launch",
            "launch_title": "Launch managed session",
            "add": "Add account",
            "refresh": "Refresh",
            "terminal_scope": "Opens in {destination}. Launches from the CLI stay in their terminal.",
            "terminal_unavailable": "Can't open a terminal from this build. Run near-ai in your terminal instead.",
            "empty": "No sessions yet.",
            "sign_in": "Sign-in",
            "exit_code": "Exit code {code}",
            "dismiss": "Dismiss",
            "connecting": "Connecting…",
            "retry": "Retry",
            "rename": "Rename account",
            "label": "Name",
            "save": "Save",
            "cancel": "Cancel",
            "remove_question": "Remove this account?",
            "remove": "Remove",
            "remove_description": "Its saved sign-in and profile are deleted from this computer.",
            "manage": "More",
            "default": "Default",
            "use_default": "Make default",
            "rename_short": "Rename",
            "reconnect": "Sign in",
            "verify": "Check sign-in",
            "near_ai": "NEAR AI",
            "api_key": "API key",
            "openai_api_key": "OpenAI API key",
            "subscription": "Subscription",
            "save_title": "Add account",
            "tool": "Tool",
            "claude": "Claude Code",
            "codex": "Codex",
            "opencode": "OpenCode",
            "model": "Model ID",
            "model_choice": "Model",
            "background_model_title": "Background model",
            "background_model_choice": "Model for background tasks",
            "background_model_info": "A smaller, faster model the tool uses for quick work in the background, like naming the session and searching the code. Only models at least as private as your main model are listed.",
            "model_default": "Default: {model}",
            "model_default_unknown": "Default",
            "model_group_incognito": "Incognito models",
            "model_group_near_ai": "NEAR AI private models",
            "model_group_external": "External private models",
            "model_unavailable": "That model isn't available on NEAR AI. Choose another.",
            "model_favorite_add": "Add to favorites",
            "model_favorite_remove": "Remove from favorites",
            "model_favorite_unavailable": "{model} is no longer available.",
            "model_favorite_remove_named": "Remove {model} from favorites",
            "favorites_title": "Favorite models",
            "balance_too_low": "Add funds to your NEAR AI balance to start a session.",
            "project_chooses_model": "This project's Claude Code settings, agents, commands or skills choose a model. NEAR AI sessions use the session's models.",
            "project_sets_auto_mode_server": "Remove CLAUDE_CODE_AUTO_MODE_SERVER from this project's settings.",
            "herdr_socket_untrusted": "herdr's connection file can't be trusted. Remove it or check its permissions.",
            "rex_not_ready": "Rex didn't open in time. Try again.",
            "project_workflows": "This project has Claude Code workflows. A workflow step can choose its own model, so it may not stay in this session's privacy tier.",
            "collect_traces": "Collect this session",
            "opencode_scope": "Uses only the selected key and model in an isolated profile. Project OpenCode settings and plugins are disabled. API key means an OpenAI key; NEAR AI uses a NEAR AI key.",
            "collection_scope": "Collects this session when OpenCode exits, under your existing review and contribution settings. Other sessions created inside OpenCode are not collected.",
            "collection_pending": "Trace collection pending",
            "collection_collected": "Trace saved locally",
            "collection_failed": "Trace collection failed; local session preserved",
            "connection": "Sign-in type",
            "label_placeholder": "e.g. Personal or Work",
            "login_description": "You'll sign in through the tool in Terminal.",
            "key_storage": "Stored in this computer's credential store.",
            "save_login": "Sign in",
            "save_account": "Save",
            "saved_account": "Account",
            "choose_account": "Choose account",
            "project_placeholder": "No folder chosen",
            "choose_folder": "Choose folder",
            "pick_folder": "Pick a folder as context",
            "home_folder": "Home folder",
            "clear_folder": "Use home",
            "launch_scope": "Opens in {destination}.",
            "launch_short": "Launch",
            "terminal": "your terminal",
            "global_title": "Standard settings",
            "global_scope": "Applies after you restart the tool.",
            "launch_unknown": "Refresh, then try again.",
            "action_failed": "That didn't work.",
            "accounts_title": "Saved accounts",
            "accounts_refresh_accessibility": "Refresh saved accounts",
            "state_starting": "Starting",
            "state_running": "Running",
            "state_exited": "Exited",
            "state_failed": "Failed",
            "state_unknown": "Unknown",
            "auth_sign_in_required": "Needs sign-in",
            "auth_checking": "Checking",
            "auth_ready": "Ready",
            "auth_unavailable": "Unavailable",
            "start_claude": "Start Claude Code",
            "start_codex": "Start Codex",
            "start_opencode": "Start OpenCode",
            "red_team": "Red Team",
            "start_red_team": "Start Red Team",
            "red_team_files": "Files",
            "red_team_add_files": "Add",
            "red_team_add_files_accessibility": "Add files or folders",
            "red_team_remove_file_accessibility": "Remove file",
            "red_team_files_empty": "None",
            "red_team_input_folder": "Input folder",
            "red_team_input_empty": "None",
            "red_team_pick_input": "Add",
            "red_team_pick_input_accessibility": "Add input folder or files",
            "red_team_output_folder": "Output folder",
            "red_team_output_default": "Default session folder",
            "red_team_pick_output": "Choose",
            "red_team_pick_output_accessibility": "Choose output folder",
            "red_team_clear_output": "Clear",
            "red_team_clear_output_accessibility": "Clear output folder",
            "red_team_firewall": "Firewall",
            "red_team_firewall_blocked": "All outbound network access is blocked.",
            "red_team_firewall_allowed": "Only listed hosts and selected presets are allowed.",
            "red_team_network": "Network",
            "red_team_network_allow": "Allow network access",
            "red_team_host_placeholder": "example.com:443",
            "red_team_add_host": "Add",
            "red_team_add_host_accessibility": "Add allowed host",
            "red_team_remove_host_accessibility": "Remove allowed host",
            "red_team_packages": "Package registries",
            "red_team_unavailable": "Red Team sessions aren't available in this build.",
            "red_team_needs_near_ai": "Red Team sessions require a NEAR AI account.",
            "red_team_setup_title": "Set up Red Team sessions",
            "red_team_setup_line": "Run OpenCode in a NEAR AI sandbox that sees only the files and hosts you allow.",
            "red_team_setup_action": "Set up",
            "red_team_setup_dismiss": "Not now",
            "red_team_settings_line": "Sandboxed OpenCode sessions on NEAR AI.",
            "red_team_installed": "Installed",
            "red_team_not_installed": "Not installed",
            "red_team_enable_action": "Enable Red Team",
            "red_team_enable_explain": "Turns on Hyper-V and adds you to Hyper-V Administrators. Needs admin once.",
            "red_team_group_enable_explain": "Adds your Windows account to Hyper-V Administrators. Requires administrator approval.",
            "red_team_group_manual_setup": "For manual setup, press Windows + R and run compmgmt.msc. Under System Tools > Local Users and Groups > Groups, have an administrator add your account to Hyper-V Administrators. A local agent can help. Sign out of Windows and back in.",
            "red_team_home_unsupported": "Red Team needs Windows 11 Pro, Enterprise or Education. Windows Home has no Hyper-V.",
            "red_team_enable_sign_out": "Sign out of Windows and back in to apply access.",
            "red_team_enable_restart": "Hyper-V is on. Restart Windows to finish, then sign in again.",
            "red_team_enable_declined": "Red Team was not enabled. Approve the Windows prompt to turn it on.",
            "red_team_enable_failed": "Could not enable Red Team. Try again, or turn on Hyper-V in Windows Features.",
            "open_tool": "Open {tool}",
            "guide_title": "How Private AI works",
            "guide_body": "Pay for the AI you already use with credit from your traces.",
            "guide_step_earn_title": "Earn credit",
            "guide_step_earn": "Share traces to earn NEAR AI credit.",
            "guide_step_start_title": "Pick a tool",
            "guide_step_start": "Start Claude Code, Codex or OpenCode below.",
            "guide_step_use_title": "Work as usual",
            "guide_step_use": "Calls go through Private AI and use your credit.",
            "sign_in_title": "Start a Private AI session",
            "sign_in_scope": "Uses your NEAR AI sign-in.",
            "sign_in_needed": "Sign in to NEAR AI to start a session.",
            "sign_in_near_ai": "Sign in",
            "sign_in_near_ai_accessibility": "Sign in to NEAR AI",
            "terminal_choice": "Open sessions in",
            "herdr_grouping": "Group sessions in herdr",
            "terminal_not_found": "{terminal} wasn't found on this computer. Choose another in Settings.",
            "show": "Show",
            "stop": "Stop",
            "stop_question": "Stop this session?",
            "stop_description": "{tool} stops what it's doing in {folder}.",
            "start_again": "Start again",
            "resume": "Resume",
            "copy_resume_command": "Copy resume command",
            "resumed": "Resumed",
            "resumed_from": "Continues {time}",
            "copied": "Copied"
    }"#
        .replace("this computer", crate::this_computer!()),
    )
    .expect("static managed copy is valid JSON")
}

/// What a shell says when something outside the daemon fails, needed exactly
/// when no daemon is there to send a copy table: a clipboard another process
/// holds open, a background service that could not start for a reason that is
/// not the lock another copy holds. Approved by the owner 2026-11-22. The app's
/// name is `app_name!`, as on every other surface. The shells read these across
/// the C ABI (`tc_shell_failure_copy`) rather than writing them.
pub mod shell_failures {
    use crate::app_name;

    /// A copy to the clipboard that did not happen.
    pub const CLIPBOARD_FAILED: &str = "Couldn't copy. Try again.";

    /// The background service did not start for a reason other than another
    /// copy holding its lock (which keeps its own line).
    pub const DAEMON_START_FAILED: &str = concat!(
        app_name!(),
        " couldn't start its background service. Restart the app; if it keeps \
         happening, reinstall it."
    );
}

/// The words of [`shell_failures`], as the ABI hands them across.
#[derive(Debug, Clone, serde::Serialize, PartialEq, Eq)]
pub struct ShellFailureCopy {
    pub clipboard_failed: &'static str,
    pub daemon_start_failed: &'static str,
}

/// [`shell_failures`] as one object, for `tc_shell_failure_copy`.
pub fn shell_failure_copy() -> ShellFailureCopy {
    ShellFailureCopy {
        clipboard_failed: shell_failures::CLIPBOARD_FAILED,
        daemon_start_failed: shell_failures::DAEMON_START_FAILED,
    }
}

/// The background-service dialogs (`daemon::service`): what a shell shows
/// when the host contributor daemon is not installed, not running, or too
/// old for it. Words approved by the owner 2026-11-17, together with the
/// flow: shown during first setup and when the person does something that
/// needs the service, never on an ordinary start, and quiet after "Not now"
/// except for the "Set up" button beside the Private AI start area's
/// unavailable line. Constants rather than keys in [`copy`]: a shell needs
/// them exactly when no daemon is there to send a snapshot. The app's name is
/// `app_name!`, as on every other surface. The commands the dialogs show are
/// `daemon::service::SERVICE_INSTALL_COMMAND` and `SERVICE_STATUS_COMMAND`.
pub mod background_service {
    use crate::app_name;

    /// Not installed: the title.
    pub const NOT_INSTALLED_TITLE: &str = concat!("Finish setting up ", app_name!());
    /// Not installed: the body, followed by the install command.
    pub const NOT_INSTALLED_BODY: &str = concat!(
        "To open Private AI sessions and keep watching for traces when this window is closed, ",
        app_name!(),
        concat!(
            " needs its background service on ",
            crate::this_computer!(),
            ". Run this in a terminal to install it:"
        )
    );
    /// Copies the install command to the clipboard. Never runs it.
    pub const COPY_COMMAND: &str = "Copy command";
    /// Opens `daemon::service::SERVICE_INSTALL_GUIDE_URL`.
    pub const OPEN_INSTALL_GUIDE: &str = "Open install guide";
    /// Closes a dialog; it then stays quiet for the rest of the run.
    pub const NOT_NOW: &str = "Not now";
    /// While the not-installed dialog watches for the service to appear.
    pub const WAITING: &str = "Waiting for the install to finish\u{2026}";
    /// Installed but not running: the title.
    pub const NOT_RUNNING_TITLE: &str = "The background service isn't running";
    /// Installed but not running: the body.
    pub const NOT_RUNNING_BODY: &str = concat!(
        app_name!(),
        " can't open sessions or watch for traces until it starts."
    );
    /// Asks the systemd user manager to start the unit.
    pub const START_IT: &str = "Start it";
    /// After "Start it" did not bring the service up, followed by the
    /// status command.
    pub const START_FAILED: &str = "It didn't start. To see why, run this in a terminal:";
    /// Too old: the title.
    pub const TOO_OLD_TITLE: &str = "Update the background service";
    /// Too old: the body, followed by the install command.
    pub const TOO_OLD_BODY: &str = concat!(
        "This version of ",
        app_name!(),
        " needs a newer background service. Run the install command again to update it."
    );
    /// Beside the Private AI start area's unavailable line; reopens the
    /// dialog after "Not now".
    pub const SET_UP: &str = "Set up";
}

/// A folder a sandboxed window cannot hand to the background service: the
/// chooser gave it a document-portal path, and this system's portal is too
/// old to say which host folder that is (no `GetHostPaths`, interface
/// version below 5; owner decision 2026-11-17, "Explain + CLI fallback").
/// The folder is still refused, with the Tools screen's existing failure
/// line (`first_run_copy().folders.settings_failed`). Below it,
/// [`ADD_ON_HOST`] and `daemon::service::host_folder_command` with
/// [`super::background_service::COPY_COMMAND`], which only ever copies the
/// command. The owner approved [`ADD_ON_HOST`] on 2026-11-17; shells read
/// it through [`add_on_host_line`].
pub mod host_folder {
    /// Whether the owner approved [`ADD_ON_HOST`] (2026-11-17). The test
    /// below pins the approved words.
    pub const APPROVED: bool = true;

    /// Under the failure line, followed by the command.
    pub const ADD_ON_HOST: &str = "To add this folder anyway, open a terminal in it and run:";

    /// [`ADD_ON_HOST`] once approved; `None` otherwise, so the failure
    /// line shows alone.
    pub fn add_on_host_line() -> Option<&'static str> {
        APPROVED.then_some(ADD_ON_HOST)
    }
}

#[cfg(test)]
mod tests {
    /// The old-portal line, as the owner approved it (2026-11-17), shown:
    /// exact, so a changed word fails here.
    #[test]
    fn the_host_folder_line_is_the_approved_one() {
        use super::host_folder;
        assert_eq!(
            host_folder::add_on_host_line(),
            Some("To add this folder anyway, open a terminal in it and run:")
        );
    }

    /// The owner's approved words (2026-11-17), with the app's name where
    /// they say it. Exact, so a changed word fails here.
    #[test]
    fn the_background_service_words_are_the_approved_ones() {
        use super::background_service as words;
        let named = |text: &str| text.replace("{app}", crate::brand::APP_NAME);
        assert_eq!(words::NOT_INSTALLED_TITLE, named("Finish setting up {app}"));
        assert_eq!(
            words::NOT_INSTALLED_BODY,
            named(concat!(
                "To open Private AI sessions and keep watching for traces when this window is \
                 closed, {app} needs its background service on ",
                crate::this_computer!(),
                ". Run this in a \
                 terminal to install it:"
            ))
        );
        assert_eq!(words::COPY_COMMAND, "Copy command");
        assert_eq!(words::OPEN_INSTALL_GUIDE, "Open install guide");
        assert_eq!(words::NOT_NOW, "Not now");
        assert_eq!(words::WAITING, "Waiting for the install to finish\u{2026}");
        assert_eq!(
            words::NOT_RUNNING_TITLE,
            "The background service isn't running"
        );
        assert_eq!(
            words::NOT_RUNNING_BODY,
            named("{app} can't open sessions or watch for traces until it starts.")
        );
        assert_eq!(words::START_IT, "Start it");
        assert_eq!(
            words::START_FAILED,
            "It didn't start. To see why, run this in a terminal:"
        );
        assert_eq!(words::TOO_OLD_TITLE, "Update the background service");
        assert_eq!(
            words::TOO_OLD_BODY,
            named(
                "This version of {app} needs a newer background service. Run the install \
                 command again to update it."
            )
        );
        assert_eq!(words::SET_UP, "Set up");
    }

    /// The unshown 2026-11-17 draft offer to install the host part was
    /// replaced by the approved background-service dialogs
    /// (`background_service`); neither its module nor its words remain.
    #[test]
    fn the_replaced_draft_install_offer_is_gone() {
        let source = include_str!("copy.rs");
        assert!(!source.contains(concat!("host_daemon_offer", "_draft")));
        assert!(!source.contains(concat!("Open sessions from ", "this app")));
        assert!(!source.contains(concat!("Show install ", "steps")));
    }

    use super::copy;
    use crate::managed::{AuthState, sessions::SessionState};

    fn key(prefix: &str, value: impl serde::Serialize) -> String {
        let value = serde_json::to_value(value).expect("enum serializes");
        format!("{prefix}_{}", value.as_str().expect("unit variant"))
    }

    /// The saved accounts' refresh icon says what it re-reads to assistive
    /// tech, as the core's words rather than a shell's join.
    #[test]
    fn the_accounts_refresh_has_its_own_accessible_name() {
        let copy = copy();
        assert_eq!(
            copy["accounts_refresh_accessibility"],
            "Refresh saved accounts"
        );
    }

    /// #1408: the line before the folder picker, as approved 2026-10-14.
    #[test]
    fn the_folder_choice_line_is_gone_and_the_folder_words_are_short() {
        let copy = copy();
        assert!(copy.get("folder_choice").is_none());
        assert_eq!(copy["pick_folder"], "Pick a folder as context");
        assert_eq!(copy["home_folder"], "Home folder");
        assert_eq!(copy["clear_folder"], "Use home");
    }

    /// The Private AI tab's guide: each step a title over one line, in the
    /// Insights getting-started layout (product owner, 2026-11-02).
    #[test]
    fn the_guide_steps_each_have_a_title_and_a_line() {
        let copy = copy();
        assert_eq!(copy["guide_title"], "How Private AI works");
        for (title, line) in [
            ("guide_step_earn_title", "guide_step_earn"),
            ("guide_step_start_title", "guide_step_start"),
            ("guide_step_use_title", "guide_step_use"),
        ] {
            let title_words = copy[title].as_str().unwrap();
            let line_words = copy[line].as_str().unwrap();
            assert!(!title_words.is_empty(), "{title}");
            assert!(!title_words.ends_with('.'), "{title} is a title");
            assert!(!line_words.contains(". "), "{line} is one sentence");
        }
        assert_eq!(copy["guide_step_use_title"], "Work as usual");
        assert!(
            !copy["guide_step_use"]
                .as_str()
                .unwrap()
                .contains("Work as usual")
        );
    }

    /// The NEAR AI sign-in launch reads these words, exactly as proposed.
    #[test]
    fn the_sign_in_launch_has_its_words() {
        let copy = copy();
        assert_eq!(copy["start_claude"], "Start Claude Code");
        assert_eq!(copy["start_codex"], "Start Codex");
        assert_eq!(copy["start_opencode"], "Start OpenCode");
        assert_eq!(copy["sign_in_title"], "Start a Private AI session");
        assert_eq!(copy["sign_in_scope"], "Uses your NEAR AI sign-in.");
        assert_eq!(
            copy["sign_in_needed"],
            "Sign in to NEAR AI to start a session."
        );
        assert_eq!(copy["sign_in_near_ai"], "Sign in");
        assert_eq!(copy["sign_in_near_ai_accessibility"], "Sign in to NEAR AI");
    }

    /// The star beside the model picker names its action both ways.
    #[test]
    fn the_favorite_star_has_its_words() {
        let copy = copy();
        assert_eq!(copy["model_favorite_add"], "Add to favorites");
        assert_eq!(copy["model_favorite_remove"], "Remove from favorites");
        // Approved by the owner 2026-11-04 (Settings copy pass 2, P217).
        assert_eq!(
            copy["model_favorite_unavailable"],
            "{model} is no longer available."
        );
        assert_eq!(
            copy["model_favorite_remove_named"],
            "Remove {model} from favorites"
        );
        assert_eq!(copy["favorites_title"], "Favorite models");
        // A saved model NEAR AI dropped falls back to the default.
        assert_eq!(
            copy["folder_model_unavailable"],
            "The saved model is no longer available, so the default is selected."
        );
    }

    /// The background model's "i" explains what the picker is for and
    /// why its list is shorter. Owner-approved wording, 2026-11-11.
    #[test]
    fn the_background_model_has_its_explanation() {
        let copy = copy();
        assert_eq!(copy["background_model_title"], "Background model");
        assert_eq!(
            copy["background_model_info"],
            "A smaller, faster model the tool uses for quick work in the \
             background, like naming the session and searching the code. Only \
             models at least as private as your main model are listed."
        );
    }

    /// The terminal choice reads these words, exactly as proposed.
    /// Owner-approved wording, 2026-11-03 (#1886 follow-up).
    #[test]
    fn the_herdr_and_rex_refusals_have_their_words() {
        let copy = copy();
        assert_eq!(
            copy["herdr_socket_untrusted"],
            "herdr's connection file can't be trusted. Remove it or check its permissions."
        );
        assert_eq!(copy["rex_not_ready"], "Rex didn't open in time. Try again.");
    }

    #[test]
    fn the_terminal_choice_has_its_words() {
        let copy = copy();
        assert_eq!(copy["terminal_choice"], "Open sessions in");
        assert_eq!(copy["herdr_grouping"], "Group sessions in herdr");
        assert_eq!(
            copy["terminal_not_found"],
            concat!(
                "{terminal} wasn't found on ",
                crate::this_computer!(),
                ". Choose another in Settings."
            )
        );
    }

    /// Show, Stop and Start again on a session row read these words
    /// (Ron, #1407, 2026-10-14).
    #[test]
    fn the_session_row_actions_have_their_words() {
        let copy = copy();
        assert_eq!(copy["show"], "Show");
        assert_eq!(copy["stop"], "Stop");
        assert_eq!(copy["stop_question"], "Stop this session?");
        assert_eq!(
            copy["stop_description"],
            "{tool} stops what it's doing in {folder}."
        );
        assert_eq!(copy["start_again"], "Start again");
        assert_eq!(copy["resume"], "Resume");
        assert_eq!(copy["copy_resume_command"], "Copy resume command");
        assert_eq!(copy["resumed"], "Resumed");
        assert_eq!(copy["resumed_from"], "Continues {time}");
        assert_eq!(copy["copied"], "Copied");
        assert_eq!(copy["cancel"], "Cancel");
        assert_eq!(copy["dismiss"], "Dismiss");
    }

    /// Every lifecycle and sign-in state a shell can be sent has a label,
    /// so no shell draws the raw wire value.
    #[test]
    fn every_session_and_auth_state_has_a_label() {
        let copy = copy();
        for state in [
            SessionState::Starting,
            SessionState::Running,
            SessionState::Exited,
            SessionState::Failed,
            SessionState::Unknown,
        ] {
            let key = key("state", state);
            assert!(copy[&key].is_string(), "missing {key}");
        }
        for state in [
            AuthState::SignInRequired,
            AuthState::Checking,
            AuthState::Ready,
            AuthState::Unavailable,
        ] {
            let key = key("auth", state);
            assert!(copy[&key].is_string(), "missing {key}");
        }
    }

    /// Ron's 2026-10-15 review of #1419: the install words, with `{tool}`
    /// filled with the tool's display name by every shell.
    #[test]
    fn the_install_words_are_the_approved_ones() {
        let copy = copy();
        assert_eq!(copy["tools_title"], "Coding tools");
        assert_eq!(copy["tools_empty"], "Install a coding tool to get started.");
        assert_eq!(
            copy["tool_unavailable"],
            concat!("{tool} wasn't found on ", crate::this_computer!(), ".")
        );
        assert_eq!(copy["install"], "Install");
        assert_eq!(copy["refresh"], "Refresh");
        for removed in ["opencode_export_scope", "not_installed", "check_again"] {
            assert!(copy.get(removed).is_none(), "{removed} should be gone");
        }
    }
}

#[cfg(test)]
mod red_team_setup_copy_tests {
    /// The Private AI tab's Red Team setup card and Settings' Red Team row
    /// read these (owner request 2026-11-19; DRAFT, NEEDS APPROVAL).
    #[test]
    fn the_red_team_setup_words_are_present() {
        let copy = super::copy();
        for key in [
            "red_team_setup_title",
            "red_team_setup_line",
            "red_team_setup_action",
            "red_team_setup_dismiss",
            "red_team_settings_line",
            "red_team_installed",
            "red_team_not_installed",
            "red_team_enable_action",
            "red_team_enable_explain",
            "red_team_group_enable_explain",
            "red_team_group_manual_setup",
            "red_team_home_unsupported",
            "red_team_enable_sign_out",
            "red_team_enable_restart",
            "red_team_enable_declined",
            "red_team_enable_failed",
        ] {
            assert!(
                copy[key].as_str().is_some_and(|w| !w.trim().is_empty()),
                "{key}"
            );
        }
    }
}

#[cfg(test)]
mod shell_failure_copy_tests {
    use super::{shell_failure_copy, shell_failures};

    #[test]
    fn the_owner_approved_words() {
        assert_eq!(
            shell_failures::CLIPBOARD_FAILED,
            "Couldn't copy. Try again."
        );
        assert_eq!(
            shell_failures::DAEMON_START_FAILED,
            "NEAR AI Gateway couldn't start its background service. Restart the app; if it keeps happening, reinstall it."
        );
    }

    #[test]
    fn the_abi_object_carries_exactly_the_two_lines() {
        let json = serde_json::to_value(shell_failure_copy()).unwrap();
        let keys: Vec<&str> = json
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(keys, ["clipboard_failed", "daemon_start_failed"]);
        assert_eq!(json["clipboard_failed"], shell_failures::CLIPBOARD_FAILED);
        assert_eq!(
            json["daemon_start_failed"],
            shell_failures::DAEMON_START_FAILED
        );
    }

    #[test]
    fn the_lines_name_no_path_no_error_text() {
        for line in [
            shell_failures::CLIPBOARD_FAILED,
            shell_failures::DAEMON_START_FAILED,
        ] {
            assert!(
                !line.contains('\\') && !line.contains('/') && !line.contains(':'),
                "{line}"
            );
        }
    }
}
