# Chat tools: web search, GitHub and local files

Status: draft for owner review, 2026-12-07.

## Intent

Gateway Chat today is a plain conversation with NEAR AI's attested models.
The owner wants Chat to act as an assistant that can look things up and work
with their code, without handing off to a coding agent. The Tools menu in
Chat's composer must show what the chat itself can use. It must never launch
Claude Code, Codex or opencode; those launchers were removed in #2378.

Success is a chat that can search the web, read and change files in a folder
the user picked, and read and change GitHub repositories, with every change
shown and approved, and with the same privacy story Chat has now: the
conversation goes to NEAR AI, the search query goes to Brave with the user's
own key, and nothing else sees either.

## Goals

- **Web search:** Brave Search API, with a page fetch so the model can read a
  result rather than guess from a snippet.
- **GitHub:** read and write repositories, files, issues and pull requests.
- **Local files:** read and write files inside folders the user picked.
- **One Tools menu** in the composer that lists these tools and turns each on
  or off.
- **Writes are approved:** each write shows the exact change and waits for
  Allow. After the first Allow, the user may allow that kind of write for the
  rest of the chat.
- **Every tool call is visible** in the conversation, with what it read or
  changed.
- **Both shells:** macOS (lead) and Windows, from one daemon implementation.

## Non-goals

- Code mode or a code sandbox. That comes after plain tool calls work.
- Importing MCP servers from Claude Desktop, Cursor or Claude Code. The app
  chooses and manages its own connectors.
- A local shell tool, image generation, memory, or connectors beyond GitHub.
- A hosted search proxy or a key the app provides.
- Fully verified (`provider_tee`) receipts for tool exchanges. Chat today gets
  gateway-signed receipts; tools ship with the same, and that gap is
  investigated separately (owner decision, 2026-12-07).
- The GTK and Tauri shells.

## Anti-goals

The design has failed, even if it works, if any of these happen:

- A web page, issue or file the model read causes a write the user did not
  approve. (Prompt injection must not reach a write without an Allow.)
- A file tool reads or writes outside a folder the user picked, through `..`,
  an absolute path, a symlink, a junction, a case or Unicode trick, or a race.
- A search query, file content or GitHub token leaves the Mac or PC for
  anywhere other than NEAR AI (the conversation), Brave (queries) or GitHub
  (GitHub calls).
- The Brave key or GitHub token is written to disk outside the OS credential
  store, logged, or put in a trace.
- Tool output reaches a trace without the user knowing it can.

## What the research and live test established

- **IronWire passes tool calls through unchanged** on the native Chat-to-Chat
  lane: `tools`, `tool_choice`, `parallel_tool_calls`, assistant `tool_calls`
  and `role: "tool"` messages, streamed and not. Its receipts hash raw bytes,
  so they do not depend on body shape. Each HTTP round trip is its own ledger
  row with its own receipt.
- **NEAR AI's catalogue** lists `tools` for `Qwen/Qwen3.8-27B`, its abliterated
  variant, `Qwen/Qwen3.6-35B-A3B-FP8`, DeepSeek V4.1 Flash, GLM 5.3, Kimi K2.6
  and K3, and Grok 4.6 and 4.7, among others. Some models lack it, for example
  `Qwen/Qwen3-VL-30B-A3B-Instruct`.
- **Live test, 2026-12-08, Qwen 3.8 27B through the app's IronWire:**
  - The model called a `read_file` tool with the right argument, streamed and
    not, ending with `finish_reason: "tool_calls"`.
  - Streamed calls use the standard shape: index 0, then `id` and
    `function.name` in the first chunk, then `arguments` in fragments.
  - Qwen streams `reasoning_content`. It was replayed in the assistant
    tool-call message, and the `role: "tool"` follow-up was answered
    correctly.
  - Receipts: every streamed exchange settled `gateway_only`, with or without
    `stream_options.include_usage`, the same as Chat without tools today. The
    non-streamed exchange settled `unattested`.
- **The daemon cannot carry tool calls today.** The request body is fixed to
  `{model, messages, stream, stream_options}`. `build_openai_messages` sends
  only user and assistant text. The SSE parser reads only `delta.content`, so
  a tool-call reply ends as an empty "complete" message. `chat_messages` has
  no place for tool calls. The trace export allows only user and assistant
  records.
- **GitHub's hosted MCP server** is `https://api.githubcopilot.com/mcp/`,
  available on every GitHub plan.
  - It takes `Authorization: Bearer <token>`.
  - OAuth needs our own registered GitHub App or OAuth App, because dynamic
    client registration is not supported.
  - `X-MCP-Toolsets`, `X-MCP-Tools` and `X-MCP-Readonly` headers narrow what
    it exposes.
  - Its read-only and destructive tool annotations are reported to be
    incomplete.
