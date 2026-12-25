# Automatic outcome evidence for Near AI Gateway — Design

Status: design proposal. Nothing here is built. Facts about the code are cited
at `origin/main` 7ad1f30.

## Summary

The Gateway should attach machine-observed outcome evidence to each trace,
such as tests going from red to green, interrupts and whether the agent's
commit survived. It must never turn that evidence into a verdict on the
contributor's behalf.

- **Why:** labs pay for data that comes with a way to grade it, and they pay
  most for work just past what models can do. A trace that shows a failing
  test, two corrections and a passing test is that kind of data. Today almost
  no trace says how it ended.
- **Principle kept:** the codebase already decided that only the person who
  asked knows whether the task worked (issue #298), so `task_success` stays
  the contributor's answer. Evidence is a separate record of what was
  observed, shown beside the verdict question, never in place of it.
- **Rule for every signal:** read only what a known tool reports in a known
  format. Anything unrecognized yields no evidence, never a guess. This
  answers the code's own worry that exit codes "would have to be interpreted
  per tool": we do interpret them per tool, from an explicit allowlist.
- **What leaves the Mac:** counts, enums and salted hashes only. No test
  names, file paths, output text or commit messages.

## How it works today

The envelope can already carry a rich outcome, but in practice it carries a
manual verdict at most, and difficulty is close to a constant.

| Piece | Where | What it does now |
| --- | --- | --- |
| Verdict | `trace-commons-contributor/src/envelope.rs` (`ContributorVerdict`), `outcome_copy.rs` | Optional "Did this trace do what you asked?" with Worked, Partly, Failed. Unanswered means `TaskSuccess::Unknown`. |
| Correction | `outcome.human_correction` | Optional free text, stored unscrubbed, with a credential check. |
| Per-tool success | `trace-commons-contributor-sources/src/source/claude_code.rs`, `cline.rs`, `codex.rs` | `event.success` set only from an explicit `is_error` or `success` field; Codex exit codes are deliberately not read. |
| Failure modes | `TraceFailureMode` on events and outcome | Enum exists (MissingVerification, LoopingOrRepetition and others); the contributor does not fill it. |
| Difficulty | `compute_value_scorecard` in `trace-commons-protocol/src/trace_contribution.rs` | 0.65 if `task_success` is Failure or Partial, otherwise 0.35. |
| Correctness | `TrainingDynamicsSignals.correctness` | Documented as needing "an outcome signal such as a failing test"; nothing supplies one. |
| Interrupts | Claude Code parser | Not detected. |

So the scorecard's difficulty and correction terms, the delayed
training-utility credit and any buyer filter on "verified" work all wait on a
signal the client never sends.

## Signals

Six signals, each read only from a recognized source and format; the first
three come from the transcript alone and ship first.

| Signal | Read from | Recognized when | Recorded |
| --- | --- | --- | --- |
| Test runs | Shell tool call plus its result | Command matches a runner on the allowlist and the result holds that runner's summary line | Runner, passed count, failed count, ok or failed, event id |
| Build and type checks | Same | Allowlisted build or check command with a known success or error summary | Kind, ok or failed, event id |
| Interrupts and rejections | Claude Code transcript markers; equivalents per source as found | The harness's own interrupt or tool-rejected marker | Count and event ids |
| Tool errors | Existing `event.success` | Already explicit today | Count of explicit failures |
| Commit survival | Local git, only in a repo the user already allowed | A commit authored in the session window on the session's branch | Kept, reverted, rewritten or unknown, as counts |
| Final state | Derived from the test and build runs above | At least one recognized run exists | Last run green or red |

First allowlist of runners: `cargo test` and `cargo nextest`, `pytest`,
`go test`, `npm test`, `jest`, `vitest`, `swift test`. Build and check:
`cargo build` and `cargo check`, `tsc`, `swift build`, `go build`. Each
recognizer is a small pure function with fixtures, so adding a runner is a
reviewed change, not a heuristic.

From the run sequence the daemon derives a **trajectory**: `red_to_green`,
`green_only`, `never_green`, `green_to_red` or `none`. This is the field
buyers and the scorecard will use most.

The Codex parser sees a command's output but no per-tool success, so its runs
count only when the runner's summary line is present. An exit code alone never
makes a run pass or fail.

## Envelope change

Add one optional block, `outcome.evidence`, beside the existing fields. It is
`#[serde(default, skip_serializing_if = "Option::is_none")]`, so older
servers and envelopes are unaffected.

```json
"outcome": {
  "user_feedback": "none",
  "task_success": "partial",
  "evidence": {
    "evidence_version": "outcome-evidence.v1",
    "collector": "gateway-daemon/1.4.0",
    "test_runs": [
      {"event_id": "…", "runner": "cargo_test", "passed": 41, "failed": 3, "ok": false},
      {"event_id": "…", "runner": "cargo_test", "passed": 44, "failed": 0, "ok": true}
    ],
    "build_runs": [{"event_id": "…", "kind": "cargo_check", "ok": true}],
    "trajectory": "red_to_green",
    "interrupts": 1,
    "tool_rejections": 0,
    "explicit_tool_failures": 2,
    "commits": {"kept": 1, "reverted": 0, "rewritten": 0, "unknown": 0, "checked_at": "…"},
    "contributor_excluded": []
  }
}
```

- **`task_success` is untouched.** It still comes only from the verdict. A
  Worked verdict on a `never_green` trace is kept as given; the disagreement
  is itself useful to buyers.
- **Every run points at an event** in the same envelope by `event_id`, so the
  server can check the evidence against the trace it rides on.
- **`contributor_excluded`** lists signal names the contributor removed in the
  preview, so a missing field reads as withheld, not as absent.
- **`collector`** names the recognizer set, so a bad recognizer release can be
  found and its evidence discounted later.

## Client and server flow

```text
Mac (contributor daemon)                         Server
------------------------                         ------
parse session events
  -> run recognizers on raw tool calls/results
  -> derive trajectory, counts, commit probe
scrub events (existing pipeline)
build envelope with outcome.evidence
preview: evidence line + optional verdict
  (contributor can drop any part)
submit ------------------------------------->   admission checks on evidence
                                                 (drop evidence, keep trace, on failure)
                                                 novelty + substance gate (existing)
                                                 scorecard: difficulty, correctness
                                                 later: VerifiedOutcome delayed event
```

Recognizers run on parsed events before scrubbing, so they see the summary
lines, but only counts and enums survive into the envelope. The server re-runs
the same recognizers on whatever scrubbed payload it receives before trusting
the evidence.

## Preview and consent

The contributor sees the evidence as one plain line above the existing verdict
question, and can drop any part of it before sending.

- **The line:** "Tests: failing, then passing after 2 runs · 1 interrupt ·
  commit kept." Each part is a chip that can be removed; a removed part goes
  into `contributor_excluded`.
- **Verdict stays optional and unanswered by default.** The evidence line
  informs the answer but never pre-selects Worked, Partly or Failed.
- **"Submit as…" for a group** applies the verdict only. Evidence stays per
  trace, since it was observed per trace.
- **The raw JSON view** in the approval preview shows the `evidence` block
  verbatim, as it already does for the rest of the envelope.
- **Settings:** one switch, "Attach test and commit evidence," on by default
  for new installs once shipped, and a separate switch for the git check, off
  by default until reviewed.
- **Project mode wins.** A project set to Never gets no evidence collection
  and no git probe, matching the existing rule that Never stops all reads.

## Server and credit

The server treats evidence as an untrusted client claim: it checks it against
the trace, then uses it for difficulty, correctness and buyer filters, with a
bounded effect on credit.

**Admission checks** (reject the evidence block, not the trace, on failure):

1. Every `event_id` exists in the envelope and is a tool result.
2. Counts and enums are in range; at most 200 runs per trace.
3. The trajectory matches the run sequence it claims.
4. Where the scrubbed tool payload is present, the runner's summary line is
   re-parsed server-side with the same recognizer crate and must agree.

**Scorecard (`compute_value_scorecard`):**

- Difficulty: `red_to_green` 0.8, `never_green` 0.7, `green_to_red` 0.6,
  `green_only` 0.3. Add 0.05 per interrupt or rejection, up to 0.15. Fall back
  to today's verdict rule when there is no evidence.
- `TrainingDynamicsSignals.correctness`: 1.0 if the last recognized run is
  green, 0.0 if red, unset otherwise.
- No new online credit term in v1, so the instant estimate stays explainable.
  Evidence raises credit only through difficulty and through delayed events.

**Delayed credit:** a new `VerifiedOutcome` delayed event, small and bounded
under the existing cap (`MAX_DELAYED_CREDIT_POINTS_DELTA`), minted when a
trace with evidence is later selected for training or benchmark use. Evidence
that disagrees with the verdict is not penalized.

**Buyer side:** register queries can filter on `trajectory`, `has_tests` and
`commit_kept`. A `red_to_green` trace with a commit kept is the closest thing
Trace Commons has to a verified RL task.

## Privacy and abuse

Evidence adds structure, not content, and its credit effect is small enough
that faking it is not worth more than faking a trace already is.

**Never leaves the Mac:** test names, file paths, assertion text, command
arguments beyond the runner name, branch names, commit hashes and messages,
diffs. The git probe reads commit graph metadata only (`rev-list`,
`merge-base`), never file contents, and only in a repo the user has already
allowed.

**Residual risk:** counts can hint at project size. Runner names reveal
language. Both are already inferable from the tool events, so
`residual_pii_risk` does not change.

**Abuse cases and answers:**

- *A scripted session prints fake test output.* The novelty and substance gate
  already screens template-shaped sessions; evidence adds at most a bounded
  difficulty bump and one capped delayed event.
- *A client sends evidence that does not match its trace.* Admission check 4
  re-parses the summary lines it can see; a mismatch drops the evidence and
  logs an `AbusePenalty` candidate for review, not an automatic penalty.
- *Red-to-green farming*, where tests are broken on purpose and then fixed. It
  is hard to tell from real work; per-identity caps per epoch already bound it.
  Traces whose model calls carry Gateway receipts can be weighted above those
  without, as a later step.

## Rollout and tests

Ship in three steps, collecting evidence before it affects any credit.

| Step | Ships | Credit effect |
| --- | --- | --- |
| 1. Collect | Protocol field, recognizer crate, Claude Code and Codex test, build and interrupt signals, preview line and switch | None; server stores and reports evidence only |
| 2. Score | Admission checks, difficulty and correctness from evidence, buyer filters, recognizers for Cline, Gemini CLI and OpenCode | Difficulty term and `VerifiedOutcome` delayed event |
| 3. Git | Commit-survival probe with a recheck about a day later, before upload | Commit-kept filter for buyers |

**Tests:**

- Fixture transcripts per runner, including flaky, partial and colored output,
  asserting exact counts.
- A property test: any command or output not on the allowlist yields no
  evidence.
- A privacy test that serializes evidence from fixtures full of
  secret-looking paths and names and asserts none appear.
- Envelope round-trips with and without the block against the previous server
  version.
- Server tests for each admission check, including a forged trajectory and a
  dangling `event_id`.
- Mac UI tests: chips remove signals, "Submit as…" leaves evidence alone,
  Never mode collects nothing.

The difficulty numbers above are proposed starting values. Step 1's data
should calibrate them before step 2 ships.

## Open questions

- Should evidence ever be collected for a trace the contributor does not
  share, to power the private Insights tab?
- Is a day long enough to call a commit kept, and should the trace wait for
  the recheck or upload first and amend later?
- Which other harnesses mark interrupts and rejections in their transcripts,
  and in what format?
- Should a contributor see the difficulty boost evidence earns before sharing,
  or only after acceptance?
- Does the recognizer crate belong in `trace-commons-protocol`, so the server
  can share it, or in its own crate?
- Do buyers want the per-run list, or only the trajectory and counts?
