# Contributor daemon IPC: `trace_commons.daemon.v1_1`

Status: **stable, additive, with one deliberate exception**. This is the
contract the native menu-bar and window applications are built against, on
three separate teams, from this document alone. `v1_1` is additive over
`v1`: every `v1` method keeps its `v1` request and response shape, so a
`v1` client that ignores methods and fields it does not recognize keeps
working against a `v1_1` daemon without modification. New methods and
fields are additions, not replacements.

**The exception, stated rather than buried:** `set_settings` now *refuses* a
key it does not recognize, where `v1` silently ignored it. A `v1` caller
that sent an unrecognized key alongside a recognized one used to get a
partial success and now gets `bad_params`. This is a deliberate break of the
compatibility rule above, made because the old behaviour meant a mistyped
key left the daemon quietly running on the old value with the caller
believing otherwise -- and one of those keys decides which directories get
scanned for the contributor's transcripts. No shipped client relies on the
old behaviour, because no application has shipped against `v1` yet. See
[`set_settings`](#set_settings) for the full rules.

**New in this revision (additive, no existing field or shape changed):**

- The witness no longer blocks anything. The upload pass hands an approved
  entry that needs a witness review to the daemon's witness worker and moves
  on; the worker pins the certified review on the still-approved entry and a
  later pass uploads it. `status.witness_capacity` gains
  `privacy_check_sessions` and `checking_sessions`. A witness that could not
  be reached or did not answer is retried by the worker as before (see the
  transient-upload backoff), and the worker rests until that retry.
  `witness_preview_request` takes an optional
  `background: true` that answers `in_progress` at once and ends with a new
  `witness_review_ready` event. See [`witness_capacity`](#witness_capacity)
  and "Explicit witnessed review".
- `list_projects` rows whose label carries the daemon's disambiguating
  suffix carry `collision` (`group`, `base_label`, `suffix`), so a client
  groups rows by the daemon's own collision test rather than by parsing a
  label. Absent on every other row. See
  [`collision`](#collision-1952-review).
- `plan_project_modes` and `set_project_modes` plan and make a bulk or
  group mode change (Ask or Never only), asking first when it turns off
  Automatic or removes waiting traces, from the daemon's live state. See
  [`plan_project_modes` and `set_project_modes`](#plan_project_modes-and-set_project_modes).
- The daily upload limit is retired. `set_settings` accepts
  `max_uploads_per_day` and `max_bytes_per_day` and ignores them, so a
  shell built while the limit existed can still save its other settings;
  `get_settings` no longer returns them. `status.daily_budget` is no longer
  sent (see [`daily_budget` (retired)](#daily_budget-retired)), and the health label
  `daily-cap-reached` is never set.
- `project_id` is an opaque, daemon-issued handle for a project. It appears
  on every queue entry (`list_pending`, the `snapshot` event) and on every
  `list_projects` row, and `set_project_mode` accepts it in place of
  `project_key`. Before this, a socket client could not call
  `set_project_mode` at all: paths never cross this socket, so a client held
  only `project_label`, and a label is not an admissible `project_key`.
  Arming and ignoring a project were unreachable from every GUI. See
  ["Naming a project"](#naming-a-project-ids-keys-and-labels).
- `set_public_profile`, `clear_public_profile`, and `get_public_profile` --
  the public roster handle. A shell could show the `public_attribution`
  consent scope but had no way to claim the handle that scope is about, so
  the "Go public" flow and the settings profile panel were unreachable from
  every application. See ["The public profile"](#the-public-profile).
- `status.routing` reports whether the IronWire proxy overlay is declared and
  whether it is producing anything, in three states rather than two. Before
  this, a contributor who declared a proxy that never produced a row saw the
  same nothing as one who never declared it, and a declaration change did
  not take effect until the daemon was restarted. It now applies on the
  `set_settings` call. See ["`routing`"](#routing).
- `list_projects` now reports **discovered** projects as well as configured
  ones, each with the mode actually in force and a `configured` boolean. An
  onboarding screen that asks a contributor to exclude a repository has to
  be able to list a repository nobody has ruled on yet.
- `preview_turns` provides an index of turn boundaries **into the body
  `preview_body` already returns**. The transcript surface wants
  separators that identify `user` and `turn 1`, plus a `144 more turns` footer. It had
  nothing to place them from. This is strictly an overlay: `preview_body`'s
  request and response shapes are untouched, its bytes are unchanged, and
  every offset indexes that same string. The daemon deliberately does not
  re-render the events as turns -- that would drop `structured_payload`,
  `token_counts`, `latency_ms`, `cost_usd` and `failure_modes`, showing a
  contributor less than the artifact under a tab titled "exactly what would
  be sent". See ["`preview_turns`"](#preview_turns).
- `preview_request`, `preview_visible`, `preview_cancel`, and the
  `preview_ready` event form the **bounded** preview path. `preview` builds on
  the connection's time, which meant a shell drawing a list of N cards
  started N full read-parse-redact-serialize passes at once; on one
  contributor's machine (about 500 queued sessions, 11.7 GB across 4,097
  files, the largest 367.5 MB) that reached 1.7 cores sustained, 1.34 GB
  resident, and a load average of 649 inside three minutes. The daemon now
  owns a two-worker preview pool with deduplication, visible-first
  priority, cancellation, a size admission cap, and a result cache.
  `preview` itself is **unchanged** in request shape, response shape, and
  behaviour -- the CLI and the C ABI still use it. See
  ["Scheduled previews"](#scheduled-previews).
- `history_rollup` now carries an optional `community` object: this
  contributor's own line on the public roster, polled from the server's
  public snapshot on the daemon's own interval. Both desktop clients already
  draw a History community section and neither could populate it, because
  nothing on this contract carried the standing. Additive in the strict
  sense -- no existing `history_rollup` field changed shape, and a client
  that ignores the object is unaffected. See
  ["`history_rollup`"](#history_rollup).
- `history_detail`, reviewed public pages, and the seven `skill_*` methods
  add the account-owned session-to-skill flow. The daemon derives a candidate
  from one accepted correction, freezes the owner-reviewed Agent Skill,
  compares it with two controls through a NEAR-owned model, and exposes a
  signed, preview-before-write Codex installation with rollback. See
  ["Session detail and publication"](#session-detail-and-publication) and
  ["Tested skill workflow"](#tested-skill-workflow).
- `certificate_detail` provides a bounded read-only projection of a held
  witness certificate for native review surfaces. It returns signed claims,
  recovered signer, receipt state, and explicit expiry absence without
  exposing the stored envelope, signature, or certificate JSON.
- **K7 (history credit).** Three additive changes and one new method, all in
  service of the design's History screen:
  - `list_history` rows now carry `approved_unattended` and
    `approved_verdict`, recorded once at upload time rather than derived
    later, so a client can draw "you approved · Worked" versus "armed ·
    went without asking" without a second request. See
    ["History provenance (K7)"](#history-provenance-k7).
  - `history_rollup` now carries `taken_back`, and each of `week`,
    `month` and `all_time` a `withdrawn` bucket, for the design's "2 taken
    back" tile. A row withdrawn here or `revoked` by a withdrawal on the web
    counts there, once, and never in `other`.
  - `list_projects` now carries a top-level `unpurposed_traces`: scrubbed
    (previewed), undecided, Ask-me sessions, for the design's suggestion
    sentence. See ["`list_projects`"](#list_projects).
  - `status` now carries `unpurposed_traces` too, computed by the same
    function as `list_projects`', so the two always agree. See
    ["`status.unpurposed_traces`"](#statusunpurposed_traces).
  - `commons_credit_summary` is new: the commons' own settlement posture,
    read from the device route `GET /v1/contributors/me/settlement-posture`,
    and this contributor's points on its ledger, read from
    `GET /v1/account/credit-summary` with the account session. The daemon
    never read either before this. See
    ["`commons_credit_summary`"](#commons_credit_summary).
- **K9 (titles on the queue).** `title` -- previously served only on a
  `preview` summary -- is now also on every queue entry (`list_pending`, the
  `snapshot` event). It is never written to a receipt or a history row.
  The watcher computes it synchronously when it queues the session, from
  the same opening prompt and the same cut/truncate rule `preview`'s own
  `title` uses, but through the deterministic redaction pass alone rather
  than a full preview build. See ["`title`"](#title) and
  ["The preview content boundary"](#the-preview-content-boundary).
- **K10 (sizes in history, and the would-send size).** Two additive fields,
  so the History graph can weigh contributions by bytes and not only by
  count. `list_history` rows now carry `uploaded_bytes`: the serialized size
  of the redacted envelope a submission actually sent, recorded once at
  upload time. Every queue entry (`list_pending`, the `snapshot` event) now
  also carries `would_send_bytes`: the serialized size of the redacted
  envelope a preview pinned for that entry, present only once a preview has
  run. Neither is the raw session size on disk (`size_bytes`), which was the
  only figure either surface could report before this. See
  ["Sizes in history, and the would-send size (K10)"](#sizes-in-history-and-the-would-send-size-k10).
- **K12 (withdrawal dates on revoked rows).** `list_history` rows now carry
  `revoked_at`: when a server `revoked` read-back -- a withdrawal made on the
  web, which this daemon never drove -- was first observed, so a revoked row
  can show a date the way a locally `withdrawn` one already does from
  `withdrawn_at`. The server's read-back itself carries no timestamp, so this
  is the moment of first discovery rather than the moment of the web
  withdrawal; it does not move on a later poll that only re-confirms the same
  status. See
  ["Withdrawal dates on revoked rows (K12)"](#withdrawal-dates-on-revoked-rows-k12).
- **Credit outcome on history rows.** `list_history` rows now carry
  `credit_outcome_reason`, and a row's `credit_points_final` is now set for
  every trace the server has decided: the award, or `0.0` with a reason
  label when the trace was decided without one. A row with any final
  figure is decided; `history_rollup.credit_pending` no longer counts it.
  See ["Credit outcome on history rows"](#credit-outcome-on-history-rows).
- **History kept across a change of account.** `list_history` rows now
  carry `previous_account` (boolean, `false` when absent): the submission
  belongs to an account this device was enrolled under before the current
  one. Such a row keeps what the server last said about it instead of being
  reset to its upload receipt, `withdraw` refuses it with
  `previous-account`, `withdraw_bulk` leaves it out, and its credit is left
  out of `history_rollup`'s and `insights_submitted`'s credit totals. See
  ["History from a previous account"](#history-from-a-previous-account).
- **K15 (the native View menu's Group by and Sort by).** No field is added
  for this. Every Group by and Sort by option the native Traces tab needs
  is already answerable from `list_pending`'s entry fields, `list_projects`,
  and `list_history` -- once K11's `list_projects[].tools` (#1192) lands.
  K9's `title` (#1191) and K10's `would_send_bytes` and `uploaded_bytes`
  (#1196) have already landed. See ["View menu: Group by and Sort by
  (K15)"](#view-menu-group-by-and-sort-by-k15).
- **Nudge S3 (in-app suggestions).** `status` now carries `nudge`: which
  in-app suggestion leads, if any, as labels, a count and a time. Three new
  methods: `nudge_decline` (the in-app "Not now"), `nudge_opened` (the
  suggestion's own action) and `set_suggestions_enabled` (the switch, which
  `set_settings` also accepts as `suggestions_enabled`). Each publishes
  `status_changed`. See ["`status.nudge`"](#statusnudge).
- **Nudge S4 (verdict news).** `status.nudge` gains a second kind,
  `verdicts_landed` (U2), with `accepted`, `held`, `final` and `since`, and
  can read `unknown` while the history poll is stale. A new event,
  `history_changed` (counts only), is published when the daemon's own
  history poll finds verdicts that are new against its high-water mark.
  `nudge_opened {kind: "verdicts_landed"}` acknowledges them;
  `nudge_decline` refuses that kind with `nudge-kind-not-declinable`. See
  ["`status.nudge`"](#statusnudge) and ["Events"](#events).
- **Nudge U4b (idle sessions).** `status` now carries `idle_sessions`
  (`{count, tools, threshold_days}`, counts and tool display names only),
  and `status.nudge` gains a third kind, `idle_sessions`, ahead of the other
  two. `idle_sessions` and `review_backlog` share one "Not now". `list_pending`
  takes an optional `filter: "idle_sessions"` that lists exactly the set
  `status.idle_sessions.count` counts. No new event. See
  ["`status.idle_sessions`"](#statusidle_sessions) and
  ["`status.nudge`"](#statusnudge).
- **Nudge A2 (notification settings).** Settings gain
  `notifications_enabled` (the master switch), `menu_bar_mark_enabled`,
  `notify` (one switch per notification kind: `digest`, `idle_sessions`,
  `verdicts_landed`, `weekly_recap`, `insights_tip`) and the one-time offer
  markers `verdicts_offer_pending` and `idle_offer_pending`. Three new
  methods write them: `set_menu_bar_mark_enabled`,
  `set_notifications_enabled` and `set_notify_kind`; `set_settings` accepts
  the same keys. Each publishes `status_changed` when a value changes. They
  are stored and reported now; the digest, the news mark and the
  re-engagement arbiter read them in later slices, so today no behaviour
  changes. See ["Notification settings"](#notification-settings).
- **Nudge A3 (the news mark and the halo).** `status.nudge` gains `mark`
  (`news`, `ready`, `none` or `unknown`) and `mark_kinds` (the kind labels
  that lit it), both always present: the menu-bar icon state. `news` is a
  small solid dot past the mark, level with its top (macOS and GTK; the
  Windows tray still draws a hollow ring in the badge's slot until it is
  ported), below paused, only while `decisions_owed` is 0, for verdict
  news that is unacknowledged and younger than 72 hours; `ready` is a halo
  around the badge, only while `decisions_owed` is above 0, for idle-session
  candidates. No new method and no new event: the mark reads
  `menu_bar_mark_enabled` and `notify.idle_sessions`, and clears the news
  only through `nudge_opened {kind: "verdicts_landed"}` or by ageing out. See
  ["The menu-bar mark"](#the-menu-bar-mark-statusnudgemark).
- **Mission fit (nudge value addendum, section 1).** Three additive counts:
  `list_pending`'s entries gain `mission_fit`, `status.idle_sessions` gains
  `mission_fit`, and `status.nudge` gains `mission_fit` while `idle_sessions`
  or `review_backlog` leads. Each is how many of the daemon's live
  contribution-mission catalogue's matched missions a session fits (per
  entry), or how many sessions fit at least one (on `status`). **Absent,
  never 0, while the daemon holds no live catalogue** -- which is the case
  until the server's activity-missions policy publishes a mission with a
  version-1 predicate (see "The catalogue" under "Mission fit" below).
  Counts only: no mission id, title or criterion. No new method and no new
  event; `nudge::lead` reads none of it. See
  ["Mission fit"](#mission-fit-list_pendingmission_fit-and-status).
- **Local credit estimate (nudge value addendum, section 4).** Three additive
  objects: `list_pending`'s entries gain `credit_estimate {low, high, tier?,
  calibration, basis}`, and `status.idle_sessions` and `status.nudge` (while
  `idle_sessions` or `review_backlog` leads) gain `credit_estimate {low, high,
  known, calibration}`. A band of displayed credit, made on this device from
  content-free numbers about the session and a calibration table; never a
  single number and **never 0: absent means unknown**. Never on a sent entry,
  never in history. No new method and no new event; `nudge::lead` reads none
  of it. See
  ["Local credit estimate"](#local-credit-estimate-list_pendingcredit_estimate-and-status).
- **Suggested order (nudge value addendum, section 2).** One additive request
  parameter: `list_pending {order}`. Absent, `null` or `"queue"` is queue
  insertion order, byte for byte as before. `"suggested"` sorts the entries
  the other parameters selected by, in turn: mission fit (entries that fit
  first, an entry with no known fit next, then the rest; skipped while no
  catalogue is live), estimate tier (higher first; an entry with no estimate
  sorts with the middle tier; skipped for a one-tier table, which the
  built-in table is), the `user_turns` bucket (`>= 3`, `1..3`, `0`, then no
  recorded shape), the newest write first, then queue insertion order. With
  the built-in table the order is mission fit, then turns, then recency.
  Any other string is refused with `order-unrecognized`, a non-string with
  `order-invalid`. No response field changes and no new method or event.

`crates/trace-commons-contributor/tests/daemon_ipc_contract.rs` is the
executable half of this document. `hello` reports its own method list and a
test asserts that list matches `METHODS` in `src/daemon/ipc.rs`, so this file
and the implementation cannot drift silently.

## Transport

Two transports carrying an identical protocol. The framing, the method set,
and the error taxonomy do not vary by platform; only the listening and
connecting ends do. `ipc::serve_connection` is generic over the stream, so
both share one implementation of everything above the transport.

**Unix**: a domain socket at `$TRACE_COMMONS_CONTRIBUTOR_DIR/daemon.sock`
(default `~/.config/trace-commons/daemon.sock`). Access control is the
containing directory: the daemon refuses to serve unless it is 0700, and a
0700 directory belonging to another user is not writable, so no one else can
place a socket there either.

**Windows**: a named pipe at `\\.\pipe\trace-commons-daemon-<16 hex>`, where
the hex is a SHA-256 prefix over the state directory path. The path itself
itself, which under the default layout carries the OS username, and which a
pipe name would expose to every process on the machine.

The Windows access control is entirely different in kind, and the difference
matters. A named pipe does not live in the state directory; it lives in the
machine-wide pipe namespace, where any local process may attempt to open it
by name. **Its DACL is the only thing protecting it.** The daemon builds one
granting the creating user's SID alone (`D:P(A;;GA;;;<sid>)`, protected so
no inherited entry can widen it) and refuses to serve if it cannot. There is
no fallback to a default-ACL pipe, because that fallback is the
vulnerability. The first instance is created with `first_pipe_instance` so a
squatter cannot pre-create the name under a weaker descriptor and be served
on.

One behavioural difference on the client side: the Windows one-shot client
opens the pipe as a file handle, which has no equivalent of
`set_read_timeout`, so the 60-second request timeout is not applied there.

> **The Windows DACL is verified by CI, and that job has not yet run.**
> Type-checking for `x86_64-pc-windows-gnu` establishes the FFI signatures
> and the control flow and nothing about whether the descriptor actually
> excludes another user, which is a runtime property no cross-compile can observe.
> The observation is the named-pipe ACL step of the `windows contributor
> crates (tests, named-pipe ACL, update conformance)` CI job in `clients.yml`
> (`scripts/windows/verify-pipe-acl.ps1`, driving
> `src/bin/win-pipe-acl-probe.rs`): on `windows-latest` it creates a second,
> non-administrator local account, has it attempt to open the pipe, and
> requires ERROR_ACCESS_DENIED, with a control confirming the owning user is
> still admitted. The account is deliberately not an administrator because one can
> take ownership of any object and would reach the pipe regardless, so that
> test would look like evidence while proving nothing.
>
> **That job has run and passed** (PR #247, run 31307072159): `DENIED 5` from
> the second user: ERROR_ACCESS_DENIED, refused by the access check
> specifically rather than by pipe-busy or file-not-found, which the script
> rejects so a coincidental refusal cannot pass as evidence. It also recorded `CONNECTED`
> from the owner. The claim holds only while that job keeps running; weaken
> or remove it and the verification lapses with it.

`windows-sys` is approved (2026-08-08) for exactly this and scoped to
`[target.'cfg(windows)'.dependencies]`; macOS and Linux dependency trees do
not contain it.
See `docs/superpowers/specs/2026-08-08-contributor-shell-windows-design.md`.

## Framing

JSON, one message per line, UTF-8.

- **Request**: `{"id": <u64>, "method": "<name>", "params": {...}}`. `params`
  may be omitted.
- **Response**: `{"id": <same u64>, "result": {...}}` or
  `{"id": <same u64>, "error": {"code": "...", "message": "..."}}`.
- **Event** (server-pushed): `{"event": "<name>", "data": {...}}`. Events
  never carry an `id`; that is how a client distinguishes them from responses
  on the shared connection.

Rules:

- Every response echoes its request's `id`. Clients may pipeline; the server
  may answer out of order.
- Maximum line length is 1 MiB. A longer or unparseable line gets one
  `bad_params` response and the connection closes.
- `error.message` is always a fixed label, never a server response body,
  a path, or a token.

## Authorization

The 0700 state directory is the access control. The daemon refuses to serve
from a directory that is not 0700; a 0700 directory belonging to someone else
is not writable by this process, so a socket cannot be created there.

**There is no longer a terminal-only carve-out.** Through `v1`, two
operations -- arming a project for `set_project_mode: "auto_upload"` and
bulk-approving the whole queue with `approve: {"all": true}` -- were refused
over the socket (`not_authorized` / `tty-required`) and a client was expected
to tell the contributor to run a CLI command instead. `v1_1` removes that
restriction. Both calls now work over the socket exactly like every other
method, with no TTY requirement. **Applications must stop special-casing
these two calls or telling users to open a terminal for them.**

This is an accepted-risk change, recorded deliberately, not an oversight.
The `v1` rationale was that the socket would let same-user code arm the
contributor's own daemon to exfiltrate a project continuously. That reasoning
does not survive scrutiny: malware with same-user code execution can already
read the contributor's session files (e.g. `~/.claude/projects`) directly and
send them anywhere, and can install its own persistent watcher process to do
so continuously -- the daemon confers it neither the read access nor the
persistence it would need. Routing exfiltration through the daemon instead
would in fact be strictly worse for such an attacker: it is rate-limited,
capped, redacted, PII-filtered, and delivered to a server the attacker
cannot read back from. Holding the device key already lets an attacker
upload once; these two calls do not meaningfully extend what that key
already grants.

What replaces the restriction is **visibility, not gatekeeping**:

- Every autonomy change (`set_project_mode: "auto_upload"`) and every bulk
  approval -- `approve: {"all": true}` and `approve: {"project_id": ...}`
  alike -- appends a local, hash-only audit entry, readable via
  `list_audit`. A project-wide approval that matched nothing appends no
  entry, because nothing was approved. So does `set_consent_scopes`,
  and so does `cancel: {"project_id": ...}`
  -- undoing a batch approval is the same class of act as making one.
- The action and its audit entry are **one fail-closed unit**. If the entry
  cannot be persisted -- disk full, permissions, a corrupt log -- the action
  is rolled back and the call returns `audit-write-failed`. It does not
  succeed with a warning: an unrecorded change is exactly what removing the
  terminal-only restriction was not supposed to make possible.
- Arming records the terms it is granted under (see `auto-upload-voided`
  below). With no config to read them from -- not yet enrolled, or a config
  that cannot be read -- `set_project_mode: "auto_upload"` is refused with
  `arming-terms-unavailable` (`ERR_UNAVAILABLE`) before anything is recorded.
  Arming the unknown-project bucket is refused for its own reason first,
  also before anything is recorded.
- The durable log is capped and rotates oldest-first, so it cannot grow
  until appending to it starts failing. Capping `list_audit`'s output alone
  would not have bounded the file.
- Applications are expected to show armed (`auto_upload`) projects
  persistently in their UI, never collapsed away, so a contributor always
  knows what is armed.

**The audit log is a visibility feature for the contributor's own benefit.
It is not a security control, and this document does not claim it is one.**
It does not prevent anything; it only lets a contributor later see that
something happened. Do not build a security argument, a permission gate, or
any enforcement logic on top of `list_audit` -- it is a record, not a guard.

## Project identifiers

A project has three names on this contract, and they are not
interchangeable.

| Name | Who mints it | Crosses the socket | What it is for |
|---|---|---|---|
| `project_id` | the daemon | yes | naming a project back to the daemon |
| `project_label` | the daemon | yes | showing a project to a human |
| `project_key` | the caller | **no** | naming a project from a terminal |

### `project_id`

`project_id` is an opaque handle the daemon derives from the project key:
`"proj_"` followed by 16 hex characters of `sha256(project_key)`. It is a
hash, not an encoding, so it carries no path component and cannot be turned
back into one. It is derived rather than stored, so it is the same across a
daemon restart and across a policy file rebuilt from scratch, and there is
nothing to migrate.

It appears on every queue entry and every `list_projects` row: a client that
can see a project can name it. `set_project_mode` accepts it in place of
`project_key`, and it is the identifier **every socket client should use**.
`project_id` wins if both are sent.

An id resolves only against projects the daemon already knows: one already
in the policy, one sitting in the queue, or the `unknown-project` sentinel.
An id that resolves to none of those is refused with the fixed label
`project-id-unrecognized`, and nothing is recorded.

Knowing an id confers nothing. It is an identifier, not a capability: the
same call was always available to anyone who could name the directory, and
resolution is still limited to projects the daemon discovered on its own.

### Accepted `project_key` use

`project_key` is an absolute local path. It does not cross the socket in any
response, and no GUI should ever hold one. It remains an accepted
*parameter* for exactly one caller: a human in a terminal running
`daemon project <path> --mode ignore` **before that project's first
session**. This flow excludes a repository pre-emptively. The daemon
cannot mint an id for a project it has never discovered, so an id cannot
serve that flow, and the two coexist deliberately rather than one replacing
the other.

Sending neither is `bad_params` with `project_id-or-project_key-required`.

### `project_label`

`project_label` is **always derived by the daemon** from `project_key`. A
client cannot choose one. `set_project_mode` still accepts a `label`
parameter for compatibility with older clients, and ignores it: a
caller-supplied string used to be stored verbatim and then returned by
`list_projects` and written into `daemon-audit.jsonl`, which made both of
those -- the two surfaces the label-only rule exists to protect -- writable
by any socket client with an arbitrary path, token, or transcript fragment.

`project_key` itself is validated. It must be one of:

- the locked unknown-cwd sentinel (`unknown-project`), which can never be
  armed;
- a key the daemon already knows -- discovered on a queued session, or
  already present in the project policy;
- an absolute path that exists on this machine as a directory and
  canonicalizes to itself.

Anything else is refused with the fixed label `project-key-unrecognized`
and nothing is recorded. An unrecognized `project_id` is refused the same
way, with `project-id-unrecognized`. This keeps the label the daemon derives anchored to
something it can corroborate, rather than to a string a client invented.

## Privacy rules binding on clients

- Queue entries on the wire carry `project_label` and `project_id`, never
  `project_key` or `path`. Both of those are local filesystem paths and never
  cross the socket. Do not display or log a path. Render the label; send the
  id back.
- History records carry no path at all.
- `get_settings` reports five booleans -- `near_ai_configured`,
  `near_ai_inference_configured`, `near_ai_session_retained`,
  `claude_root_configured`, `codex_root_configured` -- and never the
  underlying values. `near_ai_configured` is **always `false`**: it reported
  the credential of the client-side NEAR AI second scan, which is retired
  (an older settings file's `near_ai` credential is never read, never crosses
  the socket, and is dropped on the next save). It stays on the wire because
  older shells decode it and gate their scan step on it. The next two are
  credentials and are **different credentials for different services**,
  which their near-identical names do not convey:
  `near_ai_inference_configured` is the NEAR AI inference key this daemon
  mints for a contributor, and `near_ai_session_retained` is the NEAR AI
  session kept alongside that key so the account balance can be read. The
  session is the **widest** of the three -- a refresh token can mint further
  API keys and read organization and workspace state, where the inference key
  buys inference and nothing else -- and it is the one that most obviously
  must never cross this socket. The last two are local filesystem paths. All
  five are configured-or-not facts an app may render as a checkmark, never as
  text containing the actual value.
- `get_settings` also reports `roots_declared`: whether both the Claude Code
  and Codex sources are declared (`watch` or `off`), answered by
  `daemon::settings::roots_declared`, the rule a contributing start enforces.
  A shell attached to another app's core reads this flag rather than deriving
  the rule from the `*_source_mode` fields.
- `preview` returns a **summary** over the socket -- counts, labels, and
  sizes. The full redacted event body is a separate call, `preview_body`,
  because it does not fit one frame and has to be paged. Both carry trace
  content under the preview boundary below. Account-authenticated session
  detail and tested-skill extraction have their own bounded content boundary.
  The one other session-derived text is a queue entry's `title` (K9), a
  bounded exception described under the boundary below; no other method
  returns session-derived text.
  An earlier revision of this document said the body was deliberately
  in-process only, reachable through the crate's C ABI, on the reasoning
  that any process could compute a preview for itself. That reasoning does
  not survive the deployment we recommend: the C ABI's entry point needs the
  daemon's shared state, which only the process holding the daemon lock has,
  and under a systemd-managed daemon with the window as a socket client that
  is never the window. Loading a second copy of the daemon's state is not a
  substitute -- it rewrites the queue file and sweeps the pinned envelopes
  the running daemon is still holding. So the body is served over the
  socket, paged.

### The preview content boundary

The preview interfaces deliberately carry trace content. The socket's
`opening_prompt`, the socket's `preview_body` chunks, and the C ABI's
`tc_preview_body` are all trace content. A contributor cannot consent to
sending something they cannot see; an approval given against a byte count
and a project name is not an informed one. This content is bounded:

- **Post-redaction only.** What preview carries is what the real redaction
  pipeline produced. Raw session text never crosses either boundary.
- **Only for an entry the caller already holds.** Content is reachable only
  by naming an `entry_id` already in the queue. There is no bulk read, no
  ambient read, and no way to ask for a session the daemon has not offered.
  An id that is not in the queue -- unknown, already swept, or never
  offered -- is refused by both `preview` and `preview_body` with the same
  fixed label, `bad_params` / `unknown-entry-id`, so the two cases are not
  distinguishable from outside.
- **Never onward.** It never appears in a log line, an audit entry, a
  history record, notification text, or a receipt. Not truncated, not
  summarized, not hashed-with-a-sample. Nothing copies it into any of those.

**The one exception: a queue entry's `title` (K9).** Every queue entry, in
`list_pending` and the `snapshot` event, carries `title`: the first non-empty
line of the opening prompt, cut and truncated as `preview`'s `title` is. It
departs from the first two rules above, deliberately, and only these ways:

- **Deterministic redaction only.** The watcher builds it when it queues the
  session, through the deterministic pass alone (secret-leak patterns, local
  paths, private emails, PEM blocks), never a configured prose filter. So it
  is never less redacted than an unenrolled `preview.title`, but can be less
  redacted than an enrolled contributor's.
- **Served in bulk.** It is on every row of the queue a client already
  lists, without naming an entry.

It keeps the third rule in full. It lives on the queue entry and goes when
the entry goes. It is never written to a receipt, a history record, a log, an
audit entry or a notification, and nothing copies it onward. A history list
shows the project label, not a title.

`preview_unsure_spans` is outside the exemption for the same reason as
`preview_turns` below: it carries fixed labels and byte offsets into the body
the caller already holds, never the text at those offsets, and is served
under the same `unknown-entry-id` rule.

`preview_turns` is **not** part of the exemption and does not need to be: it
carries event-type labels, tool names the envelope already records as
metadata, and byte offsets, never redacted text. It is still served only for
an entry the caller already holds, under the same `unknown-entry-id` rule,
because the shape of a contributor's transcript is itself something they
have not offered anyone.

The exemption also covers **the previewed envelope at rest**. A successful
`preview` writes the redacted envelope it built to the contributor's own
0700 state directory (`daemon-approved-envelope-{entry_id}.json`, 0600,
atomic), and the upload sends exactly those bytes rather than building a
second envelope. That is what makes preview and upload agree under a
privacy filter that does not reproduce its own output: an LLM-backed
filter (the pilot once ran one on the client; any attached filter can
behave this way) returns different spans for identical text, and any design that rebuilt-and-compared refused every
previewed entry forever. The stored bytes are held to the same bounds as
the rest of the exemption, plus three of their own:

- **Bounded in bytes.** One file per pinned entry, each at most the 16 MB
  envelope ceiling, and live entries are capped by `max_queue_entries` --
  but that pair alone would allow 7.8 GB of redacted trace content on a
  contributor's disk, which is not a bound anyone would choose. The store
  is held under a ceiling of its own (256 MB) by releasing the oldest
  pending previews.
- **Kept only while somebody is waiting on it.** The exemption is for an
  entry the contributor asked about, so a `pending` entry's stored envelope
  is released once it is three days old and the contributor has not acted
  on it; opening the entry again rebuilds and re-pins it. An `approved` or
  `uploading` entry is never released this way: its bytes are the bytes the
  upload will send.
- **Deleted when the entry resolves.** Uploading, refusing, failing,
  expiring, superseding, or revoking an approval all drop the file, and
  `logout` removes any that remain. If the bytes are missing or unreadable
  when the upload comes to read them, the approval is revoked and the entry
  re-offered -- never silently rebuilt.

They never cross the socket or the C ABI. `preview` reports the
`envelope_digest` that identifies them; it does not serve them.

Outside the preview, owned-session, and tested-skill response fields named in
this contract, the rule remains absolute: no unrestricted local path, token,
invite code, claim, device private key, or trace content appears in a log line,
error string, receipt, audit entry, notification text, or IPC response.

## Native onboarding state and bootstrap trust

`get_settings.admission_evidence_required` is an additive boolean derived from
configured witness admission policy. It is not proof of eligibility or a grant.
The separate `ironwire_attested_bodies` consent remains authoritative. If that
consent is off while admission is required, explicit witness review refuses with
`admission_receipt_unavailable` before transmitting a session. Clients must reread
`get_settings` after a failed settings write rather than display an assumed value.

The native wallet view carries `flow_id`, `state` (`Unsupported`, `Idle`,
`Checking`, `Ready`, `WaitingForWallet`, `Refused`, `Complete`), `busy`,
`can_check`, `can_start`, `can_edit`, `can_cancel`, `wait`, `message`, `tone`,
`glyph`, and optional `browser_url`. Shells render core copy and state, open the
browser handoff once, and request `wait` while requested by the view. Core owns
the two-second cadence and discards late replies after cancellation. Closing a
sheet sends `cancel`, including while start is pending. `Refused` uses the
returned refusal tone and glyph. Unsupported methods retain the invite flow.

`prepare_admission_session.view` adds `{ready, state, message, tone, glyph}` to
its existing result. Core requires both the expected status and a future expiry;
shells use `view.ready` rather than repeat readiness or clock rules.

Capability discovery bootstraps trust from allowlisted HTTPS at the ingest origin
chosen by the user (trust on first use). The advertised witness/issuer pins are
not independently authenticated merely because TLS succeeds. Operators must
provide an authenticated service origin; subsequent exchanges enforce the stored
pins. No account token, device key or PKCE verifier is returned to native views.

## Methods

| Method | Params | Result | Notes |
|---|---|---|---|
| `hello` | — | `schema_version`, `supported_versions[]`, `methods[]`, `events[]`, `max_line_bytes`, `service_level` | additive: `service_level` (integer, 2026-11-17) is what this daemon offers a shell using it as its background service; a shell below whose minimum it is, or a daemon that omits it, reads as "too old" (`daemon::service`) |
| `status` | — | see below | |
| `list_pending` | `project_id` (optional); `filter` (optional); `order` (optional) | `pending[]` of queue entries | `project_id` narrows the list to that project's `pending` entries, for Customize's past-session picker; refused with `project-id-unrecognized` if the daemon does not know that project, or `project_id-invalid` if it is not a string. Absent is every project, as before. `filter: "idle_sessions"` (nudge U4) narrows it to exactly the entries `status.idle_sessions.count` counts, from the same function, so the Traces card's Review shows the set it named; empty while that kind is off. Any other string is refused with `filter-unrecognized`, a non-string with `filter-invalid`; absent or `null` is every pending entry, as before. `order: "suggested"` (nudge value addendum, section 2) sorts the selected entries by mission fit, then estimate tier (skipped for a one-tier table), then the `user_turns` bucket, then newest write, then insertion order; absent, `null` or `"queue"` is queue insertion order, as before. Any other `order` string is refused with `order-unrecognized`, a non-string with `order-invalid`. The parameters combine: filters select first, `order` sorts second. Each entry carries `scrub`, `marks` / `content_marks` / `unsure_spans` (only once its pinned bytes are counted) and `second_look[]`; see "The scrub state and `second_look`" below. Each entry also carries `would_send_bytes`, the pinned preview's measured size (K10); see ["Sizes in history, and the would-send size (K10)"](#sizes-in-history-and-the-would-send-size-k10). While a mission catalogue is live each entry carries `mission_fit`, a count; absent otherwise; see ["Mission fit"](#mission-fit-list_pendingmission_fit-and-status). An entry with recorded features carries `credit_estimate`, a band; absent otherwise; see ["Local credit estimate"](#local-credit-estimate-list_pendingcredit_estimate-and-status) |
| `certificate_detail` | `entry_id` | held certificate claims and verification metadata | read-only; refuses entries without a witness pin and never returns raw artifact bytes |
| `route_disclosure` | — | `route`, `witness`, `local_filter`, `receipts`, `attested_bodies` | read-only, no network; what leaves this machine, to whom, and what this client checked; see "`route_disclosure`" below |
| `insights_glance` | `tz` (**required**: the shell's UTC offset in seconds east) | `enabled`, `feed`, and while enabled `readable`, then `updated_at`, `stale`, `date`, `tools[]`, `coverage`, `context_tip` | additive; read-only, no network, dry-run local; Insights feed L, gated on the `insights_ledger_feed` setting (on by default; owner decision D3, settled 2026-10-09); see "`insights_glance`" below |
| `insights_week` | `iso_week` (optional, `YYYY-Www`), `tz` (optional, seconds east) | `enabled`, `feed`, and while enabled `readable`, then `updated_at`, `sessions_stored`, `automated_stored`, `iso_week`, `week_start`, `comparable`, `unavailable`, `change_vs_last_week[]`, `rollup`, `routing_available`, `routing_unavailable`, `near_ai_credit`, `work`, `usage_by_day[]`, `overview`, `patterns`, `history[]`, `recap_card_enabled`, `goals` | additive; read-only, no network, dry-run local; Insights feed T, gated on the `insights_counter_pass` setting (on by default; product owner, 2026-10-29); see "`insights_week`" below |
| `insights_sessions` | `before` (optional, a `next` cursor from an earlier page), `limit` (optional, 1 to 200, default 200) | `enabled`, `feed`, and while enabled `readable`, then `updated_at`, `sessions_stored`, `revision`, `truncated`, `next`, `sessions[]` of `{session_ref, source, started_at, turns, tokens, sparkline, folder, inferred_task, user_task, user_outcome, analyzable}` | additive; read-only, no network, dry-run local; the Sessions tab over feed T, gated like `insights_week`; see "`insights_sessions` and `insights_session_drill`" below |
| `insights_session_drill` | `session_ref` (**required**), `tz` (optional, seconds east) | `enabled`, `feed`, and while enabled `readable`, then `session` (the `session_drill` shape, `feed: "counter_pass"`) | additive; read-only, no network, dry-run local; see "`insights_sessions` and `insights_session_drill`" below |
| `insights_session_label` | `session_ref` (**required**), `task` (optional: a task word, or `null` to clear), `outcome` (optional: an outcome word, or `null` to clear); at least one of the two | `enabled`, `feed`, and while enabled `readable`, then `session` (the row as `insights_sessions` lists it) | additive; writes only the daemon's labels file, no network, dry-run local; gated on `insights_counter_pass`; see "`insights_session_label`" below |
| `insights_analyze_session` | `session_ref` (**required**), `save` (optional bool, default `false`) | `enabled`, `feed`, and while enabled `readable`, then `analysis` (the core's `analyze` response: `type`, `insight`, `mutation_effects`) | additive; reads one watched session file, with `save` writes the standard Insights store, no network; refused in a dry-run daemon; gated on `insights_counter_pass`; see "`insights_analyze_session`" below |
| `insights_model_answers` | none | `enabled`, `feed`, and while enabled `readable`, then `updated_at`, `window_start`, `window_end`, `pricing` (`{basis, tables[]}`), `rows[]` (six, one per question; the rejection rows carry `kept_by_model[]` and their figures `kept`) | additive; read-only, no network, dry-run local; gated on `insights_counter_pass`; see "`insights_model_answers`" below |
| `insights_benchmarks` | `weeks` (optional: `4` or `13`, default `4`), `tool` (optional: `claude_code`, `codex`, or `null` for both), `population` (optional: `own`, the default, or `spawned` for Claude's sub-agent transcripts) | `enabled`, `feed`, and while enabled `readable`, then `updated_at`, `window_start`, `window_end`, `weeks`, `tool`, `population`, `pricing` (`{basis, tables[]}`), `sessions`, `min_sessions`, `categories[]` (eight, one per kind of work), `left_out`, `delegated` | additive, except `left_out.delegated`, removed 2026-10-29 (now the top-level `delegated`); read-only, no network, dry-run local; gated on `insights_counter_pass`; list-price figures owner-approved 2026-10-29; see "`insights_benchmarks`" below |
| `insights_submitted` | `weeks` (optional: `4`, `13`, or `null`/absent for all time), `tz` (optional UTC offset in seconds) | `enabled`, `feed`, and while enabled `readable`, then `updated_at`, `weeks`, `window_start`, `window_end`, `pricing`, `totals`, `by_model`, `by_model_left_out`, `by_task`, `by_task_unknown`, `code`, `by_week`, `by_project`, `left_out`, `traces_total`, `traces[]` | additive; read-only, no network, dry-run local; gated on `insights_counter_pass`; every submitted trace joined to its counter row through the upload queue (product owner, 2026-10-29); see "`insights_submitted`" below |
| `subscription_usage` | `refresh` (optional bool), `interactive` (optional bool; needs refresh), `provider` (optional `codex`/`claude`/`gemini`), `login` (optional local login ID; required for Claude Refresh) | versioned provider/login snapshots with current windows and banked reset inventory | display only; off answers without reading credentials. Explicit Refresh schedules bounded selected-login work and returns immediately; background ticks never acquire credentials. Each provider's `enabled` follows its setting: `subscription_usage_codex_enabled`, `subscription_usage_claude_on`, and `subscription_usage_gemini_on`, all on by default. See “Subscription usage” below. |
| `preview` | `entry_id` | see below | summary only; the body is `preview_body` |
| `preview_body` | `entry_id`, `offset` (optional), `limit` (optional), `body_digest` (required when `offset > 0`) | `chunk`, `next_offset`, `total_bytes`, `body_digest`, `envelope_digest`, `enrolled`, `max_chunk_bytes` | the redacted body, paged; see "`preview_body`" below |
| `preview_turns` | `entry_id`, `body_digest` (**required**) | `entry_id`, `body_digest`, `envelope_digest`, `turn_count`, `turns[]`, `leaves_this_mac` | an index of turn boundaries **into the body `preview_body` returns**; the body itself is unchanged. See "`preview_turns`" and "`leaves_this_mac`" below |
| `preview_unsure_spans` | `entry_id`, `body_digest` (**required**) | `entry_id`, `body_digest`, `envelope_digest`, `span_count`, `spans[]`, `spans_truncated` | byte ranges **into the body `preview_body` returns** that look like personal data the scrubber did not mark, each with a fixed label; offsets and labels only, never the text. See "`preview_unsure_spans`" below |
| `prepare_admission_session` | `entry_id`, `backend`, `confirmed: true` | `status: "ready_for_next_inference"`, `expires_at`, `view` | consent-gated challenge registration for the next inference; no funding or routing changes |
| `native_wallet_flow` | `action: open/check/start/wait/cancel`; `flow_id` after open; `ingest_url` for check/start; `account_id` for start | shared wallet view (see below) | owns capability checks, origin validation, polling cadence and cancellation; no new C ABI |
| `near_account_capabilities` | `ingest_url` | validated `ready`, issuer, audience and witness settings; on `ready: false` a `reason` of `address_refused`, `unreachable` or `unsupported` | checks allowlisted HTTPS service; no signup or funding. With `TRACE_COMMONS_ALLOWED_HOSTS` unset the allowlist is derived from `ingest_url` plus the issuer and witness hosts that origin publishes |
| `near_account_start` | `ingest_url`, `account_id` | `attempt_id`, `browser_url`, `status` | explicit wallet ceremony; keys and PKCE stay in daemon |
| `near_account_status` | `attempt_id` | `attempt_id`, `status` | no account token or signing material |
| `near_account_cancel` | `attempt_id` | cancellation state | cancels the matching local attempt |
| `near_ai_credential_start` | `provider` (optional; one of the build's `channel::NEAR_AI_SIGN_IN_PROVIDERS`: production `near`, `github`, `google`; a `near-ai-staging` build `google` only, and `near` and `github` are refused). Shells send none | `attempt_id`, `browser_url`, `status` | asynchronous only; opens a sign-in whose result is an inference key kept on this machine. With no `provider`, `browser_url` is the daemon's own loopback page listing the build's logins, and the one picked there continues on the same port; a build with one login goes straight to it. When the Commons has accepted a NEAR AI login on this device (first enrollment, or a renewal with the stored login), the page lists that login first and marks it; the tag (`near`, `github` or `google`, nothing else) is kept in the daemon file `near-ai-login.json` and removed by `unenroll`. The browser URL is returned **once** and no poll re-serves it |
| `near_ai_credential_status` | `attempt_id` (optional) | `state`, plus `attempt_id` and `attempt_status` for a caller that named the current attempt | never errors on a missing or stale `attempt_id`: `state` is a fact about the machine. See "The credential state" below |
| `near_ai_credential_cancel` | `attempt_id` (optional) | `attempt_id`, `status` when named; `status` alone when not | stops this machine waiting on the browser; unnamed, it stops whatever sign-in is in flight and never echoes the id; `near_ai_credential_unknown` if a named id is not the current attempt, or if an unnamed cancel finds no sign-in in flight (none ever started, or the last one finished); a named cancel of the finished current attempt answers its terminal status and changes nothing |
| `near_ai_credential_forget` | — | `removed`, `revoked: false` | removes the key from **this machine only**; `revoked` is always false and is not a placeholder. See "The credential state" below |
| `near_ai_credential_migrate` | — | `migrated`, `state` | asynchronous only; macOS. Copies the sign-in an earlier build kept in the login keychain into the data-protection store under the same reference, and never deletes the legacy entry. The one read of the login keychain, so it may raise a password prompt, which is why only a contributor's action sends it. `migrated: false` means neither store held it, and the dangling reference was dropped (`state` becomes `absent`). A refused legacy read is an error and changes nothing. See "The credential state" below |
| `referral_codes_list` | — | `codes[]` of `{code_id, code, state, created_at, referee_count, bonus_owed_nano_usd}`, `max_live_codes`, `live_codes`, `can_create`, `people_joined`, `bonus_owed_nano_usd`, `bonus_sent_nano_usd`, `bonus_waiting_nano_usd` | asynchronous only; account session (`account-session-required` without one). `code` is `TC-XXXXX-XXXXX`, or `null` when the commons cannot open it; `state` is `live`, `disabled`, `suspended` or `voided`. Amounts are whole nano-USD, never below zero. Referral spec section 6 |
| `referral_codes_create` | — | `code_id`, `code`, `created_at` | asynchronous only; account session. Refusals keep the commons label: `referral_unavailable` (the program is not open), `referral_code_limit_reached`, `referral_account_ineligible`. Writes the label-only audit row `referral-code-created` |
| `referral_codes_disable` | `code_id` (**required**, a UUID the list answered) | `code_id`, `state` | asynchronous only; account session. People who joined with the code keep earning its owner a bonus. `referral_code_not_found` for a code this account does not hold. Audit row `referral-code-disabled` |
| `referral_apply` | `code` (**required**, as typed) | `outcome: "applied"`, `applied_at`, `earn_until` | asynchronous only; account session. Text that is not a code is refused here with `referral-code-invalid` and never sent; a code is sent only in canonical form. Every refusal by the commons is the one label `referral_not_applied`, whatever the reason. Audit row `referral-applied` |
| `referral_status` | — | `applied`, `applied_at`, `applied_via` (`signup` or `later`), `earn_until`, `apply_until`, `can_apply` | asynchronous only; account session. The referee sees that a code is applied, never whose. `can_apply` is true while none is applied and `apply_until` has not passed |
| `witness_preview_request` | `entry_id`, `raw_session_confirmed: true`; optional `outcome`, `correction`, `background` | `status: "ready"`, `summary`; with `background: true`, `status: "in_progress"`, `entry_id` | awaits explicit remote review (or, in the background, returns at once and ends with a `witness_review_ready` event); saves and pins certified bytes without approval or upload |
| `preview_request` | `entry_id` | `entry_id`, `state`, and the fields that state carries | enqueues and returns immediately; the result arrives as a `preview_ready` event. See "Scheduled previews" below |
| `preview_visible` | `entry_ids[]` | `visible: <count>` | replaces the on-screen set wholesale; decides preview **order**, never membership |
| `preview_cancel` | `entry_id` | `entry_id`, `dropped` | drops a queued preview, or discards a running one's result; `dropped: false` is a no-op, not an error |
| `approve` | `entry_id`, `all: true`, or `project_id`; `outcome` (optional); `correction` (optional, `entry_id` + `partly`/`failed` only); `filter` (optional, `all` or `project_id` only) | `approved: <count>`, `approved_ids`, `approved_at`, `hold_secs`, `hold_until`, `flagged`, `redactions`, `skipped[]` | `all: true` no longer requires a terminal; `project_id` approves that project's `Pending` entries and no others, matched by the id `entry_value` publishes (never `project_label`, which is display text and unstable), and is refused with `project-id-unrecognized` if the daemon does not know that project; the three are mutually exclusive and `all` wins over `project_id` wins over `entry_id` when more than one is sent; refused with `contribution-override-never` while a Never contribution override is in force (#1208), and with `consent-scopes-not-chosen` in every form while the enrollment's scopes were never chosen (see "Sending needs chosen consent scopes"); `filter: "idle_sessions"` narrows a group to exactly what `list_pending {filter: "idle_sessions"}` lists, from the same function, so a folder's Submit under the idle filter sends what that list shows and nothing it hid; empty while that kind is off. Any other string is refused with `filter-unrecognized`, a non-string with `filter-invalid`, and a filter with only `entry_id` with `filter-needs-group`; see "The approval hold", "What `approve` reports" and "The `outcome` verdict" below |
| `dismiss` | `entry_id` | `ok: true` | declines the **session**, not just this entry: the daemon never offers that session file again, however much it grows afterwards. See "`dismiss` is permanent" below |
| `keep` | `entry_id` | `kept: true` | "Keep on this Mac": the **reversible** decline. The entry must be `pending`, or `approved` unattended, which the keep revokes (`not-pending` otherwise, `unknown-entry-id` if there is none). See "`keep`: Keep on this Mac" below |
| `undo_keep` | `entry_id` | `kept: false` | returns a kept entry to `pending`, waiting for a person; `not-kept` for anything that is not kept, a dismissed entry included; `queue-full` at the queue cap; `project-ignored` if its folder is now Never. See "`keep`: Keep on this Mac" below |
| `list_kept` | — | `kept[]` of queue entries | every kept entry, in the `list_pending` shape, so a shell can show them and offer the undo |
| `list_past_sessions` | `project_id` (required) | `sessions[]` of past-session rows (the newest 500), `total`, `not_listed`, `project_mode` | the first-run past-session picker: one folder's past sessions, queued or never offered, each named by an opaque `session_id`, never a path; no session is loaded before the person chooses (only what each adapter's discovery already reads); `project_id-invalid` / `project-id-unrecognized`, never an empty list for an unknown folder. See "`list_past_sessions`" below |
| `include_past_sessions` | `project_id`, `session_ids[]` (at most 500 ids, duplicates counted; at least one) | `approved`, `skipped[]` of `{session_id, label}`, `approved_entry_ids[]`, `hold_until` | the picker's Continue: a person's `approve` of exactly the sessions named, never `include_backlog`; the whole call is refused on one foreign id (`session-id-unrecognized`), a Never folder (`project-mode-never`), the Never override or the live-included limit (`included-sessions-limit`); writes `past-sessions-included` first. Async entry point only: the synchronous one answers `past-sessions-requires-async`. See "`include_past_sessions`" below |
| `cancel` | `entry_ids`, optional `approved_at` | `canceled`, `sent`, `unconfirmed`, `message` | Undo a single approval. See “The approval hold” below. |
| `cancel` | `entry_id` **or** `project_id` | `ok: true` (`entry_id`) or `canceled: <count>` (`project_id`) | returns matching `approved` entries to `pending` and clears their pin, so the next `approve` rebuilds; guaranteed to succeed for the whole hold; `project_id` undoes that project's `approved` entries and no others -- `pending` entries are left alone, matched by the id `entry_value` publishes (never `project_label`) -- and is refused with `project-id-unrecognized` if the daemon does not know that project; the two selectors are mutually exclusive and `project_id` wins if both are sent; a known project with nothing `approved` succeeds with `canceled: 0`; the single-`entry_id` form errors if that entry is not currently `approved`; see "The approval hold" below |
| `pause` | `until` (optional RFC 3339 timestamp) | `paused: true`, `paused_until` | see "Pause semantics" below |
| `resume` | — | `paused: false` | |
| `list_projects` | `include_found` (optional boolean) | `projects[]` of `{project_id, project_label, mode, folder_mode, added_at, configured, is_unresolved_bucket}`, plus a top-level `unpurposed_traces` | configured **and** discovered projects; see "`list_projects`" below |
| `set_project_mode` | `project_id` **or** `project_key`, `mode` (`label` accepted and ignored), `include_backlog` (optional boolean, `auto_upload` only) | `ok: true`, `purged: <count>`, `retracted: <count>`, `from_now`, `overridden_by` (`null` or the override's mode) | socket clients send `project_id`; `auto_upload` no longer requires a terminal; see "Naming a project" above, "`set_project_mode` and the ignore purge" and "Arming from now" below |
| `plan_project_modes` | `project_ids` (array), `mode` | `outcome`, `project_ids`, `turns_off_automatic`, `pending`, `confirmation` (when `outcome` is `confirm`), `bulk_modes` | reads only; see "`plan_project_modes` and `set_project_modes`" below |
| `set_project_modes` | `project_ids` (array), `mode` (`notify_only` or `ignore`), `agreed` (optional `{turns_off_automatic, pending}`) | `changed`, `total`, `purged`, `refused` (only when stopped part way) | `auto_upload` refused with `bulk-automatic-refused`; `bulk-confirmation-stale` when the live counts outgrow `agreed`; see below |
| `set_contribution_override` | `mode` (`notify_only`, `auto_upload` or `ignore`), `confirm` (boolean; `true` required for `auto_upload`) | `changed`, `contribution_override: {mode, since}`, `returned: <count>` | the menu-bar pill's global override (#1173); per-folder modes are never written; `auto_upload` is a grant, refused with `arming-terms-unavailable` without terms (#1208) and with `consent-scopes-not-chosen` while the enrollment's scopes were never chosen; see "The contribution override" below |
| `clear_contribution_override` | — | `cleared`, `returned: <count>` | every folder back on its own mode; see "The contribution override" below |
| `mission_matches` | `catalogue` (a contribution mission catalogue; PROVISIONAL, shape owned by Z7/Z8) | `matches[]` of mission ids, `read: {tools, folders}` (counts) | K16 (#1173): which contribution missions this Mac's work fits, worked out on this Mac only; read-only; refused with `catalogue-required`, `catalogue-invalid` or `catalogue-schema-unsupported`; see "`mission_matches`" below |
| `list_history` | `limit` (optional, default 50, max 1000) | `history[]`, each row now also carrying `approved_unattended`, `approved_verdict`, `uploaded_bytes`, `revoked_at`, `credit_outcome_reason`, and `previous_account` | see "History provenance (K7)", "Sizes in history, and the would-send size (K10)", "Withdrawal dates on revoked rows (K12)", "Credit outcome on history rows" and "History from a previous account" below |
| `history_rollup` | — | see below | now also carries `taken_back`, and a `withdrawn` bucket in each window |
| `commons_credit_summary` | — | `posture_state`, `commons_settlement`, `commons_settlement_explanation`, `commons_graded` (device route); `points_state`, `points_unknown_reason` (`account-session-required` when no account session could be used or renewed, else null), `commons_points_earned_this_period`, `commons_points_lifetime_earned`, `commons_pending_review`, `commons_currency_code`, `commons_currency_earned_this_period`, `commons_period_start`, `commons_period_end` (account route); `observed_at` | always succeeds; see "`commons_credit_summary`" below |
| `history_detail` | `submission_id` | owned redacted outcome, correction, up to 24 evidence candidates, contributed versions, publication state, and an opaque local owner-scope digest | one account-authenticated request; each excerpt capped at 700 characters; native clients use the digest only to evict account-owned caches after sign-in changes |
| `skill_candidate` | `submission_id` | candidate, correction, up to six evidence excerpts, default draft, manual control, evaluation contract, and optional replacement review id | reads the same account-owned redacted record as `history_detail`; no model call |
| `skill_review` | `candidate_id`, `draft: {name, description, procedure}`, `replaces_review_id` (optional) | reviewed draft, complete `SKILL.md`, SHA-256, and source lineage | validates and freezes the exact skill locally; a changed prior review requires its id |
| `skill_evaluate` | `review_id`, `skill_sha256` | bounded three-arm evaluation report, source-exclusion record, regressions, and install verdict | uses one eligible NEAR-owned model; sends public fixtures and approved generic skill content only |
| `skill_install_plan` | `evaluation_id` | exact `SKILL.md`, signed marker JSON, separate preview digests, symbolic locations, occupancy, and install permission | performs blocking local inspection without writing the package |
| `skill_install_commit` | `plan_id`, `as_previewed_sha256`, `as_previewed_marker_sha256` | installed package identity, source lineage, digests, time, and symbolic target location | one-use commit of both previewed files; never accepts paths from the client |
| `skill_install_status` | `source_submission_id` | `installed`, plus verified `skill` or `null` | verifies exact signed on-disk state after restart |
| `skill_install_rollback` | `install_id`, `source_submission_id` | `removed`, `retained_directory` | makes the skill unavailable with one quarantine rename and retains a non-loadable backup |
| `publish_public_run` | `submission_id`, `draft`, `task_success`, `contributed_version`, `expected_publication_version` | reviewed public page | computes the approval digest over every public field and owner-state version |
| `unpublish_public_run` | `submission_id` | `unpublished`, `expected_publication_version` | idempotent account-authenticated request |
| `refresh_history` | — | `requested: true` | |
| `list_audit` | `limit` (optional, default 50, max 1000) | `entries[]`, newest first | see "Audit log" below |
| `queue_outcome_counts` | — | `reasons: {label: count}` | see "queue_outcome_counts" below; does **not** cover sessions never queued |
| `probe_routing` | `port` (required), `token_dir` (optional absolute directory) | `outcome`, plus `token_path` or `port` | asks a declared IronWire proxy whether it is there; performs real loopback I/O and **never returns the token**; see "`probe_routing`" below |
| `discover_routing` | — | `found`, plus `port` and optionally `token_path` when found | reads the pointer a running IronWire published, so the declaring flow can pre-fill instead of asking; no network I/O and **never returns the token**; see "`discover_routing`" below |
| `harness_list` | — | `catalog_present`, `harnesses[]`, `activity`, `spend`, `destination_port` | which coding tools this machine has and whether each sends its calls here; reads the filesystem on every call, never a cache; see "The harness list" below |
| `harness_plan` | `id` (required), `action` (`connect` \| `disconnect`) | `id`, `action`, `outcome`, `plan_id`, `path`, `changes[]`, `occupied[]` | works out an edit and **writes nothing**; see "The harness list" below |
| `harness_commit` | `plan_id` (required) | `id`, `action`, `committed: true`, `path`, `backup_path` | makes an edit that was already shown; takes a plan id and **nothing else**, so a shell cannot ask for a write it did not preview |
| `quiesce` | `timeout_secs` (optional, default 60, max 300) | `quiesced: true`, `waited_ms` | parks uploads for an update swap; `busy` / `quiesce-timeout` if in-flight work does not finish in time |
| `get_settings` | — | settings; credential presence as booleans, source declarations as `*_source_mode` (`unset`/`off`/`watch`), never local paths; `source_revisions` counts each declaration's writes by settings key (`claude_source` for `claude_root` too), absent before the first, so a shell can tell a declaration landed while its mode stayed `watch` | |
| `get_setup_status` | empty object | versioned completion/readiness state, enrollment scope, saved data uses and available scope choices | read-only; no offline initialization or setup mutation |
| `complete_setup` | `expected_scope` from `get_setup_status`; optional `scopes[]` of wire-name data uses | durable completion state for the same enrollment | agent-selected scopes use the existing validation/audit path; publishes `status_changed`; grants no automatic-upload permission |
| `get_config_schema` | empty object | versioned settings-patch JSON Schema, effects and patch semantics | read-only; credentials and read-only settings are not settable properties |
| `preview_settings` | partial object accepted by `set_settings` | versioned canonical before/after changes; redacted values remain hidden | read-only; validates without persistence or runtime effects |
| `set_settings` | any of `quiescence_secs`, `digest_interval_secs`, `digest_schedule`, `approval_hold_secs`, `local_notifications`, `claude_root`, `codex_root`, `claude_source`, `codex_source`, `gemini_source`, `cline_source`, `opencode_source`, `antigravity_source`, `trajectory_source`, `ironwire`, `ironwire_attested_bodies`, `token_distributions_contribution`, `token_capture_enabled`, `private_inference`, `private_inference_offer_seen`, `scrub_check`, `suggestions_enabled`, `settlement_estimate_enabled`, `missions_enabled`, `notifications_enabled`, `menu_bar_mark_enabled`, `share_usage_data`, `notify`, `verdicts_offer_pending`, `idle_offer_pending`, `max_uploads_per_day`, `max_bytes_per_day`, `insights_ledger_feed`, `insights_context_threshold`, `insights_counter_pass`, `insights_recap_card_enabled`, `subscription_usage_codex_enabled`, `subscription_usage_claude_on`, `subscription_usage_gemini_on`, `subscription_usage_claude_enabled`, `managed_terminal`, `managed_favorite_models`, `managed_cli_options`, `managed_folder_settings`, `chat_tool_folders` | updated settings | see "`set_settings`" below |
| `set_managed_herdr` | `on` (**required** boolean; anything else is `bad_params` / `on-required`) | `managed_herdr` | "Group sessions in herdr": writes `managed_herdr` through `set_settings`, then publishes `managed_changed`; see "`set_settings`" below |
| `record_usage_event` | `event` (**required** string, one of `trace_commons_protocol::usage_analytics::USAGE_EVENTS`; anything else is `bad_params` / `usage-event-unknown`, missing is `bad_params` / `event-required`) | `{recorded}` (boolean) | DRAFT, NEEDS APPROVAL (2026-11-04). Adds one to `event`'s total for this ISO week, only while counting is on: `share_usage_data` on, and the commons' `GET /v1/public/usage-region` (decided by the request's IP address) answered `analytics_allowed: true` within 7 days. Otherwise drops the report and answers `recorded: false`, which a shell ignores. Writes only the daemon's `usage-analytics.json`, which also holds the anonymous install id (a random UUIDv4 made when counting first turns on); the daemon pass sends finished weeks, with that id, to `POST /v1/usage-events`. Publishes nothing. Allowed in dev dry-run |
| `consent_options` | — | `scopes[]` of `{name, title, description, always_on, grants_data_use}` | |
| `set_consent_scopes` | `scopes[]` (wire-name strings; omitted means floor scope only) | `consent_scopes[]` | requires an existing enrollment |
| `enroll` | `grant` xor `invite`, `scopes[]` (optional) | `enrolled: bool`, and on success `tenant_id`, `device_key_id`, `consent_scopes[]` | performs real network I/O |
| `unenroll` | none | `unenrolled: true`, `removed: bool`, `approvals_returned` | removes this Mac's enrollment locally; no server call; see "`unenroll`" below |
| `acknowledge_grant_voids` | `ids[]` (**required**) | `acknowledged: <count>` | records that the void notices with these ids were shown; see "Void notices" below |
| `legacy_invite_migrate` | `invite` (optional: the invite link or code, sent only after `legacy_migration_invite_needed`) | `migrated: true`, `folders_kept`, `automatic_grant_kept`, `legacy_session_revoked` | async only; performs real network I/O; moves a legacy invite identity to the contributor's NEAR AI account at their request; refusals are `legacy_migration_*` labels; see "Moving a legacy invite identity" below |
| `acknowledge_legacy_invite_migration` | — | `acknowledged: bool` | records that the move notice was shown |
| `acknowledge_arming_rewordings` | `ids[]` (**required**) | `acknowledged: <count>` | records that the rewording notices with these ids were shown; see `arming_rewordings` below |
| `near_ai_balance` | `fresh?` | `state`, `currency`, `scale`, `remaining_nanos`, `spend_limit_nanos`, `total_spent_nanos`, `total_requests`, `total_tokens`, `observed_at`, `change_24h_nanos`, `change_24h_text`, `received_total_nanos` | performs real network I/O; **always succeeds** and reports every way of not knowing as a named `state`; see "`near_ai_balance`" below |
| `near_ai_spend_organizations` | `fresh?` | `state`, `organizations[]` (`id`, `name`, `role`, `current`), `current_organization_id`, `explicit`, `chosen`, `multiple`, `prompt`, `revoke_pending`, `view` | async only; performs real network I/O; **always succeeds**; see "Choosing the spending organization" below |
| `near_ai_spend_organization_select` | `organization_id` (**required**) | `switched`, `revoke_pending`, `organization_id` | async only; performs real network I/O; mints a key in the chosen organization, moves Private AI onto it, then revokes the key it replaced; refusals are `near_ai_spend_org_*` labels; see "Choosing the spending organization" below |
| `set_public_profile` | `handle` (required), `bio` (required, string **or** `null`) | the profile, plus `handle_persisted` | performs real network I/O; replaces the whole profile; see "The public profile" below |
| `clear_public_profile` | — | the profile (now empty), plus `withdrawn: true` and `handle_persisted` | performs real network I/O; see "The public profile" below |
| `get_public_profile` | — | `on_roster`, `handle`, `bio`, `public_since`, `public_url` | a LOCAL cache, not a server read-back; `public_url` is always `null` |
| `nudge_decline` | `kind` (**required**: a suggestion kind label with a "Not now", today `idle_sessions` or `review_backlog`, which share one; `verdicts_landed` is refused with `nudge-kind-not-declinable`); `subject` (reserved: refused while no kind takes one) | `declined: true` | the in-app "Not now"; local only; publishes `status_changed`; see "`status.nudge`" below |
| `nudge_opened` | `kind` (**required**: `idle_sessions`, `review_backlog` or `verdicts_landed`); `subject` (reserved, as above) | `opened: true` | sent only from the suggestion's own action, never for being shown; for `verdicts_landed` it acknowledges the news; local only; publishes `status_changed`; see "`status.nudge`" below |
| `set_suggestions_enabled` | `on` (**required**, boolean) | `suggestions_enabled` | the in-app suggestions switch; writes `suggestions_enabled` through `set_settings`; publishes `status_changed` |
| `set_menu_bar_mark_enabled` | `on` (**required**, boolean) | `menu_bar_mark_enabled` | the menu-bar news mark and halo switch; writes `menu_bar_mark_enabled` through `set_settings`; publishes `status_changed` when it changes; see "Notification settings" below |
| `set_managed_terminal` | `terminal` (**required**: one of this platform's ids -- macOS `terminal`, `ghostty`, `iterm2`, `kitty`, `wezterm`, `alacritty`, `warp`, `rex`; Windows `windows_terminal`, `powershell` (offered only where Windows Terminal is not installed); Linux `gnome_terminal`, `ptyxis`, `konsole`, `xfce4_terminal`, `ghostty`, `kitty`, `wezterm`, `alacritty`, `foot`, `terminator`; anything else is `bad_params` / `terminal-unrecognized`) | `managed_terminal` | the terminal app managed sessions open in; writes `managed_terminal` through `set_settings`, then publishes `managed_changed`; see "`set_settings`" below |
| `managed_model_favorite_set` | `model` (**required**, a model id), `favorite` (**required**, boolean) | `favorites` (`[string]`, the stored list) | async only; stars or unstars one model for the Launch sheet's picker; writes `managed_favorite_models` through `set_settings`; see "Managed session model choice" below |
| `managed_cli_model` | `tool` (**required**), `cli_options` (**required**, the session's CLI options text) | `model` (string or null) | local only, reads nothing from NEAR AI; the model the tool's own flag names in `cli_options` (Claude Code `--model`; Codex `-m`/`--model`), which the launcher runs instead of the picker's and weighs every secondary model against; options that do not parse name none. The macOS background picker reads `managed_model_catalogue`'s `background`/`background_sets` for this model |
| `managed_cli_options_set` | `tool` (`claude`, `codex`, `opencode`), `options` (string) | `tool`, `options`, `revision` | validates and saves through `set_settings.managed_cli_options`; returns the current saved value and managed revision so older snapshots cannot undo an acknowledged save; invalid quoting or reserved flags return `managed-cli-options-invalid` |
| `managed_folder_settings_get` | `tool`, `cwd` (existing absolute folder) | `tool`, `model`, `collect_traces`, `cli_options`, `remembered`, `revision`, `project_workflows` | canonical folder/agent preferences; falls back to global CLI options, default model and collection off; never selects an account. `project_workflows` (boolean; absent from an older daemon) says whether Claude Code would find workflows for this folder, in the folders the launch reads; always `false` for other tools. The macOS sheet shows the shared `project_workflows` line when it is `true` and the session is on NEAR AI |
| `managed_folder_settings_reset` | `tool`, `cwd` | same as lookup | removes only this canonical folder/agent profile through the normal settings writer and returns effective defaults |
| `set_notifications_enabled` | `on` (**required**, boolean) | `notifications_enabled` | "Notifications from Trace Commons", the master switch; writes `notifications_enabled` through `set_settings`; publishes `status_changed` when it changes; see "Notification settings" below |
| `set_notify_kind` | `kind` (**required**: `digest`, `idle_sessions`, `verdicts_landed`, `weekly_recap` or `insights_tip`), `on` (**required**, boolean) | `kind`, `on` | one notification kind's switch; writes `notify.<kind>` through `set_settings`; answering `verdicts_landed` or `idle_sessions` ends that kind's one-time offer; publishes `status_changed` when it changes; see "Notification settings" below |
| `subscribe` | `accepts[]` (optional: opt-in event names) | `subscribed: true`, plus `accepts[]` when the request carried `accepts`; then a `snapshot` event | see "Opt-in events" below |
| `shutdown` | — | `stopping: true` | |
| `withdraw` | `submission_id` | `withdrawn: true`, `distribution_reach` | performs real network I/O; `unavailable` / `previous-account`, with no call made, for a `previous_account` row; see "Withdrawal" below |
| `withdraw_bulk` | `status` (`submitted` \| `quarantined` \| `accepted`) | `withdrawn: <count>`, `failed: <count>` | performs real network I/O; see "Withdrawal" below |
| `model_training_consent_status` | — | `eligible_count`, `submission_ids[]` | performs real network I/O; see "Adding model training to sent traces" below |
| `model_training_consent_grant` | `all_eligible: true`, or `submission_ids[]` (1 to 500) | `results[]` of `{submission_id, outcome, granted_at?, award, award_withheld_reason?}`, `remaining_eligible` | performs real network I/O; see "Adding model training to sent traces" below |
| `inference_connection_offers` | — | `offers[]` of `{offer_id, revision, provider_id, disclosure_version, config_digest}` | account session; a read that selects nothing; see "Connecting inference" below |
| `inference_connection_current` | — | `selection` (or `null`), `installed_on_this_device`, `pending_install`, `revocation_applied` | account session; applies an observed revocation on this device; see "Connecting inference" below |
| `inference_connection_select` | `offer_id`, `provider_id`, `revision`, `config_digest`, `disclosure_version`, `confirmed: true` (all **required**, exactly as shown); `expected_current_version` (optional); `idempotency_key` (optional UUID) | `selected: true`, `connection_id`, `state_version`, `offer_id`, `revision`, `config_digest`, `disclosure_version`, `receipt_endpoint_offered`, `install_required: true`, `previous_witness_removed` | account session; installs nothing; see "Connecting inference" below |
| `inference_connection_install` | `connection_id`, `config_digest`, `confirmed: true` (all **required**) | `installed: true`, `connection_id`, `state_version`, `receipt_endpoint_installed` | account session; the separate explicit step that writes the witness on this device; see "Connecting inference" below |
| `inference_connection_disconnect` | `connection_id` (**required**) | `disconnected`, `connection_id`, `state_version` (or `null`), `local_witness_removed`, `server_disconnect` (`revoked` / `not-found` / `pending`), `server_refusal` (label or `null`) | removes the local witness first, with or without an account session; see "Connecting inference" below |

### `core_handover_ready`

A read-only socket probe reports `ready`, `streaming_replies`,
`temporary_chats`, `coding_sessions` and `sign_ins`. A send or new chat
holds the service from the start of preflight, including model selection
and balance checks. A browser sign-in holds it through completion or
cancellation. These fields contain no chat IDs or account details.

Only the embedded host can reserve shutdown on a confirmed quit. It passes
a fresh UUID as `reserve_quit` with its final probe. If Chat has no send,
temporary chat or sign-in in progress, the service refuses new starts with
`busy` and `core-stopping` while the host shuts down. Coding sessions alone
hold a handover but do not hold a confirmed quit. If the quit is cancelled,
the host sends `cancel_quit` with the same UUID. A stale cancellation cannot
clear a newer reservation. Reservations expire after 30 seconds. Neither
option changes a socket probe.

### `status`

```json
{
  "schema_version": "trace_commons.daemon.v1_1",
  "logged_in": false,
  "tenant_id": null,
  "consent_scopes": [],
  "consent_hold": null,
  "paused": false,
  "queue_depth": 0,
  "decisions_owed": 0,
  "unpurposed_traces": 0,
  "nudge": { "state": "none", "lead": null, "mark": "none", "mark_kinds": [] },
  "idle_sessions": { "count": 0, "tools": [], "threshold_days": 3 },
  "next_digest_at": null,
  "health": { "last_error_label": null, "since": null },
  "routing": { "state": "not_declared", "last_refresh_at": null },
  "grant_voids": [],
  "witness_capacity": { "waiting_sessions": 0, "next_retry_at": null, "privacy_check_sessions": 0, "checking_sessions": 0 },
  "arming_rewordings": [],
  "automatic_contribution_held": { "held_sessions": 0, "reasons": [], "projects": [] },
  "contribution_override": null,
  "contribution_mode": "notify_only",
  "contribution_mode_partial": false
}
```

`contribution_override`, `contribution_mode` and `contribution_mode_partial`
are additive; see "The
contribution override" below.

`grant_voids` is additive; see "Void notices" below. `witness_capacity`,
`arming_rewordings`, `automatic_contribution_held` and `decisions_owed` are
additive; see their sections below. `unpurposed_traces` is additive; see
"`status.unpurposed_traces`" below. `nudge` is additive; see "`status.nudge`"
below. `idle_sessions` is additive; see "`status.idle_sessions`" below.

`legacy_invite_migration` is additive: `{"offered": bool, "notice": null |
{"folders_kept": n, "automatic_grant_kept": bool}}`. See "Moving a legacy
invite identity" below.

`health.last_error_label` is the field a tray renders when something is
wrong. It is one of the labels in "Health precedence" below, or `null` when
healthy.

The banner's words -- a title, a sentence stating what is held and the data
consequence, and an action label where there is a real recovery step -- are
`health_copy::health_copy_for_label`, across the C ABI as `tc_health_copy_json`
(R6/R7, #1173). Pass `reachable: 0` instead of a label when the daemon
cannot be reached at all; that returns the separate core-down sentence
(`health_copy::core_down_copy`, approved 2026-10-06 -- no shell had
shown a contributor-facing sentence for a fully unreachable daemon before).
`reachable` is never derived from this call: it is the caller's own
liveness fact, from whatever probe or IPC failure told it the daemon is
down. A reachable daemon with `last_error_label: null` has nothing to show
and should not call this at all; passed anyway with an empty label it
answers `NULL`, not a banner. A non-empty label that is not UTF-8 gets the
on-hold banner, never `NULL`.

The C signature is `tc_health_copy_json(reachable, label,
max_queue_entries)`: pass `get_settings.max_queue_entries` so `queue-full`
says how many are waiting, or `0` when unknown and the sentence names no
number. The JSON is `{title, detail, action, action_kind, severity}`:

- `severity` is `actionable` (the contributor can act on it) or `waiting`
  (it clears on its own) -- Swift `HealthCopy.Severity`'s two banner kinds.
  It cannot be derived from `action`: an unsupported OpenCode export is
  actionable with no button.
- `action_kind` is a stable kind for the button, present exactly when
  `action` is: `reconnect` or `review_queue` (Swift's
  `reviewsQueue`). Switch on it, never on the button's words.
- `opencode-export-version-unsupported` is answered with the source settings'
  own version sentence (`source_copy`), not the generic banner.

The core-down detail (draft) says the queue is safe and that sessions from
while the daemon was down are picked up when it is running again: the queue
is persisted, and the daemon's first poll after it starts is a full pass over
every watched source.

Moved into the core from
`macos/Sources/TraceCommonsApp/HealthCopy.swift`, which has shipped this
table since before this export existed; Windows
(`windows/src/TraceCommons.Interop/HealthCopy.cs`) independently wrote the
same sentences by hand. Neither shell has been switched over to the export
yet -- that is follow-up work, not part of this change -- so the two Swift
and C# tables still carry their own copies for now.

`next_digest_at` depends on `digest_schedule` (see `set_settings`). Under
`interval` it is `null` until a first digest has fired, then that digest's
time plus `digest_interval_secs` -- unchanged from before `digest_schedule`
existed. Under `evening` it is always a timestamp, whether or not a digest
has ever fired, and it honours the last digest: when an evening target has
passed that no digest answered (the daemon slept through it, or it had
nothing to say), it is that target, at or before now -- already due, the
same reading `interval` gives when last-plus-interval is in the past.
Otherwise it is the next occurrence of the configured local hour.

#### `daily_budget` (retired)

Removed. The daemon has no daily upload limit, so nothing is counted
per day, nothing approved is ever held for one, and `status` no longer
carries the field. Every shell built while the limit existed decodes its
absence and hides the lines that showed it. A new client must not expect
it.

The daemon also stopped asking the server for an upload allowance
(`GET /v1/account/upload-allowance`, which now always answers
`{"allowance": null}`; see
[the operator contract](operator/client-upload-allowance.md)).

What still paces uploads: a local burst guard holds a daemon to at most 25
upload attempts in any sixty seconds, under ingest's default per-principal
submission rate. A pass that reaches it, like one the server turns away
with `429`, leaves the entry approved with `reason_label`
`rate-limited` and a `retry_after`, sets no health label, and stops the
pass. Server admission still applies its own weekly account budget, which
reports through `admission-limit-reached`.

#### `witness_capacity`

Additive. How many approved sessions are held because the privacy witness
answered `503 witness_saturated` (the pacing contract in
`trace_commons_protocol::witness_pacing`), and when the first of them is
tried again. Always present; `waiting_sessions` is `0` and `next_retry_at`
`null` when nothing is waiting.

| field | meaning |
| --- | --- |
| `waiting_sessions` | approved entries whose `reason_label` is `witness-saturated` |
| `next_retry_at` | the earliest `retry_after` among them (RFC 3339), or `null` |
| `privacy_check_sessions` | additive: approved entries still waiting on, or in, the privacy check -- a witness is configured and no certified review is pinned yet, whether queued for the witness worker, being checked, or waiting out a retry. `0` without a witness |
| `checking_sessions` | additive: witness calls running now (background and a person's own review) |

**The witness never blocks the upload pass.** Since this revision the
upload pass does not await the witness. An approved entry that still needs
a witness review is handed to the daemon's witness worker and the pass
moves on; the worker runs at most one background witness call at a time
(and a person's own review on a lane of its own), pins the certified review
on the entry, which stays `approved`, and a later upload pass sends exactly
those bytes. Watching, expiry, history and other uploads are never held up
by a witness call. A restart mid-call loses only the call: the entry is
still approved with no pin and is sent to the witness again; a result that
arrived is pinned before anything else happens and is never re-requested.

The worker marks its witness requests
`x-trace-witness-workload: background`; a review a contributor asked for
sends no header. On a saturation refusal the entry keeps its approval, is
labelled `witness-saturated`, and is not claimed again before the witness's
own `Retry-After` (bounded to an hour; an unreadable value is the contract's
30 seconds), doubling while the witness stays busy, capped at an hour, plus
up to half the witness's delay of per-session jitter. Every other entry
waiting for the worker is held until the same time without being sent, so a
busy witness is asked once, not once per session. There is no attempt
limit: a busy witness never costs a session.

A witness whose evidence could not be fetched (`witness_timeout`,
`witness_unreachable`, `witness_attestation_unavailable`,
`witness_collateral_unavailable`), or that answered it cannot serve right now
(`witness_unreachable` also covers any `5xx` other than saturation and
timeout, such as `503 witness_signing_unavailable`, and a gateway `404` with
nothing behind it), also keeps the approval: the entry stays
`approved` under that label and is retried on the transient-upload backoff,
and the worker takes no other session until that retry, since the next
would meet the same witness. Once that budget is spent the entry returns to
`pending` under the same label, held for a person; it is never `refused`
for it. Evidence that was fetched and did not verify is never retried: the
entry returns to `pending` under `witness-not-trusted` or
`witness-measurement-not-accepted`.

It is beside `health` because the daemon also
sets `witness-saturated` in the health slot, set and retracted from the
queue on every upload pass, but a higher-precedence label can mask it.
Render the condition from this object. The words are
`consent_copy::witness_capacity_notice_for_wire` (`tc_witness_capacity_notice`
across the ABI); a shell renders `next_retry_at` itself, in local time,
beside the notice's `next_check` label.

Counts and timestamps only. No entry id, hash, or path appears here.

Approved entries are not listed by `list_pending`, which returns `pending`
entries only, so this is the only place the condition is reported; there is
no per-entry equivalent.

#### `arming_rewordings`

Additive. K5 of the connect-and-forget design: armed folders whose arming
words claimed a model scrubs their sessions (the "will be scrubbed" arming
offer, or the grant's model-scrub wording), where the words in force for them
now claim only the fixed patterns. The folder stays armed; this notice is how
the contributor is told what its arming now means. Always present; `[]` when
there is nothing to show.

```json
[{ "id": 0, "reworded_at": "2026-09-27T01:00:00Z",
   "project_id": "3f2a...", "project_label": "api",
   "was": "model_scrubbed", "now": "patterns_only" }]
```

Each element is named the way `list_projects` names the project, never by its
key. A notice is recorded once per narrowing, in the policy file with the
claim it records, so it survives a restart; the watcher checks on every pass.
It stays until a shell calls `acknowledge_arming_rewordings` with its `id`
(audited as `arming-rewordings-acknowledged`, no "all") or the contributor
sets the project's mode, which answers it. A void takes it with it. The
rewording itself is audited as `arming-reworded` with the project label.

An "Auto contribute" contribution override (#1208) is armed by its own
words and gets the same notice when they narrow: an element with
`"kind": "contribution_override"`, `project_id` and `project_label` both
`null` (no folder; the copy words it as unplaced, with no "Ask me first"
button), audited as `arming-reworded` with no project label. The override
stays on. Setting or clearing the override, or its void, answers it.
Elements for folders carry no `kind`.

For claim narrowings, every shell's arming offer currently says "will be
scrubbed" whatever R1's disclosure is, so the words in force have not
changed. That notice fires when the arming offer becomes disclosure-dependent
(`arming_wording::project_arming_claim`), or when a folder's disclosure drops
to patterns-only. The words are
`consent_copy::arming_reworded_notice_for_wire` (`tc_arming_reworded_notice`);
its `ask_first_action` button is `set_project_mode` with the element's
`project_id` and `notify_only`.

The Automatic-default upgrade also uses this persisted notice channel.
An element with `scrub_check_defaulted: true` announces the new review holds;
its `was` and `now` claims are unchanged. The shared formatter selects the
upgrade wording, including the existing Ask me first action. An upgrade and
a claim-narrowing notice can coexist and are acknowledged by their own ids.

Every element also carries `redaction_witness` (bool): whether this device
sends every session through a redaction witness before it is sent. The
shared formatter uses it for the upgrade notice's `scope`: `true` selects
`SCRUB_CHECK_AUTOMATIC_HELP_WITNESS` ("Sent once the privacy check passes.
Anything that still looks personal, or was trimmed, waits for you."); any
other value, or none, keeps `SCRUB_CHECK_AUTOMATIC_HELP`. Pass the element
through whole; a shell never words it itself.

#### `automatic_contribution_held`

Additive. What the automatic-contribution gate held at the last **full**
watcher pass: sessions in armed folders it is holding instead of approving
(for example, R3 before this commons admits the account), the unmet
requirements' reason labels, and each folder, named as `list_projects` names
it. Always present; zero, `[]` and `[]` when nothing is held, which is always
the case while `automatic_gate::ENFORCED` is off.

| field | meaning |
| --- | --- |
| `held_sessions` | sessions held, as `TickReport::gate_blocked` counts them |
| `reasons` | `automatic_gate::REASON_*` labels; empty when nothing is held |
| `projects[]` | `project_id`, `project_label`, `held_sessions` per armed folder |

Set and cleared only by a full pass; a scoped pass sees only changed paths and
leaves it as it was. In memory only: a restarted daemon's first full pass
measures it again. The daemon also sets `automatic-contribution-held` in the
health slot from the same pass, but a higher label can mask it, so render the
condition from this object. It is never acknowledged: it releases on its own
on the first full pass that finds the gate met. The words are
`consent_copy::gate_held_notice_for_wire` (`tc_gate_held_notice`).

#### `decisions_owed`

Added in `trace_commons.daemon.v1_1` as an additive field (K6). The menu-bar
badge's exact count: `Pending` entries that need a decision from this person.
It is **not** `queue_depth`, and the two are expected to diverge -- the design
rule is "the menu-bar badge counts decisions owed, never queue depth or
credit," and "armed folders never move it."

`queue_depth` is `list_pending`'s length, unchanged for compatibility: every
`Pending` entry, whatever folder it is in. `decisions_owed` excludes a
`Pending` entry sitting in an armed (`auto_upload`) folder with Automatic
Scrub check, because that
entry is going to be sent unattended once it settles (see
`eligibility::ARMED_SETTLE_SECS`) or once the automatic-contribution gate
clears (`automatic_contribution_held` above) -- the design never asks about
either, so armed folders must not move the badge whether they are merely
unsettled or gate-held.

These entries count even inside an armed folder, because they do need a
person:

- every pending entry when Scrub check is **Manual**, including newly
  discovered entries with no hold label;
- an entry `held_for_review` -- revoked for a reason in
  `REASONS_NEEDING_A_PERSON` that no unattended re-approval can satisfy;
- an entry returned by undoing **Keep on this Mac**: undo restores a
  personal decision, never unattended approval;
- a session held back by the automatic grant or **arm from now**
  (`waits_for_a_person_at_send`): backlog waits for a person rather than
  being swept into the arming. A kept entry itself is not pending and does
  not count.

A `Pending` entry in an `ignore` folder does not count (setting `ignore`
refuses what was waiting, so one there is only a transient, and the
contributor has already said "never offer these"), unless it is
`held_for_review` or returned from Keep. Manual Scrub check does not override
Ignore. `notify_only` ("Ask") counts every `Pending` entry.

Computed fresh on every `status` (and therefore on `snapshot`, since
`subscribe` sends `status` inside it) from the queue, policy and Scrub check
setting, the
same way `witness_capacity` is: never a second stored counter that could
disagree with the rows it counts. `decisions_owed` and `queue_depth` are read
under the same queue lock, so one `status` never pairs two different queues.
The single function behind it, `queue::decisions_owed(queue, policy, scrub_check)`, is
written around one small predicate for exactly this reason: a later state
that must also count, or must not, extends that predicate rather than
growing a second badge-counting path elsewhere. Desktop shells consume this
field directly, never `queue_depth` or `list_pending` length. When connecting
to an older daemon that omits it, they show an unavailable count rather than
inventing a zero or reconstructing the daemon's policy locally.

#### `status.unpurposed_traces`

Added in `trace_commons.daemon.v1_1` as an additive field (nudge U1). The
same count `list_projects` carries at its top level -- previewed, `Pending`
entries in folders whose mode resolves to `notify_only` -- defined in
["`unpurposed_traces` (K7)"](#unpurposed_traces-k7). Both responses compute it
with the one function `queue::unpurposed_traces(queue, policy)`, so for any
queue `status.unpurposed_traces == list_projects.unpurposed_traces`. Folders
set to `ignore` (Never) and armed (`auto_upload`) folders contribute 0, even
for previewed entries.

It is read under the same policy and queue guards as `decisions_owed`, so one
`status` never pairs two different queues. Every entry it counts is also a
decision owed, so it is never larger than `decisions_owed`, and it never
changes that number: previewing an entry can raise this count but leaves the
badge where it was. It is not a badge number and a shell never draws it on
the menu-bar icon. A non-negative integer, always present on a daemon that
has it; a shell connected to an older daemon that omits it treats the count
as unknown (no suggestion row or card), never as 0.

A policy change can move this count without changing the queue: arming a
folder with entries waiting (`set_project_mode`), or the watcher arming a
newly discovered project under the automatic grant. Switching Scrub check
can also move it without changing an already-pending entry. When one does, the daemon
publishes `status_changed`, so a shell that refreshes status only on
`queue_changed` does not keep the old badge.

#### `status.idle_sessions`

Added in `trace_commons.daemon.v1_1` as an additive field (nudge U4). How
many waiting sessions nobody has written to for days, which tools they came
from, and how many days counts as idle:

```json
"idle_sessions": { "count": 3, "tools": ["Claude Code", "Codex"], "threshold_days": 3 }
```

An entry is counted when all of these hold: it is `Pending` (kept and
dismissed sessions are not); its folder's mode resolves to `notify_only` (Ask
me; Never and armed folders are not counted); it is not waiting because the
person undid a Keep (`returned-from-keep`); it is not held for review (a
`REASONS_NEEDING_A_PERSON` hold); and it has not been written to for at least
`threshold_days`. "Written to" is the session file's last modification time,
recorded on the queue entry when it is offered and replaced when the session
grows and is offered again, so a session written to again starts its clock
over. A re-offer that does not touch the file keeps it. For an entry queued
before the daemon recorded that time, the time it was queued stands in, which
can only make a session look less idle. A last write stamped after the
current time (the clock went backwards) is not idle. Unlike
`unpurposed_traces`, a preview is not required.

- `threshold_days` is `min(3, max(1, queue_ttl_days / 4))` (DRAFT, owner
  decision 26): 3 at the default `queue_ttl_days` of 14.
- `tools` is the display names of the tools the counted sessions came from,
  distinct and in alphabetical order, naming a session by the source it
  declares (`declared_source`) before the adapter that stored it. A source
  the daemon has no display name for (for example `trajectory`) is counted
  but not named, never shown as its raw id. Empty when `count` is 0. When
  any counted session's source has no display name, the daemon's words
  (`nudge.text`, the idle notification and the digest's idle sentence)
  name no tool at all, rather than credit the named tools with its
  sessions; `tools` still lists the names it has.
- **Absent, never `null`, while the kind is off**: when `queue_ttl_days` is
  below 4 there is no room to say anything before a session expires. A shell
  draws nothing for it then, and nothing when a daemon predating the field
  omits it.

It is a fact, not a suggestion, and reported "invited or not" like
`unpurposed_traces`: the gates (paused, consent hold, signed out, unhealthy,
suggestions off) close `status.nudge`'s lead but leave this count as it is.
Every entry it counts is also a decision owed, so it is never larger than
`decisions_owed` and never moves it, and it is never drawn as a badge number.
Counts and display names only: never an id, a path, a folder label, a title
or a session's own age.

`list_pending {filter: "idle_sessions"}` lists exactly the entries this
counts, computed by the same function (`queue::idle_candidates`) under the
same guards, so a card's Review shows the set its sentence named.

The count can grow with nothing but time passing. When a session crosses the
threshold, the next daemon tick (every `poll_interval_secs`) sees `status`
change and publishes `status_changed`; a shell reads the count with the rest
of `status`.

`mission_fit` (additive, present only while a mission catalogue is live): how
many of the counted sessions fit at least one matched contribution mission.
See ["Mission fit"](#mission-fit-list_pendingmission_fit-and-status).

`credit_estimate` (additive, present only while at least one counted session
has a local credit estimate): `{low, high, known, calibration}`, the band ends
summed over the `known` sessions that have one. See
["Local credit estimate"](#local-credit-estimate-list_pendingcredit_estimate-and-status).

#### `status.nudge`

Added in `trace_commons.daemon.v1_1` as an additive field (nudge S3). Which
in-app suggestion leads right now -- a card on Traces or History, a row in the
menu-bar panel -- if any. Labels, one count and one time; never a path, a
folder label, an id or a title.

```json
"nudge": { "state": "armed", "lead": "idle_sessions", "count": 2, "mark": "ready", "mark_kinds": ["idle_sessions"] }
"nudge": { "state": "armed", "lead": "review_backlog", "count": 6, "mark": "none", "mark_kinds": [] }
"nudge": { "state": "armed", "lead": "verdicts_landed", "count": 3, "accepted": 2, "held": 1, "final": 1, "credit_final": 2.5, "since": "2026-10-07T09:30:00Z", "mark": "news", "mark_kinds": ["verdicts_landed"] }
"nudge": { "state": "none", "lead": null, "mark": "none", "mark_kinds": [] }
"nudge": { "state": "none", "lead": null, "cooldown_until": "2026-10-14T12:00:00Z", "mark": "none", "mark_kinds": [] }
"nudge": { "state": "unknown", "lead": null, "mark": "unknown", "mark_kinds": [] }
```

- `state` is `armed`, `none` or `unknown`, always present. **A shell draws
  nothing for `none` or `unknown`**, and nothing when `nudge` is absent (a
  daemon predating it). `unknown` is never read as "nothing to suggest", and
  absent is never read as `none`.
- `lead` is always present: a kind label when `state` is `armed`, `null`
  otherwise. Today the kinds are, highest first, `idle_sessions` (U4),
  `review_backlog` (U1) and `verdicts_landed` (U2). A later revision may add
  kinds; a shell that meets a `lead` it does not know draws nothing.
- `count` is present only with a lead: for `idle_sessions` it is
  `status.idle_sessions.count`; for `review_backlog` it is
  `unpurposed_traces`; for `verdicts_landed` it is `accepted + held +
  final`. It is for the card's sentence, never a badge number, and it never
  moves `decisions_owed`.
- `mission_fit` (additive) is present only when `lead` is `idle_sessions` or
  `review_backlog` **and** a mission catalogue is live: how many of that
  kind's own subjects (the sessions `count` counts) fit at least one matched
  contribution mission. Read after the lead is chosen, never an input to it
  (OWNER DECISION V5). See
  ["Mission fit"](#mission-fit-list_pendingmission_fit-and-status).
- `credit_estimate` (additive) is present only when `lead` is `idle_sessions`
  or `review_backlog` **and** at least one of that kind's subjects has a local
  credit estimate: `{low, high, known, calibration}` over those subjects.
  Never an input to the lead. See
  ["Local credit estimate"](#local-credit-estimate-list_pendingcredit_estimate-and-status).
- `accepted`, `held`, `final` and `since` are present exactly when `lead` is
  `verdicts_landed`: how many submissions newly reached `accepted`, newly
  reached `quarantined` (held for privacy review; reported beside accepted
  ones, DRAFT, owner decision 2), and newly carry a final credit figure, and
  when the first of that news was found. No label and no submission id.
- `credit_final` is the credit that newly became final, summed, to one
  decimal (half away from zero). It is present only beside the fields above
  and only when it rounds to at least 0.1: absent, never 0. Credit becoming
  final with nothing to say is not news at all: finals whose credit rounds
  to zero add nothing to `count` and arm nothing on their own, and `final`
  is then 0, so `count` is always `accepted + held + final`. A submission
  whose own final credit is zero is never news and is not kept to be counted
  later, when another final's credit makes the sum worth reporting. It is
  never logged.
- `text` is present exactly when there is a lead: `{title, body, actions:
  [{id, label}], panel_row}`, the leading card's words and its menu-bar panel
  row, composed by the daemon from the same counts as the fields above (with
  the mission clause when some subjects fit a mission, and the estimate
  clause only when the estimate is `drawn`). A shell draws these and
  composes nothing. `body` is empty when the title says everything.
- `mark_text` is present exactly while `mark` is `news` or `ready`:
  `{accessibility, tooltip}`, the mark's accessibility sentence and its
  tooltip clause.
- `cooldown_until` is present only while an in-app "Not now" silences a kind
  that would otherwise lead and nothing else leads, and says when that
  lapses.

**When `idle_sessions` leads.** `status.idle_sessions.count` is at least 1,
every gate below is open, the arming offer is absent, and no "Not now" is in
force. It leads ahead of `review_backlog` and `verdicts_landed` (arming offer
> `idle_sessions` > `review_backlog` > `verdicts_landed`). It retires by fact,
when nothing is idle any more: every counted session was decided, kept,
dismissed, written to again, expired, or its folder was set to Never or armed.

**When `review_backlog` leads.** `idle_sessions` does not lead (nothing is
idle), `unpurposed_traces` is at least 5 (DRAFT, owner decision 10), every
gate below is open, the arming offer is absent, and no "Not now" is in force.

**When `verdicts_landed` leads.** Neither `idle_sessions` nor
`review_backlog` leads (nothing qualifies, or a "Not now" silences them), every gate below is open, the arming
offer is absent, the history poll is fresh, and verdict news is waiting
unacknowledged. The news is found by the daemon's own history poll
(`refresh_history`), which diffs the history cache against a high-water mark
only the daemon writes, per submission: newly `accepted`, newly
`quarantined`, newly carrying final credit. So a verdict the CLI's `history`
command or an upload already wrote into the shared cache is still news, once.
Withdrawn and revoked submissions are never counted, nor are submissions from
a folder that now resolves to Never (or any folder while a Never override is
in force); `rejected` is not news. That holds for news already waiting too:
every poll re-checks each waiting submission against the cache it read, and
one since withdrawn or revoked, in a folder now set to Never, or gone from
the cache leaves the news, with `status_changed`; when nothing is left the
news is gone and the news mark goes dark. The first poll after an upgrade, or
after `unenroll`, records the mark silently, so history that already existed
never reads as news. Unacknowledged news accumulates across polls. It has no
"Not now": it is information, not an ask.

**Stale history is `unknown`.** Once neither `idle_sessions` nor
`review_backlog` leads, `state`
is `unknown` (with no lead) when the last successful history poll is older
than twice `history_poll_secs` (DRAFT, spec section 3), when no poll has
succeeded yet, or when the last poll is stamped after the current time. A
failed poll serves the cache as it was, so a stale cache is never news, and
"no news" from it is not known either. `idle_sessions` and `review_backlog`
do not depend on history and still lead while history is stale.

**Gates, checked first.** `state` is `none`, with no lead and no count,
whenever any of these holds: `paused`; `consent_hold` is non-null; not
`logged_in` (no live enrollment); suggestions switched off
(`suggestions_enabled`, see `set_settings`). It is `unknown` while the daemon
is unhealthy -- `health.last_error_label` is set -- because its view may not
be current. **Decisions owed come first:**
while `arming_suggestion` would return an offer, `review_backlog` is hidden
(`none`), because "decide on these" beside "arm this folder" is two asks at
once. The arming offer hides `idle_sessions` too.

**"Not now" (`nudge_decline {kind}`).** Silences that kind for 7 days (DRAFT,
owner decision 10), capped at half of `queue_ttl_days`, so a declined
suggestion always comes back while the sessions it is about are still queued.
`idle_sessions` and `review_backlog` share one "Not now": both ask for
decisions on the same waiting sessions, so a decline of either silences both
(the later decline governs), and declining one never puts the other up in its
place. `verdicts_landed`, which is not an ask, can still lead behind it.
A "Not now" stamped after the current time (the clock went backwards) reads as
still in force: it can only suppress. A notification's own "Not now" never
calls this; it writes nothing.

**`nudge_opened {kind}`.** Sent only from the suggestion's own action (the
card's Review, the panel row's tap), never because a card or row was shown.
It records when. For `idle_sessions` and `review_backlog` it does not retire
the suggestion: each retires by fact, `idle_sessions` when nothing is idle and
`review_backlog` when the count falls below the threshold.
For `verdicts_landed` it acknowledges the news: the waiting news is cleared,
and only a verdict a later poll finds is news again.
`nudge_decline {kind: "verdicts_landed"}` is refused with `bad_params` /
`nudge-kind-not-declinable` and writes and publishes nothing.

Both requests refuse a missing or non-string `kind` with `bad_params` /
`nudge-kind-required`, a kind this daemon does not know with `bad_params` /
`nudge-kind-unrecognized`, and any non-null `subject` with `bad_params` /
`nudge-subject-unrecognized` (no kind takes one yet). A refusal writes and
publishes nothing. On success each persists its stamp in the daemon state
file before answering (`unavailable` / `state-write-failed` if it cannot, and
nothing is kept), then publishes `status_changed`.

**The switch.** `set_suggestions_enabled {on}` and `set_settings
{"suggestions_enabled": bool}` are the same setting by two routes; either
publishes `status_changed` when it changes. Default `true` (DRAFT, owner
decision 14), including for a settings file written before the key existed.
It governs the in-app cards, the panel row and the menu-bar mark (owner
decision, 2026-10-08).

**What it is computed from, and when.** The suggestion ledger, the verdict
news, the time of the last history poll, the switch, `queue_ttl_days` and
`history_poll_secs` are snapshotted before the policy and queue section of
`status`, each in its own short lock; `unpurposed_traces` and whether the
arming offer is present are read inside that section, under the same guards
as `decisions_owed`. Reading `status` never writes the ledger.

**Lifetime.** The ledger (kind labels and times only), the verdict high-water
mark (flags per submission id) and the verdict news (counts and times) live in
the daemon state file. `unenroll` clears all of them, and returns the mark to
unseeded so the next account's first poll records this Mac's cached history
silently; a next account inherits none of this one's stamps or news.
`suggestions_enabled` is a setting about this Mac and stays.

#### The menu-bar mark (`status.nudge.mark`)

Added in `trace_commons.daemon.v1_1` as two additive fields of `status.nudge`
(nudge A3): `mark` and `mark_kinds`, both always present on a daemon that
has them. `mark` is the menu-bar icon state the daemon computes; the shell
decides where it draws, and it never replaces or hides a higher state.

| `mark` | Means | Holds only while |
|---|---|---|
| `news` | Something new to look at, nothing to decide: a small solid dot past the mark, level with its top, while the badge's slot is empty (macOS and GTK; the Windows tray still draws a hollow ring in the badge's slot until it is ported), below paused | `decisions_owed` is 0, every gate below is open, the history poll is fresh, and verdict news is waiting unacknowledged and its newest verdict is less than 72 hours old (DRAFT, owner decision 19) |
| `ready` | Some of the decisions owed are idle sessions: a halo around the badge. The number is unchanged | `decisions_owed` is above 0, every gate below is open, `status.idle_sessions.count` is at least 1, `notify.idle_sessions` is on, and no in-app "Not now" for `idle_sessions` or `review_backlog` is in force |
| `none` | Nothing is lit | otherwise, or a gate below is closed |
| `unknown` | The daemon cannot say | the daemon is unhealthy (`health.last_error_label` set), or, with nothing owed, the history poll is stale (as for `state`) |

- **Never both.** `news` needs `decisions_owed == 0` and `ready` needs it
  above 0, so the two cannot hold together. When a decision becomes owed the
  badge takes the slot and `news` goes dark; when the badge clears, the news
  returns if it is still unacknowledged and inside its 72 hours.
- **Gates.** `mark` is `none` while `paused`, while `consent_hold` is
  non-null, while not `logged_in`, while `suggestions_enabled` is off, and
  while `menu_bar_mark_enabled` is off; it is `unknown` while the daemon is
  unhealthy. It is never `news` or `ready` under any of them. Turning
  `suggestions_enabled` off hides the mark without acknowledging anything:
  turned back on, unacknowledged news shows again. The arming offer governs
  the cards and the panel row, not the mark.
- **Which switch mutes what.** The news mark has its own switch,
  `menu_bar_mark_enabled`, a finer control under `suggestions_enabled`. `notify.verdicts_landed` governs verdict
  *notifications* only: turning it off leaves the news mark lit, so a person
  can keep the calm mark and silence notifications. The halo is the
  exception the spec names: muting `notify.idle_sessions` clears it as well.
- `mark_kinds` lists the kind labels that lit the mark, highest precedence
  first, for the accessibility clause and the panel: `["verdicts_landed"]`
  with `news`, `["idle_sessions"]` with `ready`, and `[]` with `none` or
  `unknown`. Later revisions add `weekly_recap` and `insights_tip` as mark
  kinds; a shell that meets a kind it does not know ignores that kind.

**What clears it, by fact.** The news mark clears when its own action
acknowledges it -- `nudge_opened {kind: "verdicts_landed"}`, sent from the
History card's See history, the panel row's tap, or a verdict notification's
See history or body click -- or when its newest verdict is 72 hours old. A
later verdict re-arms it. No other request clears it: opening the panel or
the window, reading `status`, a "Not now" for another kind, and switching a
notification kind off all leave it as it is. The halo clears when the idle
candidates are gone (each decided, kept, dismissed, written to again,
expired, or its folder set to Never or armed), or on a mute or a "Not now" as
above.

**No event of its own.** `mark` changes with `status_changed` like the rest
of `status.nudge`. When it changes with nothing but time passing -- the news
ages out, or a session crosses the idle threshold -- the next daemon tick
publishes `status_changed` for it, as for every time-driven change to
`status.nudge` (see the events table). A shell reads it with the rest of
`status`.

**Older daemons.** A daemon predating A3 sends no `mark`. A shell draws no
news mark and no halo for an absent `mark`, for `none` or for `unknown`: absent
news is no news, and the badge, attention, unavailable and paused states keep
their own fail-closed rules.

#### `routing`

Additive, and the protocol version is unchanged: `trace_commons.daemon.v1_1`
stays as it is. Every shell ignores keys it does not know. The Swift models
decode declared keys only, the GTK models carry no `deny_unknown_fields`, and
the Windows deserializer is left at its default, so an older shell against a
newer daemon behaves exactly as it did before, which is the rule this
document's "additive" status already states.

Whether the effective IronWire metadata overlay is enabled and whether it is
producing anything. Four ordinary states distinguish configuration from data;
`unknown` reports unavailable internal state without blaming a credential.

An explicit `ironwire: {"mode":"off"}` always disables this overlay. An
explicit Watch declaration keeps its exact port and token directory, including
while private-inference hosting starts or stops. With no explicit declaration,
a successfully persisted `private_inference: true` may derive metadata routing
from the proxy this daemon actually owns: its bound port and canonical home.
Discovery, an existing foreign instance, an unpersisted request, and a failed or
stopping proxy cannot supply that endpoint. Turning hosting off withdraws the
derived reader in the accepted settings transaction; cleanup need not finish
first. Terminal daemon cleanup also withdraws only the derived reader.

This derived declaration is not written to settings. `ironwire: null` removes
an explicit declaration, so automatic metadata can resume while owned hosting
is enabled; use explicit Off to refuse it. Derivation never grants body
collection: `ironwire_attested_bodies` still requires its separate opt-in and an
explicit Watch declaration. No agent configuration or tool endpoint is changed.
Unrelated settings writes retain a warm metadata reader when its effective
endpoint is unchanged. Derived refresh first reconciles owned lifecycle state, so
an already-observed proxy exit withdraws its reader before the next request.
This does not authenticate a later listener or cancel an already in-flight request.

| `state` | meaning |
| --- | --- |
| `not_declared` | no effective metadata declaration; the daemon holds no ledger and reads nothing |
| `awaiting_rows` | declared, and the daemon holds a ledger, but no row has arrived yet |
| `rows_seen` | declared, and the last refresh window had rows |
| `token_unreadable` | declared, and no ledger could be built: `control.token` could not be read |
| `unknown` | internal routing state is unavailable; no configuration or token diagnosis is implied |

Every routing snapshot includes `derived: true|false`, with these meanings:

- `true` identifies automatic metadata routing from this daemon's owned proxy.
- `false` identifies an explicit or absent declaration.

With `state: "unknown"`, false is a conservative default that provides no
evidence about metadata status; shells should present the effective status,
its origin, and the independent explicit declaration controls together. The
shared routing copy includes `derived_origin` for that explanation and
`state_unknown` for unavailable nonempty labels. `derived_origin` is descriptive
and cannot enable routing or body reading; older snapshots omit the explanation.

`token_unreadable` is what a declared proxy that is not running looks like,
and it is the one state a contributor has to act on. It was reported as
`not_declared` before it existed, which made a shell print "off" under a
switch the contributor could see was on. It is not `awaiting_rows` either:
that state says a reader exists and has seen nothing, and this one says no
reader exists. `last_refresh_at` is always `null` under it because nothing was
built, so nothing was ever checked.

`awaiting_rows` is **not an error** and a client must not render it as one.
A machine whose proxy was installed this morning reports it, and so does one
whose declaration changed a second ago: `set_settings` rebuilds the ledger in
place without a restart, and a rebuilt ledger starts cold by construction. Say
"nothing seen yet", not "broken".

The distinction `not_declared` carries cannot be recovered from row counts:
a daemon holding no ledger and a daemon holding a ledger that has read
nothing both have zero rows, and reporting them the same way tells a
contributor whose declaration never took that everything is fine.

`last_refresh_at` is when a refresh last **reached** the proxy and came back
readable (RFC 3339), or `null` when none ever has. It is not stamped on a
failed attempt, which is what makes it useful: rows say data exists, not that
the proxy answers now, and a proxy that died an hour ago still has rows. With
`awaiting_rows`, a non-null `last_refresh_at` means the proxy answered and
this window genuinely had nothing in it; a null one means nothing has
answered yet.

No port, token, or row content appears here.

### `preview`

```json
{
  "entry": { "...": "queue entry, see list_pending" },
  "would_send_bytes": 4160,
  "raw_session_bytes": 1615,
  "event_count": 3,
  "opening_prompt": "…",
  "redactions": { "aws_secret_key": 1 },
  "pii_labels_present": ["email"],
  "consent_scopes": ["debugging_evaluation"],
  "residual_risk": "pattern-based",
  "envelope_digest": "sha256:…",
  "input_fingerprint": "sha256:…",
  "enrolled": true,
  "subagent_count": 3,
  "subagents_dropped": 0
}
```

`subagent_count` and `subagents_dropped` also appear on every queue entry
(`list_pending`, the `snapshot` event), as do `eligibility` and
`eligibility_reason` -- see "Contribution eligibility" below -- and
`attestation` and `attestation_reason`, see "The attestation mark" below,
and `holds_certificate`, see "The certificate a queue entry holds" below.
`attestation` and `holds_certificate` are on EVERY entry; `eligibility` is
not. All are
additive; the schema version
stays `trace_commons.daemon.v1_1`, and a client that ignores them behaves
exactly as before.

A Claude Code conversation is not one file: each delegated subagent's turns
are written beside the session under `<session-uuid>/subagents/`, and one
conversation on a probed machine had 114 of them. The daemon offers the whole
conversation as a single entry, so `subagent_count` is how many delegated
transcripts that entry covers. A client should say so on the card -- what is
being consented to is the whole conversation, and its extent is part of the
description rather than decoration.

`subagents_dropped` is non-zero only when the conversation exceeded the
source's raw byte budget and the largest delegated transcripts were left out
to keep the envelope under its cap. A client **must** surface a non-zero
value: the difference between a trace the contributor knows was trimmed and
one that silently arrives partial is the whole point of showing it. The drop
is decided when the transcript is loaded, so the preview and the upload
describe the same bytes.

No ordinal is exposed -- there is no "1 of 3" -- because nothing in the
transcript format supplies one. Ordering delegated transcripts against each
other would be a claim this daemon cannot verify.

`opening_prompt` is redacted trace content -- see "The preview content boundary"
above for why this one field is allowed to be, and what that permission does
not extend to.

#### `title`

`title` is a short name for the session, for a row or a sheet header: the
first non-empty line of the redacted `opening_prompt`, cut at a word boundary
to 60 characters with an ellipsis when cut, and `null` when there is no task
description.

**K9**: `title` is no longer confined to a `preview` summary. It is also on
every queue entry (`list_pending`, the `snapshot` event), as the one
exception to the preview content boundary -- see
["The preview content boundary"](#the-preview-content-boundary). It is never
carried onto a receipt or a `list_history` row.
The watcher builds it once, synchronously, at the moment it queues the
session, from the same opening prompt and the same cut/truncate rule this
`preview` field uses -- but through the deterministic redaction pass alone
(secret-leak patterns, known and generic local paths, private emails, PEM
blocks), never a configured prose privacy filter. The watcher's poll loop is
synchronous and runs on every discovered session; it cannot pay for that
filter's network call there the way a `preview` build can. That deterministic
pass is the floor every `preview`'s own redaction starts from and an
unenrolled contributor's `preview.title` never goes past, so the queued
`title` is never LESS redacted than an equivalent `preview.title` -- an
enrolled contributor's `preview` may additionally scrub prose PII that only a
configured filter catches, which the queued `title` cannot. `preview.title`
itself is unchanged: same field, same rule, independently computed on that
path.

`title` on a queue entry is `null` on an entry queued before this existed --
it is not backfilled, exactly like `shape` (see below): the entry gets a
title the next time its session is loaded (it grows, or is re-offered) --
and whenever the task named no description. A client that wants the
preview's fully-filtered title regardless of either still schedules previews
(`preview_request`, `preview_visible`) and fills each row in as its
`preview_ready` arrives.

### A session's shape on every queue entry

Every entry `list_pending` and `snapshot` return also carries when its session
ran and how many prompts it had. These are metadata, not content: timestamps
and a count, never a word of what was said, so they are on every row.

| Field | Meaning |
|---|---|
| `started_at` | the earlier of the source's own session start and the earliest event timestamp; `null` when neither is known |
| `ended_at` | the latest event timestamp, or `null` |
| `duration_secs` | `ended_at - started_at` in whole seconds, or `null` when either end is unknown or they are out of order |
| `user_turns` | how many prompts the person typed: user messages in the parent transcript that name a task (the same test the preview's `opening_prompt` uses), so injected wrappers -- system reminders, command metadata, AGENTS.md and environment preambles -- and a delegated subagent's own prompts are not counted |

`user_turns` is deliberately not `preview_turns`' `turn_count`, which indexes
every event of the redacted envelope. `ended_at` spans the delegated work
too, since it is part of the session. An entry queued before these fields
existed has them all `null`; it is not backfilled, and gains a shape when its
session is next loaded (it grows, or is re-offered).

Every entry also carries `title` (K9) -- unlike the fields above, redacted
*content*, not metadata, so it is documented on its own: see
["`title`"](#title). It also carries `would_send_bytes` (K10), the pinned
preview's measured size, documented in
["Sizes in history, and the would-send size (K10)"](#sizes-in-history-and-the-would-send-size-k10).

`envelope_digest` identifies the redacted envelope this summary describes;
`input_fingerprint` identifies the configuration that produced it. Both are
hashes, never content. Issuing `preview` **pins the entry** to that envelope
and stores the envelope itself: an `approve` that follows is an approval of
exactly those bytes, and the upload sends them verbatim rather than
redacting a second time. The upload still refuses and re-offers the entry if
an envelope-determining input has moved since (`approval-inputs-changed`),
if the session file has changed, or if the stored bytes are gone
(`approved-envelope-unavailable`). An app can hold these two values to
confirm that the entry it later approves is the one it actually displayed.

Previewing the same entry twice re-pins it to the second preview, which is
the one the upload will send. Previewing an entry that is no longer
`pending` reports the summary but changes no pin: an entry already approved
stays bound to the artifact it was approved as.

`would_send_bytes` is the size of the **redacted envelope**, not the raw
session file -- the same envelope `submit` would actually send, computed by
running the real redaction pipeline. It is normally **larger** than
`raw_session_bytes`, not smaller. Intuition runs the other way, because
redaction removes content, but a redacted envelope also carries schema,
consent, and privacy metadata that the raw session file does not, and that
overhead usually outweighs whatever redaction shortened. Measured example: a
1615-byte raw session produced a 4160-byte envelope. Do not build a UI that
assumes `would_send_bytes < raw_session_bytes`; assert nothing about the
direction, only that `would_send_bytes` is the number that governs consent.

`reason_label` is present only when `would_send_bytes` is over the upload
limit (`MAX_TRACE_ENVELOPE_BYTES`, 256 MiB), and its value is then always
`envelope-too-large` -- the word `approve` refuses the entry under (see
`approve`'s `skipped[].reason_label`). The preview says it up front so a
contributor is not told only once they approve. It is a warning about the
envelope this build produced, not a state change: the entry stays `pending`
(no envelope that size is ever stored, so there is no pin), and the entry's
own `entry.reason_label` is untouched until `approve` moves it to
`refused`. Render it with the existing `envelope-too-large` copy
("too large to send"). Absent, not `null`, when the envelope fits.
Additive; a client that ignores it behaves exactly as before and learns at
`approve` instead.

```json
{ "would_send_bytes": 600000000, "reason_label": "envelope-too-large", "...": "…" }
```

`preview` requires an entry currently in the queue (`bad_params` /
`unknown-entry-id` otherwise) and a working privacy filter. A build that fails
is `unavailable` with one of the labels in "Preview build failures" below
(`preview-failed` when nothing more specific is known). Neither `redactions` nor `pii_labels_present`
in the response ever contains the actual matched text, only counts and
category labels.

`redactions_distinct` (R7, #1173) is distinct values removed per label,
beside the occurrence counts in `redactions`: a client renders "185 local
path (12 distinct)" rather than just the total. It was previously only on
the full summary (a certificate entry's `preview`, and `tc_preview_summary_json`
across the C ABI); it is now on the card shape too -- `preview` for every
other entry, `preview_request`'s cache hit, and the `preview_ready` event --
since the review screen needs it on a card exactly as much as on the full
sheet. A count only, like every other field here: no value removed is ever
named.

**`preview` does not require an enrollment.** It performs no network I/O and
needs neither the daemon's file lock nor its running loop, so an app can
show a contributor what would be sent *before* they decide to enroll -- which
is when the question matters most. Through `v1_1`'s first releases this
refused with `unavailable` / `not-logged-in` unless a `contributor.json`
existed, which forced app harnesses to fabricate an enrollment purely to
preview a local file; that requirement was incidental and is gone.

`enrolled` says which kind of preview you got:

- `true` is the ordinary case. It is built from the real enrolled identity through
  the configured privacy filter, and (as described above) **pinned**: the
  envelope is stored and a later `approve` covers exactly those bytes.
- `false` means this device has no enrollment. The envelope is built from the
  same placeholder identity the CLI's unenrolled `--dry-run` uses, with a
  preview submission id disjoint from any real one, and through the
  **deterministic-only** redactor: any configured external privacy filter is
  ignored, so pre-enrollment trace text is never sent anywhere to be
  classified. Nothing is pinned, and `envelope_digest` /
  `input_fingerprint` describe that placeholder build -- neither is bindable
  to a later approval, since enrolling changes the identity the envelope
  carries. Render such a preview as an illustration, and re-preview after
  enrolling before asking for an approval.

`would_send_bytes`, `redactions`, `pii_labels_present` and `opening_prompt`
are real in both cases; an unenrolled preview understates nothing about
redaction except what an external filter would additionally have removed.

### The scrub state and `second_look`

The Flow 2 design shows each pending session with its scrub state
("Scrubbed · 7 marks") and marks some "worth a second look": sessions the
scrubber was unsure about, which wait for a person. The daemon decides that
once, in `daemon::second_look::second_look_reasons`, and publishes the answer
in additive fields on every queue entry (`list_pending`, `snapshot`, the
`entry` inside a `preview` response) and on every preview summary
(`preview`, `preview_request`'s `ready` summary, the `preview_ready` event):

| Field | Presence | Meaning |
|---|---|---|
| `scrub` | always | `scrubbed` or `not-yet-scrubbed` (see below). A summary is always `scrubbed`: it describes its own build. |
| `marks` | **only when `scrubbed`** | how many values the scrubber took out: the sum of `redactions` over labels that removed something. A `residual_secret_at:*` survivor is not a mark. |
| `content_marks` | **only when `scrubbed`** | `marks` without the path family (`local_path`). |
| `unsure_spans` | **only when `scrubbed`** | how many spans `preview_unsure_spans` would report for that build's body. |
| `second_look` | always, possibly empty | fixed reasons, in this order: `nothing-matched`, `looks-unsure`, `trimmed-to-fit` |
| `second_look_lines` | always, possibly empty (R6/R7, #1173; approved 2026-10-06) | `second_look`'s reasons, in the same order, each already turned into the sentence a person reads for it (`preview_copy::second_look_line`) |

`second_look_lines` exists so a card or the review sheet can render the
explanation without separately asking `tc_second_look_line_text` for each
reason; it is the same table, inlined. It is exactly as long as
`second_look` and lines up with it index for index -- never reordered,
never deduplicated, and never shorter: a reason this build has no sentence
for gets a generic fallback line rather than being dropped. The sentences it
quotes (`preview_copy::second_look_line`) were approved 2026-10-06; a
client that renders it should expect the words, not the presence or
absence of the field, to still change.

The reasons:

- **`nothing-matched`**: `content_marks` is `0`. The scrubber took out no
  personal detail -- only file paths, or nothing at all. Path removals are
  deliberately left out of this test: nearly every real session carries
  absolute paths, so counting them would make the reason almost never fire,
  and a session whose only marks were paths has had nothing personal found
  in it.
  **Not published on a device with a redaction witness**, where every
  session goes through the witness before it is sent and the Scrub check
  does not hold for this reason (owner decision, 2026-11-05). The counts are
  published either way; `looks-unsure` and `trimmed-to-fit` are unchanged.
- **`looks-unsure`**: the unsure-span detector found at least one span (an
  email, phone number or key shape the scrubber did not mark), or could not
  index the body at all, which counts as unsure.
- **`trimmed-to-fit`**: `subagents_dropped > 0`; part of the conversation is
  not in what would be sent.

**Not yet scrubbed is not zero marks.** On a queue entry, `scrub` is
`scrubbed` only while the entry is pinned to an envelope **and** the counts
were taken from that exact envelope: they are stored beside its digest, and
only the pinning build (`preview_body`, `preview_turns`,
`preview_unsure_spans`, `approve`, a witnessed review) writes them. A card
(`preview`, `preview_request`) pins nothing and so records nothing, and an
unenrolled build is never pinned. When the pin is released, replaced or
revoked -- a re-enrollment, a privacy-filter change, an approval revoked and
re-offered, a stale pin released after three days -- the entry reads as
`not-yet-scrubbed` again, with nothing to clear by hand. Before then `marks`,
`content_marks` and `unsure_spans` are **absent** -- never `0`, never `null`
-- and `second_look` never contains `nothing-matched` or `looks-unsure`. A
shell must not render an unscrubbed session as "0 marks" or as clean; test
for the key. `trimmed-to-fit` can appear before any preview, because the
trim is decided at discovery.

**An empty `second_look` is an all-clear only when `scrub` is `scrubbed`.**
For a `not-yet-scrubbed` entry it means no reason is known yet. A caller that
would move a session on its own (the Scrub check's Automatic mode) must pin
and count it first.

Recording the counts publishes no event: the next `list_pending` or
`snapshot` carries them.

The Automatic Scrub check's hold (see `scrub_check` under `set_settings`)
counts the envelope it is about to send in exactly this way, and pins that
envelope with its counts when it holds the session, so a held entry reads
`scrubbed` with the reasons that held it.

Neither state is a colour: a shell renders the reason.

### Sessions with no messages: `no-user-messages`

A session in which the person typed nothing (`user_turns` is `0`) has
nothing to contribute. The watcher records it `refused` under
`no-user-messages` on sight, in an armed folder too, so it is never offered,
witnessed or uploaded and never waits on anyone. The upload and the witness
worker refuse the same way whoever approved it. Once per daemon start, a
waiting or unattended-approved entry queued before this is moved to the same
state. An entry with no recorded shape is unknown, not zero, and is not
skipped. Like `envelope-too-large`, this is a verdict on one set of bytes: a
session that later gains a message is offered again. Render it with
`queue_outcome_line` (`tc_queue_outcome_line`): "No messages to share."

Also once per daemon start, on a device with a redaction witness, an entry
held under `second-look-review-required` whose recorded scrub gives no
reason under the witness rule (it was held only because nothing matched) goes
back to `pending` without the label. A local preview pin is cleared so the
session goes through the witness; a witness pin is kept. Any other hold, or
one with no readable scrub record, stays held.

### Explicit witnessed review

The daemon exposes `witness_preview_request` through authenticated local IPC.
Clients must not offer it unless the daemon advertises that method. Existing `preview`, `preview_request`, card summaries, and background
refresh never invoke this builder. A configured witness still refuses ordinary
preview, rather than building a local substitute. `preview`, `preview_request`
(its `preview_ready` event) and `approve` (its `skipped[].reason_label`) report
that refusal as `witness-review-required`: the entry needs this explicit review
first. (Before this revision it reached them as `preview-failed`.)

A review that does not finish within the preview build deadline (seven
minutes, below) is abandoned and refused as `witness_timeout`. A witness that
does not answer within its own request bound, or answers
`504 witness_request_timed_out`, is also `witness_timeout`; one that cannot be
connected to, or answers that it cannot serve right now (a `5xx`), is
`witness_unreachable`. A `413 witness_request_too_large` is
`witness_payload_too_large`, and a `403 witness_inference_*` is
`admission_evidence_refused`. `witness_timeout` and `witness_unreachable` carry the `failed_unreachable`
sentence in `result.view`. Nothing is pinned and nothing falls back to local
redaction.

The handler enforces these conditions:

1. Require an authenticated local IPC caller, an enrolled device, a pending entry
   the caller already holds, and explicit confirmation to send this session to
   the configured remote witness before redaction. Read the separate body-export
   consent, `ironwire_attested_bodies`, from current daemon settings; a missing
   confirmation ends the request before work begins.
2. Snapshot the selected entry's source hash and current configuration, including
   consent and witness pins, then call `preview::build_witnessed_preview` with
   `WitnessPreviewOptions { raw_session_confirmed, expected_session_hash,
   include_inference_bodies, verdict, correction }`. A missing/stale device,
   changed source, unpinned witness, failed claim, or unverified certificate
   refuses without a local-redaction fallback.
3. Use an ordinary authenticated upload-claim request, separate from admission
   and credit. Its explicitly echoed grant must be fresh and no wider than the
   requested permissions; the witness certifies bytes that include the granted
   scopes and uses. The helper uploads no contribution and persists no token.
4. On completion, take the queue lock and recheck that the entry is still pending
   and its source/configuration/consent match the snapshot; persist via
   `approved_envelope::save_witnessed`, then pin `summary.envelope_digest` and save
   the queue. A failed save blocks approval, and the result never passes through
   the local-envelope `save` function.
5. `witness-sha256:` pins identify the full versioned record: exact wire bytes,
   certificate/signature, source hash, configuration fingerprint, and approval
   answers; read through `load_witnessed`, check its digest and `validate` against
   current context, then use `envelope()` for existing body/turn/summary rendering.
   Missing, corrupt, partial, unknown-version, and legacy local records are refused.
6. The witnessed artifact is immutable. Corrections/verdicts must be supplied
   before that explicit review, and approval must match those answers exactly.
   A changed answer requires another explicit review; neither ordinary `approve`
   nor background upload may re-witness on the contributor's behalf. Keep local
   envelope approval semantics unchanged.
7. Upload obtains fresh authorization. All certified scopes/uses must match; a
   compatible 401/403 re-mint may resend the **same bytes and certificate**, while
   a changed grant re-offers the entry for review. No restamping, second redaction,
   or new raw witness request occurs. Existing source/fingerprint/residual-secret
   checks remain enforced. Record cleanup uses the existing pin lifetime/sweep.

The record stores only redacted artifact content and hash-only bindings; attached
inference bodies, bearer claims, and plaintext correction inputs are excluded.
Exact envelope bytes are base64-encoded only inside the atomic local record;
ingest receives the original bytes. The envelope remains bounded by the existing
size limit; the record including encoding/certificate overhead is limited to twice
that size, under the existing aggregate approved-artifact storage ceiling.

**Background mode.** `witness_preview_request` also takes
`background: true`. The same checks that need no network (consent, the id,
an entry that is `pending` and not already pinned) are answered at once,
as above; otherwise the call returns immediately with
`{status: "in_progress", entry_id}` and the review runs on the witness
worker's interactive lane. Asking again for the same entry while it runs
answers `in_progress` again and starts nothing. A second entry while one
review runs is `busy` / `witness-review-in-progress`. When the review ends
the daemon publishes one `witness_review_ready` event:

| `status` | Also carries |
|---|---|
| `ready` | `summary`, as the synchronous call returns it; `queue_changed` follows |
| `busy` | `code`, `label` (`witness_saturated`), and the `view` the synchronous call carries |
| `failed` | `code`, `label`, and `view` -- the same refusal labels and sentence as the synchronous call |

Without the flag the call is synchronous exactly as before. Unenroll stops
a review in flight (`failed`, `witness-review-stale`). A daemon with no
runtime of its own (a one-shot command) answers synchronously even when the
flag is set.

This enables a local implementation seam, not a deployed capability claim.
Live acceptance still requires configured trusted witness deployment, usable
provider receipt retrieval, and an invited end-to-end artifact check.

### Scheduled previews

`preview` is synchronous: the connection is held for the whole
read-parse-redact-serialize pass. That is correct for a caller that wants
one preview and is willing to wait for it, and it is what the CLI and the C
ABI still use. It is wrong for a shell drawing a list, because the natural
implementation -- one request per card -- starts one full pipeline pass per
queued entry, and nothing bounded how many ran at once. See the "New in this
revision" note for what that measured out to on a real machine.

`preview_request` is the same preview, scheduled. The daemon runs at most
**two** at a time, deduplicates, serves repeats from a cache, builds
on-screen entries first, and refuses sessions too large to be worth parsing
for a card.

**`preview_request`** takes `{entry_id}`. It always returns immediately,
with an object whose `state` is one of:

| `state` | Also carries | Meaning |
|---|---|---|
| `queued` | — | accepted; a `preview_ready` event will follow |
| `running` | — | already building from an earlier request; a `preview_ready` event will follow |
| `ready` | `summary` | answered from cache; **no event follows**, because no work was done |
| `too_large` | `raw_session_bytes`, `limit_bytes` | refused by admission control; nothing was parsed |
| `failed` | `code`, `label` | the pipeline refused; same fixed labels `preview` uses |

`summary` also carries `scrub`, `marks`, `content_marks`, `unsure_spans`
and `second_look`, describing that build (see "The scrub state and
`second_look`" above). Beyond those, it carries exactly the fields
`preview` returns -- `would_send_bytes`, `reason_label` (only when over the
upload limit; see `preview`),
`raw_session_bytes`, `event_count`, `opening_prompt`, `redactions`,
`pii_labels_present`, `consent_scopes`, `residual_risk`, `envelope_digest`,
`input_fingerprint`, `enrolled` -- with one deliberate omission: it does
**not** carry `entry`. The summary is cached and a queue entry's state
changes underneath it, so embedding one would let a cached preview assert a
stale state. Clients already hold entries from `list_pending` and
`snapshot`.

Calling this repeatedly for the same entry is free and is the intended
usage: a cached result comes straight back, and an entry already queued or
building is not enqueued twice.

**`preview_visible`** takes `{entry_ids: [...]}` and replaces the daemon's
idea of what is on screen, wholesale. Send it after each scroll settles; it
takes one lock and moves no work. Visibility decides the **order** previews
are built in, never whether they are built: an entry that scrolls away keeps
its place in the queue. An unparseable id is `bad_params` /
`entry-ids-invalid`; an empty array is valid and means nothing is on screen.

**`preview_cancel`** takes `{entry_id}` and returns `{entry_id, dropped}`.
`dropped: false` means there was nothing to drop -- already finished, never
requested, already cancelled -- and is not an error, because a client that
cancels on every card leaving the list will hit it constantly.

> **What cancel cannot do.** A preview that has already started cannot be
> interrupted. The pipeline has no cancellation point in it, and its
> expensive stretch is a single parse the daemon does not get control back
> from. Cancelling a running entry costs exactly the CPU that job had left
> to spend; what it buys is that no `preview_ready` event is published and
> nothing is cached. The bound on that waste is two jobs, which is why the
> two-worker bound rather than cancellation is what protects the machine. Do
> not build a client on the assumption that cancelling is immediate.

`dismiss` cancels an entry's scheduled preview implicitly. `approve` does
not -- it needs the envelope it would be cancelling.

### `dismiss` is permanent

A queue entry is identified by the hash of its content, so a dismissal
recorded on the entry alone was a decision about a byte range: the moment
the contributor typed the next message into the same conversation it hashed
to something else, and the watcher offered it again as a brand-new
`pending` card. In a project set to `auto_upload` the re-offer arrived
already `approved`, so a declined conversation uploaded unattended.

`dismiss` therefore declines the **session**, addressed the way the daemon
addresses every session -- by its path. Once dismissed, the watcher skips
that session for good: no new `pending` card, no `approved` one, and no
re-read (the skip sits in front of the load, so a declined conversation
someone keeps working in costs nothing per poll); arming a project cannot
override it because `auto_upload` applies only to sessions without a ruling.

There is no un-dismiss. The record is the dismissed entry itself, which
lives in the queue file with reason `dismissed-by-contributor` and is never
compacted, so dismissals made by older daemons are honoured with no
migration. A `refused` entry carrying any *other* reason is the daemon's
verdict on some bytes rather than the contributor's on the conversation,
and does not suppress anything.

**Too large.** A session over the admission cap is refused rather than
previewed, and the refusal carries **no size estimate of any kind**:
`raw_session_bytes` is a `stat` of the file, `limit_bytes` is the cap, and
there is no `would_send_bytes` and no `summary`. A would-send number is a
claim about an envelope that was never built, and the preview card is a
consent surface. Render "too large to preview" and the raw size; do not
synthesize a would-send figure from the raw bytes. This is a *preview*
policy only -- it does not decide whether such a session can be contributed,
and `approve` still builds and pins one.

**Caching and staleness.** A result is cached against the session file's
path, size, and mtime, the entry's whole-group size, and a fingerprint of
the local configuration. Any of those changing rebuilds. The cache lives in
the daemon process and does not survive a daemon restart.

### `keep`: Keep on this Mac

Open decision #4 in #1118 asked whether the review sheet's "Keep on this Mac"
is a permanent dismissal or leaves the session pending. `keep` is the
reversible answer, built beside `dismiss`, which is unchanged.

A kept session, exactly:

- **Stays on this Mac, and is not sent.** The entry moves `pending` to
  `refused` with `reason_label: "kept-on-this-mac"`. An entry the watcher
  approved **unattended** can be kept too: the keep revokes that approval in
  the same step, so a keep pressed while the folder's rule re-approves the
  card does not lose the race. A person's own approval is `cancel`led first.
  Nothing uploads a
  `refused` entry, and `approve` -- by `entry_id`, `project_id` or `all` --
  acts only on `pending`, so an `approve` naming a kept entry sends nothing
  and answers `not-pending` until the keep is undone. Any preview pin goes with the keep; an
  undo previews afresh.
- **Is not owed.** It is out of `list_pending`, so out of the Ask-me list and
  out of `status.queue_depth` (the badge), and out of every group `approve`.
- **Stays kept across passes.** Like a dismissal it is a decision about the
  **conversation**, answered from the session's path: while it is kept the
  watcher skips that session -- no new `pending` card, no re-read -- however
  much it grows.
- **Is never sent unattended**, including after its folder is armed, plainly
  or from now: arming applies only to sessions without a ruling, and the path
  skip sits ahead of it.
- **Never expires.** Expiry applies to `pending` entries only, and nothing
  compacts `refused` (only `superseded` is compacted), so a kept session is
  not silently lost to the 14-day clock or to compaction.
- **Is undoable**, with `undo_keep`. The entry returns to `pending` with
  `reason_label: "returned-from-keep"`, dated now, so the expiry clock
  restarts from the undo rather than from when it was first offered. It then
  **waits for a person**: the watcher does not approve it on anyone's behalf,
  in an armed folder included. A person's `approve` -- single or group --
  sends it and clears the label; `keep` or `dismiss` rules on it again. If
  the session grew while it was kept, the next pass re-offers the grown
  content as a fresh `pending` entry that carries the same label, and waits
  in the same way.
- **Cannot clear a hold.** An entry held for a person when it was kept --
  a witness risk review, a token-distribution review, any reason that keeps
  a session out of unattended and group approval -- comes back from the undo
  with that same label, not `returned-from-keep`. The label is remembered on
  the entry while it is kept. Its preview pin is not: the undone entry is
  reviewed afresh.
- **Comes back only where it can be offered.** `undo_keep` is refused with
  `queue-full` when the queue is at its cap, like any new offer, and with
  `project-ignored` when the session's folder is now Never; either way the
  session stays kept, and the undo can be asked for again.

**Expiry after an undo, and of the backlog.** A `returned-from-keep` entry,
and a backlog entry an arming from now leaves waiting, are ordinary waiting
cards: they expire on the normal 14-day clock, which for the first starts at
the undo and for the second is the clock the card already had (an unattended
approval returned by an arming is re-dated to the arming). They are not
exempt, on purpose. The cap counts waiting cards, so exempting a whole disk's
history would fill the queue for good and stop new sessions being offered;
and a card the contributor has not decided in 14 days is the case expiry
exists for, in an Ask-me folder or not. An expired entry is not re-offered
while its file is unchanged, as for every expired card. A contributor who
wants a session kept past that uses `keep`, which never expires.

What it is not:

- **Not a dismissal.** `keep` never writes `dismissed-by-contributor`, and
  `undo_keep` refuses a dismissed entry with `not-kept`. There is still no
  un-dismiss.
- **Not a withdrawal.** It acts on sessions not yet sent. A session already
  uploaded is taken back with `withdraw`.
- **Not kept across logout.** Logout clears the queue, keeps included, as it
  clears dismissals.

`queue_outcome_counts` counts kept sessions under `kept-on-this-mac`.
`list_kept` returns them in the entry shape `list_pending` uses. `keep`
cancels any scheduled preview for the entry, as `dismiss` does. Neither
method writes an audit row, as `dismiss` does not: they are decisions about
one session, not autonomy changes.

### `plan_project_modes` and `set_project_modes`

A bulk or group mode change (Settings > Projects' Manage sheet), planned
and made by the daemon so no client decides when it asks first. The rules
(owner decisions 2026-11-04 on #1952):

- A bulk change sets `notify_only` (Ask) or `ignore` (Never), never
  `auto_upload`. Arming is a grant, made one project at a time through the
  arming confirmation. `bulk_modes` on every plan names the two, and a
  client's bulk menus offer those only.
- It asks first when it turns off Automatic on one or more projects
  (`turns_off_automatic`), or when a Never removes waiting traces
  (`pending`; always 0 for Ask).
- Projects already in the mode, or unable to take it, are skipped and not
  counted. An id the daemon does not know is skipped. Repeated ids count
  once. At most 10,000 ids.

`plan_project_modes` changes nothing:

```json
{
  "outcome": "confirm",
  "project_ids": ["proj_9f2c1ab30d4e5f60", "proj_0d4e5f609f2c1ab3"],
  "turns_off_automatic": 1,
  "pending": 3,
  "confirmation": {
    "title": "Set 2 projects to Never?",
    "body": "This turns off Automatic for 1 project. This removes 3 waiting traces. Traces already sent aren't affected.",
    "button": "Never",
    "keep": "Keep",
    "help": "Setting it back to Ask can offer the removed traces again.",
    "destructive": true
  },
  "bulk_modes": ["notify_only", "ignore"]
}
```

`outcome` is `nothing` (no project changes), `apply` (change straight
away), `confirm` (ask first, in `confirmation`'s words, rendered whole), or
`refused` (`auto_upload`). `help` is present only when a Never removes
waiting traces. A plan for no ids answers `nothing` with `bulk_modes`,
which is how a client learns the menus' modes.

`set_project_modes` plans again from the live policy and queue, then runs
one `set_project_mode` per project the plan reaches, in order, with that
method's audit records and purge. `auto_upload` is refused with
`bulk-automatic-refused` before anything is read. A change whose plan asks
first runs only when `agreed` carries the counts the person was shown and
neither live count is larger; otherwise it is refused with
`bulk-confirmation-stale` and nothing changes, and the client plans and
asks again. That closes the window between the confirmation and the
call; the plan and the per-project changes are not under one lock, so a
trace arriving during the change itself is removed as one project's Never
would remove it, and `purged` reports what was actually removed. The first
refusal stops the rest:

```json
{ "changed": ["proj_9f2c1ab30d4e5f60"], "total": 2, "purged": 1, "refused": "project-key-unrecognized" }
```

`refused` is present only when the change stopped part way; `changed` is
what did change, so a client keeps the others selected and can say "1 of 2
changed."

### `set_project_mode` and the ignore purge

Setting a project to `ignore` also clears whatever it has waiting. Two
kinds of entry move to `refused` with `reason_label = "project-ignored"`,
and the response counts them separately:

- `purged`: `pending` entries for that project -- the cards the contributor
  was shown as waiting.
- `retracted`: `approved` entries the daemon approved **unattended**, under
  the project's standing `auto_upload`. Nobody decided about those bytes, so
  excluding the project is the contributor's first decision about them.

A client comparing the result with the number of waiting cards it showed
MUST compare against `purged` only; `retracted` entries were never on screen
as waiting. Both fields are always present and may be `0`.

**Turning automatic off retracts too.** Setting a project to `notify_only`
moves the same unattended `approved` entries back to `pending`, with their
old approval's terms cleared, and counts them in `retracted`; `purged` is
`0`, since no waiting card is removed. They become ordinary waiting cards
for the contributor to decide, rather than refusals: turning automatic off
means "ask me", not "never offer this". Before this, only `ignore`
retracted, so turning automatic off left every session it had already
approved uploading.

An `approved` entry the **contributor** approved is deliberately untouched,
and so is an `uploading` entry. A contributor's approval is a decision
already made about specific bytes under specific consent scopes, and a
project-level preference set afterwards does not retract it -- so a project
with three waiting and one approved by hand loses three and still uploads
one. A client MUST say so rather than let a contributor discover it.

An unattended approval that was `uploading` at the moment of the change and
did not complete -- a rate limit, a fail-closed precondition, a restart --
returns to `approved`. It is not sent: the upload pass re-checks the
project's mode before sending any unattended approval, refuses it as
`"project-ignored"` if the project is now `ignore`, returns it to `pending`
if the project is now `notify_only`, and emits `queue_changed`. That arrives
on a later pass, not in this response. A project key the policy cannot
resolve falls back to `notify_only`, so a lookup miss now waits for the
contributor rather than sending.

`"project-ignored"` is not `"dismissed-by-contributor"`. A dismissal is
permanent and suppresses that conversation at its path forever; this is a
verdict on whatever was queued at the moment the mode changed, so setting
the project back to `notify_only` or `auto_upload` lets those sessions be
offered again -- including sessions that are finished and will never be
written to again. Leaving `ignore` drops that project's `"project-ignored"`
entries outright -- purged, retracted and refused-at-send alike -- which is
what lets the watcher re-offer them; `dismissed` and pipeline refusals in the
same project are untouched. The re-offer
arrives on a later poll, not in this response, and is still subject to the
queue cap.

A client MUST NOT present the purge as irreversible, and MUST NOT rely on
the entries reappearing within any particular time.

### Arming from now

**Switching a folder to Automatic includes its backlog by default** (owner
decision, 2026-10-19; from 2026-10-06 until then the default was from now).
`set_project_mode` with `mode: "auto_upload"` and no `include_backlog` (or
`null`) works out what to do from the folder's state:

- The folder **moves into** Automatic -- neither its own stored mode nor the
  mode a contribution override resolves it to is `auto_upload` -- so the
  backlog is included, as `include_backlog: true` does: no from-now record,
  and sessions already waiting are approved unattended once they settle.
- The folder is **already** Automatic, by its own mode or by an override, so
  the call is treated as a shell re-sending the setting. It keeps whatever
  hold the folder has: its own from-now record is kept as is (see "A re-arm
  keeps the hold" below), and a folder whose backlog an Automatic override
  or the Flow 1 grant holds is armed from now afresh. A folder armed with its
  backlog stays that way. Both modes count, so a re-send never releases a
  backlog that a clear of the override would otherwise send.

`include_backlog: false` arms **from now**: the folder is armed for **new**
sessions, and what is already on disk waits for the contributor, who sends
it by picking it in the past-session picker. That applies the Flow 1 grant's
rule ("it arms nothing already on disk", `grant_automatic` below) to the
folder:

- **A session already on disk when the folder was armed -- queued as
  `pending` or not yet seen -- is never approved unattended in it**, whichever
  project it reads as later. It stays `pending`, waiting for the contributor.
- A session that first appears **after** the arming is approved unattended,
  as in any armed folder, through the same settle window and gate.
- What is on disk is recorded **per source** by the next full watcher pass,
  before any session is visited, and only for an arming made before that pass
  listed the disk. Until a source is recorded for the arming, nothing from it
  is approved unattended in the folder, so a harness connected or re-rooted
  after the arming has its history recorded before it can send anything. A
  session created between the arming and that pass waits too: fail closed.
  A source whose listing cannot be read -- its root, or any directory under
  it, unreadable for a reason other than not existing -- reports a failed
  discovery rather than an empty one, so it stays unrecorded for that pass
  and holds everything. The automatic grant's recording follows the same
  rule.
- **Defence in depth for content at a new path.** The record is by path, so a
  conversation older than the arming that turns up in a new file -- a resume
  into a fresh file, a restore, a sync -- is also held when its first event,
  or its file's birth time, is earlier than the arming. Where the filesystem
  reports no birth time and the session no first-event time, the path record
  alone applies.
- **A re-arm keeps the hold.** `auto_upload` with `include_backlog` `false`
  or omitted over a folder already armed from now keeps the record of the
  first arming: the backlog still waits, and a session that arrived in
  between is still new.
- Arming from now over an arming **with** the backlog returns what that
  arming approved unattended and has not sent yet to `pending`, counted in
  `retracted`. It was on disk, so it is backlog. An `approved` entry a
  **person** approved is untouched, as for every mode change.
- The send path re-checks too: an unattended approval that comes back from
  `uploading` to `approved`, whose session must wait for a person -- on disk
  when its folder was armed from now, or on disk at the automatic grant in a
  folder the grant armed -- returns to `pending` rather than being sent.
- The arming writes the `armed-auto-upload` audit row with
  `detail: "from-now"`; an arming with the backlog writes it with no detail.
  Labels only, as every audit row. The result's `from_now` says which it was.
- `list_projects` reports `from_now: true` on an armed row armed from now and
  `from_now: false` on any other armed row; the key is absent on rows that
  are not armed, like `automatic_disclosure`.
- Setting the folder to ask-first or Never ends the from-now record, and
  `include_backlog: true` replaces it: the backlog is then approved
  unattended. Recorded paths no arming can still hold are pruned.

**Existing armings are left as they are.** Nothing is migrated when a default
changes: a folder armed from now keeps its record until its mode is set
again, and a folder armed with its backlog keeps sending what it did.

`include_backlog` is a boolean. Any other type is refused with
`include-backlog-invalid`, and `include_backlog: true` with a mode other than
`auto_upload` with `include-backlog-requires-auto-upload`: a backlog means
nothing for ask-first or Never, and ignoring it would let a shell believe it
had set a rule it had not. Both are `bad_params`, and a refusal records and
changes nothing. The CLI's `daemon project --mode auto` sends no
`include_backlog`, so the default above applies; `--from-now` sends `false`
and `--include-backlog` sends `true`. The two flags are refused together, and
each outside `--mode auto`.

#### The past-session picker

"Past sessions, by folder" needs no new consent. It lists `pending` entries
grouped by `project_id` -- `list_pending` with a `project_id` returns one
folder's -- and each session the contributor ticks is an ordinary per-entry
`approve`, which is a person's decision and goes through the approval hold
like any other. A folder armed from now leaves exactly those entries waiting,
so the picker and the rule compose: the rule covers what comes next, the
picker what is already there. Unticked sessions stay `pending`; "Keep on this
Mac" (`keep`) takes one out of the list without deciding it for good.

The first run's picker (#1030's Rules step) needs more than the queue holds:
on a first run nothing has been offered yet, and a session the watcher never
visited is not in the queue at all. It uses `list_past_sessions` and
`include_past_sessions`, below, which walk the declared sources themselves.

### `list_past_sessions`

```json
{ "method": "list_past_sessions", "params": { "project_id": "proj_..." } }
```

```json
{
  "sessions": [
    {
      "session_id": "sess_0123456789abcdef0123456789abcdef",
      "entry_id": "5f0c...-uuid",
      "state": "pending",
      "selectable": true,
      "started_at": "2026-10-01T09:12:00Z",
      "duration_secs": 1840,
      "title": "Fix the flaky upload test",
      "size_bytes": 482113,
      "source": "claude-code"
    },
    {
      "session_id": "sess_fedcba9876543210fedcba9876543210",
      "entry_id": null,
      "state": "not_queued",
      "selectable": true,
      "started_at": "2026-09-14T16:40:00Z",
      "duration_secs": null,
      "title": null,
      "size_bytes": 90211,
      "source": "codex"
    }
  ],
  "total": 2,
  "not_listed": 0,
  "project_mode": "notify_only"
}
```

One folder's past sessions, newest first, whatever the queue knows of them.
The listing walks every declared source's discovery itself rather than the
watcher's cwd cache, so it is complete before the first discovery pass has
run (a Rules step shown seconds after Folders started the daemon) and it
includes sessions no pass has ever visited. It never loads a session: a row
the queue has not offered is described by its date and size alone. No
session is loaded before the person chooses; the walk reads only what each
adapter's discovery already reads (a file's head for its cwd, a staged
trajectory's declaration).

`project_id` is required. A missing or non-string one is `bad_params` /
`project_id-invalid`; an id that resolves to no project the daemon knows --
the usual known set plus every project a declared source lists now -- is
`bad_params` / `project-id-unrecognized`. An unknown folder is refused, never
answered with an empty list. `project_mode` is the folder's rule in force
(`notify_only`, `auto_upload` or `ignore`), the same value as the folder's
`list_projects` `mode`: under the include-existing grant a folder the grant
will arm reads `auto_upload` (since 2026-10-29).

Each row's `state`:

| `state` | `selectable` | Meaning |
|---|---|---|
| `pending` | true | queued and waiting on a person |
| `approved` | false | already approved |
| `expired` | true | aged out of the queue without a decision; including it revives it |
| `not_queued` | true | on disk, never offered |
| `never` | false | the folder's rule is Never; every row it would list is `never` |
| `still_active` | false | still being written: modified within `quiescence_secs` |
| `held_for_review` | false | queued, but held for a person's review of that one session, or held when it aged out; an include always skips it `held-for-review` |
| `ineligible` | false | queued and recorded as one a group `approve` leaves out, for an evidence-admitted contributor (`contributable_in_a_group`); an include skips it `session-ineligible` |

A queued row (`pending`, `approved`, `expired`) carries its queue entry's
`entry_id`, `started_at`, `duration_secs`, `title`, `size_bytes` and `source`
(the declared source where the entry has one). A `not_queued` row carries
`entry_id: null`, `title: null`, `duration_secs: null`, the discovery's
`started_at` (else the file's modification time) and the file's
`size_bytes`: nothing is read before the person chooses. `title` is `null`
on a queued entry that has none, as on `list_pending`.

Kept and dismissed sessions are not listed. Outside a Never folder, neither
is a session whose latest offer was decided some other way (uploading,
uploaded, refused, failed): the picker is for sessions still open to a
choice. A Never folder lists those too, as `never`. `sessions` holds the
folder's newest 500 rows, so "Include every past session" of what is listed
is one include that fits the per-call limit; `total` is the number of rows
returned and `not_listed` how many older sessions the folder has beyond
them (0 when none). A shell says how many with the core's
`rules.not_listed` line.

**No path crosses the socket.** `session_id` is `sess_` and the first 32 hex
characters of sha256 over the session path's bytes: one-way, and
deterministic, so the id a listing gave is the id `include_past_sessions`
re-derives from its own walk. No row carries a path, a cwd or a project
path; the folder is named only by `project_id`.

### `include_past_sessions`

```json
{
  "method": "include_past_sessions",
  "params": {
    "project_id": "proj_...",
    "session_ids": ["sess_0123456789abcdef0123456789abcdef"]
  }
}
```

```json
{
  "approved": 1,
  "skipped": [
    { "session_id": "sess_fedcba9876543210fedcba9876543210", "label": "session-still-active" }
  ],
  "approved_entry_ids": ["5f0c...-uuid"],
  "hold_until": "2026-10-06T12:00:10Z"
}
```

The picker's Continue: approve exactly the sessions named, as a person's
approval. Each one is pinned to a preview and held for the undo window
exactly as a click on a card is (`approve` and this method share one
implementation), and it is recorded as the person's own, so a later change
of the folder's rule -- back to Ask, or to Never -- does not take it back.
"Include every past session in {folder}" is a selection of every id the
listing returned (at most 500, see `not_listed`), never `include_backlog`.

`approved_entry_ids` and `hold_until` are `approve`'s: the queue entries
approved, and when their undo window ends, `null` when nothing was approved
or the hold is off. The window runs from when the approval lands, under the
lock that approves, not from when the call began, so a slow include does
not use it up; Undo is `cancel` on those ids.

Sessions a person included do not count against the watcher's queue cap
(`max_queue_entries`), so an include never stops the watcher offering new
sessions. Their own total is bounded instead: at most 500 included sessions
may be live (pending, approved or uploading) at once.

Dispatched on the async entry point only, as `approve` is; the synchronous
entry point refuses it `unavailable` / `past-sessions-requires-async`.

**The whole call is validated before anything changes.** Each of these
refuses every session and records nothing:

| Code / label | When |
|---|---|
| `bad_params` / `project_id-invalid` | `project_id` missing or not a string |
| `bad_params` / `session_ids-invalid` | `session_ids` missing, not an array, holding a non-string, or empty once duplicates are dropped |
| `bad_params` / `too-many-sessions` | more than 500 ids, duplicates counted, checked before any id is read |
| `bad_params` / `project-id-unrecognized` | the project resolves as for `list_past_sessions` and does not |
| `bad_params` / `contribution-override-never` | the global Never contribution override is on, as `approve` refuses it |
| `bad_params` / `consent-scopes-not-chosen` | the enrollment's scopes were never chosen, as `approve` refuses it; nothing is revived, queued or recorded |
| `bad_params` / `project-mode-never` | the folder's rule is Never |
| `bad_params` / `session-id-unrecognized` | any one id is not one of this folder's sessions in the daemon's own walk -- another folder's id, a path, an empty string, a made-up id |
| `bad_params` / `included-sessions-limit` | the live included sessions plus every id asked for would pass 500 |
| `unavailable` / `audit-write-failed` | the `past-sessions-included` audit row could not be written |

Duplicate ids are counted once, in the order first named. A session the
walk can no longer find is `session-id-unrecognized`, not a skip: the call
names what the person saw, and a vanished session refuses the selection.

**The audit row comes first.** Once the call validates, a
`past-sessions-included` row is appended to the audit log (`list_audit`)
before anything is revived, queued or approved: `project_label` is the
folder's derived label (from the key the daemon holds, never the caller's
string) and `detail` the number of sessions chosen. No session id, path or
title is in it. It records the person's request, so it is written even when
every session is then skipped. A log that refuses the write refuses the
call, under the same rollback-cannot-record guarantee as `bulk-approved`.

**One refusal comes after the audit row.** If the queue cannot be saved once
the approvals are made, the call is `unavailable` / `queue-write-failed`:
every approval it made is cancelled again (back to `pending`, its pin
dropped, as `cancel` leaves an entry), so nothing it named is sent. The
`past-sessions-included` row stands, as `bulk-approved`'s does after a
failed save. Sessions it revived from `expired` or queued for the first time
are left `pending`, waiting for a person, and a retry with the same ids
approves them.

**Per session**, every distinct id is counted in `approved` or listed in
`skipped` exactly once, with a fixed label:

| `label` | Meaning |
|---|---|
| `session-dismissed` | the session was dismissed; it is never revived |
| `session-kept` | the session is kept on this Mac; `undo_keep` first |
| `session-still-active` | still being written (judged at the walk, and again at the read from a fresh walk); never queued half-written |
| `held-for-review` | its offer is held for a person's review, or was when it aged out, as a group `approve` leaves it |
| `session-ineligible` | for an evidence-admitted contributor, one a group `approve` leaves out (`contributable_in_a_group`), whether queued already or found so when read |
| `session-duplicate` | its bytes are the same as a session already chosen in this call, so it is the same queue entry, answered once |
| `not-pending` | already decided (approved, uploading, uploaded) by the time the include reached it |
| `session-project-changed` | read now, the session resolves to another folder than the one named |
| `project-mode-never` | the folder (or the global override) turned Never after the validation: checked again at the revive, at the insert and under the lock that approves |
| `session-unreadable` | the session file could not be read or parsed |
| `session-file-vanished` | the session file was gone by the read |
| `envelope-too-large` | over the size limit, at the read or at the pin |
| `queue-full` | the queue refused the offer outright |
| `not-enrolled`, and `approve`'s other per-entry labels | the approval itself was refused, as `approve` reports it |

An `expired` session is revived to `pending` (its `discovered_at` set to
now, as `undo_keep` dates a return) and approved; one whose session changed
since it aged out (another size or modification time) is read again and
offered fresh instead, so what is approved is what is on disk. A revive is
the person's choice and stands even when the approval then does not land --
watching only answers `not-enrolled` -- so the session waits again as an
ordinary offer, and counts as a decision owed. A `not_queued` session is
read and queued now, then approved; an explicit selection lands past the
queue's entry cap, because it is a person's choice rather than the watcher's
offer, but never past the quiescence check. A session queued by a discovery
pass that ran between the listing and the include is approved through that
offer if it still waits.

A session read here for a folder armed from now, with content older than
that arming, is recorded on the arming as the watcher records it, so if the
approval does not land the offer it leaves still waits for a person.

### The contribution override

The menu-bar Contribution mode pill (R13, #1202; requested on #1173) offers
three global overrides: **Ask** (`notify_only`), **Auto contribute**
(`auto_upload`) and **Never** (`ignore`). `set_contribution_override` sets
one; `clear_contribution_override` clears it.

**Per-folder modes are never written.** The override is one value in the
policy file beside the folders' own entries, and the mode in force is read
over the folder's own mode. Clearing it drops that value, so every folder is
back on exactly the mode it had. `set_project_mode` still works while an
override is in force: it sets the folder's own mode (`list_projects`
`folder_mode`), and the override still decides `mode` until it clears. Its
reply then carries `overridden_by`: the override's mode when the override
still decides that folder (for example a folder set to Ask under Auto
contribute, whose new sessions are still approved unattended), and `null`
when the folder now resolves to what was set -- always so with no override,
and always so for Never, which every override leaves alone. A shell shows
the change as saved but not yet in effect when `overridden_by` is present.

What each override does, with the stricter rule winning:

| Override | Folder set to Automatic | Folder set to Ask, or never ruled on | Folder set to Never | Unresolved bucket |
|---|---|---|---|---|
| `ignore` | Never | Never | Never | Never |
| `notify_only` | Ask | Ask | **Never** | Ask (or Never if set) |
| `auto_upload` | Automatic, under its own holds | **Automatic from now** | **Never** | Ask (or Never if set) |

- **Never** queues and sends nothing from any folder (#1208). Nothing
  waiting is refused: entries already `pending` stay `pending` (they leave
  `decisions_owed` while it is in force), and an unattended approval not yet
  sent goes back to `pending` rather than being refused, so clearing the
  override restores both. An entry the **contributor** approved is held,
  not sent: it stays `approved`, with its pin and hold, and the send path
  skips it (re-checked when it claims each entry, so a Never set mid-pass
  stops the next one); clearing the override releases it to send as it
  was. `approve` is refused while Never is in force (`bad_params` /
  `contribution-override-never`), before anything is approved or audited.
  An upload already in flight when Never is set is not recalled. Sessions
  finished while it is in force are not queued; once it clears, the next
  pass offers them under each folder's own mode -- an Automatic folder
  sends them unattended.
- **Ask** leaves nothing to go unattended. Every unattended approval not
  yet sent in a folder that no longer resolves to Automatic goes back to
  `pending` (counted in `returned`), and the send path returns any that
  comes back from `uploading`. A folder set to Never stays Never.
- **Auto contribute** is the consent-sensitive one, and is held to the
  arming paths' rules:
  - **It arms nothing already on disk.** For every folder not already armed
    by its own mode it is an arming from now (see "Arming from now"): what is
    on disk when it begins, queued or not, is recorded per source by the next
    full pass and waits for a person; until a source is recorded, nothing
    from it goes. Only a session that first appears after it is approved
    unattended. A folder already armed keeps its own holds (an arming from
    now, the automatic grant's) and nothing more.
  - **A folder set to Never stays Never.** A global override does not reach
    into a folder the contributor excluded.
  - Every other gate still applies: the Scrub check (Manual holds
    everything), review holds, the settle window, and the
    automatic-contribution gate.
  - It is refused without `confirm: true` (`bad_params` /
    `confirm-required`; a non-boolean `confirm` is `confirm-invalid`). A
    shell sends it only from the confirmation the core words
    (`tc_contribution_override_confirm_json`), which carries the arming
    disclosure.
  - **It is a grant** (owner decision on #1208), held to everything a
    per-folder arming is. Without grant terms in force (no config, or one
    that cannot be read) it is refused, `unavailable` /
    `arming-terms-unavailable`, before anything is recorded -- the label
    `set_project_mode` uses. It records the terms in force and the claim its
    words made. On every pass the grant sweep compares those terms with the
    terms in force, as it does a folder's (see `auto-upload-voided`): a
    widening **clears the override**, so every folder is back on its own
    mode and none resolves to Automatic because of it, and the pill shows the
    folders' roll-up again. What it approved unattended and has not sent, in
    folders that then ask first, goes back to `pending`. The void is told
    like any other: a `grant_voids` element of kind `contribution_override`,
    the audit row `contribution-override-voided`, and `status_changed`
    (`queue_changed` too if entries went back). Folders armed by their own
    mode void exactly as before, with their own notices. An override saved
    with no recorded terms (only a pre-release build could write one) is
    voided with the reason `terms-unrecorded` rather than baselined. A K5
    rewording reaches it too (see `arming_rewordings`). It still creates no
    `automatic_grant` and no per-folder `armed-auto-upload` row. Folders it
    arms report the `patterns_only` disclosure.
- Re-sending the override in force changes nothing (`changed: false`): no
  audit row, and an Auto contribute override keeps the hold it had.
- Clearing an Auto contribute override returns what it approved unattended
  and has not sent, in folders that then ask first, to `pending`.

**Audit.** Label-only, never a folder: `contribution-override-set` with
`detail` the mode, `contribution-override-cleared` with `detail` the mode
that was in force, and `contribution-override-voided` with `detail` the
comma-separated reason labels of `auto-upload-voided` (or
`terms-unrecorded`). For `auto_upload` the row is written **before** the
override takes effect, and an audit failure refuses the call
(`unavailable` / `audit-write-failed`). A stopping override and a clear are
never refused for want of an audit row, and record after. The "same mode
again" check and the row are made under the one policy lock that applies
the change, so two identical concurrent sets write one row.

**Writes and events.** A policy file that cannot be written rolls the
override back (`unavailable` / `policy-write-failed`) and nothing changes. On
every change `status_changed` is published, and `queue_changed` too when
entries were returned to `pending`. A queue file that cannot be written after
that keeps the in-memory truth, publishes both events exactly as success
does, and answers `unavailable` / `queue-write-failed`.

**Status.** `status.contribution_override` is `null`, or `{mode, since}`
while one is in force. `status.contribution_mode` is the pill's roll-up, so
no shell computes it: the override's mode while one is in force; otherwise
the one mode every folder shares (`notify_only`, `auto_upload`, `ignore`), or
`mixed`. "Every folder" is every configured folder and every folder with a
session in the queue, by its own mode, excluding the unresolved bucket, which
can never be armed. With no folders it is `notify_only`, the default.
`status.contribution_mode_partial` (#1208) is `true` when the roll-up is
`auto_upload` but some of those folders do not upload: one set to Never, or
the unresolved bucket (whose sessions ask first). It is `false` for every
other roll-up. A shell shows the copy's `auto_partial` line under the
label exactly when it is `true`.

**Copy.** `tc_contribution_mode_copy_json` is the pill (title, `Mixed`, the
three choices with their sub-list lines, the override line, `clear`, and
`auto_partial`). `clear` describes the Mixed row, whose choice clears an
override in force; it is a sub-line, not a button label. A shell's list
checks what the pill shows: the override's own mode while one is in force,
otherwise the roll-up (the Mixed row only for `mixed`), and nothing while the
status is unread or the daemon is down. `tc_contribution_override_confirm_json(mode, config_dir)` is each
confirmation; for `auto_upload` it carries `arming`, the Flow 1 grant
screens' disclosure table for the configuration in `config_dir`. For
`mode` `"clear"` it returns the confirmation a shell shows before
`clear_contribution_override` when the override in force is Ask or Never
and any folder's own setting is Automatic, or the folder list or a folder's
own setting is unknown (under an Automatic override clearing resumes nothing,
so it is not confirmed): its `mode` is
`"clear"` (never a `ProjectMode`, never sent to `set_contribution_override`)
and it carries no `arming`. Every sentence was approved 2026-10-06
(`project_copy.rs`).

### `preview_body`

The redacted body `preview` describes: the envelope's redacted events,
pretty-printed JSON, exactly the bytes the upload will send. This is what a
"Search" tab searches and what an "Exactly what would be sent" tab renders.

Request:

```json
{ "entry_id": "…", "offset": 0, "limit": 131072, "body_digest": "sha256:…" }
```

Response:

```json
{
  "entry_id": "…",
  "total_bytes": 432118,
  "offset": 0,
  "chunk": "[\n  {\n    \"event_type\": \"user_message\", …",
  "next_offset": 131072,
  "body_digest": "sha256:…",
  "envelope_digest": "sha256:…",
  "enrolled": true,
  "max_chunk_bytes": 131072
}
```

**It is paged, and you must page it.** A redacted envelope can approach the
1.5 MB envelope ceiling while a socket line is capped at `max_line_bytes`
(1 MiB), so the method promises no single frame. Read from `offset: 0`, append
each `chunk`, and follow `next_offset` until it is `null`; `total_bytes` gives
the whole length, and receiving less than `[0, total_bytes)` means the trace
remains incomplete.

**Continuation pages must be anchored.** Every response carries
`body_digest`, a SHA-256 over the complete body. Send it back on every
request with `offset > 0`. Omitting it is `bad_params` /
`body-digest-required`; sending one that does not match the body the daemon
resolved is `unavailable` / `preview-body-changed`, and the correct
response to that is to restart from `offset: 0`, not to splice. This is not
ceremony: a rebuilt envelope is a different artifact (event ids are minted
per build, and an LLM-backed privacy filter does not reproduce its own
spans), so two pages of two builds concatenated would be a transcript that
never existed.

`offset` is a byte offset into a UTF-8 string and is only ever a value the
daemon handed you: pages break on character boundaries, so `next_offset` is
not always `offset + limit`. An `offset` that is out of range or not on a
character boundary is `bad_params` / `offset-invalid`. `limit` above
`max_chunk_bytes` is capped rather than refused; `limit: 0` is
`bad_params` / `limit-invalid`.

**Search happens in the client.** The daemon ships the body and does not
match against it. A daemon-side search would have to reproduce whatever the
client means by a match -- case folding, word boundaries, how a hit that
spans two events is presented -- and would still have to ship surrounding
text for the client to render, leaving the client holding the body anyway
plus a second matcher to keep in step. One body, one text, one search: what
the contributor searched is the text in front of them.

The property that outranks both of those decisions: **never report a trace
clean that you could not actually read.** A "0 matches" is only honest after
`[0, total_bytes)` has been received and searched. If any page errors, if
`preview-body-changed` interrupts you, or if you stopped early, say so --
"could not read the whole trace" -- and do not render an all-clear.

Where the body comes from, and why it is stable:

- An entry already previewed (and so pinned) has its envelope stored on
  disk, and that is what is read -- byte-identical across pages, across
  calls, and identical to the C ABI's `tc_preview_body` for the same entry.
- An entry with no stored envelope runs the redaction pipeline, exactly as
  `preview` does, and is pinned by the same rules (an unenrolled build is
  never pinned, and `enrolled: false` says so). A first call may therefore
  take as long as `preview`.
- An entry that is pinned but whose stored bytes are missing or unusable is
  refused with `unavailable` / `approved-envelope-unavailable`. It is not
  rebuilt: a rebuild is not the artifact the contributor approved, and
  presenting it as "what would be sent" would be false.

`envelope_digest` is the same value `preview` reports, so an app can confirm
the body it is showing belongs to the summary it displayed.

### `preview_turns`

Where the turns begin inside the body `preview_body` returns, so a client
can draw separators that identify `user` and `turn 1`, plus a `144 more turns` footer over a
transcript it is rendering verbatim.

**This adds nothing to the body and changes nothing about it.** It is an
overlay: `preview_body`'s bytes are still the whole artifact, still
pretty-printed JSON, still exactly what the upload sends, and every offset
here indexes that same string. The daemon does **not** re-render the events
as chat turns, and a client must not either. A prose re-render drops every
field that has no prose form -- `structured_payload`, `token_counts`,
`latency_ms`, `cost_usd`, `failure_modes` -- and would therefore show a
contributor *less* than what would be sent, under a tab titled "exactly what
would be sent". Flat monospace with separators drawn at these offsets is the
design, and this method is what makes it possible without a second
rendering path.

Request:

```json
{ "entry_id": "…", "body_digest": "sha256:…" }
```

Response:

```json
{
  "entry_id": "…",
  "body_digest": "sha256:…",
  "envelope_digest": "sha256:…",
  "turn_count": 3,
  "turns": [
    { "index": 0, "role": "user_message", "byte_offset": 2, "byte_len": 412 },
    { "index": 1, "role": "assistant_message", "byte_offset": 416, "byte_len": 690 },
    { "index": 2, "role": "tool_call", "tool_name": "bash", "byte_offset": 1108, "byte_len": 1244 }
  ]
}
```

`index` is 0-based and dense, so it indexes the array directly; a client
showing "turn 1" for the first separator renders `index + 1`. `role` is the
`event_type` wire name of the event that opens the turn -- the same string
that appears in the bytes at `byte_offset`, so there are not two
vocabularies to reconcile. `tool_name` is present only when the opening
event names a tool. `byte_offset` and `byte_len` are a half-open range of
**UTF-8 byte** offsets into the body, on character and element boundaries.

**Grouping: a tool call and its result are one turn.** A `tool_call`
followed immediately by the `tool_result` carrying the same `tool_call_id`
is indexed as a single turn spanning both events, so the separator reads
`tool: bash, turn 3` once rather than putting a boundary between a
command and its output. The pairing must be explicit and adjacent:
an unmatched call, a result whose call is missing, a pair reordered by the
source, and a pair with no `tool_call_id` to correlate on are all one turn
per event. Guessing a pair would mean labelling a span that covers two
unrelated events, which is the one error this index must not make.

**`body_digest` is required, on every call.** This is the anchoring rule
`preview_body`'s continuation pages use, applied from the first request,
because an index is a set of offsets into one specific string: against any
other string it is not stale, it is wrong, and wrong invisibly -- a
separator drawn over the wrong text still looks like a transcript. Omitting
it is `bad_params` / `body-digest-required`; a non-string is `bad_params` /
`body-digest-invalid`; a digest that does not match the body the daemon
resolved is `unavailable` / `preview-body-changed`. The correct response to
that last one is the same as for a page: re-read the body from `offset: 0`
and index the body you actually hold.

Where the body comes from, when an unpinned entry is built and pinned, and
which failures are refused rather than rebuilt are all exactly as described
for `preview_body` -- the two methods resolve the same envelope through the
same path, so the index and the body can never come from two different
builds. An entry that resolves but whose body cannot be indexed is
`unavailable` / `preview-turn-index-failed`: fail-closed, because an index
that is not certainly exact is worse than none.

The result is not paged, and does not need to be: a turn serializes to well
under 100 bytes while one pretty-printed event costs upwards of 170, and an
envelope is capped at 1.5 MB, so the index stays a fraction of the 1 MiB
line cap even for an envelope at the ceiling. It is never truncated -- a
truncated index is a transcript with turns silently missing from the end --
so `turn_count` always equals `turns.length`. A client that wants a
`144 more turns` footer computes it from `turn_count` and what it chose to
render, not from anything the daemon left out.

#### `leaves_this_mac`

`preview_turns` also returns the review sheet's "Leaves this Mac" line, so no
shell writes its own claim about what the envelope carries:

```json
"leaves_this_mac": {
  "fields": ["conversation", "tool", "tool-version", "timing", "outcome",
             "uses", "redaction-summary", "session-id", "trace-ids",
             "contributor-id", "tenant", "revocation-handle",
             "folder-fingerprint", "replay", "scores", "format-version"],
  "would_send_bytes": 19456,
  "turn_count": 12,
  "folder_named_in_conversation": false,
  "folder_named_in_metadata": false,
  "line": "19 KB · 12 turns · tool, tool version, timing, outcome, …. The metadata never carries the path or the folder name."
}
```

`fields` is derived by **walking every key of the serialized envelope** that
would be sent (`consent_copy::leaves_this_mac_fields`) and naming it, so it
is complete by construction. The set is closed and listed in this order:
`conversation`, `tool`, `tool-version`, `model`, `timing`,
`usage-and-cost` (per-event token counts and cost), `routing` (routing
rows), `outcome`, `correction`, `uses`, `redaction-summary`
(`privacy.redaction_counts` and the rest of the privacy block),
`session-id` (`conversation_id`, the tool's own session id, and
`source_session`), `trace-ids`, `contributor-id`, `tenant`
(`contributor.tenant_scope_ref`), `credit-account`, `revocation-handle`,
`folder-fingerprint` (`cwd_hash`), `replay`, `scores`, `format-version`, and
`other`. A label appears only when the envelope carries a non-null key for
it. A key this build has no name for is reported as `other` -- over-described,
never dropped -- and a test fails the build on any such key. Labels, never
values.

`would_send_bytes` is the envelope's size, `preview`'s figure; `turn_count`
equals the method's own. `line` is the finished sentence (approved
2026-10-06), absent only if the envelope could not be measured.

**What the line promises about the folder is only what is true.** Only
absolute paths are scrubbed out of the conversation, so a relative path
(`../myproj/src/main.rs`) or a sentence can still name the folder. The daemon
looks for the folder's own names (the basenames of the project root, the
unfolded path and the session's working directory) as standalone,
case-insensitive words, separately in the conversation (`events`) and in
everything else, and reports both as booleans:

- the line always says "The metadata never carries the path or the folder
  name." -- unless `folder_named_in_metadata` is true, when it says "The
  folder's name appears in what would be sent." instead;
- when `folder_named_in_conversation` is true it adds "The conversation
  itself names the folder."

The list does **not** say "project label", which the design's mock does: the
envelope has carried no project name, in the clear or hashed, since #207.

### `preview_unsure_spans`

Where the redacted body holds something that looks like personal data the
scrubber did not mark, so the review sheet can put "looks like an email. Not
matched. Your call." under that line. **Offsets and labels, never the
text**: the shell already holds the body from `preview_body` and renders the
span from it.

Request:

```json
{ "entry_id": "…", "body_digest": "sha256:…" }
```

Response:

```json
{
  "entry_id": "…",
  "body_digest": "sha256:…",
  "envelope_digest": "sha256:…",
  "span_count": 1,
  "spans": [
    { "label": "looks-like-email", "byte_offset": 1408, "byte_len": 11 }
  ],
  "spans_truncated": false
}
```

`label` is one of `looks-like-email` (an address, or a bracket-obfuscated one
such as `name [at] example [dot] com`), `looks-like-phone` (international
`+44 20 7946 0958`, or North American `(415) 555-0100` / `415-555-0100`) and
`looks-like-key` (a well-known credential prefix such as `sk-`, `ghp_`,
`AKIA`). The set is closed. `byte_offset` and `byte_len` are a half-open
range of **UTF-8 byte** offsets into the body, on character boundaries,
sorted and never overlapping.

**Conservative.** Only the contents of JSON strings are scanned, and a span
never crosses a JSON escape (`\n`, `\"`, `é`), so an offset can never
point into the middle of one. A redaction placeholder
(`<PRIVATE_EMAIL_1>`, `[REDACTED]`) never matches, so an email the scrubber
took yields no hint. A bare run of digits is never a phone. A hint is a
pointer for a person, not a second scrubber: nothing is redacted and nothing
waits because of one.

**`body_digest` is required, on every call,** on exactly `preview_turns`'
rule: omitted is `bad_params` / `body-digest-required`, a non-string is
`bad_params` / `body-digest-invalid`, and one that does not match the body
the daemon resolved is `unavailable` / `preview-body-changed` -- re-read the
body from `offset: 0` and ask again. The body is resolved through the same
path as `preview_body` and `preview_turns`, with the same refusals
(`unknown-entry-id`, `approved-envelope-unavailable`).

**Fail-closed.** A body the detector cannot index exactly, or any span that
does not re-verify against the bytes it points at, refuses the whole
response with `unavailable` / `preview-unsure-index-failed`. `spans` holds at
most 2000 entries; `span_count` is always the total, and `spans_truncated`
is `true` when the list was cut. A shell must not present a cut list as the
whole one.

`preview_unsure_spans` is answered on the async dispatcher only; the
synchronous entry point refuses it with `preview-unsure-spans-requires-async`.

The C ABI's `tc_preview_unsure_spans_json(handle, entry_id, body_digest,
err)` returns the same object, from the same function, under the same
anchoring and refusals, and like `tc_preview_turns_json` refuses an attached
handle with `preview-requires-embedded`.

### `list_projects`

```json
{
  "projects": [
    {
      "project_id": "proj_9f2c1ab30d4e5f60",
      "project_label": "my-proj",
      "mode": "notify_only",
      "folder_mode": "notify_only",
      "added_at": null,
      "configured": false,
      "is_unresolved_bucket": false,
      "session_count": 22,
      "last_session_at": "2026-09-12T11:18:00Z",
      "pending_count": 7,
      "contributable_count": 3,
      "tools": [
        { "source": "antigravity", "session_count": 2, "answers_at": "Google" },
        { "source": "claude-code", "session_count": 20, "answers_at": "Anthropic" }
      ]
    }
  ]
}
```

`session_count` is how many sessions the watcher has observed in this
project that were still on this machine at the last full pass, whatever their
queue state: a session whose file is deleted stops being counted once a full
pass in which every source listed cleanly has seen it gone. `last_session_at`
is the latest of those sessions' file modification times -- when it was last
written, not when it started -- or `null` when none has been observed. Both
come from the daemon's per-session record of each session's project, recorded
when the watcher resolves it, so answering reads and canonicalizes nothing. A tool's own totals are in `tc_discover_sources` (`session_count`,
`most_recent`).

#### `tools` (K11)

Which tool (or tools) this project's sessions came from, each with its own
`session_count` within this project -- the design's first-run screen says
"Repos found in Claude Code sessions"; this is what lets a later screen say
the same thing about any project, for any tool, once more than one has
contributed to it.

Each row names a `source`: an adapter name (`claude-code`, `codex`,
`gemini-cli`, `cline`, `opencode`) for a session the daemon watched directly,
or the declared source a trajectory file names for one that was staged
(`trajectory`'s own imports carry their vendor's name, e.g. `antigravity` for
an imported Antigravity conversation -- see "Antigravity" under `harness_list`
below). This is the same preference a queue entry's own display already
applies: what a session declares about itself over the adapter that happens
to store it, so an imported conversation is never attributed to `trajectory`.

For a staged import the `source` is **self-declared**: it is the
`meta.source` field of a file anyone can drop into the staging directory,
checked for shape (`validate_source_name`) but not verified. A staged
trajectory that claims `claude-code` is counted here as Claude Code and
reads `answers_at: "Anthropic"`. The effect is local display only; nothing
decides routing, consent or upload on this field.

`answers_at` is the same fixed vendor word `tc_discover_sources` and
`harness_list` read `answers_at` from, so a project's tool breakdown cannot
name a vendor differently than either surface does for the same tool.
`null` for a tool this build has no fixed default for (Cline, OpenCode) or
does not recognise.

Always an array, empty rather than absent when nothing is known yet -- a
client tests its length rather than testing for the key, the way `tools`
being empty and `session_count` being `0` already agree with each other.
Rows are ordered by `source`, alphabetically, not by count.

**This can undercount `session_count`.** The per-tool breakdown is read from
the same per-session record `session_count` already comes from, but the tool
a session came from was not recorded before this field existed, and a cache
entry whose file has not changed since is never rewritten just to backfill
it. A project can therefore show `"session_count": 22` with its `tools[]`
entries summing to fewer than 22 on a daemon upgraded from an older state
file, until those sessions' files change again. Never read `tools[]` as a
second, more detailed `session_count` -- read `session_count` for the total
and `tools[]` for what it can say about the sessions it has re-seen since.

`pending_count` is how many `Pending` entries this project holds.
`contributable_count` is how many of those a group-level `approve` would act
on -- what a shell needs to draw "send the 3 of 7 that can be sent" without
enumerating rows and classifying them itself.

**`contributable_count` is ABSENT when eligibility does not apply**, on the
same rule as an entry's `eligibility` field: an invited contributor has no
"3 of 7" to be told about, and `pending_count` alone is their answer. Test
for the key; it is never null.

Both numbers, never one. "Submit all (7)" quietly becoming "Submit all (3)"
is worse than either: the contributor sees a smaller number with no
explanation and cannot tell whether four sessions vanished or were never
counted. A control that counts the sendable ones needs the total beside it,
and `pending_count - contributable_count` is what
`tc_contribution_withheld_line` turns into the sentence that closes the gap.

**Absent, never zero.** A client that read a zero where the question does not
apply would draw "Submit all (0)" and offer nothing to an invited contributor
whose sessions are all perfectly sendable. When the key is missing, count the
button off `pending_count` and render no withheld line.

**`contributable_count: 0` means the group's submit control is not offered.**
A header offering "Submit all" where nothing is eligible is a press with no
visible consequence -- the row-level rule ("shown, not offered") one level up.
The group still renders, with its rows and their sentences; only the control
goes. Decide it through `tc_contribution_group_control(pending,
contributable)`, passing **any negative value** for an absent
`contributable_count`, so the absent-versus-zero distinction is made once
rather than in three shells.

It is a count and not a promise. Entries can move between this call and the
approve, and the expensive checks still run at submit -- see "Contribution
eligibility" below.

Every project the daemon knows about, in two kinds:

- **configured** (`configured: true`, `added_at` set) means the contributor has
  ruled on it with `set_project_mode`.
- **discovered** (`configured: false`, `added_at: null`) means the daemon has
  seen a session for it and nobody has ruled on it. `mode` is the effective
  mode, which for an unruled project is the `notify_only` default.

A session becomes "seen" only once it has queued, which waits for it to go
quiet (30 minutes by default) across two passes, so a daemon started seconds
ago lists none of the repos the person already works in. A caller that needs
them now -- the macOS first run's Customize, which shows a rule per repo on
the Tools step -- sends `include_found: true`: the daemon then also walks the
declared sources as `list_past_sessions` does and adds a discovered row for
every repo with a session on disk, its `session_count`, `last_session_at`
and `tools` counted from that walk. The walk reads file listings and
modification times, never a session's contents, and costs one pass over the
roots, so the flag is for a screen that asks once, not a poll. Without it
(the default) the listing is the configured and queued projects alone.
`set_project_mode` accepts the `project_id` of such a row: an id it cannot
place from policy and the queue is looked up in the same walk before it is
refused with `project-id-unrecognized`.

`mode` is the mode **in force**, which a contribution override can change;
`folder_mode` is the folder's own mode, the one `set_project_mode` set and
clearing the override returns it to. They differ only while an override is
in force. See "The contribution override" below.

Under the include-existing grant both report what the daemon will apply
(since 2026-10-29): a folder the grant will arm on its next pass -- one set
to `notify_only` before the grant, or one with no rule yet (a discovered or
found row) -- reads `auto_upload` in `mode` and `folder_mode`, though no
`auto_upload` rule is stored for it yet. Its sessions are approved
unattended, so `notify_only` would misstate it, and a shell that only sends
a pick differing from `mode` could not offer Ask on it. Picking
`notify_only` there makes the folder an exception to the grant. A folder set
to `ignore`, one set to `notify_only` after the grant, and the unknown bucket
read as their own mode. With no grant, or a grant without
`include_existing`, nothing changes. `status.contribution_mode` rolls up the
same value, so it reads `auto_upload`, not `mixed`, when every folder will
upload. Such a row, configured, discovered or found, also carries
`automatic_disclosure` (`patterns_only` until its sessions earn more) and
`from_now: false`, as an armed row does; so does a discovered or found row an
"Auto contribute" override arms. No field is added; a client reads `mode` as
before.

An armed row also carries `from_now`: `true` when it was armed from now
(`include_backlog: false`), so its backlog waits for the contributor, and
`false` when it was armed with its backlog -- the default since 2026-10-19,
`include_backlog: true`, or before 2026-10-06. A row armed only by an "Auto contribute" override reports
`from_now: true` too, since the override holds its backlog the same way.
Absent on rows that are not armed. See
"Arming from now" above.

#### `is_unresolved_bucket`

True for exactly one row: the bucket holding sessions whose working directory
had no usable final segment. `Policy` prevents those sessions from being armed
for automatic upload, independently of any client, so a shell showing the row
with a permanent note is **reporting** enforcement. `Ignore` still applies and
can silence the bucket.

The flag is sent rather than left for clients to derive, because the daemon is
the only side that knows it for free. Deriving it means re-implementing the
`project_id_for` hash to compare ids, which is a copy of the rule per client
with nothing keeping the copies in step.

**Clients MUST NOT recognise this row by `project_label`.** The raw label is a
slug no contributor should read, so every shell replaces it with its own
wording; a client keyed on the displayed string loses the row's explanation
the moment that wording improves, and does it silently.

Discovered rows are reported because the onboarding "which of these should
never be uploaded" screen has to list precisely the projects nobody has
decided about yet. A project becomes configured only by being ruled on, so a
configured-only list contains decisions already made, so it can never
contain the repository the contributor is being asked to exclude. Nothing
new crosses the socket: a discovered row carries the same two
daemon-derived fields (`project_id`, `project_label`) that the queue entry
for that project already carries.

`mode` is always the mode in force, not the stored value: the
`unknown-project` bucket reports `notify_only` even if a hand-edited policy
file says `auto_upload`, because the daemon refuses to act on that.

#### `offerable_modes`

The modes `set_project_mode` accepts for this row, in display order. The
unknown-project bucket (`is_unresolved_bucket`) carries
`["notify_only", "ignore"]`, since it can never be armed. Every other row
carries `["notify_only", "auto_upload", "ignore"]`, under the
include-existing grant too (see `grant_automatic` below): there a folder set
to `notify_only` is an exception to the grant, as one set to `ignore` is.
Until 2026-10-29 a row under that grant carried only
`["auto_upload", "ignore"]` and `set_project_mode` refused `notify_only` with
`automatic-sharing-requires-ignore`; both are gone.

#### `collision` (#1952 review)

Present only on a row whose `project_label` carries the four-hex-digit
suffix the daemon adds when two known projects' folded basenames are the
same, and absent (never null) on every other row:

```json
"collision": { "group": "api", "base_label": "Api", "suffix": "57b3" }
```

`group` is the folded basename the collision test compared: every row in
one group has the same value, and it says no more than the label already
does. `base_label` is the label without its suffix, spelled from the
unfolded path; `suffix` is the four hex digits, from `sha256(key)`. A
client groups rows by `group` and never by parsing `project_label`: a
folder whose own name is `notes (beef)` has no `collision` and is not
grouped. The unresolved bucket never carries one.

#### `unpurposed_traces` (K7)

A top-level count beside `projects[]`, for the design's suggestion: "27 scrubbed
sessions are sitting on this Mac under folders set to Ask. None has been
decided." It is the number of queue entries that are, all three:

- **`Pending`** -- undecided. An entry already `Approved`, `Uploaded`,
  `Refused`, `Expired`, or `Superseded` has already been decided, one way or
  another, and is not part of a backlog waiting on a person.
- **In a project whose mode resolves to `notify_only`** ("Ask"). An
  **armed** (`auto_upload`) project is excluded on its resolved mode, not on
  the entry's own approval state -- a gate-held armed session is also
  `Pending` with nothing decided about it (see the design's note that
  "gate-held armed sessions stay Pending and would inflate the badge"), and
  counting those here would send a contributor to go decide about a folder
  they already armed.
- **Previewed at least once** (`previewed_envelope_digest` is set on the
  entry) -- "scrubbed", in the design's word. An entry nobody has opened a
  preview for has not been through the redaction pass this count is about.

This differs intentionally from K6's `status.decisions_owed`: the suggestion
promises previewed Ask-me sessions only, while the badge includes unpreviewed
sessions and armed sessions that require a person. Neither changes the
other's number.

Like `pending_count` and `contributable_count`, this is a plain count with no
side effects, computed from the same queue and policy state a client already
fetches `list_projects` to draw. It is always present (never absent, unlike
`contributable_count`), because whether a session is undecided-and-Ask-me is
a question every contributor's queue can answer, invited or not.

### Mission fit (`list_pending.mission_fit` and `status`)

Nudge value addendum, section 1. How many contribution missions a waiting
session would count toward, so a card can say which sessions matter. Three
additive fields, all counts:

| Field | Present when | Value |
|---|---|---|
| `list_pending` entry `mission_fit` | a catalogue is live | how many matched missions this entry fits; `0` is a real answer |
| `status.idle_sessions.mission_fit` | `idle_sessions` is present and a catalogue is live | how many idle candidates fit at least one matched mission |
| `status.nudge.mission_fit` | `nudge.lead` is `idle_sessions` or `review_backlog` and a catalogue is live | the same count over the leading kind's subjects |

**Absent means unknown, never zero.** A live catalogue with no missions gives
`0`, a known zero. No other rendering of an entry (`list_kept`, history)
carries the field.

**The catalogue.** The daemon holds at most one, in memory only: never
persisted, emptied by `unenroll` and by a restart. It is live for 24 hours
after it arrives (OWNER DECISION V2), and never past the start (00:00 UTC) of
the published policy's `ends_before`; after either it reads as absent. A
catalogue the daemon refuses empties the slot rather than leaving an older
one in force. `mission_matches` neither reads nor writes it -- its catalogue
stays a parameter and matching still changes nothing (M2).

**Its one writer** is a scheduled fetch of the public, anonymous
`GET /v1/activity-missions` (the same request `activity_missions_catalogue`
sends, with the same origin, scheme, allowlist and size checks): on the first
daemon tick with a config, then every 6 hours after an attempt, whatever its
outcome. It is skipped in a dry run. Nothing about the queue or local work is
an input to it or goes with it. Of the published policy's missions, only those
carrying a version-1 `predicate` (see
`docs/superpowers/specs/2026-10-02-configured-activity-missions-design.md`)
enter the slot, as `{mission_id, title, criteria}` with the predicate's lists
and `min_sessions` as `criteria`. A mission without a predicate, or with a
predicate version this build does not read, is left out, so fitting a mission
never means fitting everything. The outcomes:

| Fetch | Slot |
|---|---|
| fails (transport, status, bounds, a digest that does not verify) | left as it is; it reads as absent once 24 hours old |
| policy `unconfigured`, outside its dates, or no mission with a version-1 predicate | emptied: `mission_fit` absent |
| missions with a version-1 predicate | replaced by them |

When the slot's live catalogue changes, the daemon publishes `queue_changed`
and `status_changed`: on the fetch that changes it, and on the first daemon tick
after it ages out or its policy ends, which no fetch does. `unenroll` empties the slot, and with no config left the
fetch sends nothing until the next enrollment; every tick without a config
empties the slot again, so a fetch already in flight when `unenroll` ran cannot
leave the old enrollment's missions in it. The 6-hour schedule and the slot belong to
one enrollment: the first tick under a new one (a new ingest URL or device
key) empties the slot and fetches, even inside the previous enrollment's
interval, so a failure of that fetch leaves `mission_fit` absent rather than
the previous enrollment's.

**What fits.** An entry is read through the same M1/M2 rule
`mission_matches` applies: adapter on, folder not Never, session neither kept
nor withdrawn; an entry that rule drops fits nothing. It fits a mission when
it meets the mission's criteria **and** the mission is matched over the
sessions the daemon has seen (so a mission whose `min_sessions` is unmet is
fitted by nothing, OWNER DECISION V3).

**Languages.** Folder roots are looked at only by `list_pending`, with no
lock held, the first time it meets a folder while the catalogue asks about
languages; the answer is cached with the catalogue and dropped when the
catalogue is replaced. `status` reads only that cache: a folder not yet
looked at fits no language criterion (OWNER DECISION V4).

Counts only: no mission id, title or criterion reaches `status`,
`list_pending`, a log line, an audit row or a notification.

### Local credit estimate (`list_pending.credit_estimate` and `status`)

Nudge value addendum, section 4. Roughly what credit a waiting session is
likely to be shown once the commons scores it, worked out on this Mac before
anything is sent. The daemon cannot compute the score itself -- that needs
the scoring model and the commons' index -- so it reads a band from a
calibration table, using content-free numbers it records about each session
when the session is queued (byte counts by role, how many prompts, how many
distinct tools, a sampled byte entropy and deflate ratio; version `lef1`). Those numbers stay
in the local queue file and never reach the wire, a log line, an audit row,
history or a notification.

```json
"credit_estimate": { "low": 1.0, "high": 3.0, "calibration": "lef1.t1/cq3", "basis": "built_in", "drawn": false }
"credit_estimate": { "low": 2.0, "high": 4.5, "tier": "higher", "calibration": "lef1.t2/cq3", "basis": "published", "drawn": true }
```

| Field | Present when | Value |
|---|---|---|
| `list_pending` entry `credit_estimate` | the entry has recorded features, a table is in force, and the entry is neither uploading nor uploaded | the band for this entry |
| `status.idle_sessions.credit_estimate` | `idle_sessions` is present and at least one candidate has an estimate | `{low, high, known, calibration, drawn}`: band ends summed over the `known` candidates that have one (OWNER DECISION E8) |
| `status.nudge.credit_estimate` | `nudge.lead` is `idle_sessions` or `review_backlog` and at least one of its subjects has an estimate | the same, over the leading kind's subjects |

- `low` / `high`: displayed-credit units, `low` floored and `high` ceiled to
  steps of 0.5 (OWNER DECISION E3). Never a single number, never `0`.
- `tier`: `"lower"`, `"middle"` or `"higher"`; omitted for a one-tier table,
  which carries no ordering information.
- `calibration`: the feature version, the table version and the credit
  calibration the table was fit against, such as `lef1.t1/cq3`.
- `basis`: `"built_in"` while the daemon's built-in table is in force
  (OWNER DECISION E2: one tier, about 1 to 3), `"published"` once a fetched
  table has been accepted.
- `drawn`: whether a shell draws this estimate at all, and whether core copy
  carries an estimate clause. `true` only under a published table with two or
  more tiers (owner decision, 2026-10-08): the built-in band and a published
  one-tier band are the same for every session, so they say nothing about the
  one in front of the contributor. The estimate stays on the wire either way.
- `known` (status only): how many subjects had an estimate. A shell compares
  it with `count` to choose the full or the partial sentence. Subjects without
  one are left out, never summed as 0; with none, the object is absent.

**Absent means unknown.** An entry queued before the daemon recorded these
numbers has none, and so no estimate; nor does a session with no content. An
entry that is uploading or uploaded never carries one: its figure is
history's, or nothing. The estimate is never shown as, beside or summed with
scored credit, and no other rendering of an entry (`list_kept`, history,
`commons_credit_summary`) carries it.

**The table.** The daemon holds one table in memory, starting as the built-in
one. It is public and not account-scoped, so `unenroll` leaves it.

The daemon fetches the published table from `GET /v1/credit-estimate/table`
on the configured ingest origin, unauthenticated, on a fixed schedule: every
24 hours plus a random offset of up to 4 hours, the first a random offset
after the daemon starts (OWNER DECISION E11). Nothing a shell does, and
nothing the queue does, moves that schedule. No method or event is added for
it. What a fetch changes:

- An accepted table is in force from then on, and `basis` reads
  `"published"`. `queue_changed` and `status_changed` are published when the
  table in force changes.
- A table the daemon refuses (a newer schema, out-of-range numbers, too
  large) puts the built-in table back in force.
- A 404, a network failure, or no config leaves the table in force as it is,
  so a daemon works against a server that publishes none.
- A fetched table not re-fetched for 7 days is no longer in force: rows and
  `status` render with the built-in table until a fetch succeeds. The tick
  that finds it lapsed publishes `queue_changed` and `status_changed`, with
  no fetch, and a later fetch of the same table publishes them again as it
  comes back into force.

**Entries queued before the features existed** carry no estimate until the
daemon re-reads them: at most 4 waiting entries per full watcher pass, oldest
first, and none while a preview is building or queued (OWNER DECISION E13).
Each gains its estimate on the `queue_changed` that pass publishes. An entry
whose session has changed since it was queued is not given one; the watcher
re-offers it, and the new entry carries its own.

### `mission_matches`

K16 (#1173). Which **contribution missions** fit this contributor's work,
matched on this Mac, under the consent design's "Missions" rules (M1, M2).
These are not the published mission packages (`GET /v1/missions`).

```json
{"method": "mission_matches", "params": {"catalogue": {
  "schema_version": 1,
  "missions": [
    {"mission_id": "m-rust", "title": "Rust refactors",
     "criteria": {"tools": ["claude-code"], "tool_families": ["anthropic"],
                  "languages": ["rust"], "min_sessions": 2}}
  ]}}}
```

```json
{"matches": ["m-rust"], "read": {"tools": 1, "folders": 2}}
```

**The catalogue.** A parameter: the daemon fetches nothing for this call,
and neither reads nor writes the mission slot the scheduled fetch of the
activity catalogue fills (see "Mission fit"). The shape is
**PROVISIONAL, owned by Z7/Z8** (`contribution_missions::ContributionMissionCatalogue`):
`schema_version` (1) and `missions[]` of `{mission_id, title, criteria}`.
`criteria` lists are each "any of", and an empty or absent list does not
restrict: `tools` (session sources, as `list_projects`' `tools[].source`
names them), `tool_families` (`anthropic`, `openai`, `google`), `languages`
(from marker files at a folder's root, such as `Cargo.toml` for `rust`).
A session fits when it satisfies every non-empty list; a mission matches when
at least `min_sessions` (default 1, never less) readable sessions fit.
Unknown fields are ignored, so a catalogue with later additions still
loads; a newer `schema_version` is refused with
`catalogue-schema-unsupported`; a malformed one, a duplicate `mission_id`,
or one over a bound (256 missions, 200 characters, 32 values a list) with
`catalogue-invalid`; no catalogue with `catalogue-required`.

**What matching reads (M1).** Only the sessions the daemon has already seen
(the cache `list_projects` counts tools from), and of those only sessions
from an **adapter** that is on -- one whose session folder is watched; an
imported Antigravity conversation is read by the trajectory adapter, so it
counts as that, not as `antigravity` -- in a folder whose mode in force is
not Never. The gate is the adapter that actually discovered a session
(`SessionRef::source`, recorded as `CwdCacheEntry::adapter`), never the
self-declared, contributor-facing name a staged import can claim
(`SessionRef::displayed_source`): a trajectory file staged with
`meta.source: "claude-code"` is read only once trajectory itself is on, not
because claude-code is. A cache entry written before the `adapter` field
existed carries no adapter and is not read -- fails closed, the same as one
with no recorded tool at all. An unset claude-code or codex declaration
still counts as on, matching what the watcher reads from by default (its
conventional per-user store); Gemini, Cline and OpenCode count as off until
declared. A Never contribution override makes every folder Never, so it
reads nothing and matches nothing. A folder that is not armed and not
shared may be read, including the unidentified-folder bucket -- it resolves
to `NotifyOnly`, not Never, so it is read and counted in `read.folders`,
though it is never asked about languages (it has no folder root to look
at). When a folder has no display path recorded in the policy (never
armed, or known only through the cache), the language probe falls back to
the project key itself, which is case-folded on macOS and Windows; on a
case-sensitive volume that can miss a marker file under its real-cased
name, so a language goes unreported rather than over-reported. No session
body is read. When a mission asks about `languages`, the roots of the
readable folders are checked for marker files, by existence only. `read`
counts the distinct tools and folders matching read, and nothing else.

**What matching excludes (M2).** A session counts toward a mission only
when it is contributed through one of the three consent paths ("The three
paths," above). A **kept** session (the contributor explicitly holding it on
this Mac) and a **withdrawn** one (an upload later taken back) are excluded
from the candidates matching reads -- neither was contributed in a way that
should count, the first because it was declined, the second because it was
reversed. An **already-uploaded** session that is neither kept nor
withdrawn, and one still being written and **not yet quiescent**, are
excluded from neither set and stay candidates: quiescence is a fact about
when a session is ready to read, not about whether it was ever offered, and
an ordinary accepted upload did nothing M2 forbids.

**What it never does (M1, M2).** It sends nothing: no activity profile,
match, folder or tool list leaves the Mac. It writes no audit row and logs
one label, `mission-matches-answered`. It changes no policy, queue or daemon
state: it never arms a folder, approves a session or widens a scope, and
emits no event -- the queue and the local history cache are read here (to
exclude kept and withdrawn sessions), never written. A match is a
suggestion for this screen; a session counts toward a mission only when it
is contributed through one of the existing paths.

**The disclosure (M4).** `tc_missions_disclosure_copy_json` returns the
words shown the first time Missions is opened and in Settings
(`consent_copy::missions_disclosure_copy`): `{title, matching, nothing_sent,
credit}`. Approved 2026-10-06.

### View menu: Group by and Sort by (K15)

The native app's View menu (#1146, #1152) offers Group by and Sort by for
the Traces tab, alongside the already-built "Show ignored folders". Neither
needs a new field: every option is answerable from `list_pending`'s entry
fields (`entry_value`), `list_projects`, and `list_history`, below. One of
those fields is on an open, not-yet-merged PR -- `list_projects[].tools`
(K11, #1192); the table names it, so nothing here is duplicated when it
lands. K9's `title` (#1191) and K10's `would_send_bytes` and
`uploaded_bytes` (#1196) have landed and are listed as existing.

**Group by**

| Option | What it groups on | Source |
|---|---|---|
| Tool (default) | an entry's `source` / `declared_source` | `list_pending`, existing |
| Tool, for a folder with nothing waiting | the per-tool session counts the project has seen | `list_projects[].tools[].source` (K11, #1192) -- until it lands, such a folder cannot be placed and is listed on its own, exactly as #1183 (R6) documents |
| Folder / project | `project_id` (grouping key) and `project_label` (display) | both existing, on every entry and every `list_projects` row |
| None (flat list) | no grouping field; every entry already carries enough to render a row on its own | — |

**Sort by**

| Option | What it sorts on | Source |
|---|---|---|
| Name | a session's `title`, falling back to its formatted `started_at` when `title` is `null` (the existing fallback, unchanged) | `title` on every `list_pending` entry (K9, existing; `null` on an entry queued before K9, see ["`title`"](#title)); `started_at` existing |
| Name, for a folder | `project_label` | existing, on every `list_projects` row (already disambiguated when two projects share a basename) |
| Date | a session's `started_at`, or `discovered_at` when `started_at` is unknown | both existing, on every `list_pending` entry |
| Date, for a folder | `last_session_at`, falling back to `added_at` for a configured folder the watcher has not yet observed a session in | both existing, on every `list_projects` row |
| Size | a session's `would_send_bytes` (what an upload would actually send), falling back to `size_bytes` (the raw file) when no envelope is pinned | `would_send_bytes` on `list_pending` (K10, #1196); `size_bytes` existing |
| Size, in history | `uploaded_bytes` | `list_history` rows (K10, #1196) |
| Status | `state` and `reason_label` for a queued session, plus `eligibility` where it is present; `status` for a history row | all existing; `eligibility` is ABSENT whenever the signup flag is off (see ["Contribution eligibility"](#contribution-eligibility)), so a client must not require it -- sort an entry without it as `eligible`, since an invited contributor's whole queue is contributable |

No row carries a folder-level size or count total. A client that wants one
-- to sort folders themselves by total size, say -- already holds every
session in that folder from `list_pending` and can sum `size_bytes` or
`would_send_bytes` itself; `list_projects` already carries the plain count
(`session_count`, `pending_count`). Nothing here asks the daemon to
pre-aggregate what the client already has the parts for.

**A stable sort key needs no new field.** Every row already carries a
daemon-issued, stable, unique id to break ties deterministically: `entry_id`
on a queue entry, `submission_id` on a history row, `project_id` on a
project. The underlying lists are themselves returned in a deterministic
order, so two reads with nothing changed produce the same order even before
a client's own Group by / Sort by choice is applied: `list_pending` is the
queue's insertion order, and `list_projects` is every configured project
(sorted by its policy key) followed by every discovered-but-unconfigured
one (sorted by its key) -- so a configured `/z/repo` precedes a discovered
`/a/repo`. Neither order is alphabetical by anything a contributor sees; a
client that offers a sort sorts for itself.

A project's label on an entry needs no new field either: `project_label` is
a plain (non-optional) `String` on every `QueueEntry`, never absent.

### The `outcome` verdict

`approve` accepts an optional `outcome` parameter for the contributor's verdict
on the session. Accepted values are `worked`, `partly`, and `failed`; absence
maps to `TaskSuccess::Unknown` and allows approval to proceed. Any other value
returns `bad_params` (`outcome-invalid`) without approving an entry, while a
valid value sent with `all` or `project_id` applies across that approval.

### The `correction` parameter

`approve` also accepts an optional `correction`: what the contributor wrote
about what the run got wrong, stored **as they typed it**.

- **String, optional.** Blank or whitespace-only is treated as absent, and
  the approval proceeds exactly as an uncorrected one. Anything but a string
  is refused with `bad_params` (`correction-invalid`).
- **Only with `partly` or `failed`.** A correction sent with `worked`, or
  with no `outcome` at all, is refused with `correction-needs-outcome` and
  approves nothing. You cannot correct a run you have just called
  successful; the gate is a guard as much as it is semantics.
- **Only with `entry_id`.** Sent with `all` or `project_id` it is refused
  with `correction-needs-entry-id`: a correction is written about one
  session, and applying one string to a batch would attach an explanation to
  sessions it does not describe.
- **Capped** at 2000 characters (`envelope::MAX_CORRECTION_CHARS`); longer is
  refused with `correction-too-long`. Clients should cap at the keyboard so
  the refusal lands where the person can shorten what they wrote.

A correction is folded into the envelope **before redaction runs**, not
stamped on afterwards like `outcome`. That is what puts it in front of
credential detection and what makes `consent.correction_included` describe
the envelope. Consequently an entry carrying a correction is **rebuilt and
re-pinned** by this call even if it was already previewed: the pinned
artifact was built before the contributor had written anything.

A correction is **not scrubbed** -- neither the deterministic semantic passes
nor the prose-PII filter runs over it, because redaction would destroy the
explanation it exists to give. Credential detection still runs and still
blocks: a High or Critical match refuses that entry with the skip
`reason_label` `correction-credential-detected`, approves nothing for it, and
leaves it `Pending`. Clients must surface that refusal distinctly from other
skips -- the contributor needs to remove the credential *and* rotate it --
and must never echo the correction text or the detected value.

### What `approve` reports

`approve` returns:

```json
{
  "approved": 1,
  "hold_secs": 10,
  "hold_until": "2026-08-08T12:00:10Z",
  "flagged": 1,
  "redactions": { "private_email": 2, "secret:openai_api_key": 1 },
  "skipped": [ { "entry_id": "…", "reason_label": "not-enrolled" } ],
  "excluded_ineligible": 4,
  "excluded_held": 1
}
```

**A group-level `approve` means "all eligible", never "all".** Both group
selectors -- `project_id` and `all` -- act only on entries whose
`eligibility` is `eligible`. The alternative either fails partway or succeeds
at sending exactly what the surface just finished saying could not be sent,
and no shell can close it: a per-project approve has no row to check, so the
per-row gate cannot reach it.

`excluded_ineligible` is how many pending entries the selector left out for
this reason, so a client can say what became of the rest rather than infer it
from a count smaller than the one it drew a button for. Excluded entries do
**not** appear in `skipped`: they were never selected, and `skipped` is the
account of what this call was asked to act on.

`excluded_ineligible` is **absent** when no filter ran -- an invited
contributor, or a single `entry_id`. Absent, never zero: zero would read as
"nothing was left out", which is a claim about a filter that did not run.

**A group `approve` also leaves out sessions held for a person's review**, and
`excluded_held` is how many. An entry is held when it was revoked for a
reason no unattended approval can satisfy:

- `token-distribution-review-required`, which clears through a witness review
  of that one session;
- `witness-risk-review-required`: a session approved on the contributor's
  behalf that the witness certified `high`, or with no readable verdict.
  `low` and `medium` go without a person (owner decision, 2026-11-05: the
  witness rates every trace with message text or a redaction `medium`).
  The witness has already seen it, and nothing went to the commons.
  A daemon releases, once per process, the holds of this kind whose pinned
  certificate says `medium`, which an older build parked: each goes back to
  waiting with its pin, and is re-approved under the folder's standing
  opt-in.
  Its certified review is kept pinned to the entry, so `preview` shows the
  witness's bytes without running the witness again, and a person's
  `approve` uploads exactly those bytes. Like any pinned `Pending` preview,
  the pin is released after the preview age limit, and opening it then runs
  the witness again.
- `second-look-review-required`: a session approved on the contributor's
  behalf that the Automatic Scrub check held because the envelope built for
  it is worth a second look -- nothing matched, it looks unsure, or it was
  trimmed to fit. See `scrub_check` under `set_settings`.
- `witness_timeout`, `witness_unreachable`, `witness_attestation_unavailable`
  or `witness_collateral_unavailable`, on a `pending` entry: the witness's
  evidence could not be fetched (no answer in time, no connection, no
  attestation or no collateral) through every retry. Nothing was judged and
  nothing was sent. While it is still being retried the entry stays
  `approved` under the same label, with `retry_after` set, and is not held.
  Earlier builds refused such a session as `witness_attestation_unavailable`,
  or as `witness_response_malformed` when the witness answered with an error
  they did not recognise; a newer build offers that refusal again (the
  malformed one only when it was approved, back to `approved`).
- `witness-measurement-not-accepted`: the witness's evidence was fetched and
  verified, but it reports a measurement outside the accepted set. It is not
  retried, and nothing was sent. A person decides; a newer accepted list can
  make the same witness valid.
- `witness-not-trusted`: the witness's evidence was fetched and did not
  verify -- the quote is not genuine, it is not bound to this client's nonce,
  it names another signer than the pinned one, or the certificate on the
  witness's answer does not verify or does not match its bytes. It is not
  retried, and nothing was sent. A person decides.

A group control is by definition not a review of one
session, so held entries are left out for every contributor, invited or not,
and are not in `skipped`. The watcher does not re-approve them under an
`auto_upload` opt-in either; before it stopped, it re-approved one on the
next poll, the uploader revoked it again, and the session never uploaded.

`excluded_held` is present on every group call, because this filter always
runs on one, and absent on a single `entry_id`, where it does not. It is kept
apart from `excluded_ineligible` because the two say different things: an
ineligible session cannot be sent, and a held one can once someone looks.

Render it through `tc_contribution_withheld_line`, which turns the count into
a sentence and answers the **empty string** for zero. A button reading
"Submit all (2)" above a folder showing five rows, with nothing explaining the
gap, is the same small dishonesty the rest of this surface removes. The
sentence says how many and **not why**: the reason a particular session cannot
be sent is that row's own sentence, one level in, and a summary here would
stand for up to fourteen different reasons and say nothing true about any of
them.

**One reply, one deadline.** A group `approve` does not fan out. It takes one
approval instant for the whole call, so every entry it approves shares one
hold and the single `hold_until` it reports is true of all of them. The
instant is taken under the lock that approves, after every preview the call
builds, never when the call began: a slow build must not use up the undo
window before the approval is even saved. A client
must not fan a group submit out into per-entry calls and keep the first
reply's hold: an undo bar has to outlast every entry it offers to undo, and
the first reply's deadline retires Undo while something it covers is still
recoverable. Ask for the group and use the group's deadline.

An entry with no recorded eligibility renders `unknown`. `unknown` IS offered
the control and IS included by a group selector: it is a session whose
attestation could not be decided at discovery -- every Responses-API call,
which is every Codex session, because a hosted and a brokered call come back
under the same identifier shape -- and the receipt fetch at submission is the
only thing that can decide it. Nothing is claimed; the state sentence still
says it has not been worked out. The two `ineligible_*` states are the ones
that offer nothing and are excluded.

**A single `entry_id` is never filtered.** Naming one entry is an explicit act
about a session the contributor is looking at, the shell's per-row gate
already covers it, and the server decides admission either way. The daemon
reports eligibility on a row; it enforces it only where a shell cannot.

This is the whole signal a one-click submit needs: a client that never calls
`preview` can still show "Sent -- scrubbing removed 3 things, 1 flagged.
[Undo]" off this response alone, with `hold_until` driving the undo window
(see below).

- **`redactions`** sums the redaction category counts from
  `preview`'s `redactions` (same shape: category name to count) across every
  entry this call built a preview for. An entry that was already previewed
  before this call -- and so was already pinned -- contributes nothing here;
  its own `preview` response already reported those counts once, and this
  call does not rebuild it. **This means an already-previewed entry and a
  freshly-built one with nothing to redact look identical in this
  response**: both report `redactions: {}`, `flagged: 0`. A client that
  calls `preview` before `approve` should render its toast from the
  `preview` response's own counts, not assume `approve`'s zero means
  nothing was found. Counts and category names only, exactly as in
  `preview`: never the redacted text itself. Keys are real category names
  the deterministic redactor and the (optional) remote privacy filter emit
  -- e.g. `private_email`, `local_path`, `secret:openai_api_key`,
  `secret:github_token`, or a `privacy_filter:<label>` from the remote pass
  -- not the two placeholder names shown above; see
  `PreviewSummary::redactions` for the full set.
- **`flagged`** counts how many of the entries this call built a preview for
  came back with a non-empty `pii_labels_present` (the same field `preview`
  reports). It is a count of entries, not a count of labels. Same
  already-previewed caveat as `redactions` above.
- **`skipped`** lists, for every id `approve` was asked to act on that it
  did not approve, an `entry_id` plus a fixed `reason_label`:

  | `reason_label` | Meaning | Retry |
  |---|---|---|
  | `not-enrolled` | No config was readable when the build ran | Retry after enrolling |
  | `session-file-vanished` | The session file behind the entry is gone | Will not succeed for this entry |
  | `preview-failed` | The redaction pipeline itself failed, and no more specific label below applies | May be transient |
  | `witness-review-required` | A witness is configured and the entry has no certified review pinned; ordinary approval never builds a local substitute | Succeeds after `witness_preview_request` pins a review |
  | `preview-timed-out` | The build did not finish within the preview build deadline (seven minutes) and was abandoned; nothing was pinned | May be transient |
  | `parse-failed`, `pii-filter-unavailable`, `redaction-panicked`, `trace-redaction-failed`, `secret-leak-detected`, `metadata-key-collision` | See "Preview build failures" | See there |
  | `envelope-too-large` | The built envelope exceeds the size the daemon will store, even though the build succeeded. The entry is moved to `refused` with this same string as its `reason_label`, so it stops being offered | **Never** succeeds for this entry -- do not offer retry |
  | `not-pinned` | The pin did not stick even though the build succeeded, and the entry is still `pending` (a concurrent write, or the entry vanished from the queue mid-call) | Transient -- retry is expected to work |
  | `correction-credential-detected` | The `correction` sent with this call contains something credential-shaped. Nothing was built, pinned or sent; the entry stays `pending` | Retry succeeds once the credential is out of the text. Surface this distinctly and tell the contributor to rotate it -- never echo the correction or the match |
  | `not-pending` | The entry was not `pending` when this call reached it -- already `approved` by an earlier `approve`, or dismissed, expired or superseded meanwhile | Refresh queue state rather than retry blindly; a retry alone can never succeed |
  | `project-mode-never` | The entry's folder was set to Never while this call built its previews; checked again under the lock that approves | Will not succeed while the folder is Never |
  | `contribution-override-never` | The Never contribution override was turned on while this call built its previews; checked again under the lock that approves | Will not succeed while the override is on |

  Only `envelope-too-large` changes the entry's state; every other label
  above leaves the entry exactly where it stood. A refusal that no retry
  can ever get past is not a state a queue should keep calling `pending`,
  and leaving it there re-offered the same unapprovable card on every poll.
  The refusal binds to the entry, not to the session's path: a dismissal
  (`dismissed-by-contributor`) silences a conversation permanently, but
  this is a verdict on one envelope built under one set of consent scopes,
  so a session that grows or is rebuilt under narrower scopes is offered
  again. Note that `list_pending` returns `pending` entries only, so a
  client's own toast is the only place the contributor sees this: render
  the skip rather than dropping it.

  Nothing here is free text, a path, or trace content. **`approved` plus
  the length of `skipped` always equals the number of entries `approve` was
  asked to act on** -- for `entry_id` that is 1, for `all`/`project_id` it
  is however many matched at selection time. An id absent from both would
  be a silent loss of an approval decision; the response is built so that
  cannot happen. An `entry_id` naming no entry at all is refused before any
  of this runs -- see below.
- **An unrecognized `entry_id`** is refused the same way `preview` refuses
  the same input: `bad_params` / `unknown-entry-id`, before a `skipped` entry
  can be produced; this applies only to the single-`entry_id` form because
  `all` and `project_id` select existing ids from the queue.
- **An unrecognized `project_id`** is refused the same way
  `set_project_mode` refuses it: `bad_params` / `project-id-unrecognized`.
  A handle the daemon cannot resolve is a client bug, and answering it
  `approved: 0` would be indistinguishable from "that project had nothing
  pending" -- a client holding a typo'd or stale id would render "Sent 0
  sessions" and never learn otherwise. A project the daemon **does** know
  with nothing pending -- everything already approved, dismissed or swept
  -- is not an error: it succeeds with `approved: 0` and an empty
  `skipped`. Recognition is by the project appearing in the daemon's policy
  or on any queue entry in any state, so a project whose entries were all
  just approved stays recognized.
- `approve` builds and pins an envelope for any entry that was not already
  previewed -- the same build `preview` runs, just triggered by `approve`
  instead. This is what makes `redactions` and `flagged` available even when
  a client skips `preview` entirely: a client that never calls `preview`
  still produces a pinned envelope the uploader accepts, and still gets the
  counts to render its toast from. An entry that was already pinned by an
  earlier `preview` is approved without rebuilding, so it is counted in
  `approved` but does not contribute to `redactions` or `flagged` (see the
  caveat above).

### The approval hold (the undo window)

`hold_until` is the instant the daemon will first consider the entry for
upload. Until then the uploader skips it, so an "Undo" offered during that
window is real: `cancel` cannot answer `not-cancelable` while the hold runs,
because nothing can have claimed the entry.

Rules an application can rely on:

- **Count down against `hold_until`, never against your own duration.** A
  client running its own five-second timer while the daemon holds for some
  other interval is the same bug as having no hold at all -- the countdown
  and the daemon disagree about when the decision stops being reversible.
  `hold_until` is read from the entry the daemon just wrote and is the exact
  value its upload pass compares against.
- **The entry uploads at `hold_until`, not after some later poll.** The
  comparison is `now < hold_until`, so waiting out exactly the reported
  instant is waiting out exactly the hold. (The upload itself still happens
  on the daemon's ordinary poll, so the send occurs at or after that
  instant, never before it.)
- **`approve: {"all": true}` holds every entry it approved**, all to the one
  reported deadline. The response's `hold_until` is true of the whole batch.
- **`hold_until` is `null`** when nothing was approved, or when
  `approval_hold_secs` is `0`. A client must then offer no undo rather than
  invent one.
- **`cancel` during the hold returns the entry to `pending`** and clears the
  approval outright: the scopes, the envelope-determining fingerprint, the
  hold itself, and the pin binding the approval to the exact bytes it
  covered. A subsequent `approve` therefore rebuilds the envelope from the
  session as it then stands -- reporting its own `redactions` and `flagged`
  counts, like any other approval of an entry with no preview behind it --
  and starts a fresh window. An undone approval leaves nothing on disk: the
  stored envelope is swept once the pin naming it is gone. `cancel:
  {"project_id": ...}` applies exactly this to every `approved` entry in
  that project in one call.
- **Undo a specific approval** by passing its nonempty `approved_ids` as
  `entry_ids` and echoing `approved_at` unchanged, including fractional
  seconds. A retry cannot withdraw a later approval of the same entry.
  Older replies may lack these fields. Never mix the list with another
  selector or send duplicate IDs. With no approvals, `approved_at` is null.
  `canceled` counts entries recalled by this request. `sent` counts confirmed
  uploads. `unconfirmed` includes transfers still in flight, changed
  approvals, and missing or otherwise uncertain entries. Already local
  entries may contribute to none of the counts. Keep Undo available on
  an uncertain result and show the service's `message` when provided.
- **A standing `auto_upload` opt-in is not held.** Those entries are
  approved in advance, are separately audited, and no client is counting
  down for them; they upload on the next pass exactly as before. Only an
  `approve` call creates a hold.

`hold_secs` is the configured window (`approval_hold_secs`, default **10
seconds**). Ten rather than five: the designed undo is five seconds, and
five is therefore the floor, not the target -- the client's countdown starts
after the approval was stamped, and the `cancel` that ends it still has to
travel back over the socket. The extra margin also absorbs clock skew
between an application counting in its own process and a daemon deciding in
another. It costs nothing that matters: uploading is unattended background
work on a 60-second poll.

The hold is a property of the entry (the approval instant it carries plus
the configured window), not of the daemon's poll timing. Tuning
`poll_interval_secs`, or the uploader getting faster, cannot shorten it.

### `pause` semantics

`until` is optional. Passed, it is parsed as an RFC 3339 timestamp:

- A timestamp in the past is rejected with `bad_params` /
  `until-in-the-past` rather than accepted and immediately treated as
  resumed -- a pause that is already a lie the instant it is acknowledged is
  worse than an explicit error.
- A malformed timestamp is rejected with `bad_params` / `until-invalid`.
- A valid future timestamp is persisted (it survives a daemon or app
  restart) and, once it lapses, the daemon clears the pause on its own and
  publishes a `status_changed` event. A client should treat `status_changed`
  as the authoritative signal that a timed pause ended, rather than running
  its own timer against the `paused_until` it was given.
- Omitting `until` pauses indefinitely, exactly as in `v1`.

### `list_audit`

```json
{
  "entries": [
    { "at": "2026-08-08T12:00:00Z", "action": "armed-auto-upload", "project_label": "myproj", "detail": null }
  ]
}
```

A `bulk-approved` entry carries the number of entries selected in `detail`,
and, for the `project_id` form, that project's derived label in
`project_label` -- `null` for `approve: {"all": true}`, which names no one
project. The label is derived from the key the daemon holds, never from the
caller's string.

A `bulk-canceled` entry is `cancel: {"project_id": ...}`'s counterpart: same
shape, `detail` carries the number of `approved` entries in that project
that were undone, and `project_label` is that project's derived label. It is
written before anything is canceled, under the same rollback-cannot-record
guarantee as `bulk-approved`, and only when the selector matched at least
one entry -- a `cancel` against a project with nothing `approved` appends
nothing. The single-`entry_id` form of `cancel` stays unaudited, the same
as the single-`entry_id` form of `approve`.

A `past-sessions-included` entry is `include_past_sessions`'s: `detail`
carries the number of sessions chosen and `project_label` the folder's
derived label. It is written once the call validates and before anything is
revived, queued or approved; no session id, path or title is in it.

An `auto-upload-voided` entry records a standing `auto_upload` grant that the
daemon voided because the terms in force widened past what it was armed under
-- a new recipient (destination, identity, witness, classifier host or model,
receipt endpoint) or more leaving the machine (scopes gaining an entry, a
filter added or removed, attested bodies turning on, a witness measurement
admitted). `project_label` names the project and `detail` is a comma-separated
list of fixed reason labels: `destination-changed`, `identity-changed`,
`scopes-widened`, `privacy-filter-changed`, `receipt-endpoint-changed`,
`witness-changed`, `witness-measurement-admitted`, `attested-bodies-on`. The
project is `notify_only` from that pass on; arming it again records the new
terms. Narrowing voids nothing. Unlike arming, the void is written **after**
the mode change and a failed write does not undo it, because voiding is the
safe direction.

Four entries belong to the automatic grant (`grant_automatic`, below):
`automatic-granted` and `automatic-grant-withdrawn` record it being given and
withdrawn; `armed-by-default` records a project it armed, with that project's
`project_label`; `automatic-grant-voided` records the grant itself voided by
widened terms, with the same `detail` labels as `auto-upload-voided`.

A `contribution-override-voided` entry records an "Auto contribute"
contribution override cleared by widened terms (#1208), with no
`project_label` and the same `detail` labels as `auto-upload-voided` (or
`terms-unrecorded`); see "The contribution override".

`limit` is optional, defaults to 50, and is capped at 1000 even if a larger
value is requested. Entries are returned newest first, matching
`list_history`'s convention. `action` and `detail` are always fixed labels --
never free text, a path, or a token. See "Authorization" above for what this
log is (and is not) for.

A `grant-voids-acknowledged` entry records `acknowledge_grant_voids`;
`detail` is how many notices it cleared.

### Void notices

R6 of the connect-and-forget design makes a void notice a ship condition:
when widened terms void a grant, every shell tells the contributor, not only
the audit. `status.grant_voids` lists every void no shell has acknowledged
yet, oldest first:

```json
{
  "grant_voids": [
    { "id": 4, "kind": "project", "voided_at": "2026-09-26T12:00:00Z",
      "project_id": "3f1c...", "project_label": "api",
      "reasons": ["witness-measurement-admitted"] },
    { "id": 5, "kind": "automatic_grant", "voided_at": "2026-09-26T12:00:00Z",
      "project_id": null, "project_label": null,
      "reasons": ["witness-measurement-admitted"] }
  ]
}
```

- `kind` is `project` for an `auto-upload-voided` void, `automatic_grant`
  for an `automatic-grant-voided` one, and `contribution_override` for a
  `contribution-override-voided` one (#1208; see "The contribution
  override"). `project_id` and `project_label` are the ones `list_projects`
  gives that project, and are `null` for the grant and the override. No
  path crosses. The override's notice has no re-arm button: it is turned
  back on from the pill's own confirmation, and setting any override
  answers the notice. Giving the Flow 1 grant again answers only the
  grant's notice.
- `reasons` are the same fixed labels as the audit's `detail`.
- The list is always present, and `[]` when there is nothing to show, so a
  shell can tell that from a daemon too old to report voids.
- A shell does not write the notice. It passes one element to
  `consent_copy::void_notice_for_wire` (across the C ABI,
  `tc_grant_void_notice`), which returns the title, body, one sentence per
  reason, the line after them, and the buttons' labels. An element it
  cannot place (an unknown `kind`, or a project without a label) still gets
  a notice, saying automatic contributing stopped without saying for what,
  so no shell writes a fallback of its own.
- The list is in the policy file, so a void during a pass no shell saw is
  shown at the next launch. A sweep that voids publishes `status_changed`.

`acknowledge_grant_voids` takes `ids`, the ids of the notices actually
shown, and removes them. It is required, and there is no "all": a void
raised between a shell drawing and the contributor pressing the button would
otherwise be cleared unseen. An id that is not outstanding is ignored, since
another shell may have acknowledged it first. It is audited
(`grant-voids-acknowledged`) before anything is cleared, and refused with
`audit-write-failed` when that entry cannot be written; it publishes
`status_changed` when it clears anything. Acknowledging only records that
the notice was seen: it re-arms nothing.

A project's notice carries a second button, `rearm_action` ("Turn back on"),
present only when the element has a `project_id`. It is `set_project_mode`
with that `project_id` and `auto_upload`, nothing more: the same refusals
(`arming-terms-unavailable`, the unknown bucket, an unrecognised id), the
same `armed-auto-upload` audit row, and arming under the terms now in
force. Pressing it is the fresh consent R6 asks for, which the sentence
beside it says. A refusal changes nothing and leaves the notice; a shell
shows `rearm_failed`. The automatic grant's notice has no such button: it
says what happened to projects instead. A shell that can give the grant
(today only Tauri, through its Flow 1 screens) asks for the notice with
`consent_copy::void_notice_for_wire_with_regrant`, which adds `regrant` and
`regrant_action` on the grant's notice only. That button opens the grant
screens again -- scope, path, both disclosures, the grant -- and gives
nothing by itself; `grant_automatic` given there clears the notice. Shells
that cannot give the grant keep `void_notice_for_wire`, which promises no
re-grant.

A notice also goes when the contributor acts on what it is about: setting
that project's mode (`set_project_mode`, including re-arming it) clears the
project's notice, and `grant_automatic` clears the grant's. Ids are never
reused. Logout clears the policy file and every notice with it.

### `grant_automatic`, `withdraw_automatic_grant`, `automatic_grant`

The Flow 1 grant (the connect-and-forget design, K3 and K4): contribute
automatically from projects discovered from now on.

```json
{ "granted": true, "granted_at": "2026-09-25T12:00:00Z", "on_disk_recorded": false }
```

`grant_automatic` takes two required params:

- `confirmed`: JSON `true`, sent only from the grant screen's button, after
  the contributor has gone through the scope, path and disclosure screens.
- `witness_signing_address`: the signing address of the witness the
  contributor was shown on the disclosure screen, or `null` when that screen
  showed none.

It returns the grant as `automatic_grant` reports it. Nothing is granted when
it is refused:

- `arming-terms-unavailable` (`ERR_UNAVAILABLE`): there is no config to record
  terms from.
- `automatic-grant-confirmation-required` (`bad_params`): `confirmed` is
  absent, `false`, or not a boolean (`"true"` and `1` are refused). The same
  label `flow1::grant_precondition` gives a shell, so the daemon holds the
  confirmation for every IPC caller rather than trusting a shell to have
  asked.
- `automatic-grant-scopes-not-chosen` (`bad_params`): the config's
  `consent_scopes_chosen` is false, so nobody chose the saved scopes (R7), or
  the saved `consent_scopes` list is empty, so there is nothing to grant
  under. A saved scope list is not a choice: every enrollment saves at least
  the floor scope, which `validate_scopes` adds, and an invite enrollment
  saves it with nobody having picked it. Only `set_consent_scopes` records a
  choice.
- `automatic-grant-witness-required` (`bad_params`): `witness_signing_address`
  is absent, or neither a string nor `null`.
- `automatic-grant-witness-changed` (`bad_params`): the witness configured now
  is not the one named, including one configured where none was shown or none
  where one was. A witness written between the disclosure screen and the grant
  would otherwise be bound into the grant's terms unseen, and the void rule
  would not catch it, since it compares against the terms captured at the
  grant. The terms are captured from the same config read that was checked.
- `audit-write-failed`: its `automatic-granted` entry cannot be written.

A second call replaces the first, and records what is on disk again.

**Every shell must call `set_consent_scopes` from its scope picker before
`grant_automatic`**, even when the contributor keeps the scopes enrollment
saved. As of this writing only the Tauri app gives the grant; the macOS,
Windows and GTK shells do not call `grant_automatic`.

**It arms nothing already on disk**, recorded per source. Each source's first
successful discovery in a full watcher pass under the grant records every
session in it and the project each belongs to, and arms nothing from them. So
a harness connected after the grant, one pointed at another root, and one whose
discovery failed on an earlier pass are all recorded before they can arm
anything; until a source is recorded, none of its sessions arms a project.
`on_disk_recorded` is true once any source has been recorded. A grant given
while a pass is listing the disk is recorded by a later pass.

After a source is recorded, a session from it in a project that no recorded
source had on disk, with no policy entry of its own, and not the
unknown-project bucket, arms its project: an explicit `auto_upload` entry, the
terms it is granted under, and an `armed-by-default` audit row written first.
A project with any session on disk at the grant keeps asking, for its new
sessions too. And a session that was on disk at the grant is **never approved
unattended in a project the grant armed**, whichever project it reads as now;
it waits for the contributor. That holds after the grant is withdrawn or
voided, and stops holding for a project once the contributor sets its mode
themselves.

That is what makes a re-grant after logout safe. Logout wipes the policy,
including a project set to `ignore`; a re-grant records the disk again, so that
project asks rather than being armed as new.

**The include-existing grant.** `grant_automatic_including_existing` (or
`grant_automatic` with `include_existing: true`) widens the grant to every
watched folder's existing history. It is a fresh global choice: it clears any
contribution override, drops per-folder arm-from-now holds, and arms every
folder whose mode is `notify_only` on the next session the watcher sees there,
including folders set to `notify_only` before the grant. A folder set to
`ignore` is never armed. Neither is a folder set to `notify_only` **after**
the grant (owner decision 2026-10-29): it is an exception to the grant, so it
resolves to Ask, its sessions wait as `pending`, and every other folder stays
automatic. "After" is by identity, not by clock: each fresh global choice
(`grant_automatic`, and widening it to include existing history) gets a new
grant generation, and a folder's mode change records the generation in force.
A `notify_only` recorded under the current generation is an exception, so a
clock stepped backwards or an exact tie cannot arm it, and a later
include-existing grant supersedes the exception in the same way. A policy
file written before generations existed has them derived once on load from
the earlier rule (a mode change later than `granted_at`), so an upgrade arms
no folder that was asking. A folder the grant armed and a void then returned to
`notify_only` keeps asking too. Setting the folder back to `auto_upload`
arms it with its backlog (`include_backlog: false` is refused with
`automatic-sharing-includes-existing` under this grant), so what it held as
`pending` is approved on the next pass. Adopting the contributor's chosen
data uses (`adopt_chosen_scopes`, #1739) keeps the grant and its exceptions.

`keep_folder_asks` (optional, only with `include_existing`; owner, 2026-10-30)
says what happens to folders already set to `notify_only`. `true` keeps every
one as an exception to this grant, however long before it was set, so they
keep asking and every other folder is armed. `false` clears them, so every
folder except `ignore` is armed and a later grant that keeps Ask marks does
not bring them back. Absent keeps the rule above. Anything else is refused with
`keep-folder-asks-invalid`.

Widened terms void the grant itself as well as the projects it armed, with an
`automatic-grant-voided` entry. `withdraw_automatic_grant` returns
`{"withdrawn": bool}` and leaves the projects the grant armed as they are;
each is withdrawn with `set_project_mode`. With `return_folders_to_ask: true`
(Settings' "Ask each time", #1753) it also puts every project the grant armed
back to no rule of its own, which reads `notify_only`; a project the
contributor set to `auto_upload` themselves, and every `ignore` and
`notify_only`, is left as it is. A non-boolean is refused with
`return-folders-to-ask-invalid`.

A policy file written before #1753's fix that holds a `notify_only`
contribution override (the macOS setup's "Ask each time" wrote one) is
migrated once on load: every folder whose own mode is `auto_upload` is set to
`notify_only`, the grant is withdrawn and the override cleared, so every folder
keeps showing Ask and a folder set to `auto_upload` afterwards sends. An
`ignore` override, and a file a current build wrote, are left alone. `automatic_grant` returns
`{"granted": false}` when none is in force. None of the three returns a path
or a count of them.

### `queue_outcome_counts`

```json
{ "reasons": { "dismissed-by-contributor": 2, "expired-without-decision": 1 } }
```

A count, by `reason_label`, across resolved entries currently on the queue.
Pending, approved, and uploading entries are excluded: sessions held for
review are still waiting, not terminal outcomes. This method is **not**
named `eligibility_reasons`, and does not
explain sessions that were never offered at all. Every `reason_label` this
method can report belongs to an entry that already exists in the queue (in
practice: dismissed, refused, expired, and superseded entries). It cannot
answer "I finished a session, why is nothing pending?" for a session the
watcher discarded *before* a queue entry was ever created -- for example a
non-eligible verdict or an `Ignore`-mode project. Do not present this
method's output as covering that case; a future method may be added for it,
and this name was deliberately chosen to leave room for that without another
contract break.

### `quiesce`

```json
{ "quiesced": true, "waited_ms": 412 }
```

Parks the upload queue and waits for anything already in flight to finish, so
an update can replace the binary without abandoning a half-uploaded trace.
Used by `trace-commons-contributor update`.

The park is in-memory and dies with the daemon process. It is deliberately not
`pause`: pause is the contributor's own persisted setting, and an update must
not rewrite it. There is no `unquiesce` verb for the same reason -- the process
that was quiesced is the process the swap replaces.

On timeout the daemon answers `busy` / `quiesce-timeout` and un-parks itself.
The caller leaves the update staged and retries later. There is no forced
path.

### `probe_routing`

```json
{ "outcome": "reachable" }
{ "outcome": "token_unreadable", "token_path": "/Users/x/.ironwire/control.token" }
{ "outcome": "unreachable", "port": 8463 }
```

Asks the IronWire proxy a contributor is about to declare whether it is
actually there, so that declaring can answer instead of failing silently.

The routing *reader* deliberately treats absence and failure as the same
state: a proxy that vanished must never cost anyone a trace, so nothing on
the submission path reports an error. That is right for reading and wrong
for declaring. Without this method a contributor can name a wrong port or an
unreachable token, see no error and no indicator, and have every trace carry
no routing data. This method runs only when a human asks; it touches no
daemon state and cannot affect a submission.

`token_dir` is resolved exactly as the reader resolves it -- the declared
directory, then the `token_path` in IronWire's discovery pointer, then
`IRONWIRE_HOME`, then `~/.ironwire` -- through the same function, so the
path reported is the file that would actually be read.

The three outcomes:

- **`reachable`** -- the proxy answered and the token was accepted.
- **`token_unreadable`** -- carries `token_path`, the absolute path that was
  tried. Covers no readable `control.token` there and a proxy that answered
  and refused the one that was. A GUI-launched daemon never sees
  `IRONWIRE_HOME`, so it reads `~/.ironwire/control.token` whatever the
  contributor set in a shell; that produces a missing file on one machine
  and a stale token on another, and naming the directory fixes both.
  `token_path` is absent only when nothing resolves at all -- no declared
  directory, no `IRONWIRE_HOME`, no discoverable home.
- **`unreachable`** -- carries `port`, the port that was tried. Also the
  answer when something answered but did not serve the ledger (a 404, a
  500): the usual cause is a number naming some other local service, so the
  port is still the actionable fact.

**No outcome ever carries the token.** It is a credential for an API that
can rewrite the contributor's agent configuration, and this answer crosses a
socket to a shell. The token *directory* is not the token, and the path is
the whole point.

Refusals are `bad_params` / `port-invalid` (missing, non-integer, `0`, or
above 65535) and `bad_params` / `token-dir-invalid` (present but not a
non-empty string -- refused rather than treated as absent, which would
answer about a path the caller did not ask about).

### `discover_routing`

```json
{ "found": true, "port": 8463, "token_path": "/Users/x/.ironwire/control.token" }
{ "found": false }
```

Reads `~/.ironwire/endpoint.json`, the pointer IronWire writes when its
daemon binds and removes on a clean stop, and reports what it says. The
point is that a contributor should not be asked for two things the machine
already knows.

Takes no parameters and performs no network I/O -- it reads one small local
file. `probe_routing` is the other half: this method reports a proxy that
published itself, the probe checks a proxy the contributor named.

`found` is a boolean and not a vocabulary of outcome names on purpose. There
is one distinction to draw -- a pointer was read, or it was not -- and every
reason it was not (IronWire not installed, not running, a version that does
not publish a pointer, a file this reader will not act on) is the same fact
to the caller and the same next step for the contributor: type the port. A
set of outcome strings would invite matching on one, and a name that is a
prefix of another is how a shell comes to treat `unreachable` as
`reachable`.

`token_path` is absent when the pointer named none, or named a relative one.
Its presence is informational -- something to show beside the port. A caller
does **not** need to pass it back: the daemon resolves the same pointer
itself whenever it opens a token, so a declaration that names no `token_dir`
finds it anyway.

**The answer never carries the token**, for the same reason `probe_routing`
does not: it is a credential for an API that can rewrite the contributor's
agent configuration, and this answer crosses a socket to a shell. The
pointer itself never contains a token either -- it names a path.

The pointer's **port is advisory**. It is offered here, to a flow where a
human confirms it, and it is deliberately not used to override a port
already declared in settings: IronWire removes the pointer on a clean stop,
so a crash leaves one behind, and a stale port silently overriding a correct
declaration would make every trace carry either nothing or another local
service's data while the settings file and the probe both still agreed on
the declared port. A missing or stale pointer costs at most one refused
connection, which is what a daemon that never ran would cost.

### The harness list

Three methods, and there is deliberately **no fourth** that plans and commits
in one call.

These edit configuration files this application does not own -- Claude Code's
`settings.json`, Codex's `config.toml`. That is acceptable only because of
three rules, which come from `ironwire_agents` and which this surface carries
end to end rather than reimplementing:

- **Never rewrite a file we cannot parse.** A contributor's own syntax error
  must not come back looking like ours.
- **Fill an empty slot; leave a full one alone.** A value already in the key is
  another destination or a deliberate choice. It is **reported, never
  overwritten**.
- **Remove only what we put there.** A disconnect leaves neighbouring keys
  alone and needs no saved original.

#### `harness_list`

```json
{
  "catalog_present": false,
  "destination_port": 8463,
  "harnesses": [
    {
      "id": "claude",
      "name": "Claude Code",
      "installed": true,
      "connected": true,
      "config_path": "/Users/x/.claude/settings.json",
      "connect_command": "ironwire connect claude",
      "family": "anthropic",
      "answers_at": "Anthropic",
      "state": "answering",
      "last_call_at": "2026-09-07T18:04:11+00:00",
      "can_connect": false,
      "can_disconnect": true
    }
  ],
  "activity": {
    "readable": true,
    "window_hours": 24,
    "last_call_at": "2026-09-07T18:04:11+00:00",
    "families": [{ "family": "anthropic", "last_call_at": "...", "calls": 12 }]
  },
  "spend": {
    "known": true,
    "micros": 1230000
  }
}
```

`installed` and `connected` are read from the filesystem on **every** call,
never cached: a tool that rewrites its own config underneath us is a real
thing, and a list read fresh corrects itself where a cached one lies.

`config_path` is present always, not on demand. A tool nobody expected to be
configured is a question about *which file*, every time. It is `null` only
where this build could not work out where the tool keeps its config.

`connect_command` is a command string, not prose. Show it verbatim, as the
fallback for a contributor who would rather do it themselves; do not parse it
and do not paraphrase it.

`catalog_present` is a fact about **this build**, not about the machine. When
it is `false` the list is the two tools IronWire ships knowing about, and a
surface must say that the list is what this machine knows about rather than
implying only two coding tools exist. A harness that is not installed is
listed with `installed: false`, not omitted: hiding it makes the absence of a
tool indistinguishable from the app never having heard of it.

`answers_at` names the vendor this row's tool answers at by default --
`"Anthropic"` for `claude`, `"OpenAI"` for `codex` -- drawn from the SAME
fixed table `tc_discover_sources` reads its own `answers_at` field from, so
the two surfaces cannot name a vendor differently for the same tool. `null`
for a catalog-described tool, which has no `family` and therefore no claimed
default either. Like `family`, this is a fixed fact about the tool's own
released default, never something this daemon checked against the copy
actually installed.

#### Gemini CLI and Antigravity are not rows here (K13)

`harness_list` is deliberately narrower than "every coding tool this daemon
knows about". `found` above is `ironwire_agents::tools::all(catalog)`, and
with no catalog loaded (`catalog_present: false`, the only state this build
ships in today) that is **exactly** `claude` and `codex` -- the two tools
IronWire's embedded proxy can redirect, because `Facade::url` only speaks
the Anthropic and OpenAI wire shapes. Gemini CLI speaks neither, so it has
never had a row here, and Antigravity -- which is not even a watched
source; see below -- cannot either. Adding either would mean writing our
loopback URL into a config key that does not actually redirect that tool's
calls, which is the exact hazard `owned_agents`'s doc comment refuses to
guess at. Nothing in K13 changes this list; "Gemini CLI keeps its row"
refers to its row in `tc_discover_sources` (a watched session store, not a
redirectable harness), not to this one.

Antigravity's own `answers_at` is `"Google"`, from the same
`source::source_default_family` table as `gemini-cli`'s -- see `tools` under
`list_projects` above, and "Antigravity" under `tc_discover_sources`-shaped
discovery, below.

#### Antigravity has no `tc_discover_sources` row either, and that is also deliberate

Antigravity is not a `TraceSource`: there is no conventional, watchable
per-user store for it to probe blind, the way `claude-code`, `codex`,
`gemini-cli` and `cline` are probed. It ships as a one-shot
`import-antigravity` command that reads the running IDE's local API and
stages what it finds as `trajectory` files -- see
`crates/trace-commons-contributor/src/antigravity/mod.rs`'s own doc comment.
Nothing it stages shares a folder with Gemini CLI's `~/.gemini/tmp` adapter,
and the two were never actually merged in the shipped code: an earlier,
abandoned design (`docs/superpowers/specs/2026-08-29-antigravity-source-design.md`)
would have read Antigravity's own SQLite files from under `~/.gemini/`, but
it was superseded before it shipped by the API-import design actually in
place (`docs/superpowers/specs/2026-08-31-antigravity-import-command-design.md`).

What an imported conversation DOES carry, and has carried since that design
landed, is its own declared source: `meta.source: "antigravity"` on the
staged file, read back as `SessionRef::declared_source` and shown as
`"Antigravity"` by every shell's agent label -- never as `"trajectory"`,
and never merged with a real Gemini CLI session. K11's `tools` field and
K13's `source_default_family` entry read that same string, so a project
mixing an Antigravity import with a real Gemini CLI session reports two
distinct tool rows, not one.

`spend` is what the calls answered **on this computer** have cost since the
most recent local midnight, in millionths of a dollar. It comes from the
proxy's own status object, which is why it is metered-only: the ledger rows
this daemon already reads price *every* exchange, including work a monthly
plan has already paid for, and summing those would produce a figure for a day
on which nothing was billed.

`known` is `false` -- and `micros` `null` -- for **every way of not knowing**:
no declared, readable proxy; a refresh that has not landed; an answer that did
not come back or would not parse; and a figure the proxy itself declined to
measure.

**`known: false` IS NOT ZERO, and a surface must not render it as one.** A day
on which nothing was spent is `known: true, micros: 0`, and it says so in
words. A day nobody could measure draws no line at all. The amount is
assembled by `tc_harness_spend_line`, whose absence convention is an
out-of-range integer -- pass a negative value for `known: false` -- so no
shell formats money, rounds it, or decides for itself what an unmeasured
figure looks like. The sentence saying what the figure leaves out is the copy
payload's `harnesses_spend_scope`, drawn beside the amount and only when the
amount is drawn.

A daemon older than the release that reports this sends no `spend` block at
all, which is one of the ways of not knowing -- not a zero.

`destination_port` is the port a connect would write into a config file -- the
hosted listener's port when it is up, else the port declared for a proxy the
contributor runs themselves. It is `null` when nothing on this machine is
answering model calls, and in that state `harness_plan` refuses a connect with
`harness-no-destination` rather than writing a guess.

#### `state`, and why there are five values and not two

`connected` proves a config file has the right value in it. It does **not**
prove a single call was ever answered. `state` is the three-valued answer the
design asks for, plus two honest unknowns:

| `state` | meaning |
|---|---|
| `not_connected` | its config does not send calls here |
| `connected_no_calls` | config is right; no call has arrived yet |
| `answering` | a call arrived, and only this tool could have made it. `last_call_at` says when |
| `activity_shared` | a call arrived in this tool's protocol family, and another connected tool speaks that family too, so it cannot be attributed to either |
| `unknown` | connected, and nothing here can say whether a call arrived -- no readable ledger, or a tool whose family this build does not know |

**Attribution is approximate and must be described as such.** The proxy's
ledger records a *facade* -- `anthropic`, `openai` -- not a tool id. Claude
Code speaks Anthropic; Codex and OpenCode speak OpenAI. A call cannot be
attributed to either when both OpenAI-family tools are connected. Two connected
tools of the same family do not separate at all. `family` on a
row is what makes attribution possible, and it is `null` for a
catalog-described tool, whose facade nothing here knows.

`last_call_at` on a **row** is present only for `answering` -- the case where
the tool is nameable. The `activity` block is the same evidence with **no tool
named**: `last_call_at` there answers "did a call arrive at all", and
`families[]` answers it per protocol family. A surface that needs to say a
call arrived without naming a tool reads that block. `readable: false` means
no ledger answered, which is not evidence of no calls and must never be
rendered as "nothing has arrived yet".

Making this exact needs an upstream change -- a per-tool path chosen at connect
time, which `plan_connect(id, port, catalog)` does not expose.

#### `harness_plan`

```json
{
  "id": "claude",
  "action": "connect",
  "outcome": "changes",
  "plan_id": "6f1c...",
  "path": "/Users/x/.claude/settings.json",
  "changes": ["set env.ANTHROPIC_BASE_URL"],
  "occupied": [{ "slot": "env.ANTHROPIC_BASE_URL", "current": "https://their-proxy.example" }]
}
```

Writes nothing. OpenCode Connect uses async dispatch to qualify the installed major
and read a bounded model list from the live proxy before preparing its provider
and default-model edit. Merely listing tools does not launch the native CLI.

`outcome` is one of:

| `outcome` | meaning |
|---|---|
| `changes` | there is an edit to make; `changes[]` describes it and `plan_id` is minted |
| `noop` | nothing to do. Say so rather than showing an empty confirmation |
| `unparseable` | the file could not be parsed, so it was **refused rather than rewritten**. Distinct from `noop`: nothing was decided and the file needs a human. Name the file -- `path` carries it |
| `not_installed` | the tool is not on this machine, so there is nothing to connect |
| `entry_unusable` | the catalog entry describing this tool did not survive validation |
| `no_config_path` | this build could not work out where the tool keeps its config |

`plan_id` is minted for `changes` and for nothing else, so "there is a plan id"
and "the outcome is committable" are one question answered once.

OpenCode may also return `unsupported_version` when the installed major cannot
be qualified, or `models_unavailable` when the live proxy has no usable model
list. Both are noncommittable and carry no plan id. Native bindings append
outcome codes 47 and 48; older unknown outcomes remain noncommittable.

**`occupied` is not an outcome.** A plan can carry changes *and* occupied slots
at once -- the empty slots are filled and the full one is reported in the same
pass -- so it rides alongside whatever `outcome` says, and must be rendered
whatever `outcome` says. Each entry names the slot and shows the value already
in it. Show the value, say it was left alone, and **do not offer to take it
over**.

Refusals that are call errors rather than facts about the machine come back as
errors, not outcomes: `harness-unknown` for an id nothing knows,
`harness-no-destination` for a connect while nothing is answering model calls,
`action-invalid`, `id-required`.

Parse-failure *detail* never crosses the socket. The underlying error quotes
the offending line of the contributor's own file; only the label and the path
are reported.

#### `harness_commit`

```json
{
  "id": "claude",
  "action": "connect",
  "committed": true,
  "path": "/Users/x/.claude/settings.json",
  "backup_path": "/Users/x/.claude/settings.json.ironwire-backup"
}
```

Takes `plan_id` and **nothing else**. There is no argument here that could name
a different tool, a different action or a different file from the one
previewed, which is what makes the preview binding rather than advisory. The
plan itself never crosses the socket -- the daemon holds it between the two
calls -- so a shell cannot reconstruct one it was not given.

A plan id is **single use** and expires after ten minutes. Refusals:

| label | meaning |
|---|---|
| `harness-plan-unknown` | expired, already committed, or never minted. Plan again and show the contributor the result |
| `harness-config-changed` | the file moved between the plan and the commit -- the tool rewrote its own config while the preview was on screen. The write is refused rather than reverting whatever the tool just wrote |
| `harness-commit-failed` | the write itself failed |
| `plan-id-invalid` | not a plan id at all |

`backup_path` is where the file as it was before this edit was kept, when one
was written. Only the **first** backup of a file is kept -- it is the only copy
holding the file as it was before any of our edits -- so this is `null` on a
second edit to the same file, and on a file that did not exist before.

### The map and the Inference tab

K8 of #1118, the client half. `tool_destinations` feeds the map,
`inference_calls` feeds the Inference tab's routing table, and
`inference_activity` feeds the menu-bar item's Private AI bars. All three
are synchronous and local. They read state this daemon already holds -- the
harness list, the private-inference state, the route `route_disclosure`
reports, the source settings, the project policy and the local routing
ledger -- and make no network call and read no body.

Every value on the wire is a fixed label, a count, a time or a ledger row id,
with one exception: `model` is free text (see below). No prompt, response,
body reference, body digest, provider exchange identifier, session id, token,
endpoint or URL crosses the socket, and nothing here is logged. The same holds
for the `inference_call_added` event (K14), which carries a subset of an
`inference_calls` row.

#### `tool_destinations`

```json
{
  "private_ai": "running",
  "sessions_route": "witness",
  "window_hours": 24,
  "unattributed_calls": 2,
  "folders": { "armed": 1, "ask_first": 3, "ignored": 0 },
  "tools": [
    {
      "tool": "claude-code",
      "name": "Claude Code",
      "sessions": { "watch": "watched", "to": ["commons", "witness"] },
      "model_calls": { "to": "near_ai", "basis": "observed" },
      "counts": { "sessions": 4, "inference_calls": 37 }
    }
  ]
}
```

No parameters. One row per session source this build has (`claude-code`,
`codex`, `gemini-cli`, `cline`, `opencode`).

`sessions.watch` is `watched` when an adapter is actually built for the tool
(an undeclared Claude Code or Codex still falls back to its conventional
folder, and reads `watched`), `off` when the contributor said they do not use
it, and `not_watched` otherwise. `sessions.to` is empty unless the tool is
watched, and then it is what `sessions_route` sends: `["commons", "witness"]`
on `witness`, `["commons"]` on `local`, and nothing on `witness_refusing`,
`not_enrolled` or `settings_unreadable`. `sessions_route` is the same value
`route_disclosure.route` carries, so the map cannot draw a witness disclosure
does not name; the witness a connected inference offer installs
(`inference_connection_install`) reaches the map through it. `folders` counts
the per-repository rules (`auto_upload`, `notify_only`, `ignore`). They are
per repository across tools, so they say *when* a session goes, not *where*.

`counts` (K14) is the map's per-tool node data over `window_hours`, the same
24-hour window `inference_calls` uses. Local reads only; nothing new is
fetched.

- `sessions` counts the sessions this daemon saw in the window, once per
  session hash: queue entries whose session was last seen written (or, for an
  entry from before that was recorded, discovered) inside it, and history
  records submitted inside it. An entry still in the queue and its history
  record are one session. `null` when the history cache cannot be read; a
  count from the queue alone would undercount.

  A session counts under the tool it reads as: its declared source when
  discovery knew one, else the adapter that read it -- the rule
  `list_projects.tools` and the CLI's session table use. So an imported
  Antigravity conversation (read by the `trajectory` adapter, declaring
  `antigravity`) counts as `antigravity`, never as `trajectory`, and never
  under both. A history record names only the adapter, so it takes its label
  from the queue entry with the same session hash; one with no queue twin (a
  CLI `submit`, say) falls back to the adapter. There is no `antigravity`
  row on this map -- it has no adapter, watch declaration or connection of
  its own -- so those sessions are not counted on any tool row today.
- `inference_calls` counts exactly the rows `inference_calls` lists (rows
  with a ledger id) by the `tool` it names for them, so the map and the
  Inference tab cannot disagree. `null` when no ledger has answered
  (`inference_calls.readable: false`), which is not zero.
- `unattributed_calls` is the window's listed calls whose `tool` is
  `unknown`. They are counted there and never folded into a tool; `null`
  under the same condition as `inference_calls`.

A shell that pulses on `inference_call_added` should re-read these counts
rather than add to them: the event is capped per poll and is a pulse, not a
ledger.

`model_calls.to` and `basis`:

| `to` | `basis` | when |
|---|---|---|
| `near_ai` | `observed` | connected to this daemon's port, `private_ai` is `running`, and every labelled call in the window in the tool's protocol family was routed |
| `near_ai` | `configured` | as above, but the window has no labelled call in the family to confirm it. **A shell must not draw this as confirmed** |
| vendor | `answered_elsewhere` | connected, and the proxy answers with the tool's own credentials (`running_answered_elsewhere`) |
| vendor | `tool_default` | the tool's config names no local proxy |
| `unknown` | `unknown` | connected while any labelled call in the family went `outside`, or while the proxy is in any other state; or wired to a local proxy that is not this daemon's |

`running` says NEAR AI reports a credential, not that a given family is
answered there -- the proxy can hold other backends -- which is why it is
confirmed against the ledger's own labels rather than trusted on its own.

The vendor is a fixed label: `anthropic` (Claude Code), `openai` (Codex),
`google` (Gemini CLI), and `unknown` for Cline and OpenCode, which talk to
many providers. It is the tool's **default**, not a reading of its config: a
tool whose own config names another gateway is still drawn at its default.
Which tool has a fixed default is now read from K2's `source_default_family`
and confirmed against `source::vendor_label` (#1130), rather than kept in a
separate local table. The word on the wire stays the family's own lowercase
spelling above, not `vendor_label`'s returned word (`Anthropic`, `OpenAI`,
`Google`), which is capitalized for the "answers at" display and is a
different surface from this one. `private_ai` is the
`private_inference_state.state` label `status` carries.

#### `inference_calls`

```json
{
  "readable": true,
  "window_hours": 24,
  "calls": [
    {
      "id": 412,
      "at": "2026-09-28T18:04:11+00:00",
      "tool": "codex",
      "family": "openai",
      "model": "Qwen/Qwen3.6-27B-FP8",
      "route": "routed",
      "cost": { "known": true, "priced_micros": 12300 },
      "proof": "gateway_only"
    }
  ],
  "next_cursor": "1790000000000:411"
}
```

Newest first. `limit` is 1 to 200 (default 50); out of range or not an
integer is `bad_params` / `limit-invalid`, refused rather than capped so a
caller paging by the size it asked for never skips rows. `cursor` is the
previous page's `next_cursor`, passed back unread; anything else is
`bad_params` / `cursor-invalid`. `next_cursor` is `null` on the last page.
The order is `(started_at, id)`, which is total; rows from a proxy too old to
expose an `id` are not listed.

`readable: false` means no ledger has answered, which is not evidence of no
calls and must not be drawn as an empty table. The window is the ledger's
own 24 hours.

- `tool` (K14). IronWire's log rows carry no harness, only the facade that
  took the call and the endpoint inside it the client called. Each tool this
  daemon connects is pointed at its own facade and speaks its own API there,
  so the endpoint names the tool, connected now or not:

  | facade | endpoint | `tool` |
  |---|---|---|
  | `anthropic` | `/v1/messages`, `/v1/messages/count_tokens` | `claude-code` |
  | `openai` | `/v1/responses` (Codex is connected with `wire_api = "responses"`) | `codex` |
  | any | any other endpoint, e.g. `/v1/chat/completions` | `unknown` |

  An endpoint no connection writes is `unknown` even while a tool of that
  family is connected: it is not that tool's own wire. A named endpoint is
  also `unknown` while a *different* connected tool speaks the same family.
  On a proxy too old to record the endpoint, the fallback is the harness
  that set the proxy: the one tool connected **now** that speaks the call's
  family (the rule `harness_list` applies to `answering`), else `unknown`;
  that fallback is approximate, since a row from before a connection changed
  can carry the wrong name. A tool pointed at the proxy by hand, speaking the
  same API at the same facade as a connected one, cannot be told apart in the
  row and reads as that tool. The endpoint is read for this and never passed
  through. `family` is `anthropic`, `openai` or `unknown`.

  **Limit: endpoint attribution does not check who set up the proxy.** Any
  `/anthropic` + `/v1/messages` call reads `claude-code`, and any `/openai`
  + `/v1/responses` call reads `codex`, whether or not this daemon connected
  that tool, and whether or not this daemon owns the proxy at all. An agent
  routed through IronWire's own catalog, or by another program that manages
  the same proxy, is counted as Claude Code or Codex, and the "different
  connected tool" check above cannot see it, because only tools this daemon
  connects are speakers. The label means "called the endpoint Claude Code's
  connection writes", not "came from Claude Code".

  `/v1/messages/count_tokens` calls are included: they are listed, counted
  in `tool_destinations.counts.inference_calls` and announced by
  `inference_call_added` like any other call.

  The "different connected tool speaks the same family" case cannot arise
  today, since each family has exactly one tool this daemon connects; it is
  there so a second one in a family turns that family's endpoints
  `unknown` rather than crediting the first.
- `model` is **free text, not a fixed label**: the served model as recorded,
  else the requested one, passed through when it is at most 128 characters of
  `[A-Za-z0-9._:/@-]` and names no URL; else `unknown`. It comes from a proxy
  the contributor can patch.
- `cost.priced_micros` is the ledger's price in millionths of a dollar. It is
  **priced, not billed** -- work a plan already paid for is priced at the
  meter -- and must not be drawn as money spent. `known: false` is not zero.
- `tokens` (additive, Insights feed L) is present **only while the
  `insights_ledger_feed` setting is on** (the default; owner decision D3,
  settled 2026-10-09); with it turned off, and from an older daemon, the key
  is absent. When present it is
  `{input, cache_read, cache_write, output}`, the ledger's four counts for the
  call as recorded, each a non-negative integer or `null` when the proxy
  recorded none (or a value out of range). `null` is not zero. `input` is the
  facade's own figure: on `family: "anthropic"` it excludes the cache, on
  `family: "openai"` it includes `cache_read`. A shell does not sum or
  normalize them; Insights figures come from `insights_glance`. They are not
  cost, and nothing prices them.

`proof` is IronWire's own label for the row (`RoutedExchange.proof`),
passed through unchanged -- the stored verdict of IronWire's receipt check,
never re-derived here -- or `unrecorded`:

| `proof` | Means |
|---|---|
| `verified` | proof: a model receipt over this call's digests, signed by a key a verified, measurement-pinned TDX quote binds |
| `gateway_only` | a valid receipt, but the gateway's; it names the relay, not the model. Not proof |
| `unattested` | a valid model receipt whose key nothing tied to a verified quote. Not proof |
| `pending` | a NEAR AI call not checked yet, or receipt checks are off |
| `unavailable` | no receipt to be had or checked |
| `failed` | a receipt that does not check out -- possibly tampering |
| `outside` | not a NEAR AI backend: an outside call, never checked |
| `unrecorded` | IronWire recorded no label: an older proxy, a row that predates proof tracking, or a label this build does not know. Not `outside`, not `pending` |

Only `verified` is proof. The labels are deliberately not collapsed: a shell
that wants fewer buckets maps them itself, and must keep `failed` distinct.

`route` is taken from that label and nothing else: `outside` for `outside`,
`routed` (through NEAR AI) for any other label, and `unknown` for
`unrecorded`. It is never taken from the backend id, which is whatever the
contributor named it.

#### `inference_activity`

```json
{
  "readable": true,
  "window_hours": 24,
  "step_hours": 4,
  "steps": [
    { "start": "2026-10-20T14:00:00+00:00", "calls": 37, "verified": 31 }
  ]
}
```

The menu-bar item's Private AI bars: the same 24-hour window as
`inference_calls`, counted in `step_hours` steps. `steps` is oldest first,
six of them, and the last ends at the moment of the read. `start` is when
a step begins.

- `calls` counts exactly the rows `inference_calls` lists (rows with a
  ledger id), so the steps add up to the Inference tab's call count. A row
  from just before the first step counts in the first, and one stamped after
  the read (a proxy clock ahead of this one) in the last.
- `verified` is how many of those carry the `verified` label. Only
  `verified` is proof; a row with any other label, `outside` and
  `unrecorded` included, counts in `calls` and not here.

`readable: false`, with `steps: []`, means no ledger has answered, which is
not evidence of no calls and must not be drawn as empty bars. No
parameters; local and synchronous, and answered in a developer dry run.
Counts and times only.

#### What the ledger does not record (Z4)

The table the design draws is work x model x calls x cost with a proof per
routed answer. These are not in the local ledger, and nothing here invents
them:

- **kind of work** -- no field records it; there is no classifier;
- **tool** -- the ledger records a facade and an endpoint, not a harness,
  so a call is attributed by the endpoint its tool's connection writes (see
  `inference_calls.tool`), and is `unknown` otherwise;
- **billed cost** -- the ledger prices every call; only the day's metered
  total (`harness_list.spend`) is billed spend;
- **outside calls that bypass the proxy** -- a tool not connected to Private
  AI never reaches the ledger, so it is not in this list at all;
  interception (Stop / Send anyway) needs the proxy in the path;
- **the smart router's choice** -- nothing records which model a router
  picked or why.

### `insights_glance`

Additive. The menu-bar glance's "Today" figure: tokens in calls routed
through this machine's proxy since local midnight (Insights feed L), read
from the ledger snapshot the poll tick already holds. Synchronous and
read-only: it never refreshes the ledger, never forwards to the Insights
service, and makes no network call, so it answers under the developer dry
run too. It does not use `inference_calls`.

`tz` is required: the shell's current UTC offset in **seconds east** (for
example `-14400` for UTC-4), an integer within 18 hours either way. Anything
else, including an IANA zone name, is `bad_params` / `tz-invalid`, whatever
the setting. "Today" is the local date at that offset.

With the `insights_ledger_feed` setting turned off (it is on by default;
owner decision D3, settled 2026-10-09) the answer is exactly the following,
and the ledger is not read:

```json
{ "enabled": false, "feed": "ledger" }
```

A shell that gets this, an `unknown_method` error (an older daemon) or a
failed read shows no glance; the Insights window falls back to the saved
imports feed and its feed line says so. With the setting on but no ledger
answered yet:

```json
{ "enabled": true, "feed": "ledger", "readable": false }
```

`readable: false` is not evidence of no calls and is never drawn as zero.
Otherwise:

```json
{
  "enabled": true,
  "feed": "ledger",
  "readable": true,
  "updated_at": "2026-10-08T09:59:12+00:00",
  "stale": false,
  "date": "2026-10-08",
  "tools": [
    {
      "tool": "claude-code",
      "calls": 42,
      "known_calls": 41,
      "tokens": 3810440,
      "cache_share": { "numerator": 3402115, "denominator": 3790000, "permille": 898 }
    }
  ],
  "coverage": { "calls": 42, "known": 41, "unknown": 1, "unreadable_rows": 0 },
  "context_tip": { "state": "held" }
}
```

- `updated_at` is when the ledger last answered, not now. `stale` is true
  when that is more than 600 seconds ago; a shell hides the card rather than
  show an old figure.
- `tools[]` is one line per tool, attributed exactly as `inference_calls`
  names it, in fixed order: `claude-code`, `codex`, any other label
  alphabetically, `unknown` last. Never sorted by value, and **never summed
  across tools**: there is no total. Only tools with a call today appear.
- `tokens` is the sum over the tool's known calls of input (uncached), cache
  read, cache write and output, normalized per facade in the daemon: on the
  OpenAI facade cached input is taken out of input so it is counted once. A
  call is known only when all four counters are recorded and in range;
  `tokens` and `cache_share` are `null` when no call of the tool is known.
  `null` is never zero.
- `cache_share` is cache read over all input (uncached + cache read + cache
  write) for the known calls, as integers and as per mille rounded half up.
  It is also `null` when those known calls read no input at all, while
  `tokens` is still known (their output alone), so a shell shows the tokens
  without a share rather than a share of zero.
- `coverage.unknown` is calls today with any counter unknown, never counted
  as zero tokens. `unreadable_rows` is rows in the ledger's 24-hour window
  this build could not read at all, so a nonzero value means the day may be
  incomplete.
- `context_tip.state` is one of `held`, `threshold_unset`, `no_session`,
  `no_figure`, `quiet` or `lit`; only `lit` carries `context` and
  `threshold` (tokens). While owner decision D2 (advice) is open the state is
  always `held` and nothing else is computed. Once D2 allows it: with no
  `insights_context_threshold` set it is `threshold_unset` (there is no
  default threshold); otherwise the current session is the one of the newest
  call in the last 10 minutes that carries a session id, its context is the
  maximum known input (uncached + cache read + cache write) over that
  session's newest 5 calls in those 10 minutes, and the tip is `lit` at 90%
  of the threshold. A call with no session id makes no tip; no call in 10
  minutes is `no_session`.

No session id, model name, body reference, digest, provider exchange id,
endpoint, backend name, retry count or price ever appears here: the ledger's
priced cost never reaches Insights (owner decision D5, open). The method
carries no sentence; a shell draws the core's copy for these labels.

### `insights_week`

Additive. One local ISO week of token counters from the daemon's counter
pass over the sessions the watcher finds (Insights feed T), for the Insights
window's week figures and week-to-week comparisons. Synchronous and
read-only: it reads the daemon's own counter store, never a session file,
never the Insights service, and makes no network call, so it answers under
the developer dry run too.

**The pass.** Gated on the `insights_counter_pass` setting (on by default;
product owner, 2026-10-29, settling owner decision D4). While it is on, each full watcher poll hands the
Claude Code and Codex sessions it discovered to the pass, which reads a
session only once it has been quiet for `quiescence_secs`, only when its size
or last write changed since its row was made, and at most 16 files and 64 MB
per pass, newest first, so a first pass over a large corpus catches up across
polls. The first file a pass reads is always read, so a file over 64 MB is
read alone in one pass rather than never. The pass runs on a thread of its
own, not in the poll: the poll hands it the sessions and goes on, so new
sessions, offers, the queue and `status_changed` never wait for a large
transcript to be read. One pass runs at a time. A poll that arrives while
one is running keeps its sessions as the one pass waiting to run next,
replacing any older one, so the newest sessions are read once the running
pass finishes. A pass stops between files, and writes nothing, when the
daemon stops, the setting goes off or `unenroll` clears the store; a pass
that was running or waiting at an `unenroll` writes nothing afterwards and
makes no new key. No event marks a pass's end: `insights_week` answers from
whatever the last finished pass stored, with its `updated_at`.
It is not tied to whether a session was offered, sent, kept or
declined.

Codex's compressed rollouts are sessions like any other (owner decision
2026-10-29): Codex replaces an older `rollout-<...>.jsonl` with
`rollout-<...>.jsonl.zst` of the same name and last write, and the Codex
adapter discovers, offers, uploads and counts it under the plain path it
replaced, with the size it decompresses to. So a session offered, sent,
declined, kept or counted before Codex compressed it is the same session
after, with the same content hash: not offered or sent again, and not
re-read. While both files are on disk only the plain one is listed. The
compressed file is streamed through a zstd decoder, never decompressed to
memory whole or to a file; the 512 MiB load budget (`rollout-too-large`), the
16 MB line limit below and the per-pass budget apply to the decompressed
bytes. A file's output is also bounded at 512 MiB, and at 64 times the
file's own size past 16 MiB, and a decoder window over 16 MiB is refused.
In the counter pass, a compressed file that is corrupt, truncated or past a
bound is stored as unknown, never as zero, and is not read again until it
changes. `insights_analyze_session` reads plain files only, so a session
whose file is compressed lists with `analyzable: false`.

Beside the sessions a poll discovers, the pass reads sessions in NEAR AI
managed profiles, which nothing offers, queues or uploads and
`insights_analyze_session` does not find (each lists with `analyzable:
false`): each profile's Claude Code `projects/` and Codex `sessions/` under
the daemon's `managed-profiles/` folder, compressed rollouts included. A
managed session is counted from its profile only: another copy of it the
pass finds (the post-exit export, or one in a watched folder), named by its
file name, is not read, and that copy's row is dropped once the profile's
row exists. Its route joins as every row's does, by the session ID its
transcript records.

A session in a folder that is Never, by its own rule or a global
Never contribution override (every folder while one is in force), is not
read, and rows already stored for one are dropped by the next pass and left
out of every answer at once. Claude Code rows are per turn; Codex rows hold the change
between the first and last counter, which every weekly figure reads, and a
per-turn series beside it, which the Sessions list and drill read (owner
decision D11, settled 2026-10-20). Each row also stores the session's facts
(per-model counts and fixed labels, never a path, text or price) for the
Models answers; a row made before them is read once more. A Claude
Code session with delegated transcripts (its sub-agents', workflow ones
included) is counted from its main file and marked `truncated` (partial
coverage), never as complete. Its sub-agents' transcripts are read, after
the person's own sessions and within the same per-poll budget, into rows of
their own kept apart from the person's (at most 2,048, and 131,072 turns
and tool calls, oldest evicted first), which only `insights_benchmarks`'
`spawned` population reads. The main file holds only its own model calls
(each sub-agent's calls are in its own transcript), so nothing is counted
twice; a week's totals and spend stay the person's main files alone. Each file is read
line by line, never held whole, so no file is skipped for its size, and
what a read keeps is bounded by the per-session series caps, not the file
(owner decision D4, settled 2026-10-20 for streaming and the per-poll
budget). A line
over 16 MB (an inlined image, say) is passed over unread: the rest of the
session is counted and its row is marked partial (its series `truncated`,
its facts `capped`). A file that cannot be read is stored as unknown, never
as zero. A row stored as unknown with no usage counters by a daemon
that skipped files over 16 MB is read once more after the upgrade, even when
its file is unchanged.

**The store.** One file in the daemon directory, capped at 2048 sessions,
131072 turns and 131072 tool calls (oldest last write first), and limited to
sessions written in the last 13 weeks, so it keeps the newest sessions. The
turn and tool-call caps count Claude Code's per-turn series only. Codex
per-turn series have their own allowance (owner decision, 2026-10-20):
196608 turns and 196608 tool calls across every Codex row. Past either,
Codex rows lose their per-turn series and nothing else, automated sessions'
first (nothing draws them), then the person's, each oldest first (last
write, then the order they were counted): the row, its observed change, its dates
and its facts stay, so the session still counts in every weekly figure. A
trimmed row is not evicted and gets no mark, and it is not read again while
its file is unchanged. `insights_sessions` and `insights_session_drill`
answer it as a Codex row read before the per-turn reader: `turns` and
`sparkline` are `null`, `tokens` is its observed change, and the drill's
`series_unavailable` is `not_recorded`. `insights_model_answers` counts it
in `left_out.unknown_facts`, never as zero turns. The allowance fits about 13
weeks of heavy Codex use (measured: about 167000 stored turns and 161000
tool calls), at most about 99 MB of the store file.

Automated sessions (owner decision, 2026-10-20, option (b)) are kept apart
from the contributor's own. A Codex session is automated when the first
`session_meta` record in its transcript names a `source` object holding a
`subagent` key: Codex writes that shape when it starts the thread itself
(its automatic approvals reviewer, or a thread an agent spawned), and a
plain label (`cli`, `vscode`, `exec`, `mcp`) otherwise. Only that shape is
read, and a later `session_meta` does not change it: a thread an agent
spawned carries a copy of its parent's after its own. A transcript with no
`session_meta` or no `source`, `source: "unknown"`, and every Claude Code
session are unknown, and unknown counts as the person's: no guess sets the
contributor's work aside. `exec` and `mcp` sessions count as the person's,
since a person can start either. Automated rows do not count toward the
2048 sessions or the shared turn and tool-call caps; at most 1024 are kept
beside them, the oldest evicted first within that allowance, and their
Codex series stay under the Codex allowance above. The weekly token figures
count them; past the allowance the oldest are gone from those figures (1024
keeps two busy weeks of a heavy Codex user's automated sessions, so the
current week and the one before stay whole). `insights_model_answers` leaves
them out (`left_out.automated`), and `insights_week`'s `patterns` and
`insights_sessions` leave them out with no switch to bring them back. A
Codex row stored before the classification, or under an older facts
version, is read once more, within the per-poll limits, even when its file
is unchanged; facts version 2 re-reads every row once, so a spawned thread
stored as unknown before this rule is automated after it.

A session the caps evict is marked by its keyed digest and the size and last
write its row was made from, and by which allowance evicted it; the marks
age out with the rows and are capped, oldest first, at 2048 for the shared
caps and 8192 for the automated allowance, so the newest mark stays while
any does. A session with no row is not read when its last write is no later
than the newest mark of the shared caps, or, with 2048 of the person's
sessions stored, earlier than every one of them: the caps would evict it
again. Automated marks do not bound other sessions, since a late-arriving
session of the person's would otherwise be skipped; an automated session is
not read again while its own mark matches its unchanged file. Marks written
before the automated allowance bound nothing and are dropped at the next
write, and while a row the pass finds still awaits its classification
neither bound applies and an eviction of the person's is not marked, so a
session of the person's that automated rows pushed out is read again. An evicted file is read again once it changes,
since a write moves its last write past the mark. The limit: a session older
than the newest mark is not read even when rows leave for another reason,
such as a Never folder, until that mark ages out of the 13 weeks. Rows are
keyed by a keyed digest of
the harness and the session's address, and carry a keyed digest of the
folder's project key (owner decision D7, open). Each row also carries a
keyed digest of the one session ID the transcript records, under the same
key, as the join key to the proxy ledger (owner decision D15, extended to
feed T); a file that records none, or more than one, or cannot be read
carries none. That digest is stored only: it never reaches an answer (the
route tally it joins to does, as counts), and the week's overlap rule does
not use it. No path, project key, message or
session ID is stored in readable form. The store's schema is
`trace_commons.insights_counter_rows.v2`; a v1 store still loads and the
next pass writes it back as v2. Each of its rows whose session the watcher
still finds is read once more for its session digest, even when its file is
unchanged, within the same per-poll limits; a row whose session is no longer
found keeps its counters and carries no session digest until it ages out.
Any other schema reads as
`store_unreadable` and the pass starts the store again.

Downgrade: a row's `facts`, `facts_version`, `automation` and
`automation_read`, an eviction mark's `automated`, a route tally's
`charge` and its `by_hour`, and the store's `managed_folded` are left out of
the file while they hold their defaults (no facts, version 0, automation
unknown and not looked for, no allowance, no NEAR AI call, no managed route
folded), so a row with none of them is written as a daemon before them wrote
it. Every row this build reads sets `facts_version` and `automation_read`,
though, and an older daemon refuses fields it does not know: a store this
build has written reads as `store_unreadable` there, and that daemon starts
the store again. Its rows are re-derived from the sessions still on disk;
eviction marks, route tallies and their NEAR AI charges are gone, and a
charge cannot be read again once the proxy ledger's 24 hours have passed.
The digest key is the
daemon's own, kept in the OS keychain (owner decision D16, open). `unenroll`
removes the store, forgets the key, and turns `insights_counter_pass` off, so
the next watcher tick does not rebuild the store under a new key.

**Route tallies.** The same store keeps, per session, a tally of where its
proxy calls went (owner question Q3, default taken): counts only, keyed by
the same keyed session-ID digest under the same key (owner decision D15,
extended). After each refresh of the proxy ledger the daemon folds the
ledger's last 24 hours into it, each call once: calls per proof bucket
(`verified`; `gateway_only`, `unattested`, `pending` or `unavailable`;
`failed`; `outside`; no label), tokens per bucket (uncached input, cache
reads, cache writes and output, normalized per facade as `insights_glance`
reads them), calls whose tokens are unknown, and the latest call's time. A
call is skipped when it has no ledger id, no or an empty session ID, or no
single tool can be named for it; the tool is never guessed. The store keeps
the highest ledger id folded and the latest start time folded, and a call is
taken when its id is above the first or it started after the second. The
proxy numbers calls as they finish, not as they start, so a long call can
hold the highest id and leave the window first; the start time keeps the
calls left in that window from counting twice, and keeps the calls of a
proxy ledger that started over from being lost, whether their ids are below
the old highest or have climbed past it. Only Claude Code and Codex calls are
folded, the two tools the counter pass counts. Backend names are never read
into it, and no session ID is stored.

The managed routes' ledgers (`<config>/managed-routes/<uuid>/ledger.sqlite`,
the Private AI sessions started from the app) are folded too, with or
without a shared proxy, from the snapshot the daemon already keeps of them.
Each route numbers its calls on its own, so each keeps its own cursor (the
same id and start time), stored by the route's UUID in `managed_folded`; a
call is taken once by its route and id. Those ledgers keep their calls, so
the whole of each is folded, not 24 hours of it. A route that is gone loses
its cursor; while the routes cannot be read, the cursors are kept as they
are.

A call skipped for its session or tool (no session ID, or a tool feed T
does not count, such as opencode through a managed route) adds no tally,
but its NEAR AI charge is kept apart, by hour, as the store's
`loose_charge` (product owner, 2026-10-28: money spent is counted whoever
spent it). A call's charge is NEAR AI's when its proof label is through the
NEAR AI route, or when it carries no label and its backend is `nearai`. A
call the provider refused (HTTP 4xx or 5xx) with no `cost_usd` adds a known
$0; any other call with no `cost_usd` makes its figures unknown. A store
written before `loose_charge` (`loose_epoch` below 1) takes the calls its
folds already passed once more, for the charge of those they skipped only.

The tally also keeps the session's **NEAR AI charge** (owner decision D5,
settled 2026-10-20). The ledger keeps a call for 24 hours only, so the
charge is taken as the call is folded or not at all. For each call through
the NEAR AI route (`verified`; `gateway_only`, `unattested`, `pending` or
`unavailable`; `failed`), the ledger's `cost_usd` is added to the
session's one charge: `{usd_micros, charged_calls, calls_without_charge}`,
integer USD micros rounded to the nearest, with `overflowed: true` written
only when the sum overflowed, and `served_model` written only while every
call counted named the same served model, normalized as the Models answers
normalize labels (lower case, a date stamp or `-latest` removed). A call
that names no served model, or another one, leaves the charge with no
`served_model` for good; the requested model is never read, since it is not
who served the call. The served model is the one model name a tally keeps,
and it is what the Models answers attribute a charge to a model by. With
`LEDGER_MONEY_IN_INSIGHTS` held (owner decision D5) no charge is taken. A call with no `cost_usd`, or
one that is not a finite, non-negative amount, is counted in
`calls_without_charge` and makes that session's charge unknown, never zero;
the charge is also kept by the clock hour each call started in (`by_hour`,
unix hours, UTC, each `{calls, usd_micros}` with `calls_without_charge` and
`overflowed` written only when set), so a window takes only the calls made
in it; a charge written before hours were is read as one hour, its last
call's;
so does an overflow. `outside` calls add no charge (the proxy prices those
whether or not anyone was billed), and neither do calls with no proof label
(their route is unknown). A tally with no NEAR AI call writes no `charge`,
and a tally written before charges loads with none. The store holds no list
price: list prices are applied to stored tokens when an answer is built.
The charge is the store's one money figure; `insights_model_answers` and
`insights_week`'s `near_ai_credit` read it. Calls whose tokens are unknown are kept per bucket, so the answer
can mark exactly the token figures they leave unknown. Nothing is folded, and neither the ledger nor the store is read for
it, unless both `insights_ledger_feed` (on by default, owner decision D3,
settled 2026-10-09) and `insights_counter_pass` are on. A session in a Never
folder keeps no tally (owner decision D4): it is never read, so it has no
row, and the counter pass names it from its file name instead (a Claude Code
session file's stem; the UUID a Codex `rollout-<timestamp>-<uuid>` name ends
with), without opening the file. The pass resolves the folder of every
session whose tally no row matches, a session still being written included,
and drops the tally of each one in a Never folder; under a global Never
override it drops every tally. The daemon then keeps those sessions in
memory, never on disk, and each fold drops their tallies before it writes.
Calls folded before the first pass that sees the session (after a restart,
or in the poll interval after it starts) are written until that pass, and
gone after it. A tally also goes when its session is dropped for a Never
folder, or, once no stored row matches it, when its last call is more than
13 weeks old; at most 3072 are kept (one per stored session, the
person's and the automated), oldest last call first.
`unenroll` removes them with the store. The answer joins each row to its
session's tally by that digest, at answer time and inside the daemon; see
`routing` below.

`iso_week` is optional: a `YYYY-Www` string naming a real ISO week (for
example `2026-W38`); absent or `null` is the week holding now. Anything else
is `bad_params` / `iso-week-invalid`. `tz` is optional, in the same form as
`insights_glance`'s (an integer offset in seconds east, within 18 hours);
absent is the daemon's current local offset, and anything else is
`bad_params` / `tz-invalid`. Both are checked whatever the setting.

With the setting off the answer is exactly the following, and neither the
store nor the key is opened:

```json
{ "enabled": false, "feed": "counter_pass" }
```

A shell that gets this, an `unknown_method` error (an older daemon) or a
failed read shows the saved imports feed (S) instead, and its feed line
names that feed; the two are never mixed. With the setting on but the store
or its key unreadable:

```json
{ "enabled": true, "feed": "counter_pass", "readable": false, "reason": "store_unreadable" }
```

`reason` is `store_unreadable`, `key_unavailable`, or `policy_unreadable`
(the folder rules could not be read, so which folders are Never is unknown).
`readable: false` is
never drawn as zero; the next pass starts an unreadable store again from the
sessions on disk. Otherwise:

```json
{
  "enabled": true,
  "feed": "counter_pass",
  "readable": true,
  "updated_at": "2026-10-08T09:59:12+00:00",
  "sessions_stored": 214,
  "automated_stored": 31,
  "iso_week": "2026-W41",
  "week_start": "2026-10-05",
  "comparable": false,
  "unavailable": "below_coverage_floor",
  "change_vs_last_week": [
    { "source": "claude_code", "permille": null, "unavailable": "below_coverage_floor" }
  ],
  "rollup": {
    "feed": "counter_pass",
    "week_start": "2026-10-05",
    "coverage": { "known": 3, "partial": 1, "unknown": 1,
                  "reasons": { "some_turns_unknown": 1, "no_usage_counters": 1 } },
    "undated_sessions": 0,
    "sources": [
      { "source": "claude_code", "sessions": 5, "tokens": 1840220,
        "largest_session_tokens": 912000,
        "cache_share": { "numerator": 1610000, "denominator": 1790000 } }
    ],
    "by_day": [
      { "date": "2026-10-05", "uncached": 1200, "cache_read": 402000,
        "cache_write": 31000, "output": 9100 },
      { "date": "2026-10-06", "uncached": 1000, "cache_read": 590000,
        "cache_write": 30000, "output": 19000 },
      { "date": "2026-10-07", "uncached": 6800, "cache_read": 618000,
        "cache_write": 110000, "output": 22120 },
      { "date": "2026-10-08", "uncached": 0, "cache_read": 0, "cache_write": 0, "output": 0 },
      { "date": "2026-10-09", "uncached": 0, "cache_read": 0, "cache_write": 0, "output": 0 },
      { "date": "2026-10-10", "uncached": 0, "cache_read": 0, "cache_write": 0, "output": 0 },
      { "date": "2026-10-11", "uncached": 0, "cache_read": 0, "cache_write": 0, "output": 0 }
    ],
    "codex_interval_tokens": null,
    "by_model": [ { "label": "claude-sonnet-4", "tokens": 1840220 } ],
    "sessions": [
      { "source": "claude_code", "tokens": 912000, "state": "known", "reasons": [],
        "cache_share": { "numerator": 801000, "denominator": 900000 },
        "by_day": [0, 412000, 500000, 0, 0, 0, 0],
        "started_at": "2026-10-06T08:12:40+00:00",
        "routing": { "category": "mixed", "reasons": [],
                     "tokens": { "verified": 410200, "routed_unverified": 0,
                                 "check_failed": 0, "outside": null, "unrecorded": 0 },
                     "calls": 38, "calls_without_counts": 1 } }
    ]
  },
  "routing_available": true,
  "routing_unavailable": null
}
```

- `updated_at` is when a pass last finished in this daemon process, `null`
  before the first one; `sessions_stored` is the person's rows held,
  outside Never folders, in any week, the same count `insights_sessions`
  answers, and `automated_stored` how many automated sessions are held
  beside them (see "The store" above); together they are every row held. The token figures (`rollup`,
  `overview`, `history[]`) count automated sessions, since they cost
  tokens; `patterns` leaves them out.
- `rollup` is the week's figures exactly as the shared engine computes them
  for feed T: Claude Code and Codex are separate lines in `sources` and are
  **never summed**; `tokens`, `cache_share` and `by_day` are `null` when no
  session of that source has a known figure; `by_day` (seven entries, Monday
  first) is Claude only, and Codex's interval total is
  `codex_interval_tokens`; `by_model` is alphabetical by declared label with
  `label: null` (an unknown label) last, never sorted by value. Coverage
  reasons are `codex_baseline_excluded`, `truncated`, `some_turns_unknown`,
  `spans_weeks` (partial), and `no_usage_counters`, `source_unsupported`,
  `undated`, `reimport_overlap`, `not_routed`, `stale` (unknown). An unknown
  session contributes no figure and is never counted as zero.
- `comparable` is whether this week may be compared at all: at least five
  sessions with at least 80% of them counted, known or partial. Only unknown
  sessions count against it. When it is false, `unavailable`
  says why (`below_coverage_floor`).
- `change_vs_last_week` is one entry per source present this week, in the
  same order: `permille` is (this - last) / last per mille, rounded half away
  from zero, only when both weeks are comparable and both figures are known;
  otherwise `permille` is `null` and `unavailable` is `below_coverage_floor`
  or `no_figure`.
- `rollup.sessions[]` carries each session's figure and coverage, its
  first recorded event's time and its route counts, and nothing else about
  it: never a session ID, a digest of one, a path, a backend or model name, a
  price or a title. `started_at` is the session's first recorded event (the
  first transcript line carrying a `timestamp`, read when the row is
  counted; never the file's last write), RFC 3339, or `null` when no line
  carries one or the file was not read (owner question Q1, default taken:
  a row may carry it, though it can be matched to a queue entry's
  `started_at`). A shell must still not join Insights rows to queue entries.
  The rows come in the order the counter pass made them (within one pass,
  the most recently written file first; a re-read row moves to the end),
  never the store's own order, which follows a keyed digest of each path
  and so means nothing. A row carries its Sessions row's short name as
  `session_ref` (`t` and the order the pass made it in), for display only:
  the Sessions methods take the reference `insights_sessions` lists, which
  adds the store's tag, and refuse the short name. The order is stable from
  one answer to the next while no row is re-read. The Sessions tab lists the
  same rows, each with its opaque reference, through `insights_sessions`.
- `rollup.sessions[].by_day` (additive) is a Claude Code session's tokens on
  each local day of the week, seven integers, Monday first, counted from the
  same turns as `rollup.by_day`, so on each day the sessions' amounts sum to
  that day's four series. It is `null` for a Codex session (its deltas are
  intervals, not days), for a session with no known figure, and from a
  daemon that predates it; a shell then shows the session in no day, never
  as zero. It carries amounts only, never a session ID, a digest, a path or
  a model name.
- `routing` is where the session's proxy calls went, from its route tally
  (above), or `null` on every row while `routing_available` is false.
  `category` is one of, first match wins, every label from the proxy's
  proof label and never a backend name: `unobserved` (no tally: older than
  the ledger's window before the feed was on, a tool that sent no session
  ID, an older proxy or no proxy; never "outside"),
  `unrecorded` (no call carries a proof label), `outside` (every labelled
  call `outside`; the only category that says the calls did not go through
  the route), `mixed` (labelled calls both outside and through the route),
  `check_failed` (all through the route, at least one `failed`),
  `routed_verified` (all `verified`; only `verified` is proof), and
  `routed_unverified` (all through the route, at least one `gateway_only`,
  `unattested`, `pending` or `unavailable`; `gateway_only` names the relay,
  not the model). `reasons` is `["some_calls_unrecorded"]` when some calls
  carry a proof label and some do not (the category is the labelled
  calls'), and `[]` otherwise. `tokens` is per bucket (`verified`,
  `routed_unverified`, `check_failed`, `outside`, `unrecorded`): uncached
  input, cache reads, cache writes and output as the proxy recorded them; a
  bucket holding any call whose counters are unknown is `null`, never 0, and
  a bucket with no calls is 0. `calls` is every call folded and
  `calls_without_counts` those with unknown counters. For `unobserved`,
  `tokens`, `calls` and `calls_without_counts` are all `null`. Proxy tokens
  count each call, subagent calls under the parent's session, and are never
  summed with or reconciled to the row's transcript `tokens`.
- `routing_available` is whether rows carry `routing`. When it is false,
  `routing_unavailable` says why: `ledger_feed_off` (the contributor
  turned the `insights_ledger_feed` setting off; it is on by default,
  owner decision D3, settled 2026-10-09; checked
  first, and a tally folded while it was on is not shown) or `no_ledger`
  (no proxy ledger is declared and no managed route has a ledger, so a
  stored tally may lack every call since). When it is true, `routing_unavailable` is `null`. The answer reads
  only the store, never the ledger.
- `near_ai_credit` (additive, product owner 2026-10-28: Insights may show
  money, overriding owner decision D5 for Insights) is where NEAR AI credit
  went, from the route tallies' charges; `null` while
  `routing_available` is false. `basis` is `near_ai_ledger`. `week` is the
  week on screen, `today` today, `by_day[]` each of the last 7 local days
  (oldest first, today last, each window also carrying its `date`,
  `YYYY-MM-DD`) and `last_31_days` today and the 30 local days before it
  (none of these moves with the week on screen), each from local midnight
  to local midnight. Each window is `{from, to, usd_micros,
  sessions, calls, calls_without_charge, tokens, usd_micros_known,
  usd_partial, tokens_known, tokens_partial}`: the calls through the NEAR AI
  route started in it (by clock hour), their sum in integer USD micros, the
  sessions they came from (the `loose_charge` counts in every sum and in each
  unknown group, as no session), the calls with no charge, and the calls'
  tokens (uncached input, cache reads, cache writes and output, as feed L
  counts them; `null` once any call's counters are unknown, and for hours
  kept before tokens were; a call refused with HTTP 4xx or 5xx and no
  counters adds 0). `usd_micros_known` and `tokens_known` (additive,
  product owner 2026-10-28) are the same sums as far as they are known: the
  calls that carried one, with `usd_partial` or `tokens_partial` true when
  some calls did not, so the figure is a minimum ("at least"). They are
  `null` (and the flag false) only when no call carried one; a window with
  no call is a true 0. Groups carry the same four fields. `usd_micros` is
  `null` when any call in it had no charge (or the sum overflowed), never
  zero; a window with no call is a true 0. `week` also carries
  `by_folder[]` and `by_model[]`, each `{key, usd_micros, sessions, calls,
  calls_without_charge}`. `by_model[]`'s `key` is the served model, as the
  ledger names it, lowercased, and a session is in each model group it had
  a call in. `by_folder[]` is grouped by the session's stored row: `key` is the
  folder's label as `list_projects` shows it (owner decision 2026-10-28, overriding D7 for
  this view: a folder name is answered over this socket and shown on this
  Mac only, never sent anywhere), and `null` when unknown (a session with
  no row, no facts, or no folder the daemon knows, an Analyze snapshot
  included). A group's `usd_micros` is `null` when any call in it had no
  charge. Groups are ordered by known charge, largest first, then the
  unknown ones; ties by key, `null` last. `week`'s `by_task[]` and
  `by_tool[]` were removed (owner, 2026-10-29) with macOS Insights' By task
  and By tool views, their only reader. A daemon that predates
  `near_ai_credit` omits it; a shell reads that as no credit figure, never
  as zero.
- `usage_by_day[]` (additive, product owner 2026-10-28) is Claude Code and
  Codex tokens on each of the last 7 local days, oldest first, today last,
  each `{date, claude_code, codex}`; it does not move with the week on
  screen. Claude Code's are the four series a day stacks in `rollup.by_day`;
  Codex's come from `rollup.codex_by_day`, its per-turn series split by the
  turns' dates. A day is `null` (unknown, never 0) when a session on it
  could not be counted or split (a Codex session with no series, a trimmed
  one, or an undated or uncounted turn); a week with no session of that tool
  is a true 0. `rollup.codex_by_day` (additive) is the same split for the
  week on screen, Monday first, `null` when the week has no Codex session.
- `work` (additive; the product owner approved showing Claude Code and
  Codex spend at API list prices on 2026-10-29) is the week's Claude Code
  and Codex work: spend at published API list prices and edits.
  NEAR AI money stays in `near_ai_credit`. `null` when the feed has no row
  (no store, rows under another key, or every row in a Never folder).
  `{basis: "api_list", tables[], prices_as_of, week, last_week, by_tool[],
  by_model[], by_folder[], by_day[], last_week_by_day[]}`. `tables[]` is
  `{table_id, version}` for every pricing table a priced turn in either
  week used, as `insights_model_answers`' `pricing.tables`; `prices_as_of`
  is the oldest of their fetch times (RFC 3339), `null` when no turn
  priced. `week` and `last_week` are Totals: `{sessions, priced_sessions,
  unpriced_sessions, near_ai_sessions, usd_micros_known, usd_partial,
  cache_savings_usd_micros_known, edits_known, edits_undone_known, edits_denied_known,
  edits_partial, edits_count_partial, edits_undone_partial,
  edits_denied_partial}`. Spend is priced turn by turn from the stored
  per-turn series, each turn on its own local day, so a session crossing
  midnight or a week is split by its turns; Claude Code turns are the ones
  the rollup counts, so a turn a resumed transcript repeats is priced once.
  A session sent through NEAR AI is never list-priced here (owner decision
  D5): sent wholly through the route (routed verified or unverified, or
  check failed) it is left out of the spend and counted in
  `near_ai_sessions` (additive; its charge is in `near_ai_credit`); sent
  partly through it (mixed) it is unpriced. While routing is unavailable
  no tally is read, and every session is list-priced as before. A resumed
  Claude Code transcript's lines and edits count only beyond the
  transcript it continues, in the week of its first new turn; when the
  repeated part is not fully known they are partial, never doubled.
  A session is unpriced when any of its turns in the scope is unpriced
  (no known counters, no date, no usable label, no list price) or it has
  no per-turn series (a Codex session read before the per-turn reader, or
  trimmed by the Codex budget; an unknown row); `usd_partial` is true
  when any session in the scope is unpriced, and `usd_micros_known` is
  then the priced turns' sum, a minimum, never a fabricated 0.
  `cache_savings_usd_micros_known` is, over priced turns, what their
  cache-read tokens would have cost at the model's uncached-input rate
  less what they cost at its cache-read rate. Edits (summed over each
  model's facts: edit calls, undone, declined) are counted once per
  session, in the week holding its first recorded activity; a session with
  no facts, or an unknown count, sets the matching `*_partial`
  (`edits_partial` is true
  when any of `edits_count_partial`, `edits_undone_partial`,
  `edits_denied_partial` is). Automated sessions are counted, as the
  token figures count them. `last_week` (and `last_week_by_day[]`) is
  `null` when the week before the one on screen is older than the store
  keeps. `by_tool[]` is Totals plus `key` (`claude_code`, `codex`), only
  the tools with a session in the week, in that order. `by_model[]` is
  `{key, tool, sessions, tokens, usd_micros_known, usd_partial}` per
  normalized model label (`insights_model_answers`' rule) and tool, the
  sessions with a turn under it and those turns' known tokens, ordered by
  `usd_micros_known` largest first, ties by key then tool; a turn with no
  usable label is in no model and leaves the totals partial. `by_folder[]`
  is Totals plus `key`, the folder's label as `rollup` and
  `near_ai_credit` show it, `null` when unknown, ordered by known spend
  largest first, ties by label, `null` last. `by_day[]` and
  `last_week_by_day[]` are the 7 local days of the week on screen (and
  the week before), Monday first, each `{date, usd_micros_known,
  usd_partial}`; a day is partial when an unpriced turn is dated on it, or
  an unpriced session's first activity in the week is. A daemon that
  predates it omits it; a shell reads that as no spend figure, never as
  zero.
- `started_at`, `routing`, `routing_available` and `routing_unavailable`
  are additive: a daemon that predates them omits all four. A shell reads
  an absent `routing_available` as false and draws no route, and an absent
  `started_at` as unknown.

Four further fields are additive. A daemon that predates them omits them;
the macOS window then cannot draw the week in the core's shapes, so it shows
the saved imports feed (S) with its "counting is unavailable" line, exactly as
for a failed read:

- `overview` is the Overview tab's week in exactly the shape the in-process
  `week_overview` operation returns for saved imports, with `feed:
  "counter_pass"`, so a shell draws both feeds with one view. Under feed T
  each `sources[]` entry carries `change_permille` (as in
  `change_vs_last_week`) with `change: null`, or `change_permille: null` with
  `change` naming why; and `best` (`{"previous_best_permille", "is_new_best"}`,
  needing this week and at least three earlier kept weeks comparable) with
  `best_week: null`, or `best: null` with `best_week` naming why
  (`below_coverage_floor`, `insufficient_history`, `no_figure`).
  `largest_session` carries `tokens` and no `session_ref`; `by_project` is
  `held_for_project_decision` (owner decision D7, open); `generation` is 0;
  `weeks` lists the weeks holding a stored session, newest first.
- `patterns` is the Patterns tab's week in exactly the shape the in-process
  `patterns` operation returns (six weekly bars), with `feed:
  "counter_pass"`: `change` per card is filled only when both weeks are
  comparable, and a week below the floor draws a gap. Re-read files are
  letters and extensions only. Automated sessions are left out of it, with
  no switch to bring them back.
- `history[]` is one entry per kept week (13), oldest first, always ending at
  the week holding now whatever `iso_week` asked for. Each is
  `{"week_start", "comparable", "sessions", "tokens": {source: n},
  "cache_share_permille": {source: n}, "patterns": {kind: n},
  "pattern_counts": {kind: n}, "reread_files", "past_threshold"}`; a source or
  kind with no known figure is absent from its map, never zero.
  `past_threshold` is `{"threshold", "sessions"}` (sessions whose context
  reached the contributor's `insights_context_threshold` that week) and
  `null` while that setting is unset. The shell passes `history` unchanged to
  the in-process `comparisons` operation, which picks the lever and the
  weekly summary card. (It no longer marks goals: the threshold goals it
  stored left Insights, product owner 2026-10-29.)
- `recap_card_enabled` is the `insights_recap_card_enabled` setting, passed
  to `comparisons` with `history`.
- `goals` is the goals the contributor set with the `/goal` slash command in
  Claude and Codex whose last update falls in the week on screen (product
  owner, 2026-10-29): `{"goals": [...], "met", "total", "by_tool":
  {"claude_code"|"codex": {"met", "total"}}}`, a tool with no goal that week
  absent from `by_tool`. Each goal, newest update first, is `{"tool":
  "claude_code"|"codex", "status", "met", "tokens", "time_secs",
  "iterations", "folder", "session_ref", "updated_at"}`:
  - Codex's goals are read when the week is answered from
    `goals_1.sqlite` in Codex's home (`$CODEX_HOME` when set and absolute,
    else `~/.codex`), opened read-only and never created or written (opened
    `immutable` only when no write-ahead log with content sits beside it).
    Only `thread_id`, `status`, `tokens_used`, `time_used_seconds` and
    `updated_at_ms` are selected, never `objective` or `goal_id`. A goal is
    joined to the stored Codex row whose keyed session digest is its thread
    ID's (the thread ID is the rollout's `session_meta` id), and is left out
    when no row the Sessions list shows matches: a rollout aged out of the
    store, archived, automated or in a Never folder. `status` is Codex's own
    (`active`, `paused`, `blocked`, `usage_limited`, `budget_limited`,
    `complete`, or `unknown` for a value this build does not know);
    `iterations` is `null`. No database, no table, or one that cannot be
    read is no Codex goals, never an error.
  - Claude's goals are read by the counter pass from the transcript's
    `attachment` records of type `goal_status` and stored on the session's
    row: status, checks, tokens, time and time only. The record written when
    a goal is set (`sentinel: true`) starts a goal; a later check continues
    it while its condition is unchanged, compared by a digest held only
    while the file is read, and a check with another condition starts a new
    one. A goal's state is its latest record's: `open` while only the
    sentinel is read, else `met` or `not_met`, with `iterations`,
    `time_secs` (from `durationMs`) and `tokens` from that check. A session
    keeps its latest 16 goals. Rows made before goals were kept are read
    again once (`SESSION_FACTS_VERSION` 3).
  - `met` is `true` for Codex `complete` and Claude `met`; every other
    status counts as not met. `tokens`, `time_secs` and `iterations` are
    `null` when the tool did not report them, never zero. `folder` and
    `session_ref` are the session's as `insights_sessions` lists them, so
    the reference opens `insights_session_drill`.
  - A goal's text never crosses, is stored or is logged: not Codex's
    `objective`, Claude's `condition` or `reason`, or the `/goal` command's
    arguments.

With the setting off none of these are present, as above.

No path, project key or label, session or message ID, digest, file content
or price ever appears here, and nothing is logged but fixed labels. The
method carries no sentence; a shell draws the core's copy for these labels.

### `insights_sessions` and `insights_session_drill`

Additive. The Insights Sessions tab over the same counter store (feed T):
the stored sessions, and one of them turn by turn. Synchronous, read-only,
no network, and local under the developer dry run, like `insights_week`, and
gated the same way: with `insights_counter_pass` off both answer
`{"enabled": false, "feed": "counter_pass"}` without opening the store or the
key; on, a key, store or folder-rule read that fails answers
`{"enabled": true, "feed": "counter_pass", "readable": false, "reason"}`
(`key_unavailable`, `store_unreadable`, `policy_unreadable`), never an empty
list. Sessions in a Never folder are neither listed nor drilled.

`insights_sessions` is paged. Both params are optional, and a request with
neither answers exactly the first page an unpaged daemon answered, so a
client that sends no params keeps working:

- `before`: the `next` cursor an earlier page answered. It is opaque (`p`,
  then four plain-digit numbers separated by `.`, the last naming the store:
  its key and a generation drawn at random when the store is begun): never
  a reference, digest or path. A non-string, a string not in that format (a
  sign or an empty part is refused), or a cursor answered from another
  store is `bad_params` /
  `insights-sessions-cursor-invalid`. Another store is one under a new key,
  or one begun again under the same key (an unreadable file, a clear):
  either way its references name other sessions now. A client that gets it
  reads the first page.
- `limit`: the most rows this page lists, a whole number of at least 1;
  above 200 is held to 200; absent is 200. Anything else is `bad_params` /
  `insights-sessions-limit-invalid`.

Both are checked before the gate, so a bad param is refused whether counting
is on or off.

While enabled and readable it answers `updated_at`, `sessions_stored` (every
row outside Never folders, never page-relative; automated sessions are not
listed, not counted here, and not found by `insights_session_drill`, with no
switch to bring them back), `revision` (a whole number
that moves only when a row is made; a pass that stores nothing leaves it,
though `updated_at` moves on every pass), `truncated` (more rows
follow this page), `next` (the cursor for the following page, or `null` at
the end of the list; `truncated` is `next != null`) and `sessions[]`.

Which rows a page lists is chosen by recency alone: the transcript's
earliest recorded event, else the time discovery placed the row, else its
file's last write, with ties going to the row made later. A page takes the
most recent rows strictly older than `before`, at most `limit` of them, and
`next` is the last of those by recency. Only then are the page's rows
ordered: dated first, newest first, and the undated ones after, in their
recency order. So a session placed just now is not cut by a long tail of
older dated ones, and an undated row never leads a page; undated rows list
last **within each page**, not after every dated row of the whole list.

A page never repeats a row or shifts one already answered: the cursor is a
recency key, not a position, and a page takes only rows strictly older than
it. Where a row stored while a client is paging appears follows its recency
key, which is its first recorded event (not the time it was stored) when it
has one, else the time discovery placed it, else its file's last write:

- A row whose key is older than the cursor in use is taken by the page that
  reaches that part of the list, at its place by key among the rows still to
  come.
- A row whose key is newer than the cursor in use is not shown to a client
  paging onward, and the client never sees it in that run. It lists at its
  place by key in the next read from the first page. A late-arriving row is
  therefore not always at the top: a session discovered late whose first
  event is old lists where that event falls.
- A row made again because its file grew gets a new reference, so it ties
  later than before, but a dated row keeps its start time and so its place:
  it does not move to the top. A client that has already paged past that place
  does not see the new row until it reads from the first page again. Its old
  reference now drills to `insights-session-unknown`.

A client notices that rows came or went by `sessions_stored` and `revision`
(not `updated_at`, which moves on every pass): when a page says other values
than the first page did, or a drill answers `insights-session-unknown`, it
reads from the first page again, as many rows as it had loaded, and puts
that in place of the loaded list. The answer is then the truth for that
whole range: a re-made row shows once, under its new reference and at its
place, and a client that keeps the row on screen in view sees no jump.

Each row is exactly
`{"session_ref", "source", "started_at", "turns", "tokens", "sparkline", "folder",
"inferred_task", "user_task", "user_outcome", "analyzable"}` (the last four
are additive; a client that predates them ignores them):

- `session_ref` is opaque: `t` and the order the pass made the row in, then
  `.` and the tag of the store it was answered from (the same number a `next`
  cursor ends in), each part plain digits, for example `t12.3735928559`. It
  is never a digest or a path, and it changes when the session's file grows
  and its row is made again, so a shell lists again rather than keeping it.
  A store begun again (an unreadable file, a new key, a clear) numbers its
  rows from `t0` again; the tag is what keeps a reference answered before
  from naming the session that now has its order. `insights_session_drill`,
  `insights_session_label` and `insights_analyze_session` refuse a reference
  from another store, or one without the tag, as `bad_params` /
  `insights-session-unknown`, and the shell lists again. A shell compares
  and sends it whole, and never parses it.
- `source` is `claude_code` or `codex`.
- `started_at` is the earliest recorded event, RFC 3339, or `null`.
- `turns` is the turn count of the session's per-turn series; `null` for a
  Codex row made before the per-turn reader (owner decision D11, settled
  2026-10-20) and for an unreadable session.
- `tokens` is the session's tokens as its drill's header counts them: for
  Claude Code the known turns' tokens together (uncached input, cache read,
  cache write and output); for Codex always the change between its first
  and last running token total, with or without a per-turn series, so a row
  whose series the Codex allowance trims keeps the same figure and a series
  with no known turn still shows it. `null` when no counter is known, never
  0.
- `sparkline` is the session's tokens per turn, folded for a row, or `null`
  for a Codex row with no per-turn series and for a session with no known turn:
  `{"points", "peak_tokens", "peak_turn"}`. `points` is at most 32 whole
  numbers, oldest first: one per turn when there are 32 turns or fewer;
  otherwise the turns are cut into 32 consecutive runs, as even as integer
  division makes them, and each point is the largest turn in its run, so a
  spike is never averaged away. A turn with unknown counters counts as 0 in
  its point. `peak_tokens` and `peak_turn` are read from the turns
  themselves, not the points: the largest one turn's tokens and that turn's
  ordinal (the first such turn on a tie). Integers only; no text, path or
  digest. Computed by `insights::session_sparkline`, so another shell's
  daemon client reads the same series.
- `folder` is the folder's display label, the same `project_label` that
  `list_projects` shows for it, or `null` when no folder the daemon knows
  (folder rules, the queue, uploads, the folders the watcher has seen) has
  that digest now. The row stores only a keyed digest of its folder's project
  key; the label is matched at answer time and never stored, and no key or
  path crosses. A shell draws `null` with the core's
  `analytics_folder_unknown`.
- `inferred_task` is the task the local rules infer from the row's stored
  facts (`insights::task_classifier`, re-run when the facts were read under
  older rules, as `insights_model_answers` reads them): `bug_fix`,
  `refactor`, `tests`, `docs`, `other` or `no_edits`; `null` for a row with
  no facts.
- `user_task` is the task the person set with `insights_session_label`
  (`bug_fix`, `refactor`, `tests`, `docs` or `other`), or `null` while they
  have set none. A shell pre-fills its task control from `inferred_task`
  and says which of the two it shows.
- `user_outcome` is what the person said became of the work (`kept`,
  `partly_kept` or `thrown_away`), or `null` while unset. Never inferred.
- `analyzable` is whether `insights_analyze_session` can analyze the row's
  file: `false` when the core's whole-file analysis refuses it as the pass
  found it (larger than 16 MiB, or a Codex file that does not record exactly
  one `session_meta`), so a shell does not offer Analyze & save on it. `true`
  otherwise, including for a row made before this was looked for, whose
  file is refused, if at all, when Analyze & save runs.

`insights_session_drill` takes `session_ref` (**required**, from the list)
and `tz` (optional, seconds east; the daemon's local offset when absent). It
answers `{"enabled", "feed", "readable", "session"}`, where `session` has
exactly the shape of the in-process `session_drill` operation's `session`,
computed by the same engine from the stored counters, with `feed:
"counter_pass"` and `session_ref` echoed: the date and the span are the
transcript's earliest and latest recorded events, by the rule a saved
snapshot's time evidence uses, so the same bytes give the same drill. A
Codex session read turn by turn draws its series as a Claude Code one does;
one with no per-turn series (a saved snapshot, a row made before the
per-turn reader, or one the Codex allowance trimmed) has `series: null` and
`series_unavailable: "not_recorded"`. A Codex drill's `tokens` is the
observed change either way (see `tokens` above); a series with unknown turns
adds `some_turns_unknown` for the chart only.
A missing or non-string `session_ref` is `bad_params` /
`insights-session-ref-invalid`; one that names no listed row (never stored,
made again since, in a Never folder, or answered from a store since begun
again) is `bad_params` / `insights-session-unknown`; a malformed `tz` is
`bad_params` /
`tz-invalid`.

Each stored row keeps the earliest and latest recorded event for this. A row
stored before they were kept is read once more, within the per-poll limits,
even when its file is unchanged; until then its drill's date and span are
`null`, never guessed.

### Agent settings discovery and preview

`get_config_schema` takes an empty object and returns
`schema_version: "trace_commons.config_schema.v1"`, `patch_schema`, and
`semantics`. `patch_schema` is a JSON Schema for the writable settings patch:
types, enums, numeric bounds, examples and descriptions come from the running
daemon. Platform-specific terminal identifiers and notification kinds reflect
that build. `x-constraints` records contextual rules (for example, a trajectory
source cannot watch the user's home directory); the existing settings parser
remains authoritative. Credentials and read-only response fields are not
writable properties. Nonempty or non-object parameters are refused as
`bad_params` / `config-schema-params-must-be-empty`.

`preview_settings` takes the same partial object as `set_settings` and validates
it with the same parser, against a cloned in-memory snapshot. It returns:

```json
{
  "schema_version": "trace_commons.settings_preview.v1",
  "applied": false,
  "changes": [
    {"key": "quiescence_secs", "before": 1800, "after": 600, "redacted": false}
  ]
}
```

Each change names a canonical persisted field, including side effects such as
`notify.verdicts_landed` clearing `verdicts_offer_pending`. An alias such as
`claude_root` reports `claude_source`. Changes are detected before redaction,
so replacing one hidden source path with another still produces a change;
its before/after values are null and `redacted` is true. Null in a redacted
change does **not** mean that the setting was cleared. Unchanged fields are
omitted. A valid no-op returns an empty `changes` array; an empty patch is
refused as `bad_params` / `no-known-setting-supplied`, just like `set_settings`.
Invalid fields and values use the existing fixed settings error labels and
never echo the submitted value.

Preview writes no files, publishes no events, changes no settings or approval
queue, and starts no services. It does not reserve a transaction: applying
later through `set_settings` validates against the then-current state. Apply's
runtime result (including private inference state) must be read separately
from the saved setting. `get_settings` contains read-only and redacted fields;
it is an inspection response, not a patch template.

Both methods are advertised by `hello`, available through the existing C ABI
call entrypoint, and allowed in developer dry-run mode because they are local
reads. Older daemons report the existing unknown-method error; clients should
request an app update rather than writing settings files directly. See the
[agent CLI guide](agent-configuration.md) for the discover/inspect/preview/apply
workflow and trace-estimate and project-policy discovery.

### `insights_session_label`

Additive (Insights PM request, 2026-10-21). Sets or clears the person's own
labels on one listed row, so a terminal user labels a session in one click
from the Sessions feed instead of choosing its file. Params:

- `session_ref` (**required**): a reference `insights_sessions` listed. A
  missing or non-string one is `bad_params` / `insights-session-ref-invalid`.
- `task` (optional): `bug_fix`, `refactor`, `tests`, `docs` or `other` sets
  it; `null` clears it, so the inferred task shows again; absent leaves it
  as it is. `no_edits` is not a label.
- `outcome` (optional): `kept`, `partly_kept` or `thrown_away` sets it;
  `null` clears it; absent leaves it.

Any other value of either, or neither given, is `bad_params` /
`insights-session-label-invalid`. Params are checked before the gate. Gated
as `insights_sessions` is: with `insights_counter_pass` off it answers
`{"enabled": false, "feed": "counter_pass"}` and writes nothing, makes no key
and opens no store; on, an unreadable key, store or folder rules answer
`readable: false` with the fixed reason. A reference that names no listed
row (never stored, made again since, automated, in a Never folder, or
answered from a store since begun again) is `bad_params` /
`insights-session-unknown`, and nothing is written; a labels
file that cannot be written, or is not in the labels shape and so is never
written over, is `unavailable` / `insights-session-label-write-failed`, and
the label is as it was, in the file and in every later answer. Otherwise
it answers `{"enabled": true, "feed": "counter_pass", "readable": true,
"session"}`, where `session` is the row exactly as `insights_sessions` now
lists it. Local in a dry-run daemon: it writes only the daemon's labels
file, in its state directory.

Where a label lives and when it goes:

- In its own small file beside the counter store
  (`insights-session-labels.json`), keyed by the row's keyed session digest
  (the store's row key), never by the reference. A row made again when its
  file grows gets a new `session_ref` and keeps its label. A label write
  writes only that file, never the store.
- The file is read by the fields a build knows: an unknown field, a later
  task or outcome word, or a later schema name never makes it unreadable. A
  label a build cannot read is answered as unset and kept as written, and a
  change sets only the field it names.
- It goes with its row: when the row ages out of the 13 kept weeks, when the
  store's caps evict it, and when its folder is Never (no label is set on a
  row in a Never folder; one whose folder becomes Never is hidden at once
  and dropped at the next pass, and does not come back if the folder is
  watched again). Unenroll removes the store and the labels file.
- A store restart keeps it. The counter store is begun again whenever it
  cannot be read (a damaged file, or one a later or earlier build wrote);
  its rows come back from the sessions on disk a poll's budget at a time,
  and until a pass leaves nothing for later, no label is dropped for a row
  not yet back. A label whose row does not come back (its file gone) is
  dropped then. A new counter key (its keychain entry gone) names every
  session anew, so the labels made under the old one are removed.
- It is never sent anywhere: it crosses only on this socket, on the Sessions
  rows and as counts in `insights_model_answers`.

### `insights_analyze_session`

Additive (Insights PM decision, 2026-10-21: terminal users never see their
session files, so Analyze no longer asks for one). Analyzes one listed row's
session, and with `save` stores the result as a dated snapshot, exactly as
the app's in-process `analyze` operation does on a file it was given.
Params:

- `session_ref` (**required**): a reference `insights_sessions` listed. A
  missing or non-string one is `bad_params` / `insights-session-ref-invalid`.
- `save` (optional): `true` saves the snapshot; `false`, `null` or absent
  analyzes only. Anything else is `bad_params` /
  `insights-analyze-save-invalid`.

Params are checked before the gate. Gated as `insights_sessions` is: with
`insights_counter_pass` off it answers `{"enabled": false, "feed":
"counter_pass"}` and lists, matches and reads nothing; on, an unreadable key,
store or folder rules answer `readable: false` with the fixed reason.

What is read: the caller names a row, never a file or a store. The daemon
lists the Claude Code and Codex sessions its own watched sources find now
(the discovery a watcher poll runs) and matches the row to one of them by
the keyed session digest the counter pass stored it under. Only that file
is read, as `claude_code` or `codex` by the source that found it. Nothing
reaches the network.

- A reference that names no listed row (never stored, made again since its
  file grew, automated, in a Never folder, or answered from a store since
  begun again) is `bad_params` /
  `insights-session-unknown`. So is a row whose folder's rule is Never now,
  the contribution override included, though the pass has not yet dropped
  it: that file is not read.
- A row whose file is no longer where the watcher finds sessions (moved or
  deleted since it was counted, or gone while it was read) is `unavailable`
  / `insights-session-file-gone`.
- A file the core's whole-file analysis refuses, so every attempt would
  fail the same way, is `unavailable` with why, and is not read: larger
  than 16 MiB (as the pass found it, or grown past it since) is
  `insights-session-too-large`; a Codex file that does not record exactly
  one `session_meta` (as the pass found it) is
  `insights-session-not-one-session`; a file the analysis does not find or
  read (a session in a NEAR AI managed profile, or a compressed Codex
  rollout) is `insights-session-insights-only`. Such a row lists with `analyzable:
  false`.
- Any other analysis that fails is `unavailable` with the core's fixed
  label, never a path.

Otherwise it answers `{"enabled": true, "feed": "counter_pass", "readable":
true, "analysis"}`, where `analysis` is the core's `analyze` response as the
in-process call returns it: `type: "analyze"`, `insight` (the `LocalInsight`:
derived observations and the source's SHA-256 digest, never its path) and
`mutation_effects` (the episodes and comparison tasks a save invalidated;
empty without `save`). With `save` the snapshot goes to the standard Insights store,
the one the app reads when no `--insights-store` is given; the caller cannot
name another directory. A saved `insight` also carries what a saved import
carries and an unsaved one does not, each a keyed digest (HMAC-SHA-256 under
that store's own digest key, made on first save, never under the counter
key, and never the key itself): `session_identity` (`key_fingerprint`, and
`session`, a keyed digest of the one session ID the transcript records;
`null` when there is none or more than one) and, for Claude Code,
`turn_series` (`key_fingerprint`, and per turn and tool call the keyed
digests `msg_key`, `args_key` and `path_key` of a message ID, a tool call's
arguments and a path, never the values). They cross only on this socket,
as the in-process `analyze` answer returns them to the app. Refused in a
dry-run daemon: a save writes the person's real Insights store, outside the
daemon's state directory, and can make its digest key.

### `insights_model_answers`

Takes no params. The Models card's six answers over the stored sessions
(feed T), computed by `insights::model_answers` at answer time from the
facts and tokens each counter row holds. It is gated as `insights_week` and
`insights_sessions` are: with `insights_counter_pass` off it answers
`{"enabled": false, "feed": "counter_pass"}` without opening the store or
making the key; on, an unreadable store, key or folder-rule read answers
`readable: false` with its fixed reason (`store_unreadable`,
`key_unavailable` or `policy_unreadable`), never empty rows.
Sessions in a Never folder enter no answer. Read-only, no network, local in
a dry-run daemon.

While enabled and readable the answer is `{enabled, feed, readable,
updated_at, window_start, window_end, pricing, rows}`:

- `window_start`, `window_end`: RFC 3339. The window is the 13 weeks ending
  now, whatever week another screen shows; a session older than that is not
  counted even when its row is still stored.
- `pricing`: `{basis: "api_list", tables: [{table_id, version}]}`. Cost is
  priced at published API list prices when the answer is built; the store
  holds tokens and facts, never a list price. `table_id` is the content
  digest of a shipped price table, the one digest on this wire. The NEAR AI
  charge is apart from this: see `near_ai_charge`.
- `rows`: always six, in this order, each
  `{question, state, basis, edit_mode, leader, next, sessions_by_model,
  left_out, near_ai_charge}`:
  - `question`: `bug_fix_rejected`, `refactor_rejected`, `tests_rejected`,
    `docs_cost`, `rejected_across_tasks`, `finish_time`.
  - `state`: `not_enough_sessions`, `not_priced`, `no_clear_difference` or
    `answered`. With `no_clear_difference` both figures are present.
  - `basis`: `rejected` or `undone` on the rejection questions, else `null`.
  - `edit_mode`: `prompting` or `not_prompting` on `finish_time`, else
    `null`. `unknown` is never compared.
  - `leader`, `next`: `null`, or `{label, sessions, edits,
    figure, interrupts_per_session_permille, near_ai_charge, kept}`. `label` is a
    model label the session declared, not a verified serving identity.
    `figure` is `{kind: "rate_permille", value}`, `{kind: "usd_micros",
    value}` or `{kind: "finish_time", median_active_secs,
    median_user_turns}`. On `docs_cost`, `figure` is at API list prices and
    takes only sessions with no route tally. `near_ai_charge` is as on the
    row, over only that model's Docs sessions whose route is
    `routed_verified` and whose calls all named the model as served (with
    it as the majority label); `null` on every other figure. A transcript
    label may not name the model NEAR AI served, so a session declared as
    one model and served another, or not verified, or whose calls named no
    one served model, is counted on the row's `near_ai_charge` only, never
    on a model's. `kept` is as in `kept_by_model`, for that model, on the
    rejection rows; `null` on every other figure and when none of the
    model's sessions has an outcome.
  - `sessions_by_model`: `[[label, sessions], ...]`.
  - `left_out`: counts of sessions left out of that question, per reason:
    `unknown_facts`, `automated`, `delegated`, `capped`, `routed`,
    `reviewer`, `no_majority`, `unpriced`, `too_few_sessions`,
    `too_few_edits`, `mix_too_different`. `automated` counts the automated
    sessions in the window (see "The store" above): compared on no row, and
    counted on every row whatever their facts. A fact
    that could not be read is left out and counted here, never read as zero.
    `too_few_sessions` counts the sessions of a model's task-type cells
    under the five-session floor (for `finish_time`, every session of a
    cell with fewer than five finished; for `docs_cost`, the priced
    sessions of a cell with fewer than five priced). Across task types two
    models are compared over the types both qualify in; `mix_too_different`
    counts the sessions of the qualifying cells of a model that can be
    compared with no other, and those of `leader` and `next` outside the
    types they share. Every session of `leader` and `next` is in their
    figure or in one count here.
  - `near_ai_charge`: on `docs_cost` only, what NEAR AI charged, from the
    route tallies (see "Route tallies" above): `{basis: "near_ai_ledger",
    median, routed_sessions, charge_unknown}`. `routed_sessions` counts the
    Docs sessions in the window with at least one call through NEAR AI;
    `charge_unknown` how many of them have an unknown charge. `median` is
    `{kind: "usd_micros", value}`, the median charge per session over those
    with a known charge (a session's charge is every NEAR AI call in it),
    or `null` when fewer than five are known, the session floor every
    figure is held to, so one session's exact charge never crosses as a
    median: never zero for unknown. The row's figure counts every Docs
    session sent through NEAR AI, whichever model served it. The whole field is
    `null` on every other row, and on `docs_cost` when no session in the
    window was sent through NEAR AI. It is never added to `figure`: a
    session's charge and its list-price estimate never meet in one figure.
  - `kept_by_model` (additive): on the rejection rows (`bug_fix_rejected`,
    `refactor_rejected`, `tests_rejected`, `rejected_across_tasks`),
    `[[label, {labelled, kept, partly_kept, thrown_away, kept_permille}],
    ...]`, one entry per model with at least one session in the row the
    person gave an outcome (`insights_session_label`), whatever the row's
    `state`. It counts the row's sessions that are compared by route and
    whose majority model is that label; `labelled` is their sum and
    `kept_permille` is `kept / labelled`, rounded half-up (partly kept is not
    kept). An acceptance signal beside the rate: it never moves a rate, an
    order or a state. `[]` on `docs_cost` and `finish_time`, and when no
    session has an outcome.

The person's `user_task` (see `insights_session_label`) replaces the
inferred task wherever the answers read one, so it decides which rows a
session is on; a session inferred as `no_edits` that they label is on that
task's rows.

While `LEDGER_MONEY_IN_INSIGHTS` is held (owner decision D5), `docs_cost`
is `not_priced` with `leader`, `next` and `near_ai_charge` `null` and
`pricing.tables` empty, and no stored charge is read.

Money crosses only on the `docs_cost` row, as `{kind: "usd_micros", value}`:
in `figure` at API list prices, and in `near_ai_charge.median` as the NEAR
AI charge, labelled by `basis: "near_ai_ledger"`. No other key or value
carries money, and no session
reference, path, folder name, backend or commit hash crosses. With the
ledger feed off, or no proxy ledger declared, every session is treated as
unobserved and no stored route tally is read. No label or field name is a
ranking word.

`insights_week` carries two money figures: `near_ai_credit`, the NEAR AI
ledger's own charge (product owner, 2026-10-28), and `work`, Claude Code
and Codex spend at published API list prices, priced from stored tokens
when the answer is built (the product owner approved list-price figures
on 2026-10-29). The store holds no list price.

### `insights_benchmarks`

Takes `weeks` (`4` or `13`, default `4`), `tool` (`claude_code`,
`codex`, or `null` for both, the default) and `population` (`own`, the
default, or `spawned`); absent and `null` read as the default, and any other
value is refused with `bad_params` and the label `weeks_invalid`,
`tool_invalid` or `population_invalid`. For each kind of work, how each model the
person used did on their own sessions: Quality (share of its edits kept),
Value (cost per session at API list prices) and Speed (active time per
session), the two leading models on each, and one tip with evidence behind
it. Computed by `insights::benchmarks` at answer time from the counter
rows, gated and read exactly as `insights_model_answers` is (off answers
`{"enabled": false, "feed": "counter_pass"}` without opening the store or
making the key; an unreadable store, key or folder-rule read answers
`readable: false` with its fixed reason; Never-folder sessions enter
nothing). Read-only, no network, local in a dry-run daemon. The list-priced
figures here are approved by the product owner (2026-10-29), as a
comparison between models, not a bill.

While enabled and readable the answer is `{enabled, feed, readable,
updated_at, window_start, window_end, weeks, tool, population, pricing,
sessions, min_sessions, categories, left_out, delegated}`:

- `population`: the rows asked for, never both (product owner,
  2026-10-29). `own` is the person's own sessions. `spawned` is the
  transcripts Claude's sub-agents wrote (`<session>/subagents/*.jsonl`, and
  `<session>/subagents/workflows/<run>/agent-*.jsonl` for a workflow's),
  which the counter pass reads as rows of their own, apart from the
  person's: they are in no other answer (no week total, spend, Sessions row,
  Models answer, pattern or goal). The categories, qualification rules and
  tips are the same, computed within the population only. A sub-agent has
  no label of its own, and takes its parent session's route tally (the
  proxy ledger names a call by the session ID, which a sub-agent shares).
  Codex's spawned threads are not in it yet; they stay automated
  (`left_out.automated`) in `own`.
- `window_start`, `window_end`: RFC 3339, the `weeks` ending now. A session
  is in the window by its latest dated turn, as in `insights_model_answers`.
- `tool`: the filter asked for, or `null`. With a tool, sessions of the
  other tool are not counted anywhere.
- `pricing`: `{basis: "api_list", tables: [{table_id, version}]}`, the
  shipped price tables the cost figures used.
- `sessions`: every session of the tool in the window. Each is on exactly
  one category or counted once in `left_out`, so the categories' `sessions`
  and the `left_out` counts sum to it.
- `min_sessions`: `5`, the sessions with a known figure a model needs before
  it is compared in a category.
- `categories`: always eight, in this order, by `key`: `bug_fix`,
  `feature`, `refactor`, `tests`, `docs`, `understand`, `review`, `setup`.
  A session's category is the person's own task label
  (`insights_session_label`) when set, else its inferred task and shape:
  `bug_fix`, `refactor`, `tests`, `docs` by name; `no_edits` is
  `understand`; `other` is `setup` when config files are more than half of
  the edited files, else `feature`. A label of `other` on a session with no
  edits is `understand`. `review` is never inferred (the facts hold no
  command text) and no label names it yet, so it is empty for now. Each
  category is `{key, sessions, models, quality, value, speed, tip}`:
  - `models`: `[{label, tool, sessions, kept_permille, usd_micros_median,
    active_secs_median, kept_sessions, priced_sessions, timed_sessions}]`,
    most sessions first. `label` is the normalized declared label serving
    a strict majority of the session's turns, not a verified serving
    identity; `tool` is `claude_code` or `codex`. `kept_permille` is
    `(edits - undone - denied) / edits` over the model's sessions whose
    edits and undone counts are known (an unknown `denied` reads as none
    declined), rounded half-up; `null` when none is known or they made no
    edit. `usd_micros_median` is the median API list-priced cost over the
    sessions priced in full with no route tally; `active_secs_median` the
    median active seconds over the sessions where that is known; each
    `null` when it has no sample, never zero. A median of an even count is
    the two middle values' mean, rounded half-up. `kept_sessions`,
    `priced_sessions` and `timed_sessions` (additive) are each figure's
    sample.
  - `quality`, `value`, `speed`: `{leader: {label, tool, figure}, next:
    {label, tool, figure}}`, or `null` when fewer than two models have at
    least `min_sessions` sessions in that figure's sample. `figure` is
    `kept_permille` (higher leads), `usd_micros_median` or
    `active_secs_median` (lower leads); ties go to more sessions, then label
    byte order.
  - `tip`: `null`, or the first of these whose evidence holds:
    - `{kind: "test_first", faster_permille, sessions_without, sessions,
      sessions_with}` on `bug_fix`: sessions where a command failed before
      the first edit and passed after it, against the rest, by median
      active time; at least 3 sessions in each group and the test-first
      median lower. `faster_permille` is how much lower, of the other
      median; `sessions` is both groups.
    - `{kind: "cheaper_same_quality", cheap, expensive,
      cost_ratio_permille}`: a model whose kept share is within 30 permille
      of the `quality` leader's, at no more than half its median cost (both
      with `min_sessions` priced sessions); the cheapest such.
    - `{kind: "fewer_undos", better, worse, ratio_permille}`: of the models
      with `min_sessions` known kept counts and at least 30 edits, the
      highest undone rate is at least twice the lowest nonzero one.
- `left_out`: `{automated, no_facts, no_model, reviewer, unknown_task,
  mixed_models, routed, capped}`, each a count of sessions, counted under
  the first that holds: started by a tool; stored without facts; which
  model served it is unknown; the Codex reviewer's; read as no edits while
  a model's edits could not be seen; no model served a strict majority of
  the turns; sent through a route whose label may not name the served model
  (only with the ledger feed on and a ledger declared); the scan hit a cap.
  (`delegated` was a reason here until 2026-10-29; it is now the count
  below.)
- `delegated`: of the sessions on a category, those that delegated to
  Claude sub-agents. Each is counted on its own work (its own turns, edits,
  model, cost and time), so its figures are partial; nothing of its
  sub-agents' is added to them (they are the `spawned` population). Always
  `0` for `spawned`.

No session reference, path, folder name or backend crosses; the one digest
is a price table's `table_id`. No NEAR AI charge is read.

### `insights_submitted`

Takes `weeks` (`4`, `13`, or `null` for all time; absent is all time) and
`tz` (optional UTC offset in seconds, as `insights_week` takes it; the
daemon's own offset when absent). Any other `weeks` is refused with
`bad_params` and the label `weeks_invalid`, a bad `tz` with `tz-invalid`.
Every trace the contributor has submitted, whatever became of it
(accepted, quarantined, rejected, withdrawn or still pending), from the
history cache, joined to what the counter pass stored about its session
(product owner, 2026-10-29). Gated as `insights_benchmarks` is: off answers
`{"enabled": false, "feed": "counter_pass"}` without opening the store or
making the key; an unreadable store, key or folder-rule read answers
`readable: false` with its fixed reason, and an unreadable history cache
with `history_unreadable`. Read-only, no network, local in a dry-run daemon.

**The join.** A history row's `session_hash` hashes the bytes uploaded,
which the counter store does not keep. The upload queue entry the trace was
uploaded from carries its `submission_id`, adapter and session file, and an
`uploaded` entry is never expired or compacted, so the join outlives
`queue_ttl_days`: history row, then queue entry by `submission_id` (else by
`session_hash` and adapter), then the counter row stored under that
adapter and file. Nothing is guessed: a submission with no queue entry
(`no_queue_entry`), of an adapter the pass does not read
(`source_not_read`), or whose row is gone, aged out of the store's 13
weeks, evicted or not read yet (`no_session_row`), is unmatched, and it is
still counted in every history figure. A row describes the session file as
the pass last read it, so a session continued after upload holds more than
was sent.

A submission from a Never folder, by the history row's project id, its
queue entry's folder or its row's folder, enters no figure; it is counted
in `left_out.never_folder` only. There is no minimum anywhere: one
submitted trace answers every part, with the counts behind each figure.

While enabled and readable the answer is `{enabled, feed, readable,
updated_at, weeks, window_start, window_end, pricing, totals, by_model,
by_model_left_out, by_task, by_task_unknown, code, by_week, by_project,
left_out, traces_total, traces}`:

- `window_start`: RFC 3339, local midnight on the Monday `weeks` local weeks
  back, this week included; `null` for all time. A submission is in the
  window by its `submitted_at`. `window_end` is now.
- `pricing`: `{basis: "api_list", tables: [{table_id, version}]}`.
- Credit is in points as the history stores them, summed and rounded to
  0.001. By History's rule a row with a final figure (0 included) adds it
  to `credit_final` and nothing to `credit_pending`; a row with none adds
  its pending figure.
- A *tally* is `{submitted, accepted, credit_final, credit_pending,
  matched}`.
- `totals`: a tally plus `unmatched`, `by_status` (`accepted`, `pending`,
  `quarantined`, `rejected`, `withdrawn`, `other`, each always present;
  `pending` is the server's `submitted` or `processing`, `withdrawn` is any
  row taken back here or on the web), `by_outcome_reason` (the server's
  credit outcome label to its count, e.g. `policy_mismatch`,
  `novelty_failed`, `duplicate`), and `unmatched_by_reason`
  (`no_queue_entry`, `source_not_read`, `no_session_row`).
- *Edit counts* are `edits_known`, `edits_kept_known`,
  `edits_undone_known`, `edits_denied_known`, each beside its own
  `*_partial`, then `lines_added_known`, `lines_removed_known` and
  `lines_partial`. Kept is edits less undone and declined, per session; an
  unknown declined count reads as none declined (as in Benchmarks), so a
  session whose edits were never put to the person leaves
  `edits_denied_partial` true but kept known. *Spend* is
  `usd_micros_known`, `usd_partial`, `priced_sessions`,
  `unpriced_sessions` and `near_ai_sessions`: API list prices over the
  session's per-turn series; a session any of whose usage went through
  NEAR AI (a route tally, with the ledger feed on) is not list-priced and
  counts in `near_ai_sessions`.
- `by_model`: matched sessions by the normalized declared label serving a
  strict majority of the session's turns, most submitted first: `{label,
  tool}`, a tally, spend, edit counts and `tasks` (task key to count).
  `by_model_left_out`: `{unmatched, mixed_models, no_model}`.
- `by_task`: always eight tallies, in Benchmarks' order and by its
  `bench_category` rule (`bug_fix`, `feature`, `refactor`, `tests`,
  `docs`, `understand`, `review`, `setup`), each with its `key`; the
  person's own task label wins. `by_task_unknown`: the tally of submissions
  with no task (unmatched, or stored without facts).
- `code`: over matched sessions: `sessions`, `sessions_with_files`,
  `files` (`{source, test, doc, config, total}`, distinct edited files per
  extension class, summed), `files_partial`, edit counts and spend. Never a
  path or a file name.
- `by_week`: a tally per local week, `{week_start}` a `YYYY-MM-DD` Monday,
  oldest first, every week from the window's first (all time: the earliest
  submission's, at most 520 weeks) to this one, empty weeks included.
- `by_project`: a tally per History project label, `{label}`, most
  submitted first.
- `traces_total` and `traces`: one row per submission, newest first, at most
  500: `{submission_id, submitted_at, project_label, source, status,
  credit_points_pending, credit_points_final, credit_outcome_reason,
  matched, unmatched_reason, tool, model, mixed_models, task, files, edits,
  edits_kept, edits_undone, edits_denied, usd_micros, near_ai}`.
  `submission_id` is the reference History rows already carry; `source` is
  the adapter name History shows; every session figure is `null` when
  unmatched or unknown, never zero.

No path, file name, session ID or hash, project key or id, prompt or
command crosses; the one digest is a price table's `table_id`.

### `set_settings`

Takes a JSON object whose top-level keys must come from
`quiescence_secs`, `digest_interval_secs`, `digest_schedule`,
`approval_hold_secs`,
`local_notifications`, `claude_root`, `codex_root`, `claude_source`,
`codex_source`, `gemini_source`, `cline_source`, `opencode_source`,
`antigravity_source`, `trajectory_source`, `ironwire`,
`ironwire_attested_bodies`, `private_inference`,
`private_inference_offer_seen`, `scrub_check`, `suggestions_enabled`,
`settlement_estimate_enabled`, `missions_enabled`, `notifications_enabled`,
`menu_bar_mark_enabled`, `notify`,
`verdicts_offer_pending`, `idle_offer_pending`,
`max_uploads_per_day` and `max_bytes_per_day` (retired: accepted and
ignored, see below), `insights_ledger_feed`,
`insights_context_threshold`, `insights_counter_pass`,
`insights_recap_card_enabled`, `subscription_usage_codex_enabled`, `subscription_usage_claude_on`, `subscription_usage_gemini_on`, `subscription_usage_claude_enabled`, `managed_terminal`, `managed_favorite_models`, `managed_cli_options`, `managed_folder_settings`, `chat_tool_folders` --
a key this method does
not recognize is
refused outright (`bad_params` / `settings-unknown-field`), not silently
ignored, so a caller that mistypes a key gets a definite signal rather than
a daemon that quietly kept the old value. A recognized key holding the
wrong JSON type returns `bad_params` / `settings-invalid-value`; an empty
object returns `bad_params` / `no-known-setting-supplied`.

`digest_schedule` picks when the digest fires: `{"mode":"interval"}` (the
default, unchanged from before this key existed -- one digest every
`digest_interval_secs`) or `{"mode":"evening","hour":H}` for one digest a
day at local hour `H` (0-23; omitted, it defaults to 18, i.e. 18:00 local).
"Local" is computed in the contributor's own timezone (`chrono::Local` on
the daemon's host), handling DST transitions and a missed window: an
evening the daemon was asleep or unreachable through still fires once, at
the next opportunity (a laptop that sleeps from 17:30 and wakes at 07:00
fires at 07:00), never once per missed day. The first digest after
switching to `evening` waits for that day's hour. A last-digest time in the
future (the clock was moved backwards) is treated as stale on either
schedule rather than holding digests off. `hour` outside `0..=23` is
`bad_params` / `settings-invalid-value` from `set_settings`; read from a
settings file, it falls back to `interval` with a label-only log line. Either mode keeps "only with
something to say" unchanged (see the `digest_due` event, under "Events"
below): a digest with nothing pending and nothing contributed since the
last one never fires, on either schedule. This is open decision #5 on issue
#1118; both schedules ship rather than picking one, so the choice is a
setting rather than a release cliff.

`suggestions_enabled` (boolean, default `true`) switches the in-app
suggestions -- the suggestion cards on Traces and History, the menu-bar panel
row and the menu-bar mark -- on or off. It is the same setting `set_suggestions_enabled` writes,
and a change by either route publishes `status_changed`, because
`status.nudge` reads it. See ["`status.nudge`"](#statusnudge).

`settlement_estimate_enabled` (boolean, default `true`; a settings file
written before the key existed loads `true`) is the settlement estimate's
switch, "Estimate what traces on this Mac are worth". Off stops any scan in
progress, deletes the estimate's feature cache, and drops
`status.settlement_estimate`, publishing `settlement_estimate_changed` when
it was present; on again starts a full scan. The estimate is made on this
Mac and sends nothing about a trace anywhere. Any other JSON type is
`bad_params` / `settings-invalid-value`.

`missions_enabled` (boolean, default `false`; a settings file written
before the key existed loads `false`) shows or hides missions (owner
decision 2026-10-16: hidden for now). No shell offers a Settings row for it;
it is set only through `set_settings`, and read back from `get_settings`.
Off, the daemon does not fetch `GET /v1/activity-missions` and empties the
catalogue it holds, so `status.nudge.mission_fit`,
`status.idle_sessions.mission_fit`, `list_pending[].mission_fit` and the
digest's idle mission clause are all absent; and `mission_catalogue`,
`activity_missions_catalogue`, `activity_missions_status` and
`mission_matches` are refused with `unavailable` / `missions-disabled`. The
local mission-draft inbox is a C ABI function (`tc_mission_drafts_call`),
not an IPC method, and does not consult the daemon; a shell hides it by
this switch. On restores the
behaviour from before the switch existed. A change publishes
`status_changed`. Any other JSON type is `bad_params` /
`settings-invalid-value`.

`notifications_enabled`, `menu_bar_mark_enabled`, `notify`,
`verdicts_offer_pending` and `idle_offer_pending` are the notification
settings; see ["Notification settings"](#notification-settings) for their
defaults and refusals.

`managed_terminal` (string) is the terminal app a managed session opens
in, one of this platform's ids and nothing else: on macOS `terminal`
(the default), `ghostty`, `iterm2`, `kitty`, `wezterm`, `alacritty`, `warp`
or `rex`; on Windows `windows_terminal` (the default) or `powershell`; on Linux
`gnome_terminal` (the default), `ptyxis`, `konsole`, `xfce4_terminal`,
`ghostty`, `kitty`, `wezterm`, `alacritty`, `foot` or `terminator`. Another
platform's id is refused like any other. Any other
value, `null` included, is `bad_params` / `settings-invalid-value`; no app name, path or command is ever accepted. A
settings file holding a value this build does not know loads it as
unrecognized: `managed_snapshot` then reports no `terminal_current` and no
`terminal_destination`, a launch is refused, and nothing falls back to
the default. While `managed_terminal_chosen` is false and the default is
not installed, the first installed app in picker order stands in for it,
in the snapshot, a launch and tool setup alike; nothing is saved, and a
terminal the person chose is never replaced. `set_managed_terminal` writes
the same setting. The managed snapshot's `capabilities` carries
`terminal_current` (the id a launch opens: the chosen one, the stand-in
above, or `null`), `terminal_choices` (`[{id, name}]` of the offered apps found on
this computer; empty under Flatpak), `terminal_destination` (the
chosen app's name: where tool setup opens, and what the install and update
hints and the picker name) and `launch_destination` (where a session opens:
the chosen app's name, or "herdr" while `managed_herdr` is on; `null`
whenever `terminal_destination` is). A launch whose chosen app was not found
is refused with `managed-terminal-not-found`. A shell fills `{destination}`
and a launch refusal's `{terminal}` from `launch_destination`, and a tool
setup refusal's `{terminal}` from `terminal_destination`; from a daemon
that sends no `launch_destination`, `terminal_destination` serves for both.

`managed_herdr` (boolean, default `false`) is "Group sessions in herdr":
managed sessions open as tabs of herdr's "NEAR AI Gateway" workspace, with
`managed_terminal` hosting herdr when no herdr client is running (see
`docs/managed-sessions.md`). Anything that is not a boolean is `bad_params`
/ `settings-invalid-value`; `set_managed_herdr` writes the same setting. The
managed snapshot's `capabilities` carries `herdr_available` (herdr was found
and a terminal can host it) and `herdr_grouping` (the setting). With the
setting on, `managed_terminal_launch` answers `destination: "herdr"`,
`launch_destination` is "herdr" (so a launch refusal names herdr, while
`terminal_destination` stays the chosen terminal), and a launch
with no herdr found, or with herdr not answering within 10 s, is refused with
`managed-terminal-not-found`. Something at herdr's socket path this account
cannot trust is refused with `managed-herdr-socket-untrusted`. A herdr older
than socket protocol 22 is refused with `managed-unsupported-version`.

The managed snapshot's `capabilities.daemon_on_host` (boolean) is `true`
when the answering daemon runs outside a Flatpak sandbox. A Flatpak window
attached to the host daemon over the host link
(`$XDG_RUNTIME_DIR/trace-commons/daemon.sock`, see
`docs/superpowers/specs/2026-11-17-linux-flatpak-host-daemon-design.md`)
reads it; a daemon that omits it is treated as `false`. It gates nothing:
Launch still follows `terminal_launch`, which the daemon computes from its
own environment. The host link speaks this same contract and version; each
connection must come from the daemon's own uid (`SO_PEERCRED`).

`hello`'s `service_level` is how a shell tells a background service that is
too old for it: `daemon::service::MIN_SERVICE_LEVEL` is the shell's minimum,
and an absent level is below every minimum. The daemon reports no build
version on the wire, and none is added: a shell compares what it needs, not
release numbers.

With `managed_terminal` set to `rex`, a launch whose Rex app does not connect
within 10 s is refused with `managed-rex-not-ready`, and one whose `rex`
call fails or gives nothing before the tab is opened with
`managed-terminal-call-failed` (shells show the general failure line); a
reply this build cannot read is `managed-unsupported-version`. Each of these
comes before the ticket is sent and releases the launch.

`managed_favorite_models` (object) stars or unstars NEAR AI models for the
Launch sheet's model picker, merging like `notify`: `{"<model id>": true}`
stars an id, `false` unstars it, and omitted ids stay. An id must be
non-empty, at most 256 UTF-8 bytes, and free of whitespace and control
characters; a value that is not a boolean, a bad id, or a patch that grows
the list past 32 entries refuses the whole patch with `bad_params` /
`settings-invalid-value`. A favorite NEAR AI stopped listing still counts
toward the 32, but a removal is never refused for the bound.
`set_settings` does not check that NEAR AI offers the id;
`managed_model_favorite_set` does, and is what shells call. The settings
answer carries the stored list as `managed_favorite_models` (`[string]`, in no
particular order).

`managed_cli_options` (object) updates saved CLI options for new managed coding
sessions. Accepted keys are `claude`, `codex` and `opencode`, with string values.
Omitted agents retain their current values; an empty string resets one agent.
Each value is limited to 16384 UTF-8 bytes and validated with the managed launcher’s
quote parser and reserved-option rules. Arguments are passed directly without
shell evaluation. Invalid quoting or reserved overrides return the fixed
`managed-cli-options-invalid` label; unknown agents and non-string values return
`settings-invalid-value`. Preview uses identical validation without writing.
The UI and `config schema/show/preview/apply` use this same persisted field.
Existing sessions and sign-in commands are unaffected. Successful changes advance
the managed snapshot revision and publish `managed_changed`.

`managed_folder_settings` is a list of profiles keyed by canonical `cwd` and
`tool` (`claude`, `codex`, `opencode`). Each supplied entry replaces that pair's
`model` (string or null), `collect_traces` (boolean) and `cli_options` (string);
omitted pairs retain their profiles. `reset: true` deletes only the named pair.
The folder must be an existing absolute directory; symlinks resolve to the same
profile. Account fields are refused. `config schema/show/preview/apply` and the
native launch dialogs share this setting and validation.

The managed snapshot advertises `capabilities.folder_settings: true`; older
daemons omit it. New managed coding launches remember their prepared choices;
replayed requests and sign-in commands do not change preferences. The optional
`managed_launch_prepare.cli_options` selects an explicit folder override;
an empty string is an explicit reset to no arguments. If omitted, a remembered
folder override takes precedence over global agent CLI options. Model and
collection choices are restored into the UI/CLI before preparation, retaining
explicit launch overrides. A folder profile never chooses or changes an account.

Trace collection opts in only this managed session after exit and feeds the
existing review/contribution pipeline. It does not authorize an upload. Native
agent logs remain local even when collection is off; ordinary watched source
folders retain their existing policies.

#### Notification settings

Additive (nudge A2). All of them are settings about this Mac: `unenroll`
keeps them. `get_settings` reports them as stored.

- `notifications_enabled` (boolean, default `true`): "Notifications from
  Trace Commons", the master switch over the digest and every
  re-engagement kind. The OS permission is a separate, outer switch. This is
  not `local_notifications`, which only says whether the daemon itself
  renders.
- `menu_bar_mark_enabled` (boolean, default `true`, DRAFT, owner decision
  19): the menu-bar news mark and the idle halo. Separate from every
  notification switch.
- `share_usage_data` (boolean, default `true`, DRAFT, NEEDS APPROVAL
  2026-11-04): "Share anonymous usage data". Weekly counts of the events in
  `record_usage_event`, with an anonymous random install id, kept and sent
  only while the commons' `GET /v1/public/usage-region` places this
  computer's IP address in the United States. Off deletes the unsent counts
  and the install id at the next daemon pass; on again makes a new id.
- `notify` (object): one boolean per kind -- `digest` (N0, default `true`),
  `idle_sessions` (N1), `verdicts_landed` (N2), `weekly_recap` (N3, default
  `false`, held for the gamification ruling), `insights_tip` (N4, default
  `false`, owner decision 25) and `settlement_estimate` (N5, default `true`,
  DRAFT, NEEDS APPROVAL). One switch governs both the sentence folded
  into a due digest and the standalone notification. Revision 2's
  `digest_enabled` is `notify.digest`; there is no `digest_extras_enabled`.
  A key this daemon does not know (a later kind written by a newer build)
  is kept on load and save, so an older daemon does not drop it.
- `verdicts_offer_pending`, `idle_offer_pending` (boolean, absent when
  false): the one-time History-card and Traces-card offers for an install
  that existed before the two kinds.

**New installs and upgrades.** With no settings file, the install is new:
`idle_sessions` and `verdicts_landed` are `true` (DRAFT, owner decisions 7
and 3) and no offer is pending -- unless the project policy says the install
is old (a policy written before the Scrub check default that holds a folder,
in any mode). Such an install is upgraded as below, and daemon startup writes
the settings file so the next start keeps the answer. A settings file that does not hold
`notify.verdicts_landed` (or holds `null`) is an install that predates the
kind: it loads with the kind `false` and `verdicts_offer_pending: true`, and
likewise `idle_sessions` with `idle_offer_pending: true` -- decided per
kind, so nothing is switched on silently (constraint 12). The answer is
kept in memory and written by the next save; until then every load decides
it the same way.

**Writing.** `set_settings` takes `notify` as a partial object
(`{"notify": {"verdicts_landed": true}}`); every key must be one of the five
kinds (`bad_params` / `settings-unknown-notify-kind` otherwise) and every
value a boolean (`bad_params` / `settings-invalid-value`), and a refused
object changes nothing. Setting `verdicts_landed` or `idle_sessions`
either way clears that kind's offer marker: the person has answered. The
markers can also be cleared directly (`{"verdicts_offer_pending": false}`),
for an offer dismissed without an answer, such as a denied OS permission.
`set_menu_bar_mark_enabled {on}`, `set_notifications_enabled {on}` and
`set_notify_kind {kind, on}` write through `set_settings`. They refuse a
missing or non-boolean `on` with `bad_params` / `on-required`, and
`set_notify_kind` refuses a missing or non-string `kind` with `bad_params` /
`notify-kind-required` and a kind outside the five with `bad_params` /
`notify-kind-unrecognized`. A refusal writes and publishes nothing. Any
route publishes `status_changed` when one of these values changes, and
nothing when the value written is the one already stored.

**What reads them.** As of A2, nothing changes behaviour: the digest still
posts as before. The digest (`notifications_enabled`, `notify.digest`), the
news mark (`menu_bar_mark_enabled`) and the re-engagement arbiter (every
kind) read them as those slices land. The daemon state file also gains an
attention log (kind label, route and time per announcement, pruned to 8
days) and a last-notified time, both cleared by `unenroll`; neither is on
the wire.

`opencode_source` takes `{"mode":"watch","path":"/chosen/export-directory"}`,
`{"mode":"off"}`, or `null`; absent, null, and Off construct no adapter, including
when older settings load. Watch reads direct `.json` children exported with
`opencode export SESSION_ID` without scanning OpenCode's database; the
[qualification report](superpowers/reports/2026-09-07-opencode-export-qualification.md)
records version support and routing limits, and the declaration grants neither
body capture nor remote submission.

`trajectory_source` takes the same three values for a folder of exported
trajectory files (a Letta Trajectory export, for example). Absent, null and
Off add no folder; Watch reads its direct `.json`/`.jsonl` children with the
strict trajectory reader alongside the staging folder. It is not part of the
claude/codex start gate, `get_settings` reports only
`trajectory_source_mode`, never the path, and a session found there is never
armed for automatic upload: it always waits for a person.

See "The `trajectory_source` declaration", below.

`approval_hold_secs` takes a non-negative integer no greater than 300
(five minutes): how long an approval is
held before the uploader will touch it, which sets the duration of the
contributor's undo; the default is 10, while `0` disables the hold and makes `approve` report
`hold_until: null` so a client knows to offer no undo. It is read at each
upload pass, so a change applies to approvals already sitting in the queue,
and a shortened hold can release an entry a client is still counting down
for -- treat the `hold_until` from `approve` as authoritative for the
approval it accompanied, and do not change this setting mid-countdown. A
value outside `0..=300` is `bad_params` / `settings-invalid-value`.

`quiescence_secs` and `digest_interval_secs` are likewise bounded, not open
`u64` fields: `quiescence_secs` to `0..=14_400` (zero is meaningful -- a
session counts as finished the instant it stops growing -- and 14,400
seconds is four hours, past which "done" never realistically arrives for a
session still being written) and `digest_interval_secs` to `3_600..=86_400`
(one hour to one day). Each used to accept any value, with only the Tauri
shell's own command layer clamping before the call ever reached
`set_settings`; a raw caller had no such floor. Both are now validated in
`apply_settings_object` itself, so every caller gets the same bound with the
same label-only `settings-invalid-value` the other numeric fields already
use.

Every numeric field's exact bounds -- `quiescence_secs`, `approval_hold_secs`
and `digest_interval_secs`, all in
the unit `set_settings` itself stores and validates (seconds, never
a shell's own minute/hour/megabyte control granularity) -- are available
without guessing or hard-coding a second copy: the C ABI's
`tc_settings_ranges_json` returns them as one JSON object, so a shell can
draw its controls' bounds from the same numbers this method enforces.

`ironwire`'s `{"mode":"watch","port":P,"token_dir":D}` now validates `P` and
`D` with the same floor `probe_routing` holds: `port` must be non-zero (`0` is
the ask-the-kernel sentinel, never a port a proxy actually listens on,
`bad_params` / `settings-invalid-value` -- more precisely
`routing-port-invalid`), and `token_dir`, when present and non-empty, must be
an absolute path (`routing-token-dir-must-be-absolute`); an empty `token_dir`
is treated as absent. The two differ in two labelled ways a shell should
know: `probe_routing` refuses port `0` as `port-invalid` (not
`routing-port-invalid`), and refuses an empty `token_dir` as
`token-dir-invalid` rather than treating it as absent, because a probe that
fell through to the environment would answer about a path the caller did
not ask about. A relative `token_dir` is refused by both, with
`routing-token-dir-must-be-absolute`. Before this, only the Tauri shell's own command layer
refused these two shapes -- a raw `set_settings` caller (another shell, or a
future one) had no such floor and could persist a declaration nothing would
ever actually route through.

`claude_root` and `codex_root` each take a JSON string (a filesystem path
from the root) or `null` (clear the override, falling back to the
conventional per-user location); setting either here only takes effect from
the daemon's *next* supervisor tick onward -- the tick already scheduled or
in flight when this call returns has already read the old value. A relative
or empty path is `bad_params` / `settings-invalid-value` and changes
nothing, as is a relative or empty `path` in a `watch` declaration for any
`*_source` key: it would be read against whatever directory the daemon was
started in. From the CLI, `daemon settings --set claude_root=` (an empty
value) sends `null` and clears the folder; the same holds for `codex_root`.

A folder declared for Claude Code or Codex (by `*_root` or `*_source`) that
is the tool's home -- it holds a real `projects` (Claude Code) or `sessions`
(Codex) folder, not a symlink -- is read at that store folder, even while
the store is empty. The mapping is applied when the declaration is set,
when the settings load, and on every pass, so a home declared before its
store existed is read at the store once the store is made.

A caller that needs the
watcher to scan a non-default location from the very first tick -- most
importantly a native host embedding the daemon via the C ABI, or a test
harness that must never scan the real `~/.claude`/`~/.codex` -- cannot get
that through `set_settings`, since it only works on an already-running
daemon and the first tick fires immediately on start. That is what the C
ABI's `tc_daemon_start_with_settings` is for: it applies the same object
this method validates, but before starting the daemon, so the first tick
already observes the override; see `include/trace_commons.h`.

`ironwire_attested_bodies` takes a boolean, and it is a **second, separate
answer from `ironwire`** rather than a detail of it; `ironwire` declares a
local inference proxy whose ledger the daemon may read: metadata about model
calls -- how many, what they cost, which backend served them. This key says
that the final call's verbatim request and response bodies -- the
contributor's own prompt, in the clear -- may additionally be carried to a
configured redaction witness, which verifies an inference receipt against
them inside its enclave, strips them, and certifies what is left; declaring
the proxy therefore never switches this on: cost attribution is not consent
to send a prompt, and a client that sets `ironwire` alone gets routing
telemetry and no bodies.

Default `false`, and a settings file written before this key existed loads
with it off; turning it on moves the approval fingerprint, so approvals
already given are re-asked rather than honoured under the new terms. The
directory read is not configurable and is not this key: it is
`bodies/` inside whichever proxy home the control token resolved in, so the
body store and the ledger always belong to the same proxy; with no proxy
declared, with the proxy declared off, or with no witness configured,
setting this changes nothing that leaves the machine.

`private_inference` takes a boolean and asks this daemon to host the proxy.
An explicit `ironwire` declaration still controls metadata precedence; without
one, accepted hosting opt-in supplies metadata from the owned proxy, as described
under `routing`. Body collection stays separate. With hosting enabled, the daemon starts IronWire in its own process,
using `$IRONWIRE_HOME`, else `~/.ironwire`, as its home, so the `ironwire`
CLI and the existing ledger reader see the same ledger, token and pointer
they always did.

Default `false`, and a settings file written before this key existed loads
with it off. Nothing turns it on by discovery: a pointer on disk means
someone else is running IronWire, which is a different fact from the
contributor asking this daemon to. Turning it on repoints no agent -- which
tools route through IronWire stays a per-tool declaration -- and turning it
off stops only the instance this daemon started.

**What turning it on exposes.** Until this key, a running daemon bound one
thing: its own IPC socket or named pipe, guarded by the 0700 state directory
on unix and by the pipe DACL on Windows. With the switch on it also binds
IronWire's loopback listener, and that listener is not the same shape of
thing. IronWire's *control* API is token-gated -- a caller needs the token
file out of the proxy home -- but the *inference* path is not: any process
running as any user who can reach `127.0.0.1` on that port can send
inference requests through it, and they are billed and authenticated with
whatever upstream credentials the proxy home is configured with. On a
single-user desktop that is the contributor's own software; on a shared or
multi-user machine it is anyone with a local shell. Enabling it also starts
IronWire's own background work, including catalogue discovery, which makes
network calls the daemon did not previously make.

This is why the default is off and why nothing turns it on by discovery. A
client offering the switch should say plainly what it turns on, rather than
presenting it as a performance or privacy toggle alone.

What actually happened is reported separately, as `private_inference_state`
on `get_settings`, `set_settings` and `status`. It is an object,
`{"state": <label>, "port": <number or null>}`, with these labels:

| `state` | meaning | `port` |
|---|---|---|
| `off` | the switch is off, this daemon owns no proxy and nothing is bound | `null` |
| `stopping` | retained shutdown is awaiting outstanding startup, calls or cleanup; the requested switch may already be off | last owned port, or `null` before binding |
| `running` | this daemon's proxy is serving and has a backend registered | the bound port |
| `running_no_backends` | this daemon's proxy is serving but no backend is configured, so nothing will route through it | the bound port |
| `running_elsewhere` | a loopback discovery pointer responds, or the exclusive home lock is held; nothing was bound or stopped, and readiness is not established | the published port, or requested port when the lock owner has not published one |
| `port_in_use` | something that is not this daemon's proxy holds the port | `null` |
| `start_failed` | the proxy refused to start for any other reason | `null` |
| `crashed` | startup, serving, or cleanup failed; release of owned resources may be unconfirmed | `null` |

Turning hosting off persists the request before stopping the owned proxy. The
reply may report `stopping` while requests drain; it does not mean the listener,
pointer, or home lock has been released. A new on request waits for that cleanup
before another listener can start. Daemon termination prevents any later restart
and waits up to five seconds for cleanup, including waiting for a startup already
in progress. On expiry the retained cleanup continues while the runtime lives;
process exit or runtime destruction can interrupt remaining streams. Closing or
dropping the embedded daemon requests cleanup without blocking synchronously.
Drop-based cleanup requires unwinding; a `panic=abort` build terminates the
process instead and cannot finish in-flight requests.

Existing-instance discovery has two fixed bounds:

- Read at most 64 KiB from an opened regular pointer file.
- Probe only the fixed IPv4 loopback health path.

Accepted hosts are `127.0.0.1` and `localhost`; an IPv6-only pointer is not
discovered through an unrelated IPv4 port, while URL-shape restrictions add
defense in depth because the request URL is constructed from the validated port.

Platform checks differ:

- On supported Unix targets, the opened object must match the checked
  device/inode and effective-user owner, remain unwritable by others, and use
  no-follow/nonblocking flags so a replacement symlink or FIFO cannot bypass
  the check or block the open.
- Windows checks regular-file/reparse shape on the opened handle. This check
  supplies neither a DACL nor a Unix ownership guarantee.

Advisory discovery fails closed on Unix targets other than shipped macOS and
Linux x86_64/aarch64. The probe sends no token,
ignores environment proxies, and never follows redirects. A successful health
response is advisory: it conservatively avoids takeover but does not authenticate
the endpoint. The exclusive home lock remains authoritative when starting.

`running_no_backends` is deliberately not `running`: the proxy answers its
health endpoint and no inference can pass through it, so a client that
rendered it as running would show a green light over a proxy that cannot
work. `crashed` is sticky until the switch is turned off and on again,
rather than restarting every poll tick, so a proxy that cannot stay up is
visible instead of flickering. If startup or shutdown lost its completion
signal, Off does not claim cleanup succeeded. A newly accepted off/on cycle may
retry through IronWire's exclusive home lock; only a successful start clears
that uncertainty. If the prior owner still holds the lock, the failure remains
visible and no second proxy is started.

The shells distinguish an absent or empty status from a nonempty state label
this build does not recognize. The former says the daemon does not report
model-call status (including older daemons); the latter says the state is
unavailable. Neither proves `off`. `stopping` uses the Held tone until the
retained-shutdown producer confirms cleanup; a port alone is metadata, not
proof that calls can be answered.

The companion C ABI copy payload (`tc_private_inference_copy`, not a daemon
settings key) supplies the fixed string fields for the destination, the proxy
state, the harness rows and the credential row:

- `destination`, `subtitle`;
- `offer_title`, `offer_what`, `offer_exposure`, `offer_no_repoint`,
  `offer_accept`, `offer_decline`, `offer_asked_once`;
- `settings_title`, `settings_toggle`, `settings_applies_at_once`;
- `state_off`, `state_unreported`, `state_unknown`, `state_stopping`,
  `state_running`, `state_running_no_backends`,
  `state_running_answered_elsewhere`, `state_running_destination_unknown`,
  `state_running_elsewhere`,
  `state_port_in_use`, `state_start_failed`, `state_crashed`;
- `write_unconfirmed`;
- `settings_moved`, `tray_turn_off`, `tray_open_to_turn_on`;
- `harnesses_title`, `harnesses_what`, `harnesses_spend_scope`,
  `harnesses_none_found`;
- `harness_not_connected`, `harness_connected_nothing_seen`,
  `harness_answering`;
- `harness_connect`, `harness_disconnect`;
- `harness_preview_title`, `harness_preview_confirm`,
  `harness_preview_cancel`;
- `harness_slot_taken`, `harness_needs_restart`,
  `harness_unreadable_config`;
- `harness_not_installed`;
- `harness_plan_nothing_to_change`, `harness_plan_entry_unusable`,
  `harness_plan_no_config_path`;
- `credential_title`, `credential_what`, `credential_cost`;
- `credential_obtain`, `credential_cancel`, `credential_forget`,
  `credential_forget_explains`, `credential_forget_not_revoked`,
  `near_ai_still_signed_in`,
  `credential_migrate`,
  `credential_migrate_explains`;
- `credential_absent`, `credential_obtaining`, `credential_failed`,
  `credential_cancelled`, `credential_present`, `credential_unknown`,
  `credential_unreported`.

**Those are the fields for those rows, and not the whole payload.** The
payload also carries a sentence for every state of every per-state family --
the queue entry's `eligibility_*` and `attestation_*` sentences among them --
and each family is written down in the section for the field it describes
rather than repeated here. It grows a set whenever a family is added, and
the list above is not extended when that happens. So do not read that list as
an inventory of the payload: a key's absence from it is not evidence the key
does not exist. The place that settles the question is `private_inference_copy`
in `trace-commons-contributor`, whose `every_sentence_arrives_finished` pins
the payload's field count and is what a shell's decoder is checked against.
This document deliberately does not repeat that number: a count copied into
prose goes stale in silence, and the test does not.

### The `trajectory_source` declaration

```json
{ "method": "set_settings", "params": { "trajectory_source": { "mode": "watch", "path": "/chosen/exports" } } }
```

"Add your tool" (#1030's Tools step) lets a person point at a folder of
exported traces -- a Letta Trajectory export, for example -- that no parsed
tool's layout matches. `trajectory_source` declares it:

- `{"mode":"watch","path":"..."}` reads the folder's direct `.json` and
  `.jsonl` children with the strict trajectory reader, the one that reads the
  staging folder, as one `trajectory` source covering both. No new parser is
  involved.
- `{"mode":"off"}`, `null`, or the key absent add no folder. Settings
  written before this key existed load as absent, so an upgrade reads no new
  folder.
- Any other value -- a bare path string, an unknown mode -- is `bad_params`
  / `settings-invalid-value`, as for the other `*_source` keys. So is a
  `watch` path that names no particular folder: a relative or empty path,
  the root, or the home directory itself.

A file in the folder is read whole only up to 64 MB, the budget of the
adapters that parse a whole JSON document (the Claude Code and Codex
adapters read up to 512 MiB); a larger one is refused from its size alone and raises the
`session-too-large` health label. Discovery follows no symlinked entry.

`get_settings` reports `trajectory_source_mode` (`unset`, `off` or `watch`)
and never the path; no response, log line or audit row carries it. A shell
shows the folder as a Watched folders row of its own while the mode is
`watch` or `off`, in the words of `tc_source_settings_copy`'s `trajectory`
object -- its exports always wait for a person -- with an off switch that
writes `{"mode":"off"}`.

A session found there that is waiting in a folder on Automatic counts as a
decision owed (`status.decisions_owed`), and it never arms a folder under
the automatic grant.

The declaration is not part of the claude/codex start gate: a daemon with
only a trajectory folder declared has not declared its roots.

**A session found there is never armed for automatic upload.** It always
waits for a person, in a folder on Automatic too, under the same rule as a
staged trajectory: a trajectory there is an export somebody added, not a
watched agent store, and sending it on first sight could send something the
person does not remember adding. The rule is on the adapter, so it holds for
a file dropped in by hand as well as for one that names its own source. It
can be approved one by one, or chosen in `include_past_sessions`.

### Contribution eligibility

Queue entries carry two additive fields. They appear on **every** surface that
hands a client an entry object -- `list_pending`, the `snapshot` event, and
the `entry` object both `preview` responses carry (the async-dispatch one and
the built card) -- and on no other, because `entry_value` is the only thing
that serialises a queue entry and those are all of its callers.

`approve` and
the `preview_ready` event do not carry an entry object at all; they carry an
`entry_id`. A client MUST NOT reconstruct eligibility from an entry it cached
from some other path.

| Field | Meaning |
|---|---|
| `eligibility` | `eligible` \| `ineligible_permanent` \| `ineligible_configuration` \| `unknown` \| `status_unavailable` |
| `eligibility_reason` | a stable label naming why, or absent |

**`eligibility` is ABSENT -- not `unknown`, not null -- whenever the
contributor is admitted on an invite** rather than on evidence, i.e. whenever
`admission_evidence_required` is false or could not be read. An invited
contributor has no eligibility question: everything in their queue is
contributable, which is why this whole surface stayed invisible for so long.
A field answering a question they do not have would put three shells to work
rendering a caveat on work that carries none. A client MUST test for the key,
never read a missing key as a state.

Show every session. Offer only the eligible ones. Hiding a contributor's own
work is its own dishonesty and makes the app look as though it had not
noticed files the contributor knows it can see. An ineligible row is present,
not offered, and carries its reason.

| `eligibility` | Means | Sentence | Control a shell may offer |
|---|---|---|---|
| `eligible` | the cheap checks pass and the marked call is here | `eligibility_eligible` | contribute |
| `ineligible_permanent` | nothing the contributor changes will alter this | `eligibility_ineligible_permanent` | **none** |
| `ineligible_configuration` | this session stays ineligible; a setting decides future ones | `eligibility_ineligible_configuration` | **none** |
| `unknown` | not evaluated | `eligibility_unknown` | **none** |
| `status_unavailable` | recorded as ineligible, but ingest has not answered whether it admits this account without per-session evidence (no usable account session, or a failed status read). Published only, never stored, and carries no `eligibility_reason` | "Status unavailable." | **none** |
| anything else | the state could not be read | `eligibility_unknown` | **none** |

The sentence, the tone and the control come from the shared Rust tables --
`tc_contribution_eligibility_line`, `tc_contribution_eligibility_tone` and
`tc_contribution_eligibility_control` -- never from shell-authored branching
on a variant name, and a shell must not recover any of the three by reading
another. `TC_CONTRIBUTION_CONTROL_NONE` (50) and
`TC_CONTRIBUTION_CONTROL_CONTRIBUTE` (51) are the control values.

**An unrecognised state must not borrow an ineligibility sentence.** A state
this build cannot read is not evidence about a contributor's session, and
saying it is would stop them offering work that is fine. Every shell carries
a test for this.

A shell does not have to apply this rule to a group control itself. Ask for
the project and the daemon returns the honest subset; `list_projects` carries
`contributable_count` so the button can name it before the press. See "What
`approve` reports".

`eligible` is a well-founded expectation and not a guarantee. The cheap
checks -- the ones a list may run -- are answered here; the expensive ones,
which need every captured body read back and hashed, still run at submit. The
server decides admission either way, and if this answer and the server's
decision disagree, **the server is right**. When a submission is refused for
an admission reason the daemon writes the refusal back into the row, so a row
that was `eligible` stops saying so. A list that changes while it is being
read is the cost of that, and it is also just what happened.

`eligibility_reason` is absent on an `eligible` entry -- there is nothing to
explain -- and is one of these otherwise. Render each through
`tc_contribution_eligibility_reason_line`, which answers the **empty string**
for a label this build does not know; render nothing for an empty string
rather than guessing.

The two unknown-handling rules are deliberately different, and the difference
is not an inconsistency. An unrecognised **state** degrades to a sentence
because the row still has to say something -- it is on screen, a contributor
is reading it, and silence there would leave them to infer a state from an
empty space. An unrecognised **reason** has nothing honest to say: the state
sentence beside it has already carried the fact, and a sentence invented for a
label this build does not know would add a detail nobody established. Silence
beats a guess exactly where something true has already been said.

| `eligibility_reason` | Sentence | Usually seen with |
|---|---|---|
| `no_inference_call` | `eligibility_reason_no_call` | `ineligible_permanent` |
| `capture_off` | `eligibility_reason_capture_off` | `ineligible_configuration` |
| `digest_absent` | `eligibility_reason_digest_absent` | `ineligible_permanent` |
| `upstream_id_absent` | `eligibility_reason_upstream_id_absent` | `ineligible_permanent` |
| `digest_mismatch` | `eligibility_reason_digest_mismatch` | `ineligible_permanent` |
| `reference_malformed` | `eligibility_reason_reference_malformed` | `ineligible_permanent` |
| `bodies_unreadable` | `eligibility_reason_bodies_unreadable` | `ineligible_permanent` |
| `body_not_utf8` | `eligibility_reason_body_not_utf8` | `ineligible_permanent` |
| `body_too_large` | `eligibility_reason_body_too_large` | `ineligible_permanent` |
| `evidence_capture_off` | `eligibility_reason_evidence_capture_off` | `ineligible_configuration` |
| `marker_absent` | `eligibility_reason_marker_absent` | `ineligible_permanent` |
| `request_malformed` | `eligibility_reason_request_malformed` | `ineligible_permanent` |
| `receipt_unavailable` | `eligibility_reason_receipt_unavailable` | `unknown` |
| `receipt_not_issued` | `eligibility_reason_receipt_not_issued` | `ineligible_permanent` |

Only `ineligible_configuration` names a setting, and it is the only state
painted `TC_PRIVATE_INFERENCE_TONE_ATTENTION`. `no_inference_call` has no
actionable answer for the session the row is about, and advice about the
*next* session is guidance rather than status -- rows stay about their own
session. A permanent ineligibility is `_NEUTRAL` and never `_REFUSED`:
nothing was refused and nothing went wrong.

Both fields are additive; the schema version stays
`trace_commons.daemon.v1_1`, and a client that ignores them behaves exactly
as before.

The seventeen sentences named above are fields of the `private_inference_copy`
payload (`tc_private_inference_copy`), which now carries **97** fields.

### The attestation mark

`eligibility` above answers *may I send this?* -- a permission question, and
one an invited contributor does not have. Underneath it is a second question
every contributor has, all of the time:

> Does this session carry a checkable copy of its last model call?

That is a fact about the trace rather than about anyone's permission, and it
is about to stop being provenance metadata: the credit scoring function is
expected to weight attestations. A contributor who cannot see which of their
sessions carry one cannot act on it, and an app that showed the same
classification to one class of user under a different name would be
withholding a fact that affects what their work is worth.

| Field | Values |
|---|---|
| `attestation` | `attested` \| `unattested_permanent` \| `unattested_configuration` \| `unknown` |
| `attestation_reason` | a stable label naming why not, or absent |

**`attestation` is ALWAYS PRESENT, on every entry, for every contributor.**
The exact opposite of the `eligibility` rule above, and deliberately: there
is no contributor for whom the question does not apply, so the only thing an
absent field could mean is a build too old to answer it. An entry written
before the field existed reports `unknown`, never an unattested mark.

| `attestation` | Means | Sentence | Tone |
|---|---|---|---|
| `attested` | the session carries a checkable copy of its last model call | `attestation_attested` | `_CLEAR` |
| `unattested_permanent` | it does not, and nothing the contributor changes will add one | `attestation_unattested_permanent` | `_NEUTRAL` |
| `unattested_configuration` | it does not; a setting decides whether future ones will | `attestation_unattested_configuration` | `_ATTENTION` |
| `unknown` | not worked out | `attestation_unknown` | `_NEUTRAL` |
| anything else | the mark could not be read | `attestation_unknown` | `_NEUTRAL` |

Sentence and tone come from `tc_contribution_attestation_line` and
`tc_contribution_attestation_tone` -- never from shell-authored branching on
the label.

**There is no control accessor, and that is the contract.** The mark
describes the trace; it offers nothing to press. A shell that drew a button
from it would be inventing an action out of a description. Whether a row may
be sent is `eligibility`'s question and `tc_contribution_eligibility_control`
answers it.

**The positive case is the one that matters here**, unlike `eligibility`,
whose surface only ever spoke up to explain a refusal. A session that IS
attested says so. A surface that only names what is missing teaches a
contributor that the mark means bad news.

**An unrecognised mark must not read as "no copy".** A mark this build
cannot read is not evidence about a contributor's session, and telling them
an attested session carries nothing is the one wrong answer this table can
give.

**A permanently unattested session is `_NEUTRAL` and never `_REFUSED`.**
Nothing was refused and nothing went wrong: most of a contributor's history
was recorded before anything was keeping copies.

`attestation_reason` takes the **same fourteen labels** as
`eligibility_reason` -- a reason names a fact about the session, not an answer
to either question -- and is rendered through
`tc_contribution_attestation_reason_line`, which answers the **empty string**
for an unfamiliar or absent label. It is absent on an `attested` entry.

**`unknown` may arrive with or without a reason, and a shell MUST branch on
the key rather than on the mark.** Two different things produce that mark. A
row the daemon never evaluated has no reason -- nobody worked anything out.
A row whose send was turned away because the receipt could not be fetched is
`unknown` **with** `receipt_unavailable`, and that reason is the only thing
telling the contributor it may work later. Every other mark is
shape-predictable: `attested` never carries a reason, and the two unattested
marks always do.

**The sentences are NOT the same, and a shell must not substitute one call
for the other.** Five of the eligibility sentences say the session cannot be
sent, which is true for an evidence-admitted contributor and false for an
invited one, whose session sends perfectly well and merely arrives without a
copy of its call.

| `attestation_reason` | Sentence | Usually seen with |
|---|---|---|
| `no_inference_call` | `attestation_reason_no_call` | `unattested_permanent` |
| `capture_off` | `attestation_reason_capture_off` | `unattested_configuration` |
| `digest_absent` | `attestation_reason_digest_absent` | `unattested_permanent` |
| `upstream_id_absent` | `attestation_reason_upstream_id_absent` | `unattested_permanent` |
| `digest_mismatch` | `attestation_reason_digest_mismatch` | `unattested_permanent` |
| `reference_malformed` | `attestation_reason_reference_malformed` | `unattested_permanent` |
| `bodies_unreadable` | `attestation_reason_bodies_unreadable` | `unattested_permanent` |
| `body_not_utf8` | `attestation_reason_body_not_utf8` | `unattested_permanent` |
| `body_too_large` | `attestation_reason_body_too_large` | `unattested_permanent` |
| `evidence_capture_off` | `attestation_reason_evidence_capture_off` | `unattested_configuration` |
| `marker_absent` | `attestation_reason_marker_absent` | `unattested_permanent` |
| `request_malformed` | `attestation_reason_request_malformed` | `unattested_permanent` |
| `receipt_unavailable` | `attestation_reason_receipt_unavailable` | `unknown` |
| `receipt_not_issued` | `attestation_reason_receipt_not_issued` | `unattested_permanent` |

A submission turned away for an admission reason writes back here exactly as
it does to `eligibility`: a row still claiming its session carries proof,
after a send of that session was refused for want of that proof, is the
defect this surface removes reproduced one layer up.

Both fields are additive; the schema version stays
`trace_commons.daemon.v1_1`, and a client that ignores them behaves exactly
as before.

### The certificate a queue entry holds

| Field | Values |
|---|---|
| `holds_certificate` | `true` \| `false` |

True when a witness certificate is held for the bytes this entry was pinned
to. Both witness routes produce one: `POST /v1/witness` returns a
certificate, and `POST /v1/witness/admission` returns a certificate AND
admission evidence. The daemon stores either as a single
`trace_commons.witness_review.v1` artifact under a single pin, so "did the
contributor complete step 1 or step 2" is not two questions.

**`holds_certificate` is ALWAYS PRESENT, on every entry, for every
contributor** -- the `attestation` rule, not the `eligibility` one, and for
a reason of its own. This is one fact with two readings:

| Contributor | Reads `true` as |
|---|---|
| without an invite | this session is a candidate for submission |
| with an invite | this session is cryptographically attested |

The fact does not differ between them; only the wording does. The shell
picks the wording from the invite status it already holds for the
eligibility surface, and MUST NOT ask the daemon a second question to get
it. Emitting the field only under the signup flag would put the second
reading out of reach of exactly the contributors it is written for.

**This is not `attestation`, and the two must not be conflated.**
`attestation` answers whether the session carries a checkable copy of its
last model call. `holds_certificate` answers whether a witness
certificate is held over the reviewed bytes. A session can have either
without the other, and *holds a certificate*, *is attestable* and *was
attested* are three different facts. A shell deciding what to put in a
certificate-held list MUST read `holds_certificate` and never the mark.

### `certificate_detail`

`certificate_detail` takes an `entry_id` for a pending entry whose
`holds_certificate` is true. It verifies the stored artifact still matches its
queue pin, then returns only:

```json
{
  "state": "held",
  "verification": "verified_at_review",
  "redacted_sha256": "…",
  "residual_risk_verdict": "low|medium|high",
  "redaction_policy_version": "…",
  "witness_measurement": "…",
  "issued_at": 0,
  "expires_at": null,
  "expiry_state": "not_issued",
  "signer": "0x…",
  "signature_present": true,
  "admission_evidence_present": false,
  "inference_receipt": {"state": "certified|uncertified", "reason": "…"}
}
```

`inference_receipt` is `null` for reviews written before the client recorded
that fact. `expires_at` is always `null` under current certificate schema; the
shell must not invent an expiry. Missing, malformed, stale, or unavailable
artifacts return fixed labels and no partial certificate. The daemon never
returns `envelope_bytes`, `signature_hex`, or `certificate_json`.

Derived from the pin rather than stored, so it cannot drift from it: the
artifact is written and the pin recorded under one queue lock. An entry
re-offered because its bytes moved loses the pin and therefore the claim --
the certificate covered the old bytes.

The Tauri client calls it from the redacted-view inspector, for an entry
whose `holds_certificate` is true, to show the measurement and signer the
witness was checked against at review (K11). The other shells do not call it
yet.

### `route_disclosure`

K11 of the connect-and-forget consent design ("The disclosure"): the facts
behind the disclosure screens. Read-only and local -- it reads the config,
the daemon's settings and the daemon process's environment, and makes no
network call. Answered by the daemon rather than read by a shell from the
config file, because the daemon is the process that sends: the privacy filter
`TRACE_PRIVACY_FILTER_BACKEND` attaches is the daemon's environment, and
`ironwire_attested_bodies` is the daemon's setting.

```json
{
  "route": "witness",
  "witness": {
    "state": "pinned",
    "url": "https://witness.example",
    "signing_address": "0x…",
    "pinned_measurements": ["mrtd=…,rtmr0=…"],
    "origin": "published_at_join"
  },
  "local_filter": null,
  "receipts": { "endpoint_configured": true, "check_attestation": false },
  "attested_bodies": false
}
```

| `route` | Means |
|---|---|
| `witness` | a pinned witness: each session is sent unredacted to it, and it redacts inside its enclave |
| `witness_refusing` | a witness is configured and refusing (nothing pinned, or a pin that does not parse): nothing is sent |
| `local` | no witness: redaction runs on this machine and the unredacted session does not leave it |
| `not_enrolled` | no enrollment: nothing is sent |
| `settings_unreadable` | the config could not be read: nothing is sent |

`witness` is present whenever a witness is configured, pinned or refusing, and
`null` otherwise. `state` is the same `WitnessTrustState` the witness settings
card shows; `pinned_measurements` are verbatim, in stored order.

`witness.origin` says how the witness came to be configured:

| `origin` | Written by |
|---|---|
| `published_at_join` | a NEAR AI or wallet join, from what the commons publishes, without asking |
| `connected_inference` | `inference_connection_install`, on the contributor's confirmation |
| `settings` | a shell's witness settings (Tauri, the C ABI's `tc_witness_configure`, GTK) |
| `environment` | `TRACE_COMMONS_WITNESS_*` read at enrollment |
| `not_recorded` | no record, or a record written for a different witness |

The config records the origin beside the witness, keyed by a digest of the
witness's URL, signing address and pins (`ContributorConfig::witness_origin`),
so a witness changed later by something that does not record an origin reads
as `not_recorded` rather than inheriting a stale answer. Configs written before
the record existed read the same way. The record is not an input to
`input_fingerprint`.

`local_filter` is present only when `route` is `local`: `none`,
`self_hosted`, `sidecar`, or `invalid` (a setting the redactor refuses to
build, so nothing is sent). It is the environment's backend. The retired
client-side NEAR AI scan reads as `none` whatever an old config or the
environment says, because the redactor never attaches it; `near_ai` is no
longer sent.

**What this does not report, because this client does not know it:** which
privacy filter the witness itself calls (it is set in the configuration the
witness's measurement covers, which this client never reads), that filter's
attestation, and whether a receipt signer is one the witness pins. A shell
says so rather than implying either way; `consent_copy::route_disclosure_copy`
has the sentences.

A shell renders the words `consent_copy::route_disclosure_copy` gives for these
facts and branches on neither. A shape it cannot read -- an unknown `route` or
`origin` from a newer daemon -- is refused, not rendered as the nearest value.

The native shells get the words through the C ABI rather than linking the
crate: `tc_route_disclosure_copy(facts_json)` takes this method's result as
sent and returns `{"facts": .., "copy": ..}`, or NULL for anything it cannot
read; `tc_route_disclosure_unreadable_copy()` returns the sentences a surface
shows in that case, under the section title (`title`, `panel`, `session`); and `tc_certificate_detail_copy()`
returns the labels for `certificate_detail`. GTK calls
`consent_copy::route_disclosure_for_wire` directly. No shell writes a
disclosure sentence of its own.

### The attested-inference record

The attestation mark above is computed at discovery, before any receipt is
fetched and before any witness is contacted. What happened *after* that --
whether the witness that certified this entry's review was actually handed a
receipt with the bodies -- was recorded nowhere: the certificate carries no
such field, the receipt is discarded after the witness call, and ingest
stores nothing about it. This field is the daemon's own record of that fact.

| Field | Shape |
|---|---|
| `attested_inference` | `{"state": "certified"}` or `{"state": "uncertified", "reason": <label>}` |

| `state` | Means |
|---|---|
| `certified` | a receipt was offered with the bodies and the witness issued a certificate over them |
| `uncertified` | the review was certified without attested inference; `reason` says why |

| `reason` | Means |
|---|---|
| `no_attested_call` | the session joined no inference hop, or the hop recorded no verbatim bodies |
| `bodies_withheld` | the session carried an attested call and the review was requested without inference bodies |
| `receipt_unavailable` | the session carried an attested call and no receipt could be obtained for it; the trace was certified without it |

**`attested_inference` is PRESENT only while a witnessed review is pinned to
the entry**, and then it is exactly what the stored review records. It is
ABSENT -- not `unknown`, not null -- for an entry with no witnessed review, an
entry whose review predates the record, and an entry whose pin is a local
preview. Absent means *not known*, and a shell MUST render it as nothing: an
older review may have carried a verified receipt, and nothing says either
way. Flattening absence into `uncertified` tells a contributor their work is
worth less than it may be; flattening it into `certified` is the lie this
field exists to stop.

**Written from the fact, not the intention.** `certified` is set only when a
receipt was among what the witness was handed *and* the witness answered
with a certificate. A session whose queue row says `attestation: attested`
and whose receipt fetch then fails is `uncertified` with
`receipt_unavailable` -- the mark describes what the session carries, this
record describes what the witness was given. The two disagreeing is the
case that matters, not a defect.

What it does not say: whether the receipt's *signer* was one the witness
pins. That is the witness's configuration, invisible to the client; a
certificate from a pinning witness and one from a dormant witness read the
same here.

The record lives and dies with the pin: an undone approval, a released
preview or a re-preview without a witness clears it, so a row can never
inherit an answer from a review that is no longer the one it would send.

### The credential state

`near_ai_credential_status` answers ONE label, and it is the only thing a
shell branches on:

| `state` | Means | Sentence | Action a shell may offer |
|---|---|---|---|
| `absent` | no key is kept on this machine | `credential_absent` | obtain |
| `obtaining` | a ceremony is in flight here | `credential_obtaining` | cancel |
| `failed` | the last attempt ended without a key | `credential_failed` | obtain |
| `cancelled` | the last attempt was stopped by the contributor | `credential_cancelled` | obtain |
| `present` | a key is kept on this machine | `credential_present` | forget |
| `storage_unavailable` | the store did not answer (locked, denied, platform error) | unlock and restart | forget |
| `cleanup_required` | sign-in removed locally, but its store entries could not be deleted | unlock, then Forget again | forget |
| `storage_unentitled` | macOS: this build is not signed to reach the store at all | restarting will not help; use a released build | **none** |
| `migration_available` | macOS: the sign-in an earlier build kept in the login keychain has not been moved | the sign-in is still in the login keychain; move it | migrate (`near_ai_credential_migrate`), with `credential_migrate_explains` beside it |
| absent/empty field | this daemon does not answer the question | `credential_unreported` | **none** |
| anything else | the state could not be read | `credential_unknown` | **none** |

The sentence, the tone and the action are chosen by the shared Rust tables --
`tc_near_ai_credential_state_line`, `tc_near_ai_credential_state_tone` and
`tc_near_ai_credential_action` -- never by shell-authored branching, and a
shell must not recover any of the three by reading another.

**Neither unread case may render as `absent`.** "No key is kept here" in
front of somebody who has one invites a second sign-in, at a third party,
that their own account will list and nothing on this screen will ever mention
again. That is why the unread states also answer *no action*: the action in
question mints the second key.

The precedence is the daemon's, not a shell's. A ceremony in flight outranks
a key already stored, because somebody with a browser tab open is waiting on
that and not on what they had before; a stored key outranks the ending of an
older attempt; `absent` is the answer only when there is nothing else to say.

`attempt_id` and `attempt_status` are echoed only to a caller that already
named the current attempt. A caller that names none, or names a stale one,
still gets `state`, since the resting state may be disclosed. The response reveals nothing
that would let it cancel somebody else's ceremony, and the browser URL is
never re-served.

`credential_cost` is the sentence that has to sit in front of the obtain
action, and it is the counterpart of `offer_exposure`: getting a key opens a
browser, signs the contributor in to a company that is not this app, and
mints a key this app then keeps. `credential_forget_explains` is its
counterpart at the other end: forgetting removes the key and saved sign-in
from this computer and revokes the key at NEAR AI with the sign-in being
removed, best effort (owner decision 2026-11-02). `near_ai_credential_forget`
answers `revoked: true` when the key is gone at NEAR AI, `false` when a key
was stored and the revoke did not happen (including when its secret could not
be read), and `null` when no key was stored. It also answers
`cleanup_pending: true` when an OS entry is left to delete; it stays
journaled, and `near_ai_credential_status` reports `cleanup_required` until a
later credential operation deletes it. It is async-only: the sync dispatcher
refuses it with `near-ai-credential-forget-requires-async`. A shell draws
`credential_forget_not_revoked` only on `removed: true, revoked: false`.

Unenroll and `account_sign_out` clear the same NEAR AI sign-in and revoke the
same way. Each answers `near_ai_revoked` with the same three values, and
`near_ai_cleared: false` when the NEAR AI sign-in could not be cleared here
(the rest of the call has happened). After an unenroll, a shell says so
with `near_ai_still_signed_in`: Forget in Private AI removes what is left.
`account_sign_out` also answers `server_revoked`: whether the server accepted
the account session's revoke, `null` when there was no session.

No sentence on this surface renders a key, a key prefix, an id or an account
name, and none of them carries a hole a shell could fill with one.

The three per-harness states are not two. `harness_connected_nothing_seen`
says a tool's own settings send its calls here; `harness_answering` says a
call actually arrived, and it is the only one of the three that means the
tool works. `harness_slot_taken` reports a slot left exactly as the
contributor had it and must never be rendered as a fault or paired with an
action that takes it over.

`harness_not_installed` is what a row whose tool is not on this computer
shows INSTEAD of any state sentence. Such a tool is listed and disabled
rather than hidden -- a tool left out cannot be told apart from one the app
was never taught about -- and it must not also carry
`harness_not_connected`, which claims a tool's own settings still send its
calls wherever they went before.

`harnesses_spend_scope` is the sentence that has to accompany the amount
`tc_harness_spend_line` assembles: only calls answered on **this** computer
are in the figure. Work already covered by a monthly plan is excluded. A
contributor signed in to the same account on a second machine, or in a
browser, has spent more than the figure says, and the number without this
sentence is a lie of omission. It is drawn beside the amount and only when
the amount is drawn -- a scope line on its own qualifies a figure that is not
on screen. Neither this sentence nor the amount may say anything about a
balance: the amount is what went out, and nothing here is an account total.

The four `harness_plan_*` sentences plus `harness_unreadable_config` are the
answers of `tc_harness_outcome_line`, one per non-committable `harness_plan`
outcome. `changes` answers the empty string, because a plan with changes in
it shows them. Every other outcome writes nothing, and without a sentence its
preview is a title, a path and a way out.

State sentences, outcome sentences and tones are chosen by the shared Rust
table rather than by shell-authored branching. Copy-field inventory parity is checked separately
from successful decoding of required fields.

The shared `tc_private_inference_write_confirmed` decision accepts optional
requested-on, echoed-offer-seen, and echoed-on booleans (`-1` absent, `0` false,
`1` true). Decline requests no switch and requires only a true marker echo;
a settings switch requires both the marker and a present matching switch.
Invalid inputs refuse confirmation. Shells keep their previous confirmed
state and display `write_unconfirmed` on failures, including ambiguous
transport failures that may have followed persistence. A daemon predating
`private_inference_offer_seen` cannot acknowledge an answer: the offer remains
until a supporting daemon confirms it. Missing values are not explicit off.
The GTK switch starts disabled with the shared unavailable explanation until
settings arrive. macOS serializes offer and settings writes through one
pending guard; its toggle stays bound to the last confirmed settings.

`private_inference_offer_seen` takes a boolean, and it is **not a fourth
answer**: it records that the question was put, never what the answer was.
A client that offers the switch on first start writes `true` here on
*either* button, so declining is remembered exactly as accepting is and the
contributor is not asked again on the next launch. Nothing in the daemon
reads it except a client deciding whether to ask; setting it starts nothing,
stops nothing, and changes no other value.

It lives here rather than in each application's own state file because the
fact belongs to the machine and not to a window. On Linux the daemon
outlives the GTK shell and a second shell would otherwise re-ask; on macOS
and Windows the app is the daemon, and this file is the thing that survives
a reinstall of neither more nor less than the settings do.

Default `false`, and a settings file written before this key existed loads
with it false. That default is what makes an offer appear on the first start
after an upgrade as well as on a fresh install: an installed build's
settings file has no such key, so the first build that knows the key reads
it as unanswered and asks once.

#### `insights_ledger_feed` and `insights_context_threshold`

Both are additive; a daemon that predates them refuses them as
`settings-unknown-field`, and `get_settings` from it omits them.

`insights_ledger_feed` takes a boolean and defaults to `true` (owner
decision D3, settled 2026-10-09: on by default, and the setting remains so
a contributor can turn it off). It is the one gate on Insights reading the
proxy ledger's token counters (feed L). While it is `false`, nothing reads
the ledger for Insights: `insights_glance` answers `enabled: false` without
touching the ledger, `inference_calls` rows carry no `tokens` key,
`usage_changed` is never published, nothing is folded into the counter
store's route tallies, and `insights_week` answers `routing_available:
false` with `routing_unavailable: "ledger_feed_off"` and no row's `routing`.
A settings file without the key (written by any build before the key
existed) loads it as `true`; a saved `false` stays off.

`insights_context_threshold` takes an integer from 1000 to 10000000 (tokens),
or `null` to unset it; anything else is `settings-invalid-value`. **It has no
default**: `get_settings` reports `null` until the contributor sets it, so a
shell can tell "unset" from an older daemon (key absent). It is the
contributor's own limit for the context tip in `insights_glance`, which is
itself held by owner decision D2 (open); setting it lights nothing while that
decision is open.

#### `insights_counter_pass`

Additive; a daemon that predates it refuses it as `settings-unknown-field`,
and `get_settings` from it omits it. Takes a boolean and defaults to `true`
(product owner, 2026-10-29: counting is on by default and always on, which
settles owner decision D4). A settings file written before that change -- one
without `insights_counter_pass_defaulted_on: true` -- is turned on once when
loaded, whatever it held, and the marker is saved with it; after that a saved
`false` stays off. A settings file written before the key existed loads it as
`true`. The macOS shell no longer draws a switch for it. It is the one gate on the Insights counter pass (feed T):
while it is `false` the watcher runs no pass, nothing is read for Insights,
and `insights_week` answers `enabled: false` without opening the store or its
key. Turning it off does not remove rows already stored; `unenroll` does,
and also sets it to `false`. A settings file that cannot be read is not
written over: the setting is then off in the running daemon only, and the
unenroll still succeeds.

#### `insights_recap_card_enabled`

Additive; a daemon that predates it refuses it as `settings-unknown-field`,
and `get_settings` from it omits it. Takes a boolean and defaults to `true`
(owner decisions D1 and D4, open), and a settings file written before the key
existed loads it as `true`. It is the only switch for the Insights window's
weekly summary card ("Weekly summary" in Settings, and the card's own
"Hide"); the Insights store keeps no switch of its own. It shows nothing
while `insights_counter_pass` is off, and it sends no notification.

#### `scrub_check`

The Settings row "Scrub check" (K4 of #1118). `set_settings` takes a string,
`"automatic"` or `"manual"`; anything else, including another case, a boolean
or `null`, is `bad_params` / `settings-invalid-value` and changes nothing.
`get_settings` always reports the key as one of the two strings, never
`null`: `"automatic"` until the contributor chooses otherwise. It is persisted
with the other settings and read at
each watcher pass and each upload, so a change reaches a running daemon
without a restart.

It decides what happens to a session in a folder set to share automatically
(`auto_upload`), and only there. A person's own `approve` is never held by it:
they are the second look.

An existing settings file with an absent/null choice records
`scrub_check_defaulted_on_upgrade: true`, retained through unrelated saves.
An older armed policy with no settings file also records that provenance;
a new-format policy distinguishes fresh installs from those upgrades.
At startup, already-armed folders receive a one-time persisted notice in
`arming_rewordings` with `scrub_check_defaulted: true`. All shells render it
through the shared notice formatter and acknowledge its exact id. Fresh
installs and explicit Manual choices receive no upgrade notice. A saved
policy migration marker prevents replay after acknowledgement or later arming.

| Value | Armed folders |
|---|---|
| `automatic` (**the default**) | send on their own, **except** a session that is worth a second look (`second_look` would be `nothing-matched`, `looks-unsure` or `trimmed-to-fit` for the envelope about to be sent, see "The scrub state and `second_look`"). That one is held for a person under `second-look-review-required` and never moves on its own. |
| `manual` | nothing is sent without a person. The watcher approves nothing on anyone's behalf, and an approval made before the switch is held under `scrub-check-manual` when the uploader reaches it. |

**Where the Automatic hold happens.** The watcher approves an armed session
without building anything, so at that point nobody has counted its marks: it
is `not-yet-scrubbed`, and treating that as fine would be wrong. So the hold
is decided by the uploader, on the envelope it has just built for the send,
after every refusal and before anything reaches the commons -- the same point
as the witness's residual-risk hold. It is counted exactly as a pinning
preview counts (`ScrubCounts::of` over the redaction map and
`preview::body_of`), so the count is exact and never "not yet scrubbed"; a
body the unsure-span detector cannot read counts as `looks-unsure`. On the
local-redaction path nothing has left the machine
when a session is held. With a witness configured, the witness has already
seen the session (as with `witness-risk-review-required`): the hold stops the
upload to the commons, not the send to the enclave.

A session newly held for a person receives a full review window from its
first hold (`review_started_at`); its original discovery time is preserved.
Repeated holds and restarts do not extend that window. On witness routes,
the first hold has already incurred witness/claim work; approving it may
repeat that work before upload.

**What a hold leaves on the entry.** The entry goes back to `Pending` with
`reason_label` `second-look-review-required`, and the envelope the hold was
decided on is **pinned** to it: saved through the same
`approved_envelope::save` a preview pins with, with its digest as the entry's
pin and the counts recorded beside that digest. So `list_pending` and
`snapshot` show `scrub: "scrubbed"`, `marks`, `content_marks`,
`unsure_spans` and the `second_look` reasons that held it, and the person's
review is of exactly those bytes; their `approve` sends them. The pin is kept
and released like any pinned `Pending` preview: swept when the entry
resolves, released after the preview age limit (the entry then reads
`not-yet-scrubbed` and the next review builds again). Two cases pin nothing
and leave the entry reading `not-yet-scrubbed` while still holding it: a
witnessed envelope, whose certified bytes are pinned only through a witnessed
review, and a save that fails. The daemon logs the second-look labels the
hold was decided on (labels only).
`second-look-review-required` is one of the reasons a session is held for a
person (see the group `approve` section): the watcher does not approve it
again, and a group `approve` leaves it out and counts it in `excluded_held`.
A person's `approve` of that one entry sends it.

`scrub-check-manual` is deliberately **not** such a reason. While Manual is
set the watcher approves nothing anyway, and once Automatic is set again, an
armed folder's waiting sessions going through the Automatic check -- its hold
included -- is what the contributor asked for.

**Switching to Manual.** A `set_settings` call that changes `scrub_check` to
`"manual"` returns every unsent approval made on the contributor's behalf
(`Approved`, approved unattended) to `Pending` under `scrub-check-manual` at
once, instead of leaving it reading approved until the uploader reaches it.
A person's own approvals, and anything already uploading, are untouched. The
reply then carries `scrub_check_returned_to_waiting`, the count moved
(possibly `0`), and a `queue_changed` event follows when it is non-zero. The
key is **absent** on any call that did not switch to Manual, including one
that sets Manual when it was already Manual.

**The default is `automatic`** (decided on #1139). A fresh install holds a
session worth a second look in an armed folder without anyone choosing
anything. An upgraded install does too: a settings file written before this
key existed, or one holding the `null` an earlier build wrote for "never
chosen", loads as `automatic`, so on upgrade an armed folder starts holding
the sessions where nothing matched, something looks unsure, or it was trimmed
to fit. An explicit `"manual"` is kept across restarts and upgrades; only an
unset value becomes `automatic`. `null` cannot be set: it is not a mode, and
a caller that means the default sends `"automatic"`. A shell renders the choice with
`consent_copy::SCRUB_CHECK_*` (approved 2026-10-06), whose Automatic
sentence says the check only counts what was removed and does not check that
the scrubbing was right: it is not a model or quality check (the
connect-and-forget design's R1).

`max_uploads_per_day` and `max_bytes_per_day` are retired with the daily
upload limit. Either is accepted, whatever its value, and changes nothing,
so a shell built while the limit existed can still save its other
settings in the same call; an unknown key beside them is still refused.
A request holding only these keys saves nothing and answers with the
settings as they stand. `get_settings` no longer returns them, and a settings file that still
holds them loads and drops them on the next save.

### History provenance (K7)

`list_history` rows (`HistoryRecord`) carry two more fields, for the
design's per-trace credit log: "just now · you approved · Worked" versus
"Wed · armed · went without asking".

```json
{
  "submission_id": "…",
  "...": "…existing fields unchanged…",
  "approved_unattended": false,
  "approved_verdict": "worked"
}
```

- **`approved_unattended`** -- whether this trace reached upload without the
  contributor deciding: `true` for an armed (`auto_upload`) folder's send,
  `false` for a person's own approval, and **`null` when it was not
  recorded**. Carried from the queue entry's own
  `approved_unattended` at the moment of upload (`daemon::uploader`, via
  `SubmitContext::set_upload_provenance`), not derived after the fact --
  the entry itself is gone by the time a client asks, so this is the only
  place the fact can still be answered from.
- **`approved_verdict`** -- the contributor's verdict at approval time
  (`worked` / `partly` / `failed`), or `null` when none was given. Carried
  from the same queue entry, the same way.

Both are fixed labels, both `#[serde(default)]` on the wire: a row whose
receipt predates this reads `approved_unattended: null` and
`approved_verdict: null`. **A client must render `null` as "not recorded",
never as "you approved"** -- an older row may well have been sent by an
armed folder, and a consent label must not guess in the reassuring
direction. A row written by the CLI's own `submit` command reads
`approved_unattended: false` (a person ran the command) and carries the
`--verdict` it was given, if any.

Render both as fixed labels, never as prose composed from anything else on
the row -- "you approved" and "armed" are not synonyms for any existing
status, and mean nothing about whether the submission was later accepted,
quarantined, or withdrawn.

### Sizes in history, and the would-send size (K10)

Before this, a history row carried no bytes at all -- only the server's
status, credit and explanation prose -- so the History graph could count
sessions but not weigh them, and nothing on a queue entry said how large an
upload would actually be once redaction ran. `size_bytes` on a queue entry
is the raw session file on disk, which redaction shrinks or reshapes; it was
never a stand-in for either figure.

`list_history` rows (`HistoryRecord`) carry one more field:

```json
{
  "submission_id": "…",
  "...": "…existing fields unchanged…",
  "uploaded_bytes": 15320
}
```

- **`uploaded_bytes`** -- the serialized size, in bytes, of the redacted
  envelope this submission actually sent, or `null`. Recorded once, at
  upload time, in `submit_loaded`: a witnessed submission reports the
  witness's own certified `envelope_bytes.len()` -- the exact wire bytes
  `/v1/traces` received -- and an ordinary submission reports
  `envelope::envelope_size` on the final, grant-stamped envelope, which is
  what the same call serializes onto the wire. Written onto the receipt
  by `submit_loaded`, and carried from there onto the history row.

Every queue entry (`list_pending`, the `snapshot` event) carries a sibling
field:

```json
{
  "entry_id": "…",
  "...": "…existing fields unchanged…",
  "size_bytes": 48210,
  "would_send_bytes": 15320
}
```

- **`would_send_bytes`** -- the serialized size of the redacted envelope a
  preview pinned for this entry, or `null` when nothing is pinned: an entry
  never previewed (an armed auto-upload, an approve-all), or one written
  before this field existed. The same figure [`preview`](#preview)'s own
  `would_send_bytes` reports, mirrored onto the entry at the moment a
  preview pins it (`QueueEntry::previewed_envelope_digest`'s own sibling
  field) so a queue list can say it without opening the stored envelope for
  every row -- the same reason `attested_inference` is mirrored there. It
  is cleared wherever the pin is (keep, Undo, a released preview, a revoked
  approval). For a local preview it is measured before the upload stamps
  the grant's scopes onto the envelope, so it can be a few bytes short of
  `uploaded_bytes`; treat it as the size to expect, not a promise.

Both `uploaded_bytes` and `would_send_bytes` are `Option<u64>`,
`#[serde(default)]` on the wire, so a cached row or a queue line written
before either field existed still loads, reading `null`.

### Withdrawal dates on revoked rows (K12)

A locally driven withdrawal (`withdraw`, `withdraw_bulk`) stamps
`withdrawn_at` the moment it runs, so a `withdrawn` row has always been able
to show a date. A withdrawal made on the web instead, which this daemon only
learns about the next time it polls submission status and gets back
`revoked`, had no equivalent: the server's status read-back
(`TraceSubmissionStatusUpdate`) carries a status and credit figures, never a
timestamp, so a `revoked` row had no date to show at all.

`list_history` rows (`HistoryRecord`) carry one more field:

```json
{
  "submission_id": "…",
  "...": "…existing fields unchanged…",
  "status": "revoked",
  "revoked_at": "2026-08-09T12:00:00Z"
}
```

- **`revoked_at`** -- when this row was first seen carrying status
  `revoked`, or `null` for a row that is not (or not yet) revoked, or one
  written before this field existed. **Not** the moment of the web
  withdrawal itself, which this daemon has no way to learn -- the moment
  this device first discovered it, the same honest compromise
  `observed_modified_at` and `review_started_at` already make elsewhere on
  this contract for a fact only discoverable by polling. Stamped once, by
  the history join that first sees `revoked`, from that poll's own
  `last_refreshed_at`, and carried forward on every later refresh exactly
  the way a local `withdrawn_at` already is -- a later poll that merely
  re-confirms the same `revoked` status must not push the date forward.
  Two cases stay `null` on purpose: a row the cache already held as
  `revoked` before this field existed (it was withdrawn on a day this
  device cannot know, and the upgrade's first poll is not that day), and a
  withdrawal this device drove itself, which already carries `withdrawn_at`
  and whose `revoked` read-back is not a web withdrawal.

`#[serde(default)]` on the wire, like every other field on this row, so a
cached row written before this field existed still loads, reading `null`
until the next poll re-observes the revocation and dates it.

### History from a previous account

The history cache is rebuilt on every successful submission-status poll
from the local receipts plus the server's answer. The server answers only
for submissions the current account can see, so after the device enrols
under a different account, the earlier submissions get no row back. Before
this field, such a row was rebuilt from its receipt alone: its status fell
back to the upload-time one and its credit, scopes, explanations and
`last_refreshed_at` were cleared, wiping what the server had said.

`list_history` rows (`HistoryRecord`) carry one more field:

```json
{
  "submission_id": "…",
  "...": "…existing fields unchanged…",
  "previous_account": true
}
```

- **`previous_account`** -- `true` when a successful poll returned no row
  for this submission and one of these holds: the cache already marked it;
  the cache had refreshed it from the server before (`last_refreshed_at`
  set); or it was uploaded more than 24 hours before the poll. The server
  writes a submission's row inside the upload request, so under the
  current account a receipt always has a row by the next poll; the 24
  hours only keep a just-uploaded row from ever being marked. A failed
  poll changes nothing. A later poll that does return a row clears the
  mark and refreshes the row as usual.

A marked row keeps the server's last word from the cache -- `status`,
`consent_scopes`, `credit_points_pending`, `credit_points_final`,
`credit_outcome_reason`, `explanations`, and `last_refreshed_at` as it was
(it is not advanced, since nothing was refreshed). A marked row the server
never refreshed shows its receipt's upload-time status.

The current account cannot act on a marked row, and its numbers are not
this account's:

- `withdraw` answers `unavailable` / `previous-account` for it before any
  other check, and makes no call; `withdraw_bulk` leaves it out.
- `history_rollup` still counts it in `week`, `month`, `all_time`,
  `quarantined` and `taken_back`, since it is this device's history, but
  leaves it out of `credit_pending`, `credit_final` and
  `last_refreshed_at`. `insights_submitted` counts it the same way: in the
  submitted and status counts, not in `credit_final` or `credit_pending`.
  The digest's contribution line leaves out its credit too.
- Its verdicts are never verdict news (`verdicts_landed`), and its mark
  still advances, so it is not replayed if a row comes back later.

`#[serde(default)]` on the wire, so a cached row written before this field
existed loads as `false`.

### Credit outcome on history rows

Before this, the server's status read-back never set `credit_points_final`
for a trace the gate decided, so every such row read as pending forever,
whether it had earned an award or had been decided without one. The server
now derives the final figure from the trace's ledger and its latest gate
decision, and says why when there is no award. `list_history` rows
(`HistoryRecord`) carry one more field:

```json
{
  "submission_id": "…",
  "...": "…existing fields unchanged…",
  "credit_points_final": 0.0,
  "credit_outcome_reason": "policy_mismatch"
}
```

- **`credit_points_final`** -- `null` while the trace is still pending. A
  number, `0.0` included, once it is decided: the award when the server's
  ledger holds one, else `0.0`.
- **`credit_outcome_reason`** -- present only beside a final `0.0` for a
  trace decided without an award; absent (not `null`) otherwise, including
  once a later award arrives (for example after the contributor adds a use
  the award needed). One of the closed set in
  `trace_commons_protocol::credit_outcome::CREDIT_OUTCOME_REASONS`:
  `policy_mismatch`, `novelty_failed`, `perplexity_failed`, `duplicate`,
  `submission_not_accepted`, `insufficient_coverage`, `credit_not_issued`,
  `other`. A client treats a label it does not know as `other`, and shows
  each one through the core's copy (`tc_public_run_copy`'s
  `credit_outcome_labels`), never as the raw label.

A row with any final figure is decided: `history_rollup.credit_final` sums
it and `credit_pending` leaves out whatever pending figure the server still
reports beside it, and the digest's pending credit does the same. An older
server never sends the reason, and an older cache line without it still
loads (`#[serde(default)]`).

### `history_rollup`

```json
{
  "week":     {"submitted": 0, "accepted": 0, "quarantined": 0, "withdrawn": 0, "other": 0, "contributed": 0},
  "month":    {"submitted": 0, "accepted": 0, "quarantined": 0, "withdrawn": 0, "other": 0, "contributed": 0},
  "all_time": {"submitted": 0, "accepted": 0, "quarantined": 0, "withdrawn": 0, "other": 0, "contributed": 0},
  "credit_pending": 0.0,
  "credit_final": 0.0,
  "quarantined": 0,
  "taken_back": 0,
  "last_refreshed_at": null
}
```

`quarantined` is reported separately and must be rendered separately.
Quarantine means **held for operator privacy review**, not rejected. A
contributor who sees it grouped with failures reads it as rejection.

`contributed` (in each of `week`, `month` and `all_time`) is what every
shell's Contributed figure shows: `accepted + submitted`, accepted plus
waiting to be scored. Held (`quarantined`) is **not** in it; it is its own
figure beside Contributed, and counting it in both made one page read as
more traces than there are. A shell reads this field and never re-adds the
buckets itself. It is a sum of two buckets, not a bucket, so it is not part
of a window's total. A daemon older than this field omits it; a shell draws
a dash for it then, never a figure it added up.

`taken_back` (K7) is how many history records have been taken back -- the
design's third tile, "2 taken back": withdrawn from this daemon (a local
`withdrawn_at`, status `withdrawn`), or reported `revoked` by the server
after a withdrawal on the web (#1112). Each of `all_time`/`month`/`week`
counts the same rows in a `withdrawn` bucket, so a withdrawn row is counted
exactly once and never in `other`. A local withdrawal survives the next
history refresh: the refresh carries `withdrawn_at` over from the cache it
replaces. Both fields are `#[serde(default)]` on the wire, so an old client
that ignores them is unaffected.

`last_refreshed_at` is `null` when history has never been refreshed from the
server; show staleness rather than presenting a stale cache as current.

The `submitted` bucket means **uploaded, no verdict back yet**. It is a real
and ordinary state, and it now appears promptly: an upload pass writes its
receipts into the history cache immediately, without calling the server, so
a trace that has just gone out is counted as `submitted` within seconds
rather than at the next `history_poll_secs` boundary. Those rows carry
`last_refreshed_at: null`, because nothing has been read back for them yet.

The bucket also counts `processing`, the status the versioned pipeline's
receipt carries: uploaded, no verdict **reported** yet. That is not the same
as no verdict. Admission runs inside the upload request, so a trace it
quarantined or rejected gets the same `processing` receipt, and receipts are
never rewritten. Render and offer a `processing` row exactly as `submitted`:
same words, same withdrawal stage.

A `list_history` row keeps the raw `processing` until a status read-back
reports something for that submission. A server with the pipeline's product
layer (#1143) reads a pipeline submission back in `main`'s vocabulary:
`quarantined` or `rejected` when Admission decided so, and `accepted` for an
admitted trace, before Review has decided it. On such a server the first
read-back after the upload replaces `processing`. An older server leaves a
submission whose stored status is still `received` out of the read-back
altogether, so there an admitted trace's row stays `processing` until Review
promotes it, and only a quarantined or rejected one changes sooner.

The CLI's submit short-circuit and its picker's SUBMITTED marker read a
`processing` receipt through that read-back: once the history cache holds
`rejected` for the submission, the session is no longer already submitted,
and `quarantined` is reported as `quarantined`.

The daemon then asks the server for verdicts about ninety seconds after an
upload pass, rather than waiting out the full `history_poll_secs` interval
(1800 by default). A burst of uploads produces one such read-back, not one
per upload, and no two read-backs are ever less than two minutes apart. A
verdict, a quarantine, or a withdrawal moves the row out of `submitted` on
the next refresh; the count can go down as well as up.

Render `submitted` in the contributor's words: sent, waiting to hear back;
and never as an error.

The answer additionally carries a `community` object when, and only when,
this contributor has a standing on the public roster:

```json
{
  "community": {
    "rank": 14,
    "novelty_credit": 1240.0,
    "accepted_in_window": 12,
    "accept_rate": 0.75,
    "window_label": "7d",
    "public_since": "2026-07-09T10:30:00Z",
    "snapshot_at": "2026-08-17T12:00:00Z",
    "analytics_withheld": true
  }
}
```

This is additive: every field above is new, no existing field of
`history_rollup` changed shape, and a client that ignores `community`
behaves exactly as it did before. The protocol version is unchanged.

The figures are this contributor's own row on the roster the server serves
publicly at `GET /v1/community/leaderboard`, reduced to what a client draws.
The names differ from the server's, deliberately: `novelty_credit` is the
server's `score` (named for the snapshot's metric, which is
`novelty_credit`); `accepted_in_window` is its `accepted_count`, whose window
is `window_label`; `snapshot_at` is its `computed_at`. `accept_rate` is a
decimal in `0..=1`, not a percentage. `analytics_withheld` says whether the
corpus-wide aggregates were withheld -- when it is `true`, say so in words
rather than drawing an empty chart.

**Absent means no standing, and absent is not `null`.** The object is omitted
entirely -- rather than sent with null or zeroed fields -- in every one of
these cases, which a client renders identically by drawing no community
section at all:

- The contributor has published no handle.
- No snapshot is being served. The server answers `503` when the snapshot is
  withheld or has not been computed yet; that is a normal state of the
  community surface, not an error, and it must not surface to a contributor
  as one.
- The handle is not on the roster.
- `accepted_in_window` cannot be represented -- the snapshot reported a
  negative or out-of-range count. It is a bare number on the wire with no
  absent form, so rather than being rounded into a definite "0 accepted" it
  withholds the whole object.

`rank` and `accept_rate` may themselves be `null` inside an otherwise present
object; render a dash rather than `#0` or `0%`.

The daemon fetches the roster on its own interval (15 minutes, matching the
server's snapshot cadence and its published 15-minute withdrawal bound) and
`history_rollup` serves that cache. **The handler makes no network call**, and
there is no method to force a fetch. A cached standing older than twice the
withdrawal bound is dropped rather than served, so a daemon whose poll has
been failing goes quiet instead of publishing a stale public figure.

No `profile_url` is sent: nothing on the contributor's machine is configured
with the community site's address. A client draws no link rather than a
guessed one.

### `consent_options`

```json
{
  "scopes": [
    { "name": "debugging_evaluation", "title": "…", "description": "…", "always_on": true, "grants_data_use": true },
    { "name": "public_attribution", "title": "…", "description": "…", "always_on": false, "grants_data_use": false }
  ]
}
```

`always_on` is `true` for exactly one scope, the floor scope every
contributor implicitly grants. `grants_data_use` is `false` for scopes (such
as `public_attribution`) that carry no data-use grant of their own -- do not
present those beside real data-use scopes with equal visual weight.

`title` is the scope's short bold label (owner ruling, 2026-10-06). Every
shell draws it as given and keeps no table of its own; it is never the wire
name with its underscores replaced. A shell that receives a scope without a
`title` fails closed: macOS, GTK and Windows refuse the list (or the row),
so nothing is offered under words the core did not supply.

### `set_consent_scopes`

Takes an optional `scopes` array of wire-name strings (omitted means the
floor scope only) and replaces the enrolled config's consent scopes.
Requires an existing enrollment (`unavailable` / `not-logged-in` otherwise).
Appends a `consent-scopes-changed` audit entry.

It also records that the contributor chose the scopes: the config field
`consent_scopes_chosen` (default `false`) becomes `true` when `scopes` names at
least one scope, and `false` when it is omitted or empty, since that saves the
floor scope without naming anything. `grant_automatic` requires it, and
every send path requires it (see "Sending needs chosen consent scopes"). The
daemon's `enroll` and every app enrollment write it `false`; the CLI's `login`
writes `true` when its own consent question was answered (an explicit
`--scopes`, or the interactive menu) and `false` for default answers. A
config with no such key predates the record and is not held; an omitted or
empty `scopes` leaves such a config without the key.

### Sending needs chosen consent scopes

An enrollment saves the floor scope with nobody having picked it, so while
the config's `consent_scopes_chosen` is `false` nothing is sent under it.
One fixed label, `consent-scopes-not-chosen`, everywhere:

| Path | What happens |
|---|---|
| `approve` (`entry_id`, `all`, `project_id`) | `bad_params` / `consent-scopes-not-chosen`, before anything is approved or audited |
| `include_past_sessions` | the same, refused whole before anything is revived, queued or audited |
| `set_project_mode` to `auto_upload` | the same, before the arming is audited; `notify_only` and `ignore` are allowed |
| `set_contribution_override` `auto_upload` | the same; `notify_only` and `ignore` are allowed |
| the watcher's unattended approvals | none are made; a session in an Automatic folder waits `pending`, and is approved on the first pass after the scopes are chosen |
| the upload pass | every `approved` entry is held exactly as it is (no state change, no attempt, no label), as a Never override holds them; choosing the scopes releases them to the send path, whose scope and input pins still re-ask an entry whose terms moved |

`status.consent_hold` is `consent-scopes-not-chosen` while this holds and
`null` otherwise (no enrollment, a choice recorded, or a config that predates
the record). No health label is raised.

Migration: no released client wrote `consent_scopes_chosen`, so a config
without the key belongs to a contributor who joined before the record
existed. It is not held, and the key stays absent across later saves.
`grant_automatic` still requires an explicit `true`.

### `enroll`

Performs real network I/O against the issuer -- registering this device,
exactly as the CLI's `login` does for a terminal caller. Takes `grant` xor
`invite` (both present is `bad_params` / `grant-and-invite-mutually-exclusive`)
plus the optional `scopes` array described above. Does **not** accept an
`allowed_hosts` override from the caller (unlike the CLI's `--allowed-hosts`
flag); a caller-supplied allowlist can degrade to permissive, and a socket
caller is not trusted with that. On success, the underlying error is never
echoed back over the socket -- it can carry an issuer response body or a URL
-- so failures are reported only as `unavailable` / `enroll-failed`.

### `unenroll`

Removes this Mac's enrollment, locally only: no server call is made, so the
device registration, the account and every submitted trace stay as they are
on the server. Params: none. Async only: the synchronous entry point refuses
it with `unavailable` / `unenroll-requires-async`. Not answered during a
developer dry run (it deletes OS credential-store entries).

What is removed:

- the contributor config (`contributor.json`: tenant, endpoints, device
  identity, consent scopes),
- the device key, the account session, and a staged legacy-migration key,
  from the OS credential store,
- the files that belong to the enrollment: the inference-connection state,
  a legacy identity-switch journal, the legacy invite link record, the
  remembered invite subject hash, and every stored approved envelope.

What stays: receipts, history and the audit log, settings, folder rules,
the queue, and the NEAR AI notice marker.

Order: the credential references go first, with the credential generation
advanced so an enrollment, sign-in or identity switch in flight cannot
publish against an earlier snapshot; the config and the other files go next,
under the same commit lock. `status.logged_in` needs both the config and the
device key, so from the first removal the daemon reads as not enrolled and
nothing can sign an upload claim. A crash between the two leaves a config
with no device key: not enrolled, and refused by `enroll` until `unenroll`
is called again, which finishes it (the method acts whenever any part of an
enrollment is on disk).

Queued entries: every `approved`, unsent entry returns to `pending` with
`reason_label` `approval-inputs-changed`, and every preview pin is released.
The sessions stay queued; no approval given under the old enrollment can be
sent under a later one. A preview that finishes after `unenroll` pins
nothing, because a pin now requires the envelope to name the enrollment in
force. In-memory account-admission answers are dropped.

Audit: appended first, label only: action `unenrolled`, `detail`
`approvals_returned=<n>`. No tenant, account, key id or path. When nothing
was enrolled, nothing is written.

Result: `{"unenrolled": true, "removed": <bool>, "approvals_returned": <n>}`.
`removed` is `false` when there was nothing to remove; the call still
succeeds. Pushes `queue_changed` and `status_changed` when something was
removed.

Refusals:

| Code / label | When |
|---|---|
| `busy` / `upload-in-flight` | an upload is in flight; nothing is removed |
| `unavailable` / `audit-write-failed` | the audit entry could not be written; nothing is removed |
| `unavailable` / `unenroll-failed` | removing a credential or file failed; whatever was removed stays removed, and calling again finishes it |

The CLI's `unenroll` (with `--yes` to skip its confirmation) calls this;
`consent scopes` calls `set_consent_scopes` with the floor scope named, so an
enrollment made with `login --default` leaves the consent hold.

### `acknowledge_near_ai_notice` (retired)

Removed with the client-side NEAR AI second scan. A call gets the ordinary
`unknown_method` / `unknown-method` answer, changes nothing and writes no
audit row; no shipped shell calls it, because each gated the call on
`near_ai_configured` (now always `false`) or on the
`near-ai-notice-not-acknowledged` health label, which is never raised again.
Older audit rows with the action `near-ai-notice-acknowledged` still render.

A queue an older build wrote may still hold entries refused with
`near-ai-notice-not-acknowledged`. The daemon re-offers them on every tick:
they return to `Pending`, not approved, so whether they are sent is decided
afresh by the contributor or by a standing grant. It runs whether or not the
daemon is paused, quiesced for an update, or in dry-run, since it sends
nothing.

### `near_ai_balance`

What the contributor's NEAR AI account has left, read with the session the
credential ceremony retained. A `state` and a set of numbers:

```json
{
  "state": "known",
  "currency": "USD",
  "scale": 9,
  "remaining_nanos": 8500000000,
  "spend_limit_nanos": 10000000000,
  "total_spent_nanos": 1500000000,
  "total_requests": 12,
  "total_tokens": 3456,
  "observed_at": "2026-09-08T09:17:15Z"
}
```

`state` is one of:

| `state` | What it means | What a client should say |
|---|---|---|
| `known` | The service answered. | The figures, with their age. |
| `no_session` | Nothing is stored. The account was never connected, or was forgotten. | Offer the credential ceremony. |
| `session_expired` | The stored session was refused. | Offer the ceremony again. It does **not** require forgetting first: the ceremony overwrites both records. |
| `no_organization` | The account has no active organization, which is a real state -- the service creates one on signup **best effort**. | Point at the contributor's NEAR AI account page. |
| `unavailable` | The service did not answer, or answered something this daemon cannot read. | Say nothing about the balance. |

Three rules bind a client here, and they are the reason the shape is this
shape rather than a bare number:

- **Every numeric key is present and `null` in every state but `known`.** An
  absent key would be ambiguous between "this daemon is too old to know" and
  "this daemon knows it does not know"; a `null` is only ever the second.
  **A `null` must never be rendered as `0`.** Zero is a real balance and
  means the contributor is out of credit.
- **`remaining_nanos` and `spend_limit_nanos` can be `null` even when `state`
  is `known`.** They are nullable in the service's own schema: an
  organization with no credit ceiling configured genuinely has no remaining
  balance to report. Same rule -- not zero.
- **`observed_at` is when this daemon asked**, not the service's own
  `updated_at`. It is there so a client can say how old the figure is.
  A stale balance presented as current is worse than no balance; the daemon
  will not serve a cached figure older than a minute, and returns a failure
  state rather than the last good number when a read fails.
- **Opening billing shortens the cache.** When a `near_ai_funding` call bound
  to a displayed destination answers `ready` -- the click that sends the
  contributor to billing -- the daemon stops serving any figure it read
  before that click, and for the next 30 minutes holds a fresh figure for 5
  seconds instead of a minute. A payment lands through the service's own
  webhook, which nothing here hears about, so this is what lets a client's
  next read show it. Forgetting the account ends the window.

Three additive keys sit beside the figures, `null` in every state but
`known` and `null` whenever there is nothing to say:

- **`change_24h_nanos`**: what is left now minus what was left about a day
  ago (the newest sample between 24 and 30 hours old), signed. It goes up
  when credit arrives and down when Private AI spends. `null` with no sample
  from about a day ago, or when `remaining_nanos` is `null` -- never `0` for
  "not known".
- **`change_24h_text`**: the same change as the core's finished line, e.g.
  `+$3.20 in the last 24 hours`, floored like every amount here. `null` for
  no change or a change under a cent, which a client does not say.
- **`received_total_nanos`**: all NEAR AI credit counted as arriving in the
  spending organization, from its incoming credit-transfer ledger
  (`GET /v1/organizations/{org}/credit/transfers?direction=incoming`, an
  owner-session read), each transfer once by id. `null` until one whole read
  of the ledger has finished, including for a member who is not an owner of
  the organization. A client that sees it rise since it last drew the
  balance animates the arrival.

The daemon reads the ledger and a balance sample every 30 minutes while a
NEAR AI sign-in with a spending organization is kept, and publishes
`near_ai_balance_changed` when it counts new credit. What it keeps
(`near-ai-credit-arrivals.json`: the organization id, 48 hours of samples,
the totals, recent transfer ids and times) is forgotten with the sign-in and
reset when Private AI moves to another organization.
- **`"fresh": true` skips that minute.** It is what a refresh button sends:
  the daemon asks the service again unless its figure is under five seconds
  old, so a double click is still one call. Any other value is an ordinary
  read.

The units are the service's own: fixed scale 9 (nano-dollars) and USD,
carried on the wire rather than assumed, and not rounded by the daemon.

The call performs network I/O -- it may exchange the stored refresh token
for an access token before making two management reads -- so it is on the
async dispatch path and a client should not call it on a paint loop.

#### A shell does not write these sentences, or this arithmetic

Every word and every figure on this row is assembled in
`trace-commons-contributor`'s `private_inference_copy` and reachable across
the C ABI. A shell reads `state` and the numbers off this wire and passes
them straight back; it does not branch on the state string to pick a
sentence, and it does not divide by `10^scale` itself.

| Call | What it takes | What it gives |
|---|---|---|
| `tc_near_ai_balance_state_line` | `state` | The sentence. `known` gives `""`; a state this build cannot read gets its own sentence and borrows nobody's. |
| `tc_near_ai_balance_state_tone` | `state` | `TC_PRIVATE_INFERENCE_TONE_*`. `known` is the only `_CLEAR`, and it means the READ succeeded -- nothing judges the amount. |
| `tc_near_ai_balance_action` | `state` | `TC_CREDENTIAL_ACTION_*`. `OBTAIN` for `no_session` and `session_expired`, `NONE` for everything else. |
| `tc_near_ai_balance_amount` | `present`, `nanos`, `scale` | The bare amount, e.g. `$8.50`. |
| `tc_near_ai_balance_remaining_line` | `present`, `nanos`, `scale` | `Left to spend: $8.50.`, or the no-limit sentence when `present == 0`. |
| `tc_near_ai_balance_limit_line` | `present`, `nanos`, `scale` | The ceiling, or `""`. |
| `tc_near_ai_balance_spent_line` | `present`, `nanos`, `scale`, `remaining_present` | What the account has spent, or `""`. `remaining_present` is whether `remaining_nanos` is non-null; it picks the rounding (below). |
| `tc_near_ai_balance_observed_line` | `seconds_ago` | How long ago **this daemon** asked. Negative gives `""`. |

`present` is `0` for a `null` on the wire and non-zero otherwise. It is a
separate argument rather than the out-of-range-integer convention the other
money exports use, because these amounts are **signed**: an overdrawn account
is a negative figure, and folding `null` onto `negative` would render a real
debt as no figure at all.

The rounding is **down**, toward minus infinity, so a printed figure is never
larger than the one that arrived; a nonzero amount under a cent is
`less than $0.01` and not `$0.00`.

One exception: Spent drawn beside a remaining figure (`remaining_present`
non-zero) rounds **up** to the cent, so Limit, Spent and what is left add up
on the cents shown (limit $130.00 and spent $18.185 leave $111.81, so Spent
reads $18.19). With no remaining figure there is nothing to add up with, and
Spent rounds down like every other amount. A spend above zero and under a
cent is `less than $0.01` either way, never `$0.01`.

#### Three neighbouring fields, three different meanings for a missing key

Read this before writing a client that touches more than one of them. They
share a wire and nothing else: each is an answer to its own question, and
knowing one tells you nothing about the next.

- **`attestation_reason`: branch on the key's presence, not on the mark.**
  This is the one that catches people, because the mark does not determine
  the shape. `attested` never carries a reason and both unattested marks
  always do -- but `unknown` has two sources, and they differ: a row written
  before the field existed has **no** reason, while a send refused with
  `admission_receipt_unavailable` carries `receipt_unavailable`. The second
  is a retraction rather than a refusal -- the receipt comes from a service
  that can be down -- and that reason is the only thing telling the
  contributor it may work later. Do not "simplify" it to always-absent.
- **`eligibility`: an absent key means the question does not apply.** A
  present `unknown` means the question applies and was not answered.
- **`near_ai_balance`: every numeric key is present and `null`**, and the
  `null` is load-bearing -- it means "this daemon knows it does not know". An
  **absent** key here means only "this daemon is too old to answer", and a
  client that treats it as a `null` is asserting a state the daemon never
  reported. **A `null` must never be rendered as `0`.**

Each of these answers its own question and they happen to share a wire.
There is no convention here to generalise from: read the contract for the
field you are touching, and do not carry a habit across from another one.
A field added later is a fourth answer to a fourth question, not a fourth
instance of a pattern.

### Choosing the spending organization

Private AI spends from the organization its NEAR AI inference key was minted
in. A NEAR AI account can belong to several organizations; the sign-in mints
into the first active one (or, after a choice has been made, into the chosen
one when the account still has it). These two methods let a contributor
choose. Most accounts have one organization, and for them nothing changes.

`near_ai_spend_organizations` lists the signed-in account's **active**
organizations (`GET /v1/organizations?limit=100`, session-authenticated). It
rides `near_ai_balance`'s lock, cached access token and single re-exchange, so
it never races a balance read for the rotating refresh token, and like it it
is cached for a minute (`fresh: true` goes back after five seconds).

| Field | Meaning |
| --- | --- |
| `state` | `listed`, or one of `near_ai_balance`'s not-known states (`no_session`, `session_expired`, `no_organization`, `unavailable`). Only `listed` carries organizations. |
| `organizations[]` | `id`, `name` (control characters removed, at most 80 characters; the id when blank), `role` (`owner`, `admin`, `member`), `current` |
| `current_organization_id` | the stored key's organization, or `null` with no key |
| `explicit` | the contributor chose the current organization (the remembered choice equals the key's organization) |
| `chosen` | a choice has been recorded for this sign-in, whatever the key's organization is now. Cleared only by forgetting the sign-in. |
| `multiple` | `listed` with two or more organizations. An unknown count is never `true`: a page that does not carry every organization is refused as `unavailable`. |
| `prompt` | `multiple`, a key, and not `chosen`: the Private AI screen asks the contributor to choose in Settings. Once anything is chosen it is never `true` again for this sign-in, even if a later sign-in mints elsewhere. |
| `revoke_pending` | a key this install replaced could not be revoked yet; it is retried on each listing |
| `view` | the words: `title`, `what`, `picker`, `switching`, `failed`, `session_expired`, `refused`, `revoke_pending`, `prompt_title`, `prompt_line` (names the current organization), `prompt_action`, `prompt_action_accessibility`. Draft wording. |

`near_ai_spend_organization_select` switches. Its order keeps one working key
at every step:

1. Mint a key in the chosen organization (`GET /v1/organizations`,
   `GET /v1/organizations/{id}/workspaces`,
   `POST /v1/workspaces/{id}/api-keys`). A failure here changes nothing.
2. Record the old and the new key as revocation candidates (ids only, in the
   daemon file `near-ai-spend-org.json`).
3. Wait for the new key to become usable (the service documents up to ten
   seconds), then publish it beside the stored session and move the IronWire
   proxy onto it. If publishing fails, the new key is revoked and the old one
   stays.
4. Revoke every recorded candidate that is not the active key
   (`DELETE /v1/workspaces/{id}/api-keys/{key}`). The active key is never
   revoked. A revoke that fails stays recorded, answers
   `revoke_pending: true`, and is retried.

Choosing the organization already in use mints nothing; it records the
choice, which ends the prompt. The call takes about ten seconds when it
switches.

| Error message | Meaning |
| --- | --- |
| `near_ai_spend_org_invalid` (`bad_params`) | `organization_id` missing or not an id |
| `near_ai_spend_org_no_session` | no NEAR AI sign-in on this machine |
| `near_ai_spend_org_session_expired` | the sign-in was refused; sign in again |
| `near_ai_spend_org_no_key` | signed in, but no inference key to replace |
| `near_ai_spend_org_unknown` | the account is not an active member of that organization |
| `near_ai_spend_org_refused` | NEAR AI refused a key there (for example, a role that may not create keys) |
| `near_ai_spend_org_busy` | a sign-in is in flight, or too many replaced keys are still awaiting revocation |
| `near_ai_spend_org_unavailable` | anything else; nothing changed |

### `commons_credit_summary`

K7's credit relay: what the commons itself says, in two halves, each read on
the credential that can read it. The daemon never read either before K7; the
design's "Settlement off" line and per-trace credit log needed them.

- **Posture** (`posture_state` and the three `commons_settlement*` /
  `commons_graded` fields) comes from the DEVICE route
  `GET /v1/contributors/me/settlement-posture` (#1119), with a
  device-signed status claim like `status`'s read-back. So a contributor
  with no account session still learns "Settlement off".
- **Points** (`points_state` and the rest) come from the ACCOUNT route
  `GET /v1/account/credit-summary`, with the account session
  (`crate::account_auth`, the one `withdraw` presents), only when one is
  stored.

```json
{
  "posture_state": "known",
  "commons_settlement": "disabled",
  "commons_settlement_explanation": "Credit is recorded but not settled: on-chain settlement is not enabled on this deployment, so this figure stays pending.",
  "commons_graded": false,
  "points_state": "known",
  "commons_points_earned_this_period": 12,
  "commons_points_lifetime_earned": 45,
  "commons_pending_review": 2,
  "commons_currency_code": null,
  "commons_currency_earned_this_period": null,
  "commons_period_start": "2026-09-01T00:00:00Z",
  "commons_period_end": "2026-10-01T00:00:00Z",
  "observed_at": "2026-09-28T09:17:15Z"
}
```

Each state is `known` or `unknown`. Every failure of a half collapses that
half to `unknown`: for points, no account session; for either, a transport
failure, or **any HTTP status other than exactly 200** (a 2xx that is not
200 included, the rule `account_admission::fetch_status` applies to its
sibling account route). This method never returns an IPC error for any of
them: like `near_ai_balance`, it **always succeeds**, because missing
figures are a fact about the machine or the network, not a caller mistake.

**Every field of an `unknown` half is present and `null`.** The same rule
`near_ai_balance` documents: an absent key would be ambiguous between "this
build is too old to know" and "this daemon knows it does not know," and a
`null` must never be rendered as a zero point balance or as "settlement is
off" -- it means the daemon could not ask.

`commons_currency_code` and `commons_currency_earned_this_period` are relayed
**only when the account route's own posture says `graded` and settlement is
`http`**; otherwise both are `null`, together. The app never shows a dollar
figure it cannot verify: a currency amount beside ungraded points, or under
a settlement mode that moves no money, would be one. `null` makes no claim
about what a point is worth.

`commons_period_start` / `commons_period_end` are the window
`commons_points_earned_this_period` covers.

The answer is cached per daemon for 60 seconds when both halves are known
and 15 seconds otherwise (the account route allows 30 calls per window, and
a shell may ask on every screen open). An answer carrying a
`credential_warning` is not cached.

When the account route rotated the session and the daemon could not store
the new one, the answer carries `credential_warning:
"commons_credential_storage_unavailable"`, as `withdraw` and the public-run
methods do.

`observed_at` is when THIS daemon asked (the cached answer keeps the time it
was fetched), not any server timestamp, so a client can say how old the
figure is, exactly as `near_ai_balance` does.

#### Naming: these are the commons' figures, never near.ai's

#1118's open decision #1 is which ledger is of record for credit: the
commons (this method -- points, settlement posture) or near.ai
(`near_ai_balance` -- a cloud balance in dollars). **This contract does not
answer that question, and neither does the daemon.** Every field here
carries a `commons_` prefix for exactly that reason: so a client cannot
present one ledger's numbers as the other's, whether by a careless rename or
by merging the two into one balance line. A History screen may show both --
the design's mock does, "45.5 credits" beside a near.ai dollar balance -- but
it must label each by its source, not pick a winner. Do not fold this
method's numbers into `near_ai_balance`'s response, or vice versa, for the
same reason.

### Session detail and publication

These methods use the account session held in the operating system credential
store. `history_detail` returns a bounded server projection of the owned,
permanently redacted record.

It includes the creator outcome, contributed
correction, version labels, owner publication version, and up to 24 redacted evidence candidates, with each excerpt capped at 700 characters. The response
excludes raw trace content, credentials, tenant or account identifiers, and
server error bodies.

`publish_public_run` accepts the exact reviewed public fields, one to four
evidence selections, reuse permission, and an optional source slug. The daemon
binds the approval digest to the displayed outcome, contributed version, and
owner publication version; before writing, the server verifies ownership,
acceptance, metadata, evidence, correction, and public-text privacy.
Withdrawing a page advances the version, so an earlier approval cannot restore
it; publication consent remains separate from contribution and profile consent.

Every authenticated account response may rotate the native session token,
including an error response. The daemon persists that header before handling
the route result, together with the session's new expiry from
`x-trace-commons-session-expires-at` when the server sends one (a rotation
extends a native session; see
`docs/superpowers/plans/account-loopback-auth-report.md`). A committed publication or withdrawal remains successful if
the credential store fails afterward; the response carries
`commons_credential_storage_unavailable` so the app can show the required
sign-in action.

Fixed route labels include `account-session-required`,
`public-run-trace-not-found`, `public-run-source-not-found`,
`public-run-conflict`, `public-run-invalid`, `public-run-publish-failed`, and
`public-run-unpublish-failed`. They contain no contributed text, wallet
material, identifier, URL, or response body.

### Tested skill workflow

The seven `skill_*` methods form one account-bound state machine. Every call
requires the current account session from the operating system credential
store. The daemon derives an opaque owner-scope SHA-256 from the ingest origin,
tenant, instance, user subject, device key id, and NEAR account id; the source
values stay inside the daemon. A changed scope clears held candidates, reviews,
evaluations, plans, and in-memory installation receipts before the new owner can
name them. Evaluation snapshots this scope and checks it again after all Cloud
calls, returning `skill-owner-changed` rather than retaining a result for a
different owner.

Install methods also load the existing `DeviceIdentity` and require its key id
to match the enrolled configuration. The public identity verifies markers
after a restart. Its Ed25519 private key remains inside `DeviceIdentity` and is
never serialized, logged, placed in a marker, or returned over IPC.

#### Candidate and review

`skill_candidate {submission_id}` re-reads the submission through the same
account-authenticated owner route as `history_detail`. It accepts only an
`accepted` record whose feedback is `correction`, whose correction matches the
generated-source-repair family, and whose task can produce a bounded text-free
fingerprint. This call performs no model inference.

The candidate may return session-derived text from that owned record under
these limits:

- `source_correction` is the exact contributed correction, bounded by the
  2,000-character approval limit and admitted only after credential-shape
  screening. The correction is deliberately preserved as the owner's decisive
  instruction; it never enters an evaluation prompt.
- `source_evidence` contains no more than six items selected from the
  permanently redacted envelope. Each excerpt remains within the session-detail
  limit of 700 characters and retains its event id and fixed label.
- The source task text is absent. `source_task_fingerprint` contains a SHA-256,
  a 128-bit similarity hash, and a bounded token count so local fixture
  selection can reject exact and lexical near-overlap.

The response also carries the default draft, the disclosed simple control,
the evaluation contract, and `replaces_review_id` when this source already has
a review. At most 12 workflows remain in memory. When capacity is full, the
daemon may evict an idle candidate, review, or completed evaluation; it refuses
with `skill-workflow-capacity` when every slot has active or unexpired work.

`skill_review {candidate_id, draft, replaces_review_id?}` validates and freezes
the owner-edited draft locally. Names contain at most 64 lowercase ASCII
letters, digits, or single internal hyphens. Descriptions contain 1 to 1,024
characters, procedures contain 1 to 12,000 characters, and both pass the public
text privacy validator and control-character checks. The response contains the
rendered `SKILL.md`, its SHA-256, and source submission and evidence lineage.
Changing an existing review requires its current `review_id`; an identical
draft returns the frozen review.

#### Evaluation

`skill_evaluate {review_id, skill_sha256}` checks the supplied digest against
the rendered review before the first catalog or completion request. A completed
report for that review is idempotently returned. One comparison may run per
daemon; another request receives `skill-evaluation-in-progress` for the same
review or `skill-evaluation-busy` for a different review.

The held-out contract is fixed and inspectable:

- A client-shipped public fixture pool contains seven repository incidents.
  Local SHA-256 and 128-bit SimHash comparison excludes exact or lexical
  near-overlap with the source task. The first six eligible fixtures are scored,
  remaining eligible ids are disclosed as reserves, and evaluation refuses
  unless six remain.
- Two metadata-only probes test whether the skill applies to one relevant task
  and stays inactive for one unrelated task. Together with the six repository
  plans, they produce eight tasks.
- Every task runs through baseline, the disclosed simple manual instruction,
  and the candidate skill, for 24 Cloud completion requests. Plan scheduling
  starts independently at position zero and puts each arm twice in every
  position.
- Every request uses temperature zero, structured JSON, disabled reasoning, a
  900-output-token ceiling, and a 90-second timeout. At most two requests run
  concurrently.

The daemon selects one model from the live NEAR AI catalog. An eligible record
must report `ownedBy: nearai`, `isReady: true`, JSON-mode or structured-output
support, and text output. `/v1/models` is consulted only when the current
`/v1/model/list` route is unavailable. A deterministic compatibility list
prefers models already exercised against the fixture contract, then falls back
to the lexically first eligible model. Updating the list requires rerunning the
transport and scoring suites. The selected id is pinned for the whole comparison;
each completion response must report that same model or the daemon aborts with
`skill-evaluation-model-changed`.

Prompts contain public fixture evidence and the arm-specific control. The
baseline receives neither instruction, the manual arm receives the fixed
one-line instruction, and the candidate arm receives the frozen generic skill.
They contain no session task, correction, evidence excerpt, account id, wallet
material, host rule, host skill, or local repository file. Fixture selection is
explicit through `selected_plan_task_ids`, `excluded_source_overlap_task_ids`,
and `reserve_plan_task_ids`. Each trial carries its model output and scoring
failures; the response also records model identity, usage, aggregate scores,
and regressions. The catalog is capped at 2 MiB. A completion response is capped
at 128 KiB, retained raw model output at 8 KiB, and the serialized report at
768 KiB.

Installation is allowed only when the candidate passes more of the six plan
tasks than baseline and manual control, passes both applicability probes, and
has no failure on a task either control passed. Replacing or forgetting the
inference credential increments its local revision, races the active operation,
and discards the result with `skill-evaluation-credential-changed`.

#### Installation and recovery

`skill_install_plan {evaluation_id}` requires a passing report whose digest
still matches its review; the daemon resolves the absolute Codex skills root
internally and never accepts a client path. Its response uses only
`$CODEX_HOME/skills/<name>` symbolic locations and contains the exact
`skill_md`, canonical signed `marker_json`, `skill_sha256`, and separate
`marker_file_sha256`.

`occupied: true` makes `can_install` false without
changing the destination. An installable plan is held for ten minutes.

The schema-v2 marker binds the install id, evaluation id, source submission and
evidence ids, tool, name, skill digest, installation time, owner-scope SHA-256,
and device key id. It contains a digest over the domain-separated canonical
signing bytes and an Ed25519 device signature; unknown fields or non-canonical
JSON fail verification.

`skill_install_commit` accepts only `plan_id`, `as_previewed_sha256`, and
`as_previewed_marker_sha256`. Both digests must match the exact bytes returned
by the plan, and the signed marker must still match the identity, owner scope,
review, and evaluation. A plan is single-use, including after a refused commit;
the client must request another plan before retrying.

Commit assembles and syncs the complete marker and `SKILL.md` package in a
private sibling directory, then publishes it with one exclusive atomic
directory rename. Platform-specific publication refuses to replace an existing
target, and the daemon verifies the staged directory identity after the rename.
Failures before publication clean only the unchanged staging directory created
by that transaction. `skill_install_status` repeats exact signed-package
verification after restart and refuses multiple matching lineage records. A
root scan stops after 512 entries.

`skill_install_rollback {install_id, source_submission_id}` first resolves the
signed status and validates the exact two-file package. It then renames the
whole target directory to an ignored quarantine name, which is the logical
rollback commit. Validation or namespace failure before that rename leaves the
loadable target in place. After the rename, the daemon retains the package in
quarantine and renames `SKILL.md` and the marker to names Codex and status do
not recognize. Success returns `removed: true, retained_directory: true`; a
post-rename cleanup race never deletes the retained package.

#### Errors, dispatch, and interruption

Errors use the ordinary response code plus a fixed `error.message`; contributed
text, paths, model bodies, credentials, and private keys never enter a label.
The method-specific labels are:

| Phase | Fixed labels |
|---|---|
| Account and ownership | `account-session-required`, `commons_credential_storage_unavailable`, `session-detail-not-found`, `session-detail-unavailable`, `skill-owner-changed`, `skill-install-identity-unavailable` |
| Candidate | `submission_id-invalid`, `skill-session-not-accepted`, `skill-correction-required`, `skill-family-not-supported`, `skill-source-task-fingerprint-unavailable`, `skill-workflow-capacity`, `skill-candidate-unavailable` |
| Review | `skill-review-invalid`, `skill-candidate-unknown`, `skill-name-invalid`, `skill-description-required`, `skill-description-too-long`, `skill-procedure-required`, `skill-procedure-too-long`, `skill-control-character`, `skill-sensitive-text`, `skill-review-unavailable` |
| Evaluation | `skill-evaluation-invalid`, `skill-review-unknown`, `skill-review-changed`, `skill-evaluation-in-progress`, `skill-evaluation-busy`, `skill-evaluation-credential-changed`, `skill-evaluation-credential-required`, `skill-evaluation-client-unavailable`, `skill-evaluation-catalog-unavailable`, `skill-evaluation-private-model-unavailable`, `skill-evaluation-request-unavailable`, `skill-evaluation-provider-rejected`, `skill-evaluation-funding-required`, `skill-evaluation-response-too-large`, `skill-evaluation-model-changed`, `skill-evaluation-held-out-set-unavailable`, `skill-evaluation-internal`, `skill-evaluation-unavailable` |
| Install plan and commit | `evaluation_id-invalid`, `skill-evaluation-unknown`, `skill-evaluation-did-not-pass`, `skill-install-plan-unknown`, `skill-install-commit-invalid`, `skill-home-unavailable`, `skill-install-root-invalid`, `skill-install-occupied`, `skill-install-plan-changed`, `skill-install-write-failed`, `skill-install-plan-unavailable`, `skill-install-commit-unavailable`, `skill-install-rollback-incomplete` |
| Status and rollback | `skill-install-status-invalid`, `install_id-invalid`, `skill-install-unknown`, `skill-install-not-owned`, `skill-install-modified`, `skill-install-extra-files`, `skill-install-multiple-matches`, `skill-install-scan-limit`, `skill-install-status-unavailable`, `skill-rollback-unavailable` |

Candidate, evaluation, and all four install methods require async dispatch; a
synchronous call returns the matching `skill-*-requires-async` label. Review is
local and remains available through the synchronous dispatcher.

There is no separate skill cancellation method. A credential revision cancels
evaluation as described above, an owner change drops the previous owner's held
state, and operation guards restore `Reviewed` or `Evaluated` when evaluation,
planning, or installation exits before its success transition. Expired and
consumed plans return `skill-install-plan-unknown` and require a fresh preview.

### The public profile

Three methods, one shape. `set_public_profile` and `clear_public_profile`
call the server's `PUT` and `DELETE` on `/v1/community/profile`;
`get_public_profile` reads a local cache and makes no network call at all.

```json
{
  "on_roster": true,
  "handle": "manian",
  "bio": "Ships billing systems by day.",
  "public_since": "2026-05-12T09:31:00Z",
  "public_url": null
}
```

`set_public_profile` adds `handle_persisted`; `clear_public_profile` adds
`withdrawn: true` and `handle_persisted`. Both are otherwise this shape, so
a client parses one profile whichever call it made.

**"Go public" is TWO calls, not one.** `set_consent_scopes` with
`public_attribution` added to the scope list, and then
`set_public_profile`. Neither implies the other: the scope records what the
contributor agreed to, and the second call is what actually puts a row on
the roster; a dialog that only sets the scope leaves the contributor
believing they are listed when nothing was published.

**The server authorizes against the claim's grant ceiling, not the local
scope list**, and the daemon deliberately does not pre-check
`consent_scopes` before calling. These calls mint an empty-scope claim,
which the issuer resolves to the caller's full grant ceiling, so the local
set can be *narrower* than what the credential actually carries -- refusing
locally would refuse contributors the server would have allowed. If the
server refuses, the contributor's remedy is to enroll again with
`public_attribution` in `scopes`, not to change anything locally.

**`bio` is required, and `null` is how you publish none.** The server
upserts with `bio = excluded.bio`, so the `PUT` replaces the *whole*
profile: there is no "leave the bio alone", and a call that omitted `bio`
would silently erase a published one on a handle rename. Omitting the key
is `bad_params` / `bio-required-or-null`. Send `"bio": null` to publish no
bio and `"bio": "…"` to publish one. (The CLI refuses the same ambiguity
with its `--bio` / `--no-bio` pair.)

**`get_public_profile` is a local cache, and a client must present it as
one.** There is no `GET /v1/community/profile` -- the server derives the
principal from the authenticated request and offers a contributor no
read-back of their own row -- so this reports what *this device* last
published: the handle, bio, and roster date the server returned on the last
successful `set_public_profile`, cleared by a successful
`clear_public_profile`. It is not a live read, and a profile claimed from
another device does not appear here. `on_roster` is simply whether a handle
is cached.

**`public_url` is always `null`.** The daemon knows the ingest origin it
uploads to, not the origin the community website serves profiles from.
Inventing one would give a "View public profile" link that does not
resolve, so the field is reported as `null` and a client that wants that
link must get the origin elsewhere.

**`handle_persisted` is not whether the call worked.** The response is a
success either way: the server already accepted the change, and the profile
is public (or withdrawn) regardless of what happened on this disk.
`handle_persisted: false` means only that the local cache write failed, so
`get_public_profile` will not report this profile until the next successful
`set_public_profile`. Do not render it as a failed save.

Errors, all fixed labels under the taxonomy at the bottom of this document:

| Code | Label | When |
|---|---|---|
| `bad_params` | `handle-required` | no `handle` |
| `bad_params` | `handle-too-short`, `handle-too-long`, `handle-invalid-character`, `handle-invalid-boundary`, `handle-consecutive-separators`, `handle-reserved` | the shared handle rules refused it |
| `bad_params` | `bio-required-or-null` | `bio` omitted (see above) |
| `bad_params` | `bio-invalid` | `bio` present but neither a string nor `null` |
| `bad_params` | `bio-too-long`, `bio-invalid-character` | the shared bio rules refused it |
| `unavailable` | `not-logged-in` | no enrollment on this device |
| `unavailable` | `profile-update-failed` / `profile-withdraw-failed` | the server call failed; the underlying error is never echoed, since it can carry a response body or a URL |

The handle and bio rules are `trace_commons_protocol::community_handle`'s,
the same code the server validates with, rather than a second copy in the
daemon: 3--32 characters of ASCII `[a-zA-Z0-9_-]`, alphanumeric at both
ends, no doubled separator, not a reserved name, and a bio of at most 280
UTF-8 bytes with no control characters except newline. Surrounding
whitespace on the handle is trimmed before validating, and the trimmed form
is what gets published. A client may pre-validate to give live feedback,
but the daemon's refusal is the authority.

The handle and the bio are the one thing on this surface that may appear in
a response, because publishing them is the entire point of the call. They
are still never written to a log line or an audit entry.

### Withdrawal

`withdraw` and `withdraw_bulk` call the server's
`POST /v1/account/traces/{submission_id}/withdraw` (see
`docs/superpowers/specs/2026-08-08-trace-withdrawal-design.md` for the full
design and the three response tiers). A successful `withdraw` reports
`distribution_reach`, one of:

- `not_distributed` -- the trace was `submitted` or `quarantined` and never
  entered the commons. Its content is simply deleted.
- `commons_not_distributed` -- the trace was `accepted` but not yet used in
  any published export or benchmark. Its content is deleted and it is
  excluded going forward.
- `commons_distributed` -- the trace was `accepted` and already included in a
  published export or benchmark. Its content is deleted and it is excluded
  going forward, but copies already distributed cannot be recalled.

**These are the server's names, and two of them were wrong in this document
until 2026-08-10.** It previously said `in_commons` and `distributed`. A client
built from the old text deserialises `not_distributed` correctly and fails on
the other two -- which are exactly the tiers whose message a contributor most
needs to be true. `wire_names_match_the_server` in
`crates/trace-commons-contributor/src/withdraw.rs` pins them; if that test
fails, this table is what to fix.

#### Canonical confirmation copy

Three applications are built from this document, and withdrawal is the one
place where a plausible-sounding phrase becomes a false promise about erasure.
Do not paraphrase per platform. Use these, adapted only for sentence case and
platform punctuation conventions.

**The tier is not knowable before the call, and that shapes everything below.**
The server computes `distribution_reach` during the withdrawal, from live
export membership. A client holds only the local `status`. So:

- local status `submitted` or `quarantined` maps to `not_distributed`
  reliably -- that is the server's own rule, and its copy can be shown before
  the action. `processing` is `submitted` (see `history_rollup`) and maps the
  same way.
- local status `accepted` may resolve to EITHER `commons_not_distributed` or
  `commons_distributed`, and the client cannot tell which. It must show
  **both** bodies before the action, with the `commons_distributed` one given
  the greater weight, and must say plainly that the outcome is decided on the
  server. Showing only the gentler one would be a promise the client is not in
  a position to make.
- an unrecognised status shows the `commons_distributed` body alone, on the
  grounds that the furthest reach cannot be ruled out.

After the call, report the tier the server actually applied, using that tier's
body. Never a generic "withdrawn".

A contributor deciding whether to withdraw needs to know what it will achieve
while they can still change their mind -- which here means knowing the range
of what it might achieve, honestly, rather than a single confident sentence
the client cannot support.

| tier | confirmation body |
|---|---|
| `not_distributed` | "This trace never entered the commons. Withdrawing deletes it. Nothing was distributed and nothing needs recalling." |
| `commons_not_distributed` | "This trace is in the commons but has not been included in any published export or benchmark yet. Withdrawing deletes it and excludes it from everything published from here on." |
| `commons_distributed` | "This trace has already been included in a published export or benchmark. Withdrawing deletes our copy and excludes it from everything published from here on, **but copies that have already been distributed cannot be recalled.** Withdrawing does not undo that." |

Rules that bind every application:

1. **Never a generic "withdrawn".** The tier determines what actually
   happened, and collapsing three outcomes into one word is the specific
   failure this table exists to prevent.
2. **Never claim more erasure than the tier achieved.** In particular
   `commons_distributed` must not be phrased so a contributor could come away
   believing distributed copies were retrieved.
3. **Withdrawal does not reverse settled credit.** Do not state or imply that
   it does. (Revocation used to claw credit back; that is being removed.)
4. **`not_found` must not disclose which.** The server deliberately answers
   the same way whether a submission belongs to someone else or does not exist
   at all, so that account enumeration is impossible. An application must
   therefore say something like "no trace with that id under your account",
   and must NOT say "that trace belongs to someone else" or "that trace does
   not exist" -- either phrasing leaks precisely what the server refuses to.
5. **`confirmation_prompt` in the Rust client takes a `reach` the caller does
   not have pre-action.** It is usable for the after-the-fact message, or with
   a deliberately chosen worst case; it is not a pre-action lookup. Do not
   build a flow that assumes the tier is known before the request.
6. **Bulk withdrawal spans tiers.** `withdraw_bulk` reports only counts, so a
   bulk confirmation cannot promise a per-tier outcome. It must say that the
   selected traces may fall into different tiers and that some may already
   have been distributed. If an application cannot say that clearly, it should
   not offer bulk withdrawal.

`withdraw_bulk` withdraws every submission currently at `status` in the
local history cache (one of `submitted`, `quarantined`, or `accepted`; not
`withdrawn` itself, and not the `other` bucket `history_rollup` reports,
which covers statuses this client has no stable name for). A `submitted`
selector also takes in `processing` rows, which `history_rollup` counts as
`submitted`; `processing` is not a selector of its own. It reports
`withdrawn` and `failed` counts rather than per-submission detail -- a
partial failure does not fail the whole call, and a contributor can retry
individual traces with `withdraw` if some did not go through.

Both update the local history cache immediately (the record's `status`
becomes `withdrawn`) so a contributor sees the effect without needing a
`refresh_history` round trip first.

Neither acts on a row marked `previous_account` (see ["History from a
previous account"](#history-from-a-previous-account)): the current account
cannot withdraw it. `withdraw` answers `unavailable` / `previous-account`
for one, ahead of the account-session check and with no call made, and
`withdraw_bulk` leaves such rows out of its targets and its counts. A
client should not offer Withdraw on such a row.

**Both methods answer `unavailable` / `account-session-required` today,
always**, before ever attempting the call. Withdrawal is authenticated by an
account session -- deliberately not the device key that authenticates every
other call in this contract, so withdrawal survives losing the device that
submitted the trace -- and this daemon does not yet acquire or store one; it
only ever holds a device key. `account-session-required` is a distinct,
documented error rather than a generic failure so a calling shell can route
the contributor to account sign-in instead of showing a dead end, once
account sign-in exists to route to. Acquiring an account session is separate
work, tracked outside this document; nothing in this contract should be
read as that flow already existing.

### Adding model training to sent traces

A trace sent without the `model_training` use ("Train coding models") has
its scoring award withheld (`policy_mismatch`). The contributor can add that
use to traces already sent, and those traces then earn the award
(owner decisions 2026-10-28). Both methods relay
`/v1/contributors/me/model-training-consent` on the device's status claim,
the credential `submit::status` uses; neither needs an account session.

- `model_training_consent_status` answers `eligible_count` (every eligible
  trace) and `submission_ids` (the oldest 500 of them). A trace is eligible
  when it is this contributor's (this device's principal, or its account's),
  `accepted`, not withdrawn, revoked, purged or expired, and does not carry
  `model_training`. Quarantined and still-processing traces are not
  eligible.
- `model_training_consent_grant` takes exactly one of `all_eligible: true`
  or a non-empty `submission_ids` of at most 500 ids; anything else is
  refused with `bad_params` and `selection-required` or
  `submission_ids-invalid`. Nothing is preselected: a shell sends this only
  after the person chooses. The answer is the server's, per trace:
  - `outcome`: `granted` (added now), `already_granted` (a repeat, or sent
    with the use), or `not_eligible` (nothing changed).
  - `granted_at`: when the use was added, set by the server when it
    accepted the grant, never earlier. Absent for a trace sent with it.
  - `award`: `credited` (the withheld award is written, now or before),
    `pending` (not scored yet, or the award could not be checked this time;
    granting again retries), or `none` (no award follows: the trace did not
    pass scoring, or its award was withheld for another reason, named in
    `award_withheld_reason`).
  - `remaining_eligible`: eligible traces left, for a contributor with more
    than 500.

  `all_eligible` asks the server again while traces remain (500 per call,
  at most 20 calls), and the answer carries every call's results. A grant
  asks the history poller to read statuses back at once.

The grant is add-only: it adds the `model_training` consent scope and
allowed use and removes nothing. Taking a use back is withdrawal. The trace
is not scored again; only its withheld award is re-run, and it is paid,
held and settled like any other award.

Refusals carry `unavailable` and a fixed message, never a server body:

| Message | Meaning |
|---|---|
| `model-training-not-permitted` | The device's grant ceiling, or the deployment's policy, does not include model training. Do not offer the grant. |
| `model-training-consent-unavailable` | The server cannot record a grant, or predates the route. |
| `model-training-consent-failed` | Anything else: no identity, a failed claim, transport, a server error. |
| `not-logged-in` | No enrollment on this machine. |

`model-training-consent-bad-selection` comes back with `bad_params` if the
server refuses the selection.

### Connecting inference

K12 of the connect-and-forget consent design
(`docs/superpowers/specs/2026-09-23-connect-and-forget-consent-design.md`):
an invited contributor gets a redaction witness by deliberately connecting
inference, never as a side effect of joining. The five
`inference_connection_*` methods call the server routes described in
`docs/operator/inference-connection.md`. All five are asynchronous only (the
synchronous entry point answers `inference-connection-requires-async`) and all
five present the **account session**, never the device key; without a live
one they answer `unavailable` / `account-session-required` before any network
call, exactly as withdrawal does, so a shell routes the contributor to account
sign-in. A session the server rejects (expired, or a device bearer) is the same
label. A rotated session the server hands back is kept whatever the outcome,
and a result carries `credential_warning` when it could not be stored.

The flow a shell drives:

1. `inference_connection_offers` lists the operator's offers. Each offer is
   identifiers and digests only; the daemon refuses the whole list
   (`inference-connection-response-invalid`) if any offer is malformed, rather
   than showing a subset. The disclosure copy is the shell's own; the server's
   description text is not passed through. Shells take it from
   `consent_copy::inference_connection_disclosure(disclosure_version)`, which
   answers `None` for a version the build cannot describe; such an offer is
   not offered. The Tauri onboarding's optional connect-inference step
   (`consent_copy::inference_connection_copy`) is the first caller.
2. The shell shows one offer and the disclosure its `disclosure_version`
   names, and on the contributor's choice calls `inference_connection_select`
   with **exactly** that offer's `offer_id`, `provider_id`, `revision`,
   `config_digest` and `disclosure_version`, plus `confirmed: true` --
   refused (`bad_params` / `inference-connection-confirmation-required`)
   without it, even with an otherwise well-formed offer. (Before this
   existed, the only place this was ever checked was the Tauri shell's own
   command layer, which refused locally and never forwarded the choice; a
   raw caller had no such floor.) The daemon sends those values
   unchanged (`provider_id` is not sent; it is bound into the digest check
   below) and fills in nothing. Pass `expected_current_version` as the `state_version` from
   `inference_connection_current` when replacing an existing selection
   (including selecting again from a new device); omit it when there is none.
   Pass `idempotency_key` to make a retry of the same choice safe; the daemon
   generates one when it is absent. A response naming any other revision,
   digest or disclosure is refused (`inference-connection-response-invalid`).
   The daemon then recomputes `config_digest` from the witness URL, signing
   address, pins and receipt endpoint the response carries, and `revision`
   from that digest with the offer's `offer_id` and `provider_id`, using the
   protocol crate's `encode_config` / `encode_revision` -- the same functions
   the server publishes digests with. Material that does not hash to the
   chosen digest is refused (`inference-connection-digest-mismatch`) and
   nothing is held. A successful select on this device also removes this
   device's previously installed witness at once (`previous_witness_removed:
   true`), because the server has just revoked that connection.
3. **Selecting installs nothing.** The witness material the server returns is
   held on this device only. The shell then asks the contributor, separately,
   whether to use this witness on this device, and on confirmation calls
   `inference_connection_install` with the `connection_id`, `config_digest`
   from the select result, and `confirmed: true` -- refused
   (`inference-connection-confirmation-required`) without it, same as
   `inference_connection_select` above. The daemon re-checks the held
   material against its digest (`inference-connection-digest-mismatch`), then
   re-reads the account's selection; if it was disconnected or replaced since,
   the answer is `inference-connection-not-current`, and if its revision was
   retired, or the account reports it with another revision, digest or
   disclosure, it is `connection_reselection_required`. Either way nothing is
   written and the held selection is discarded. If this device selected again
   while the install was asking the server, the install answers
   `inference-connection-selection-replaced`, writes nothing, and the newer
   selection stays held. The daemon re-reads the config and its state file
   after the network call and changes only the witness fields, so config
   written meanwhile is kept.
4. Install writes `witness` (`url`, `signing_address`,
   `expected_measurements`, exactly as returned) and, when the selection
   carries one, `inference_receipt_endpoint`. Nothing else in the config
   changes; `admission_evidence` keeps an existing witness's value and is off
   on a first installation. An absent receipt endpoint leaves the configured
   one alone and carries no inference provenance claim. The pins must parse
   and an operator allowlist, when set, must admit the witness host
   (`inference-connection-witness-refused`); a receipt endpoint must pass the
   same checks a published one does at signup
   (`inference-connection-receipt-endpoint-refused`).

**Installing changes the witness, so it voids armed grants.** A new witness is
a new recipient under R6: the watcher's next grant sweep voids every armed
`auto_upload` project and the automatic grant made under the old terms,
writes `auto-upload-voided` / `automatic-grant-voided`, and raises void
notices (see "Void notices"). That is intended. A shell should say so before
the contributor confirms installation, and must not re-arm on their behalf.

**One installed device per account.** A selection is an account record, not
permission for a device to install anything, and the server returns witness
material only in the select response -- `inference_connection_current`
carries identifiers and digests, never a URL or pin. So a device can install
only what it selected itself: on a device that did not select,
`inference_connection_current` reports the selection with
`installed_on_this_device: false` and `pending_install: false`, and
`inference_connection_install` answers `inference-connection-select-required`.
Because every select revokes the account's live connection and mints a new
`connection_id`, **at most one device per account holds an installed
witness, and installing on another device replaces it.** When device B
selects, device A's connection is revoked; A's next
`inference_connection_current` reports `revocation_applied: true`, A's
witness is removed, and -- being a witness change -- A's armed grants are
voided (see above). If A selects again, B loses its witness the same way. A
shell should say so before a contributor selects on a second device. Login,
invite redemption and the capability reads never select.

**A selection grants no other consent.** No folder, trace, raw-session,
consent-scope or standing contribution consent follows from selecting or
installing, and none of these methods changes a project mode.

**A retired revision.** When the operator replaces the selected entry,
`inference_connection_current` reports `selection.reselection_required: true`
and changes nothing on this device; select and install answer
`connection_reselection_required` and install nothing. The current operator
configuration is never substituted for what the contributor chose: the shell
shows the current offers and the contributor chooses again. A witness already
installed from a retired revision stays installed until the contributor
reselects or disconnects, because the connection is still the account's live,
unrevoked selection -- retirement only means the operator now offers
something else -- and removing it unprompted would void the contributor's
grants for a change they did not make; an operator who must stop use of a
witness revokes the connection, which every device applies.

**Disconnect.** `inference_connection_disconnect` first removes from this
device exactly what the installation wrote -- the witness and receipt
endpoint, where the config still holds those values -- and only then asks the
server to revoke the named connection. The local step never waits on the
server: with no account session, an unreachable commons, or a refusal, the
witness is still removed and the call succeeds with `disconnected: false`,
`server_disconnect: "pending"` and `server_refusal` set to the label
(`account-session-required`, `inference-connection-unavailable`, ...); the
shell resolves that (for example by signing in) and calls disconnect again to
finish the server side. `server_disconnect: "revoked"` (with `disconnected:
true`) is a completed revocation, and `"not-found"` means the server holds no
such live connection. A witness configured some other way is left alone
(`local_witness_removed: false`). When the connection this device installed is
found no longer live -- disconnected or replaced from another device, or
reported with a different revision, digest or disclosure --
`inference_connection_current` removes what it wrote the same way and reports
`revocation_applied: true`. New use stops once the revocation is observed; an
offline device keeps its settings until it next asks. Nothing already
disclosed is recalled, and no provider credential is revoked.

Refusal labels, all `unavailable` unless noted: `account-session-required`,
`not-logged-in`, `connection_reselection_required`,
`inference-connection-version-conflict` (the account changed; re-read
`inference_connection_current`), `inference-connection-idempotency-conflict`,
`inference-connection-account-ineligible`,
`inference-connection-offer-invalid` (no such offer, or not its current
revision), `inference-connection-not-found`,
`inference-connection-response-invalid`,
`inference-connection-digest-mismatch`, `inference-connection-unavailable`,
`inference-connection-select-required`,
`inference-connection-selection-replaced`,
`inference-connection-confirmation-mismatch`,
`inference-connection-not-current`, `inference-connection-witness-refused`,
`inference-connection-receipt-endpoint-refused`,
`inference-connection-state-unreadable`,
`inference-connection-state-write-failed`, `config-write-failed`,
`audit-write-failed`. A missing or malformed param is `bad_params` with the
param's name (or the protocol's label, such as `digest_invalid`) as message.

Audit rows, label-only: `inference-connection-selected` (`detail`: the
`offer_id`), `inference-connection-installed` (`detail`: `witness` or
`witness,receipt-endpoint`; written before the config), and
`inference-connection-disconnected` (`detail`: `local-witness-removed` or
`nothing-installed-here`, then `,server-revoked`, `,server-not-found` or
`,server-pending`), plus `inference-connection-revocation-applied` when an
installed witness is removed other than by disconnect (`detail`: `not-live`,
`configuration-changed`, or `replaced-by-selection` for a select on this
device). No URL, signing address, pin, token or
connection id is written. The per-device state (a selection awaiting install,
and what was installed) is in `daemon-inference-connection.json` and is
removed at logout.

## Native network additions: C3 (#1173)

**Contract-only baseline (2026-10-01).** This section specifies additive
interfaces before behavioral implementation. It does not assert that these
methods are registered or that a pilot recording, signed app or deployment
exists. Check `hello.methods` before calling a new method; absence means
unsupported (`unknown_method`), never an empty result. Existing methods and
fields retain their contracts. The tables distinguish a reusable backend from
an implemented daemon method. Implementations may add response fields; callers
must ignore fields they do not recognize.

All JSON blocks in this section are **SAMPLE**, synthetic contract examples,
not pilot observations. C1 may use them only in debug and previews, clearly
marked `// SAMPLE`; release builds never substitute them for unavailable data.
The normal IPC envelope carries the objects below as `params` and `result`.
Dates use RFC3339, UUIDs are strings, counters are nonnegative integers and
unknown amounts are `null`, never zero. Errors use the existing taxonomy with
fixed labels; never pass a remote response body, URL, invite, token or platform
error string into `error.message`.

| Method | Parameters | Reply | Support at contract baseline |
|---|---|---|---|
| `inference_summary` | `since?`: RFC3339; default previous 24 hours | `readable`, `window_hours`, `observed_at`, `summary` | IronWire summary exists; daemon wrapper new |
| `inference_call_proof` | `call_id`: positive integer | `call_id`, `proof`, `checked_at`, `checks`, `readable`, `found` | Stored proof labels exist; method and registration new |
| `model_spend` | none | `known`, `scope`, `source`, `since`, `models`, `reason_label` | Organization-wide provider billing; see the Z4 source contract below |
| `private_ai` | none | `on`, `state`, `port`, `disclosure` | Hosting state and Rust disclosure exist; wrapper new |
| `set_private_ai` | `on`: boolean; `confirmed: true` when enabling | same as `private_ai` | Reuses existing async hosting lifecycle; wrapper new |
| `mission_catalogue` | `limit?`: 1–50, default 20; `before?`: UUID | `kind`, `catalogue`, `disclosure` | Public skill-evaluation catalogue/client exist; IPC new |
| `invite_lookup` | `code`: full invite URL | protocol `InviteLookupResponse` | Issuer lookup/client exist; IPC new |
| `first_run_estimate` | none | protocol `FirstRunEstimate`: `usd_micros_per_accepted_trace?` (`{min, max}`), `{}` when the commons publishes none or cannot be reached | Anonymous `GET /v1/public/first-run-estimate` on the configured commons, or the channel's account origin before enrollment; no shell asks it since 2026-11-04, when Traces moved to the one `first_run_copy` request; kept so a figure can return |
| `first_run_copy` | `trace_count`, `total_bytes` (whole numbers, the shell's own figures) | `found_credit`, `found_could_credit`, `credit_depends?`, `source` (`commons` or `fallback`); always answers | The daemon coarsens both figures (two significant figures; bytes to whole MiB first) and sends them in an anonymous `POST /v1/public/first-run-copy` to the same commons as `first_run_estimate`, waiting 4 s. Lines that fail validation, any failure status, a timeout or no commons give the protocol's default lines with `source: fallback` |
| Native account methods | see below | token-free replies below | Server routes exist; daemon and native adapter new |
| `history_rollup` | none | existing optional `community` | Already implemented; authoritative standing surface |

### `inference_summary`

SAMPLE request: `{"since":"2026-09-30T00:00:00Z"}`. SAMPLE result:

```json
{
  "readable": true,
  "window_hours": null,
  "observed_at": "2026-10-01T00:00:00Z",
  "summary": {
    "enabled": true,
    "receipts": true,
    "since": "2026-09-30T00:00:00Z",
    "groups": [{
      "model": "example-model", "backend": "nearai", "route": "routed",
      "work_kind": null, "calls": 3, "priced_calls": 2, "cost_usd": 0.02,
      "proof": {"verified":1,"gateway_only":1,"unattested":0,"pending":1,"unavailable":0,"failed":0,"outside":0,"unrecorded":0}
    }],
    "routed": {"calls":3,"priced_calls":2,"cost_usd":0.02,"proof":{"verified":1,"gateway_only":1,"unattested":0,"pending":1,"unavailable":0,"failed":0,"outside":0,"unrecorded":0}},
    "outside": {"calls":0,"priced_calls":0,"cost_usd":0.0,"proof":{"verified":0,"gateway_only":0,"unattested":0,"pending":0,"unavailable":0,"failed":0,"outside":0,"unrecorded":0}},
    "unknown": {"calls":0,"priced_calls":0,"cost_usd":0.0,"proof":{"verified":0,"gateway_only":0,"unattested":0,"pending":0,"unavailable":0,"failed":0,"outside":0,"unrecorded":0}}
  }
}
```

`summary` preserves the Cargo-pinned IronWire `/_ironwire/summary` shape,
including its `(model, backend, route, work_kind)` groups and route totals;
it does not rewrite the upstream DTO into one row per model. The contributor
validates bounds, counter consistency, finite nonnegative prices and safe
labels before exposing it. Arbitrary backend text is not a verified provider
identity. `route` and proof counts come from stored proof statuses; no inference
from the backend's spelling. A future bounded upstream `work_kind` string
contributes to the opaque group identity, but is not displayed: this client
returns `work_kind: null` until classification has an approved display contract. The summary contains no protocol family; do not invent `family`.

`cost_usd` is **registry-priced cost, not billed spend**, including for an
`api_key` backend. `priced_calls < calls` means incomplete pricing. Only
`verified` counts are model proof; `failed` stays distinct. `enabled: false`
means capture is disabled, not an observed empty window. `receipts` reports
the upstream receipts setting, not that every call was verified.

SAMPLE unavailable result:

```json
{"readable":false,"window_hours":24,"observed_at":null,"summary":null}
```

A refused, malformed, stale or unreachable read must not manufacture empty
measured groups. `window_hours` is 24 for the default window and `null` for an
explicit `since`; `summary.since` is the authoritative lower bound. Polling is
bounded, authenticated to the existing loopback control API, content-free and
read-only. It never fetches prompts, responses or receipt bodies.

**C1 migration:** `InferenceSummary.models` / `ModelSummary` in #1175 were
explicitly provisional. Decode this wrapper and the actual upstream DTO;
identify group rows by `group_id`, with all grouping fields as the legacy
fallback, never by `model` alone. A separate
view projection may aggregate per model but must retain incomplete pricing,
route/proof distinctions and the distinction between unknown and empty.
This contract does not authorize editing the teammate's open branch.

### Proof detail and billed spend

SAMPLE `inference_call_proof` request: `{"call_id":412}`; SAMPLE result:

```json
{"call_id":412,"proof":"gateway_only","checked_at":null,"checks":null,"readable":true,"found":true}
```

This is a lookup of the stored `inference_calls` label, not a fresh attestation
check. The ledger records neither a check timestamp nor detailed checks, so
`checked_at` and `checks` are always `null` for this source. For an absent row
return `found:false, proof:"unrecorded"`; for an unreadable ledger also return
`readable:false`. Neither case asserts `outside` or verification. A zero,
negative or noninteger `call_id` is `bad_params` / `call-id-invalid`.

SAMPLE `model_spend` request: `{}`; SAMPLE result:

```json
{"known":false,"since":null,"models":[],"reason_label":"billed-model-spend-unavailable"}
```

This unknown result is returned when authoritative provider billing is
unavailable; it is never a zero balance. The Z4 source contract below defines
known organization-wide provider rows, their window, exact nano-USD amounts
and rounded display amounts. IronWire summary prices, backend kinds,
account-wide NEAR AI balance and the existing harness daily price estimate
cannot be converted into billed-per-model facts.

### Private AI switch

SAMPLE `private_ai` request: `{}`; SAMPLE result:

```json
{
  "on": false, "state": "off", "port": null,
  "disclosure": "While it is on, anything else running on this computer can send calls through it as well, charged to the accounts you have set up here. On a computer only you use that is your own software; on a shared one it is anyone who can log in."
}
```

SAMPLE `set_private_ai` request: `{"on":true,"confirmed":true}`. Both replies
separate the requested setting (`on`, nullable when unreadable) from the actual
`private_inference_state.state` and port documented under `set_settings`.
`stopping`, `running_elsewhere`, `start_failed` and `crashed` are not running.
An unreadable read uses `on:null, state:null, port:null`, not `off`.

The disclosure is the existing Rust `private_inference_copy::OFFER_EXPOSURE`,
returned from the core, not authored by Swift. Enabling requires the person's
explicit answer after the core disclosure; a missing/false `confirmed` is
`bad_params` / `confirmation-required`. Disabling requires `on:false` and
may omit `confirmed`. The wrapper uses the existing async `set_settings`
validation/persistence/reconciliation for `private_inference`. Only confirmed
enabling marks `private_inference_offer_seen`; disabling preserves its prior
value, so writing off cannot suppress an offer that was never shown. The
wrapper does not create another proxy lifecycle.
Enabling does not repoint tools, select a provider, grant body/contribution
consent, or enroll an account. Turning off stops only the owned instance.

Z5 extends existing `tool_destinations` additively; its existing fields retain
their shape. Observed `outside` calls may traverse the owned proxy while their
provider remains unknown. A tool default is still `basis:"tool_default"`, not
observed traffic. An owned-loopback hub uses actual hosting state/port; no
SSH/dev-server discovery or unobserved bypass traffic is claimed. K14 retains
ownership of counts, tool attribution and new-call events.

### Catalogue, standing and invite lookup

SAMPLE `mission_catalogue` request: `{"limit":20}`; SAMPLE result:

```json
{
  "kind": "skill_evaluation",
  "disclosure": "SAMPLE: catalogue disclosure from the Rust core",
  "catalogue": {
    "schema_version": 1,
    "entries": [{
      "mission_id": "00000000-0000-4000-8000-000000000001",
      "program_id": "00000000-0000-4000-8000-000000000002",
      "package_sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
      "offer_version_hash": "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
      "task_preview": "SAMPLE: evaluate a reviewed skill package against its controls.",
      "published_at": "2026-10-01T00:00:00Z"
    }],
    "next_cursor": null
  }
}
```

`disclosure` carries the Rust-owned catalogue consent explanation; the SAMPLE
placeholder is not release copy and grants no copy approval. `catalogue` is the unchanged protocol `MissionCatalogPage` from anonymous
`GET /v1/missions`, read through the existing bounded, no-redirect
`MissionCatalogClient`. `before` is the previous page's `next_cursor`;
`package_sha256` is bare lowercase hex and `offer_version_hash` is `sha256:`
plus lowercase hex. `task_preview` is plaintext, at most 240 Unicode scalar
values. This is a catalogue of **skill-evaluation packages**, not daily tasks.
An unavailable fetch is `unavailable` / `mission-catalogue-unavailable`, never
an empty successful catalogue. No profile, local signals, match result or
person-specific ranking goes into this request. Matching stays on the Mac;
matching must not trigger a person-specific fetch. An entry grants no execution,
model spend, capture, sending or contribution permission.

The catalogue currently supplies no daily assignments, completion rewards,
levels, streaks, badges or pending-credit range. The commons record is the
settled ledger of record for pending credit (#1118); dollars remain a near.ai
link-out. Daily mission economics and the credit-to-inference bridge remain
unspecified in #1174/#1118. Build the configurable missions server with rewards
off; do not invent reward arithmetic or a `missions[]` DTO with fabricated
credits. Future pending credit must carry its condition and never be described
as earned. Standing
uses the existing `history_rollup.community` unchanged: absent object means no
standing, nullable rank means unknown, and no percentile is implied by rank.

SAMPLE `invite_lookup` request:
`{"code":"https://issuer.example/onboard#SAMPLE-CODE"}`; SAMPLE result:

```json
{"valid":true,"issuer_display_name":"SAMPLE Pilot","credit_range":{"min":1,"max":5,"unit":"points_per_accepted_trace"}}
```

Despite C1's argument name `code`, it carries a **full invite URL**, parsed by
the existing `commands::parse_invite`; a bare code has no issuer and is refused.
Use the configured host allowlist (`allowlist_for(None)` when unenrolled),
never a caller-supplied host override. HTTPS is required except for literal
loopback IP addresses; a hostname such as `localhost` does not grant that
exception. The issuer request is the existing
`POST /v1/invite/lookup` with
`{schema_version:"trace_commons.invite_lookup_request.v1",invite_code}` in its
body, never its URL. This read neither consumes an invite nor enrolls/writes
identity. On invalid invite return the protocol's fixed
`reason_label: malformed|not_found|expired|exhausted|revoked`. Success metadata
may be absent. Transport failure is unavailable, not an invalid invite.

Credit is an operator-set **estimated credit per accepted trace, not yet
settled**, never a payment promise. C1's provisional `CreditRange.unit` comment
`points` must change to the real `points_per_accepted_trace`; lookup credit is
not daily mission credit. Perform lookup for an explicit action, not on every
keystroke. Display-name/range bounds must be validated before presentation.

### Native account identity

An account signs in through NEAR AI (since 2026-10-31). The former
`passkey_*`, `account_bind` and `account_binding` methods are gone
and get the ordinary unknown-method answer. The app receives no native
bearer, NEAR AI token, device key, tenant identity or secret-store reference.

| Method | Parameters | Token-free result |
|---|---|---|
| `account_sign_in` | `ingest_url?` | `{signed_in:true,expires_at}` |
| `account_session_status` | none | `{state,signed_in,expires_at,renewal,renewal_failure,sign_in}` |
| `account_sign_out` | none | `{signed_out:true}` |
| `near_ai_account_sign_in` | none | `{signed_in:true,expires_at}` |

`account_session_status` never waits long for an account-session renewal on a
NEAR AI account: past a two-second wait it answers `renewal:"renewing"` and the
renewal finishes in the background. `renewal:"failed"` carries the class in
`renewal_failure` (see the staging tester guide's renewal log table) while the
10-minute retry wait holds, and for `device_key_revoked` for as long as the
enrolled key is the refused one; otherwise both are null. `sign_in` is `"near_ai"`
for a device enrolled in a `nearai-` tenant, whose Sign in again is
`near_ai_account_sign_in`, and null otherwise. `near_ai_account_sign_in` runs
the provisioning ceremony again with the retained NEAR AI login, ignoring the
10-minute retry wait (but not a revoked key) and signing in a NEAR AI account whose session record was removed
by sign-out; it refuses `near_ai_sign_in_required` when NEAR AI no longer
accepts that login (the shell then signs in to NEAR AI and calls it again),
`device_key_revoked` when the account unlinked this device (the commons
never signs that key in again, so no ceremony runs; sign-out keeps the key,
and only `unenroll` and a new enrollment, with a new key, recover),
`near_ai_sign_in_not_near_ai_account`, `near_ai_sign_in_not_enrolled`,
`commons_credential_storage_unavailable`, or
`near_ai_sign_in_unavailable`. `near_ai_account_enroll` can refuse the same
case as `near_ai_enroll_device_key_revoked`.

With no config, an `ingest_url` is accepted only when its canonical origin
equals the compiled production API origin `https://ingest.tracecommons.ai`;
omitting it selects that origin. A retained unconfigured session must satisfy
the same trust root. Explicit operator configuration retains its host policy.
Once a config or pre-enrollment session pins an origin, a caller cannot
substitute another one.

SAMPLE account status:

```json
{"state":"known","signed_in":true,"expires_at":"2026-10-02T00:00:00Z"}
```

Signed-out status has `state:"known", signed_in:false` and null expiry;
unreadable OS storage has `state:"unknown", signed_in:null` and null
expiry. Raw account identifiers do not cross this status surface. It must not become signed out merely because Keychain refused
a read. Status and sign-out support a pre-enrollment account without creating a
fake config. `account_sign_in` reuses existing browser/PKCE machinery where
its enrollment prerequisites hold; without real enrollment configuration it
refuses with `unavailable` / `account-enrollment-required`. Browser URL exposure is bounded to the live sign-in attempt and
uses the existing URL validation/opening controls. Tokens, rotations and
atomic device/config persistence stay in Rust/Keychain.

A daemon from before 2026-10-31 kept a list of sign-in credentials used on
the Mac (`remembered-passkeys.json` in the state directory). A later daemon
deletes that file when it starts.

## Events

| Event | When | Data |
|---|---|---|
| `snapshot` | immediately after `subscribe` | `{pending[], status}` |
| `queue_changed` | queue contents changed | `{}` |
| `status_changed` | pause/resume, a lapsed timed pause, health changed, a suggestion stamp or switch changed, a history poll found verdict news, dropped waiting news that was taken back or moved to a Never folder, or made a stale `status.nudge` readable again (a routine poll publishes nothing), or a daemon tick found `status.nudge` or `status.idle_sessions` moved by time alone -- an idle threshold crossed, a "Not now" lapsed, the news mark aged out, or the history poll gone stale. The tick compares with the previous tick, so it publishes at most once per change, at most once per `poll_interval_secs`, and never when nothing moved; a change another path already announced may be announced once more | `{}` |
| `digest_due` | batching interval elapsed with pending work, and the master and digest notification switches are on and no standalone re-engagement notification posted in the last hour | `{pending, contributed, contributed_projects, contribution, credit_final, credit_pending, text, fold?}` -- `contribution` is the contribution sentence as the core worded it (credit included, e.g. "2 traces contributed from api. 4.3 credit earned."), or `null` when nothing was contributed; it states every earned figure, and a shell that builds its own digest (Windows) posts it as the contribution half. `text` states the same sentence but, when the digest folds in verdict news, leaves out the credit of the traces that fold already states ("is now final"), so each earned figure appears once on each surface. The fold states a folded trace's credit as it was when the trace went final (a later revision is not stated again), and each part is rounded on its own, so the fold's figure plus `text`'s earned figure can differ from `contribution` by a rounding step; a fold that states no credit (its finals add to under 0.05) covers none. `credit_final` and `credit_pending` are rounded once to tenths and decimal-clean (0 when they round to nothing); `credit_final` is the final credit (a decided figure, 0 included) of those contributions and `credit_pending` the credit still being scored; the digest says the first as "earned" and the second as "pending", and a daemon that predates `credit_final` omits it (read as 0) -- `fold` is `{kind, text}` when the attention arbiter folded a re-engagement sentence in as the digest's third sentence; `text` already ends with it |
| `resync_required` | this client fell behind the event buffer | `{}` |
| `preview_ready` | a scheduled preview finished and was delivered | the same object `preview_request` returns for a cache hit -- see "Scheduled previews" |
| `witness_review_ready` | additive: a `witness_preview_request {background: true}` review finished | `{entry_id, status, summary?, code?, label?, view?}` -- see "Explicit witnessed review" |
| `inference_call_added` | the poll tick read a call from IronWire's log that no earlier tick had (K14) | `{id, tool, model, proof}` -- see below |
| `managed_changed` | a saved model account or managed session changed (see `docs/managed-sessions.md`) | `{revision}` |
| `usage_changed` | additive: the poll tick's ledger read added at least one call while the `insights_ledger_feed` setting is on | `{}` -- see below |
| `history_changed` | the daemon's history poll found verdicts that are new against its own high-water mark (nudge S4); never on the silent first poll; always followed by `status_changed` | `{newly_accepted, newly_held, newly_final}` -- counts from that poll alone; see below |
| `settlement_estimate_changed` | additive: `status.settlement_estimate` changed as a reader draws it -- its rounded band, its "up to" form, or the table or pricing it came from -- or it appeared or went away (a fetch that cleared the table, the `settlement_estimate_enabled` switch turned off). A re-scan that moves only the unrounded total publishes nothing; always followed by `status_changed` | `{}` |
| `near_ai_balance_changed` | additive: the daemon's credit poll counted NEAR AI credit that arrived in the organization Private AI spends from (see "`near_ai_balance`"). A client showing the balance reads it again | `{}` |
| `reengage_due` | **opt-in**: the attention arbiter chose one standalone re-engagement notification this tick; sent only to a subscriber that named it in `subscribe`'s `accepts` | `{kind, title, body, actions: [{id, label}]}` -- see "Re-engagement notifications" below |

`inference_call_added` is published where the daemon already reads IronWire's
`/log`: the poll tick's routing refresh. Nothing is fetched for it and it adds
no poll of its own, so a call is announced on the first tick after it lands
(the daemon's poll interval). Its data is label-only and is the same labels
`inference_calls` puts on that row: `id` (the ledger row id), `tool`,
`model` (the same free-text rule) and `proof` (IronWire's label, or
`unrecorded`). No body, URL, endpoint, session id, digest or token.

- Once per call. New is tracked per ledger by the highest row id announced.
- The first window a ledger reads is the backlog and is not announced; it
  sets the baseline. A ledger rebuilt for a new endpoint starts over the
  same way, and so does one whose ids went backwards (a proxy whose own
  ledger started over). A ledger that started over and climbed past the old
  highest id within one tick cannot be told from one that only grew: its
  rows above the old id are announced, and the rest are never announced.
  Counts on `tool_destinations` are unaffected.
- Rows without an id (a proxy too old to expose one) are never announced.
- At most 64 per tick, the newest kept, so a burst cannot push a subscriber
  into `resync_required`. Re-read `tool_destinations` for exact counts.

`usage_changed` is a coalesced pulse for the Insights glance: at most one
per poll tick, published on the same tick and from the same ledger read as
`inference_call_added` (only a call whose id is above the highest id the
daemon has already seen counts; a row without an id never does), and
only while the `insights_ledger_feed` setting is on (the default; owner
decision D3, settled 2026-10-09). Its data is `{}`; a shell re-reads `insights_glance` for the figures.
An older daemon never sends it, and `hello.events` lists it on one that can.

`history_changed` is published by the daemon's own history poll, which runs
on `history_poll_secs` and about a minute and a half after an upload. Its
counts are what that one poll found, by the same rule as
`status.nudge`'s `verdicts_landed` (see "`status.nudge`"), but counts only:
no credit figure, no label, no submission id. A shell that shows history should re-read
`list_history`; one that shows the suggestion re-reads `status`, which the
`status_changed` that follows tells it to do. A shell that does not know the
event ignores it, as with every event it does not know.

`subscribe` sends a full `snapshot` before any delta, so a client never has to
race `list_pending` against the stream at startup. On `resync_required`, call
`list_pending` and `status` again.

### Opt-in events

Some events are delivered only to a subscriber that asked for them. Today
there is one: `reengage_due`. A subscriber names the ones it can render in
`subscribe`'s optional `accepts`:

```json
{"id": 1, "method": "subscribe", "params": {"accepts": ["reengage_due"]}}
```

- **Absent or `null` `accepts`** (every shell written before this existed):
  the subscriber receives no opt-in event, and the response is
  `{"subscribed": true}` exactly as before. Nothing else about the stream
  changes.
- **An array of strings:** the daemon keeps the opt-in names it recognizes
  and drops the rest, so a newer shell may declare a later event to an older
  daemon without being refused. Ordinary event names are dropped as well;
  every subscriber already receives them. The response echoes what was kept:
  `{"subscribed": true, "accepts": ["reengage_due"]}`. A daemon that predates
  `accepts` answers without the field, which is how a shell tells the two
  apart.
- **Anything else** (not an array, or an array holding a non-string) is
  refused with `bad_params` / `subscribe-accepts-invalid`, and the
  connection keeps whatever subscription it had before.
- **A repeat `subscribe` on the same connection replaces the earlier
  declaration**; it does not add to it. Subscribing again without `accepts`
  withdraws it.

The daemon counts live subscribers per declared event. The attention
arbiter publishes a standalone `reengage_due`, and stamps it against its
caps, only while at least one live subscriber has declared `reengage_due`.
Otherwise the item stays deferred with the reason `no_renderer` and spends
no budget, so an older shell never uses up a slot on a notification it cannot
draw. A declaration ends with its connection, however the connection ends.

The FFI's in-process path (an embedded daemon, no socket) declares through
`tc_subscribe_with_accepts(handle, accepts_json, cb, ctx)`, whose
`accepts_json` is the same array: that subscription receives the events it
declared and counts as a renderer until `tc_unsubscribe` returns. Plain
`tc_subscribe` declares nothing: it never receives an opt-in event and never
counts. A `subscribe` request sent in-process (`tc_call("subscribe",
{"accepts": [...]})`, or any other caller of the daemon's local dispatcher)
registers nothing, so it is validated as above but answered with
`accepts: []`; only `tc_subscribe_with_accepts` declares in-process. On the
attached path both send the declaration in the `subscribe` request and follow
the rules above.

### Re-engagement notifications

On every digest tick the daemon runs the attention arbiter (nudge A2). It
considers two kinds today:

- `idle_sessions` (N1): waiting sessions in Ask-me folders, idle for the
  threshold, that no earlier announcement named, while the shared in-app
  "Not now" is not in force.
- `verdicts_landed` (N2): verdict news from a fresh history poll that no
  earlier announcement covered. News that grew since its announcement is a
  candidate again, under its own interval.

Nothing is a candidate while the daemon is paused, under a consent hold, or
signed out. The arbiter then either folds the strongest candidate into a
digest that posts this tick (`digest_due.fold`), or posts one on its own as
`reengage_due`, or holds every candidate for a labelled reason (quiet hours,
caps, the gap, no renderer, muted). It posts at most one per tick. Every
announcement, folded or standalone, is recorded in the attention log the
caps count against, and the sessions an idle announcement named are not
named again.

```json
{"event": "reengage_due", "data": {"kind": "idle_sessions", "title": "Trace Commons",
  "body": "2 sessions from Codex have been idle for 3 days. Contribute them?",
  "actions": [{"id": "review", "label": "Review"}, {"id": "not_now", "label": "Not now"}]}}
```

Every word is composed by the daemon; a shell posts `title` and `body` as
they are and draws `actions` in order. `id` is `review` (open Traces at the
idle sessions), `see_history` (open History), or `not_now` (dismiss the
notification and send nothing, so the in-app suggestion is not silenced).
The words are DRAFT, NEEDS APPROVAL; the whole fixed table is `tc_nudge_copy_json`. A Traces row's tags ("Fits a
mission", the estimate band and tier, and the band's explainer) are worded
by `tc_nudge_entry_tags_json` from the row's own `mission_fit` and
`credit_estimate`, present only when there is something true to draw. The
digest switch's Settings help is worded by `tc_nudge_digest_help_json` from
`get_settings`' `digest_schedule` and `digest_interval_secs`: the evening
line, or the interval in whole hours with its singular at one hour, and
nothing for an interval that is not whole hours.

## Queue states

`pending`, `approved`, `uploading`, `uploaded`, `refused`, `failed`,
`expired`, `superseded`.

- `expired` means the entry aged out after the TTL (14 days) without a decision. The clock
  is **suspended** while the daemon is unhealthy, so an outage does not
  silently discard traces.
- A session kept on this Mac is `refused` with `reason_label:
  "kept-on-this-mac"`. It never expires, and `undo_keep` returns it to
  `pending`; see "`keep`: Keep on this Mac" above. It is the only `refused`
  entry a contributor can undo.
- `superseded` means the session changed after it was offered. The daemon re-hashes
  before uploading; on a mismatch it sends nothing and creates a fresh
  `pending` entry for the new content. An approval covers content, not a
  filename.
- An approval also covers the **terms** it was given under: the consent
  scopes, the configuration that determines the envelope, and -- if the
  entry was previewed -- the exact redacted envelope that was shown. If any
  of those move before the upload, the approval is revoked and the entry
  returns to `pending` with `consent-scopes-changed-after-approval`,
  `approval-inputs-changed`, or `envelope-changed-after-approval`. Nothing
  is sent. An app should treat these the same as a superseded entry: offer
  it again, previewing afresh.
- `approved` entries can be returned to `pending` with `cancel`, which
  clears the pin along with the rest of the approval, so a re-offered entry
  is previewed or rebuilt afresh rather than carrying the withdrawn
  approval's artifact. An entry approved through `approve` stays untouched
  for its hold window first (see "The approval hold" above), so `cancel` is
  guaranteed to succeed for that whole window. After it, `cancel` still works right up until the upload
  pass claims the entry (`uploading`), at which point it is refused.

## `reason_label` and health taxonomy

| Label | Meaning | Suspends expiry |
|---|---|---|
| `not-logged-in` | no config or no device key | yes |
| `pii-filter-unavailable` | filter configured but unreachable | yes |
| `claim-mint-failed` | issuer refused or failed | yes |
| `ingest-unreachable` | upload failed after retries | yes |
| `privacy-filter-canary-failed` | canary self-test failed | yes |
| `queue-full` | queue at its configured maximum | no |
| `witness-saturated` | approved sessions held because the privacy witness is at capacity; also the `reason_label` on each held entry | yes |
| `session-too-large` | at least one session on disk is past the byte budget its source will read, so it is not being offered | no |
| `dismissed-by-contributor` | declined by hand | n/a |
| `expired-without-decision` | aged out | n/a |
| `session-changed-after-offer` | superseded | n/a |
| `consent-scopes-changed-after-approval` | approval revoked, entry re-offered | n/a |
| `approval-inputs-changed` | an envelope-determining input moved after approval; entry re-offered | n/a |
| `envelope-changed-after-approval` | the envelope that would be sent is not the one previewed; entry re-offered | n/a |

### Health precedence

`status.health.last_error_label` carries a single label at a time, even
though several conditions can be true simultaneously. When more than one
applies, the daemon shows the one with the **highest precedence** below,
listed highest first:

1. `not-logged-in`
2. `privacy-filter-canary-failed`
3. `pii-filter-unavailable`
4. `claim-mint-failed`
5. `ingest-unreachable`
6. `queue-full`
7. `witness-saturated`
8. `automatic-contribution-held`
9. `admission-limit-reached`
10. `session-too-large`

`session-too-large` sits last on purpose: every label above it describes the
daemon, and this one describes a single file on disk. It must never mask an
outage. It is raised by the poll pass when a source declines to read a
session at all, and retracted by the next full pass that reads everything --
a scoped pass over a handful of changed paths may raise it and never clears
it, since one readable session says nothing about the rest of the corpus.
A read that merely *failed* -- a file deleted mid-pass, a momentary
permission or IO error -- does not raise it: that is expected to succeed on
the next poll, and a flag a blip pins on a healthy daemon is one nobody will
trust.

`daily-cap-reached` is retired with the daily upload limit: no daemon in
this revision sets it, and the shells no longer map it. A shell attached to
an older daemon that still sets it shows no message about the cap.

Rationale: states the contributor can act on outrank states they can only
wait out. An application should not attempt to infer or reconstruct this
order itself; treat `status.health.last_error_label` as the one label to
render, and use `queue_outcome_counts` / `list_audit` for supplementary
detail, not for picking a different label to show instead.

## Preview build failures

`preview`, `preview_request`'s `preview_ready` event, `approve`'s
`skipped[].reason_label` and the C ABI's preview open report a failed
redaction build under one fixed label from this closed set. The daemon
matches the build's own error against the set and never forwards its text;
anything else is `preview-failed`.

| Label | Meaning |
|---|---|
| `preview-failed` | Fallback: the build failed for a reason not listed here |
| `witness-review-required` | A witness is configured and the entry has no certified review; see "Explicit witnessed review" |
| `preview-timed-out` | The build ran past the preview build deadline and was abandoned |
| `parse-failed` | The session file could not be read or parsed |
| `pii-filter-unavailable` | The configured privacy filter could not be built or reached |
| `redaction-panicked` | The redaction pipeline panicked on this session; a retry in this build meets the same panic |
| `trace-redaction-failed` | The redaction pipeline failed, possibly transiently |
| `secret-leak-detected` | A credential was found in metadata the redactor cannot rewrite |
| `metadata-key-collision` | The redactor rewrote two metadata keys into one |
| `correction-credential-detected` | `approve` only, `bad_params`: see the `approve` table |

**Deadline.** One interactive build -- a card, a pinning build, or a witness
review -- is given seven minutes. The bound is sized from the slowest
legitimate build, a witness review: the quote and the collateral (30 s
each) and the review request (330 s: the witness's own 300 s request bound
plus room for its answer).

**Log.** Each failure is written to `daemon-errors.log` as one label line,
`preview_build_failed reason=<label>` with hyphens written as underscores, at
most once a minute per label. No entry id, path, URL or trace text.

## Error codes

`unknown_method`, `bad_params`, `not_authorized`, `busy`, `unavailable`.

`error.message` is always a fixed label. The ones `preview_body` adds are
`unknown-entry-id`, `offset-invalid`, `limit-invalid`,
`body-digest-invalid`, `body-digest-required` (all `bad_params`), and
`preview-body-changed`, `preview-failed`, `approved-envelope-unavailable`
(all `unavailable`).

`preview_turns` reuses that set -- `unknown-entry-id`, `body-digest-invalid`
and `body-digest-required` (`bad_params`), `preview-body-changed`,
`preview-failed` and `approved-envelope-unavailable` (`unavailable`) -- and
adds one of its own, `preview-turn-index-failed` (`unavailable`), for a body
that resolved but could not be indexed exactly.

The harness methods add `id-required`, `action-invalid`, `harness-unknown`,
`harness-no-destination` and `plan-id-invalid` (all `bad_params`), and
`harness-plan-unknown`, `harness-config-changed` and `harness-commit-failed`
(all `unavailable`). A refusal that is a fact about the machine rather than
about the call -- an unparseable config, a tool that is not installed -- is
**not** an error: it is a `harness_plan` `outcome`. See "The harness list".

`not_authorized` is retained in the error taxonomy for forward
compatibility but is no longer returned by any method in this version --
the `v1` terminal-only gate that used it was removed (see "Authorization"
above).

### Token distribution contribution

`token_distributions_contribution` is a boolean, default `false`. It grants
permission to include token probabilities and alternatives in explicit witness
reviews. It does not enable Ironwire capture. Capture must be configured for an
exact supported backend/model pair, and `ironwire_attested_bodies` must also be
allowed before raw evidence goes to the configured, pinned witness.

When enabled, review requires an exact capture digest match, a bounded snapshot
lease, a verified provider receipt, and an ingest endpoint advertising the
restricted bundle policy. Missing support is a refusal, never a transcript-only
fallback. Changing this setting invalidates incompatible queued approvals.

The certified manifest and payload are pinned locally before approval. Upload
reuses those exact bytes and resumes missing objects. Only a destination-bound
durable receipt authorizes successful-submission cleanup. A separate three-day unapproved (seven-day approved)
review expiry abandons old local payloads and releases their own leases; it does
not imply successful submission. Logout deletes local token review state. Agent
session files are never deleted by this mechanism.

### Local token storage

`token_capture_enabled` is an optional boolean override for the hosted Ironwire
proxy. `false` stops future token captures; `true` requires explicitly configured
backend/model targets. An absent override honors the proxy configuration. This
setting does not authorize contribution or sending raw bodies to the witness.
Changing it cycles the hosted proxy. External proxies keep their own settings.

| Method | Parameters | Result |
| --- | --- | --- |
| `token_storage_status` | none | Content-free local byte counts, pending releases, review counts and lease renewal status |
| `remove_token_local_copies` | none | Updated status after removing submitted local payloads |
| `discard_token_reviews` | `confirmed: true` | Updated status after discarding unsubmitted token reviews; approved/uploading reviews require undoing approval first |

The CLI exposes these through `daemon token-storage`, `--cleanup`, and
`--discard --confirm`. Capture intent can be set with
`daemon settings --set token_capture_enabled=true` after configuring qualified
targets. Lease expiry is reported only when confirmed by the capture store.
Failed renewals and releases remain durable and retry with bounded backoff.
Server withdrawal is a separate action; local cleanup never deletes original
agent session files or another destination's capture lease.

Single-submission `withdraw` also returns an optional `token_deletion_note` from
shared Rust copy. It distinguishes pending deletion, a retention hold, completed
server-managed deletion and an unknown result. This does not claim deletion from
backups or previously distributed copies. Older servers omit the field.

## Moving a legacy invite identity

A daemon enrolled with a legacy `tenant-…` invite can move to the
contributor's NEAR AI account, only when the contributor asks
(`legacy_invite_migrate`). `status.legacy_invite_migration.offered` is true
while the config is a legacy invite identity enrolled without an instance
and no move has happened. Nothing moves otherwise: coexistence is the
default, and a pooled (shared event) invite is refused by the server with
`legacy_migration_tenant_pooled` and keeps working.

The daemon, in order: stages a second device key; provisions it into the
NEAR AI account with the retained NEAR AI login; requires an affirmative,
`ready` `/v1/account/contribution-status` for that account; asks ingest for a
challenge, signs the #1066 statement with the legacy device key, and
verifies the countersigned record against its own legacy key and the account
it signed into; then, under the watcher's pass lock, writes the new config,
promotes the staged key and stores the new session together, re-records
every armed folder's grant with the new identity term and nothing else, and
retires the legacy key last. Once committed, it revokes the legacy account
session on the server (`POST /v1/account/logout` with that session;
best effort, audited as `legacy-account-session-revoked` or
`-revocation-failed`, and reported as `legacy_session_revoked`). A failure
at any step leaves the legacy
identity as it was; a daemon that dies mid-switch is rolled back, or
finished once committed, at its next start. There is no IPC method for the
re-baseline itself.

The invite is named by its subject hash: from `invite` when given, else the
hash saved at invite enrollment, else the issuer
(`POST /v1/device/invite-subject`, signed by the legacy key). When none can
say, the answer is `legacy_migration_invite_needed` and a shell asks for the
invite link.

Queued sessions already approved return to pending after the move, because
their approval was bound to the old identity; armed folders re-approve them
on the next pass. The move is audited label-only (`auto-upload-rebaselined`
per folder, `legacy-invite-migrated`), and
`status.legacy_invite_migration.notice` stays until
`acknowledge_legacy_invite_migration`. The words are
`consent_copy::legacy_migration_*`. Every shell shows the notice: Tauri
through its copy commands, macOS and Windows through
`tc_legacy_migration_notice`, GTK directly; each passes the `notice` object
through unread and acknowledges with `acknowledge_legacy_invite_migration`.

## Zaki network addendum: provider model spend and summary identity (#1173)

This addendum supersedes the initial `model_spend` unavailable-only contract.
`model_spend {}` is asynchronous and uses the existing connected NEAR AI session,
selected inference-key organization (or the existing first-active-organization
fallback for a legacy session), and the fixed trusted management origin
`https://cloud-platform.near.ai` (staging `https://cloud-platform-stg.near.ai`;
NEAR AI moved its account, organization, usage and credit routes there from
`cloud-api.near.ai` on 2026-11-06). It requests
`GET /v1/organizations/{organization}/usage/by-model?period=day`. The deployed
[provider OpenAPI](https://cloud-api.near.ai/api-docs/openapi.json) defines this
session-authenticated rolling 24-hour report. No registry price estimate is
converted into an actual cost, and no additional reporting token is minted.

A known reply has the following fields; all metadata shown is mandatory:

```json
{"known":true,"scope":"near_ai_organization","source":"near_ai_usage_by_model","currency":"USD","scale":9,"window_hours":24,"since":"2026-10-01T12:00:00Z","observed_at":"2026-10-02T12:00:00Z","models":[{"model":"example-model","billed_nanos":1501,"billed_micros":2,"rounding":"nearest_micro_half_up","calls":3}]}
```

This is a SAMPLE, not a release fallback. `since` is the provider's `start_date`,
validated as an RFC3339 UTC timestamp no later than the daemon observation time;
`observed_at` is the daemon's completion time. `billed_nanos` retains the exact
provider usage cost in nanoUSD (the official [usage source](https://github.com/nearai/cloud-api/blob/88989203c8172fd19c46c2b0082c71b024925f49/crates/api/src/routes/usage.rs#L1624) specifies scale 9). `billed_micros` is a compatibility amount rounded
to the nearest microUSD, half upward; `rounding` makes that conversion explicit.
Counts and native costs must be nonnegative signed 64-bit integers. Model labels
use the existing content-free label sanitizer. Display model labels are not
guaranteed unique after sanitization: consumers must retain every row and use
row position as identity when needed, rather than grouping by the display label. Provider display prose, organization
identifiers, access tokens, inference credentials, and refresh tokens are omitted.

The scope is the connected NEAR AI organization's usage across its callers. It is
not a sum attributed to this machine, its local proxy, a tool, or its local ledger;
it is not a payment, invoice, settlement, or cryptographic receipt. Empty provider
`data` is a readable known report with `models: []`, rather than an unavailable
report. Readable zero-cost rows retain their zero.

No session, expired session, no organization, unavailable transport, or malformed
source data returns `known:false`, `since:null`, `observed_at:null`, `models:[]`,
`reason_label:"billed-model-spend-unavailable"`, and `state` equal to respectively
`no_session`, `session_expired`, `no_organization`, or `unavailable`. Scope, source,
currency, scale, and window remain present with the values above. Unknown never
means known zero and never serves the last successful amount after a failed read.
The balance and model-spend reads share the existing session rotation lock,
conservative access-token reuse, single 401 retry, and stored-connection completion
check. A forgotten or replaced account cannot receive an in-flight old account's
cost report. Successful readings are cached for 60 seconds. Unlike balance, the
cache is not shortened after billing opens: a payment does not change spend.
The synchronous dispatcher returns `model-spend-requires-async`; socket and local
CLI callers use the asynchronous dispatcher.

Each newly returned `inference_summary.summary.groups` row also carries mandatory
`group_id`, formatted `sha256:<64 lowercase hexadecimal digits>`. This is SHA-256
of the canonical JSON array `[original_model, original_backend, original_route,
original_work_kind]` before content-free label normalization. It is an opaque row
identity, not a verified provider identity or an anonymization guarantee.
These unsalted digests can be guessed from a dictionary of likely inputs. Backend labels continue to retain only
the vetted `nearai` label or an opaque digest. Original model labels that normalize
to the same display value therefore remain separate rows with separate stable IDs;
no group counts, costs, or proof totals are merged or lost. Older daemons may omit
`group_id`; clients may retain their existing tuple fallback for those versions.
The summary wrapper preserves the validated upstream groups and totals, with these
explicit identity and privacy normalizations.

## Configured activity missions (Z7)

`activity_missions_catalogue` and `activity_missions_status` each accept only
an empty params object `{}`. Both are async methods advertised in `hello`.
Unknown fields, including profile, matching results, session/account identifiers,
URLs and pagination, are `bad_params` / `activity-missions-params-invalid` before
credentials or HTTP are read. This is separate from the `mission_catalogue`
skill-evaluation domain.

`activity_missions_catalogue` returns
`{"catalogue":<ActivityCatalogue>,"disclosure":<Rust-owned string>}`. Its inner
schema-v1 protocol DTO comes from anonymous `GET /v1/activity-missions` at the
stored ingest origin; an upload endpoint such as `/v1/traces` contributes only
its origin. The complete bounded common policy is fetched independently of local
matching. `kind` is `trace_activity`; `state: unconfigured` with null policy and
digest is a real fetched state, not a fallback for a failed request. A configured
policy and its canonical SHA-256 digest must agree. No account/device credential,
profile or matching result goes to the public request.

`activity_missions_status` returns
`{"status":<ActivityProgress>,"disclosure":<Rust-owned string>}` from authenticated
`GET /v1/account/activity-missions/status`, using the stored native account
session. It accepts no caller-supplied principal or completion assertion. The
unchanged DTO includes authoritative contribution qualification/source, UTC
coverage/month dates, observation time, nullable daily/streak/level/badge fields
and the policy digest. Unconfigured daily rules, levels and badges retain their
null semantics; they do not become zero progress or invented defaults. Progress
may decrease after withdrawal/revocation and is a current projection, not an
irrevocable award. Account-token rotation is retained on success and refusal;
rotation persistence failure refuses the result. Account/config snapshot checks
before sending and after HTTP also refuse late progress from an account that
signed out or changed while the request was in flight.

Response envelopes and progress rows tolerate additive unknown fields and
omit them from IPC. Known schema versions, policy digests, reward flags and
credit conditions remain enforced. Policy and nested rule objects remain strict
and digest-covered; changing their shape requires a supported schema-version
change rather than an unversioned extension. The one versioned extension point
is a mission's optional `predicate` block: version 1 is read strictly (an
unknown field in it refuses the catalogue), while a block of a later version is
carried, key-sorted so the digest still verifies, and treated as absent. A
later-version block holding a float or an integer outside i64/u64 is malformed
and refuses the catalogue, since it would not re-serialize to the bytes the
server hashed. The
catalogue this method returns carries predicates as published; matching on them
happens only in the daemon's mission slot. A shell checking mission keys must
therefore admit `predicate`: the native macOS app reads a version-1 block
against its key set and carries a later version unread, and an app from before
this release refuses the whole catalogue once a mission carries one.

Both replies carry `consent_copy::ACTIVITY_MISSIONS_DISCLOSURE` assembled in Rust.
Neither read changes capture, contribution consent, project modes, scopes,
approvals or uploads. Status can update only a rotated account credential.
Rewards are hard-disabled: `rewards_enabled` is false,
`credit_points_pending` is null, and `credit_condition` is
`mission_credit_ledger_unavailable`. A response claiming activated rewards or
mission credit is refused. Corpus credit and skill-evaluation awards remain
separate.

Responses are limited to 128 KiB, HTTP is allowed only on literal loopback IPs,
and configured host allowlists apply. Proxies and redirects are disabled. Safe
errors never include URLs or remote bodies: `unavailable` /
`activity-missions-unavailable` for config, host, transport, status, bounds or
response-validation failure; `unavailable` / `account-session-required` for no
live native account; `unavailable` / `commons_credential_storage_unavailable`
for credential read or rotation persistence failure. Unavailable is never an
empty catalogue or a zero progress response.

See `docs/superpowers/specs/2026-10-02-configured-activity-missions-design.md`
for the operator policy and qualification rules. The policy is optional; this
adapter does not choose thresholds or activate economics.

## Explicit account contribution controls

`status` includes nullable `account_scope`, an opaque local account lifecycle and
configuration identifier. It changes on sign-in/replacement (including a new
sign-in to the same account), logout, or configuration changes, and stays stable
through token rotation. It contains no account name, token, or raw credential.
Existing opaque credential records remain usable. The daemon publishes
`status_changed` when this scope changes, including without armed folders; this
local notification does not request contribution status from the server.

`account_contribution_status` accepts optional `account_scope` and fetches fresh
authenticated contribution readiness even when no automatic folder is armed.
When supplied, the scope must still match the local session/configuration before
the request. Its result contains `status` (`authority`, `policy_version`, `ready`,
`refusal_label`, and `retry_after_seconds`), the shared user-facing `line`, and
`account_scope`. It does not report a numeric remaining allowance. Shells clear
cached readiness and invite attempts when the observed scope changes and discard
responses whose scope does not match the current status.

`account_invite_redeem` takes `invite_code`, a UUID `idempotency_key`, and optional
`account_scope`. Keep the same key when retrying the same code in the same scope
after an uncertain transport outcome. On success the daemon refreshes contribution
status and returns the same status shape. Redemption and its refresh share one
operation scope: token rotation is accepted, while account lifecycle or
configuration changes between POST and GET refuse the combined result. Both
methods require an account session and discard responses when the local account
or ingest configuration changes. Neither returns an invite code or session token.
Acceptance can earn pending credit; this is not credit redemption.


### Installed coding tools

`managed_snapshot.tools` is an additive array of `{tool, installed, install_url}`
rows for `claude`, `codex`, and `opencode`. Each row reports executable discovery
independently of trace-source discovery, saved accounts, or sign-in. It does not
verify tool versions, read traces, or grant consent. All three are managed
tools; see "Managed OpenCode launch additions" below for OpenCode's launch
fields. `install_url` is the tool's setup guide from the shared install-guide
table (`tc_install_guides_json`). Missing native launch binaries return
`managed-tool-unavailable`.

Discovery checks absolute PATH entries and conventional install locations,
including `~/.opencode/bin`, without launching subprocesses. Unix candidates must
be regular files with an executable permission bit; directories and non-executable
files are skipped. Windows installation detection includes `.exe`, `.cmd`, and
`.bat` files. The existing managed launcher still requires a native `.exe`;
wrapper-only installations can be reported installed without being launchable
through managed sessions. Discovery never invokes a command interpreter. Each
snapshot refresh checks again. Before daemon startup,
`tc_managed_tools_json` returns the same array, `tc_managed_copy_json` returns
the shared copy object, and `tc_install_guides_json` returns the install-guide
table as `{source slug: url}` for every tool first run asks about; all three
strings are freed with `tc_string_free`.

### Managed OpenCode launch additions

`managed_account_add.tool` additionally accepts `opencode`, with connections
`api_key` (OpenAI) and `near_ai`. `subscription` is refused for this tool.
`managed_launch_prepare` accepts additive `model: string | null` and
`collect_traces: boolean` fields. OpenCode coding launches require a nonempty
model ID (at most 256 ASCII letters, digits, `/._:-`) and explicit collection
opt-in; omission defaults to false. Other tools reject these OpenCode-only
options. Old requests therefore keep their previous behavior.

Session views persist `model`, `collect_traces` and `collection` (`off`,
`pending`, `collected`, `failed`). Lifecycle reports optionally carry the final
collection result; the helper proof remains required. Collection is independent
of native process exit. Unredeemed launches that expire or fail during restart
settle pending collection as failed. The snapshot includes OpenCode generation
and default selection, plus additive shared copy keys. Older shell decoders may
ignore these fields; macOS renders them.

### Managed session focus, stop and start again (#1407)

Session views carry three additive booleans, computed on every read:

- `can_focus`: the daemon opened the session itself through
  `managed_terminal_launch`, in a terminal it can script, named the tab it
  opened (today a Terminal tty, printed by the launch script), and the
  session is a running coding session.
- `can_stop`: the daemon opened the session itself, its launcher reports a
  running coding tool, and no stop has been asked for yet.
- `can_start_again`: the session ended (`exited` or `failed`), was a coding
  launch, its folder still exists, and its account is still saved (or, for
  the NEAR AI sign-in, the daemon is still signed in). Shells also need
  `capabilities.terminal_launch`, as for any launch.

A launch from the command line is never opened by the daemon, so it is never
focusable or stoppable.

- `managed_session_focus {session_id}` brings the session's window to the
  front. Refused with `managed-conflict` unless `can_focus` holds, and with
  `managed-not-found` when the session or its window is gone.
- `managed_session_stop {session_id}` records a stop. The daemon signals
  nothing: the launcher (`near-ai redeem-launch`), which spawned the tool and
  still holds it as its child, reads `stop: true` in its next
  `managed_session_report` answer (at most 5 seconds), sends the tool SIGTERM
  (on Windows, terminates it), and kills it if it has not exited within a
  further 5 to 10 seconds. The exit is reported as any other. Refused with
  `managed-conflict` unless the daemon opened the session and it is running.
  Asking twice is accepted and changes nothing.
- `managed_session_start_again {session_id, request_id}` prepares the ended
  session's launch again (same tool, connection, account, folder, model and
  collection opt-in) and returns `managed_launch_prepare`'s answer; the shell
  then calls `managed_terminal_launch`. The same `request_id` twice is one
  session. Refused with `managed-conflict` while the session still holds its
  account, `managed-invalid-request` for a sign-in (login) row or a missing
  folder, `managed-not-found` for a removed account, and
  `managed-near-ai-sign-in-required` for a sign-in session while signed out.

`managed_terminal_launch {session_id, ticket}` opens a prepared session in a
window of its own, in the chosen terminal. Every launch does, Start again and
Resume included (owner, 2026-11-03); nothing is ever typed into an existing
tab, whose prompt may hold input not yet run, and the daemon no longer asks
macOS for the System Events and Accessibility permissions that a new tab
needed. A launch still sends Apple Events to the terminal app it opens, so
macOS may still ask once to let the app control that terminal; the bundle's
`NSAppleEventsUsageDescription` for that prompt is "NEAR AI Gateway opens Private AI
sessions in Terminal." (owner, 2026-11-03; both channels).

An older app may still send two fields, which are accepted so that app keeps
launching, and ignored: `in_window_of` (the app built from #1839) and `beside`
(the app built from #1852, a session id from the window list). Any other
field is refused with `managed-invalid-request`. The same app also calls
`managed_terminal_windows` and `managed_terminal_tab_access`, which the daemon
no longer has: they are refused with `unknown_method` like any method it does
not know, are not in `hello`'s `methods`, and run nothing. That app reads a
refusal as "no windows to offer" and shows its launch dialog without a window
list.

A launch reads back its tab's tty and, on the next line, the id of Terminal's
front window when that window's selected tab is the launch's, with no scan of
other windows (#1853), and the row keeps both. Output that is not a tty,
optionally followed by a line of digits only that is a window id, names no
tab. When another window is in front by then, the row has its tab and no
window id; that is normal. Nothing reads the window id or the row `again_of`
records: the owner decided to keep both on the row (2026-11-03) although the
window picker they were recorded for is gone.

The terminal opens with the daemon's managed state unlocked and off the async
worker: the launch is held first (a second `managed_terminal_launch` with the
same ticket is refused with `managed-conflict`), and recorded after. A launch
refused before anything ran (`managed-terminal-not-found`,
`managed-invalid-request`, `managed-unsupported-version`) is released, and its ticket stands until it
lapses. A launch that may have run (`managed-launch-unknown`: the script
failed or was stopped after it started) stays held, so its ticket cannot open
a second terminal.

When `managed_launch_prepare` or `managed_session_start_again` passes the
checks that come before preparing, other than the tool's version, and would
prepare a new session on `near_ai_signin`, the daemon first reads the
sign-in's NEAR AI balance, waiting at most 5 seconds in all. A sign-out, or a
switch to another NEAR AI key, during the wait is refused with
`managed-near-ai-sign-in-required`. Otherwise, when the balance is known to be
under $0.10 and a fresh read agrees with the cached one, the request is
refused with `managed-near-ai-balance-too-low` and nothing is prepared. Then
the request is handled as usual, with all its checks run again. A request
those checks refuse, or a replay of one already prepared, reads no balance,
except that the version is checked only after the read: a tool too old to
launch, on a low balance, is refused for the balance first and for its version
once funded. `managed-folder-settings-save-failed`, which comes after
preparing, can also follow a read. An unknown, unreachable or no-limit balance
lets the launch through. A saved `near_ai` key is not checked: its account's
balance is not readable here.

A coding launch of Claude Code on `near_ai` or `near_ai_signin` is refused
with `managed-project-chooses-model`, and nothing is prepared, when its
project chooses a model other than through an alias: a model variable in a
project settings `env` block, `fallbackModel`, `advisorModel` or
`modelOverrides`, or a `model` in an agent, command, routine or skill, in any
folder Claude Code reads them from or in a folder the launch's CLI options add
with `--add-dir`. The launcher checks again before the tool starts. A project
with Claude Code workflows is not refused; the launcher prints the shared
`project_workflows` line in the session's terminal before the tool starts.

`managed_session_report` answers `{accepted: true, stop: bool}`; an older
launcher reads only `accepted`.

### Managed session model choice

`managed_launch_prepare` also accepts `model` for Claude Code and Codex on
`near_ai` and `near_ai_signin`, as the session's default model; on
`subscription` and `api_key` it is still refused (`managed-invalid-request`).
Absent means the tool's default (see `docs/managed-sessions.md`). It also
accepts `keep_saved_model: boolean` (absent is false): the shell
fell back to the default because NEAR AI no longer lists the folder's saved
model, so the launch remembers its other folder choices but keeps the saved
model. If the saved model cannot be read (the folder went away, say), the
launch is refused with `managed-folder-settings-save-failed` rather than
written over. `managed_session_start_again` of such a launch keeps it too.
The field is not additive: `managed_launch_prepare` refuses unknown fields,
so a shell sends it only when the managed snapshot advertises
`capabilities.keep_saved_model: true` (an older daemon omits it). The session
registry stores it on the entry, outside the stored request, so an older
daemon can still read the registry. A model NEAR
AI does not list as a chat model is refused when the proxy starts, with
`managed-model-unavailable`: at `managed_launch_redeem` on the sign-in, in the
launcher on a saved key.

- `managed_model_catalogue {tool, cache_only?}` (async only) answers
  `{models: [{id, name?}], default: string | null}`: NEAR AI's chat models in
  its order, and the model `tool` gets when a launch names none. The catalogue
  is public; no key is read or sent. `managed-model-unavailable` when NEAR AI
  cannot be read; `managed-invalid-request` for other parameters. The
  catalogue comes from the daemon's one cache (`managed/catalogue_cache.rs`),
  shared with the favorites check: a copy under 15 minutes old answers with
  no read; an older one still answers at once while one refresh runs in the
  background; only with no copy at all does the call wait on NEAR AI. The
  last copy is kept in `managed-model-catalogue.json` in the config
  directory (ids, names, tiers and token limits only, mode 0600), so a
  restart or an offline start has it too. With `cache_only: true` (default
  false) the call reads that cache and nothing else, never waits on or starts
  a read, and fails with `managed-model-unavailable` when it holds nothing:
  for a row that only wants display names. It also
  carries `favorites` (`[string]`): the starred models NEAR AI offers `tool`,
  in its order; and `unavailable_favorites` (`[string]`): the starred ids
  NEAR AI no longer lists for any tool. A starred model it lists but `tool`
  is never offered (Codex's refused models) is in neither. Nothing is pruned:
  a model NEAR AI lists again is a favorite again. When NEAR AI cannot be
  read the method fails, so nothing is ever marked unavailable for want of
  a catalogue. An older daemon omits both fields, which read as none. Shells
  list favorites after the default option and before the other models, do
  not repeat them, never offer an unavailable favorite, and show each one
  apart with a way to unstar it. A saved model the catalogue does not list
  falls back to the default option, visibly, for that launch only: the
  launch sends `keep_saved_model: true` and the folder keeps its saved
  model. With no catalogue the model is kept; once the read has failed, the
  launch is not held for it, and the daemon refuses an unlisted model as
  above.
- `managed_model_favorite_set {model, favorite}` (async only) stars
  (`favorite: true`) or unstars one model and answers `{favorites: [string]}`,
  the whole stored list in no particular order. Starring reads NEAR AI's chat
  models first and refuses a model it does not list with
  `managed-model-unavailable`, also the answer when NEAR AI cannot be read;
  nothing is written. Unstarring reads nothing and accepts any string, so an
  id an older or hand-edited settings file holds can always be removed.
  Starring an empty or malformed id, a non-boolean `favorite`, any other
  field, or starring a 33rd favorite is `managed-invalid-request`;
  unstarring is never refused for the bound or the id's shape. A change to
  the stored list publishes `status_changed` (unstarring an id that was not
  stored publishes nothing), so every window re-reads `get_settings`
  (`managed_favorite_models`). The list is
  global, not per tool: one favorite shows in each tool's picker that offers
  it. A developer dry run refuses it, as it does `managed_model_catalogue`.
- Session views' `model` is the model the session starts on: the one named,
  or, once a NEAR AI proxy has started, the default it chose. The proxy is
  pinned to the NEAR AI backend only, so the tool may switch to any listed
  model later; that switch is not recorded. The daemon records it
  for a sign-in session; a launcher on a saved NEAR AI key reports it in the
  additive `model` field of `managed_session_report`, accepted only for such a
  session and only if it matches a model already recorded.
- `managed_launch_redeem` on the sign-in, where the daemon hosts the
  session's proxy, adds three fields to its answer, each absent (never
  `null`) on every other connection and on an older daemon:
  `route_port` (the proxy's loopback port), `route_model` (the default
  model) and `route_models` (`[{id, name?}]`, NEAR AI's chat models in its
  order, as the proxy read them). The launcher offers `route_models` in the
  tool's own model picker; without all three it does not start the tool.

### `managed_tool_setup` — coding-tool installation and updates

A local, explicit Terminal action, offered when
`managed_snapshot.capabilities.tool_setup` is true: on macOS, and on Linux
outside a Flatpak sandbox (native macOS is the only shell that draws it
today). Older daemons omit the
optional capability and clients retain their official setup-guide links.

Request parameters are exactly `tool: "claude" | "codex" | "opencode"` and
`action: "install" | "update"`. Unknown fields are refused. Callers cannot
supply shell commands, paths, environment overrides, accounts, credentials,
profiles or session tickets. No sign-in is required.

The service builds a fixed vendor command and hands it to the chosen terminal.
The reply `{"opened":true}` acknowledges only that handoff, not installer
completion. The app re-reads availability when it becomes active and on its
normal managed-session poll. A failed handoff returns the existing managed
error vocabulary; vendor failures remain visible in the terminal. No coding
session or account is created, and installation does not start a tool login.

Fresh installs use the official standalone installers for Claude Code, Codex,
and OpenCode's current V2 installer. Existing OpenCode installations use their
own updater rather than being replaced by the fresh-install command. Updates preserve recognized
Homebrew casks/npm prefixes; native Claude uses `update`, Codex uses its official
installer, and OpenCode uses its own `upgrade`. On macOS the handoff uses the same bounded
AppleScript runner and selected Terminal/Ghostty/iTerm2 templates as managed
sessions. On Linux the chosen terminal is started with an argv vector, its own
flags without a folder, then `/bin/bash`, `-lc` and the script as one element,
as a session launch is. The script ends in a login shell (`$SHELL`, else
`/bin/zsh` on macOS and `/bin/bash` on Linux), so the terminal stays open after
the vendor command finishes. This does
not change supported-version policy or auto-upgrade any tool on launch.

Vendor references:

- [Claude Code setup](https://code.claude.com/docs/en/setup)
- [Codex CLI setup](https://developers.openai.com/codex/cli/)
- [OpenCode setup](https://opencode.ai/v2/docs/)
- [OpenCode upgrade command](https://dev.opencode.ai/docs/cli)

## CLI setup completion

`get_setup_status` and `complete_setup` support an agent that configures the
app before opening its first-run UI. `near-ai config setup` reads the state;
`near-ai config complete [--scopes CSV]` finishes setup. The CLI uses only the
live daemon and sends back the expected enrollment scope from its initial read.
An agent may make the data-use choice on the user's behalf through `--scopes`;
no separate graphical confirmation is required. Omitting scopes preserves an
already chosen set. See [agent configuration](agent-configuration.md#finish-setup-from-the-cli).

The additive `status.setup_complete` boolean is a completion proof for the
current enrollment. Source declarations, a usable enrollment and a recorded
scope choice are required. Completion is bound to the tenant, ingest authority,
device identity and local state directory. It survives a daemon restart but
cannot finish another enrollment. Marker persistence precedes `status_changed`.
Missing or invalid state does not produce a positive completion proof.
The additive `status.setup_scope` field carries the same opaque fingerprint as
`get_setup_status.scope`. It stays stable when data-use choices change, and
`complete_setup` checks it before recording completion.

Native shells accept this positive proof alongside their existing local
completion marker. An absent field from an older daemon keeps the existing
local behavior. Signed-out and undeclared-root gates still apply. Completing
setup never arms a folder, grants automatic uploads, approves a trace or records
an operating-system permission.


## Subscription usage

`subscription_usage` returns `schema_version: "trace_commons.subscription_usage.v1"` and supported provider/login snapshots. Codex, Claude, and Gemini are each controlled by a setting, all on by default: `subscription_usage_codex_enabled`, `subscription_usage_claude_on`, and `subscription_usage_gemini_on`. A provider whose setting is off reports `enabled: false` with no logins, so a client must handle `enabled: false` for Claude and Gemini as well as Codex. The legacy `subscription_usage_claude_enabled` field is cleanup-only and does not control availability. Opening views and background ticks do not acquire credentials.

A provider has `provider`, `enabled`, `refreshing`, and `logins`. Each login has a local `id`, label, default-profile flag, observation state/reason, capture time, stale marker, optional `refreshing`, windows, nullable banked inventory and nullable `source`: `"api"` for figures from a provider endpoint or native app-server, `"cli"` for Claude figures read off the Claude Code CLI's `/usage` screen, `null` with no reading. Older daemons omit `source`. Windows carry lane, label, optional positive `duration_mins`, optional usage and reset fields. Missing values remain unknown and reset expiry invalidates old allowance.

`refresh:true` is explicit acquisition. For Claude it requires `provider:"claude"` and one known local `login`; unscoped refreshes cannot silently acquire Claude credentials. `interactive:true` requires Refresh and permits the expected macOS Keychain prompt for that selected profile. A request cannot transfer another login's interactive authority. Reads are serialized, and native OS workers retain their lease even if the caller times out or is cancelled.

Claude uses fixed OAuth profile/usage endpoints, stable account/organization evidence and exact native credential scope. Its successful reason `captured_on_refresh` and stale/capture context mean point-in-time usage, not continuously tracked current identity. File metadata detects known changes; no Keychain API runs in the background. Known credential changes invalidate prior figures. A Refresh reads Claude Code's Keychain item with UI suppressed first; only `interactive:true` permits a second read that may show the dialog. The access token (never the refresh token) is kept in the app's own Keychain item and reused until expiry, a 401/403, or a change in the item's attribute revision, the account evidence or the login spec; unenroll and `subscription_usage_claude_on: false` delete it. When OAuth cannot produce a reading (`auth_missing`, `auth_expired`, `keychain_needs_permission`, `scope_missing`) and the request is `interactive:true`, the daemon runs the user's `claude` CLI under a pseudo-terminal in a private probe directory, reads `/usage` and kills it; the reason stays `captured_on_refresh` on success, and a failed or missing CLI reports the original OAuth reason. OAuth token renewal and cookies are not part of Claude acquisition.

Gemini reads Gemini CLI's `oauth_creds.json` first. When it has no usable sign-in (`auth_missing`, `auth_expired`) and the request is `refresh:true, interactive:true` on macOS, the daemon reads Antigravity's Keychain item (service `gemini`, account `antigravity`, nothing else), silent first and with the macOS prompt only on an interaction need, and uses the `access_token` of the Go `oauth2.Token` it is inferred to hold (an unreadable shape reports `invalid_response`) for the same quota requests. The item is never written and its token never renewed: an expired token reports `auth_expired`. A non-interactive Gemini refresh never reads the item; with no Gemini CLI sign-in and Antigravity present it reports `keychain_needs_permission`, which keeps any earlier reading, and without Antigravity it reports Gemini CLI's own reason. Antigravity is present when `antigravity-cli` exists as a directory under the Gemini root (`$GEMINI_CLI_HOME`, else `~/.gemini`), checked by metadata only; it also detects the Gemini login when Gemini CLI's `oauth_creds.json` and `settings.json` are absent. A Keychain wait that outlives its bound reports `credential_read_timeout`. An interactive Gemini refresh may run for the full probe timeout (Claude's), so a prompt has time to be answered; a silent one is still capped at 45 seconds.

Codex remains file-backed and refuses native-running/ambiguous-process or unsupported-storage cases. Its successful native renewal still requires a matching final identity/revision witness. Both providers use bounded sanitized failures and in-memory snapshots, limited to 128 logins. No credential, filesystem path, raw provider account identifier or raw provider error crosses IPC.

Unenroll and managed-registry binding changes invalidate pending generations and held readings. A late native permission result cannot continue to HTTP after cancellation. Claude remains available for a future explicit Refresh; the absence of a Commons enrollment does not turn its usage reader into a background action. See [subscription usage](operator/subscription-usage.md).

## Environment feature snapshots

`feature_flags_snapshot` (empty parameters) returns the daemon-owned schema-1
feature snapshot: environment, profile digest, daemon-instance UUID, increasing
snapshot generation, sampled time, source, manifest revision/expiry/freshness,
and flag decisions (`enabled`, `pending`, `capability_blocked`, `timing`), plus
the per-machine layers above the environment decision: `local_overrides`
(persisted choices, id to boolean; absence means follow the environment),
`local_override_allowed` (id to whether a local choice is accepted: known
product flags whose required capabilities this build has; never
privacy-sensitive flags), `environment_variable_overrides` (choices read once
at daemon start from `TRACE_COMMONS_FEATURE_FLAGS`, never persisted) and
`environment_variable_error` (a stable label when that variable was present
and rejected as a whole, else null). Precedence is environment variable, then
local choice, then a valid signed manifest, then the compiled default.
It does no networking or disk writes. `feature_flags_refresh` (empty parameters)
returns `{"requested":true}` and schedules a coalesced anonymous refresh (at most
one fetch start per 30 seconds; a sooner request is deferred, not dropped); it
cannot accept a URL or flag values. Developer dry runs allow the snapshot read
but refuse refresh. Neither method grants any operation authorization.

`feature_flags_override_set` sets or clears one local choice. Parameters:
`id`, `value` (`true`, `false`, or an explicit `null` to return to the
environment decision; omitting it is refused), and the caller's
`environment` and `profile_digest`, which must match the running daemon's.
It persists the choice before applying it and returns the new snapshot,
publishing `feature_flags_changed` when the generation advances. Errors:
`feature-override-params-invalid` and `feature-profile-mismatch`
(bad parameters), `feature-local-override-unavailable` (the flag does not
accept a local choice), `feature-local-overrides-invalid` (the choices file on
disk did not validate at startup; it is left untouched, and choices can be
set again once it is fixed or removed and the daemon restarts), and
`feature-local-override-write-failed`. A local choice never grants consent,
folder access or upload permission.

`feature_flags_changed` is an opt-in event, carrying `instance_id` and
`generation`; subscribers declare that event in `accepts` and re-read the complete
snapshot. It does not represent notification permission. Consumers also read on
attach/start and after a subscription delivery gap. Missing methods on an older
daemon mean unavailable flags; native clients must not invent local enables.
See [feature flags](operator/feature-flags.md) for lifetime and offline behavior.
## Claude Desktop Code connection

These asynchronous methods own one connection separately from managed CLI
sessions. They require an enabled `claude_desktop_private_ai` effective feature
flag; missing or disabled flags refuse setup/export/restore. Disconnect remains
available for cleanup. A live disable stops accepting requests, clears pending
starts and preserves the saved binding for re-enable; account-policy changes
still revoke it. They require no new trace collection consent:

| Method | Parameters | Action |
| --- | --- | --- |
| `claude_desktop_status` | `{}` | Report safe connection metadata. |
| `claude_desktop_configure` | `{ "model": string, "background_model"?: string }` | Replace the connection and rotate its local capability. Private AI must already be on and the NEAR AI inference credential present. Omitted background defaults to the main model. |
| `claude_desktop_preset` | `{}` | Return variables for explicit copy into Claude's saved environment. |
| `claude_desktop_disconnect` | `{}` | Stop accepting requests and revoke the saved environment before replying. |

Every successful result is `{ "state": string, "observed": boolean,
"copy": { string: string }, "model"?: string, "background_model"?: string,
"environment"?: string }`. States are `disconnected`, `ready`, `observed`,
`unavailable`, `sign_in_required`, and `disabled`. `environment` appears only
on a successful explicit configure/preset action. Status and disconnect never
return a port, project capability, control token or inference credential.
Unknown parameters are refused. Unsupported or unavailable model selection
returns `unavailable`, without a preset.

`copy` owns `title`, `setup`, `save`, `copy`, `disconnect`, `main_model`,
`background_model`, all six `status_<state>` keys, `instructions`, and `error`.
Shells use this shared table for the ordinary tool row and setup sheet.

Connection metadata is atomically persisted at mode 0600, including a SHA-256
binding to the non-expiring inference key; it never contains that key. Normal
daemon restart retains the port and opaque Vertex project capability. Credential
withdrawal/change, Private AI off and developer dry run revoke the binding.
Concurrent configure, disconnect, shutdown and credential changes cancel stale
startup generations rather than publishing them afterward. Shutdown closes the
listener within the existing bounded cleanup wait while accepted calls drain in
retained cleanup tasks.

`observed` requires a completed successful inference ledger row for one of the
selected served models. Token counts, attempts, listener readiness, failed calls
and cancellation do not establish observation. The ledger is preserved for
Insights; bodies and token capture stay off. See [Claude Desktop setup](claude-desktop.md).