- **The reference filesystem MCP server** (Node) is not fit to ship.
  - It calls itself an educational example and needs a bundled Node 24.
  - It has had folder-escape CVEs, including CVE-2025-53109, and a fix on
    2026-12-05.
  - It admits a Windows race it cannot close.
  - Its tests for symlinks, Windows names and the prefix-match bug are a good
    source of cases for ours.

## Approaches

1. **The daemon runs the tool loop (chosen).** The Rust daemon sends the
   tools, collects tool calls from the stream, runs them, asks the shell for
   approval when a call writes, and sends the results back. The shells draw
   tool-call lines, approval prompts and the Tools menu.
   - It is one implementation for macOS and Windows.
   - Confinement lives in one place.
   - It sits beside the chat store, receipts and trace export, which all have
     to change anyway.
2. **Each shell runs the tool loop** in Swift and C#. Rejected: it doubles the
   work and puts the security-sensitive file code in two languages.
3. **IronWire runs the tools.** Rejected: it turns a byte-faithful proxy into
   an agent, in a separate project, and mixes its job.

Owner chose approach 1 on 2026-12-07.

Sub-choices settled in the conversation:

- **Local files are native daemon tool functions**, not MCP, and not the Node
  server.
  - MCP adds nothing when the app pins and runs its own tool.
  - `cap-std` is approved as the confinement dependency. The owner said:
    "build the file tools natively, cap-std is approved".
- **The GitHub connector uses a minimal hand-written MCP client**, which only
  needs `initialize`, `tools/list` and `tools/call` over streamable HTTP.
  - The other option was `rmcp`, which would be a new dependency for two
    calls.
  - This was my recommendation, and the owner has not ruled on it separately.
- **Web search calls Brave directly** with the user's own key. Owner: privacy
  first, Brave Search API, user's own key.

## Design

### Tool loop (daemon)

A Chat turn becomes a loop of round trips through the existing chat route:

1. **Send the request.** Build the request with the thread's history, the
   enabled tools as `tools`, `tool_choice: "auto"`, and `stream: true` with
   `stream_options.include_usage` as today. Leave `parallel_tool_calls` at the
   provider default.
2. **Stream the reply.**
   - Pass content deltas to the shell as today.
   - Collect `delta.tool_calls` by `index`. Take `id`, `type` and `name` from
     the first chunk for that index, and append `arguments` fragments.
   - Collect `reasoning_content` separately.
   - Record `finish_reason`. Treat a missing or null `name` on later chunks,
     or a missing `finish_reason`, as normal.
3. **If the reply finishes with tool calls:**
   - Persist the assistant message with its tool calls and reasoning.
   - For each call, in order:
     - Parse the arguments as JSON. Invalid JSON becomes a tool error result,
       not a crash.
     - Classify the call (below). A write that is not already allowed for
       this chat waits for the user.
     - Run the call and persist a tool message with its `tool_call_id` and a
       bounded result.
   - Then send the next round trip with the assistant message, its
     `reasoning_content` and the tool messages appended.
4. **Stop the loop** on a normal `stop` or `length` finish, a cancel, an
   error, or the round-trip cap.

Bounds (my call; adjust if the owner disagrees):

- At most 10 round trips per turn.
- At most 8 tool calls per round trip.
- Tool results are capped at 64 KiB of text sent to the model, with a marker
  when cut.
- File reads are capped at 1 MiB from disk.
- A per-call timeout of 30 s for network tools and 10 s for file tools.

Cancel stops the current round trip and any running tool. A tool waiting for
approval counts as declined.

Which models get tools (my call): the catalogue's `supportedFeatures` is not
trusted, because the daemon already ignores it as incomplete
(`managed/models.rs:21-22`: current GPT models list no `tools`). Every chat
model is offered the enabled tools. If the upstream rejects a request because
of `tools`, the turn fails with a labelled error that says this model cannot
use tools, and the Tools menu marks the model that way for the rest of the
app's run. No allow-list to maintain, no probe request.

Defaults (my call): every tool starts off. Turning a tool on in the Tools menu
applies to that thread and is stored with the thread; new threads start with
all tools off. A temporary thread may use tools, with the same rules. Nothing
reaches Brave, GitHub or a folder until the user turns that tool on.

### Classification and approval

Every tool has a fixed class in a table the app owns. The class never comes
from the server's annotations, because GitHub's are reported incomplete.
Annotations are used only to refuse: a tool the table calls a read is left
out, and cannot be called, unless the server's own definition marks it
`readOnlyHint: true`. The test fixture holds GitHub's real definitions,
copied from the snapshots in github/github-mcp-server, and a test checks the
table against their read-only flags.
Classes are keyed by tool name plus, for tools that select an action by an
argument (for example a `method` field on `issue_write` or
`pull_request_review_write`), that argument's value (my call). An unknown
action value is Not offered. A grant from "allow for this chat" is keyed the
same way, so allowing issue creation does not allow closing issues. The
builder confirms the action arguments against a live `tools/list` before
writing the table.

