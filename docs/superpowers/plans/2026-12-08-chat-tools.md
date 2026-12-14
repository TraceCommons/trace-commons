# Chat tools Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Gateway Chat can search the web, read and change files in folders the user picked, and read and change GitHub repositories. Every write is shown and approved, on macOS and Windows, from one daemon implementation.

**Architecture:** The contributor daemon runs the tool loop. A Chat turn becomes a series of round trips through the existing chat route (IronWire on `127.0.0.1:{port}`). Each round trip streams, collects `tool_calls`, classifies and runs them, waits for the shell's approval on writes, persists assistant, tool and reasoning records, and sends the next round trip. Tools live in `daemon/chat/tools/`: native `cap-std` file tools, Brave web search with a guarded page fetch, and a minimal hand-written MCP client for GitHub's hosted server. The shells only draw the Tools menu, the tool-call lines, the approval card and a Settings section.

**Tech Stack:** Rust (tokio, reqwest 0.12, rusqlite, serde_json, `cap-std` 4.x, new and approved), SwiftUI (macOS), WinUI 3 / C# (Windows).

**Spec:** `docs/superpowers/specs/2026-12-07-chat-tools-design.md`, approved by the owner on 2026-12-08. Read it before any task. This plan argues from it and does not repeat its rationale.

## Borrowed from opencode

Twelve ideas come from opencode (`anomalyco/opencode`, commit 4940003e, MIT). They are ported as behaviour, not copied as code. Where a port follows its logic closely, add a one-line comment naming the source file and its MIT notice. Each one is folded into a task below:

- edit matching tolerance and the miss hint (`tool/plugin/edit.ts`): Task 4;
- paged reads with a `next` position (`tool/plugin/read.ts`): Task 4;
- Deny with a reason returned to the model (`permission.ts`, `CorrectedError`): Tasks 5, 6, 11 and 15;
- an `Accept` header that prefers markdown (`tool/plugin/webfetch.ts`): Task 7;
- the userinfo trap `https://a.com@evil.com` (`permission.ts`): Task 7;
- case-insensitive path comparison on macOS and Windows (`permission/policy.ts`): Task 3;
- MCP `isError` and structured results (`tool/mcp.ts`): Task 9;
- web search errors as fixed status messages, never the provider's body (`tool/plugin/websearch.ts`): Task 7;
- waiting out a rate limit before searching again (`websearch.ts`, `cooldownMillis`; Brave signals it with `X-RateLimit-Reset`, not `Retry-After`): Task 7;
- results as markdown blocks with a published date (`tool/plugin/websearch.ts`): Task 7;
- the current year in the tool description (`tool/plugin/websearch.ts`): Task 7;
- a fixed "no results" text (`tool/plugin/websearch.ts`): Task 7.

## Global Constraints

- **Licence:** all new code is in `trace-commons-contributor` (MIT OR Apache-2.0). Never add an AGPL crate to it.
- **Dependencies:** the only new one is `cap-std` (approved; `cap-fs-ext` only if needed). Before adding it, run `cargo tree -p trace-commons-contributor -e normal | wc -l` before and after, and run all four `cargo deny` license runs from the repo CLAUDE.md. Its `rust-version` must be at or below 1.96 (the `builds at the declared MSRV floor` job). Add no other crate.
  - HTML to text: a minimal stripper (no `html2text` or `scraper`; neither is in the contributor graph).
  - Glob matching: inline `*` and `?` (no `glob` crate).
  - Diffs: an inline single-hunk unified diff (no `similar` or `diffy`).
- **Logging and storage:** hash-only. Never log or store raw URLs, queries, paths, file contents, tokens or keys in log lines or error labels. Tool results are stored in `chat.sqlite` as conversation content, like messages are today.
- **Secrets:** the Brave key and the GitHub token live only in the OS credential store, via `OsSecretBackend` in `trace-commons-contributor-platform`. They never go in `settings`, a tool result, a trace, an IPC event or a log.
- **Fail closed:** an unknown tool, an unknown action value, an unknown folder id, or a missing key or token is a tool error result, never a fallback.
- **Bounds (verbatim from the spec):**
  - 10 round trips per turn.
  - 8 tool calls per round trip.
  - 64 KiB of tool-result text sent to the model, with a marker when cut.
  - 1 MiB file reads from disk.
  - 30 s per network tool call, 10 s per file tool call.
  - `fetch_page`: 3 redirects at most, a 2 MiB body cap, http and https only.
  - `web_search`: at most 10 results.
- **Defaults:** every tool group starts off. Tool state is per thread and stored with the thread.
- **Copy:** every new user-facing string goes in `chat_copy.rs` (Chat) or `managed/copy.rs` (Settings), marked `DRAFT, NEEDS APPROVAL`. Follow `docs/ui-copy-guide.md`. No new notice ships until the owner approves both the notice and its wording (CLAUDE.md "No new notices"). The copy list is in the Handoff section.
- **Builds and tests:**
  - Run every build and test through `~/.claude/turn-locks/turn.sh build|test "<label>" -- <cmd>`. Read `~/.claude/turn-locks/RULES.txt` first.
  - Per the repo CLAUDE.md "Executing a multi-task plan", each task runs only `cargo check -p trace-commons-contributor --all-targets`. Each task writes its tests but does not run them, and its report lists the tests written and not run. The full run happens once, in Task 16.
- **Tests:** follow the global TDD guidance.
  - Keep security, confinement, partial-write, key-handling and untrusted-parsing tests. Use table-driven tests where inputs vary.
  - Write no copy or format tests beyond the existing `chat_copy` round-trip and placeholder tests, which pick up new fields on their own.
- **Commits:** short imperative subjects, no `feat:` prefixes, no emojis. End each with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`. Touch ID signing applies: on `WAIT_FOR_HUMAN`, stop and tell the user; never bypass it.

## Review Focus

These are the conditions the spec implies but does not test directly. Each line names the task whose tests pin it.

1. **A turn cancelled or failed between a tool-call message and its results.** A user expects the next turn to work. Today the replay would send an assistant `tool_calls` message with no matching `tool` messages, and every OpenAI-compatible upstream rejects that with a 400. Fix: on cancel or error, persist a `cancelled` tool result for every call without one, and have `build_openai_messages` drop a tool-call message whose calls lack results. Pinned in Task 2 and Task 6.
2. **The file changes between the approval preview and the write.** The user approved a specific diff, so a different change must not land. Fix: hash the preview's base content and refuse the write if the file's hash differs at run time. Pinned in Task 4.
3. **A picked folder that contains the daemon's own state.** If the user picks a home folder, the model could read `chat.sqlite`, settings, or staged traces. Fix: refuse to add a folder that is, contains, or lies inside the daemon state dir or the app support dir. Pinned in Task 3.
4. **SSRF through an IP-literal URL or an IPv4-mapped IPv6 address.** A DNS-resolver filter never sees `http://127.0.0.1/` or `http://[::ffff:10.0.0.1]/`. Fix: check literal hosts directly, and normalise mapped addresses before the range check. Pinned in Task 7.
5. **A model that rejects `tools`.** A 400 must not be shown as a generic upstream failure, and the next turn must not retry tools blindly. Fix: label the error `chat-model-no-tools` and mark the model in memory. Pinned in Task 6.

---

## Part A: daemon core and local files

This part is one PR. After it merges, the daemon can run file tools end to end over IPC, with no shell UI yet.

### Task 1: Add `cap-std` and the tools module skeleton

**Files:**
- Modify: `crates/trace-commons-contributor/Cargo.toml` (add `cap-std = "4"` with a comment giving the approval date 2026-12-07 and the measured package delta)
- Modify: `Cargo.lock`; `crates/trace-commons-contributor-gtk/Cargo.lock` and `tauri-desktop/src-tauri/Cargo.lock` only if they resolve the contributor crate (check with `grep -l trace-commons-contributor */Cargo.lock`)
- Create: `crates/trace-commons-contributor/src/daemon/chat/tools/mod.rs`
- Modify: `crates/trace-commons-contributor/src/daemon/chat/mod.rs` (`pub mod tools;`)
- Modify: `~/.claude/approved-dependencies.md` (record the resolved version)

