# Sample prompt: configure Near AI Gateway

Copy the prompt below into an AI agent that can use your terminal. Every choice in it starts with a safe default, so it works as it is; change any line first if you want something else. In the app, press Get started and sign in before you run it: the agent can only reach the app once setup in the app has begun.

---

Configure my Near AI Gateway app through its CLI.

My choices are below. Each one starts as a safe default; I may have changed some of them.

App: the production Near AI Gateway app on this computer.
Settings: keep my current settings.
Folders: keep each folder's current rule. Do not turn on automatic contributing.
Trace value: tell me the estimated value of my traces that are waiting, where the app has an estimate.
Setup: leave setup for me to finish in the app.
Data uses: keep my current data uses. If none are chosen yet, choose only the required use.

Use the app's bundled `near-ai` CLI when available and its matching channel/configuration directory. Read `--version` and `--help`; first run `--json config show`, which requires the running daemon without creating missing state. Only after it succeeds, check `--json daemon status` and confirm `daemon_running: true`. If `config show` reports `daemon-unreachable` while the app is open and I have not yet pressed Get started, setup in the app has not begun: ask me to press Get started in the app, choose my tools and sign in, then try again. Otherwise check that you are using the app's state directory and can open its socket, and report the failure. If the selected app is not installed or not running, explain that instead of changing another app or creating offline state.

1. Read `--json config schema` and `--json config show`. Use the running daemon's schema to discover supported settings. Do not infer writable fields from the full settings output or edit settings files directly.
2. Read `--json daemon projects` to identify folder paths, saved `folder_mode`, effective `mode`, and backlog scope. Read `--json daemon pending` for requested trace estimates. Report an absent estimate as unknown. `settlement_estimate.low_usd_micros` and `high_usd_micros` are an estimated inference-credit range: divide by 1,000,000 for dollars, never promise payment, and never interpret legacy `credit_estimate` as dollars. Inspect aggregate provenance from `daemon status` if available. Mark any saved-state response as stale rather than live.
3. If I asked to change no settings, skip this step. Otherwise create a minimal JSON object containing only my requested supported settings. Run `--json config preview --file <patch-file>` and inspect every resulting change, including canonical/alias fields and redacted changes. If the preview matches my request, run `--json config apply --file <patch-file>` and read the resulting settings/runtime status. Ask only when my requested scope is unclear or the proposed changes exceed it. An approved settings change is not permission to enroll, upload traces, or change accounts.
4. For explicitly requested folder changes, use `daemon project <absolute-path> --mode ignore|notify|auto`. For new traces only, use `--mode auto --from-now`. Use `--include-backlog` only if I requested existing traces too. Automatic mode otherwise includes backlog by default, so do not omit the scope flag. Do not select the unresolved-folder bucket for automatic mode.
5. If I asked you to finish setup, read `--json config setup`, including the available data-use descriptions and missing prerequisites. You may choose the data-use scopes on my behalf when I delegate that choice. Run `--json config complete --scopes <comma-separated-scope-names>` to save that choice and finish setup, or omit `--scopes` to retain an already chosen scope set. `debugging_evaluation` alone chooses no optional uses. Do not require a second choice in the graphical app or edit its preferences. If sign-in is missing, ask me to sign in in the app and retry completion after I have. If enrollment or source declarations are missing, handle those only within my authorized scope and retry completion after they succeed.
6. Verify settings with `config show`, folder policies with `daemon projects`, setup completion with `config setup`, and live status with `daemon status`. Report what changed, what remains unknown, and anything that requires browser sign-in or app permissions. Confirm `setup_complete: true` when finishing setup was requested. Saving a preference does not prove a service started successfully. Never expose secrets or claim that preview applied a change.

Do not approve or submit individual traces, enroll an account, forget credentials, start a second daemon, or change unrequested settings. Preserve unrelated settings. If commands are unavailable in this version, report the needed app/CLI update rather than bypassing the API.