| Class | Behaviour |
|---|---|
| Read | Runs without asking; shown as a line in the chat. |
| Write | Shows the exact change and waits for Allow or Deny. After the first Allow the prompt offers "allow for this chat", scoped as below. |
| Always ask | Shows the change and waits, every time, even after an "allow for this chat". |
| Not offered | Never sent to the model. |

"Allow for this chat" covers one tool on one target within one chat. The
target is the picked folder for file tools and the `owner/repo` for GitHub
tools. It is never stored. The owner set "allow for this session after the
first approval", and decided after review (2026-12-07) that an allowance ends
when outside content enters the chat. An allowance ends at the first of:

- the model reading outside content in that chat: a `web_search` result, a
  `fetch_page` result, or any GitHub tool result that carries text written by
  others (issue, pull request, comment or review bodies, and file contents
  from GitHub). The next write then asks again, and the prompt may offer a
  fresh allowance;
- the app quitting, or the thread being deleted.

Reading the user's own picked folders does not end an allowance. The daemon
keeps a per-thread "outside content seen since the grant" flag in memory;
which GitHub results count as outside content is part of the class table.

The approval prompt shows the change itself, never only a summary written by
the model:

- **File write:** the path relative to the folder, and a unified diff. For a
  new file, its content.
- **GitHub write:** the tool, the `owner/repo`, and the fields that will be
  sent (title, body, branch, file path and content), rendered from the
  arguments.

A denied call returns a tool result saying the user declined, so the model can
continue.

### Local files (native)

The tools are:

- **Read:** `list_directory`, `read_file` (with an optional line range),
  `search_files` (name glob, bounded by depth and count), `get_file_info`.
- **Write:** `write_file` (create or replace), `edit_file` (exact-string
  replacements, shown as a diff), `create_directory`, `move_file` (fails if
  the destination exists).
- **Not offered:** delete.

The rules are:

- **Folders:**
  - Folders are picked in Settings with the system folder picker and stored
    in the daemon's settings.
  - Each tool call names a folder by an opaque ID plus a relative path. The
    model never sees or sends absolute paths. The tool description lists the
    folders by display name.
- **Opening paths:**
  - All opens go through a `cap_std::fs::Dir` opened on the picked folder.
    `..`, absolute paths and symlinks that leave the folder are refused.
  - Symlinks inside the folder that stay inside are allowed.
  - Hard links are reported by `get_file_info`.
- **Writes:**
  - Write to a temp file in the same directory, then rename it over the
    target, so a crash never leaves a partial file.
  - New files use exclusive create.
- **Errors:** error text never contains a path outside the folder.
- **Windows:**
  - Refuse reserved device names (CON, NUL, COM1-9 and the superscript
    digits, LPT1-9, with any extension).
  - Refuse names ending in a dot or space.
  - Refuse alternate data streams (`:`), and `\\?\` and `\\.\` prefixes.
  - Junctions are reparse points and are treated like symlinks.
- **Text only:** binary files are refused with a clear tool error.
- **Tests:** port the reference server's cases for symlinks, the prefix-match
  bug (`dir-evil` vs `dir`) and Windows names. Add a test that a symlink
  swapped in between check and use does not escape.

### Web search (Brave)

The tools are:

- **Read:** `web_search(query, count)` calls the Brave Search API web endpoint
  with the user's key. It returns title, URL and snippet for up to 10 results.
- **Read:** `fetch_page(url)` may open only a URL that appeared in a
  `web_search` result earlier in this thread, or that the user typed in one of
  their own messages (owner decision after review, 2026-12-07). Any other URL
  is refused with a tool error, so an injected URL carrying file or chat
  content cannot be opened. The daemon keeps the allowed set per thread,
  compares URLs after normalising scheme and host case, and does not let a
  redirect leave the allowed set except to the same host. It takes http and
  https only. It refuses private,
  loopback and link-local addresses after DNS resolution, so the model cannot
  reach the local network or the daemon. It follows at most 3 redirects,
  checking each hop the same way. It caps the body at 2 MiB, converts HTML to
  text, and sends no cookies.

The key is stored in the OS credential store through the platform crate, never
in the settings file. The key is never logged; the hash-only logging rule
applies. The queries go directly from the user's machine to Brave.

### GitHub

- The connector uses the hosted server at `https://api.githubcopilot.com/mcp/`.
  The client is a minimal MCP client over streamable HTTP, built on the
  existing `reqwest`.