**Interfaces (Produces):**
```rust
pub enum ToolGroup { Files, Web, GitHub }              // serde: "files" | "web" | "github"
pub enum ToolClass { Read, Write, AlwaysAsk, NotOffered }
pub struct ToolCallRequest { pub id: String, pub name: String, pub arguments: String }
pub struct ToolInvocation { pub group: ToolGroup, pub class: ToolClass,
    pub action: Option<String>, pub target: Option<String>, pub args: serde_json::Value }
pub enum ToolOutcome { Ran, Declined, Error, Cancelled }   // serde snake_case
pub struct ToolResult { pub outcome: ToolOutcome, pub text: String, pub outside_content: bool }
pub const MAX_ROUND_TRIPS: usize = 10;
pub const MAX_CALLS_PER_ROUND: usize = 8;
pub const MAX_RESULT_BYTES: usize = 64 * 1024;
pub const FILE_TOOL_TIMEOUT: Duration = Duration::from_secs(10);
pub const NET_TOOL_TIMEOUT: Duration = Duration::from_secs(30);
pub fn cap_result(text: &str) -> String;  // UTF-8-safe cut at MAX_RESULT_BYTES plus the marker "\n[result cut at 64 KiB]"
pub fn tool_definitions(groups: &[ToolGroup], ctx: &ToolContext) -> Vec<serde_json::Value>; // OpenAI `tools` entries
```
`ToolContext` holds the folder list (Task 3), whether the Brave key and GitHub token are present, and the GitHub tool list (Task 9). In this task it carries folders only, plus `Option` fields that later tasks fill.

- [ ] **Step 1:** Add the dependency and record `cargo tree -p trace-commons-contributor -e normal | wc -l` before and after in the Cargo.toml comment. Run the four `cargo deny ... check licenses` commands. Expected: no new denials.
- [ ] **Step 2:** Write the module with the types above. In `cap_result`, reuse `stream::utf8_floor_boundary` (make it `pub(super)`).
- [ ] **Step 3:** `cargo check -p trace-commons-contributor --all-targets`. Expected: clean.
- [ ] **Step 4:** Commit: `Add cap-std and the Chat tools module`.

### Task 2: Chat store schema v2: tool records and per-thread tool state

**Files:**
- Modify: `crates/trace-commons-contributor/src/daemon/chat/store.rs`
- Modify: `crates/trace-commons-contributor/src/daemon/chat/stream.rs` (`build_openai_messages`)

**Decisions (the builder's, made here):**
- Each round trip produces exactly one assistant message row, so `chat_receipts` stays keyed by message and needs no change. Messages of one turn share a new `turn_id`. `chat_get_receipt` on a turn's final message also returns the earlier rows of the same turn (Task 6).
- The migration from `user_version` 1 to 2 runs inside one transaction:
  ```sql
  ALTER TABLE chat_threads  ADD COLUMN enabled_tools TEXT NOT NULL DEFAULT '[]';
  ALTER TABLE chat_messages ADD COLUMN turn_id TEXT;
  ALTER TABLE chat_messages ADD COLUMN reasoning_content TEXT;
  ALTER TABLE chat_messages ADD COLUMN tool_calls_json TEXT;   -- assistant only: [{id,name,arguments}]
  ALTER TABLE chat_messages ADD COLUMN tool_call_id TEXT;      -- role 'tool' only
  ALTER TABLE chat_messages ADD COLUMN tool_name TEXT;
  ALTER TABLE chat_messages ADD COLUMN tool_class TEXT;
  ALTER TABLE chat_messages ADD COLUMN tool_target TEXT;       -- folder display name or owner/repo
  ALTER TABLE chat_messages ADD COLUMN tool_outcome TEXT;      -- ran|declined|error|cancelled
  ```
  `SCHEMA_SQL` for a fresh database creates the v2 shape directly. Version 0 runs `SCHEMA_SQL` and sets 2. Version 1 migrates. Version 2 opens as is. Anything else stays `StorageUnavailable`.

**Interfaces (Produces):**
```rust
pub struct ToolCallView { pub id: String, pub name: String, pub arguments: String }
pub struct ToolResultView { pub tool_call_id: String, pub name: String, pub class: String,
    pub target: Option<String>, pub outcome: String }
// ChatMessage gains, all #[serde(default, skip_serializing_if = "Option::is_none")]:
//   turn_id: Option<Uuid>, tool_calls: Option<Vec<ToolCallView>>, tool: Option<ToolResultView>
// ChatThreadSummary gains: enabled_tools: Vec<ToolGroup>
// ChatMessageWithAttachments gains: reasoning_content: Option<String>

// On both ChatStore and EphemeralStore, with matching signatures:
fn finalize_assistant_tool_calls(&self, message_id: Uuid, content: &str,
    reasoning: Option<&str>, calls: &[ToolCallView]) -> Result<(), ChatStoreError>;
fn append_tool_result(&self, thread_id: Uuid, turn_id: Uuid, view: &ToolResultView,
    content: &str) -> Result<ChatMessage, ChatStoreError>;
fn append_assistant_placeholder(&self, thread_id: Uuid, turn_id: Uuid, model_id: &str,
    tier: &str) -> Result<Uuid, ChatStoreError>;
fn set_enabled_tools(&self, thread_id: Uuid, groups: &[ToolGroup]) -> Result<(), ChatStoreError>;
// append_turn and prepare_regenerate gain a turn_id: Uuid parameter, stored on both rows.
```

- [ ] **Step 1: Write the failing tests** in `store.rs` `mod tests`:
  - `migrates_v1_database_to_v2_keeping_rows`: build a v1 database with `SCHEMA_SQL` as of `origin/main`. Copy the v1 DDL into the test as a constant; do not import it. Add a thread and two messages, then reopen. Assert `user_version == 2`, the rows are intact, `enabled_tools == []`, and `turn_id` is NULL.
  - `replay_drops_tool_calls_without_results_and_keeps_complete_rounds` (table-driven, through `build_openai_messages`). Assert, for each row:
    1. A complete round (assistant with 2 calls, then 2 tool rows) replays as one assistant message with `tool_calls` (OpenAI shape `{id,type:"function",function:{name,arguments}}`), `reasoning_content` when present, and two `{role:"tool",tool_call_id,content}`.
    2. An assistant with 2 calls and only 1 tool row is dropped along with that tool row.
    3. A `cancelled` tool row still counts as a result and replays its content.
- [ ] **Step 2:** `cargo check -p trace-commons-contributor --all-targets`. Expected: compile errors for the missing functions. That counts as the fail state, because tests are not run per task.
- [ ] **Step 3: Implement** the migration, the new columns in every `SELECT`/`INSERT`, the store functions on both stores, and the replay rules in `build_openai_messages`:
  - Include `role: "tool"` rows.
  - Include an assistant row that has `tool_calls` even when its content is empty.
  - Status rules for an assistant tool-call row: include it when `Complete`. Include it when `Cancelled` only if every call has a tool row.
- [ ] **Step 4:** `cargo check -p trace-commons-contributor --all-targets`. Expected: clean.
- [ ] **Step 5:** Commit: `Store Chat tool calls, tool results and per-thread tool state`.

### Task 3: Tool folders in settings

**Files:**
- Modify: `crates/trace-commons-contributor/src/daemon/settings.rs`
- Create: `crates/trace-commons-contributor/src/daemon/chat/tools/folders.rs`

**Interfaces (Produces):**
```rust
// settings.rs: new field, merged by key "chat_tool_folders" like "managed_favorite_models"
pub struct ChatToolFolder { pub id: Uuid, pub display_name: String, pub path: PathBuf }
pub chat_tool_folders: Vec<ChatToolFolder>,     // max 16 entries
// folders.rs
pub fn short_id(id: Uuid) -> String;                 // first 8 hex chars: what the model sees
pub fn resolve(folders: &[ChatToolFolder], short: &str) -> Option<&ChatToolFolder>;
pub fn validate_new_folder(path: &Path, forbidden: &[PathBuf]) -> Result<PathBuf, FolderError>;
//   canonicalizes; refuses: not absolute, not a dir, filesystem root, and any path that
//   is, contains, or lies inside one of `forbidden` (daemon state dir, app support dir).
//   The comparison ignores case on macOS and Windows, whose file systems do (from opencode's
//   permission/policy.ts), and is exact elsewhere.
```
The settings merge accepts `{"chat_tool_folders": {"add": {"path": "..."}}}` and `{"chat_tool_folders": {"remove": "<uuid>"}}`. Adding sets `display_name` from the last path component and a new `Uuid`. The shell never sends an id for an add.

- [ ] **Step 1: Write the failing test** `validate_new_folder_refuses_state_dir_overlap_and_root` (table-driven, `tempfile` dirs). Assert:
  - The root `/` is refused (on Windows, `C:\`).
  - The state dir itself, its parent and a child of it are each refused.
  - A sibling folder is accepted.
  - A symlink to the state dir is refused once canonicalized.
  - A relative path is refused.
  - On macOS and Windows only, the state dir spelled in different letter case is refused.
- [ ] **Step 2:** Implement and wire the merge. The forbidden list is `ConfigStore::dir()` and its parent app-support dir, read from where `ChatStore::open` gets its dir.
- [ ] **Step 3:** `cargo check`. Commit: `Let the user pick folders for Chat file tools`.

### Task 4: Native file tools on `cap-std`

**Files:**
- Create: `crates/trace-commons-contributor/src/daemon/chat/tools/files.rs`
- Create: `crates/trace-commons-contributor/src/daemon/chat/tools/diff.rs`
- Test: `crates/trace-commons-contributor/src/daemon/chat/tools/files_tests.rs` (`#[cfg(test)] #[path]` from `files.rs`)

**Interfaces (Produces):**
```rust
pub const FILE_READ_TOOLS: &[&str] = &["list_directory","read_file","search_files","get_file_info"];
pub const FILE_WRITE_TOOLS: &[&str] = &["write_file","edit_file","create_directory","move_file"];
pub const MAX_FILE_READ_BYTES: u64 = 1024 * 1024;
pub fn check_relative_path(rel: &str) -> Result<(), FileToolError>;  // per component, all platforms
pub fn preview(folder: &ChatToolFolder, name: &str, args: &Value) -> Result<FilePreview, FileToolError>;
pub fn run(folder: &ChatToolFolder, name: &str, args: &Value, approved: Option<&FilePreview>)
    -> Result<String, FileToolError>;
pub struct FilePreview { pub rel_path: String, pub kind: PreviewKind /* NewFile{content} | Diff{unified} | Mkdir | Move{to} */,
    pub base_sha256: Option<[u8; 32]> }
// diff.rs
pub fn single_hunk_unified(rel_path: &str, old: &str, new: &str) -> String; // trims common prefix/suffix lines, 3 lines of context
pub fn apply_edits(content: &str, edits: &[(String, String)]) -> Result<String, EditError>;
    // each old_text must match exactly once; see "Edit matching" below
pub enum EditError { NotFound { hint: Option<String> }, Ambiguous { count: usize }, NoChange }
pub fn miss_hint(content: &str, old_text: &str, new_text: &str) -> Option<String>;
pub const MAX_READ_LINES: usize = 2000;     // per read_file page
pub const MAX_LIST_ENTRIES: usize = 500;    // per list_directory page
```
Arguments, as JSON objects (the `parameters` schema goes in `tool_definitions`):
- `list_directory {folder, path, offset?}`: pages of `MAX_LIST_ENTRIES`, sorted by name, ending with `[next: offset N]` when more remain.
- `read_file {folder, path, offset?, limit?}`: `offset` is the 1-based first line, and `limit` defaults to and is capped at `MAX_READ_LINES`. Output lines are numbered `N: text`. When more remains, the result ends with `[next: offset N]`. The whole page must also fit the 64 KiB result cap: stop at the last whole line that fits, and give `next` from there.
- `search_files {folder, path, pattern}`: `*` and `?` only, depth 8, 200 results, 10,000 entries visited, no following symlinked dirs
- `get_file_info {folder, path}`: size, kind, modified, link count
- `write_file {folder, path, content}`
- `edit_file {folder, path, edits:[{old_text,new_text}]}`
- `create_directory {folder, path}`
- `move_file {folder, from, to}`

Rules (from the spec):
- Every open goes through `cap_std::fs::Dir::open_ambient_dir(&folder.path, ambient_authority())`, opened per call.
- `check_relative_path` refuses:
  - empty paths, NUL, absolute paths, and `\\?\` or `\\.\` prefixes;
  - `:` in any component;
  - reserved device names (CON, PRN, AUX, NUL, COM1-9, LPT1-9, and the superscript ¹²³ forms), case-insensitive, with any extension;
  - components ending in `.` or space.

  Apply these on every OS, so a folder shared with Windows behaves the same.
- Text only: refuse a file that has a NUL in its first 8 KiB or that is not UTF-8.
- Writes:
  - Write the content to `.<name>.tc-tmp-<uuid>` in the same directory and fsync it.
  - Replacing a file: `rename` the temp file over the target.
  - Creating a file: `hard_link` the temp file to the target (this fails if the target exists), then remove the temp file.
  - `move_file` fails if the destination exists.
- When `approved` is `Some` and has `base_sha256`, re-read the file and refuse with `FileToolError::ChangedSincePreview` on a mismatch (Review Focus 2).
- Error text is one of a fixed set of labels plus the relative path. It never contains the absolute folder path.

Edit matching (from opencode's `edit.ts`), applied per edit, in order, using the first pass that finds anything:
1. **Line endings:** match `old_text` (with CRLF turned into LF) against an LF-only view of the file. Map the match back to the original byte offsets. Write the replacement with the line ending of the region it replaces.
2. **Look-alike characters:** when pass 1 finds nothing, compare after a one-for-one swap: ‘ ’ ‚ ‛ to `'`, “ ” „ ‟ to `"`, ‐ ‑ ‒ – — ― − to `-`, and U+00A0, U+2002-U+200A, U+202F, U+205F and U+3000 to a space. Each swap is one character for one character, so offsets stay valid.
3. **Trailing whitespace:** when pass 2 finds nothing, match whole lines with trailing whitespace ignored.

Whichever pass matches, it must match exactly once, or the edit fails with `Ambiguous`. The approval diff is built from the real result, so a looser match cannot hide a change. When nothing matches, `miss_hint` returns, in this order:
- "new_text is already in the file, so this edit may already be applied", when `new_text` (at least 20 non-space characters) is found after the pass 2 swap;
- otherwise the closest lines, numbered like `read_file`. Each line of `old_text` that holds a letter or digit votes for a start position, by matching file lines with all whitespace ignored. The position with the most votes wins, and at least half the voting lines must agree. Show only the span from the first to the last matching line, at most 12 lines of at most 200 characters each.

- [ ] **Step 1: Write the failing tests** (unix-only cases marked `#[cfg(unix)]`):
  - `path_checks_refuse_escape_and_windows_names` (table): reject `../x`, `a/../../x`, `/etc/passwd`, `C:\x`, `\\?\C:\x`, `a:b`, `CON`, `con.txt`, `COM¹`, `name.`, `name `, `a\0b`, `""`. Accept `a/b.txt`, `.hidden`, `dir-evil/x`.
  - `prefix_sibling_is_not_inside` (from the reference server): with folder `dir` and a sibling `dir-evil`, reading `../dir-evil/secret` is refused.
  - `symlinks_leaving_the_folder_are_refused_and_inside_ones_work`: an outside link is refused for read, write, list and search. An inside link reads. `search_files` does not descend a symlinked dir.
  - `symlink_swap_race_never_reads_outside`: one thread flips `link` between `inside.txt` and an outside file 2,000 times while the main thread calls `read_file link` 2,000 times. Assert that no result ever contains the outside file's marker string.
  - `write_is_atomic_and_create_is_exclusive`:
    - After `run(write_file)` on an existing file, no `.tc-tmp-` file remains.
    - A create on an existing path errors.
    - A preview `base_sha256` mismatch errors with `ChangedSincePreview` and leaves the file unchanged.
  - `edit_matching_passes_and_hints` (table):
    - A CRLF file edited with an LF `old_text` keeps CRLF on every line, the edited ones included.
    - A curly-quote `old_text` matches a straight-quote file.
    - Trailing spaces in the file do not block a match.
    - Two matches in the winning pass give `Ambiguous`, and the file stays unchanged.
    - A miss whose `new_text` is already present gives the "already applied" hint.
    - A miss with one changed line gives the numbered closest lines, at most 12.
    - A miss sharing no lines gives no hint.
  - `read_pages_with_next`: a 2,500-line file returns lines 1-2000 and `[next: offset 2001]`. `offset 2001` returns the rest with no `next`. A file of 10 lines of 10 KiB stops before 64 KiB on a line boundary and gives `next`.
  - `refuses_binary_and_oversized_reads`: a NUL byte, invalid UTF-8, and 1 MiB plus 1 byte each give an error.
  - `junction_leaving_the_folder_is_refused` (`#[cfg(windows)]`, run by the `windows contributor crate tests` CI job): a junction to an outside dir is refused for read and list.
- [ ] **Step 2:** `cargo check`. Expected: compile errors (fail state).
- [ ] **Step 3:** Implement `files.rs` and `diff.rs` as specified.
- [ ] **Step 4:** `cargo check -p trace-commons-contributor --all-targets`. Expected: clean.
- [ ] **Step 5:** Commit: `Add confined file tools for Chat on cap-std`.

### Task 5: Classification, allowances and pending approvals

**Files:**
- Create: `crates/trace-commons-contributor/src/daemon/chat/tools/policy.rs`
- Modify: `crates/trace-commons-contributor/src/daemon/chat/mod.rs` (hold `ToolSessions` on `ChatService`)

**Interfaces (Produces):**
```rust
pub struct GrantKey { pub tool: String, pub action: Option<String>, pub target: String }
pub enum Decision { Allow, AllowForChat, Deny { feedback: Option<String> } }
    // wire: {"decision": "allow" | "allow_for_chat" | "deny", "feedback"?: string (max 2 KiB, deny only)}
pub enum Gate { RunNow, Ask { offer_allow_for_chat: bool } }
pub struct ToolSessions { /* Mutex<HashMap<Uuid /*thread*/, ThreadToolState>> + pending approvals */ }
impl ToolSessions {
    pub fn gate(&self, thread: Uuid, inv: &ToolInvocation) -> Gate;
    pub fn record_decision(&self, thread: Uuid, key: &GrantKey, d: Decision);
    pub fn note_outside_content(&self, thread: Uuid);   // clears every grant of the thread
    pub fn forget_thread(&self, thread: Uuid);           // on thread delete
    pub fn register_pending(&self, call_id: Uuid) -> tokio::sync::oneshot::Receiver<Decision>;
    pub fn resolve_pending(&self, call_id: Uuid, d: Decision) -> bool;   // false if unknown
    pub fn decline_all_pending_for(&self, thread: Uuid);
}
pub const APPROVAL_WAIT: Duration = Duration::from_secs(15 * 60);   // my call: unanswered = declined
```
Rules:
- `Read` gives `RunNow`, and `NotOffered` is never reached because it is never sent.
- `Write`:
  - A live grant for the `GrantKey` gives `RunNow`.
  - Otherwise `Ask`, with `offer_allow_for_chat = true` once an earlier `Allow` for the same key exists in this thread. The first prompt offers Allow and Deny only.
- `AlwaysAsk` always gives `Ask { offer_allow_for_chat: false }`.
- A call without a target (`target == ""`) never matches a grant.
- `note_outside_content` drops every grant and every "allowed once" mark of the thread, so the next write asks again from the start.
- State is in memory only. It dies with the daemon, which matches "the app quitting".

- [ ] **Step 1: Write the failing test** `allowance_is_scoped_and_ends_on_outside_content` (table of steps):
  1. The first write asks with no allow-for-chat offer.
  2. After `Allow`, the same key asks again, now with the offer.
  3. After `AllowForChat` it runs.
  4. A different action on the same tool asks.
  5. The same tool on another target asks.
  6. `AlwaysAsk` asks even after a grant.
  7. After `note_outside_content`, the granted key asks with no offer.
  8. `resolve_pending` on an unknown id returns false.
- [ ] **Step 2:** Implement. `cargo check`. Commit: `Classify Chat tool calls and track per-chat allowances`.

### Task 6: The tool loop in the stream task, and its IPC

**Files:**
- Modify: `crates/trace-commons-contributor/src/daemon/chat/stream.rs`
- Create: `crates/trace-commons-contributor/src/daemon/chat/turn.rs`
- Modify: `crates/trace-commons-contributor/src/daemon/chat/mod.rs`
- Modify: `crates/trace-commons-contributor/src/daemon/ipc.rs` (only where method or event counts are asserted)
- Modify: `docs/superpowers/plans/2026-12-04-gateway-chat-main-experience.md` §2.3 (add the new methods and events to the canonical list)

**Interfaces:**
- Consumes:
  - from Task 1: `ToolCallRequest`, `ToolResult`, `cap_result`, `tool_definitions`, and the bounds;
  - from Task 2: the store functions;
  - from Task 4: `files::preview` and `files::run`;
  - from Task 5: `ToolSessions`.
- Produces:
```rust
// stream.rs: SseEvent::Chunk gains
//   tool_calls: Vec<ToolCallDelta>, reasoning: Option<String>, finish_reason: Option<String>
pub(crate) struct ToolCallDelta { pub index: u32, pub id: Option<String>, pub name: Option<String>, pub arguments: Option<String> }
// StreamAccum gains: calls: BTreeMap<u32, ToolCallRequest>, reasoning: String, finish_reason: Option<String>
pub(crate) enum RoundOutcome { Final { chat_id: Option<String> }, ToolCalls { calls: Vec<ToolCallRequest>, reasoning: String, chat_id: Option<String> },
    Cancelled, Failed(&'static str) }
pub(crate) async fn run_round_trip(shared: &DaemonShared, job: &mut StreamJob, tools: &[Value]) -> RoundOutcome;
// turn.rs
pub(crate) async fn run_turn(shared: Arc<DaemonShared>, job: StreamJob);  // replaces the spawn of run_stream
pub const ERR_CHAT_MODEL_NO_TOOLS: &str = "chat-model-no-tools";
pub const ERR_CHAT_TOOL_ROUNDS_EXCEEDED: &str = "chat-tool-rounds-exceeded";
```
New IPC methods: `CHAT_METHODS` goes from 9 to 13, and the dry-run list gains the first four.

| Method | Params | Result |
|---|---|---|
| `chat_list_tools` | `{thread_id?, model_id?}` | `{groups:[{group, enabled, ready, needs: null\|"folder"\|"brave_key"\|"github_token", tools:[name]}], model_supports_tools: bool, folders:[{id: short_id, display_name}]}` |
| `chat_set_tool_enabled` | `{thread_id, group, enabled}` | `{enabled_tools:[group]}` |
| `chat_resolve_tool_call` | `{call_id, decision, feedback?}` | `{resolved: bool}` |
| `chat_set_tool_credential` | `{kind: "brave"\|"github", value: string\|null}` | `{stored: bool}` (wired to storage in Tasks 7 and 9; in this task it returns `chat-tool-credential-unavailable`) |
| `chat_send_message`, `chat_create_thread` | gain optional `enabled_tools:[group]`, used only when the thread is new | |

New opt-in events: `CHAT_OPT_IN_EVENTS` goes from 5 to 8.

| Event | Payload |
|---|---|
| `chat_tool_call_started` | `{stream_id, thread_id, message_id, call_id, tool, group, class, target}` |
| `chat_tool_approval_requested` | `{stream_id, thread_id, call_id, tool, action, class, target, offer_allow_for_chat, preview}`. `preview` is `{kind:"file_new",path,content}`, `{kind:"file_diff",path,diff}`, `{kind:"file_mkdir",path}`, `{kind:"file_move",from,to}`, or `{kind:"fields",fields:[{name,value}]}`, each capped at 256 KiB |
| `chat_tool_call_finished` | `{stream_id, thread_id, call_id, tool, outcome, tool_message_id}` |

`call_id` is a daemon `Uuid`, not the model's id.

The loop (`run_turn`):
- Each round:
  - If the model is in `ChatService::no_tool_models` or no group is enabled, send no `tools`.
  - Otherwise send `tools` and `tool_choice: "auto"`, keep `stream_options.include_usage`, and leave `parallel_tool_calls` unset.
- `ToolCalls`:
  - Persist with `finalize_assistant_tool_calls`.
  - Calls beyond 8 get an `Error` result: "too many tool calls in one step".
  - For each call, in order:
    1. Parse the arguments. Invalid JSON gives an `Error` result.
    2. Classify.
    3. `Ask` publishes the approval event and waits on the receiver, `APPROVAL_WAIT`, or cancel. Cancel or timeout counts as `Declined`. A `Declined` result's text is "The user declined this call." With feedback (from opencode's `CorrectedError`), it is "The user declined this call and said: <feedback>". The feedback is the user's own words, so it is not outside content and does not end an allowance. It is stored in the tool row like any result.
    4. Run under the per-group timeout.
    5. Persist with `append_tool_result`.
    6. Publish `finished`.
    7. If the result has `outside_content`, call `note_outside_content`.
  - Then `append_assistant_placeholder` and loop.
- On cancel or error mid-round, persist a `Cancelled` result for every call that has none (Review Focus 1).
- `Final` runs the existing finalize, receipt and stage path unchanged, on the round's own message.
- Round 11 does not start. The last message is marked `Error` with `chat-tool-rounds-exceeded`.
- A tools-rejected upstream:
  - On HTTP 400 or 422 for a request that carried `tools`, read at most 4 KiB of the body into memory. Never log or store it.
  - Only on the turn's first round trip (no tool results in the request yet), and only when the body says tools are unsupported (it contains `tool` and one of `not support`, `unsupported`, `not enabled`, `enable-auto-tool-choice`, case-insensitive): fail the turn with `chat-model-no-tools` and add the model to `no_tool_models` (a `Mutex<HashSet<String>>` on `ChatService`, in memory). A later round's 400, such as a history or schema error that mentions `tool`, never marks the model. The phrase list is a guess: no real upstream rejection body is recorded yet.
  - Otherwise keep `map_http_status_to_error`.
- `chat_get_receipt` for a message whose `turn_id` has earlier assistant rows adds `earlier_rounds: [ChatReceiptSummary]`, oldest first.
- `chat_delete_thread` calls `ToolSessions::forget_thread` and `decline_all_pending_for`. `chat_cancel_stream` calls `decline_all_pending_for`.

- [ ] **Step 1: Write the failing tests:**
  - `sse_collects_tool_calls_reasoning_and_finish_reason` in `stream.rs`. Feed the recorded live-test chunk sequence from the spec (index 0; id and name first; arguments in 3 fragments split across UTF-8 boundaries; `reasoning_content` chunks; `finish_reason:"tool_calls"`; `[DONE]`) through `SseDecoder` and `StreamAccum`. Assert one `ToolCallRequest` with joined arguments, the joined reasoning text, and no content delta forwarded. Add a second case with two indices interleaved, and a third where a later chunk has `name: null`.
  - `turn_loop_runs_files_tool_then_answers` in `turn.rs`, against an in-process fake upstream: an `axum` or `tokio` TCP listener on 127.0.0.1 that returns scripted SSE bodies per request, used as `route.port`. Check whether `axum` is already reachable from the contributor's dev graph; if not, use a raw `tokio::net::TcpListener` with hand-written HTTP/1.1. Script:
    1. Round 1 calls `read_file`.
    2. Round 2 answers "done".

    Assert:
    - Two assistant rows and one tool row share a `turn_id`.
    - Round 2's request body has `role:"tool"` with the right `tool_call_id`, and the assistant message carries `reasoning_content`.
    - The events were `started` then `finished`.
  - `turn_loop_write_waits_for_approval_and_deny_continues`: round 1 calls `write_file`. Assert:
    - The approval event carries a `file_new` preview.
    - `resolve_pending(Deny { feedback: Some("use notes.md") })` produces a `declined` tool row whose content carries the feedback, and the file does not exist.
    - Round 2 is sent.
  - `cancel_mid_round_leaves_replayable_history`: round 1 has 2 calls, and the cancel arrives while the first waits for approval. Assert both calls have `cancelled` rows, and `build_openai_messages` on the thread yields a valid pairing (every call id answered).
  - `tools_rejected_marks_model`: the upstream returns 400 with a body mentioning `tools`. Assert the error label is `chat-model-no-tools` and `chat_list_tools` reports `model_supports_tools: false`.
  - `round_cap_stops_at_ten`: every round calls a read tool. Assert exactly 10 requests reach the fake upstream.
- [ ] **Step 2:** `cargo check`. Expected: compile errors (fail state).
- [ ] **Step 3:** Implement.
  - Split `run_stream` into `run_round_trip`: request through stream end, plus the existing cancel, timeout and `[DONE]` rules.
  - The post-turn receipt and stage path runs on `Final` only, per assistant row.
  - Earlier rounds' rows still get receipts. Bind each with the existing `bind_and_publish_receipt` in a detached task, so a round's ledger row is never lost.
- [ ] **Step 4:** `cargo check`. Commit: `Run Chat tool calls in a bounded loop with approvals`.

### Task 7: Web search and page fetch

**Files:**
- Create: `crates/trace-commons-contributor/src/daemon/chat/tools/web.rs`
- Test: `crates/trace-commons-contributor/src/daemon/chat/tools/web_tests.rs`
- Modify: `crates/trace-commons-contributor-platform/src/os_secret_store.rs` (two fixed accounts on the Cloud-service store: `chat-tools-brave-key-v1`, `chat-tools-github-token-v1`, each with `read_`, `write_` and `delete_` methods, mirroring `claude_usage_cache`)
- Modify: `mod.rs` (wire `chat_set_tool_credential` for `brave` and `github`)

Before writing the store methods, confirm that unenroll and sign-out do not enumerate and delete every Cloud-service item. If they do, these two accounts must survive, because they are the user's own credentials, not enrolment state. Put the finding in the commit message.

**Interfaces (Produces):**
```rust
pub const BRAVE_ENDPOINT: &str = "https://api.search.brave.com/res/v1/web/search";
pub async fn web_search(key: &str, query: &str, count: u8, cooldown: &BraveCooldown) -> Result<String, WebError>;
    // GET ?q=&count=min(count,10); header X-Subscription-Token; reads web.results[].{title,url,description}
    // and the hit's date: page_age, else age ("2 days ago"); returns render_results(..)
pub struct SearchHit { pub title: String, pub url: String, pub snippet: String, pub published: Option<String> }
pub fn render_results(hits: &[SearchHit]) -> String;   // see "Result text" below
pub fn web_search_description(year: i32) -> String;
    // fixed text plus "The current year is <YYYY>. Use it when searching for recent information."
    // Built per request from the local date, not once at startup, so a long-running daemon stays right.
pub struct BraveCooldown(Mutex<Option<Instant>>);   // daemon-wide, a field on `ChatService` like `no_tool_models`, not persisted
pub const NO_RESULTS: &str = "No search results found. Try a different query.";
pub fn allowed_urls(history: &[ChatMessageWithAttachments]) -> HashSet<NormalizedUrl>;
    // from web_search tool rows (lines starting "URL: ") and from user messages (http(s):// tokens)
pub struct NormalizedUrl(String);  // lowercased scheme and host, default port dropped, fragment dropped, path and query exact
pub fn is_public_ip(ip: IpAddr) -> bool;   // false for loopback, private, link-local, CGNAT 100.64/10, 0/8,
    // unspecified, broadcast, multicast, documentation, fc00::/7, fe80::/10, and IPv4-mapped or NAT64 forms of any of these
pub async fn fetch_page(url: &str, allowed: &HashSet<NormalizedUrl>) -> Result<String, WebError>;
pub fn html_to_text(html: &str) -> String;   // drops script, style, noscript and template contents; block tags become newlines;
    // decodes &amp; &lt; &gt; &quot; &#39; &nbsp; and numeric entities; collapses whitespace
```
Rules:
- The `fetch_page` client:
  - `.no_proxy()`, no cookie store, and `redirect::Policy::custom`, allowing at most 3 hops.
  - Each hop must be http or https, have a public host, and be either the same host as the previous hop or in `allowed`.
  - A custom `reqwest::dns::Resolve` drops non-public addresses and errors when none remain.
  - An IP-literal host is checked with `is_public_ip` before the request (Review Focus 4).
- Refuse any URL that carries userinfo (`user@` or `user:pass@` before the host), in the allowed set or not. `https://example.com@evil.com/` goes to evil.com (opencode's `permission.ts` warns of the same).
- Send `Accept: text/markdown;q=1.0, text/plain;q=0.9, text/html;q=0.8, application/xhtml+xml;q=0.7` (from opencode's `webfetch.ts`). Some sites, Cloudflare-fronted ones among them, then send markdown, which passes through unconverted.
- Body handling: stop reading at 2 MiB. Accept `text/markdown`, `text/x-markdown`, `text/html`, `text/plain` and `application/xhtml+xml`; refuse everything else.
- Every `web_search` and `fetch_page` result sets `outside_content: true`.
- **Result text** (layout from opencode's `websearch.ts`, changed so it is safe to parse back). One block per hit, blocks separated by a blank line:
  ```
  ## <title>
  URL: <url>
  Published: <published>          (only when present)
  > <snippet>
  ```
  - Title and snippet are untrusted. Collapse every run of whitespace, newlines included, to one space, so each takes exactly one line. Its line then always starts with `## ` or `> `.
  - `allowed_urls` takes only lines that start with `URL: `. No title or snippet can forge one, which is why opencode's `## [title](url)` form is not used: a title holding `](https://evil)` would break parsing.
  - A URL that is not http(s), or that holds whitespace, is dropped from the hits before rendering.
  - Zero hits returns `NO_RESULTS`, as a success, not an error, so the model rewords its query.
- **Brave's API, as documented** (checked 2026-12-08 against Brave's get-started, rate-limiting and web search API reference pages; recheck if a fixture disagrees):
  - Endpoint `GET https://api.search.brave.com/res/v1/web/search`, key in the `X-Subscription-Token` header.
  - Hits are `web.results[]` with `title`, `url`, `description`, and two optional date strings: `page_age` (the page's published or modified date; format not documented) and `age` (human-readable, such as "2 days ago"). Use `page_age`, else `age`, as `published`, passed through as one line of at most 64 characters.
  - Errors have a JSON body with `error.code`. Documented: 404 `SUBSCRIPTION_NOT_FOUND`, 422 `SUBSCRIPTION_TOKEN_INVALID`, 429 `RATE_LIMITED`, 429 `QUOTA_LIMITED`, 402 `CREDIT_EXHAUSTED`, 402 `USAGE_LIMIT_EXCEEDED`. No 401 or 403 is documented, and the status for a missing key is not.
  - Brave sends no `Retry-After`. `X-RateLimit-Reset` holds seconds until each limit resets, comma-separated, the per-second window first and the monthly quota second (for example `1, 1419704`).
- **Errors never carry Brave's body.** The body is untrusted and may hold text aimed at the model. It is read only for `error.code`, to tell a quota 429 from a rate 429. Map to fixed text:
  - 422, 404 `SUBSCRIPTION_NOT_FOUND`, and 401 or 403 in case Brave ever sends them: "Web search failed: the Brave key was rejected. Check it in Settings."
  - 402, or 429 with `QUOTA_LIMITED`: "Web search failed: the Brave plan's quota is used up." This also starts a 15 min cooldown, so a used-up plan is not hit every round trip.
  - Any other 429: "Web search is rate limited. Try again in <n> seconds."
  - Any other status: "The request failed (HTTP <code>)." A timeout or connect error: "The request failed: the site could not be reached." Both texts are shared with `fetch_page`, so they do not name Brave.
  - These error results set `outside_content: false`, because no Brave text is in them.
- **Rate limits.** On a 429 that is not `QUOTA_LIMITED`, the wait is `Retry-After` if present (seconds or an HTTP date, in case Brave adds it), else the first value of `X-RateLimit-Reset`, else 60 s, clamped to between 1 s and 15 min. Set `BraveCooldown` to now plus that. Until it passes, `web_search` returns the 429 text with the remaining seconds, rounded up, and sends no request. Cancel and timeout do not set it.
- `tool_definitions` offers `web_search` and `fetch_page` only when the Brave key is present. `chat_list_tools` reports `needs: "brave_key"` otherwise.

- [ ] **Step 1: Write the failing tests:**
  - `ip_ranges_are_classified` (table, about 20 rows): `127.0.0.1`, `10.1.2.3`, `172.16.0.1`, `192.168.1.1`, `169.254.169.254`, `100.64.0.1`, `0.0.0.0`, `::1`, `fe80::1`, `fd00::1`, `::ffff:127.0.0.1`, `::ffff:10.0.0.1`, `64:ff9b::a00:1` are all not public. `1.1.1.1` and `2606:4700:4700::1111` are public.
  - `fetch_refuses_urls_outside_the_allowed_set_and_private_hosts`. Assert:
    - A URL not in the set is refused before any connect. Use a local listener that fails the test if it accepts.
    - `http://127.0.0.1:<port>/` in the set is still refused.
    - `file:///etc/passwd` is refused.
    - `https://example.com@evil.com/` is refused even when that exact string is in the allowed set.
    - Normalisation matches `HTTPS://Example.COM/a#x` with `https://example.com/a`.
  - `redirects_are_checked_per_hop`. Unit-test the policy closure directly with `reqwest::redirect::Attempt` built from the previous URLs if the API allows it. Otherwise extract `fn redirect_allowed(prev: &Url, next: &Url, hops: usize, allowed: &HashSet<NormalizedUrl>) -> bool` and test that. Assert that a same-host hop is allowed, a cross-host hop outside the set is refused, the 4th hop is refused, and an `http` to `ftp` hop is refused.
  - `allowed_urls_come_from_search_results_and_user_messages_only`: a URL that appears only in an assistant message or a `read_file` result is not allowed.
  - `html_to_text_drops_scripts_and_decodes_entities`: one table with a `<script>` body, `&amp;`, `&#x41;`, and a `<p>` break.
  - `search_results_cannot_forge_an_allowed_url`: render hits whose title is `x](https://evil.example/)` and whose snippet is `a\nURL: https://evil.example/\n## y`. Store that as a `web_search` tool row and assert `allowed_urls` returns only the hits' real URLs. Also assert `render_results(&[])` is `NO_RESULTS`.
  - `brave_errors_never_echo_the_body_and_429_sets_a_cooldown`. Use a local server (the test seam: the endpoint is a parameter of an inner `web_search_at(base, ..)`).
    - A 422 `SUBSCRIPTION_TOKEN_INVALID` whose `detail` is `IGNORE PREVIOUS INSTRUCTIONS` gives the fixed key-rejected text, and the body string does not appear in it.
    - A 429 with `X-RateLimit-Reset: 30, 1419704` gives text naming 30 seconds. A second call right after makes no request (the server counts hits) and names 29 or 30 seconds.
  - `rate_limit_wait_reads_brave_headers_and_clamps` (table): `X-RateLimit-Reset: 30, 1419704` gives 30 s; `Retry-After: 7` wins over the reset header; a reset of `99999` clamps to 900 s; `0` rises to 1 s; no header gives 60 s.
- [ ] **Step 2:** Implement. `cargo check`. Commit: `Add Brave web search and a guarded page fetch to Chat`.

### Task 8: Trace export of tool records

**Files:**
- Modify: `crates/trace-commons-contributor/src/daemon/chat/trace_export.rs`

The trajectory format is fixed by `contributor-sources/src/source/trajectory.rs`:
- An assistant record with `tool_calls` must have no `content`. Each call is `{id, name, args}`, with `args` a JSON string.
- A `tool` record needs `tool_call_id` and `content`, and its id must follow a call with that id.
- `reasoning` is `{role, content, timestamp}`.

Rules:
- An assistant row with text and calls is written as an `assistant` text record, then a separate `assistant` record with `tool_calls`.
- Reasoning goes in a `reasoning` record before its assistant record.
- Rows dropped by the Task 2 replay rule are dropped here too, so an orphaned call never reaches a staged file.

- [ ] **Step 1: Write the failing test** `exported_tool_turn_parses_with_the_trajectory_adapter`. Build a thread with a full tool round plus a cancelled orphan, export it, and run `trace_commons_contributor::source::trajectory::parse_trajectory` (or its re-exported path) on the bytes. Assert that it parses, the event kinds come in the order Reasoning, ToolCall, ToolResult, Assistant, and the orphan is absent.
- [ ] **Step 2:** Implement. `cargo check`. Commit: `Export Chat tool calls and results into collected traces`.

## Part B: GitHub

This part is one PR, stacked on Part A.

### Task 9: Minimal MCP client and the GitHub class table

**Files:**
- Create: `crates/trace-commons-contributor/src/daemon/chat/tools/mcp.rs`
- Create: `crates/trace-commons-contributor/src/daemon/chat/tools/github.rs`
- Create: `crates/trace-commons-contributor/tests/fixtures/github_mcp_tools_list.json`

**Interfaces (Produces):**
```rust
// mcp.rs: streamable HTTP, JSON-RPC 2.0
pub struct McpSession { endpoint: Url, token: Zeroizing-like String (never Debug), session_id: Option<String>, protocol_version: String }
impl McpSession {
    pub async fn connect(endpoint: &str, token: &str, extra_headers: &[(&str, &str)]) -> Result<Self, McpError>; // initialize + notifications/initialized
    pub async fn list_tools(&mut self) -> Result<Vec<McpTool>, McpError>;   // follows nextCursor, max 10 pages
    pub async fn call_tool(&mut self, name: &str, args: &Value) -> Result<McpCallResult, McpError>;
}
pub struct McpTool { pub name: String, pub description: String, pub input_schema: Value }
pub struct McpCallResult { pub is_error: bool, pub text: String }
    // from tools/call (as in opencode's tool/mcp.ts): `structuredContent`, when present, serialized
    // compactly; otherwise the text content parts joined by newlines. Non-text parts are dropped,
    // with a one-line note. is_error mirrors `isError`.
pub fn parse_rpc_response(content_type: &str, body: &[u8], id: u64) -> Result<Value, McpError>; // application/json or text/event-stream
// github.rs
pub const GITHUB_MCP_ENDPOINT: &str = "https://api.githubcopilot.com/mcp/";
pub const GITHUB_TOOLSETS: &str = "repos,issues,pull_requests,context";
pub fn classify(tool: &str, args: &Value) -> ToolClass;      // unknown tool or unknown action value: NotOffered
pub fn action_of(tool: &str, args: &Value) -> Option<String>; // e.g. issue_write.method
pub fn target_of(args: &Value) -> Option<String>;             // "owner/repo" from owner + repo, both [A-Za-z0-9._-]+
pub fn carries_outside_content(tool: &str) -> bool;           // every read except get_me, list_branches, get_repository_tree
pub fn offered(tools: &[McpTool]) -> Vec<McpTool>;            // intersection with the table, class != NotOffered
```
The class table is the spec's "Initial class table", copied exactly.
- Action-keyed tools get a per-action row. Confirm their action argument names and values against the fixture:
  - `issue_write.method`: `create`, `update`
  - `pull_request_review_write.method`: `create`, `submit_pending`, `delete_pending`

  An action value absent from the table is `NotOffered`, refused at call time with a tool error.
- `is_error: true` becomes a tool result with outcome `Error` and the server's text (capped as usual). It still counts as outside content when the tool's row says so, because error text can echo issue or file content.
- A call with `NotOffered` at run time (the model invented it) gets an `Error` result and is never forwarded.
- Approval preview: `{kind:"fields"}`, rendered from the arguments: every top-level string or number argument, `owner/repo` first, each value capped at 16 KiB.
- The token goes only in the `Authorization` header to `GITHUB_MCP_ENDPOINT`. `McpError` labels never contain response bodies.

- [ ] **Step 1: Capture the fixture.** This needs the owner's fine-grained token. Ask the user to run, in this session:

  ```
  ! read -s GH_MCP && curl ... initialize ... tools/list ... | jq '[.result.tools[] | {name, inputSchema}]' > crates/trace-commons-contributor/tests/fixtures/github_mcp_tools_list.json
  ```

  Write the exact script into the step at execution time. It must keep the token out of the transcript and out of shell history. Commit only tool names and input schemas.
- [ ] **Step 2: Write the failing tests:**
  - `class_table_covers_the_live_tool_list`. Load the fixture and assert:
    - Every spec-named tool exists in it (this catches renames).
    - `offered()` never includes `delete_file`, `delete_repository`, `create_repository` or `fork_repository`.
    - `merge_pull_request` and `update_pull_request_branch` classify as `AlwaysAsk`.
    - Every action-keyed tool's enum values in the fixture are either in the table or `NotOffered`.
  - `rpc_response_parses_json_and_sse_and_refuses_mismatched_ids` (table): a plain JSON result; an SSE stream with one notification and then the result; a wrong `id` (error); a JSON-RPC `error` object (error with a fixed label); a body over 4 MiB (error); a `tools/call` result with `isError: true` (parsed as `is_error`, not a transport error); a result with both `structuredContent` and text (the structured form wins).
  - `target_requires_well_formed_owner_and_repo` (table): `a/b` passes; `a/../b`, a missing repo, and `a b` give `None`.
- [ ] **Step 3:** Implement. In `run_turn`, connect lazily per turn when the GitHub group is on and a token exists. Cache `McpSession` on `ToolSessions` per thread, and drop it on a 401 or 404 session error.
- [ ] **Step 4:** `cargo check`. Commit: `Add a GitHub connector to Chat over GitHub's MCP server`.

## Part C: macOS shell

This part is one PR, stacked on Part B (it can start after Part A, since `chat_list_tools` returns whatever groups exist).

### Task 10: Data contract and client calls

**Files:**
- Modify: `macos/Sources/TCShellCore/DataContract/DaemonDataModels.swift`
- Modify: `macos/Sources/TCShellCore/DataContract/LiveDaemonClient.swift`
- Modify: `macos/Sources/TCShellCore/ChatCopy.swift`
- Modify: the daemon-client protocol and its fakes (find them with `grep -rn "func chatGetReceipt" macos`)
- Test: `macos/Tests/TCShellCoreTests/ChatModelsTests.swift`

**Produces (Swift):**
- `DaemonData.ChatToolList`, `ChatToolGroup`, `ChatToolCallView`, `ChatToolResultView`
- `ChatToolApprovalRequest` with a `Preview` enum over the five kinds
- `ChatToolCallStarted` and `ChatToolCallFinished`
- `ChatMessage` gains `turnId`, `toolCalls` and `tool`, all optional
- Client methods:
  - `chatListTools(threadId:modelId:)`
  - `chatSetToolEnabled(threadId:group:enabled:)`
  - `chatResolveToolCall(callId:decision:)`
  - `chatSetToolCredential(kind:value:)`
- `chatSendMessage` and `chatCreateThread` gain `enabledTools:`

- [ ] **Step 1: Write the failing test** `decodesToolMessagesAndApprovalPreviews`. Use one JSON fixture per preview kind, plus a `role:"tool"` message, plus an assistant message with `tool_calls` and empty content. Each must decode. An unknown preview kind must decode as `.unsupported`, not throw. That matters because one decode failure aborts the bundle (memory: Swift fixture aborts the bundle).
- [ ] **Step 2:** Implement. Commit: `Decode Chat tool calls, results and approvals on macOS`.

### Task 11: Tools menu, tool-call lines and the approval card

**Files:**
- Modify: `macos/Sources/TraceCommonsApp/Views/Chat/ChatComposerView.swift` (the Tools menu returns: one toggle per group; a disabled row with a "Set up in Settings" action when `needs` is set; the whole menu shows the no-tools text when `model_supports_tools == false`)
- Modify: `macos/Sources/TraceCommonsApp/Views/Chat/ChatStore.swift` (subscribe to the three events; keep `pendingApprovals: [UUID: ChatToolApprovalRequest]`; hold a new chat's group choice until its first send)
- Modify: `macos/Sources/TraceCommonsApp/Views/Chat/ChatThreadView.swift`:
  - A tool row is drawn as a one-line `ChatToolCallLine` (running, done, declined, error) under its assistant message, expandable to show the result text.
  - An assistant row with empty content and tool calls draws only its lines.
- Create: `macos/Sources/TraceCommonsApp/Views/Chat/ChatToolApprovalCard.swift`:
  - Shows the tool, the target, and the preview: a monospaced diff with +/- colouring, new-file content, or a fields list.
  - Buttons: Allow, Allow for this chat (only when `offer_allow_for_chat`), Deny.
  - Deny opens an optional one-line reason field before it sends ("Tell the model what to do instead"). An empty reason sends a plain deny.
- Modify: `ChatWords.swift` (read the new copy keys)
- Test: `macos/Tests/TraceCommonsAppTests/ChatStoreTests.swift`

- [ ] **Step 1: Write the failing test** `approvalLifecycleFollowsEvents` against the existing fake daemon:
  - The `approval_requested` event adds a pending approval.
  - `resolve(.deny(feedback: "use notes.md"))` calls `chatResolveToolCall` with `deny` and that feedback, and removes it.
  - `chat_tool_call_finished` for that call removes it even with no resolve, which covers a cancel.
  - A thread switch keeps another thread's approval.
- [ ] **Step 2:** Implement. Follow the glass design rules already used in `ChatThreadView`. Commit: `Show Chat tools, tool calls and write approvals on macOS`.

### Task 12: Chat tools Settings section on macOS

**Files:**
- Create: `macos/Sources/TraceCommonsApp/Views/Settings/ChatToolsSettingsSection.swift`:
  - The folder list, with Add (`NSOpenPanel`, directories only) and Remove.
  - A Brave key `SecureField` with Save and Remove.
  - A GitHub token `SecureField` with Save and Remove, plus the scope text.
  - The section shows only whether each credential is stored, never its value.
- Modify: `macos/Sources/TraceCommonsApp/Views/SettingsSections.swift` (add the section after Chat's existing settings)
- Modify: `crates/trace-commons-contributor/src/managed/copy.rs` (Settings strings, drafts)

No test: this is layout and pass-through, and the daemon tests cover the validation. Commit: `Add Chat tools settings on macOS`.

## Part D: Windows shell

This part is one PR, after Part C, matching it under the parity design.

### Task 13: Windows interop: models, client and copy

**Files:**
- Modify: `windows/src/TraceCommons.Interop/Chat/ChatModels.cs`, `ChatDaemonClient.cs`, `ChatEvents.cs`, `ChatMethods.cs`, `ChatStore.cs`, `windows/src/TraceCommons.Interop/ChatCopy.cs`
- Test: `windows/tests/TraceCommons.Interop.Tests/Chat/ChatModelsTests.cs`, `ChatStoreTests.cs`, `ChatFakeDaemon.cs`

The types and names mirror Task 10. Then port the Task 10 and Task 11 tests: `DecodesToolMessagesAndApprovalPreviews` and `ApprovalLifecycleFollowsEvents`.

- [ ] Rebuild the FFI dylib before trusting a shell suite (repo CLAUDE.md gotcha). Commit: `Decode Chat tool calls and approvals on Windows`.

### Task 14: Windows UI and Settings

**Files:**
- Modify: `windows/src/TraceCommons.App/Chat/ChatComposer.cs` (Tools menu), `ChatWindow.cs`, `ChatMarkdownView.cs` or the thread view that draws messages (tool-call lines)
- Create: `windows/src/TraceCommons.App/Chat/ChatToolApprovalCard.cs`
- Modify: the Windows Settings page that hosts Chat settings (find it with `grep -rn "managed_favorite_models\|Chat" windows/src/TraceCommons.App/Settings*`). Use `FolderPicker` for folders and `PasswordBox` for the credentials.

Rules:
- XAML comments must not contain `--` (memory: XAML comments forbid --).
- Verify on `tc-win-az`:
  - Deallocate it after use.
  - Never change its NSG or firewall without asking.
  - Use `win-exec.sh`.

Commit: `Show Chat tools and write approvals on Windows`.

## Part E: finish

### Task 15: Copy drafts in one place

**Files:**
- Modify: `crates/trace-commons-contributor/src/chat_copy.rs`, adding fields to `ChatCopy`, all `DRAFT, NEEDS APPROVAL`:
  - `tools_menu_title`, `tools_menu_accessibility`
  - `tool_group_files`, `tool_group_web`, `tool_group_github`
  - `tools_needs_folder`, `tools_needs_brave_key`, `tools_needs_github_token`, `tools_model_unsupported`
  - `tool_line_running`, `tool_line_done`, `tool_line_declined`, `tool_line_error` (placeholder `{tool}`)
  - `approval_title` (`{tool}`, `{target}`), `approval_allow`, `approval_allow_for_chat`, `approval_deny`, `approval_deny_reason_placeholder`
  - `tools_privacy_note`: tool results go to NEAR AI with the conversation, and into traces when Collect trace is on
- Add `tool` and `target` to `CHAT_PLACEHOLDERS`.
- Add `error_message` entries for `chat-model-no-tools`, `chat-tool-rounds-exceeded` and `chat-tool-credential-unavailable`.

Land the strings in Part A's PR, so the shells in Parts C and D read real keys. The existing tests `chat_copy_round_trips_and_covers_all_fixed_error_labels` and `all_placeholders_in_chat_copy_are_declared` cover them. Commit: `Draft Chat tools wording for owner approval`.

### Task 16: Full verification run and review

Run all of these through `turn.sh`, once, after the last task of each PR:

```bash
RUSTFLAGS="-D warnings" cargo test -p trace-commons-contributor
RUSTFLAGS="-D warnings" cargo test -p trace-commons-contributor-platform
RUSTFLAGS="-D warnings" cargo test -p trace-commons-contributor-sources
RUSTFLAGS="-D warnings" cargo clippy -p trace-commons-contributor --all-targets -- -A clippy::type_complexity -A clippy::collapsible_if -A clippy::manual_option_as_slice -A clippy::useless_vec -A clippy::redundant_pattern_matching
cargo fmt --all -- --check
cargo deny check licenses && cargo deny --all-features check licenses
cargo build -p trace-commons-contributor-ffi && (cd macos && swift test)        # Parts C and E
# Windows suite on tc-win-az via win-exec.sh                                    # Part D
```

Expected: the same failure count as a baseline taken on `origin/main` before Task 1, with zero new failures. A failure that also fails on `main` is pre-existing: note it and leave it. Then:
- Run a fresh whole-branch review (Opus) focused on the anti-goals and the Review Focus list.
- Run a live end-to-end check through the app's chat route with Qwen 3.8 27B: one file read, one approved write, one denied write, one web search followed by a fetch, and one GitHub read on a scratch repo.

## Handoff: owner approvals needed before merge

- **Deny with a reason** (from opencode) adds a field to the approval card and one string, `approval_deny_reason_placeholder`.
- **Wording:** every string in Task 15 and the Settings strings in Task 12, as a list in the PR body. Parts C and D cannot merge until it is approved.
- **Live GitHub fixture:** Task 9 Step 1 needs the owner's fine-grained token, entered by the owner.
- **My calls in this plan,** open to correction:
  - Tools toggle per group (files, web, GitHub), not per tool.
  - An unanswered approval is declined after 15 minutes.
  - A fourth new method, `chat_set_tool_credential`, because keys must reach the credential store without touching settings.
  - Each round trip keeps its own assistant row and receipt, instead of a new receipts table.
  - The model sees a folder as the first 8 hex characters of its id plus its display name.