- **Sign-in:** a fine-grained personal access token the user pastes in
  Settings, stored in the OS credential store (my call: fine-grained, so the
  user can limit it to chosen repositories). The Settings text says which
  repository permissions it needs (contents, issues, pull requests: read and
  write; metadata: read). OAuth through our own GitHub App is a possible later
  step.
- **Narrowing:** send `X-MCP-Toolsets: repos,issues,pull_requests,context`.
  The tool list sent to the model is the intersection of the server's
  `tools/list` and our class table. A tool missing from our table is not
  offered.
- **Initial class table** (my call, from the server's documented tool names):
  - **Read:** `get_me`, `get_file_contents`, `get_repository_tree`,
    `list_branches`, `list_commits`, `get_commit`, `search_code`,
    `search_repositories`, `issue_read`, `list_issues`, `search_issues`,
    `pull_request_read`, `list_pull_requests`, `search_pull_requests`.
  - **Write:** `create_branch`, `create_or_update_file`, `push_files`,
    `issue_write`, `add_issue_comment`, `create_pull_request`,
    `update_pull_request`, `pull_request_review_write`,
    `add_comment_to_pending_review`.
  - **Always ask:** `merge_pull_request`, `update_pull_request_branch`.
  - **Not offered:** `delete_file`, `delete_repository`, `create_repository`,
    `fork_repository`, and every tool outside the table.

### Storage, receipts and traces

- **Storage:** a migration adds the columns or a side table that tool turns
  need: assistant `tool_calls` and `reasoning_content`, and tool messages
  with `tool_call_id`, tool name, class, target, approval outcome and a
  bounded result. `build_openai_messages` replays them.
- **Receipts:** each round trip has its own ledger row and receipt.
  `chat_receipts` is keyed by message today, so this needs a schema change
  (left to the builder). The
  assistant message the user sees binds the receipt of its final round trip.
  The earlier round trips' receipts are listed in the message's receipt
  detail.
- **Traces:** when a thread has Collect trace on, tool calls and results are
  part of the trajectory: tool names, arguments and results (owner decision
  after review, 2026-12-07). The trace export's role allow-list grows to
  include them; the downstream trajectory parser already accepts `tool` and
  `reasoning` records (`contributor-sources/src/source/trajectory.rs:105-108`).
  The privacy scrub and the existing redaction path run over tool results
  like any other content. The Brave key and GitHub token never appear in a
  tool result. The consent copy that tells the user tool results are
  collected is part of the copy needing approval.

### IPC and shells

- **New IPC methods:**
  - `chat_list_tools`: the tools available for a thread, and whether each is
    on.
  - `chat_set_tool_enabled`.
  - `chat_resolve_tool_call`: Allow, Allow for this chat, or Deny.
- **New events** for a tool call starting, waiting for approval, and
  finishing.
- **Settings** gets a Chat tools section with the Brave key, the GitHub token
  and the picked folders.
- **macOS:**
  - The composer gets the Tools menu back, listing these tools.
  - The transcript gets a tool-call line under the assistant message, which
    can be expanded to show what was read or changed.
  - The transcript also gets an approval card for writes.
- **Windows:** matches macOS, following the parity design.

## Copy and notices

These need the owner's approval of both the notice and its wording, per rule
9 of the copy guide and the no-new-notices rule:

- The approval prompt and its three buttons.
- The tool-call line, for running, done and declined.
- The Tools menu, including its text when the model has no tool support, or
  when a tool needs a key or token first.
- The Settings section text: what the Brave key is for, that queries go to
  Brave, and which GitHub token and scopes to create.
- Any text telling the user that tool results go to NEAR AI with the
  conversation, and into traces when Collect trace is on.

Core strings live in `chat_copy.rs` (and `managed/copy.rs` for Settings) as
today, drafted and marked for approval.

## Decisions after the builder review (2026-12-07)

The owner chose, after a fresh reviewer read this document:

- `fetch_page` opens only URLs from search results or the user's own
  messages.
- An "allow for this chat" ends when the model reads outside content.
- Collected traces include tool calls and results, scrubbed.

Settled as my calls, open to the owner's correction:

- The models offered tools, and the defaults (all tools off, per thread).
- Classes keyed by tool and action argument.
- A fine-grained token for GitHub.
- The bounds: 10 round trips, 8 calls per round trip, a 64 KiB result cap.
- `merge_pull_request` as always ask.

## Left to the builder

- **Schema:** the exact migration shape, side table or columns.
- **IPC shapes:** the exact method and event payloads, following the IPC v1.1
  conventions.
- **HTML to text for `fetch_page`:** use an existing dependency if one is
  already in the tree. Otherwise a minimal tag stripper, with no new
  dependency without approval.
- **Approval prompt layout** in each shell, within the parity design.
- **`cap-std` setup:** the exact version and the `cap-fs-ext` features, vetted
  with `cargo tree` and `cargo deny` when added.
