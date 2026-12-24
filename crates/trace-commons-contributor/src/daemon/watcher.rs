//! The poll loop: stat the session roots, decide what is finished, and route
//! it by project policy.
//!
//! Polling rather than filesystem notification is deliberate. The quiescence
//! window is half an hour, so a sixty-second poll costs nothing in
//! responsiveness, and it avoids a watch dependency plus the per-platform
//! behaviour differences that come with one.
//!
//! Resolving a session's working directory means reading into the file, so
//! results are cached against the file's size and mtime. Without that cache a
//! laptop would re-read every session file every minute.
//!
//! The same reasoning governs the expensive step, `TraceSource::load`, which
//! reads, parses and hashes a whole session group. A session already sitting
//! in the queue is `Eligible` on every poll -- eligibility is decided from
//! prior *uploads*, and a `Pending` entry has never uploaded -- so the pass
//! used to load all of them, every minute, and throw the result away when
//! `replace_live_at_path` found the entry already tracked. It asks
//! `Queue::unchanged_offer_at_path` first now, comparing the whole
//! observation (group size and group mtime) against what the queue entry was
//! built from, and only loads when something moved.
//!
//! Two smaller per-poll costs were measured on the same corpus (81
//! claude-code groups over 1,044 files, 3,069 codex sessions, 11.7 GB) with
//! a release build, and only one of them was worth changing:
//!
//! - `source.discover()` walks both trees every tick. That is 4.9 ms for
//!   claude-code and 9.0 ms for codex once the head-peek memos are warm --
//!   14 ms of a sixty-second tick, 0.02% duty -- and 154 ms on the first
//!   pass of a process, when those memos are cold. It stats rather than
//!   reads, and the memos (capped at 8192 entries each) have room for
//!   several times this corpus. Left as a full walk: incremental discovery
//!   would have to keep its own view of which directories moved, and the
//!   failure mode of getting that wrong -- a session never noticed, or a
//!   subagent that lands under an already-seen session directory never
//!   noticed -- costs far more than the 14 ms it would save.
//! - `state.save()` at the end of the tick re-serialized and rewrote the
//!   whole `DaemonState` unconditionally: 1.24 MB, ~0.85 ms to serialize
//!   and ~6-10 ms to write and `fsync`, every sixty seconds, around 1.8 GB
//!   of writes a day, for bytes identical to the ones already on disk. That
//!   one is now elided when nothing moved; see `DaemonState::save`.
//!
//! Trajectory files have no conventional local store. The daemon reads
//! only the staging folder and a folder the contributor declared
//! (`trajectory_source`), and never arms a session found in either: it
//! always waits for a person.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Result;
use chrono::{DateTime, Utc};

use super::eligibility::{Eligibility, Observation, armed_settle_elapsed, evaluate};
use super::health;
use super::ipc::{DaemonShared, EVENT_QUEUE_CHANGED};
use super::policy::{ProjectMode, disambiguated_label, known_keys, project_for};
use super::queue::{QueueEntry, QueueState, entry_id_for};
use super::state::CwdCacheEntry;
use crate::source::{SessionRef, TraceSource, all_sources};

#[derive(Debug, Default, PartialEq, Eq)]
pub struct TickReport {
    pub observed: usize,
    pub queued: usize,
    /// Entries handed straight to the uploader because their project is
    /// opted in.
    pub auto_ready: usize,
    /// Entries whose project is opted in but whose session has not been
    /// quiet for `ARMED_SETTLE_SECS` yet, so they stay `Pending` for now.
    /// Counted apart from `auto_ready` because it is a wait, not a refusal:
    /// the same entry becomes `auto_ready` on a later poll.
    pub armed_not_settled: usize,
    pub ignored: usize,
    /// Sessions skipped because the contributor dismissed them. Distinct
    /// from `ignored`, which is a standing decision about a whole project.
    pub dismissed: usize,
    /// Sessions skipped because the contributor kept them on this Mac.
    /// Counted apart from `dismissed`, because a keep can be undone.
    pub kept: usize,
    /// Sessions that reached `TraceSource::load` and could not be read, for
    /// any reason. Every one of these used to be a bare `continue`.
    pub unloadable: usize,
    /// Unattended approvals made this pass that the automatic-contribution
    /// gate would have refused, had it been enforced. Counted within
    /// `auto_ready`, not apart from it. While the gate ships unenforced this
    /// is how far today's behaviour is from what the gate will allow; see
    /// `automatic_gate`.
    pub gate_would_refuse: usize,
    /// Sessions in armed folders that an enforced gate is holding waiting
    /// instead of approving. A level rather than an event: an entry the gate
    /// holds is counted again on every pass that sees it, so this is how
    /// much armed work is waiting on the gate now.
    ///
    /// `None` on a scoped pass. That pass visits only the sessions some
    /// paths resolved to, so its count says nothing about the rest of the
    /// corpus; reporting it as a level would drop to zero on every unrelated
    /// file change while work is still held. Only a full pass measures it,
    /// the same rule `finish_pass` applies to retracting health conditions.
    /// `Some(0)` while the gate is unenforced. See `automatic_gate`.
    pub gate_blocked: Option<usize>,
    /// The subset of `unloadable` the source declined by name over its own
    /// byte budget, rather than failed to read. See
    /// `source::SessionTooLarge` for why the two are counted apart.
    pub too_large: usize,
}

/// One pass over the session roots.
///
/// Returns what it saw rather than acting on uploads itself: the caller owns
/// the submit pipeline, which needs an async context and mutable state this
/// function deliberately does not hold.
///
/// The pass itself (`tick_blocking`) is synchronous filesystem scanning and
/// hashing with no `.await` point of its own -- `source.discover()`,
/// `std::fs::metadata`, `source.load()` are all blocking calls. On a
/// multi-thread runtime with few worker threads (in the limit, one -- the
/// C ABI's `tc_daemon_start` builds a runtime sized by
/// `TOKIO_WORKER_THREADS`, which a 1-vCPU host or an explicit override can
/// set to 1), running that whole pass inline previously monopolized the
/// sole worker for the scan's entire duration: the socket server, every
/// `tc_subscribe` delivery, and even a reentrant `tc_daemon_stop`'s own
/// wait on the supervisor's `JoinHandle` all starved behind it. `tick`
/// moves the pass off whichever worker is currently running it via
/// `super::run_blocking` (see its doc) -- callers under a `current_thread`
/// runtime (the default `#[tokio::test]` flavor, which every test in this
/// module's suite uses) run the pass inline instead, since
/// `block_in_place` panics there.
pub async fn tick(shared: &Arc<DaemonShared>, now: DateTime<Utc>) -> Result<TickReport> {
    // `is_paused` also auto-clears a timed pause that has lapsed, so an
    // elapsed `pause {until}` resumes ticking on its own rather than needing
    // an explicit `resume` from whichever app set the timer -- cheap enough
    // to check before deciding whether `block_in_place` is even worth it.
    if shared.is_paused(now) {
        return Ok(TickReport::default());
    }
    super::insights_skills::maybe_refresh_public(shared);
    super::insights_skills::opencode::schedule(shared);
    super::run_blocking(|| tick_blocking(shared, now))
}

/// The actual pass; see `tick`'s doc for why it is a plain synchronous
/// function rather than `async fn` (it never awaited anything -- every step
/// is a blocking filesystem or lock operation) and why `tick` runs it
/// through `run_blocking`.
fn tick_blocking(shared: &Arc<DaemonShared>, now: DateTime<Utc>) -> Result<TickReport> {
    let max_queue_entries = {
        let s = shared.settings.lock().expect("settings lock");
        s.max_queue_entries
    };
    let source_roots = shared.source_roots_with_routing();
    tick_over(
        shared,
        now,
        all_sources(&source_roots),
        &source_roots,
        max_queue_entries,
    )
}

/// The pass itself, over an explicit source list.
///
/// Split out from `tick_blocking` only so tests can hand it a source that
/// counts its own `load` calls: "this poll did not re-read anything" is a
/// claim about how often `TraceSource::load` runs, and nothing observable
/// from the queue alone can prove it.
///
/// `source_roots` must be the `SourceRoots` `sources` were built from:
/// the automatic grant records each source under its name and root, and a
/// root read separately could name one a `set_settings` has since swapped
/// in, so root A's listing would be recorded as root B's and B's history
/// would read as new. See `PassContext::source_key`.
///
/// This is the full-scan path: it asks every source what it has. The scoped
/// path (`tick_over_paths`) visits a supplied set of sessions instead. Both
/// run the *same* per-session body (`visit_session`) and the *same* epilogue
/// (`finish_pass`); neither is duplicated, because a copy of either would
/// drift, and what it would drift on is what the daemon decides to upload.
fn tick_over(
    shared: &Arc<DaemonShared>,
    now: DateTime<Utc>,
    sources: Vec<Box<dyn TraceSource>>,
    source_roots: &crate::source::SourceRoots,
    max_queue_entries: usize,
) -> Result<TickReport> {
    // The whole pass, from the config read to the epilogue, under the pass
    // lock: see `DaemonShared::pass_lock`.
    let _pass = shared
        .pass_lock
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    release_stale_holds(shared, now);
    let mut ctx = PassContext::read(
        shared,
        now,
        max_queue_entries,
        source_roots.source_identities(),
    );
    ctx.stores_to_come = source_roots.stores_to_come();
    // Before any session is visited, so a project whose grant was just
    // voided is already ask-first when its sessions are looked at -- and
    // against the same config snapshot the pass uses, so a widening written
    // between two reads cannot be missed by the sweep and used by the pass.
    sweep_grants(shared, &ctx);
    sweep_arming_wording(shared, &ctx);
    let mut out = PassOutcome::default();

    // Read before anything is listed: a grant given while discovery walks the
    // disk is recorded by a later pass, from a listing taken after it.
    let (grant, armings) = {
        let policy = shared.policy.lock().expect("policy lock");
        (policy.grant_id(), policy.armings_from_now())
    };
    // `source_indices[i]` is where `discovered[i]`'s source sits in
    // `sources`; a source whose discovery failed leaves a gap in the indices.
    let mut discovered: Vec<(&dyn TraceSource, Vec<SessionRef>)> = Vec::new();
    let mut source_indices: Vec<usize> = Vec::new();
    for (index, source) in sources.iter().enumerate() {
        if let Ok(refs) = source.discover() {
            discovered.push((source.as_ref(), refs));
            source_indices.push(index);
        }
    }
    // Before any session is visited, so legacy grants can exclude on-disk
    // history. Include-existing grants explicitly cover that history. A
    // source whose discovery failed still waits until a full pass records it.
    if let Some(grant) = grant {
        record_sources_for_grant(shared, &ctx, grant, &discovered);
    }
    // The same step for projects the contributor armed from now (K5), read
    // before the listing for the same reason. See `policy::ArmedFromNow`.
    if !armings.is_empty() {
        record_sources_for_armings(shared, &ctx, &armings, &discovered);
    }
    // Onboarding starts discovery before the sharing choice is committed.
    // Order every full pass across sources before bounded-queue admission,
    // so a fresh install cannot fill that queue with recent traces first.
    for (source, session_ref) in discovered_in_age_order(&discovered) {
        // A stop asked for mid-pass ends the visit here rather than
        // after every session, which over a large session folder takes a
        // minute; the NEAR AI apps stop a core to hand it to the Gateway
        // (`handover`). Ended early, the pass is a scoped one: it owes its
        // epilogue and claims nothing about the sessions it did not visit,
        // which the next core's first pass visits.
        if shared.shutdown.load(std::sync::atomic::Ordering::Relaxed) {
            return finish_pass(shared, out, false, now);
        }
        visit_session(shared, &ctx, source, session_ref, &mut out);
    }
    // Insights feed T, after the offers: a full pass only, and only while
    // the contributor has switched it on. Only the job is made here; the
    // pass reads on its own thread, after this tick has moved on.
    let counter_job = counter_pass_job(shared, now, &discovered, &source_indices, sources.len());
    // Only when every source listed cleanly: a source whose discovery failed
    // would otherwise lose its sessions from the count until it recovers.
    if discovered.len() == sources.len() {
        prune_cwd_cache(shared, &discovered);
    }

    backfill_estimate_features(shared, &discovered, &mut out);
    // The listing is done with, so the sources can move to the pass.
    if let Some(draft) = counter_job {
        super::insights_week::submit_counter_pass(shared, draft.into_job(sources));
        // A test waits for the pass, unless it asked to watch it run on
        // its own; the daemon never does.
        #[cfg(test)]
        if !shared.insights_counter.detached_for_test() {
            shared.insights_counter.await_idle_for_test();
        }
    }

    retract_queue_full_under_cap(shared, max_queue_entries);
    let held_by_project = std::mem::take(&mut out.gate_blocked_by_project);
    let report = finish_pass(shared, out, true, now)?;
    report_gate(shared, &ctx.gate, &report);
    record_gate_held(shared, &ctx, &report, held_by_project);
    Ok(report)
}

/// Retract `queue-full` once the queue counts under its cap. A new entry
/// landing used to be the only thing that retracted it, so a queue that
/// drained through uploads and decisions, with nothing new left to offer,
/// kept reporting full. Counted the way admission counts
/// (`queue::counts_against_the_cap`), after every session of a full pass has
/// been visited: any refusal this pass was made at the cap, so a count under
/// it means there is room now.
fn retract_queue_full_under_cap(shared: &DaemonShared, max_queue_entries: usize) {
    let live = shared
        .queue
        .lock()
        .expect("queue lock")
        .all()
        .iter()
        .filter(|e| super::queue::counts_against_the_cap(e))
        .count();
    if live < max_queue_entries {
        shared
            .health
            .lock()
            .expect("health lock")
            .resolve(health::LABEL_QUEUE_FULL);
    }
}

/// The Insights counter pass (feed T), gated on the `insights_counter_pass`
/// setting (on by default; product owner, 2026-10-29). Off, it makes no job
/// and nothing is
/// read. On, it collects every Claude Code and Codex session this pass
/// discovered for `insights_week`, which reads only quiet sessions whose
/// rows are missing or stale, within a per-poll budget. It is not tied to
/// eligibility: a session already offered, uploaded, kept or declined still
/// counts for the contributor's own Insights, which never leave this machine.
/// A folder that is Never is the exception, by its own rule or a global
/// Never override (owner decision D4); see `insights_week`.
///
/// The pass itself does not run here. Streaming a large transcript takes
/// seconds, and the tick holds the pass lock that new sessions, offers and
/// unenroll wait on, so the tick makes an owned job and
/// `insights_week::submit_counter_pass` runs it on a thread of its own, one
/// pass at a time. This collects what the job needs (paths, sizes, last
/// writes, which source found each) under the tick, and stats only a
/// session whose source gave no group time; a session's folder is resolved
/// later, on the pass's thread, and only for a session about to be read or
/// one that may hold a Never folder's route tally.
///
/// Beside the tick's own listing (which includes Codex's compressed
/// rollouts, under the plain addresses they replaced), the job takes every
/// NEAR AI managed profile's Claude Code `projects/` and Codex `sessions/`
/// (`NativeProfiles::existing_roots`), read by sources this job owns and
/// never offered, queued or uploaded. A managed session is counted from its
/// profile only; a watched copy of it is passed over
/// (`insights_week::CandidateRole`).
///
/// A Never folder is left out whichever root a session lives in: its
/// folder is resolved from the session's own cwd, as for any session.
fn counter_pass_job(
    shared: &DaemonShared,
    now: DateTime<Utc>,
    discovered: &[(&dyn TraceSource, Vec<SessionRef>)],
    source_indices: &[usize],
    tick_sources: usize,
) -> Option<CounterJobDraft> {
    let (enabled, quiescence_secs) = {
        let s = shared.settings.lock().expect("settings lock");
        (s.insights_counter_pass, s.quiescence_secs)
    };
    if !enabled {
        return None;
    }
    use super::insights_week::CandidateRole;
    let mut job = CounterCandidates::default();
    for ((source, refs), &source_index) in discovered.iter().zip(source_indices) {
        if !matches!(
            source.name(),
            crate::source::SOURCE_CLAUDE_CODE | crate::source::SOURCE_CODEX
        ) {
            continue;
        }
        // `source_index` is which of the tick's own sources this is, so the
        // job can own it.
        job.add(source_index, refs, CandidateRole::Watched, false, now);
    }
    let mut extra_sources: Vec<Box<dyn TraceSource>> = Vec::new();
    for root in crate::managed::profiles::NativeProfiles::new(&shared.store).existing_roots() {
        let profile: [Box<dyn TraceSource>; 2] = [
            Box::new(crate::source::claude_code::ClaudeCodeSource::new(
                root.join("projects"),
            )),
            Box::new(crate::source::codex::CodexSource::new(
                root.join("sessions"),
            )),
        ];
        for source in profile {
            let index = tick_sources + extra_sources.len();
            if let Ok(refs) = source.discover() {
                job.add(index, &refs, CandidateRole::ManagedProfile, true, now);
            }
            extra_sources.push(source);
        }
    }
    let CounterCandidates {
        candidates,
        spawned,
        origins,
    } = job;
    let never_project_keys =
        super::insights_week::never_folders(&shared.policy.lock().expect("policy lock"));
    Some(CounterJobDraft {
        candidates,
        spawned,
        origins,
        extra_sources,
        never_project_keys,
        now,
        quiescence_secs,
    })
}

/// Where one counter-pass candidate came from.
struct CounterOrigin {
    /// Its source: an index into the tick's sources, then the job's own.
    source_index: usize,
    session_ref: SessionRef,
    observation: Observation,
    /// Read by the counter pass alone (a managed profile's session): its
    /// folder is resolved without the watcher's
    /// cwd cache, which counts the sessions the watcher offers per folder.
    insights_only: bool,
}

/// The candidates a counter-pass job is built from, and their origins.
#[derive(Default)]
struct CounterCandidates {
    candidates: Vec<super::insights_week::CounterCandidate>,
    /// The Claude sub-agent transcripts each Claude Code candidate spawned
    /// (`claude_code::spawned_transcripts_for`), workflow ones included:
    /// Insights only, never offered, queued or uploaded, and the upload
    /// group (`SessionRef::group_member_count`) is not changed by them.
    spawned: Vec<super::insights_week::SpawnedCandidate>,
    origins: Vec<CounterOrigin>,
}

impl CounterCandidates {
    fn add(
        &mut self,
        source_index: usize,
        refs: &[SessionRef],
        role: super::insights_week::CandidateRole,
        insights_only: bool,
        now: DateTime<Utc>,
    ) {
        for session_ref in refs {
            let modified_at = match session_ref.group_modified_at {
                Some(at) => at,
                None => match std::fs::metadata(&session_ref.path).and_then(|m| m.modified()) {
                    Ok(at) => DateTime::<Utc>::from(at),
                    Err(_) => continue,
                },
            };
            let origin = self.origins.len();
            let parent = self.candidates.len();
            // Sessions the pass would not read (older than the kept weeks)
            // are not listed: their sub-agents are no newer.
            let spawned = if session_ref.source == crate::source::SOURCE_CLAUDE_CODE
                && modified_at
                    >= now
                        - chrono::Duration::weeks(
                            crate::insights::analytics_constants::COUNTER_STORE_KEEP_WEEKS,
                        ) {
                crate::source::claude_code::spawned_transcripts_for(&session_ref.path)
            } else {
                Vec::new()
            };
            let spawned_count = u32::try_from(spawned.len()).unwrap_or(u32::MAX);
            self.candidates
                .push(super::insights_week::CounterCandidate {
                    origin,
                    source: session_ref.source,
                    path: session_ref.path.clone(),
                    size_bytes: session_ref.size_bytes,
                    modified_at,
                    started_at: session_ref.started_at,
                    // Workflow sub-agents are not upload-group members, but
                    // the session delegated to them all the same.
                    group_member_count: session_ref.group_member_count.max(spawned_count),
                    role,
                });
            for transcript in spawned {
                let Some(at) = transcript.modified_at else {
                    continue;
                };
                self.spawned.push(super::insights_week::SpawnedCandidate {
                    parent,
                    kind: transcript.kind.into(),
                    candidate: super::insights_week::CounterCandidate {
                        origin,
                        source: crate::source::SOURCE_CLAUDE_CODE,
                        path: transcript.path,
                        size_bytes: transcript.size_bytes,
                        modified_at: at,
                        started_at: None,
                        group_member_count: 0,
                        role,
                    },
                });
            }
            self.origins.push(CounterOrigin {
                source_index,
                session_ref: session_ref.clone(),
                observation: Observation {
                    path: session_ref.path.clone(),
                    size_bytes: session_ref.size_bytes,
                    modified_at,
                },
                insights_only,
            });
        }
    }
}

/// A counter-pass job before the tick's sources move into it.
struct CounterJobDraft {
    candidates: Vec<super::insights_week::CounterCandidate>,
    spawned: Vec<super::insights_week::SpawnedCandidate>,
    /// Per candidate (`CounterCandidate::origin`).
    origins: Vec<CounterOrigin>,
    /// Sources only this job reads (managed profiles), after the tick's.
    extra_sources: Vec<Box<dyn TraceSource>>,
    never_project_keys: super::insights_week::NeverFolders,
    now: DateTime<Utc>,
    quiescence_secs: u64,
}

impl CounterJobDraft {
    /// The job, owning `sources` so the pass's thread can resolve a
    /// session's folder through the same cwd cache the watcher uses.
    fn into_job(self, mut sources: Vec<Box<dyn TraceSource>>) -> super::insights_week::CounterJob {
        let origins = self.origins;
        sources.extend(self.extra_sources);
        // The folder's resolved rule, the contribution override included
        // (owner decision D4): a global Never leaves every folder out, as
        // it does from sending. The state and policy locks are each taken
        // briefly, with nothing of the pass's held.
        let project_of =
            move |shared: &DaemonShared, candidate: &super::insights_week::CounterCandidate| {
                let origin = &origins[candidate.origin];
                let source = sources[origin.source_index].as_ref();
                let cwd = if origin.insights_only {
                    // Discovery peeked it; else the adapter's own load.
                    origin.session_ref.cwd.clone().or_else(|| {
                        source
                            .load(&origin.session_ref)
                            .ok()
                            .and_then(|transcript| transcript.cwd)
                    })
                } else {
                    resolve_cwd(shared, source, &origin.session_ref, &origin.observation)
                };
                let (project_key, _) = project_for(cwd.as_deref());
                let never = shared
                    .policy
                    .lock()
                    .expect("policy lock")
                    .resolve(&project_key)
                    == ProjectMode::Ignore;
                (project_key, never)
            };
        super::insights_week::CounterJob {
            candidates: self.candidates,
            spawned: self.spawned,
            never_project_keys: self.never_project_keys,
            now: self.now,
            quiescence_secs: self.quiescence_secs,
            project_of: Box::new(project_of),
        }
    }
}

/// Record what is on disk for the Flow 1 grant `grant`, per source: each
/// source this full pass discovered that the grant has not recorded yet --
/// the first pass after the grant, a harness connected or re-rooted since,
/// or one whose discovery failed before -- has every session and the project
/// each belongs to recorded, eligible or not. Only a full pass may do this; a
/// scoped pass sees only what changed. See `policy::AutomaticGrant`.
fn record_sources_for_grant(
    shared: &DaemonShared,
    ctx: &PassContext,
    grant: DateTime<Utc>,
    discovered: &[(&dyn TraceSource, Vec<SessionRef>)],
) {
    // A new recording can hold an already-queued session in a grant-armed
    // project without changing that entry's state.
    let decisions_owed_before = shared.decisions_owed_value();
    for (source, refs) in discovered {
        let key = ctx.source_key(source.name());
        if !shared
            .policy
            .lock()
            .expect("policy lock")
            .needs_source_record(grant, &key)
        {
            continue;
        }
        let mut sessions = std::collections::BTreeSet::new();
        let mut projects = std::collections::BTreeSet::new();
        for session_ref in refs {
            sessions.insert(session_ref.path.to_string_lossy().to_string());
            projects.insert(project_key_of(shared, *source, session_ref));
        }
        let mut policy = shared.policy.lock().expect("policy lock");
        let mut recorded = policy.record_source(grant, &key, sessions, projects);
        // A home and the store its tool has not made yet are one source
        // (owner decision 2026-11-18): the store counts as recorded too, so
        // a session written there after this record arms. Checked again
        // now, after the listing: a store made since was not listed here,
        // and is recorded on its own once it is read.
        if let Some((store, store_key)) = ctx.store_to_come_key(source.name())
            && matches!(
                std::fs::symlink_metadata(store),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound
            )
        {
            recorded |= policy.carry_source_record(grant, &key, &store_key);
        }
        if recorded && policy.save(&shared.store).is_err() {
            tracing::warn!("could not persist what was on disk for the automatic grant");
        }
    }
    shared.publish_if_decisions_owed_changed(decisions_owed_before);
}

/// Record what is on disk for the arm-from-now armings `armings` (K5), per
/// source, exactly as `record_sources_for_grant` does for the grant: every
/// session each discovered source lists, eligible or not, before any session
/// is visited. Only a full pass may do this. See `policy::ArmedFromNow`.
fn record_sources_for_armings(
    shared: &DaemonShared,
    ctx: &PassContext,
    armings: &[(String, DateTime<Utc>)],
    discovered: &[(&dyn TraceSource, Vec<SessionRef>)],
) {
    // The first source record replaces the blanket send-time hold with
    // the recorded paths; queued paths absent from it can stop waiting.
    let decisions_owed_before = shared.decisions_owed_value();
    for (source, refs) in discovered {
        let key = ctx.source_key(source.name());
        if !shared
            .policy
            .lock()
            .expect("policy lock")
            .needs_arming_record(armings, &key)
        {
            continue;
        }
        let sessions: std::collections::BTreeSet<String> = refs
            .iter()
            .map(|r| r.path.to_string_lossy().to_string())
            .collect();
        let mut policy = shared.policy.lock().expect("policy lock");
        let recorded = policy.record_source_for_armings(armings, &key, sessions);
        if (recorded | policy.prune_arming_record()) && policy.save(&shared.store).is_err() {
            // The record stays in memory, so this daemon still holds the
            // backlog back; a restart before the next save re-records from
            // an unrecorded state, which holds everything meanwhile.
            tracing::warn!("could not persist what was on disk for an arming from now");
        }
    }
    shared.publish_if_decisions_owed_changed(decisions_owed_before);
}

/// The project a session belongs to, through the same cwd cache the pass
/// uses.
pub(super) fn project_key_of(
    shared: &DaemonShared,
    source: &dyn TraceSource,
    session_ref: &SessionRef,
) -> String {
    let modified_at = session_ref.group_modified_at.or_else(|| {
        std::fs::metadata(&session_ref.path)
            .and_then(|m| m.modified())
            .ok()
            .map(DateTime::<Utc>::from)
    });
    let cwd = match modified_at {
        Some(modified_at) => {
            let obs = Observation {
                path: session_ref.path.clone(),
                size_bytes: session_ref.size_bytes,
                modified_at,
            };
            resolve_cwd(shared, source, session_ref, &obs)
        }
        None => session_ref.cwd.clone(),
    };
    super::policy::project_for(cwd.as_deref()).0
}

/// Arm `project_key` under the Flow 1 grant when this session is the first
/// sign of a project it covers: a new project for legacy grants, or any
/// nonignored Ask project for an include-existing grant. The arming writes an explicit
/// policy entry, the terms it is granted under, and an audit row -- recorded
/// first, as `set_project_mode` does, so there is never an armed project
/// with no record of how it was armed. Returns the mode now in force.
fn arm_by_default(
    shared: &DaemonShared,
    ctx: &PassContext,
    source: &dyn TraceSource,
    project_key: &str,
    session_path: &Path,
) -> ProjectMode {
    let path = session_path.to_string_lossy();
    let source_key = ctx.source_key(source.name());
    let Some(terms) = ctx.grant_terms.clone() else {
        return ProjectMode::NotifyOnly;
    };
    let label = {
        let policy = shared.policy.lock().expect("policy lock");
        if !policy.arms_by_default(project_key, &path, &source_key) {
            return ProjectMode::NotifyOnly;
        }
        super::policy::project_label_for(
            super::policy::display_path_for_key(project_key)
                .as_deref()
                .unwrap_or(project_key),
        )
    };
    let entry = super::audit::AuditEntry {
        at: ctx.now,
        action: "armed-by-default".to_string(),
        project_label: Some(label),
        detail: None,
    };
    if super::audit::append(&shared.store, &entry).is_err() {
        tracing::warn!("could not record automatic project arming; it asks first");
        return ProjectMode::NotifyOnly;
    }
    // Arming can move the badge with no queue change (entries already
    // waiting in this project stop needing a decision), so compare across
    // it (K6).
    let decisions_owed_before = shared.decisions_owed_value();
    let mode = arm_under_grant(shared, ctx, project_key, &path, &source_key, terms);
    shared.publish_if_decisions_owed_changed(decisions_owed_before);
    mode
}

/// The locked half of [`arm_by_default`]: re-check and arm under the policy
/// lock, then persist. Split out so the caller can compare the badge count
/// on either side of it with no lock held.
fn arm_under_grant(
    shared: &DaemonShared,
    ctx: &PassContext,
    project_key: &str,
    path: &str,
    source_key: &str,
    terms: super::grant_terms::GrantTerms,
) -> ProjectMode {
    let mut policy = shared.policy.lock().expect("policy lock");
    // Re-checked: the grant or the project may have changed while the audit
    // row was written.
    if !policy.arms_by_default(project_key, path, source_key)
        || policy.arm_by_grant(project_key, ctx.now, terms).is_err()
    {
        return ProjectMode::NotifyOnly;
    }
    // What the grant screen claimed, so a later rewording can be told (K5).
    policy.record_arming_claim(
        project_key,
        super::arming_wording::grant_arming_claim(ctx.disclosure),
    );
    if policy.save(&shared.store).is_err() {
        tracing::warn!("could not persist automatic project arming");
    }
    ProjectMode::AutoUpload
}

/// Whether a session waits for the contributor even though its project is
/// armed: the automatic grant armed the project and the session was on disk
/// at a grant. Arming nothing already on disk has to cover approval, not only
/// arming -- a pre-grant session can come to read as a project the grant
/// armed later (its recorded cwd changed, or it gained one after sitting in
/// the unknown bucket). Both unattended approval sites ask this.
///
/// It also answers for a project the contributor armed from now (K5): a
/// session on disk at that arming, or from a source not yet recorded for it,
/// waits too. One question, `ProjectPolicy::waits_for_a_person`, so the two
/// holds cannot drift apart at the two sites.
fn waits_for_a_person(
    shared: &DaemonShared,
    ctx: &PassContext,
    source: &dyn TraceSource,
    project_key: &str,
    session_path: &Path,
) -> bool {
    shared
        .policy
        .lock()
        .expect("policy lock")
        .waits_for_a_person(
            project_key,
            &session_path.to_string_lossy(),
            &ctx.source_key(source.name()),
        )
}

/// Record `session_path` as on disk at `project_key`'s arming from now when
/// its content started before the arming: the session's first event, or the
/// file's birth time, is earlier than `armed_at`. See
/// `ProjectPolicy::hold_for_arming`.
fn hold_if_older_than_arming(
    shared: &DaemonShared,
    ctx: &PassContext,
    source: &dyn TraceSource,
    project_key: &str,
    session_path: &Path,
    started_at: Option<DateTime<Utc>>,
) {
    let Some(armed_at) = shared
        .policy
        .lock()
        .expect("policy lock")
        .armed_from_now_at(project_key)
    else {
        return;
    };
    let born = std::fs::metadata(session_path)
        .and_then(|m| m.created())
        .ok()
        .map(DateTime::<Utc>::from);
    if !(started_at.is_some_and(|t| t < armed_at) || born.is_some_and(|b| b < armed_at)) {
        return;
    }
    let decisions_owed_before = shared.decisions_owed_value();
    let mut policy = shared.policy.lock().expect("policy lock");
    if policy.hold_for_arming(
        project_key,
        &session_path.to_string_lossy(),
        &ctx.source_key(source.name()),
    ) && policy.save(&shared.store).is_err()
    {
        tracing::warn!("could not persist holding an older session for an arming from now");
    }
    drop(policy);
    shared.publish_if_decisions_owed_changed(decisions_owed_before);
}

/// Maps a path something happened at to the session that owns it, without
/// walking the corpus.
///
/// A path is not a session: a claude-code write under
/// `<uuid>/subagents/<agent>.jsonl` belongs to the parent conversation, which
/// is the group-address rule `discover` already implements and which must not
/// be re-derived here. The lookup is therefore source-specific and belongs
/// beside `discover` on `TraceSource`; until it lands there, the caller
/// supplies it and this module stays agnostic about how it is answered.
/// Returning `None` means "this path is not this source's, or names nothing".
pub type SessionAt<'a> = &'a dyn Fn(&dyn TraceSource, &Path) -> Option<SessionRef>;

/// One pass over an explicit set of session paths.
///
/// The sibling of `tick`: same paused check, same off-worker dispatch, same
/// per-session work and same epilogue -- only the question "which sessions?"
/// is answered differently. Nothing about *what* is decided changes; see
/// `visit_session`.
pub async fn tick_paths(
    shared: &DaemonShared,
    now: DateTime<Utc>,
    paths: &[PathBuf],
    session_at: SessionAt<'_>,
) -> Result<TickReport> {
    if shared.is_paused(now) {
        return Ok(TickReport::default());
    }
    let max_queue_entries = {
        let s = shared.settings.lock().expect("settings lock");
        s.max_queue_entries
    };
    let source_roots = shared.source_roots_with_routing();
    super::run_blocking(|| {
        tick_over_paths(
            shared,
            now,
            all_sources(&source_roots),
            source_roots.source_identities(),
            max_queue_entries,
            paths,
            session_at,
        )
    })
}

/// The scoped pass, over an explicit source list; `tick_over`'s sibling.
///
/// Visits exactly the sessions the supplied paths resolve to and never calls
/// `discover`, which is the entire point: the full walk is what costs, and it
/// costs whether or not anything moved.
///
/// Two paths that resolve to the same session (a conversation and one of its
/// delegated transcripts, say, both written in the same burst) are visited
/// once. A second visit in the same pass would record a second observation of
/// a byte count that has not moved between them, which is precisely the
/// signal `eligibility::evaluate` reads as "stable".
fn tick_over_paths(
    shared: &DaemonShared,
    now: DateTime<Utc>,
    sources: Vec<Box<dyn TraceSource>>,
    source_identities: SourceIdentities,
    max_queue_entries: usize,
    paths: &[PathBuf],
    session_at: SessionAt<'_>,
) -> Result<TickReport> {
    // The whole pass, from the config read to the epilogue, under the pass
    // lock: see `DaemonShared::pass_lock`.
    let _pass = shared
        .pass_lock
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    release_stale_holds(shared, now);
    let ctx = PassContext::read(shared, now, max_queue_entries, source_identities);
    // Before any session is visited, so a project whose grant was just
    // voided is already ask-first when its sessions are looked at -- and
    // against the same config snapshot the pass uses, so a widening written
    // between two reads cannot be missed by the sweep and used by the pass.
    sweep_grants(shared, &ctx);
    sweep_arming_wording(shared, &ctx);
    let mut out = PassOutcome::default();
    let mut visited: HashSet<PathBuf> = HashSet::new();

    for path in paths {
        for source in &sources {
            let Some(session_ref) = session_at(source.as_ref(), path) else {
                continue;
            };
            if !visited.insert(session_ref.path.clone()) {
                break;
            }
            visit_session(shared, &ctx, source.as_ref(), &session_ref, &mut out);
            break;
        }
    }

    let report = finish_pass(shared, out, false, now)?;
    report_gate(shared, &ctx.gate, &report);
    Ok(report)
}

/// Queue each of `refs` as a `Pending` offer because a person chose it in
/// the first-run picker, answering per session with its entry id or a fixed
/// refusal label, in the order given.
///
/// Not `visit_session`, on purpose. That path waits for two observations of
/// the same size (an unseen session is `Unstable` on first sight), honours
/// the queue cap, and in an armed folder creates the entry `Approved`
/// unattended -- an approval `set_project_mode notify_only` would retract.
/// None of that fits an explicit selection: the caller has already checked
/// quiescence, a person's choice is not the watcher offering more, and the
/// approval that follows is the person's own. Everything else is the
/// watcher's: the same pass lock, the same cwd resolution and keying, and
/// the same entry (`new_entry`), never armed.
///
/// A session that resolves to a project other than `project_key` once read
/// is refused `session-project-changed`, not filed elsewhere: the person
/// chose it under this folder. A session in a folder whose rule is Never is
/// refused `project-mode-never`. One walk of the declared sources finds the
/// adapter for every ref; a ref no source lists any more is
/// `session-file-vanished`. Labels only -- no path reaches a log line.
pub(crate) fn offer_for_a_person(
    shared: &DaemonShared,
    now: DateTime<Utc>,
    refs: &[SessionRef],
    project_key: &str,
) -> Vec<std::result::Result<uuid::Uuid, &'static str>> {
    let source_roots = shared.source_roots_with_routing();
    let sources = all_sources(&source_roots);
    // path -> the source that lists it and the ref it lists now, from one
    // walk. The fresh ref, not the caller's, is what is judged and read: a
    // grouped session's members and their newest mtime are the ones on disk
    // now, so a delegated transcript written since the caller's walk still
    // reads as a session being written.
    let mut owner: std::collections::HashMap<PathBuf, (usize, SessionRef)> =
        std::collections::HashMap::new();
    for (i, source) in sources.iter().enumerate() {
        let Ok(found) = source.discover() else {
            continue;
        };
        for r in found {
            owner.entry(r.path.clone()).or_insert((i, r));
        }
    }
    let _pass = shared
        .pass_lock
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // No cap: see the doc. The rest of the context is the pass's own.
    let ctx = PassContext::read(shared, now, usize::MAX, source_roots.source_identities());
    let quiescence_secs = shared
        .settings
        .lock()
        .expect("settings lock")
        .quiescence_secs;
    let mut out = Vec::with_capacity(refs.len());
    let mut changed = false;
    for session_ref in refs {
        let offered = owner
            .get(&session_ref.path)
            .map(|(i, fresh)| (sources[*i].as_ref(), fresh))
            .ok_or(super::past_sessions::LABEL_SESSION_FILE_VANISHED)
            .and_then(|(source, fresh)| {
                offer_one(shared, &ctx, source, fresh, project_key, quiescence_secs)
            });
        if offered.is_ok() {
            changed = true;
        }
        out.push(offered);
    }
    if changed {
        let queue = shared.queue.lock().expect("queue lock");
        // The approval that follows saves again; a failure here leaves the
        // offers in memory for that save, and costs nothing that matters.
        if queue.save(&shared.store).is_err() {
            tracing::warn!("could not persist a chosen past session's offer");
        }
    }
    out
}

/// One session of [`offer_for_a_person`].
fn offer_one(
    shared: &DaemonShared,
    ctx: &PassContext,
    source: &dyn TraceSource,
    session_ref: &SessionRef,
    project_key: &str,
    quiescence_secs: u64,
) -> std::result::Result<uuid::Uuid, &'static str> {
    let modified_at = session_modified_at(session_ref)
        .ok_or(super::past_sessions::LABEL_SESSION_FILE_VANISHED)?;
    let obs = Observation {
        path: session_ref.path.clone(),
        size_bytes: session_ref.size_bytes,
        modified_at,
    };
    // Judged again at the read, not only at the caller's walk: a session
    // written to in between is still not read half-written.
    if ctx.now.signed_duration_since(obs.modified_at).num_seconds() < quiescence_secs as i64 {
        return Err(super::past_sessions::LABEL_SESSION_STILL_ACTIVE);
    }
    {
        let queue = shared.queue.lock().expect("queue lock");
        if queue.dismissed_at_path(&obs.path) {
            return Err(super::past_sessions::LABEL_SESSION_DISMISSED);
        }
        if queue.kept_at_path(&obs.path) {
            return Err(super::past_sessions::LABEL_SESSION_KEPT);
        }
        // Offered since the caller looked (a pass ran in between): that
        // offer is the one to approve, if it still waits.
        if let Some(live) = queue.all().iter().rev().find(|e| {
            e.path == obs.path && matches!(e.state, QueueState::Pending | QueueState::Approved)
        }) {
            return match live.state {
                QueueState::Pending => Ok(live.entry_id),
                _ => Err(super::past_sessions::LABEL_NOT_PENDING),
            };
        }
    }
    let cwd = resolve_cwd(shared, source, session_ref, &obs);
    let (resolved_key, project_path) = project_for(cwd.as_deref());
    if resolved_key != project_key {
        return Err(super::past_sessions::LABEL_SESSION_PROJECT_CHANGED);
    }
    if shared
        .policy
        .lock()
        .expect("policy lock")
        .resolve(&resolved_key)
        == ProjectMode::Ignore
    {
        return Err(super::past_sessions::LABEL_PROJECT_MODE_NEVER);
    }
    let transcript = source.load(session_ref).map_err(|err| {
        if err
            .downcast_ref::<crate::source::SessionTooLarge>()
            .is_some()
        {
            super::queue::REASON_TOO_LARGE
        } else {
            // No `err` in the log: its `Display` can carry a path.
            tracing::debug!("a chosen past session could not be read");
            super::past_sessions::LABEL_SESSION_UNREADABLE
        }
    })?;
    // As `visit_session` does in an armed folder: content older than an
    // arming from now is recorded on that arming, so if the person's
    // approval below does not land, the offer it leaves still waits for a
    // person rather than going out unattended.
    if shared
        .policy
        .lock()
        .expect("policy lock")
        .resolve(&resolved_key)
        == ProjectMode::AutoUpload
    {
        hold_if_older_than_arming(
            shared,
            ctx,
            source,
            &resolved_key,
            &obs.path,
            transcript.started_at,
        );
    }
    let (known, returned_from_keep) = {
        let policy = shared.policy.lock().expect("policy lock");
        let queue = shared.queue.lock().expect("queue lock");
        (
            known_keys(&policy, queue.all().iter().map(|e| e.project_key.clone())),
            queue.returned_from_keep_at_path(&obs.path),
        )
    };
    let placement = Placement {
        project_label: disambiguated_label(&resolved_key, project_path.as_deref(), &known),
        project_key: resolved_key,
        project_path,
        cwd,
    };
    let entry = new_entry(
        ctx,
        session_ref,
        &obs,
        &transcript,
        placement,
        false,
        returned_from_keep,
    );
    let entry_id = entry.entry_id;
    let session_hash = entry.session_hash.clone();
    // Policy before queue. The folder's rule is read again under the lock
    // that inserts: Never set while this session was read must not be met
    // by a new offer, since setting it refused only what was waiting then.
    let policy = shared.policy.lock().expect("policy lock");
    if policy.holds_every_send() || policy.resolve(project_key) == ProjectMode::Ignore {
        return Err(super::past_sessions::LABEL_PROJECT_MODE_NEVER);
    }
    let mut queue = shared.queue.lock().expect("queue lock");
    drop(policy);
    // No cap (`usize::MAX`): a person's choice lands in a full queue, and
    // once approved it does not count against the watcher's cap
    // (`queue::counts_against_the_cap`). The queue-full label is left as it
    // stands -- the watcher's offers are still refused.
    let outcome = queue
        .replace_live_at_path(entry, usize::MAX)
        .map_err(|_| super::health::LABEL_QUEUE_FULL)?;
    if outcome.inserted {
        return Ok(entry_id);
    }
    // Already tracked under this hash: approve that offer if it waits, or
    // offer it again if it aged out -- the person chose it.
    match queue
        .all()
        .iter()
        .find(|e| e.session_hash == session_hash)
        .map(|e| (e.entry_id, e.state))
    {
        Some((id, QueueState::Pending)) => Ok(id),
        Some((id, QueueState::Expired)) if queue.revive_expired(id, ctx.now) => Ok(id),
        _ => Err(super::past_sessions::LABEL_NOT_PENDING),
    }
}

/// Release holds whose cause has gone, before any session is visited.
///
/// Today the only hold is for token-distribution review, which exists only
/// while `token_distributions_contribution` is on. Checked every pass rather
/// than when the setting changes, so no route to turning it off -- the
/// socket, a config edit, a restart -- can leave the holds behind.
fn release_stale_holds(shared: &DaemonShared, now: DateTime<Utc>) {
    let token_review_on = {
        let s = shared.settings.lock().expect("settings lock");
        s.token_distributions_contribution
    };
    if token_review_on {
        return;
    }
    let released = {
        let mut queue = shared.queue.lock().expect("queue lock");
        let released = queue
            .release_holds_for_reason(super::queue::REASON_TOKEN_DISTRIBUTION_REVIEW_REQUIRED, now);
        if released > 0 && queue.save(&shared.store).is_err() {
            tracing::warn!("could not persist released holds");
        }
        released
    };
    if released > 0 {
        shared.publish(EVENT_QUEUE_CHANGED, serde_json::json!({}));
    }
}

// Lets a test exercise the enforced gate while it ships unenforced.
//
// Thread-local rather than a shared flag because tests run in parallel and a
// global would leak between them; each `#[tokio::test]` runs on its own
// current-thread runtime. Compiled out of every non-test build.
#[cfg(test)]
thread_local! {
    static ENFORCE_GATE_FOR_TEST: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn gate_enforced() -> bool {
    #[cfg(test)]
    if ENFORCE_GATE_FOR_TEST.with(std::cell::Cell::get) {
        return true;
    }
    super::automatic_gate::ENFORCED
}

/// Void every standing grant the terms in force no longer cover.
///
/// R6 of the connect-and-forget design; see `grant_terms` for what widens a
/// grant. A voided project returns to ask-first: nothing more from it is
/// approved on the contributor's behalf until they arm it again, which
/// records the new terms. Approvals already made under the old terms are
/// stopped by the uploader, which re-derives `input_fingerprint` before every
/// send -- every widening this rule checks is also a change to that
/// fingerprint -- and revokes them to `Pending`, where the watcher, the
/// project no longer armed, leaves them for the contributor.
///
/// Void first and record second. Arming records first so that a failed
/// write blocks it; voiding is the safe direction, so it must happen even
/// when the audit cannot be written, and a failed write is logged instead.
/// Audit and log carry labels only.
fn sweep_grants(shared: &DaemonShared, ctx: &PassContext) {
    let Some(current) = ctx.grant_terms.as_ref() else {
        return;
    };
    let now = ctx.now;
    let (sweep, returned) = {
        let mut policy = shared.policy.lock().expect("policy lock");
        let sweep = policy.sweep_grants(current, now);
        // Fixed labels, never the error: its context can carry a path.
        if sweep.changed() && policy.save(&shared.store).is_err() {
            tracing::warn!("could not persist the grant sweep");
        }
        // A voided "Automatic" override leaves folders that ask: what
        // it approved unattended there and has not sent goes back to waiting
        // now, as clearing the override does, rather than showing approved
        // until the send-time check catches it. Queue after policy, as
        // everywhere.
        let returned = if sweep.contribution_override_voided.is_some() {
            let mut queue = shared.queue.lock().expect("queue lock");
            let returned = super::ipc::return_unattended_the_override_stops(&policy, &mut queue);
            if returned > 0 && queue.save(&shared.store).is_err() {
                tracing::warn!("could not persist the override void's returned approvals");
            }
            returned
        } else {
            0
        };
        (sweep, returned)
    };
    if let Some(reasons) = &sweep.contribution_override_voided {
        let entry = super::audit::AuditEntry {
            at: now,
            action: "contribution-override-voided".to_string(),
            project_label: None,
            detail: Some(reasons.join(",")),
        };
        if super::audit::append(&shared.store, &entry).is_err() {
            tracing::warn!("could not record a voided contribution override");
        }
        tracing::info!(
            reasons = ?reasons,
            "the auto-contribute override was voided; every folder is back on its own setting"
        );
    }
    if returned > 0 {
        shared.publish(EVENT_QUEUE_CHANGED, serde_json::json!({}));
    }
    for voided in &sweep.voided {
        let entry = super::audit::AuditEntry {
            at: now,
            action: "auto-upload-voided".to_string(),
            project_label: Some(voided.project_label.clone()),
            detail: Some(voided.reasons.join(",")),
        };
        if super::audit::append(&shared.store, &entry).is_err() {
            tracing::warn!("could not record a voided grant");
        }
        tracing::info!(
            reasons = ?voided.reasons,
            "an automatic-contribution grant was voided; the project now asks first"
        );
    }
    if let Some(reasons) = &sweep.automatic_grant_voided {
        let entry = super::audit::AuditEntry {
            at: now,
            action: "automatic-grant-voided".to_string(),
            project_label: None,
            detail: Some(reasons.join(",")),
        };
        if super::audit::append(&shared.store, &entry).is_err() {
            tracing::warn!("could not record a voided automatic grant");
        }
        tracing::info!(
            reasons = ?reasons,
            "the automatic-contribution grant was voided; new projects ask first"
        );
    }
    if !sweep.voided.is_empty()
        || sweep.automatic_grant_voided.is_some()
        || sweep.contribution_override_voided.is_some()
    {
        shared.publish(super::ipc::EVENT_STATUS_CHANGED, serde_json::json!({}));
    }
}

/// K5: tell every armed folder whose arming words claimed more than the
/// words in force for it now. See `arming_wording`.
///
/// The folder stays armed; the notice, the recorded claim and the audit row
/// are the whole effect. Notice and claim go in one save, so a rewording is
/// never recorded without the notice that tells the contributor. Audit and
/// log carry labels only.
fn sweep_arming_wording(shared: &DaemonShared, ctx: &PassContext) {
    // The words in force for each folder follow that folder's own
    // disclosure (K6's `automatic_gate::project_disclosure`, through
    // `arming_wording::claim_in_force`), read under the same lock as the
    // sweep so the tally cannot move between the two.
    let reworded = {
        let mut policy = shared.policy.lock().expect("policy lock");
        let in_force: std::collections::BTreeMap<String, super::arming_wording::ArmingClaim> =
            policy
                .projects
                .keys()
                .map(|key| {
                    (
                        key.clone(),
                        super::arming_wording::claim_in_force(&policy, key),
                    )
                })
                .collect();
        let reworded = policy.sweep_arming_claims(
            |key| {
                in_force
                    .get(key)
                    .copied()
                    .unwrap_or(super::arming_wording::ArmingClaim::ModelScrubbed)
            },
            ctx.now,
        );
        // The "Automatic" override is armed by its own words (#1208):
        // judged against what the arming offer says now, as a folder that
        // has sent nothing yet is (`claim_in_force` for a key with no entry).
        let override_in_force =
            super::arming_wording::claim_in_force(&policy, super::policy::OVERRIDE_ARMING_KEY);
        let override_reworded = policy.sweep_override_claim(override_in_force, ctx.now);
        if (!reworded.is_empty() || override_reworded) && policy.save(&shared.store).is_err() {
            tracing::warn!("could not persist an arming rewording");
        }
        (reworded, override_reworded)
    };
    let (reworded, override_reworded) = reworded;
    if override_reworded {
        let entry = super::audit::AuditEntry {
            at: ctx.now,
            action: "arming-reworded".to_string(),
            project_label: None,
            detail: Some("patterns-only".to_string()),
        };
        if super::audit::append(&shared.store, &entry).is_err() {
            tracing::warn!("could not record an arming rewording");
        }
        tracing::info!(
            "the auto-contribute override's wording no longer claims a model scrubs; the contributor is told"
        );
        shared.publish(super::ipc::EVENT_STATUS_CHANGED, serde_json::json!({}));
    }
    for label in &reworded {
        let entry = super::audit::AuditEntry {
            at: ctx.now,
            action: "arming-reworded".to_string(),
            project_label: Some(label.clone()),
            detail: Some("patterns-only".to_string()),
        };
        if super::audit::append(&shared.store, &entry).is_err() {
            tracing::warn!("could not record an arming rewording");
        }
    }
    if !reworded.is_empty() {
        tracing::info!(
            folders = reworded.len(),
            "armed folders' wording no longer claims a model scrubs them; the contributor is told"
        );
        shared.publish(super::ipc::EVENT_STATUS_CHANGED, serde_json::json!({}));
    }
}

/// Record what the gate held on this full pass, for
/// `status.automatic_contribution_held`, and raise or retract the health
/// label `automatic-contribution-held` from it.
///
/// Only from a full pass (`report.gate_blocked` is `Some`): the count is a
/// level, and a scoped pass sees only changed paths, so it can neither raise
/// nor clear it. See `automatic_gate::ENFORCED`.
fn record_gate_held(
    shared: &DaemonShared,
    ctx: &PassContext,
    report: &TickReport,
    by_project: std::collections::BTreeMap<String, usize>,
) {
    let Some(held_sessions) = report.gate_blocked else {
        return;
    };
    let held = super::ipc::GateHeld {
        held_sessions,
        reasons: if held_sessions > 0 {
            ctx.gate.unmet.iter().map(|u| u.reason).collect()
        } else {
            Vec::new()
        },
        projects: if held_sessions > 0 {
            by_project
        } else {
            std::collections::BTreeMap::new()
        },
    };
    let changed = {
        let mut slot = shared.gate_held.lock().expect("gate held lock");
        let changed = *slot != held;
        *slot = held;
        changed
    };
    {
        let mut health = shared.health.lock().expect("health lock");
        if held_sessions > 0 {
            health.fail(health::LABEL_AUTOMATIC_CONTRIBUTION_HELD, ctx.now);
        } else {
            health.resolve(health::LABEL_AUTOMATIC_CONTRIBUTION_HELD);
        }
    }
    if changed {
        shared.publish(super::ipc::EVENT_STATUS_CHANGED, serde_json::json!({}));
    }
}

/// Each source's name and root, as `SourceRoots::source_identities` gives
/// them.
type SourceIdentities = std::collections::BTreeMap<&'static str, String>;

/// What a pass reads once, up front, and hands to every session it visits.
struct PassContext {
    now: DateTime<Utc>,
    max_queue_entries: usize,
    consent_scopes: Vec<String>,
    approval_inputs: Option<String>,
    /// The signup flag, read once per pass with everything else. Off for an
    /// invited contributor, whose entries carry no eligibility at all -- see
    /// `QueueEntry::eligibility`.
    admission_evidence: bool,
    /// Whether an unattended approval may happen this pass. Evaluated once,
    /// with the config, because every requirement it checks today is about
    /// the contributor rather than a particular session.
    gate: super::automatic_gate::GateVerdict,
    /// The Manual Scrub check (K4 of #1118): no session is approved on
    /// anyone's behalf this pass, armed folders included. Read once with the
    /// settings, like everything else here. Not a gate hold: nothing is
    /// waiting for a requirement to be met, everything is waiting for a
    /// person, as the contributor asked.
    scrub_check_manual: bool,
    /// Whether anything may be approved on the contributor's behalf under
    /// the enrollment this pass reads: false while its scopes were saved by
    /// enrollment and never chosen (`config::consent_hold`). Such a session
    /// waits for a person, whose `approve` is refused for the same reason
    /// until the scopes are chosen. Not a gate hold, and not counted as one.
    consent_chosen: bool,
    /// R1's disclosure for this contributor, from the same config: what the
    /// Flow 1 grant screen claimed, recorded when the grant arms a project.
    /// The K5 sweep reads each folder's own disclosure instead; see
    /// `sweep_arming_wording`.
    disclosure: super::automatic_gate::Disclosure,
    /// The grant terms in force, from the same config and settings this pass
    /// reads. `None` without a config. See `sweep_grants`.
    grant_terms: Option<super::grant_terms::GrantTerms>,
    /// Each source's name and root, for the automatic grant's per-source
    /// record: from the same `SourceRoots` the pass's sources were built
    /// from, never a second read of the settings. See `tick_over`.
    source_identities: SourceIdentities,
    /// Each declared tool home whose store is not made yet, from the same
    /// `SourceRoots` (`SourceRoots::stores_to_come`): the store, and the
    /// identity the source will have once it is read there. Only a full
    /// pass sets it, for the automatic grant's record; empty otherwise.
    stores_to_come: std::collections::BTreeMap<&'static str, (PathBuf, String)>,
}

impl PassContext {
    /// A source as the automatic grant records it: its name and its root, so
    /// a harness pointed at another root is recorded afresh.
    fn source_key(&self, name: &str) -> String {
        match self.source_identities.get(name) {
            Some(root) => Self::key_of(name, root),
            None => name.to_string(),
        }
    }

    /// The key a source named `name` with the identity `identity` is
    /// recorded under.
    fn key_of(name: &str, identity: &str) -> String {
        format!("{name} {identity}")
    }

    /// The key `name` will be recorded under once the store its declared
    /// home does not have yet is made, with that store: `None` when its
    /// root is not such a home. See `stores_to_come`.
    fn store_to_come_key(&self, name: &str) -> Option<(&Path, String)> {
        self.stores_to_come
            .get(name)
            .map(|(store, identity)| (store.as_path(), Self::key_of(name, identity)))
    }

    fn read(
        shared: &DaemonShared,
        now: DateTime<Utc>,
        max_queue_entries: usize,
        source_identities: SourceIdentities,
    ) -> Self {
        // The terms an auto-approval would be given under: the consent scopes,
        // and a fingerprint of everything else outside the session file that
        // determines the envelope. See `QueueEntry::approved_scopes` /
        // `approved_inputs`.
        //
        // Read once per pass rather than once per eligible candidate. It was
        // per-candidate, which meant re-reading and re-parsing the contributor
        // config file once for every session in the corpus on every poll -- and
        // a tick is a snapshot of the settings already (`max_queue_entries` and
        // the source declarations are taken once, above), so there is nothing
        // for a mid-pass re-read to be more correct about.
        let cfg = shared.store.load_config().ok().flatten();
        let consent_scopes = cfg
            .as_ref()
            .map(|c| c.consent_scopes.clone())
            .unwrap_or_default();
        let (attested_bodies, scrub_check_manual) = {
            let s = shared.settings.lock().expect("settings lock");
            (
                s.ironwire_attested_bodies,
                s.scrub_check == super::settings::ScrubCheck::Manual,
            )
        };
        let approval_inputs = cfg
            .as_ref()
            .map(|c| crate::daemon::preview::input_fingerprint(c, attested_bodies));
        let grant_terms = cfg.as_ref().map(|c| {
            super::grant_terms::GrantTerms::current(
                c,
                attested_bodies,
                &super::grant_terms::env_filter_backend(),
            )
        });
        let admission_evidence = cfg
            .as_ref()
            .and_then(|c| c.witness.as_ref())
            .is_some_and(|w| w.admission_evidence);
        let gate = super::automatic_gate::evaluate_with(
            cfg.as_ref(),
            gate_enforced(),
            shared.account_admission.current(cfg.as_ref()),
        );
        let disclosure = super::automatic_gate::disclosure(cfg.as_ref());
        let consent_chosen = crate::config::consent_hold(cfg.as_ref()).is_none();
        Self {
            now,
            max_queue_entries,
            consent_scopes,
            consent_chosen,
            approval_inputs,
            admission_evidence,
            gate,
            scrub_check_manual,
            disclosure,
            grant_terms,
            source_identities,
            stores_to_come: Default::default(),
        }
    }
}

/// What a pass accumulates across the sessions it visits.
#[derive(Default)]
struct PassOutcome {
    report: TickReport,
    /// Whether anything the queue holds moved, and so whether the epilogue
    /// has a save and a publish to do.
    changed: bool,
    /// Whether this pass queued or superseded at least one entry: the
    /// settlement estimate's cue to scan again once things go quiet.
    sessions_changed: bool,
    /// Whether this pass met a session its source declines to read at all.
    /// Separate from `report.too_large` only so the epilogue reads as the
    /// condition it is testing rather than as a count.
    too_large: bool,
    unsupported_export_version: bool,
    /// Sessions the gate held this pass. Kept out of `report` until the
    /// epilogue knows whether the pass was exhaustive; see
    /// `TickReport::gate_blocked`.
    gate_blocked: usize,
    /// The same, per project key, for the held-folder notice. Read only
    /// from a full pass; see `record_gate_held`.
    gate_blocked_by_project: std::collections::BTreeMap<String, usize>,
}

impl PassOutcome {
    fn hold(&mut self, project_key: &str) {
        self.gate_blocked += 1;
        *self
            .gate_blocked_by_project
            .entry(project_key.to_string())
            .or_insert(0) += 1;
    }
}

/// Oldest available source age first, independent of source traversal.
/// Discovery's timestamp can be an adapter's cheap file-time estimate;
/// after loading, the upload order uses the transcript's actual start.
fn discovered_in_age_order<'a>(
    discovered: &'a [(&'a dyn TraceSource, Vec<SessionRef>)],
) -> Vec<(&'a dyn TraceSource, &'a SessionRef)> {
    let mut sessions: Vec<_> = discovered
        .iter()
        .flat_map(|(source, refs)| {
            refs.iter().map(move |session| {
                (
                    *source,
                    session,
                    session.started_at.or_else(|| session_modified_at(session)),
                )
            })
        })
        .collect();
    sessions.sort_by(|a, b| {
        (a.2.is_none(), a.2, a.0.name(), &a.1.path).cmp(&(
            b.2.is_none(),
            b.2,
            b.0.name(),
            &b.1.path,
        ))
    });
    sessions
        .into_iter()
        .map(|(source, session, _)| (source, session))
        .collect()
}

/// Sources backed by a database have stable virtual paths, so their own
/// modification time is authoritative. File sources retain the stat fallback.
fn session_modified_at(session_ref: &SessionRef) -> Option<DateTime<Utc>> {
    session_ref.group_modified_at.or_else(|| {
        std::fs::metadata(&session_ref.path)
            .and_then(|metadata| metadata.modified())
            .ok()
            .map(DateTime::<Utc>::from)
    })
}

/// Everything one session costs: observe, evaluate, ask the queue, and load
/// and hash only if all three still warrant it.
///
/// The single implementation of the per-session body. Both entry points call
/// it and neither has a copy; the locks it takes, and the order it takes them
/// in, are the ones the poll path has always taken.
fn visit_session(
    shared: &DaemonShared,
    ctx: &PassContext,
    source: &dyn TraceSource,
    session_ref: &SessionRef,
    out: &mut PassOutcome,
) {
    out.report.observed += 1;
    let Some(modified_at) = session_modified_at(session_ref) else {
        return;
    };
    // Size and mtime come from the `SessionRef`, not from a re-stat
    // of `path`, because a ref can cover more than one file. A
    // claude-code session's delegated transcripts live beside it
    // under `<uuid>/subagents/`, and `path` deliberately stays the
    // parent file so the queue and the upload state keep one stable
    // address per conversation. Judging quiescence on the parent's
    // own mtime would therefore make a subagent that is still being
    // written completely invisible: the daemon would call the group
    // finished mid-delegation, and would never re-offer a
    // conversation that gained forty transcripts after the parent
    // went quiet. `group_modified_at` is `None` for every
    // single-file source, which is exactly the old behaviour.
    let obs = Observation {
        path: session_ref.path.clone(),
        size_bytes: session_ref.size_bytes,
        modified_at,
    };

    // A trajectory session is never armed, whatever the project mode says --
    // on first sight (`would_arm` below) or on any later pass that re-applies
    // a standing opt-in to an entry already queued (the skip-load path).
    //
    // The daemon's trajectory scopes are the staging directory and the
    // folder of exports a contributor may declare (`trajectory_source`; see
    // `DaemonSettings::source_roots`), so a trajectory ref reaching this
    // function IS an import or an export somebody added. Auto-uploading on
    // first sight would send something the contributor may not remember
    // adding, with no prompt. They armed a watched agent store; this is not
    // one, so every such session waits for a person.
    //
    // The check is on the adapter rather than on `declared_source` on
    // purpose: it must hold for every trajectory, including one a
    // contributor dropped in by hand, not only for the ones that name
    // themselves.
    let from_trajectory = session_ref.source == crate::source::SOURCE_TRAJECTORY;

    let (previous_size, prior) = {
        let state = shared.state.lock().expect("state lock");
        (
            state.previous_size(&obs.path),
            state.prior_upload(&obs.path).cloned(),
        )
    };

    let verdict = {
        let settings = shared.settings.lock().expect("settings lock");
        evaluate(&obs, previous_size, prior.as_ref(), ctx.now, &settings)
    };

    // Record the observation regardless, so the next poll can judge
    // size stability.
    {
        let mut state = shared.state.lock().expect("state lock");
        state.observe(&obs.path, obs.size_bytes);
    }

    if verdict != Eligibility::Eligible {
        return;
    }

    // Eligibility cannot tell "already offered and unchanged" from
    // "never offered": it is decided from the observation, the
    // previous poll's size and any prior *upload*, and a session
    // sitting in the queue `Pending` has never uploaded, so it has
    // no prior and comes back `Eligible` forever. Ask the queue
    // before paying for a load. `unchanged_offer_at_path` compares
    // the whole observation -- group size and group mtime -- and
    // deliberately declines whenever a live offer here was built
    // from a different one, so a grown session (a new delegated
    // transcript included) still reaches `replace_live_at_path` and
    // still supersedes.
    //
    // The same lock answers the other half of "can this load
    // produce anything?": a session the queue holds no offer for at
    // all, because the queue is at `ctx.max_queue_entries`. See
    // `Queue::load_can_land` -- and note it answers `true`
    // whenever a live entry sits at this path, so a grown session
    // with a live card still reaches the load and still
    // supersedes, full queue or not.
    //
    // The same lock also answers the question that outranks both: has the
    // contributor already said no to this conversation? See
    // `Queue::dismissed_at_path`. It is checked here, in front of the
    // load, rather than after it, because a declined session someone keeps
    // working in would otherwise be read, parsed and group-hashed on every
    // poll for the rest of its life for a result nothing may act on.
    let (dismissed, kept, already_offered, can_land) = {
        let queue = shared.queue.lock().expect("queue lock");
        (
            queue.dismissed_at_path(&obs.path),
            queue.kept_at_path(&obs.path),
            queue
                .unchanged_offer_at_path(&obs.path, obs.size_bytes, obs.modified_at)
                .map(|e| {
                    (
                        e.entry_id,
                        e.project_key.clone(),
                        e.state,
                        // Either way a person decides it; see
                        // `queue::REASON_RETURNED_FROM_KEEP`.
                        e.held_for_review() || e.returned_from_keep(),
                    )
                }),
            queue.load_can_land(&obs.path, ctx.max_queue_entries),
        )
    };
    // Ahead of every other verdict, including the standing opt-in below: a
    // project's `auto_upload` is a standing yes to sessions the contributor
    // has not ruled on, never an override of one they have declined.
    if dismissed {
        out.report.dismissed += 1;
        return;
    }
    // A kept session is skipped the same way, for as long as it stays kept:
    // "Keep on this Mac" is a decision about the conversation, and a standing
    // `auto_upload` -- including one set after the keep -- must not reach it.
    // See `queue::REASON_KEPT`.
    if kept {
        out.report.kept += 1;
        return;
    }
    if let Some((entry_id, project_key, state, held_for_review)) = already_offered {
        // The project key is taken from the entry rather than
        // re-derived, which also skips `resolve_cwd`: the entry's
        // key came from this same unchanged content, and resolving
        // it again is another per-poll lock and cache probe over
        // the whole corpus for an answer that cannot have moved.
        let mode = {
            let policy = shared.policy.lock().expect("policy lock");
            policy.resolve(&project_key)
        };
        // Onboarding can grant Automatic after discovery has already queued
        // these sessions. Give that grant the same arming path as a newly
        // loaded session; otherwise unchanged history would wait forever.
        let mode = if mode == ProjectMode::NotifyOnly && !from_trajectory {
            arm_by_default(shared, ctx, source, &project_key, &obs.path);
            shared
                .policy
                .lock()
                .expect("policy lock")
                .resolve(&project_key)
        } else {
            mode
        };
        if mode == ProjectMode::Ignore {
            out.report.ignored += 1;
            return;
        }
        // Armed, but not yet settled: leave it `Pending` and look again next
        // poll. The entry stays in the queue meanwhile, so a contributor who
        // opens the app can still approve it by hand -- arming is a standing
        // yes to sending finished work unattended, not a refusal to let them
        // act sooner. See `eligibility::ARMED_SETTLE_SECS`.
        if mode == ProjectMode::AutoUpload
            && state == QueueState::Pending
            && !armed_settle_elapsed(obs.modified_at, ctx.now)
        {
            out.report.armed_not_settled += 1;
            return;
        }
        // The one thing the discarded dedup path did do: re-apply a
        // project's standing opt-in to an entry that has since been
        // put back to `Pending` (by a supersede, or by the
        // consent-scope guard). `approve` only moves `Pending`, so
        // it can never resurrect a dismissed, expired or uploaded
        // entry. Preserved here so skipping the load costs nothing
        // but the load.
        // Through the automatic-contribution gate, like every other approval
        // made on the contributor's behalf. See `automatic_gate`. A session
        // the grant holds back would not be approved either way, so it is
        // not counted as one the gate holds; nor is one held for a person.
        // Nor under the Manual Scrub check, where everything waits for a
        // person (K4 of #1118). Nor for a trajectory session, which always
        // waits for a person (see `from_trajectory`).
        let would_approve = mode == ProjectMode::AutoUpload
            && ctx.consent_chosen
            && !ctx.scrub_check_manual
            && !from_trajectory
            && state == QueueState::Pending
            && !held_for_review
            && !waits_for_a_person(shared, ctx, source, &project_key, &obs.path);
        if would_approve && ctx.gate.blocks() {
            out.hold(&project_key);
        } else if would_approve {
            let mut queue = shared.queue.lock().expect("queue lock");
            if queue.approve_unattended(
                entry_id,
                &ctx.consent_scopes,
                ctx.approval_inputs.as_deref(),
            ) {
                out.changed = true;
                out.report.auto_ready += 1;
                if ctx.gate.would_refuse() {
                    out.report.gate_would_refuse += 1;
                }
            }
        }
        return;
    }

    let cwd = resolve_cwd(shared, source, session_ref, &obs);
    let (project_key, project_path) = project_for(cwd.as_deref());
    let mode = {
        let policy = shared.policy.lock().expect("policy lock");
        policy.resolve(&project_key)
    };
    // Never for a trajectory export: it is a file somebody added, not a
    // session of an agent store the grant covers, and it waits for a person
    // whatever the folder's mode (`from_trajectory`).
    let mode = if mode == ProjectMode::NotifyOnly && !from_trajectory {
        // The grant arms the folder's own mode; what is in force is then
        // read again, so a contribution override ("Ask") still governs
        // a folder the grant has just armed (#1173).
        arm_by_default(shared, ctx, source, &project_key, &obs.path);
        shared
            .policy
            .lock()
            .expect("policy lock")
            .resolve(&project_key)
    } else {
        mode
    };
    if mode == ProjectMode::Ignore {
        out.report.ignored += 1;
        return;
    }

    // A full queue with no live entry at this path: whatever the load
    // produced, `replace_live_at_path` would refuse it `queue-full` and the
    // work would be discarded. Refuse it here instead, before the read, the
    // parse and the group hash, and raise the same health label the refusal
    // below raises -- the contributor's queue is genuinely full and sessions
    // are going unoffered, which is the same condition either way.
    //
    // Except a session this pass would approve unattended, while the
    // unattended approvals already queued are under the cap themselves. The
    // cap bounds the backlog waiting for a person; a session in an armed
    // folder that clears every hold waits for nobody and leaves the queue on
    // upload, so a queue full of cards for a person must not keep it out.
    // The unattended lane keeps its own bound of the same size, which is
    // what paces an Automatic history backfill oldest first (#1611) rather
    // than approving all of it in one pass. The same `would_arm` the entry
    // is built with decides it, so the exemption can never reach a session
    // the watcher would not approve. The cwd it needs is cached against size
    // and mtime, so asking costs no read.
    let over_cap = !can_land;
    if over_cap {
        let (returned_from_keep, lane_has_room) = {
            let queue = shared.queue.lock().expect("queue lock");
            (
                queue.returned_from_keep_at_path(&obs.path),
                unattended_lane_has_room(&queue, ctx.max_queue_entries),
            )
        };
        let exempt = lane_has_room
            && would_arm(
                shared,
                ctx,
                source,
                &project_key,
                &obs,
                mode,
                from_trajectory,
                returned_from_keep,
            )
            && !ctx.gate.blocks();
        if !exempt {
            let mut health = shared.health.lock().expect("health lock");
            health.fail(health::LABEL_QUEUE_FULL, ctx.now);
            return;
        }
    }

    // Hashing reads the whole group, so it happens only here: for a
    // session the queue has no unchanged offer for and could still
    // hold the result of. Everything already offered at this exact
    // observation, and everything a full queue could not have
    // taken, was skipped above.
    // A failed load used to be a bare `continue`, and that was the whole
    // defect: `source::codex` declines an oversized rollout *by name*,
    // saying in its own comment that the refusal is "named rather than
    // silent", and this line then made it silent. The session never
    // entered the queue, no counter moved, nothing was written down, and no
    // shell could ever tell the contributor why a conversation they
    // finished simply does not exist as far as the tool is concerned.
    //
    // Stable size and unsupported-export-version refusals raise standing
    // health labels. Other load errors increment the error count without
    // pinning a transient IO or parse failure on daemon health. A complete
    // pass clears a refusal label only when it observes no such refusal.
    // Neither path logs file paths or imported content.
    let transcript = match source.load(session_ref) {
        Ok(t) => t,
        Err(err) => {
            out.report.unloadable += 1;
            if let Some(too_large) = err.downcast_ref::<crate::source::SessionTooLarge>() {
                out.report.too_large += 1;
                out.too_large = true;
                tracing::warn!(
                    refusal = too_large.label,
                    declared_bytes = too_large.declared_bytes,
                    budget_bytes = too_large.budget_bytes,
                    "declined a session larger than its source will read"
                );
                let mut health = shared.health.lock().expect("health lock");
                health.fail(health::LABEL_SESSION_TOO_LARGE, ctx.now);
            } else if err
                .downcast_ref::<crate::source::opencode::UnsupportedExportVersion>()
                .is_some()
            {
                out.unsupported_export_version = true;
                shared
                    .health
                    .lock()
                    .expect("health lock")
                    .fail(health::LABEL_OPENCODE_EXPORT_VERSION_UNSUPPORTED, ctx.now);
            } else {
                // No `err` in the field set: an IO error's `Display` is
                // free to carry the path it failed on, and a log line is
                // not a place a path may appear.
                tracing::debug!("a session could not be read this pass");
            }
            return;
        }
    };

    // Collision detection must see every project the daemon knows
    // about -- both configured policy entries and projects already
    // sitting in the queue -- so a collision is visible as soon as
    // either colliding project has a queue entry. The end-of-tick
    // relabel pass below is what makes this symmetric across the
    // whole colliding set, since this per-entry snapshot alone can
    // still miss a project discovered later in the same pass.
    let (known, returned_from_keep) = {
        let policy = shared.policy.lock().expect("policy lock");
        let queue = shared.queue.lock().expect("queue lock");
        (
            known_keys(&policy, queue.all().iter().map(|e| e.project_key.clone())),
            // A live entry here that a contributor returned from a keep: this
            // load supersedes it, and the fresh offer inherits the mark, so
            // a session that grew while kept is still asked about after the
            // undo rather than approved unattended on sight.
            queue.returned_from_keep_at_path(&obs.path),
        )
    };

    // Two independent restrictions on arming, and a fresh entry has to clear
    // both. They arrived from different directions -- the settle window from
    // #515, the staging exclusion from the trajectory-import work -- and each
    // one dropped is a session sent unattended that should not have been, so
    // they are ANDed rather than either replacing the other.

    // A fresh entry from an armed project is queued `Pending` until it has
    // settled, not `Approved` on sight. The next poll promotes it once the
    // window has elapsed (site above), and a session that grows in the
    // meantime supersedes this entry -- free, where the same growth after an
    // upload would cost one of three re-uploads and a duplicate penalty.
    // Through the automatic-contribution gate. `armed` decides the two paths
    // below that approve on the contributor's behalf -- a fresh entry created
    // `Approved`, and an already-queued one re-approved -- so gating it here
    // gates both. It does not cover the skip-load path above, which re-applies
    // a standing opt-in to an unchanged entry without reaching this point and
    // so applies its own holds (`from_trajectory`, the Manual Scrub check,
    // `waits_for_a_person`) and the gate itself. See `automatic_gate`.
    // Defence in depth for an arming from now (K5), whose record reads "on
    // disk at the arming" by path: content that predates the arming but
    // turns up at a new path -- a resumed conversation in a fresh file, a
    // restore, a sync -- is held too, when its first event or its file's
    // birth time is earlier than the arming. Recorded on the arming, so the
    // hold survives into every later pass. Where neither time is known this
    // adds nothing: the path record still applies.
    if mode == ProjectMode::AutoUpload {
        hold_if_older_than_arming(
            shared,
            ctx,
            source,
            &project_key,
            &obs.path,
            transcript.started_at,
        );
    }
    // See `would_arm` for every hold, the Manual Scrub check's included.
    let would_arm = would_arm(
        shared,
        ctx,
        source,
        &project_key,
        &obs,
        mode,
        from_trajectory,
        returned_from_keep,
    );
    // A session with no message from the person has nothing to contribute:
    // it is recorded skipped, never offered, armed, witnessed or sent. See
    // `queue::REASON_NO_USER_MESSAGES`.
    let no_user_messages = super::queue::SessionShape::of(&transcript).user_turns == 0;
    let would_arm = would_arm && !no_user_messages;
    let armed = would_arm && !ctx.gate.blocks();
    // What the gate held back, counted so that enforcing it cannot stop an
    // armed folder without saying so.
    let gate_held = would_arm && ctx.gate.blocks();

    let placement = Placement {
        project_label: disambiguated_label(&project_key, project_path.as_deref(), &known),
        project_key: project_key.clone(),
        project_path,
        cwd,
    };
    let mut entry = new_entry(
        ctx,
        session_ref,
        &obs,
        &transcript,
        placement,
        armed,
        returned_from_keep,
    );
    if no_user_messages {
        entry.state = QueueState::Refused;
        entry.reason_label = Some(super::queue::REASON_NO_USER_MESSAGES.to_string());
    }
    let entry_id = entry.entry_id;

    let mut queue = shared.queue.lock().expect("queue lock");
    // Add the new offer and retire any earlier one for this same
    // session in a single step. Without the retirement, a
    // conversation that gains a delegated transcript accumulates a
    // card per delegation -- `upsert` dedups on hash, and the hash
    // is precisely what moved. Without the atomicity, a `queue-full`
    // between the two would retire the old offer and never land the
    // replacement, leaving the conversation with no live card at
    // all. See `Queue::replace_live_at_path`.
    // An armed session is held to the unattended lane's bound rather than
    // the cap (see `over_cap`). One that was let past the cap for being
    // armed but has since come to wait -- the arming hold above found it
    // older than an arming -- is held to the cap again here.
    // A skipped session takes no place in the queue.
    let cap =
        if no_user_messages || (armed && unattended_lane_has_room(&queue, ctx.max_queue_entries)) {
            usize::MAX
        } else {
            ctx.max_queue_entries
        };
    match queue.replace_live_at_path(entry, cap) {
        Ok(outcome) => {
            if outcome.superseded > 0 {
                out.changed = true;
                out.sessions_changed = true;
            }
            if outcome.inserted {
                out.changed = true;
                out.sessions_changed = true;
                if no_user_messages {
                    // Recorded, not offered: nothing waits on anyone.
                } else if armed {
                    out.report.auto_ready += 1;
                    if ctx.gate.would_refuse() {
                        out.report.gate_would_refuse += 1;
                    }
                } else {
                    out.report.queued += 1;
                    if gate_held {
                        out.hold(&project_key);
                    }
                }
                // A new entry passed the capacity check: there is
                // space in the queue. Not when it landed over the cap.
                if !over_cap {
                    let mut health = shared.health.lock().expect("health lock");
                    health.resolve(health::LABEL_QUEUE_FULL);
                }
            } else {
                // Dedup path: re-observing an already-queued session.
                // The insert deliberately never rewrites an existing
                // entry, which used to mean a standing opt-in simply
                // stopped applying to an entry that had been put
                // back to `Pending` since it was created -- by
                // `supersede`, or by the consent-scope guard. The
                // entry sat `Pending` until it aged out, in a
                // project the contributor had explicitly armed.
                // Re-apply the standing decision here, which is the
                // one place that knows both the entry and the mode
                // in force.
                //
                // `Queue::approve` only moves `Pending`, so this can
                // never resurrect a dismissed-and-refused, expired,
                // or already-uploaded entry.
                // `ctx.approval_inputs` is passed through as `Option`,
                // not flattened to `""`: the insert path above
                // records `None` for "the config could not be read",
                // and this path recording `Some("")` for the same
                // condition made two spellings of "unknown". Both
                // fail closed, but the uploader should only have one
                // shape to recognize. `None` for `approved_at`,
                // matching the fresh-entry path above: a standing
                // opt-in is not held.
                if armed
                    && queue.approve_unattended(
                        entry_id,
                        &ctx.consent_scopes,
                        ctx.approval_inputs.as_deref(),
                    )
                {
                    out.changed = true;
                    out.report.auto_ready += 1;
                    if ctx.gate.would_refuse() {
                        out.report.gate_would_refuse += 1;
                    }
                } else if gate_held
                    && queue
                        .get(entry_id)
                        .is_some_and(|e| e.state == QueueState::Pending && !e.held_for_review())
                {
                    // Held for a person, it waits on them, not on the gate.
                    out.hold(&project_key);
                }
                // This path returns Ok without checking capacity, so
                // it does not prove space is available. Do not
                // retract queue-full.
            }
        }
        Err(_) => {
            let mut health = shared.health.lock().expect("health lock");
            health.fail(health::LABEL_QUEUE_FULL, ctx.now);
        }
    }
}

/// Whether fewer than `max_queue_entries` unattended approvals wait in the
/// queue: the bound on sessions let past a full queue for being armed. See
/// `visit_session`'s `over_cap`.
fn unattended_lane_has_room(queue: &super::queue::Queue, max_queue_entries: usize) -> bool {
    queue
        .all()
        .iter()
        .filter(|e| e.state == QueueState::Approved && e.approved_unattended)
        .count()
        < max_queue_entries
}

/// Whether a freshly loaded session in `mode` would be approved unattended,
/// before the automatic-contribution gate: the folder is armed, consent is
/// chosen, the Scrub check is Automatic, the session is not a trajectory
/// export or returned from a keep, it has settled, and no grant or arming
/// holds it for a person. Asked twice per session, by the capacity check and
/// by the entry built from the load, so the two cannot disagree.
#[allow(clippy::too_many_arguments)]
fn would_arm(
    shared: &DaemonShared,
    ctx: &PassContext,
    source: &dyn TraceSource,
    project_key: &str,
    obs: &Observation,
    mode: ProjectMode,
    from_trajectory: bool,
    returned_from_keep: bool,
) -> bool {
    // The Manual Scrub check arms nothing either (K4 of #1118): the session
    // is queued `Pending` for a person, like any in an Ask folder.
    mode == ProjectMode::AutoUpload
        && ctx.consent_chosen
        && !ctx.scrub_check_manual
        && !from_trajectory
        && !returned_from_keep
        && armed_settle_elapsed(obs.modified_at, ctx.now)
        && !waits_for_a_person(shared, ctx, source, project_key, &obs.path)
}

/// Where a session was filed: its project and how the queue shows it.
struct Placement {
    project_key: String,
    project_path: Option<String>,
    cwd: Option<String>,
    project_label: String,
}

/// The queue entry for a session just loaded: `Approved` unattended when
/// `armed`, else `Pending`. The single construction both offers use -- the
/// watcher's pass and the first-run picker's `offer_for_a_person` -- so an
/// entry a person chose carries every field one the watcher found does.
fn new_entry(
    ctx: &PassContext,
    session_ref: &SessionRef,
    obs: &Observation,
    transcript: &crate::source::SessionTranscript,
    placement: Placement,
    armed: bool,
    returned_from_keep: bool,
) -> QueueEntry {
    // Two questions off one transcript load. The mark is answered for every
    // contributor; the eligibility verdict is a derivation from it that stays
    // silent unless the signup flag applies. Both are free here and nowhere
    // else -- see `QueueEntry::attestation`.
    let attestation = super::attestation_mark::evaluate(
        &transcript.routing,
        transcript.attested_call.as_deref(),
        transcript.attested_refusal,
    );
    let eligibility = super::contribution_eligibility::evaluate(
        ctx.admission_evidence,
        &transcript.routing,
        transcript.attested_call.as_deref(),
        transcript.attested_refusal,
    );

    QueueEntry {
        entry_id: entry_id_for(&transcript.session_hash),
        // Follows `armed`, because the `state` below is `Approved` on the
        // same condition: a settled session in an armed project is approved
        // here on first sight, without ever being `Pending`. That is the
        // backlog case retraction exists for, so recording it as the
        // contributor's own would make `retract_unattended_for_project` skip
        // exactly the entries it is meant to reach.
        approved_unattended: armed,
        // Marked by the approval, not the offer: see `QueueEntry::person_included`.
        person_included: false,
        session_hash: transcript.session_hash.clone(),
        source: session_ref.source.to_string(),
        declared_source: session_ref.declared_source.clone(),
        project_key: placement.project_key,
        // The unfolded spelling of the same directory, for rendering only.
        project_path: placement.project_path,
        // The raw recorded cwd, which `project_key_for` normalized away.
        session_cwd: placement.cwd,
        project_label: placement.project_label,
        path: obs.path.clone(),
        size_bytes: obs.size_bytes,
        discovered_at: ctx.now,
        review_started_at: None,
        state: if armed {
            // Opted in, so it needs no decision; the uploader picks it
            // up on its next pass.
            QueueState::Approved
        } else {
            QueueState::Pending
        },
        reason_label: returned_from_keep
            .then(|| super::queue::REASON_RETURNED_FROM_KEEP.to_string()),
        review_windows_needed: None,
        review_windows_allowed: None,
        refused_on_version: None,
        attempts: 0,
        retry_after: None,
        transient_redaction_failures: 0,
        transient_upload_failures: 0,
        transient_upload_run_started_at: None,
        submission_id: None,
        approved_scopes: armed.then(|| ctx.consent_scopes.clone()),
        // A fresh entry has no answer to give yet, armed or not: it is
        // either newly discovered (`Pending`) or auto-approved without
        // a contributor ever seeing it, so there is no verdict to
        // record.
        approved_verdict: None,
        approved_correction: None,
        // `None` when the config could not be read, which the
        // uploader treats as "unknown, re-ask": fail-closed.
        approved_inputs: armed.then(|| ctx.approval_inputs.clone()).flatten(),
        // An armed project's sessions are never previewed, so there
        // is no shown artifact to pin to. The input fingerprint is
        // the guard that applies to them.
        previewed_envelope_digest: None,
        // Same reason as `previewed_envelope_digest` immediately above:
        // nothing was previewed, so there is no measured size to report.
        would_send_bytes: None,
        // No post-approval hold on a standing opt-in: it is a
        // decision taken in advance, separately audited, with no
        // click to take back and no client counting down for it.
        // See `Queue::approve`.
        approved_at: None,
        subagent_count: transcript.subagent_count,
        subagents_dropped: transcript.subagents_dropped,
        shape: Some(super::queue::SessionShape::of(transcript)),
        // Nudge value addendum, 4.4: the local-estimate features, from the
        // same transcript at the same moment -- no extra read, lock or
        // network. Local-only, like `shape`.
        estimate_features: Some(super::queue::estimate_features_of(transcript)),
        // K9: built from the same raw transcript, at the same moment, for
        // the same reason -- see `queue::title_of`.
        title: super::queue::title_of(transcript),
        // The observation this entry is made of, so the next poll
        // can recognize it without reading the group again. See
        // `QueueEntry::observed_modified_at`.
        observed_modified_at: Some(obs.modified_at),
        // The same instant, kept for a different question: how long the
        // session has been idle. Unlike the match key above it survives a
        // re-offer. Local-only. See `QueueEntry::last_modified_at`.
        last_modified_at: Some(obs.modified_at),
        // Free here and nowhere else. The load above already joined this
        // session's ledger hops and, where a body store is configured,
        // already ran the full attested check; recording what they said
        // costs two labels. A list that asked the question instead would
        // pay for a re-read and re-hash of every captured body in the
        // queue, every time anything called it.
        eligibility: eligibility.map(|v| v.state.to_string()),
        eligibility_reason: eligibility.and_then(|v| v.reason).map(str::to_string),
        attestation: Some(attestation.state.to_string()),
        attestation_reason: attestation.reason.map(str::to_string),
        attested_inference: None,
        kept_from_reason: None,
        // Not yet scrubbed: nothing has previewed this offer. Never zero,
        // which would read as "nothing matched". See `second_look::Scrub`.
        scrub: None,
    }
}

/// How many waiting entries without local-estimate features one full pass
/// re-reads to give them some.
///
/// OWNER DECISION E13: 4 per pass, never while a preview builds.
pub const ESTIMATE_BACKFILL_PER_PASS: usize = 4;

/// Give waiting entries minted before `estimate_features` existed their
/// features (nudge value addendum, 4.4; OWNER DECISION E13).
///
/// At most [`ESTIMATE_BACKFILL_PER_PASS`] per full pass, oldest first, and
/// none while a preview builds or waits to: a preview is a person waiting,
/// and this is not. Each is re-read through the adapter this pass's own
/// discovery found it under, the load a re-offer makes, and its features
/// are recorded only while its content is still the bytes it was minted
/// for (`Queue::backfill_estimate_features`). One the pass cannot read, or
/// whose bytes moved, is remembered in memory and not tried again by this
/// daemon. Nothing is logged.
fn backfill_estimate_features(
    shared: &DaemonShared,
    discovered: &[(&dyn TraceSource, Vec<SessionRef>)],
    out: &mut PassOutcome,
) {
    if shared.preview_building() {
        return;
    }
    let candidates: Vec<(uuid::Uuid, PathBuf, String)> = {
        let queue = shared.queue.lock().expect("queue lock");
        let tried = shared.backfill_tried.lock().expect("backfill lock");
        let mut waiting: Vec<&QueueEntry> = queue
            .pending()
            .into_iter()
            .filter(|e| {
                e.estimate_features.is_none()
                    && e.submission_id.is_none()
                    && !tried.contains(&e.entry_id)
            })
            .collect();
        waiting.sort_by_key(|e| (e.discovered_at, e.entry_id));
        waiting
            .into_iter()
            .take(ESTIMATE_BACKFILL_PER_PASS)
            .map(|e| (e.entry_id, e.path.clone(), e.session_hash.clone()))
            .collect()
    };
    for (entry_id, path, session_hash) in candidates {
        // A preview asked for while this pass was loading goes first.
        if shared.preview_building() {
            return;
        }
        let features = discovered
            .iter()
            .find_map(|(source, refs)| refs.iter().find(|r| r.path == path).map(|r| (*source, r)))
            .and_then(|(source, session_ref)| source.load(session_ref).ok())
            .filter(|transcript| transcript.session_hash == session_hash)
            .map(|transcript| super::queue::estimate_features_of(&transcript));
        let recorded = features.is_some_and(|features| {
            shared
                .queue
                .lock()
                .expect("queue lock")
                .backfill_estimate_features(entry_id, &session_hash, features)
        });
        if recorded {
            out.changed = true;
        } else {
            shared
                .backfill_tried
                .lock()
                .expect("backfill lock")
                .insert(entry_id);
        }
    }
}

/// Say what the gate refused, or would have refused.
///
/// Only when it mattered, so a daemon with nothing armed logs nothing. What
/// the gate holds is a level, so it is logged when a full pass finds it
/// changed -- the count or the unmet reasons -- rather than on every poll:
/// one session held for a day would otherwise log the same line every poll
/// interval, and a count-only comparison would leave the last line showing
/// stale reasons. The reasons are labels, never paths or content.
fn report_gate(
    shared: &DaemonShared,
    gate: &super::automatic_gate::GateVerdict,
    report: &TickReport,
) -> Option<HeldLog> {
    let reasons: Vec<&'static str> = gate.unmet.iter().map(|u| u.reason).collect();
    let mut logged = None;
    if let Some(held) = report.gate_blocked {
        // What the last "held" line said: the count and the reasons, so a
        // change of reasons at the same count is logged too. Nothing held has
        // no reasons worth comparing.
        let now = (
            held,
            if held > 0 {
                reasons.clone()
            } else {
                Vec::new()
            },
        );
        let before = std::mem::replace(
            &mut *shared
                .gate_held_logged
                .lock()
                .unwrap_or_else(|e| e.into_inner()),
            now.clone(),
        );
        if now != before && held > 0 {
            tracing::info!(
                held,
                unmet = ?reasons,
                "the automatic-contribution gate is holding sessions in armed folders for the contributor"
            );
            logged = Some(HeldLog::Holding);
        } else if now != before {
            tracing::info!("the automatic-contribution gate is no longer holding any sessions");
            logged = Some(HeldLog::Released);
        }
    }
    if report.gate_would_refuse > 0 {
        tracing::info!(
            approvals = report.gate_would_refuse,
            unmet = ?reasons,
            "approved on the contributor's behalf; the automatic-contribution gate would have refused these"
        );
    }
    logged
}

/// Which "held" line `report_gate` wrote, if any. Returned so the log-on-change
/// rule can be tested without capturing log output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HeldLog {
    Holding,
    Released,
}

/// Everything a pass owes once it has visited its sessions: the relabel pass,
/// the queue save and envelope sweep, the change publish, and the state save.
///
/// The single implementation of the epilogue, and it runs once per pass, not
/// once per session -- `queue.save` and `state.save` each rewrite a whole
/// file, and the publish is a wake-up for every subscribed shell.
fn finish_pass(
    shared: &DaemonShared,
    out: PassOutcome,
    exhaustive: bool,
    now: DateTime<Utc>,
) -> Result<TickReport> {
    let PassOutcome {
        mut report,
        mut changed,
        sessions_changed,
        too_large,
        unsupported_export_version,
        gate_blocked,
        gate_blocked_by_project: _,
    } = out;
    report.gate_blocked = exhaustive.then_some(gate_blocked);

    // Retract the unreadable-session flag only from a pass that asked every
    // source what it has and found nothing it could not read. A scoped pass
    // visits the handful of sessions some paths resolved to, so it is
    // entitled to *raise* the flag -- it saw one -- and never to clear it:
    // one readable session says nothing about the rest of the corpus, and a
    // status indicator that blinks off every time an unrelated file is
    // written is not one anybody will trust. A condition that cannot
    // retract itself masks every lower-precedence one forever, which is why
    // this is here at all.
    if exhaustive && !too_large {
        let mut health = shared.health.lock().expect("health lock");
        health.resolve(health::LABEL_SESSION_TOO_LARGE);
    }

    if exhaustive && !unsupported_export_version {
        shared
            .health
            .lock()
            .expect("health lock")
            .resolve(health::LABEL_OPENCODE_EXPORT_VERSION_UNSUPPORTED);
    }

    // Relabel pass: `Queue::upsert` never rewrites an existing entry, so a
    // project that was unique when its entry was first queued would
    // otherwise keep a bare label forever even after a colliding project
    // later gets its own entry (or is configured in policy). Recomputing
    // every entry's label against the final known-key set for this tick
    // means a collision is always visible on *every* member of the
    // colliding set, not just whichever was processed second.
    if relabel_queue(shared) {
        changed = true;
    }

    // Release stored preview envelopes nobody is waiting on: pending
    // previews the contributor never acted on, and, if the store is over
    // its ceiling, the oldest pending previews until it is not. This runs
    // whether or not the tick found anything, because a queue that has
    // stopped changing is exactly the state in which stale previews
    // accumulate -- every entry pending, nothing resolving, the files kept
    // forever. Releasing a pin is a change the sweep below acts on, so it
    // sets `changed`.
    {
        let mut queue = shared.queue.lock().expect("queue lock");
        if !crate::daemon::approved_envelope::release_stale_pins(&shared.store, &mut queue)
            .is_empty()
        {
            changed = true;
        }
    }

    if changed {
        {
            let queue = shared.queue.lock().expect("queue lock");
            queue.save(&shared.store)?;
            // An expired or superseded entry keeps no redacted trace
            // content on disk. Best-effort: a file that will not delete
            // must not fail a poll.
            let _ =
                crate::daemon::approved_envelope::sweep(&shared.store, &queue.pinned_entry_ids());
        }
        shared.publish(EVENT_QUEUE_CHANGED, serde_json::json!({}));
    }
    if sessions_changed {
        // Only a note: the scan itself waits out its own debounce and runs
        // from the supervisor, never from a watcher pass.
        super::settlement_estimate::note_sessions_changed(shared, now);
    }
    {
        let mut state = shared.state.lock().expect("state lock");
        state.save(&shared.store)?;
    }
    Ok(report)
}

/// End-of-tick pass: recompute every queue entry's `project_label` against
/// the tick's final known-key set and rewrite any that changed.
///
/// `Queue::upsert` deliberately never touches an existing entry, so without
/// this pass an entry queued while its basename was still unique would keep
/// a bare label forever, even after a colliding project shows up in a later
/// tick. The actual relabeling logic lives in `ipc::relabel_queue_entries`,
/// which `set_project_mode` also calls (immediately after a policy edit,
/// rather than waiting for the next poll) -- this wrapper only owns taking
/// the locks tick() needs anyway.
fn relabel_queue(shared: &DaemonShared) -> bool {
    let policy = shared.policy.lock().expect("policy lock");
    let mut queue = shared.queue.lock().expect("queue lock");
    super::ipc::relabel_queue_entries(&policy, &mut queue)
}

/// Drop cached cwds for sessions no full pass can find any more, so the
/// per-project `session_count` counts sessions still on this machine rather
/// than every session ever observed.
fn prune_cwd_cache(shared: &DaemonShared, discovered: &[(&dyn TraceSource, Vec<SessionRef>)]) {
    let present: std::collections::HashSet<String> = discovered
        .iter()
        .flat_map(|(_, refs)| refs.iter())
        .map(|r| r.path.to_string_lossy().to_string())
        .collect();
    let mut state = shared.state.lock().expect("state lock");
    state.cwd_cache.retain(|path, _| present.contains(path));
}

/// The session's working directory, from cache when the file has not changed.
fn resolve_cwd(
    shared: &DaemonShared,
    source: &dyn TraceSource,
    session_ref: &SessionRef,
    obs: &Observation,
) -> Option<String> {
    let key = obs.path.to_string_lossy().to_string();
    {
        let state = shared.state.lock().expect("state lock");
        if let Some(hit) = state.cwd_cache.get(&key) {
            if hit.size_bytes == obs.size_bytes && hit.modified_at == obs.modified_at {
                return hit.cwd.clone();
            }
        }
    }
    // Discovery may already know it; otherwise this reads the file.
    let cwd = session_ref
        .cwd
        .clone()
        .or_else(|| source.load(session_ref).ok().and_then(|t| t.cwd));
    // Resolved before the lock: it canonicalizes the path on disk.
    let project_key = project_for(cwd.as_deref()).0;
    // K11: which tool this session reads as -- `SessionRef::displayed_source`,
    // the declared source over the adapter that stores it, the rule
    // `commands::session_row` applies too. So an imported Antigravity
    // conversation is counted as "antigravity" here, not as the
    // `trajectory` adapter that happens to read it. For a staged import that
    // name is self-declared; see the method's doc.
    let tool = session_ref.displayed_source().to_string();
    // The adapter that actually read this session (K16, #1227 review),
    // never the self-declared `declared_source` a staged import can spoof.
    // `readable_sessions` gates mission matching on this, not on `tool`.
    let adapter = session_ref.source.to_string();
    let mut state = shared.state.lock().expect("state lock");
    state.cwd_cache.insert(
        key,
        CwdCacheEntry {
            size_bytes: obs.size_bytes,
            modified_at: obs.modified_at,
            cwd: cwd.clone(),
            project_key: Some(project_key),
            tool: Some(tool),
            adapter: Some(adapter),
        },
    );
    cwd
}

#[cfg(test)]
mod tests {
    use super::super::policy::project_key_for;
    use super::*;
    use crate::config::ConfigStore;
    use crate::daemon::policy::ProjectMode;
    use crate::daemon::test_paths::{abs, abs_json, json_escaped};
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A Claude session's sub-agent transcripts, workflow ones included,
    /// become the job's spawned candidates under the session's own origin
    /// (its folder and Never rule), and mark it as having delegated. The
    /// `SessionRef` the offers and uploads use is not changed.
    #[test]
    fn a_claude_sessions_sub_agents_join_the_counter_job_beside_it() {
        let session = "44444444-4444-4444-8444-444444444444";
        let dir = tempfile::tempdir().unwrap();
        let line = format!("{{\"type\":\"user\",\"sessionId\":\"{session}\"}}\n");
        let parent = dir.path().join(format!("{session}.jsonl"));
        std::fs::write(&parent, &line).unwrap();
        let workflow = dir.path().join(session).join("subagents/workflows/run-1");
        std::fs::create_dir_all(&workflow).unwrap();
        std::fs::write(workflow.join("agent-w.jsonl"), &line).unwrap();
        std::fs::write(workflow.join("journal.jsonl"), "{}\n").unwrap();
        let session_ref = SessionRef {
            source: crate::source::SOURCE_CLAUDE_CODE,
            declared_source: None,
            path: parent.clone(),
            project: None,
            cwd: None,
            started_at: None,
            size_bytes: line.len() as u64,
            group_modified_at: Some(Utc::now()),
            group_member_count: 0,
        };
        let mut job = CounterCandidates::default();
        job.add(
            3,
            std::slice::from_ref(&session_ref),
            super::super::insights_week::CandidateRole::Watched,
            false,
            Utc::now(),
        );
        assert_eq!(job.candidates.len(), 1);
        assert_eq!(job.candidates[0].group_member_count, 1);
        assert_eq!(job.spawned.len(), 1, "the journal is not a transcript");
        let spawned = &job.spawned[0];
        assert_eq!(spawned.parent, 0);
        assert_eq!(
            spawned.kind,
            super::super::insights_week::SpawnedBy::Workflow
        );
        assert_eq!(spawned.candidate.origin, job.candidates[0].origin);
        assert_eq!(job.origins.len(), 1, "no origin of its own");
        assert_eq!(job.origins[0].session_ref.group_member_count, 0);

        // A Codex session lists none.
        let mut job = CounterCandidates::default();
        let codex = SessionRef {
            source: crate::source::SOURCE_CODEX,
            ..session_ref
        };
        job.add(
            0,
            &[codex],
            super::super::insights_week::CandidateRole::Watched,
            false,
            Utc::now(),
        );
        assert!(job.spawned.is_empty());
    }

    #[test]
    fn session_observation_accepts_virtual_paths_and_preserves_file_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let modified = Utc::now();
        let mut session = SessionRef {
            source: crate::source::SOURCE_OPENCODE,
            declared_source: None,
            path: dir.path().join("opencode.db/session-one"),
            project: None,
            cwd: None,
            started_at: None,
            size_bytes: 100,
            group_modified_at: Some(modified),
            group_member_count: 0,
        };
        assert_eq!(session_modified_at(&session), Some(modified));
        session.group_modified_at = None;
        assert_eq!(session_modified_at(&session), None);
        session.path = dir.path().join("export.json");
        std::fs::write(&session.path, b"{}").unwrap();
        let filesystem_modified = DateTime::<Utc>::from(
            std::fs::metadata(&session.path)
                .unwrap()
                .modified()
                .unwrap(),
        );
        assert_eq!(session_modified_at(&session), Some(filesystem_modified));
        session.group_modified_at = Some(modified);
        assert_eq!(session_modified_at(&session), Some(modified));
    }

    /// A real source with a counter around its `load`.
    ///
    /// "The poll did not re-read anything" is a claim about how many times
    /// `TraceSource::load` ran, and nothing observable from the queue can
    /// prove it -- a pass that loads every session and then discards the
    /// result leaves a queue identical to one that loaded nothing. Wrapping
    /// the genuine adapter rather than faking one keeps discovery, grouping
    /// and hashing exactly as they are in production.
    struct CountingSource {
        inner: Box<dyn TraceSource>,
        loads: Arc<AtomicUsize>,
        /// The other half of the claim, for the scoped path: "this pass did
        /// not walk the corpus" is a claim about `discover`, and a scoped
        /// pass that quietly walked would be indistinguishable from one that
        /// did not by anything the queue shows.
        discovers: Arc<AtomicUsize>,
    }

    impl TraceSource for CountingSource {
        fn name(&self) -> &'static str {
            self.inner.name()
        }
        fn discover(&self) -> Result<Vec<SessionRef>> {
            self.discovers.fetch_add(1, Ordering::SeqCst);
            self.inner.discover()
        }
        fn load(&self, r: &SessionRef) -> Result<crate::source::SessionTranscript> {
            self.loads.fetch_add(1, Ordering::SeqCst);
            self.inner.load(r)
        }
    }

    use crate::daemon::test_support::at;

    /// A daemon whose session roots are a tempdir, so a test never reads the
    /// developer's real transcripts.
    struct WatcherFixture {
        _dir: tempfile::TempDir,
        shared: Arc<DaemonShared>,
        claude_root: PathBuf,
    }

    impl WatcherFixture {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let store = ConfigStore::open(dir.path().join("state")).unwrap();
            let claude_root = dir.path().join("projects");
            let codex_root = dir.path().join("codex-sessions");
            std::fs::create_dir_all(&claude_root).unwrap();
            std::fs::create_dir_all(&codex_root).unwrap();
            let shared = Arc::new(DaemonShared::load(store).unwrap());
            {
                let mut s = shared.settings.lock().unwrap();
                s.claude_source = Some(crate::daemon::settings::SourceDeclaration::Watch {
                    path: claude_root.clone(),
                });
                s.codex_source =
                    Some(crate::daemon::settings::SourceDeclaration::Watch { path: codex_root });
            }
            Self {
                _dir: dir,
                shared,
                claude_root,
            }
        }

        /// Write a session and backdate it so it reads as quiescent.
        fn write_session(&self, project: &str, name: &str, extra_events: usize) -> PathBuf {
            self.write_session_started(project, name, extra_events, "2026-08-08T10:00:00Z")
        }

        /// A session whose file and first event both postdate the arming.
        /// Linux may use the last coarse clock tick for a file's birth time.
        /// Probe the fixture's filesystem instead of racing that tick or
        /// relaxing the production check for sessions already on disk.
        async fn write_fresh_session(&self, project: &str, name: &str) -> PathBuf {
            use std::time::{Duration, Instant, SystemTime};
            let after = SystemTime::now();
            let deadline = Instant::now() + Duration::from_secs(3);
            loop {
                let probe = tempfile::tempfile_in(&self.claude_root).unwrap();
                let Ok(born) = probe.metadata().unwrap().created() else {
                    // The watcher uses the event alone on these filesystems.
                    break;
                };
                if born >= after {
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "filesystem birth time never advanced"
                );
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
            self.write_session_started(project, name, 0, &Utc::now().to_rfc3339())
        }

        /// `write_session`, with its events stamped `timestamp`: a session
        /// that began after an arming from now has to say so, or the
        /// first-event check holds it as older content.
        fn write_session_started(
            &self,
            project: &str,
            name: &str,
            extra_events: usize,
            timestamp: &str,
        ) -> PathBuf {
            let project_dir = self
                .claude_root
                .join(format!("-Users-testuser-code-{project}"));
            std::fs::create_dir_all(&project_dir).unwrap();
            let path = project_dir.join(format!("{name}.jsonl"));
            let cwd = abs_json(&format!("Users/testuser/code/{project}"));
            let mut body = format!(
                "{{\"type\":\"user\",\"message\":{{\"role\":\"user\",\"content\":\"hello\"}},\
                 \"cwd\":\"{cwd}\",\
                 \"timestamp\":\"{timestamp}\",\"version\":\"2.0.1\",\
                 \"sessionId\":\"{name}\",\"uuid\":\"a1\"}}\n"
            );
            for i in 0..extra_events {
                body.push_str(&format!(
                    "{{\"type\":\"user\",\"message\":{{\"role\":\"user\",\"content\":\"more {i}\"}},\
                     \"cwd\":\"{cwd}\",\
                     \"timestamp\":\"{timestamp}\",\"version\":\"2.0.1\",\
                     \"sessionId\":\"{name}\",\"uuid\":\"b{i}\"}}\n"
                ));
            }
            std::fs::write(&path, body).unwrap();
            path
        }

        /// Like `write_session`, but the session's cwd is an explicit full
        /// path rather than derived from `project`. Used to simulate two
        /// distinct projects that happen to share a basename (e.g. two
        /// checkouts both named `api`), which `write_session` alone cannot
        /// produce since it always uses the same parent directory.
        fn write_session_with_cwd(&self, dir_name: &str, cwd: &str, name: &str) -> PathBuf {
            // Escaped here rather than at each call site, so callers pass a
            // real path and not a JSON fragment.
            let cwd = json_escaped(cwd);
            let project_dir = self.claude_root.join(dir_name);
            std::fs::create_dir_all(&project_dir).unwrap();
            let path = project_dir.join(format!("{name}.jsonl"));
            let body = format!(
                "{{\"type\":\"user\",\"message\":{{\"role\":\"user\",\"content\":\"hello\"}},\
                 \"cwd\":\"{cwd}\",\
                 \"timestamp\":\"2026-08-08T10:00:00Z\",\"version\":\"2.0.1\",\
                 \"sessionId\":\"{name}\",\"uuid\":\"a1\"}}\n"
            );
            std::fs::write(&path, body).unwrap();
            path
        }

        /// Write a delegated transcript under `<session>/subagents/`,
        /// stamped with the parent's `sessionId` so it verifies as a member.
        fn write_subagent(&self, project: &str, session: &str, agent: &str) -> PathBuf {
            let subagents = self
                .claude_root
                .join(format!("-Users-testuser-code-{project}"))
                .join(session)
                .join("subagents");
            std::fs::create_dir_all(&subagents).unwrap();
            let path = subagents.join(format!("{agent}.jsonl"));
            let cwd = abs_json(&format!("Users/testuser/code/{project}"));
            std::fs::write(
                &path,
                format!(
                    "{{\"type\":\"user\",\"message\":{{\"role\":\"user\",\"content\":\"delegated\"}},\
                     \"cwd\":\"{cwd}\",\
                     \"timestamp\":\"2026-08-08T10:00:00Z\",\"version\":\"2.0.1\",\
                     \"sessionId\":\"{session}\",\"uuid\":\"s1\"}}\n"
                ),
            )
            .unwrap();
            path
        }

        /// Shrink the queue cap, so a test can reach "the queue is full"
        /// with two sessions instead of five hundred.
        fn set_max_queue_entries(&self, max: usize) {
            self.shared.settings.lock().unwrap().max_queue_entries = max;
        }

        /// Set a mode for the project a `write_session` fixture records.
        ///
        /// Goes through `project_key_for` rather than using the recorded
        /// cwd verbatim, because that is what the watcher does: the key is
        /// the NORMALIZED directory, and a helper that set policy under the
        /// raw spelling would be setting it for a project nothing ever
        /// resolves to.
        fn set_mode(&self, project: &str, mode: ProjectMode) {
            self.set_mode_for_key(&abs(&format!("Users/testuser/code/{project}")), mode);
        }

        /// Like `set_mode`, but for an explicit recorded cwd rather than
        /// one derived from `/Users/testuser/code/{project}` -- needed for
        /// projects written via `write_session_with_cwd`.
        fn set_mode_for_key(&self, key: &str, mode: ProjectMode) {
            self.shared
                .policy
                .lock()
                .unwrap()
                .set_mode(
                    &project_key_for(Some(key)),
                    mode,
                    at("2026-08-08T12:00:00Z"),
                )
                .unwrap();
        }

        /// Like `set_mode`, but through the real IPC arm rather than
        /// setting the policy directly. `set_mode` above only exercises the
        /// policy layer -- the queue purge on `Ignore` lives in
        /// `ipc::handle_request`'s `set_project_mode` arm, so a test that
        /// wants to prove the purge happens has to go in this door.
        fn set_mode_via_ipc(&self, project: &str, mode: ProjectMode) {
            let req = super::super::ipc::Request {
                id: 1,
                method: "set_project_mode".to_string(),
                params: serde_json::json!({
                    "project_key": project_key_for(Some(&abs(&format!("Users/testuser/code/{project}")))),
                    "mode": mode,
                }),
            };
            let resp = super::super::ipc::handle_request(&self.shared, &req);
            assert!(resp.error.is_none(), "{:?}", resp.error);
        }

        /// Turn the signup flag on, which is what makes a queue entry
        /// carry an eligibility at all.
        fn admitted_on_evidence(&self) {
            let cfg: crate::config::ContributorConfig = serde_json::from_value(serde_json::json!({
                "schema_version": crate::config::CONTRIBUTOR_CONFIG_SCHEMA_VERSION,
                "issuer_url": "https://issuer.example",
                "ingest_url": "https://ingest.example",
                "audience": "upload",
                "tenant_id": format!("near-{}", "ab".repeat(32)),
                "instance_id": "",
                "user_subject": "device",
                "device_key_id": "device",
                "consent_scopes": ["debugging_evaluation"],
                "witness": {
                    "url": "https://witness.example",
                    "signing_address": format!("0x{}", "ab".repeat(20)),
                    "expected_measurements": [format!("mrtd={}", "ab".repeat(48))],
                    "admission_evidence": true,
                },
            }))
            .unwrap();
            self.shared.store.save_config(&cfg).unwrap();
        }

        fn queue_len(&self) -> usize {
            self.shared.queue.lock().unwrap().all().len()
        }

        fn states(&self) -> Vec<QueueState> {
            self.shared
                .queue
                .lock()
                .unwrap()
                .all()
                .iter()
                .map(|e| e.state)
                .collect()
        }

        /// Two ticks: the first records a size, the second can confirm it is
        /// stable. Eligibility deliberately never fires on a first sighting.
        async fn settle(&self, now: DateTime<Utc>) -> TickReport {
            tick(&self.shared, now).await.unwrap();
            tick(&self.shared, now).await.unwrap()
        }

        /// One pass -- the same `tick_over` `tick` runs -- over sources that
        /// count their `load` calls.
        fn tick_counted(&self, now: DateTime<Utc>, loads: &Arc<AtomicUsize>) -> TickReport {
            let (max_queue_entries, source_roots) = {
                let s = self.shared.settings.lock().unwrap();
                (s.max_queue_entries, s.source_roots(&self.shared.store))
            };
            let sources = all_sources(&source_roots)
                .into_iter()
                .map(|inner| {
                    Box::new(CountingSource {
                        inner,
                        loads: loads.clone(),
                        discovers: Arc::new(AtomicUsize::new(0)),
                    }) as Box<dyn TraceSource>
                })
                .collect();
            tick_over(&self.shared, now, sources, &source_roots, max_queue_entries).unwrap()
        }

        /// One *scoped* pass -- the same `tick_over_paths` `tick_paths` runs
        /// -- over sources that count both their `load` and their `discover`
        /// calls.
        ///
        /// The path-to-session lookup stands in for what the source layer
        /// still owes this path (`TraceSource::session_at`). It is answered
        /// from a second, uncounted set of adapters, so the counters the
        /// tests assert on only ever see what the pass itself did.
        fn tick_paths_counted(
            &self,
            now: DateTime<Utc>,
            loads: &Arc<AtomicUsize>,
            discovers: &Arc<AtomicUsize>,
            paths: &[PathBuf],
        ) -> TickReport {
            let (max_queue_entries, source_roots) = {
                let s = self.shared.settings.lock().unwrap();
                (s.max_queue_entries, s.source_roots(&self.shared.store))
            };
            let sources = all_sources(&source_roots)
                .into_iter()
                .map(|inner| {
                    Box::new(CountingSource {
                        inner,
                        loads: loads.clone(),
                        discovers: discovers.clone(),
                    }) as Box<dyn TraceSource>
                })
                .collect();
            let known: Vec<(&'static str, SessionRef)> = all_sources(&source_roots)
                .iter()
                .flat_map(|s| {
                    let name = s.name();
                    s.discover()
                        .unwrap_or_default()
                        .into_iter()
                        .map(move |r| (name, r))
                        .collect::<Vec<_>>()
                })
                .collect();
            let session_at = |source: &dyn TraceSource, path: &Path| {
                known
                    .iter()
                    .find(|(name, r)| *name == source.name() && r.path == path)
                    .map(|(_, r)| r.clone())
            };
            tick_over_paths(
                &self.shared,
                now,
                sources,
                source_roots.source_identities(),
                max_queue_entries,
                paths,
                &session_at,
            )
            .unwrap()
        }

        /// `settle`, scoped: two scoped passes, since eligibility never fires
        /// on a first sighting no matter which path made the observation.
        fn settle_paths(
            &self,
            now: DateTime<Utc>,
            loads: &Arc<AtomicUsize>,
            discovers: &Arc<AtomicUsize>,
            paths: &[PathBuf],
        ) -> TickReport {
            self.tick_paths_counted(now, loads, discovers, paths);
            self.tick_paths_counted(now, loads, discovers, paths)
        }

        /// The queue-changed events a pass published, drained.
        fn drain_changed(
            rx: &mut tokio::sync::broadcast::Receiver<crate::daemon::ipc::Event>,
        ) -> usize {
            let mut n = 0;
            while let Ok(ev) = rx.try_recv() {
                if ev.event == EVENT_QUEUE_CHANGED {
                    n += 1;
                }
            }
            n
        }

        /// `settle`, counted.
        fn settle_counted(&self, now: DateTime<Utc>, loads: &Arc<AtomicUsize>) -> TickReport {
            self.tick_counted(now, loads);
            self.tick_counted(now, loads)
        }

        /// Append to an existing session file, i.e. the conversation
        /// continued after it was offered.
        fn append_to_session(&self, path: &std::path::Path, project: &str, name: &str) {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new().append(true).open(path).unwrap();
            let cwd = abs_json(&format!("Users/testuser/code/{project}"));
            for i in 0..40 {
                writeln!(
                    f,
                    "{{\"type\":\"user\",\"message\":{{\"role\":\"user\",\"content\":\"later {i}\"}},\
                     \"cwd\":\"{cwd}\",\
                     \"timestamp\":\"2026-08-08T10:00:00Z\",\"version\":\"2.0.1\",\
                     \"sessionId\":\"{name}\",\"uuid\":\"c{i}\"}}"
                )
                .unwrap();
            }
        }
    }

    fn loads() -> Arc<AtomicUsize> {
        Arc::new(AtomicUsize::new(0))
    }

    fn count(c: &Arc<AtomicUsize>) -> usize {
        c.load(Ordering::SeqCst)
    }

    #[tokio::test]
    async fn a_quiesced_session_is_queued_for_a_notify_only_project() {
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        let report = f.settle(at("2030-01-01T00:00:00Z")).await;
        assert_eq!(report.queued, 1, "{report:?}");
        assert_eq!(f.queue_len(), 1);
        assert_eq!(f.states(), vec![QueueState::Pending]);
    }

    /// Insights feed T (on by default; product owner, 2026-10-29): with the
    /// setting on, a full pass stores counter rows for quiet sessions,
    /// leaving out a Never folder; switched off, nothing is read and no key
    /// is made.
    #[tokio::test]
    async fn the_counter_pass_runs_only_when_switched_on_and_skips_never_folders() {
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.write_session("quiet", "22222222-2222-2222-2222-222222222222", 0);
        f.write_session("skip", "33333333-3333-3333-3333-333333333333", 0);
        f.set_mode("skip", ProjectMode::Ignore);
        let later = Utc::now() + chrono::Duration::hours(2);
        let stored = |f: &WatcherFixture| {
            f.shared.insights_counter.week_value(
                true,
                None,
                chrono::FixedOffset::east_opt(0).unwrap(),
                later,
                &crate::daemon::insights_week::NeverFolders::NONE,
                crate::daemon::insights_week::WeekOptions::default(),
            )["sessions_stored"]
                .clone()
        };

        f.shared.settings.lock().unwrap().insights_counter_pass = false;
        f.settle(later).await;
        assert!(
            !f.shared
                .store
                .daemon_path(super::super::insights_week::COUNTER_ROWS_FILE)
                .exists()
        );
        assert_eq!(stored(&f), 0);

        f.shared.settings.lock().unwrap().insights_counter_pass = true;
        tick(&f.shared, later).await.unwrap();
        assert_eq!(stored(&f), 2, "the Never folder is left out");

        // A folder set to Never later loses its rows on the next pass.
        f.set_mode("quiet", ProjectMode::Ignore);
        tick(&f.shared, later).await.unwrap();
        assert_eq!(stored(&f), 1);
    }

    /// A global Never override leaves every folder out of the counter pass
    /// (owner decision D4): one whose own rule is Ask, and one with no rule
    /// at all. Their stored rows drop, and clearing the override reads them
    /// again.
    #[tokio::test]
    async fn a_global_never_override_leaves_every_folder_out_of_the_counter_pass() {
        let f = WatcherFixture::new();
        f.write_session("ask", "11111111-1111-1111-1111-111111111111", 0);
        f.write_session("unruled", "22222222-2222-2222-2222-222222222222", 0);
        f.set_mode("ask", ProjectMode::NotifyOnly);
        let later = Utc::now() + chrono::Duration::hours(2);
        let stored = |f: &WatcherFixture| {
            f.shared.insights_counter.week_value(
                true,
                None,
                chrono::FixedOffset::east_opt(0).unwrap(),
                later,
                &crate::daemon::insights_week::NeverFolders::NONE,
                crate::daemon::insights_week::WeekOptions::default(),
            )["sessions_stored"]
                .clone()
        };
        f.settle(later).await;
        f.shared.settings.lock().unwrap().insights_counter_pass = true;
        tick(&f.shared, later).await.unwrap();
        assert_eq!(stored(&f), 2);

        f.shared
            .policy
            .lock()
            .unwrap()
            .set_contribution_override(ProjectMode::Ignore, later, None)
            .unwrap();
        tick(&f.shared, later).await.unwrap();
        assert_eq!(stored(&f), 0, "every folder is Never under the override");

        assert!(
            f.shared
                .policy
                .lock()
                .unwrap()
                .clear_contribution_override()
        );
        tick(&f.shared, later).await.unwrap();
        assert_eq!(stored(&f), 2, "read again once the override is cleared");
    }

    /// The counter pass reads Codex's compressed rollouts, and every NEAR AI
    /// managed profile's sessions, which nothing offers, queues or uploads.
    /// A managed session copied into a watched folder is counted once, from
    /// its profile; a Never folder is left out wherever the session file
    /// lives.
    #[tokio::test]
    async fn the_counter_pass_reads_compressed_rollouts_and_managed_profiles() {
        let f = WatcherFixture::new();
        f.write_session("home", "11111111-1111-1111-1111-111111111111", 0);
        let claude_body = |project: &str, id: &str| {
            let cwd = abs_json(&format!("Users/testuser/code/{project}"));
            format!(
                "{{\"type\":\"user\",\"message\":{{\"role\":\"user\",\"content\":\"hello\"}},\
                 \"cwd\":\"{cwd}\",\"timestamp\":\"2026-08-08T10:00:00Z\",\
                 \"version\":\"2.0.1\",\"sessionId\":\"{id}\",\"uuid\":\"a1\"}}\n"
            )
        };
        // A managed Claude profile's session, and its copy in the watched
        // folder (as the post-exit export would make).
        let managed_id = "22222222-2222-2222-2222-222222222222";
        let profile = f
            .shared
            .store
            .dir()
            .join("managed-profiles")
            .join(uuid::Uuid::new_v4().to_string());
        let profile_project = profile.join("projects/-Users-testuser-code-managed");
        std::fs::create_dir_all(&profile_project).unwrap();
        let profile_session = profile_project.join(format!("{managed_id}.jsonl"));
        std::fs::write(&profile_session, claude_body("managed", managed_id)).unwrap();
        let copy_project = f.claude_root.join("-Users-testuser-code-managed");
        std::fs::create_dir_all(&copy_project).unwrap();
        std::fs::write(
            copy_project.join(format!("{managed_id}.jsonl")),
            claude_body("managed", managed_id),
        )
        .unwrap();
        // A compressed rollout in the watched Codex folder, and one in the
        // profile's Codex folder.
        let rollout = |project: &str, id: &str| {
            let cwd = abs_json(&format!("Users/testuser/code/{project}"));
            let meta = format!(
                "{{\"type\":\"session_meta\",\"payload\":{{\"id\":\"{id}\",\"cwd\":\"{cwd}\"}}}}\n"
            );
            zstd::bulk::compress(meta.as_bytes(), 3).unwrap()
        };
        let codex_day = f._dir.path().join("codex-sessions/2026/08/08");
        std::fs::create_dir_all(&codex_day).unwrap();
        std::fs::write(
            codex_day
                .join("rollout-2026-08-08T10-00-00-33333333-3333-3333-3333-333333333333.jsonl.zst"),
            rollout("zipped", "33333333-3333-3333-3333-333333333333"),
        )
        .unwrap();
        let profile_day = profile.join("sessions/2026/08/08");
        std::fs::create_dir_all(&profile_day).unwrap();
        std::fs::write(
            profile_day
                .join("rollout-2026-08-08T11-00-00-44444444-4444-4444-4444-444444444444.jsonl.zst"),
            rollout("managed", "44444444-4444-4444-4444-444444444444"),
        )
        .unwrap();

        let later = Utc::now() + chrono::Duration::hours(2);
        let stored = |f: &WatcherFixture| {
            f.shared.insights_counter.week_value(
                true,
                None,
                chrono::FixedOffset::east_opt(0).unwrap(),
                later,
                &crate::daemon::insights_week::NeverFolders::NONE,
                crate::daemon::insights_week::WeekOptions::default(),
            )["sessions_stored"]
                .clone()
        };
        f.shared.settings.lock().unwrap().insights_counter_pass = true;
        f.settle(later).await;
        tick(&f.shared, later).await.unwrap();
        // home, the managed Claude session once, and two compressed rollouts.
        assert_eq!(stored(&f), 4);
        // No managed-profile session was offered, and a compressed rollout
        // is offered under its plain address.
        for entry in f.shared.queue.lock().unwrap().all() {
            let path = entry.path.to_string_lossy().to_string();
            assert!(!path.contains("managed-profiles"), "{path}");
            assert!(!path.ends_with(".zst"), "{path}");
        }
        assert!(
            f.shared
                .state
                .lock()
                .unwrap()
                .cwd_cache
                .keys()
                .all(|path| !path.contains("managed-profiles") && !path.ends_with(".zst")),
            "the per-folder session counts never see them"
        );

        // A Never folder is left out, whichever root its sessions are in.
        f.set_mode("managed", ProjectMode::Ignore);
        tick(&f.shared, later).await.unwrap();
        assert_eq!(stored(&f), 2);
    }

    /// A Codex rollout in the fixture's watched Codex folder, addressed by
    /// its plain path: written plain, or compressed as Codex leaves it.
    fn write_rollout(f: &WatcherFixture, project: &str, id: &str, compressed: bool) -> PathBuf {
        let day = f._dir.path().join("codex-sessions/2026/08/08");
        std::fs::create_dir_all(&day).unwrap();
        let address = day.join(format!("rollout-2026-08-08T10-00-00-{id}.jsonl"));
        let cwd = abs_json(&format!("Users/testuser/code/{project}"));
        let bytes = format!(
            "{{\"timestamp\":\"2026-08-08T10:00:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{id}\",\"cwd\":\"{cwd}\",\"cli_version\":\"0.150.0\"}}}}\n\
             {{\"timestamp\":\"2026-08-08T10:00:01Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"hello\"}}]}}}}\n\
             {{\"timestamp\":\"2026-08-08T10:00:02Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"assistant\",\"content\":[{{\"type\":\"output_text\",\"text\":\"hi\"}}]}}}}\n"
        );
        std::fs::write(&address, bytes).unwrap();
        if compressed {
            compress_in_place(&address);
        }
        address
    }

    /// What Codex does to an older rollout: the plain file replaced by
    /// `<name>.zst`, its last write kept.
    fn compress_in_place(address: &std::path::Path) {
        let bytes = std::fs::read(address).unwrap();
        let written = std::fs::metadata(address).unwrap().modified().unwrap();
        let mut compressed = address.as_os_str().to_os_string();
        compressed.push(".zst");
        std::fs::write(&compressed, zstd::bulk::compress(&bytes, 3).unwrap()).unwrap();
        std::fs::File::options()
            .write(true)
            .open(&compressed)
            .unwrap()
            .set_modified(written)
            .unwrap();
        std::fs::remove_file(address).unwrap();
    }

    fn codex_entries(f: &WatcherFixture) -> Vec<QueueEntry> {
        f.shared
            .queue
            .lock()
            .unwrap()
            .all()
            .iter()
            .filter(|entry| entry.source == crate::source::SOURCE_CODEX)
            .cloned()
            .collect()
    }

    /// Owner decision 2026-10-29: a compressed Codex rollout is offered for
    /// contribution like a plain one, under the plain path it replaced.
    #[tokio::test]
    async fn a_compressed_rollout_is_discovered_and_offered() {
        let f = WatcherFixture::new();
        let address = write_rollout(&f, "zipped", "33333333-3333-4333-8333-333333333333", true);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        let entries = codex_entries(&f);
        assert_eq!(entries.len(), 1, "{entries:?}");
        assert_eq!(entries[0].state, QueueState::Pending);
        assert_eq!(entries[0].path, address);
    }

    /// A rollout offered as a plain file and compressed afterwards is the
    /// same offer: not offered again, not superseded, its observation as
    /// it was.
    #[tokio::test]
    async fn a_rollout_compressed_after_it_was_offered_is_not_offered_twice() {
        let f = WatcherFixture::new();
        let address = write_rollout(&f, "zipped", "44444444-4444-4444-8444-444444444444", false);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        let before = codex_entries(&f);
        assert_eq!(before.len(), 1);
        assert_eq!(before[0].state, QueueState::Pending);

        compress_in_place(&address);
        f.settle(at("2030-01-02T00:00:00Z")).await;
        let after = codex_entries(&f);
        assert_eq!(after.len(), 1, "{after:?}");
        assert_eq!(after[0].entry_id, before[0].entry_id);
        assert_eq!(after[0].state, QueueState::Pending);
        assert_eq!(after[0].size_bytes, before[0].size_bytes);
        assert_eq!(
            after[0].observed_modified_at,
            before[0].observed_modified_at
        );
    }

    /// A session already sent and then compressed is not sent again.
    #[tokio::test]
    async fn an_uploaded_rollout_compressed_afterwards_is_not_re_sent() {
        let f = WatcherFixture::new();
        let address = write_rollout(&f, "zipped", "55555555-5555-4555-8555-555555555555", false);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        let id = codex_entries(&f)[0].entry_id;
        f.shared
            .queue
            .lock()
            .unwrap()
            .set_state(id, QueueState::Uploaded, None);

        compress_in_place(&address);
        f.settle(at("2030-01-02T00:00:00Z")).await;
        let after = codex_entries(&f);
        assert_eq!(after.len(), 1, "{after:?}");
        assert_eq!(after[0].state, QueueState::Uploaded);
    }

    /// A Never folder leaves a compressed rollout out, as any session.
    #[tokio::test]
    async fn a_never_folder_excludes_a_compressed_rollout() {
        let f = WatcherFixture::new();
        f.set_mode("zipped", ProjectMode::Ignore);
        write_rollout(&f, "zipped", "66666666-6666-4666-8666-666666666666", true);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        let entries = codex_entries(&f);
        assert!(
            entries
                .iter()
                .all(|e| !matches!(e.state, QueueState::Pending | QueueState::Approved)),
            "{entries:?}"
        );
    }

    /// A session still being written is not read by the counter pass.
    #[tokio::test]
    async fn the_counter_pass_waits_for_quiescence() {
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.shared.settings.lock().unwrap().insights_counter_pass = true;
        tick(&f.shared, Utc::now()).await.unwrap();
        let value = f.shared.insights_counter.week_value(
            true,
            None,
            chrono::FixedOffset::east_opt(0).unwrap(),
            Utc::now(),
            &crate::daemon::insights_week::NeverFolders::NONE,
            crate::daemon::insights_week::WeekOptions::default(),
        );
        assert_eq!(value["sessions_stored"], 0);
    }

    /// What the background counter pass tests observe, in the order it
    /// happened. Ordering, never wall-clock time.
    #[derive(Debug, PartialEq, Eq)]
    enum PassEvent {
        TickReturned,
        ReadEntered,
    }

    /// A counter pass whose file reads wait for the test: each read reports
    /// `ReadEntered`, then waits until the gate is opened. The gate opens
    /// when this is dropped too, so a failing assertion cannot leave the
    /// blocking pool waiting forever.
    struct HeldReads {
        events: std::sync::mpsc::Receiver<PassEvent>,
        sender: std::sync::mpsc::Sender<PassEvent>,
        release: Option<std::sync::mpsc::Sender<()>>,
    }

    impl HeldReads {
        fn install(shared: &DaemonShared) -> Self {
            let (sender, events) = std::sync::mpsc::channel();
            let (release, released) = std::sync::mpsc::channel::<()>();
            let released = std::sync::Mutex::new(released);
            let reads = sender.clone();
            shared.insights_counter.detach_for_test();
            shared
                .insights_counter
                .set_before_read_for_test(Arc::new(move || {
                    let _ = reads.send(PassEvent::ReadEntered);
                    // Returns once the sender is dropped.
                    let _ = released.lock().unwrap().recv();
                }));
            Self {
                events,
                sender,
                release: Some(release),
            }
        }

        /// Tick on a thread of its own, reporting `TickReturned` when the
        /// tick does. A tick that waited for the pass would report a read
        /// first, and then never return until the reads are released.
        fn tick(&self, shared: &Arc<DaemonShared>, now: DateTime<Utc>) {
            let shared = Arc::clone(shared);
            let sender = self.sender.clone();
            std::thread::spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap();
                runtime.block_on(tick(&shared, now)).unwrap();
                let _ = sender.send(PassEvent::TickReturned);
            });
        }

        /// The next event. The timeout only turns a tick that never
        /// returns (it waits for a held read) into a failure instead of a
        /// hang; no passing run comes near it.
        fn next(&self) -> PassEvent {
            self.events
                .recv_timeout(std::time::Duration::from_secs(60))
                .expect("a tick returns while the pass's read is held")
        }

        /// The first tick returned and its pass started reading, in either
        /// order, with the read still held.
        fn tick_returned_and_read_entered(&self) {
            let mut seen = [self.next(), self.next()];
            seen.sort_by_key(|event| *event == PassEvent::ReadEntered);
            assert_eq!(seen, [PassEvent::TickReturned, PassEvent::ReadEntered]);
        }

        fn release(&mut self) {
            self.release.take();
        }
    }

    impl Drop for HeldReads {
        fn drop(&mut self) {
            self.release();
        }
    }

    fn counter_sessions_stored(f: &WatcherFixture, now: DateTime<Utc>) -> serde_json::Value {
        f.shared.insights_counter.week_value(
            true,
            None,
            chrono::FixedOffset::east_opt(0).unwrap(),
            now,
            &crate::daemon::insights_week::NeverFolders::NONE,
            crate::daemon::insights_week::WeekOptions::default(),
        )["sessions_stored"]
            .clone()
    }

    /// The counter pass runs off the tick: a tick hands it the sessions and
    /// returns while the pass is still reading, and a second tick returns
    /// too while the first pass is held mid-read.
    #[test]
    fn a_tick_does_not_wait_for_the_counter_pass() {
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.shared.settings.lock().unwrap().insights_counter_pass = true;
        let later = Utc::now() + chrono::Duration::hours(2);
        let mut held = HeldReads::install(&f.shared);

        held.tick(&f.shared, later);
        held.tick_returned_and_read_entered();
        assert!(
            !f.shared
                .store
                .daemon_path(super::super::insights_week::COUNTER_ROWS_FILE)
                .exists(),
            "nothing is written while the read is held"
        );
        held.tick(&f.shared, later);
        assert_eq!(
            held.next(),
            PassEvent::TickReturned,
            "a tick returns while a pass is running"
        );

        held.release();
        f.shared.insights_counter.await_idle_for_test();
        assert_eq!(counter_sessions_stored(&f, later), 1);
    }

    /// Single flight: ticks that arrive while a pass is running start no
    /// second pass beside it, and keep only the newest sessions for one
    /// follow-up pass, which runs once the first finishes.
    #[test]
    fn ticks_during_a_counter_pass_leave_one_follow_up_with_the_newest_sessions() {
        let f = WatcherFixture::new();
        f.write_session("first", "11111111-1111-1111-1111-111111111111", 0);
        f.shared.settings.lock().unwrap().insights_counter_pass = true;
        let later = Utc::now() + chrono::Duration::hours(2);
        let mut held = HeldReads::install(&f.shared);

        held.tick(&f.shared, later);
        held.tick_returned_and_read_entered();
        held.tick(&f.shared, later);
        assert_eq!(held.next(), PassEvent::TickReturned);
        // Only the last tick's job sees this session.
        f.write_session("newest", "22222222-2222-2222-2222-222222222222", 0);
        held.tick(&f.shared, later);
        assert_eq!(held.next(), PassEvent::TickReturned);
        assert_eq!(f.shared.insights_counter.passes_started_for_test(), 1);

        held.release();
        f.shared.insights_counter.await_idle_for_test();
        assert_eq!(
            f.shared.insights_counter.passes_started_for_test(),
            2,
            "one follow-up pass, not one per tick"
        );
        assert_eq!(
            counter_sessions_stored(&f, later),
            2,
            "the follow-up read the newest tick's sessions"
        );
    }

    /// A job that panics leaves the slot idle: not running, and no job
    /// waiting. A waiting job left behind would make a test's wait for idle
    /// hang instead of fail.
    #[test]
    fn a_panicking_counter_job_leaves_the_slot_idle() {
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.shared.settings.lock().unwrap().insights_counter_pass = true;
        let later = Utc::now() + chrono::Duration::hours(2);
        let (entered, read_entered) = std::sync::mpsc::channel::<()>();
        let (release, released) = std::sync::mpsc::channel::<()>();
        let released = std::sync::Mutex::new(released);
        f.shared.insights_counter.detach_for_test();
        f.shared
            .insights_counter
            .set_before_read_for_test(Arc::new(move || {
                let _ = entered.send(());
                // Returns once the sender is dropped.
                let _ = released.lock().unwrap().recv();
                panic!("the counter job panics mid-read");
            }));
        let tick_on_thread = |shared: &Arc<DaemonShared>| {
            let shared = Arc::clone(shared);
            std::thread::spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap();
                runtime.block_on(tick(&shared, later)).unwrap();
            })
        };

        let first = tick_on_thread(&f.shared);
        read_entered
            .recv_timeout(std::time::Duration::from_secs(60))
            .expect("the first job starts reading");
        // A second job waits behind the one that is running.
        let second = tick_on_thread(&f.shared);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while f.shared.insights_counter.worker_state_for_test() != (true, true) {
            assert!(std::time::Instant::now() < deadline, "no job is waiting");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        drop(release);
        while f.shared.insights_counter.worker_state_for_test().0 {
            assert!(
                std::time::Instant::now() < deadline,
                "the worker never stopped"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(
            f.shared.insights_counter.worker_state_for_test(),
            (false, false),
            "a panicking job leaves nothing running and nothing waiting"
        );
        first.join().unwrap();
        second.join().unwrap();
    }

    /// A clear (what unenroll does) while a pass is reading, and while a
    /// newer job waits behind it, leaves no rows and no key: the running
    /// pass does not commit, and the waiting job does not start.
    #[test]
    fn a_clear_during_a_counter_pass_leaves_no_rows_and_no_key() {
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.shared.settings.lock().unwrap().insights_counter_pass = true;
        let later = Utc::now() + chrono::Duration::hours(2);
        let mut held = HeldReads::install(&f.shared);

        held.tick(&f.shared, later);
        held.tick_returned_and_read_entered();
        held.tick(&f.shared, later);
        assert_eq!(held.next(), PassEvent::TickReturned);
        f.shared.insights_counter.clear().unwrap();

        held.release();
        f.shared.insights_counter.await_idle_for_test();
        assert!(
            !f.shared
                .store
                .daemon_path(super::super::insights_week::COUNTER_ROWS_FILE)
                .exists(),
            "the pass running at the clear wrote nothing"
        );
        assert!(
            f.shared.insights_counter.key_is_absent_for_test(),
            "no key was made again after the clear"
        );
        assert_eq!(
            f.shared.insights_counter.passes_started_for_test(),
            1,
            "the job waiting at the clear never started"
        );
    }

    #[tokio::test]
    async fn a_session_still_being_written_is_not_queued() {
        // Only one tick, so size stability was never confirmed.
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        let report = tick(&f.shared, at("2030-01-01T00:00:00Z")).await.unwrap();
        assert_eq!(report.queued, 0);
        assert_eq!(f.queue_len(), 0);
    }

    #[tokio::test]
    async fn a_recently_written_session_is_not_queued() {
        // The fixture file's mtime is genuinely now, so judging it against
        // the present clock is exactly the live-session case.
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        let report = f.settle(Utc::now()).await;
        assert_eq!(report.queued, 0, "a live session must not be offered");
    }

    #[tokio::test]
    async fn an_ignored_project_is_never_queued() {
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.set_mode("proj", ProjectMode::Ignore);
        let report = f.settle(at("2030-01-01T00:00:00Z")).await;
        assert_eq!(report.queued, 0);
        assert_eq!(report.ignored, 1);
        assert_eq!(f.queue_len(), 0);
    }

    #[tokio::test]
    async fn an_opted_in_project_is_queued_already_approved() {
        // Opting the project in is the decision; the entry needs no second one.
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.set_mode("proj", ProjectMode::AutoUpload);
        let report = f.settle(at("2030-01-01T00:00:00Z")).await;
        assert_eq!(report.auto_ready, 1, "{report:?}");
        assert_eq!(report.queued, 0);
        assert_eq!(f.states(), vec![QueueState::Approved]);
    }

    /// A session in a declared trajectory folder waits for a person even
    /// when its project is armed -- the same rule as a staged import. The
    /// folder holds exports somebody added, not an agent store they armed.
    /// Paired with the test above: the same arming approves a Claude Code
    /// session in the same pass, so what holds this one is the rule.
    #[tokio::test]
    async fn a_declared_trajectory_session_is_never_armed() {
        let f = WatcherFixture::new();
        let exports = f._dir.path().join("exports");
        std::fs::create_dir_all(&exports).unwrap();
        f.shared.settings.lock().unwrap().trajectory_source =
            Some(crate::daemon::settings::SourceDeclaration::Watch {
                path: exports.clone(),
            });
        let cwd = abs("Users/testuser/code/proj");
        std::fs::write(
            exports.join("exported.json"),
            serde_json::json!([
                {"role": "meta", "source": "letta", "cwd": cwd},
                {"role": "user", "content": "hello", "timestamp": "2026-08-08T10:00:00Z"},
                {"role": "assistant", "content": "hi", "timestamp": "2026-08-08T10:00:05Z"}
            ])
            .to_string(),
        )
        .unwrap();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.set_mode("proj", ProjectMode::AutoUpload);
        f.settle(at("2030-01-01T00:00:00Z")).await;

        let entries = f.shared.queue.lock().unwrap().all().to_vec();
        let state_of = |source: &str| {
            entries
                .iter()
                .filter(|e| e.source == source)
                .map(|e| e.state)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            state_of(crate::source::SOURCE_CLAUDE_CODE),
            vec![QueueState::Approved],
            "the arming itself works: {entries:?}"
        );
        assert_eq!(
            state_of(crate::source::SOURCE_TRAJECTORY),
            vec![QueueState::Pending],
            "an armed project must not arm a declared trajectory session: {entries:?}"
        );

        // A later pass sees the same file unchanged and takes the skip-load
        // path, which re-applies a standing opt-in to a `Pending` entry. That
        // path must hold a trajectory session too, on every later pass.
        for now in ["2030-01-02T00:00:00Z", "2030-01-03T00:00:00Z"] {
            f.settle(at(now)).await;
            let entries = f.shared.queue.lock().unwrap().all().to_vec();
            let trajectory = entries
                .iter()
                .filter(|e| e.source == crate::source::SOURCE_TRAJECTORY)
                .map(|e| e.state)
                .collect::<Vec<_>>();
            assert_eq!(
                trajectory,
                vec![QueueState::Pending],
                "a later pass must not re-approve a trajectory session at {now}: {entries:?}"
            );
        }
    }

    /// Arming is a standing yes to sending *finished* work unattended, not
    /// to sending whatever has been quiet for half an hour. The fixture's
    /// mtime is genuinely now, so an hour later is past quiescence and well
    /// inside the settle window -- exactly a session paused over lunch.
    #[tokio::test]
    async fn an_opted_in_session_is_not_approved_before_it_settles() {
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.set_mode("proj", ProjectMode::AutoUpload);
        let report = f.settle(Utc::now() + chrono::Duration::hours(1)).await;
        assert_eq!(report.auto_ready, 0, "{report:?}");
        assert_eq!(
            f.states(),
            vec![QueueState::Pending],
            "an unsettled armed session waits in the queue rather than being sent"
        );
    }

    /// ...and it is a wait, not a refusal: the same entry is promoted once
    /// the window elapses, with no new discovery and no second decision.
    #[tokio::test]
    async fn an_opted_in_session_is_approved_once_it_settles() {
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.set_mode("proj", ProjectMode::AutoUpload);
        f.settle(Utc::now() + chrono::Duration::hours(1)).await;
        assert_eq!(f.states(), vec![QueueState::Pending]);

        let report = tick(&f.shared, Utc::now() + chrono::Duration::hours(25))
            .await
            .unwrap();
        assert_eq!(report.auto_ready, 1, "{report:?}");
        assert_eq!(f.states(), vec![QueueState::Approved]);
        assert_eq!(f.queue_len(), 1, "promotion must not mint a second entry");
    }

    /// The wait is counted, and counted apart from `auto_ready`, so an
    /// operator reading a tick report can tell "holding" from "nothing
    /// armed here".
    #[tokio::test]
    async fn an_unsettled_armed_session_is_reported_as_waiting() {
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.set_mode("proj", ProjectMode::AutoUpload);
        f.settle(Utc::now() + chrono::Duration::hours(1)).await;
        let report = tick(&f.shared, Utc::now() + chrono::Duration::hours(2))
            .await
            .unwrap();
        assert_eq!(report.armed_not_settled, 1, "{report:?}");
        assert_eq!(report.auto_ready, 0, "{report:?}");
    }

    #[tokio::test]
    async fn a_backlog_approved_on_first_sight_is_marked_unattended() {
        // The case the flag exists for, and the one `push_for_test` unit
        // tests cannot reach: an armed project's settled session is created
        // `Approved` directly by `visit_session`, never passing through
        // `Pending` or `approve_unattended`. Reviewed as High on #997
        // because the entry was being recorded as the contributor's own.
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.set_mode("proj", ProjectMode::AutoUpload);
        // Past ARMED_SETTLE_SECS, so it is approved rather than held.
        let report = f.settle(Utc::now() + chrono::Duration::hours(30)).await;
        assert_eq!(report.auto_ready, 1, "{report:?}");

        let entries = f.shared.queue.lock().unwrap().all().to_vec();
        let e = entries.first().expect("one entry");
        assert_eq!(e.state, QueueState::Approved, "armed and settled");
        assert!(
            e.approved_unattended,
            "nobody decided this; excluding the project must be able to retract it"
        );
    }

    #[tokio::test]
    async fn a_session_offered_before_the_project_was_armed_is_not_marked() {
        // The other direction. An entry that reached `Approved` because the
        // contributor approved it stays theirs, so exclusion leaves it alone.
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        let id = f.shared.queue.lock().unwrap().all()[0].entry_id;
        assert!(
            f.shared
                .queue
                .lock()
                .unwrap()
                .approve(id, &[], None, None, None, None)
        );

        let e = f.shared.queue.lock().unwrap().all()[0].clone();
        assert_eq!(e.state, QueueState::Approved);
        assert!(!e.approved_unattended, "the contributor decided this one");
    }

    #[tokio::test]
    async fn a_manual_approval_after_an_unattended_one_is_not_retractable() {
        // Reviewed as Medium on #997: the flag was never cleared, so an
        // auto-approval that was revoked and then approved by hand stayed
        // marked unattended and could be retracted as if nobody decided it.
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.set_mode("proj", ProjectMode::AutoUpload);
        f.settle(Utc::now() + chrono::Duration::hours(30)).await;
        let id = f.shared.queue.lock().unwrap().all()[0].entry_id;
        assert!(f.shared.queue.lock().unwrap().all()[0].approved_unattended);

        {
            let mut q = f.shared.queue.lock().unwrap();
            assert!(q.revoke_approval(id, "scopes-changed"));
            assert!(
                !q.all()[0].approved_unattended,
                "revocation clears it with the other terms of approval"
            );
            assert!(q.approve(id, &[], None, None, None, None));
        }

        let mut q = f.shared.queue.lock().unwrap();
        assert!(!q.all()[0].approved_unattended);
        let key = q.all()[0].project_key.clone();
        assert_eq!(
            q.retract_unattended_for_project(&key),
            0,
            "the contributor approved this one by hand; it is not retractable"
        );
    }

    /// The loop this closes, driven through the watcher.
    ///
    /// With token distributions on, the uploader revokes an unattended
    /// approval with `token-distribution-review-required`, which only a
    /// person's review of that session can satisfy. The watcher used to
    /// re-approve it on the next poll without asking why it was revoked, the
    /// uploader revoked it again, and the session never uploaded.
    #[tokio::test]
    async fn a_session_held_for_a_person_is_not_re_approved_on_their_behalf() {
        let f = WatcherFixture::new();
        // The hold only exists while token distributions are on; with the
        // setting off it is released at the start of the next pass.
        f.shared
            .settings
            .lock()
            .unwrap()
            .token_distributions_contribution = true;
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.set_mode("proj", ProjectMode::AutoUpload);
        f.settle(Utc::now() + chrono::Duration::hours(30)).await;
        let id = f.shared.queue.lock().unwrap().all()[0].entry_id;

        // What `drain_approved` does with the uploader's ApprovalStale.
        assert!(f.shared.queue.lock().unwrap().revoke_approval(
            id,
            crate::daemon::queue::REASON_TOKEN_DISTRIBUTION_REVIEW_REQUIRED
        ));

        f.settle(Utc::now() + chrono::Duration::hours(31)).await;

        let e = f.shared.queue.lock().unwrap().all()[0].clone();
        assert_eq!(e.state, QueueState::Pending, "held, not re-approved");
        assert!(e.held_for_review());
    }

    /// A session with no message from the person is recorded skipped on
    /// sight, in an armed folder too: never offered, never approved, not
    /// waiting on anyone. A session with a message beside it is armed as
    /// usual.
    #[tokio::test]
    async fn a_session_with_no_user_messages_is_skipped_not_offered() {
        let f = WatcherFixture::new();
        let project_dir = f.claude_root.join("-Users-testuser-code-proj");
        std::fs::create_dir_all(&project_dir).unwrap();
        let cwd = abs_json("Users/testuser/code/proj");
        let name = "22222222-2222-2222-2222-222222222222";
        std::fs::write(
            project_dir.join(format!("{name}.jsonl")),
            format!(
                "{{\"type\":\"user\",\"message\":{{\"role\":\"user\",\
                 \"content\":\"<system-reminder>setup</system-reminder>\"}},\
                 \"cwd\":\"{cwd}\",\"timestamp\":\"2026-08-08T10:00:00Z\",\
                 \"version\":\"2.0.1\",\"sessionId\":\"{name}\",\"uuid\":\"a1\"}}\n"
            ),
        )
        .unwrap();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.set_mode("proj", ProjectMode::AutoUpload);
        let report = f.settle(Utc::now() + chrono::Duration::hours(30)).await;
        assert_eq!(report.auto_ready, 1, "{report:?}");

        let mut entries = f.shared.queue.lock().unwrap().all().to_vec();
        entries.sort_by_key(|e| e.state == QueueState::Approved);
        assert_eq!(entries.len(), 2, "{entries:?}");
        let skipped = &entries[0];
        assert_eq!(skipped.state, QueueState::Refused);
        assert_eq!(
            skipped.reason_label.as_deref(),
            Some(crate::daemon::queue::REASON_NO_USER_MESSAGES)
        );
        assert!(!skipped.approved_unattended);
        assert!(skipped.has_no_user_messages());
        assert_eq!(entries[1].state, QueueState::Approved);
        assert!(
            f.shared.queue.lock().unwrap().pending().is_empty(),
            "nothing waits on anyone"
        );

        // A later pass leaves it skipped.
        f.settle(Utc::now() + chrono::Duration::hours(31)).await;
        assert!(
            f.shared
                .queue
                .lock()
                .unwrap()
                .all()
                .iter()
                .any(|e| e.reason_label.as_deref()
                    == Some(crate::daemon::queue::REASON_NO_USER_MESSAGES)
                    && e.state == QueueState::Refused)
        );
    }

    /// The Manual Scrub check (K4 of #1118): an armed, settled session is
    /// queued for a person, on first sight and on every later pass, and
    /// Automatic arms it again.
    #[tokio::test]
    async fn the_manual_scrub_check_approves_nothing_on_anyones_behalf() {
        let f = WatcherFixture::new();
        f.shared.settings.lock().unwrap().scrub_check = super::super::settings::ScrubCheck::Manual;
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.set_mode("proj", ProjectMode::AutoUpload);
        let report = f.settle(Utc::now() + chrono::Duration::hours(30)).await;
        assert_eq!(report.auto_ready, 0, "{report:?}");
        assert_eq!(f.states(), vec![QueueState::Pending], "first sight");

        f.settle(Utc::now() + chrono::Duration::hours(31)).await;
        assert_eq!(f.states(), vec![QueueState::Pending], "a later pass");
        assert!(!f.shared.queue.lock().unwrap().all()[0].approved_unattended);

        f.shared.settings.lock().unwrap().scrub_check =
            super::super::settings::ScrubCheck::Automatic;
        f.settle(Utc::now() + chrono::Duration::hours(32)).await;
        assert_eq!(f.states(), vec![QueueState::Approved], "armed again");
    }

    /// The Automatic Scrub check's hold is one the watcher leaves for a
    /// person, like the others in `REASONS_NEEDING_A_PERSON`.
    #[tokio::test]
    async fn a_session_held_for_a_second_look_is_not_re_approved_on_their_behalf() {
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.set_mode("proj", ProjectMode::AutoUpload);
        f.settle(Utc::now() + chrono::Duration::hours(30)).await;
        let id = f.shared.queue.lock().unwrap().all()[0].entry_id;

        // What `drain_approved` does with the uploader's HeldForSecondLook.
        assert!(f.shared.queue.lock().unwrap().revoke_approval(
            id,
            super::super::second_look::REASON_SECOND_LOOK_REVIEW_REQUIRED,
        ));

        f.settle(Utc::now() + chrono::Duration::hours(31)).await;

        let e = f.shared.queue.lock().unwrap().all()[0].clone();
        assert_eq!(e.state, QueueState::Pending, "held, not re-approved");
        assert!(e.held_for_review());
    }

    /// Reviewed on #1010: a hold outlived its cause. Turning token
    /// distributions off now releases it on the next pass, and the standing
    /// opt-in applies again.
    #[tokio::test]
    async fn turning_token_distributions_off_releases_the_hold() {
        let f = WatcherFixture::new();
        f.shared
            .settings
            .lock()
            .unwrap()
            .token_distributions_contribution = true;
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.set_mode("proj", ProjectMode::AutoUpload);
        f.settle(Utc::now() + chrono::Duration::hours(30)).await;
        let id = f.shared.queue.lock().unwrap().all()[0].entry_id;
        assert!(f.shared.queue.lock().unwrap().revoke_approval(
            id,
            crate::daemon::queue::REASON_TOKEN_DISTRIBUTION_REVIEW_REQUIRED
        ));
        assert!(f.shared.queue.lock().unwrap().all()[0].held_for_review());

        f.shared
            .settings
            .lock()
            .unwrap()
            .token_distributions_contribution = false;
        f.settle(Utc::now() + chrono::Duration::hours(31)).await;

        let e = f.shared.queue.lock().unwrap().all()[0].clone();
        assert!(!e.held_for_review(), "the hold's cause is gone");
        assert_eq!(
            e.state,
            QueueState::Approved,
            "the standing opt-in applies again"
        );
    }

    /// The hold is narrow. A revocation the standing opt-in can satisfy is
    /// still re-applied: re-approving under changed scopes is what arming
    /// means.
    #[tokio::test]
    async fn a_scopes_changed_revocation_is_still_re_approved() {
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.set_mode("proj", ProjectMode::AutoUpload);
        f.settle(Utc::now() + chrono::Duration::hours(30)).await;
        let id = f.shared.queue.lock().unwrap().all()[0].entry_id;
        assert!(
            f.shared
                .queue
                .lock()
                .unwrap()
                .revoke_approval(id, crate::daemon::queue::REASON_SCOPES_CHANGED)
        );

        f.settle(Utc::now() + chrono::Duration::hours(31)).await;

        let e = f.shared.queue.lock().unwrap().all()[0].clone();
        assert_eq!(e.state, QueueState::Approved);
        assert!(!e.held_for_review());
    }

    /// R3 follows what ingest last said, read through the daemon's state: an
    /// anchored tenant would be refused with no answer, and is not once
    /// ingest says it admits by account.
    #[tokio::test]
    async fn r3_follows_what_ingest_last_said_about_account_admission() {
        let f = WatcherFixture::new();
        let mut cfg = grant_test_cfg(&["debugging_evaluation"]);
        cfg.tenant_id = format!("nearai-{}", "a".repeat(64));
        f.shared.store.save_config(&cfg).unwrap();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.set_mode("proj", ProjectMode::AutoUpload);

        let unanswered = PassContext::read(&f.shared, Utc::now(), 100, Default::default());
        assert!(unanswered.gate.would_refuse(), "{:?}", unanswered.gate);

        f.shared
            .account_admission
            .record_for_test(&cfg, "bounded", true);
        let answered = PassContext::read(&f.shared, Utc::now(), 100, Default::default());
        assert!(!answered.gate.would_refuse(), "{:?}", answered.gate);

        f.shared.account_admission.refused();
        assert!(
            PassContext::read(&f.shared, Utc::now(), 100, Default::default())
                .gate
                .would_refuse()
        );
    }

    /// Only the supervisor's full pass asks ingest about account admission.
    /// Neither the watcher's own full pass nor a scoped one does: they read
    /// the last answer.
    #[tokio::test]
    async fn a_scoped_pass_never_asks_ingest_about_account_admission() {
        use axum::{Json, Router, routing::get};
        use std::sync::atomic::{AtomicUsize, Ordering};
        let hits = std::sync::Arc::new(AtomicUsize::new(0));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let router = Router::new().route(
            "/v1/account/contribution-status",
            get({
                let hits = hits.clone();
                move || {
                    hits.fetch_add(1, Ordering::SeqCst);
                    async {
                        Json(serde_json::json!({
                            "authority": "bounded", "ready": true,
                            "retry_after_seconds": null,
                        }))
                    }
                }
            }),
        );
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });

        let f = WatcherFixture::new();
        let mut cfg = grant_test_cfg(&["debugging_evaluation"]);
        cfg.tenant_id = format!("nearai-{}", "a".repeat(64));
        cfg.ingest_url = format!("http://{addr}");
        cfg.allowed_hosts = None;
        f.shared.store.save_config(&cfg).unwrap();
        let session = crate::account_auth::AccountSession {
            access_token: super::super::account_admission::native_token_for_test(
                &cfg.tenant_id,
                "secret",
            ),
            expires_at: Utc::now() + chrono::Duration::hours(6),
            account_id: "synthetic-account".to_string(),
        };
        f.shared
            .store
            .write_daemon_file(
                crate::config::ACCOUNT_SESSION_FILE,
                &serde_json::to_vec(&session).unwrap(),
            )
            .unwrap();
        let path = f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.set_mode("proj", ProjectMode::AutoUpload);

        let session_at: SessionAt<'_> =
            &|source, p| source.discover().ok()?.into_iter().find(|r| r.path == p);
        let now = Utc::now() + chrono::Duration::hours(30);
        tick_paths(&f.shared, now, std::slice::from_ref(&path), session_at)
            .await
            .unwrap();
        tick(&f.shared, now).await.unwrap();
        assert_eq!(hits.load(Ordering::SeqCst), 0, "a watcher pass asked");
        assert_eq!(
            f.shared.account_admission.current(Some(&cfg)),
            super::super::automatic_gate::AccountAdmission::NotAdvertised
        );

        // The control: the same daemon does ask, from the supervisor's pass.
        super::super::account_admission::refresh(&f.shared, now, false).await;
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert_eq!(
            f.shared.account_admission.current(Some(&cfg)),
            super::super::automatic_gate::AccountAdmission::Advertised
        );
    }

    /// Report-only, which is how the gate ships: the approval goes ahead as
    /// before, and is counted as one the gate would have refused.
    #[tokio::test]
    async fn the_unenforced_gate_approves_as_before_and_counts_what_it_would_refuse() {
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.set_mode("proj", ProjectMode::AutoUpload);
        let report = f.settle(Utc::now() + chrono::Duration::hours(30)).await;

        assert_eq!(report.auto_ready, 1, "{report:?}");
        assert_eq!(report.gate_would_refuse, 1, "{report:?}");
        assert_eq!(report.gate_blocked, Some(0), "unenforced, it holds nothing");
        let e = f.shared.queue.lock().unwrap().all()[0].clone();
        assert_eq!(e.state, QueueState::Approved);
    }

    /// Enforced, every route to an unattended approval stops: a fresh
    /// settled session is created waiting, not approved, and stays waiting
    /// when it is seen again. Nobody passes the gate today, so this is what
    /// switching it on without K5 would do to every armed folder.
    #[tokio::test]
    async fn the_enforced_gate_stops_every_approval_on_the_contributors_behalf() {
        ENFORCE_GATE_FOR_TEST.with(|c| c.set(true));
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.set_mode("proj", ProjectMode::AutoUpload);

        let first = f.settle(Utc::now() + chrono::Duration::hours(30)).await;
        let again = f.settle(Utc::now() + chrono::Duration::hours(31)).await;
        ENFORCE_GATE_FOR_TEST.with(|c| c.set(false));

        assert_eq!(first.auto_ready, 0, "{first:?}");
        assert_eq!(again.auto_ready, 0, "{again:?}");
        // Not silently: each pass counts what the gate is holding.
        assert_eq!(first.gate_blocked, Some(1), "{first:?}");
        assert_eq!(again.gate_blocked, Some(1), "{again:?}");
        let e = f.shared.queue.lock().unwrap().all()[0].clone();
        assert_eq!(e.state, QueueState::Pending, "waits for the contributor");
        assert!(!e.approved_unattended);
    }

    /// A session held for a person is not one the gate is holding. With the
    /// gate enforced, a session in an armed project is counted as held by
    /// it; once that session is held for review instead (#1010), no gate
    /// verdict would approve it on the contributor's behalf, so counting it
    /// would put a session in the gate's "holding" line that only a person
    /// can release. The same rule `waits_for_a_person` already follows.
    #[tokio::test]
    async fn a_session_held_for_a_person_is_not_counted_as_held_by_the_gate() {
        ENFORCE_GATE_FOR_TEST.with(|c| c.set(true));
        let f = WatcherFixture::new();
        // The hold exists only while token distributions are on.
        f.shared
            .settings
            .lock()
            .unwrap()
            .token_distributions_contribution = true;
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.set_mode("proj", ProjectMode::AutoUpload);
        let gated = f.settle(Utc::now() + chrono::Duration::hours(30)).await;
        let id = f.shared.queue.lock().unwrap().all()[0].entry_id;
        f.shared.queue.lock().unwrap().set_state(
            id,
            QueueState::Pending,
            Some(crate::daemon::queue::REASON_TOKEN_DISTRIBUTION_REVIEW_REQUIRED.to_string()),
        );
        let held = f.settle(Utc::now() + chrono::Duration::hours(31)).await;
        ENFORCE_GATE_FOR_TEST.with(|c| c.set(false));

        assert_eq!(gated.gate_blocked, Some(1), "{gated:?}");
        assert_eq!(held.gate_blocked, Some(0), "{held:?}");
        let e = f.shared.queue.lock().unwrap().all()[0].clone();
        assert!(e.held_for_review(), "still waiting on a person");
    }

    /// What the gate holds is a level only a full pass can measure. A scoped
    /// pass over an unrelated session must not report the held work as
    /// gone, or a health condition read from it would clear on every file
    /// change while the session is still waiting.
    #[tokio::test]
    async fn only_a_full_pass_reports_what_the_gate_is_holding() {
        ENFORCE_GATE_FOR_TEST.with(|c| c.set(true));
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.set_mode("proj", ProjectMode::AutoUpload);
        let full = f.settle(Utc::now() + chrono::Duration::hours(30)).await;
        let unrelated = f.write_session("other", "22222222-2222-2222-2222-222222222222", 0);
        let (l, d) = (loads(), loads());
        let scoped = f.settle_paths(
            Utc::now() + chrono::Duration::hours(31),
            &l,
            &d,
            std::slice::from_ref(&unrelated),
        );
        ENFORCE_GATE_FOR_TEST.with(|c| c.set(false));

        assert_eq!(full.gate_blocked, Some(1), "{full:?}");
        assert_eq!(scoped.gate_blocked, None, "{scoped:?}");
    }

    /// The held-folder notice's source: a full pass under an enforced gate
    /// reports what it holds, per folder, on `status`, and raises the health
    /// label. A scoped pass changes neither. When the gate stops holding, the
    /// next full pass clears both on its own.
    #[tokio::test]
    async fn a_full_pass_reports_the_held_folders_and_raises_the_label() {
        ENFORCE_GATE_FOR_TEST.with(|c| c.set(true));
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.set_mode("proj", ProjectMode::AutoUpload);
        f.settle(Utc::now() + chrono::Duration::hours(30)).await;

        let status = f.shared.status_value();
        let held = &status["automatic_contribution_held"];
        assert_eq!(held["held_sessions"], 1, "{held}");
        assert!(
            !held["reasons"].as_array().unwrap().is_empty(),
            "says why: {held}"
        );
        let projects = held["projects"].as_array().unwrap();
        assert_eq!(projects.len(), 1, "{held}");
        assert_eq!(projects[0]["project_label"], "proj");
        assert_eq!(projects[0]["held_sessions"], 1);
        assert_eq!(
            f.shared.health.lock().unwrap().last_error_label.as_deref(),
            Some(health::LABEL_AUTOMATIC_CONTRIBUTION_HELD)
        );

        // A scoped pass over an unrelated session measures nothing.
        let unrelated = f.write_session("other", "22222222-2222-2222-2222-222222222222", 0);
        let (l, d) = (loads(), loads());
        f.settle_paths(
            Utc::now() + chrono::Duration::hours(31),
            &l,
            &d,
            std::slice::from_ref(&unrelated),
        );
        assert_eq!(
            f.shared.status_value()["automatic_contribution_held"]["held_sessions"],
            1
        );
        assert_eq!(
            f.shared.health.lock().unwrap().last_error_label.as_deref(),
            Some(health::LABEL_AUTOMATIC_CONTRIBUTION_HELD)
        );

        // It releases on its own: the next full pass the gate passes.
        ENFORCE_GATE_FOR_TEST.with(|c| c.set(false));
        f.settle(Utc::now() + chrono::Duration::hours(32)).await;
        let held = f.shared.status_value()["automatic_contribution_held"].clone();
        assert_eq!(
            held,
            serde_json::json!({ "held_sessions": 0, "reasons": [], "projects": [] })
        );
        assert_ne!(
            f.shared.health.lock().unwrap().last_error_label.as_deref(),
            Some(health::LABEL_AUTOMATIC_CONTRIBUTION_HELD)
        );
    }

    /// Shipped unenforced, the gate holds nothing and says nothing.
    #[tokio::test]
    async fn an_unenforced_gate_raises_no_held_notice() {
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.set_mode("proj", ProjectMode::AutoUpload);
        f.settle(Utc::now() + chrono::Duration::hours(30)).await;
        assert_eq!(
            f.shared.status_value()["automatic_contribution_held"]["held_sessions"],
            0
        );
        assert_ne!(
            f.shared.health.lock().unwrap().last_error_label.as_deref(),
            Some(health::LABEL_AUTOMATIC_CONTRIBUTION_HELD)
        );
    }

    /// K5 through the watcher: today's arming offer says "will be scrubbed"
    /// for every folder, so nothing is reworded. When the arming copy for a
    /// patterns-only folder changes, a folder armed under the old words is
    /// audited once, has its claim moved and saved, and stays armed. No
    /// notice is raised (owner decision 2026-10-16).
    #[tokio::test]
    async fn a_folder_armed_under_the_old_wording_is_audited_once_when_it_changes() {
        use super::super::arming_wording::{ArmingClaim, reword_patterns_only_for_test};
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.set_mode("proj", ProjectMode::AutoUpload);

        f.settle(Utc::now() + chrono::Duration::hours(30)).await;
        assert_eq!(
            f.shared.status_value()["arming_rewordings"],
            serde_json::json!([]),
            "nothing has been reworded yet"
        );

        reword_patterns_only_for_test(Some(ArmingClaim::PatternsOnly));
        f.settle(Utc::now() + chrono::Duration::hours(31)).await;
        f.settle(Utc::now() + chrono::Duration::hours(32)).await;
        reword_patterns_only_for_test(None);

        let status = f.shared.status_value();
        assert_eq!(
            status["arming_rewordings"],
            serde_json::json!([]),
            "no notice is raised"
        );
        let persisted = crate::daemon::policy::ProjectPolicy::load(&f.shared.store).unwrap();
        assert!(persisted.arming_rewordings.is_empty());
        let proj_key = persisted
            .projects
            .iter()
            .find(|(_, e)| e.label == "proj")
            .map(|(k, _)| k.clone())
            .unwrap();
        assert_eq!(
            persisted.arming_claim(&proj_key),
            ArmingClaim::PatternsOnly,
            "the recorded claim moved and survives a restart"
        );
        let audit = super::super::audit::load(&f.shared.store).unwrap();
        assert_eq!(
            audit
                .iter()
                .filter(|e| e.action == "arming-reworded")
                .count(),
            1
        );
        assert_eq!(
            f.shared.policy.lock().unwrap().resolve(&proj_key),
            ProjectMode::AutoUpload,
            "the folder stays armed"
        );
    }

    /// K5 on the folder's own disclosure, through a pass: an uncertified
    /// automatic send recorded under "will be scrubbed" is audited exactly
    /// once and raises no notice on `status`; a folder whose sends were all
    /// certified is not audited.
    #[tokio::test]
    async fn an_uncertified_automatic_send_is_audited_once_through_the_watcher() {
        use super::super::automatic_gate::SessionRedaction;
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.write_session("clean", "22222222-2222-2222-2222-222222222222", 0);
        f.set_mode("proj", ProjectMode::AutoUpload);
        f.set_mode("clean", ProjectMode::AutoUpload);
        f.settle(Utc::now() + chrono::Duration::hours(30)).await;
        assert_eq!(
            f.shared.status_value()["arming_rewordings"],
            serde_json::json!([])
        );

        {
            let mut policy = f.shared.policy.lock().unwrap();
            let keys: Vec<String> = policy.projects.keys().cloned().collect();
            for key in keys {
                let redaction = if policy.projects[&key].label == "proj" {
                    SessionRedaction::NotCertified
                } else {
                    SessionRedaction::CertifiedFullPipeline
                };
                policy.record_automatic_redaction(&key, redaction);
            }
        }
        f.settle(Utc::now() + chrono::Duration::hours(31)).await;
        f.settle(Utc::now() + chrono::Duration::hours(32)).await;

        assert_eq!(
            f.shared.status_value()["arming_rewordings"],
            serde_json::json!([])
        );
        let audit = super::super::audit::load(&f.shared.store).unwrap();
        assert_eq!(
            audit
                .iter()
                .filter(|e| e.action == "arming-reworded")
                .count(),
            1
        );
    }

    /// The "holding" line is written when what the gate holds changes: the
    /// count, or the reasons it holds for. The same pair on the next poll
    /// logs nothing; a new reason at the same count logs again, so the last
    /// line never shows stale reasons. A scoped pass measures nothing and
    /// logs nothing.
    #[tokio::test]
    async fn the_held_line_is_logged_when_the_count_or_the_reasons_change() {
        use super::super::automatic_gate::{
            GateVerdict, REASON_ACCOUNT_ALLOWANCE_SPENT, REASON_ADMISSION_PER_SESSION,
            REASON_NO_SCOPE, Requirement, Unmet,
        };
        let f = WatcherFixture::new();
        let verdict = |unmet: &[(Requirement, &'static str)]| GateVerdict {
            unmet: unmet
                .iter()
                .map(|&(requirement, reason)| Unmet {
                    requirement,
                    reason,
                })
                .collect(),
            enforced: true,
        };
        let held = |n| TickReport {
            gate_blocked: n,
            ..TickReport::default()
        };
        let r3 = verdict(&[(Requirement::R3Admission, REASON_ADMISSION_PER_SESSION)]);
        let r3_spent = verdict(&[(Requirement::R3Admission, REASON_ACCOUNT_ALLOWANCE_SPENT)]);
        let r7 = verdict(&[(Requirement::R7Scope, REASON_NO_SCOPE)]);

        let log = |g: &GateVerdict, r: &TickReport| report_gate(&f.shared, g, r);
        assert_eq!(log(&r3, &held(Some(2))), Some(HeldLog::Holding));
        assert_eq!(log(&r3, &held(Some(2))), None, "unchanged: not every poll");
        assert_eq!(
            log(&r3, &held(None)),
            None,
            "a scoped pass measures nothing"
        );
        assert_eq!(
            log(&r3_spent, &held(Some(2))),
            Some(HeldLog::Holding),
            "same count, new reason"
        );
        assert_eq!(
            log(&r7, &held(Some(2))),
            Some(HeldLog::Holding),
            "same count, R3 lifted and R7 unmet"
        );
        assert_eq!(log(&r7, &held(Some(3))), Some(HeldLog::Holding));
        assert_eq!(log(&r7, &held(Some(0))), Some(HeldLog::Released));
        // Nothing held: a change of reasons alone is not news, since the
        // unenforced gate reports would-refuse approvals on their own line.
        assert_eq!(log(&r3, &held(Some(0))), None);
        assert_eq!(log(&r3, &held(Some(1))), Some(HeldLog::Holding));
    }

    fn grant_test_cfg(scopes: &[&str]) -> crate::config::ContributorConfig {
        crate::config::ContributorConfig {
            inference_receipt_endpoint: None,
            consent_scopes_chosen: Some(true),
            witness_origin: None,
            account_identity: None,
            inference_receipt_check_attestation: false,
            schema_version: crate::config::CONTRIBUTOR_CONFIG_SCHEMA_VERSION.to_string(),
            issuer_url: "https://issuer.invalid".to_string(),
            ingest_url: "https://ingest.invalid".to_string(),
            audience: "aud".to_string(),
            tenant_id: "tenant-1".to_string(),
            instance_id: "instance-1".to_string(),
            user_subject: "alice".to_string(),
            device_key_id: "sha256:aa".to_string(),
            consent_scopes: scopes.iter().map(|s| s.to_string()).collect(),
            allowed_hosts: None,
            display_handle: None,
            public_bio: None,
            public_since: None,
            witness: None,
        }
    }

    fn the_only_project(f: &WatcherFixture) -> crate::daemon::policy::ProjectEntry {
        let policy = f.shared.policy.lock().unwrap();
        assert_eq!(policy.projects.len(), 1);
        policy.projects.values().next().unwrap().clone()
    }

    /// R6, through the watcher. A grant is baselined on the first pass, then
    /// a change that widens what leaves -- here the scopes gaining
    /// `model_training` -- voids it: the project asks first, a new session is
    /// not approved on the contributor's behalf, and the void is recorded.
    #[tokio::test]
    async fn widening_the_terms_voids_the_grant_and_stops_new_approvals() {
        let f = WatcherFixture::new();
        f.shared
            .store
            .save_config(&grant_test_cfg(&["debugging_evaluation"]))
            .unwrap();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.set_mode("proj", ProjectMode::AutoUpload);

        let first = f.settle(Utc::now() + chrono::Duration::hours(30)).await;
        assert_eq!(first.auto_ready, 1, "{first:?}");
        assert!(the_only_project(&f).armed_under.is_some(), "baselined");

        f.shared
            .store
            .save_config(&grant_test_cfg(&["debugging_evaluation", "model_training"]))
            .unwrap();
        f.write_session("proj", "22222222-2222-2222-2222-222222222222", 0);
        let second = f.settle(Utc::now() + chrono::Duration::hours(31)).await;

        assert_eq!(second.auto_ready, 0, "{second:?}");
        let project = the_only_project(&f);
        assert_eq!(
            project.mode,
            ProjectMode::NotifyOnly,
            "the project asks first"
        );
        assert!(project.armed_under.is_none());
        let audit = crate::daemon::audit::load(&f.shared.store).unwrap();
        let voided = audit
            .iter()
            .find(|e| e.action == "auto-upload-voided")
            .expect("the void is recorded");
        assert_eq!(voided.detail.as_deref(), Some("scopes-widened"));

        // And the contributor is told, not only the audit: the notice is on
        // `status` for every shell, and survives a restart.
        let status = f.shared.status_value();
        let voids = status["grant_voids"].as_array().expect("grant_voids");
        assert_eq!(voids.len(), 1, "{voids:?}");
        assert_eq!(voids[0]["kind"], "project");
        assert_eq!(voids[0]["reasons"], serde_json::json!(["scopes-widened"]));
        let persisted = crate::daemon::policy::ProjectPolicy::load(&f.shared.store).unwrap();
        assert_eq!(persisted.grant_voids.len(), 1, "saved with the void");
    }

    /// #1208, owner decision: an "Automatic" override is a grant, so
    /// R6 reaches it through the watcher. Set over the socket under one set
    /// of scopes, then widened: the override is cleared, the folder it armed
    /// no longer approves a new session on the contributor's behalf, and the
    /// void is on `status`, in the audit (label-only) and announced.
    #[tokio::test]
    async fn widening_the_terms_voids_an_auto_override_through_the_watcher() {
        let f = WatcherFixture::new();
        f.shared
            .store
            .save_config(&grant_test_cfg(&["debugging_evaluation"]))
            .unwrap();
        let resp = super::super::ipc::handle_request(
            &f.shared,
            &super::super::ipc::Request {
                id: 1,
                method: "set_contribution_override".to_string(),
                params: serde_json::json!({"mode": "auto_upload", "confirm": true}),
            },
        );
        assert!(resp.error.is_none(), "{:?}", resp.error);
        // A pass records what is on disk at the override (nothing), so a
        // session that appears after it goes unattended.
        f.settle(at("2030-01-01T00:00:00Z")).await;
        f.write_fresh_session("proj", "11111111-1111-1111-1111-111111111111")
            .await;
        let first = f.settle(at("2030-01-02T00:00:00Z")).await;
        assert!(
            f.shared
                .policy
                .lock()
                .unwrap()
                .contribution_override
                .is_some()
        );
        assert_eq!(first.auto_ready, 1, "the override armed it: {first:?}");

        f.shared
            .store
            .save_config(&grant_test_cfg(&["debugging_evaluation", "model_training"]))
            .unwrap();
        let mut rx = f.shared.events.subscribe();
        f.write_fresh_session("proj", "22222222-2222-2222-2222-222222222222")
            .await;
        let second = f.settle(at("2030-01-03T00:00:00Z")).await;

        assert_eq!(second.auto_ready, 0, "{second:?}");
        let key = project_key_for(Some(&abs("Users/testuser/code/proj")));
        {
            let policy = f.shared.policy.lock().unwrap();
            assert!(policy.contribution_override.is_none(), "cleared");
            assert_ne!(policy.resolve(&key), ProjectMode::AutoUpload);
        }
        let audit = crate::daemon::audit::load(&f.shared.store).unwrap();
        let voided = audit
            .iter()
            .find(|e| e.action == "contribution-override-voided")
            .expect("the void is recorded");
        assert_eq!(voided.detail.as_deref(), Some("scopes-widened"));
        assert_eq!(voided.project_label, None, "label-only, no folder");
        let status = f.shared.status_value();
        assert!(status["contribution_override"].is_null());
        let voids = status["grant_voids"].as_array().expect("grant_voids");
        assert_eq!(voids.len(), 1, "{voids:?}");
        assert_eq!(voids[0]["kind"], "contribution_override");
        assert!(voids[0]["project_id"].is_null());
        let mut events = Vec::new();
        while let Ok(event) = rx.try_recv() {
            events.push(event.event);
        }
        assert!(
            events
                .iter()
                .any(|e| e == super::super::ipc::EVENT_STATUS_CHANGED),
            "{events:?}"
        );
    }

    /// Arm and baseline a project under `cfg`, apply `widen`, run a pass,
    /// and require that the grant was voided with `label`.
    async fn assert_widening_voids(
        cfg: crate::config::ContributorConfig,
        widen: impl FnOnce(&WatcherFixture),
        label: &str,
    ) {
        let f = WatcherFixture::new();
        f.shared.store.save_config(&cfg).unwrap();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.set_mode("proj", ProjectMode::AutoUpload);
        f.settle(Utc::now() + chrono::Duration::hours(30)).await;
        assert!(the_only_project(&f).armed_under.is_some(), "baselined");

        widen(&f);
        f.write_session("proj", "22222222-2222-2222-2222-222222222222", 0);
        f.settle(Utc::now() + chrono::Duration::hours(31)).await;

        let project = the_only_project(&f);
        assert_eq!(project.mode, ProjectMode::NotifyOnly, "{label}");
        assert!(project.armed_under.is_none(), "{label}");
        let audit = crate::daemon::audit::load(&f.shared.store).unwrap();
        let voided = audit
            .iter()
            .find(|e| e.action == "auto-upload-voided")
            .unwrap_or_else(|| panic!("{label}: the void is recorded"));
        assert_eq!(voided.detail.as_deref(), Some(label));
    }

    /// Turning attested bodies on sends trace bodies to a party that did not
    /// see them when the project was armed.
    #[tokio::test]
    async fn turning_attested_bodies_on_voids_the_grant() {
        assert_widening_voids(
            grant_test_cfg(&["debugging_evaluation"]),
            |f| f.shared.settings.lock().unwrap().ironwire_attested_bodies = true,
            crate::daemon::grant_terms::VOID_ATTESTED_BODIES,
        )
        .await;
    }

    /// Pointing the client at a different witness changes who vouches for
    /// what leaves.
    #[tokio::test]
    async fn changing_the_witness_voids_the_grant() {
        let witness = |url: &str| crate::config::WitnessSettings {
            admission_evidence: false,
            url: url.to_string(),
            signing_address: "0x0000000000000000000000000000000000000001".to_string(),
            expected_measurements: Vec::new(),
        };
        let mut cfg = grant_test_cfg(&["debugging_evaluation"]);
        cfg.witness = Some(witness("https://witness-a.invalid"));
        let mut moved = cfg.clone();
        moved.witness = Some(witness("https://witness-b.invalid"));
        assert_widening_voids(
            cfg,
            move |f| f.shared.store.save_config(&moved).unwrap(),
            crate::daemon::grant_terms::VOID_WITNESS,
        )
        .await;
    }

    /// Narrowing is covered by the grant: removing a scope keeps the project
    /// armed and approving.
    #[tokio::test]
    async fn narrowing_the_terms_keeps_the_grant() {
        let f = WatcherFixture::new();
        f.shared
            .store
            .save_config(&grant_test_cfg(&["debugging_evaluation", "benchmark_only"]))
            .unwrap();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.set_mode("proj", ProjectMode::AutoUpload);
        f.settle(Utc::now() + chrono::Duration::hours(30)).await;

        f.shared
            .store
            .save_config(&grant_test_cfg(&["debugging_evaluation"]))
            .unwrap();
        f.write_session("proj", "22222222-2222-2222-2222-222222222222", 0);
        let second = f.settle(Utc::now() + chrono::Duration::hours(31)).await;

        assert_eq!(second.auto_ready, 1, "{second:?}");
        assert_eq!(the_only_project(&f).mode, ProjectMode::AutoUpload);
    }

    /// A pass does not start while the pass lock is held -- which is how
    /// the legacy invite migration keeps every pass off the config, the
    /// device key and the grant terms while it switches them together.
    #[test]
    fn a_pass_waits_while_the_pass_lock_is_held() {
        let f = WatcherFixture::new();
        f.shared
            .store
            .save_config(&grant_test_cfg(&["debugging_evaluation"]))
            .unwrap();
        let finished = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|scope| {
            let held = f.shared.pass_lock.lock().unwrap();
            let pass = scope.spawn(|| {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap()
                    .block_on(tick(&f.shared, Utc::now()))
                    .unwrap();
                finished.store(true, std::sync::atomic::Ordering::SeqCst);
            });
            std::thread::sleep(std::time::Duration::from_millis(300));
            assert!(
                !finished.load(std::sync::atomic::Ordering::SeqCst),
                "a pass ran while the pass lock was held"
            );
            drop(held);
            pass.join().unwrap();
        });
        assert!(finished.load(std::sync::atomic::Ordering::SeqCst));
    }

    fn grant_automatic(f: &WatcherFixture) {
        let req = super::super::ipc::Request {
            id: 1,
            method: "grant_automatic".to_string(),
            // The witness the disclosure screen would have shown: the one
            // configured now.
            params: serde_json::json!({
                "confirmed": true,
                "witness_signing_address": f
                    .shared
                    .store
                    .load_config()
                    .unwrap()
                    .and_then(|cfg| cfg.witness)
                    .map(|w| w.signing_address),
            }),
        };
        let resp = super::super::ipc::handle_request(&f.shared, &req);
        assert!(resp.error.is_none(), "{:?}", resp.error);
    }

    fn mode_of(f: &WatcherFixture, project: &str) -> (ProjectMode, bool) {
        let key = project_key_for(Some(&abs(&format!("Users/testuser/code/{project}"))));
        let policy = f.shared.policy.lock().unwrap();
        (policy.resolve(&key), policy.projects.contains_key(&key))
    }

    fn grant_automatic_with_existing(f: &WatcherFixture) {
        let cfg = f.shared.store.load_config().unwrap().unwrap();
        let response = super::super::ipc::handle_request(
            &f.shared,
            &super::super::ipc::Request {
                id: 1,
                method: "grant_automatic_including_existing".to_string(),
                params: serde_json::json!({
                    "confirmed": true,
                    "witness_signing_address": cfg.witness.map(|w| w.signing_address),
                    "include_existing": true,
                }),
            },
        );
        assert!(response.error.is_none(), "{:?}", response.error);
    }

    #[tokio::test]
    async fn onboarding_automatic_includes_existing_eligible_sessions_except_ignored_folders() {
        let f = WatcherFixture::new();
        f.shared
            .store
            .save_config(&grant_test_cfg(&["debugging_evaluation"]))
            .unwrap();
        f.write_session("old", "11111111-1111-1111-1111-111111111111", 0);
        f.write_session("ask", "22222222-2222-2222-2222-222222222222", 0);
        f.write_session("never", "33333333-3333-3333-3333-333333333333", 0);
        {
            let mut policy = f.shared.policy.lock().unwrap();
            for (project, mode) in [
                ("ask", ProjectMode::NotifyOnly),
                ("never", ProjectMode::Ignore),
            ] {
                let key = project_key_for(Some(&abs(&format!("Users/testuser/code/{project}"))));
                policy.set_mode(&key, mode, Utc::now()).unwrap();
            }
            policy
                .set_contribution_override(ProjectMode::NotifyOnly, Utc::now(), None)
                .unwrap();
        }
        // Already queued history must be promoted too, not only a fresh discovery.
        f.settle(Utc::now() + chrono::Duration::hours(29)).await;
        grant_automatic_with_existing(&f);
        let after = tick(&f.shared, Utc::now() + chrono::Duration::hours(30))
            .await
            .unwrap();
        assert_eq!(mode_of(&f, "old"), (ProjectMode::AutoUpload, true));
        assert_eq!(mode_of(&f, "ask"), (ProjectMode::AutoUpload, true));
        assert_eq!(mode_of(&f, "never"), (ProjectMode::Ignore, true));
        assert_eq!(after.auto_ready, 2, "{after:?}");
        f.write_session("new", "44444444-4444-4444-4444-444444444444", 0);
        f.settle(Utc::now() + chrono::Duration::hours(31)).await;
        assert_eq!(mode_of(&f, "new"), (ProjectMode::AutoUpload, true));
        let reloaded = crate::daemon::policy::ProjectPolicy::load(&f.shared.store).unwrap();
        assert_eq!(reloaded, *f.shared.policy.lock().unwrap());
    }

    #[tokio::test]
    async fn onboarding_existing_opt_in_covers_a_watched_source_connected_later() {
        let f = WatcherFixture::new();
        f.shared
            .store
            .save_config(&grant_test_cfg(&["debugging_evaluation"]))
            .unwrap();
        f.write_session("old", "11111111-1111-1111-1111-111111111111", 0);
        let watch = f.shared.settings.lock().unwrap().claude_source.clone();
        f.shared.settings.lock().unwrap().claude_source =
            Some(crate::daemon::settings::SourceDeclaration::Off);
        grant_automatic_with_existing(&f);
        f.settle(Utc::now() + chrono::Duration::hours(30)).await;
        f.shared.settings.lock().unwrap().claude_source = watch;
        let after = f.settle(Utc::now() + chrono::Duration::hours(31)).await;
        assert_eq!(after.auto_ready, 1, "{after:?}");
        assert_eq!(mode_of(&f, "old"), (ProjectMode::AutoUpload, true));
    }

    #[tokio::test]
    async fn onboarding_existing_grant_supersedes_global_modes_but_keeps_folder_exclusions() {
        for mode in [
            ProjectMode::NotifyOnly,
            ProjectMode::Ignore,
            ProjectMode::AutoUpload,
        ] {
            let f = WatcherFixture::new();
            let cfg = grant_test_cfg(&["debugging_evaluation"]);
            f.shared.store.save_config(&cfg).unwrap();
            f.write_session("old", "11111111-1111-1111-1111-111111111111", 0);
            f.write_session("never", "22222222-2222-2222-2222-222222222222", 0);
            {
                let mut policy = f.shared.policy.lock().unwrap();
                let key = project_key_for(Some(&abs("Users/testuser/code/never")));
                policy
                    .set_mode(&key, ProjectMode::Ignore, Utc::now())
                    .unwrap();
                policy
                    .set_contribution_override(
                        mode,
                        Utc::now(),
                        Some((
                            crate::daemon::grant_terms::GrantTerms::in_force_for(&f.shared, &cfg),
                            crate::daemon::arming_wording::grant_arming_claim(
                                crate::daemon::automatic_gate::disclosure(Some(&cfg)),
                            ),
                        )),
                    )
                    .unwrap();
            }
            grant_automatic_with_existing(&f);
            assert!(
                f.shared
                    .policy
                    .lock()
                    .unwrap()
                    .contribution_override
                    .is_none()
            );
            let after = f.settle(Utc::now() + chrono::Duration::hours(30)).await;
            assert_eq!(after.auto_ready, 1, "prior global {mode:?}: {after:?}");
            assert_eq!(mode_of(&f, "never"), (ProjectMode::Ignore, true));
        }
    }

    #[tokio::test]
    async fn automatic_history_fills_a_bounded_queue_with_older_sources_first() {
        let f = WatcherFixture::new();
        f.shared
            .store
            .save_config(&grant_test_cfg(&["debugging_evaluation"]))
            .unwrap();
        f.set_max_queue_entries(1);
        let newer = f.write_session("a-newer", "11111111-1111-1111-1111-111111111111", 0);
        let older = f.write_session("z-older", "22222222-2222-2222-2222-222222222222", 0);
        for (path, instant) in [
            (&older, at("2026-08-01T00:00:00Z")),
            (&newer, at("2026-09-01T00:00:00Z")),
        ] {
            std::fs::OpenOptions::new()
                .write(true)
                .open(path)
                .unwrap()
                .set_modified(
                    std::time::UNIX_EPOCH
                        + std::time::Duration::from_secs(instant.timestamp() as u64),
                )
                .unwrap();
        }
        grant_automatic_with_existing(&f);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        let entries = live_entries(&f);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].path, older);
        assert_eq!(entries[0].state, QueueState::Approved);
    }

    #[tokio::test]
    async fn onboarding_existing_grant_expands_old_automatic_from_now_history() {
        let f = WatcherFixture::new();
        f.shared
            .store
            .save_config(&grant_test_cfg(&["debugging_evaluation"]))
            .unwrap();
        let path = f.write_session("old", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(Utc::now() + chrono::Duration::hours(29)).await;
        arm_via_ipc(&f, "old", Some(false));
        f.settle(Utc::now() + chrono::Duration::hours(30)).await;
        assert_eq!(state_at(&f, &path), (QueueState::Pending, false));
        grant_automatic_with_existing(&f);
        f.settle(Utc::now() + chrono::Duration::hours(31)).await;
        assert_eq!(state_at(&f, &path), (QueueState::Approved, true));
    }

    /// Owner decision 2026-10-29 (Ron's staging report): Ask is offered on
    /// every real folder under the include-existing grant, beside Automatic
    /// and Never. The unknown bucket keeps its own two.
    #[tokio::test]
    async fn onboarding_broad_grant_offers_ask_and_refuses_only_a_from_now_arming() {
        let f = WatcherFixture::new();
        f.shared
            .store
            .save_config(&grant_test_cfg(&["debugging_evaluation"]))
            .unwrap();
        f.write_session("old", "11111111-1111-1111-1111-111111111111", 0);
        f.write_session_with_cwd(
            "no-cwd",
            "relative/dir",
            "22222222-2222-2222-2222-222222222222",
        );
        grant_automatic_with_existing(&f);
        f.settle(Utc::now() + chrono::Duration::hours(30)).await;
        let key = project_key_for(Some(&abs("Users/testuser/code/old")));
        let listed = ipc_call(
            &f,
            "list_projects",
            serde_json::json!({"include_found": true}),
        )
        .result
        .unwrap();
        let rows = listed["projects"].as_array().unwrap();
        let id = crate::daemon::policy::project_id_for(&key);
        let row = rows.iter().find(|row| row["project_id"] == id).unwrap();
        assert_eq!(
            row["offerable_modes"],
            serde_json::json!(["notify_only", "auto_upload", "ignore"])
        );
        let unknown_id =
            crate::daemon::policy::project_id_for(crate::daemon::policy::UNKNOWN_PROJECT_KEY);
        let unknown = rows
            .iter()
            .find(|row| row["project_id"] == unknown_id)
            .unwrap_or_else(|| panic!("no unknown bucket row in {rows:?}"));
        assert_eq!(
            unknown["offerable_modes"],
            serde_json::json!(["notify_only", "ignore"])
        );
        let before = f.shared.policy.lock().unwrap().clone();
        assert!(
            ipc_call(
                &f,
                "set_project_mode",
                serde_json::json!({"project_id": id, "mode": "auto_upload", "include_backlog": false}),
            )
            .error
            .is_some()
        );
        assert_eq!(*f.shared.policy.lock().unwrap(), before);
        // Re-sending Automatic must not introduce a new history hold.
        assert!(
            ipc_call(
                &f,
                "set_project_mode",
                serde_json::json!({"project_id": id, "mode": "auto_upload"})
            )
            .error
            .is_none()
        );
        assert!(
            !f.shared
                .policy
                .lock()
                .unwrap()
                .waits_for_a_person_at_send(&key, &f.claude_root.join("unused").to_string_lossy())
        );
        assert!(
            ipc_call(
                &f,
                "set_project_mode",
                serde_json::json!({"project_id": id, "mode": "ignore"})
            )
            .error
            .is_none()
        );
        assert_eq!(mode_of(&f, "old"), (ProjectMode::Ignore, true));
    }

    /// A folder set to Ask after the include-existing grant is an exception
    /// to it: what it had approved unattended goes back to waiting, its new
    /// sessions wait for a person, and every other folder under the grant
    /// stays automatic. Setting it back to Automatic resumes, backlog
    /// included, as the grant's own arming did.
    #[tokio::test]
    async fn a_folder_set_to_ask_under_the_broad_grant_waits_while_the_rest_stay_automatic() {
        let f = WatcherFixture::new();
        f.shared
            .store
            .save_config(&grant_test_cfg(&["debugging_evaluation"]))
            .unwrap();
        let old_ask = f.write_session("ask", "11111111-1111-1111-1111-111111111111", 0);
        let old_auto = f.write_session("auto", "22222222-2222-2222-2222-222222222222", 0);
        grant_automatic_with_existing(&f);
        f.settle(Utc::now() + chrono::Duration::hours(30)).await;
        assert_eq!(state_at(&f, &old_ask), (QueueState::Approved, true));
        assert_eq!(state_at(&f, &old_auto), (QueueState::Approved, true));

        let key = project_key_for(Some(&abs("Users/testuser/code/ask")));
        let id = crate::daemon::policy::project_id_for(&key);
        let set = ipc_call(
            &f,
            "set_project_mode",
            serde_json::json!({"project_id": id, "mode": "notify_only"}),
        );
        assert!(set.error.is_none(), "{:?}", set.error);
        assert_eq!(set.result.unwrap()["retracted"], 1);
        assert_eq!(state_at(&f, &old_ask).0, QueueState::Pending);

        let new_ask = f.write_session("ask", "33333333-3333-3333-3333-333333333333", 0);
        let new_auto = f.write_session("auto", "44444444-4444-4444-4444-444444444444", 0);
        f.settle(Utc::now() + chrono::Duration::hours(31)).await;
        assert_eq!(mode_of(&f, "ask"), (ProjectMode::NotifyOnly, true));
        assert_eq!(state_at(&f, &old_ask), (QueueState::Pending, false));
        assert_eq!(state_at(&f, &new_ask), (QueueState::Pending, false));
        assert_eq!(state_at(&f, &new_auto), (QueueState::Approved, true));
        assert!(
            f.shared
                .policy
                .lock()
                .unwrap()
                .includes_existing_automatically()
        );
        let status = ipc_call(&f, "status", serde_json::json!({}))
            .result
            .unwrap();
        assert_eq!(status["decisions_owed"], 2, "{status}");

        let set = ipc_call(
            &f,
            "set_project_mode",
            serde_json::json!({"project_id": id, "mode": "auto_upload"}),
        );
        assert!(set.error.is_none(), "{:?}", set.error);
        assert_eq!(set.result.unwrap()["from_now"], false);
        f.settle(Utc::now() + chrono::Duration::hours(32)).await;
        assert_eq!(mode_of(&f, "ask"), (ProjectMode::AutoUpload, true));
        assert_eq!(state_at(&f, &old_ask), (QueueState::Approved, true));
        assert_eq!(state_at(&f, &new_ask), (QueueState::Approved, true));
    }

    /// The `list_projects` row for `project` (a folder under the fixture's
    /// code directory) in `listed`.
    fn listed_row(listed: &serde_json::Value, project: &str) -> serde_json::Value {
        let key = project_key_for(Some(&abs(&format!("Users/testuser/code/{project}"))));
        let id = crate::daemon::policy::project_id_for(&key);
        listed["projects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["project_id"] == id)
            .unwrap_or_else(|| panic!("no row for {project} in {listed}"))
            .clone()
    }

    /// Finding 2 on #1747: under the include-existing grant a folder the
    /// grant will arm on its next pass -- one set to Ask before the grant,
    /// one with a session queued before it, one only found on disk -- lists
    /// as the mode the daemon will apply, Automatic, not as Ask. Its
    /// sessions are then approved unattended, as the row said. The pill's
    /// roll-up reads the same value, so it says Automatic, not Mixed.
    #[tokio::test]
    async fn a_folder_the_broad_grant_will_arm_lists_as_automatic() {
        let f = WatcherFixture::new();
        f.shared
            .store
            .save_config(&grant_test_cfg(&["debugging_evaluation"]))
            .unwrap();
        let queued = f.write_session("queued", "11111111-1111-1111-1111-111111111111", 0);
        let pre = f.write_session("pre", "22222222-2222-2222-2222-222222222222", 0);
        {
            let mut policy = f.shared.policy.lock().unwrap();
            let key = project_key_for(Some(&abs("Users/testuser/code/pre")));
            policy
                .set_mode(&key, ProjectMode::NotifyOnly, Utc::now())
                .unwrap();
        }
        f.settle(Utc::now() + chrono::Duration::hours(29)).await;
        assert_eq!(state_at(&f, &queued), (QueueState::Pending, false));
        grant_automatic_with_existing(&f);
        let found = f.write_session("found", "33333333-3333-3333-3333-333333333333", 0);

        let listed = ipc_ok(
            &f,
            "list_projects",
            serde_json::json!({"include_found": true}),
        );
        for (project, configured) in [("pre", true), ("queued", false), ("found", false)] {
            let row = listed_row(&listed, project);
            assert_eq!(row["configured"], configured, "{project}: {row}");
            assert_eq!(row["mode"], "auto_upload", "{project}: {row}");
            assert_eq!(row["folder_mode"], "auto_upload", "{project}: {row}");
        }
        let status = ipc_ok(&f, "status", serde_json::json!({}));
        assert_eq!(status["contribution_mode"], "auto_upload", "{status}");

        f.settle(Utc::now() + chrono::Duration::hours(30)).await;
        for path in [&queued, &pre, &found] {
            assert_eq!(state_at(&f, path), (QueueState::Approved, true), "{path:?}");
        }
    }

    /// Every row that reads `auto_upload` carries the K6
    /// `automatic_disclosure` and `from_now`, which macOS and Tauri need to
    /// draw what an Automatic folder's sessions have removed -- a discovered
    /// or found row the grant will arm as much as a configured one.
    #[tokio::test]
    async fn a_grant_armed_unconfigured_row_carries_the_automatic_disclosure() {
        let f = WatcherFixture::new();
        f.shared
            .store
            .save_config(&grant_test_cfg(&["debugging_evaluation"]))
            .unwrap();
        grant_automatic_with_existing(&f);
        f.write_session("found", "11111111-1111-1111-1111-111111111111", 0);
        let listed = ipc_ok(
            &f,
            "list_projects",
            serde_json::json!({"include_found": true}),
        );
        let row = listed_row(&listed, "found");
        assert_eq!(row["configured"], false, "{row}");
        assert_eq!(row["mode"], "auto_upload", "{row}");
        assert!(row.get("automatic_disclosure").is_some(), "{row}");
        assert_eq!(row["from_now"], false, "{row}");
    }

    /// `list_past_sessions` reports the folder's rule as `list_projects`
    /// does: a folder the include-existing grant will arm is
    /// `auto_upload`, not the `notify_only` it has no entry for.
    #[tokio::test]
    async fn past_sessions_report_the_mode_the_broad_grant_will_apply() {
        let f = WatcherFixture::new();
        f.shared
            .store
            .save_config(&grant_test_cfg(&["debugging_evaluation"]))
            .unwrap();
        grant_automatic_with_existing(&f);
        f.write_session("found", "11111111-1111-1111-1111-111111111111", 0);
        let listed = ipc_ok(
            &f,
            "list_projects",
            serde_json::json!({"include_found": true}),
        );
        let row = listed_row(&listed, "found");
        assert_eq!(row["mode"], "auto_upload", "{row}");
        let past = ipc_ok(
            &f,
            "list_past_sessions",
            serde_json::json!({"project_id": row["project_id"]}),
        );
        assert_eq!(past["project_mode"], "auto_upload", "{past}");
    }

    /// On such a row, picking Ask differs from the mode shown, so a shell
    /// sends it, and it makes the folder an exception to the grant: its
    /// session waits for a person and the row then reads Ask.
    #[tokio::test]
    async fn picking_ask_on_a_folder_the_broad_grant_will_arm_makes_the_exception() {
        let f = WatcherFixture::new();
        f.shared
            .store
            .save_config(&grant_test_cfg(&["debugging_evaluation"]))
            .unwrap();
        grant_automatic_with_existing(&f);
        let path = f.write_session("found", "11111111-1111-1111-1111-111111111111", 0);
        let listed = ipc_ok(
            &f,
            "list_projects",
            serde_json::json!({"include_found": true}),
        );
        let row = listed_row(&listed, "found");
        assert_eq!(row["mode"], "auto_upload", "{row}");

        ipc_ok(
            &f,
            "set_project_mode",
            serde_json::json!({"project_id": row["project_id"], "mode": "notify_only"}),
        );
        f.settle(Utc::now() + chrono::Duration::hours(30)).await;
        assert_eq!(state_at(&f, &path), (QueueState::Pending, false));
        assert_eq!(mode_of(&f, "found"), (ProjectMode::NotifyOnly, true));
        let listed = ipc_ok(&f, "list_projects", serde_json::json!({}));
        let row = listed_row(&listed, "found");
        assert_eq!(row["mode"], "notify_only", "{row}");
        assert_eq!(row["folder_mode"], "notify_only", "{row}");
    }

    /// What the grant does not arm still lists as itself under it: Never
    /// reads Never, an Ask set after the grant reads Ask, and the unknown
    /// bucket reads Ask and is never armed. One Ask exception is enough for
    /// the pill to read Mixed.
    #[tokio::test]
    async fn under_the_broad_grant_never_a_later_ask_and_the_unknown_bucket_list_as_themselves() {
        let f = WatcherFixture::new();
        f.shared
            .store
            .save_config(&grant_test_cfg(&["debugging_evaluation"]))
            .unwrap();
        f.write_session("never", "11111111-1111-1111-1111-111111111111", 0);
        f.write_session("post", "22222222-2222-2222-2222-222222222222", 0);
        f.write_session("auto", "33333333-3333-3333-3333-333333333333", 0);
        f.write_session_with_cwd(
            "no-cwd",
            "relative/dir",
            "44444444-4444-4444-4444-444444444444",
        );
        {
            let mut policy = f.shared.policy.lock().unwrap();
            let key = project_key_for(Some(&abs("Users/testuser/code/never")));
            policy
                .set_mode(&key, ProjectMode::Ignore, Utc::now())
                .unwrap();
        }
        grant_automatic_with_existing(&f);
        {
            let mut policy = f.shared.policy.lock().unwrap();
            let key = project_key_for(Some(&abs("Users/testuser/code/post")));
            policy
                .set_mode(&key, ProjectMode::NotifyOnly, Utc::now())
                .unwrap();
        }
        let listed = ipc_ok(
            &f,
            "list_projects",
            serde_json::json!({"include_found": true}),
        );
        for (project, mode) in [
            ("never", "ignore"),
            ("post", "notify_only"),
            ("auto", "auto_upload"),
        ] {
            let row = listed_row(&listed, project);
            assert_eq!(row["mode"], mode, "{project}: {row}");
            assert_eq!(row["folder_mode"], mode, "{project}: {row}");
        }
        f.settle(Utc::now() + chrono::Duration::hours(30)).await;
        let listed = ipc_ok(&f, "list_projects", serde_json::json!({}));
        let unknown_id =
            crate::daemon::policy::project_id_for(crate::daemon::policy::UNKNOWN_PROJECT_KEY);
        let unknown = listed["projects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["project_id"] == unknown_id)
            .unwrap_or_else(|| panic!("no unknown bucket row in {listed}"))
            .clone();
        assert_eq!(unknown["mode"], "notify_only", "{unknown}");
        assert_eq!(unknown["folder_mode"], "notify_only", "{unknown}");
        assert_eq!(
            mode_of(&f, "post"),
            (ProjectMode::NotifyOnly, true),
            "a later Ask is never armed"
        );
        let status = ipc_ok(&f, "status", serde_json::json!({}));
        assert_eq!(status["contribution_mode"], "mixed", "{status}");
    }

    #[tokio::test]
    async fn malformed_existing_opt_in_preserves_the_grant_and_policy() {
        let f = WatcherFixture::new();
        f.shared
            .store
            .save_config(&grant_test_cfg(&["debugging_evaluation"]))
            .unwrap();
        grant_automatic(&f);
        let before = f.shared.policy.lock().unwrap().clone();
        for invalid in [
            serde_json::json!("true"),
            serde_json::json!(1),
            serde_json::Value::Null,
        ] {
            let response = super::super::ipc::handle_request(
                &f.shared,
                &super::super::ipc::Request {
                    id: 1,
                    method: "grant_automatic_including_existing".to_string(),
                    params: serde_json::json!({"confirmed": true, "witness_signing_address": null, "include_existing": invalid}),
                },
            );
            assert!(response.error.is_some(), "malformed scope must be refused");
            assert_eq!(*f.shared.policy.lock().unwrap(), before);
        }
    }

    #[tokio::test]
    async fn a_failed_existing_grant_save_restores_the_entire_policy() {
        let f = WatcherFixture::new();
        f.shared
            .store
            .save_config(&grant_test_cfg(&["debugging_evaluation"]))
            .unwrap();
        grant_automatic(&f);
        f.shared
            .policy
            .lock()
            .unwrap()
            .grant_voids
            .push(crate::daemon::policy::GrantVoidNotice {
                id: 7,
                voided_at: Utc::now(),
                project_key: None,
                reasons: vec!["scopes-widened".to_string()],
                contribution_override: false,
            });
        let before = f.shared.policy.lock().unwrap().clone();
        let policy_path = f
            .shared
            .store
            .daemon_path(crate::config::DAEMON_PROJECTS_FILE);
        std::fs::remove_file(&policy_path).unwrap();
        std::fs::create_dir(&policy_path).unwrap();
        let response = super::super::ipc::handle_request(
            &f.shared,
            &super::super::ipc::Request {
                id: 1,
                method: "grant_automatic_including_existing".to_string(),
                params: serde_json::json!({"confirmed": true, "witness_signing_address": null, "include_existing": true}),
            },
        );
        assert!(response.error.is_some());
        assert_eq!(*f.shared.policy.lock().unwrap(), before);
    }

    /// Settings' sharing choice (owner, 2026-10-30): Automatic keeps the
    /// folders marked Ask with `keep_folder_asks: true`, makes every folder
    /// Automatic with `false`, and "Ask each time" puts the folders the
    /// grant armed back to Ask with `return_folders_to_ask`.
    #[tokio::test]
    async fn the_sharing_choice_keeps_or_clears_folder_asks_and_returns_armed_folders() {
        use crate::daemon::policy::ProjectMode;
        let f = WatcherFixture::new();
        f.shared
            .store
            .save_config(&grant_test_cfg(&["debugging_evaluation"]))
            .unwrap();
        let call = |method: &str, params: serde_json::Value| {
            super::super::ipc::handle_request(
                &f.shared,
                &super::super::ipc::Request {
                    id: 1,
                    method: method.to_string(),
                    params,
                },
            )
        };
        let grant = |keep: serde_json::Value| {
            call(
                "grant_automatic_including_existing",
                serde_json::json!({"confirmed": true, "witness_signing_address": null,
                    "include_existing": true, "keep_folder_asks": keep}),
            )
        };
        let marked = project_key_for(Some(&abs("Users/testuser/code/marked")));
        f.shared
            .policy
            .lock()
            .unwrap()
            .set_mode(&marked, ProjectMode::NotifyOnly, Utc::now())
            .unwrap();

        assert!(grant(serde_json::json!(true)).error.is_none());
        assert!(f.shared.policy.lock().unwrap().asks_despite_grant(&marked));

        assert!(grant(serde_json::json!(false)).error.is_none());
        {
            let policy = f.shared.policy.lock().unwrap();
            assert!(
                !policy.projects.contains_key(&marked),
                "the mark is cleared"
            );
            assert!(!policy.asks_despite_grant(&marked));
        }

        let armed = project_key_for(Some(&abs("Users/testuser/code/armed")));
        {
            let mut policy = f.shared.policy.lock().unwrap();
            policy
                .set_mode(&armed, ProjectMode::AutoUpload, Utc::now())
                .unwrap();
            policy.armed_by_grant.insert(armed.clone());
        }
        let withdrawn = call(
            "withdraw_automatic_grant",
            serde_json::json!({"return_folders_to_ask": true}),
        );
        assert_eq!(withdrawn.result.unwrap()["withdrawn"], true);
        let policy = f.shared.policy.lock().unwrap();
        assert!(policy.automatic_grant.is_none());
        assert_eq!(policy.resolve(&armed), ProjectMode::NotifyOnly);
        drop(policy);

        assert!(grant(serde_json::json!("yes")).error.is_some());
        assert!(
            call(
                "withdraw_automatic_grant",
                serde_json::json!({"return_folders_to_ask": 1})
            )
            .error
            .is_some()
        );
    }

    /// K3: under the Flow 1 grant a project first seen after it is armed,
    /// with an explicit policy entry, the terms it is granted under, and an
    /// audit row. A project already on disk at the grant keeps asking, and
    /// so does its new session.
    #[tokio::test]
    async fn the_grant_arms_projects_discovered_after_it_and_nothing_already_on_disk() {
        let f = WatcherFixture::new();
        f.shared
            .store
            .save_config(&grant_test_cfg(&["debugging_evaluation"]))
            .unwrap();
        f.write_session("old", "11111111-1111-1111-1111-111111111111", 0);
        grant_automatic(&f);

        // The first full pass records what is on disk and arms nothing.
        let first = f.settle(Utc::now() + chrono::Duration::hours(30)).await;
        assert_eq!(first.auto_ready, 0, "{first:?}");
        assert_eq!(mode_of(&f, "old"), (ProjectMode::NotifyOnly, false));

        f.write_session("old", "22222222-2222-2222-2222-222222222222", 0);
        f.write_session("new", "33333333-3333-3333-3333-333333333333", 0);
        let second = f.settle(Utc::now() + chrono::Duration::hours(31)).await;

        assert_eq!(mode_of(&f, "new"), (ProjectMode::AutoUpload, true));
        assert_eq!(
            mode_of(&f, "old"),
            (ProjectMode::NotifyOnly, false),
            "a project on disk at the grant asks, for its new sessions too"
        );
        assert_eq!(second.auto_ready, 1, "{second:?}");
        let key = project_key_for(Some(&abs("Users/testuser/code/new")));
        assert!(
            f.shared.policy.lock().unwrap().projects[&key]
                .armed_under
                .is_some(),
            "armed under recorded terms"
        );
        let audit = crate::daemon::audit::load(&f.shared.store).unwrap();
        assert!(audit.iter().any(|e| e.action == "automatic-granted"));
        let armed: Vec<_> = audit
            .iter()
            .filter(|e| e.action == "armed-by-default")
            .collect();
        assert_eq!(armed.len(), 1);
        assert_eq!(armed[0].project_label.as_deref(), Some("new"));
    }

    /// A trajectory export never arms a folder under the Flow 1 grant: it is
    /// a file somebody added, not a session of an agent store the grant
    /// covers, and the session itself always waits for a person. An export
    /// naming an unrecorded project writes no `armed-by-default` row and
    /// leaves that folder on Ask.
    #[tokio::test]
    async fn a_trajectory_export_does_not_arm_a_folder_under_the_grant() {
        let f = WatcherFixture::new();
        f.shared
            .store
            .save_config(&grant_test_cfg(&["debugging_evaluation"]))
            .unwrap();
        let exports = f._dir.path().join("exports");
        std::fs::create_dir_all(&exports).unwrap();
        f.shared.settings.lock().unwrap().trajectory_source =
            Some(crate::daemon::settings::SourceDeclaration::Watch {
                path: exports.clone(),
            });
        grant_automatic(&f);
        f.settle(Utc::now() + chrono::Duration::hours(30)).await;

        let cwd = abs("Users/testuser/code/exported");
        std::fs::write(
            exports.join("exported.json"),
            serde_json::json!([
                {"role": "meta", "source": "letta", "cwd": cwd},
                {"role": "user", "content": "hello", "timestamp": "2026-08-08T10:00:00Z"},
                {"role": "assistant", "content": "hi", "timestamp": "2026-08-08T10:00:05Z"}
            ])
            .to_string(),
        )
        .unwrap();
        f.settle(Utc::now() + chrono::Duration::hours(31)).await;

        assert_eq!(mode_of(&f, "exported"), (ProjectMode::NotifyOnly, false));
        let audit = crate::daemon::audit::load(&f.shared.store).unwrap();
        assert!(
            !audit.iter().any(|e| e.action == "armed-by-default"),
            "{audit:?}"
        );
        let queue = f.shared.queue.lock().unwrap();
        let export: Vec<_> = queue
            .all()
            .iter()
            .filter(|e| e.source == crate::source::SOURCE_TRAJECTORY)
            .map(|e| e.state)
            .collect();
        assert_eq!(export, vec![QueueState::Pending]);
    }

    /// #1173: the Flow 1 grant arms a newly discovered folder's own mode, but
    /// an "Ask" contribution override still governs it -- the mode in
    /// force is read again after `arm_by_default`, so the new session waits
    /// for a person. Clearing the override leaves the folder armed.
    #[tokio::test]
    async fn an_ask_override_governs_a_folder_the_grant_just_armed() {
        let f = WatcherFixture::new();
        f.shared
            .store
            .save_config(&grant_test_cfg(&["debugging_evaluation"]))
            .unwrap();
        grant_automatic(&f);
        f.settle(Utc::now() + chrono::Duration::hours(30)).await;
        let resp = super::super::ipc::handle_request(
            &f.shared,
            &super::super::ipc::Request {
                id: 1,
                method: "set_contribution_override".to_string(),
                params: serde_json::json!({"mode": "notify_only"}),
            },
        );
        assert!(resp.error.is_none(), "{:?}", resp.error);

        f.write_session("new", "33333333-3333-3333-3333-333333333333", 0);
        let pass = f.settle(Utc::now() + chrono::Duration::hours(31)).await;

        let key = project_key_for(Some(&abs("Users/testuser/code/new")));
        let policy = f.shared.policy.lock().unwrap();
        assert_eq!(
            policy.folder_mode(&key),
            ProjectMode::AutoUpload,
            "the grant armed the folder's own mode"
        );
        assert_eq!(policy.resolve(&key), ProjectMode::NotifyOnly);
        drop(policy);
        assert_eq!(pass.auto_ready, 0, "the override still asks: {pass:?}");
    }

    /// A project the grant arms by default is still an unattended approval,
    /// so it goes through the gate: enforced, the new project is armed (the
    /// grant is the contributor's), but its session waits and is counted as
    /// held. The project on disk at the grant asks, and is not counted.
    #[tokio::test]
    async fn the_enforced_gate_holds_a_session_in_a_project_the_grant_armed() {
        ENFORCE_GATE_FOR_TEST.with(|c| c.set(true));
        let f = WatcherFixture::new();
        // The daemon refuses a grant over an empty scope list, so the grant
        // is given under a chosen scope; narrowing the list to nothing
        // afterwards is what the enforced gate refuses on.
        f.shared
            .store
            .save_config(&grant_test_cfg(&["debugging_evaluation"]))
            .unwrap();
        f.write_session("old", "11111111-1111-1111-1111-111111111111", 0);
        grant_automatic(&f);
        f.shared.store.save_config(&grant_test_cfg(&[])).unwrap();
        f.settle(Utc::now() + chrono::Duration::hours(30)).await;
        f.write_session("old", "22222222-2222-2222-2222-222222222222", 0);
        f.write_session("new", "33333333-3333-3333-3333-333333333333", 0);
        let second = f.settle(Utc::now() + chrono::Duration::hours(31)).await;
        let third = f.settle(Utc::now() + chrono::Duration::hours(32)).await;
        ENFORCE_GATE_FOR_TEST.with(|c| c.set(false));

        assert_eq!(mode_of(&f, "new"), (ProjectMode::AutoUpload, true));
        assert_eq!(second.auto_ready, 0, "{second:?}");
        assert_eq!(second.gate_blocked, Some(1), "{second:?}");
        assert_eq!(third.gate_blocked, Some(1), "{third:?}");
        let queue = f.shared.queue.lock().unwrap();
        assert!(
            queue
                .all()
                .iter()
                .all(|e| e.state == QueueState::Pending && !e.approved_unattended),
            "nothing approved on the contributor's behalf"
        );
    }

    /// K4: a re-grant after logout arms nothing already on disk. Logout
    /// wipes the policy, so a folder set to Never loses that decision; the
    /// re-grant must still count it as on disk and ask, for its new
    /// sessions as well, rather than treat it as newly discovered.
    #[tokio::test]
    async fn a_re_grant_after_logout_arms_nothing_already_on_disk() {
        let f = WatcherFixture::new();
        f.shared
            .store
            .save_config(&grant_test_cfg(&["debugging_evaluation"]))
            .unwrap();
        f.write_session("never", "11111111-1111-1111-1111-111111111111", 0);
        f.set_mode("never", ProjectMode::Ignore);
        f.settle(Utc::now() + chrono::Duration::hours(30)).await;

        // What logout leaves of the policy: nothing.
        *f.shared.policy.lock().unwrap() = crate::daemon::policy::ProjectPolicy::new();
        grant_automatic(&f);
        f.settle(Utc::now() + chrono::Duration::hours(31)).await;
        f.write_session("never", "22222222-2222-2222-2222-222222222222", 0);
        let after = f.settle(Utc::now() + chrono::Duration::hours(32)).await;

        assert_eq!(after.auto_ready, 0, "{after:?}");
        assert_eq!(mode_of(&f, "never"), (ProjectMode::NotifyOnly, false));
    }

    /// A harness connected after the grant -- the normal onboarding order --
    /// is recorded on its first discovery, so its history is on disk rather
    /// than new: nothing in it is armed or sent. (Zaki's reproduction on
    /// #1031.)
    #[tokio::test]
    async fn a_harness_connected_after_the_grant_arms_nothing_already_on_disk() {
        let f = WatcherFixture::new();
        f.shared
            .store
            .save_config(&grant_test_cfg(&["debugging_evaluation"]))
            .unwrap();
        f.write_session("old", "11111111-1111-1111-1111-111111111111", 0);
        let watch = f.shared.settings.lock().unwrap().claude_source.clone();
        f.shared.settings.lock().unwrap().claude_source =
            Some(crate::daemon::settings::SourceDeclaration::Off);
        grant_automatic(&f);
        f.settle(Utc::now() + chrono::Duration::hours(30)).await;
        f.shared.settings.lock().unwrap().claude_source = watch; // connect the harness
        let after = f.settle(Utc::now() + chrono::Duration::hours(31)).await;
        assert_eq!(
            (after.auto_ready, mode_of(&f, "old")),
            (0, (ProjectMode::NotifyOnly, false)),
            "{after:?}"
        );

        // And a project genuinely new since then is still armed.
        f.write_session("new", "22222222-2222-2222-2222-222222222222", 0);
        f.settle(Utc::now() + chrono::Duration::hours(32)).await;
        assert_eq!(mode_of(&f, "new"), (ProjectMode::AutoUpload, true));
    }

    /// A session on disk at the grant is not approved unattended when it
    /// comes to read as a project the grant armed later. (Zaki's second
    /// reproduction on #1031: the session's first cwd changes.)
    #[tokio::test]
    async fn a_pre_grant_session_is_not_sent_under_a_project_the_grant_armed() {
        let f = WatcherFixture::new();
        f.shared
            .store
            .save_config(&grant_test_cfg(&["debugging_evaluation"]))
            .unwrap();
        let pre = f.write_session("old", "11111111-1111-1111-1111-111111111111", 0);
        grant_automatic(&f);
        f.settle(Utc::now() + chrono::Duration::hours(30)).await;

        f.write_session_with_cwd(
            "-Users-testuser-code-old",
            &abs("Users/testuser/code/new"),
            "11111111-1111-1111-1111-111111111111",
        );
        f.write_session("new", "33333333-3333-3333-3333-333333333333", 0);
        for h in 31..35 {
            f.settle(Utc::now() + chrono::Duration::hours(h)).await;
        }

        assert_eq!(mode_of(&f, "new"), (ProjectMode::AutoUpload, true));
        let queue = f.shared.queue.lock().unwrap();
        for e in queue.all().iter().filter(|e| e.path == pre) {
            assert_ne!(
                e.state,
                QueueState::Approved,
                "a session on disk at the grant was approved unattended under {}",
                e.project_key
            );
        }
        assert!(
            queue
                .all()
                .iter()
                .any(|e| e.path != pre && e.state == QueueState::Approved),
            "the new session is approved"
        );
    }

    /// A pass records each source under the root it discovered, not under
    /// whatever root the settings name by the time the pass reads them. A
    /// harness re-rooted between the two reads must not have root A's listing
    /// recorded as root B's: root B's history would then read as already
    /// recorded, and its pre-grant sessions as new.
    #[tokio::test]
    async fn a_root_changed_mid_pass_is_not_recorded_under_the_new_root() {
        let mut f = WatcherFixture::new();
        f.shared
            .store
            .save_config(&grant_test_cfg(&["debugging_evaluation"]))
            .unwrap();
        f.write_session("a-old", "11111111-1111-1111-1111-111111111111", 0);
        let root_a = f.claude_root.clone();
        let root_b = f._dir.path().join("projects-b");
        f.claude_root = root_b.clone();
        let pre_b = f.write_session("b-old", "22222222-2222-2222-2222-222222222222", 0);
        f.claude_root = root_a;
        grant_automatic(&f);
        f.settle(Utc::now() + chrono::Duration::hours(30)).await;

        // The pass's sources come from one read of the settings; the harness
        // is re-rooted before the pass reads them again.
        let (max_queue_entries, roots_a) = {
            let s = f.shared.settings.lock().unwrap();
            (s.max_queue_entries, s.source_roots(&f.shared.store))
        };
        f.shared.settings.lock().unwrap().claude_source =
            Some(crate::daemon::settings::SourceDeclaration::Watch {
                path: root_b.clone(),
            });
        tick_over(
            &f.shared,
            Utc::now() + chrono::Duration::hours(31),
            all_sources(&roots_a),
            &roots_a,
            max_queue_entries,
        )
        .unwrap();
        for h in 32..36 {
            f.settle(Utc::now() + chrono::Duration::hours(h)).await;
        }

        assert_eq!(
            mode_of(&f, "b-old"),
            (ProjectMode::NotifyOnly, false),
            "root B's pre-grant project was armed"
        );
        let queue = f.shared.queue.lock().unwrap();
        for e in queue.all().iter().filter(|e| e.path == pre_b) {
            assert_ne!(
                e.state,
                QueueState::Approved,
                "a session on disk at the grant under root B was approved unattended"
            );
        }
    }

    /// Owner decision 2026-11-18, "Carry the grant over": a declared tool
    /// home and the store inside it are one source for the automatic grant.
    /// A Claude Code home with no `projects` folder yet is read as it is, and
    /// the grant records it there; once Claude Code makes the store, the
    /// home is read at the store, and sessions written there after the grant
    /// arm as any new session would. What was on disk at the grant still
    /// does not: its project stays Ask, and its session is never approved
    /// unattended (`include_existing` is false here).
    #[tokio::test]
    async fn a_grant_recorded_at_a_tool_home_carries_over_to_its_store() {
        let mut f = WatcherFixture::new();
        f.shared
            .store
            .save_config(&grant_test_cfg(&["debugging_evaluation"]))
            .unwrap();
        let home = f._dir.path().join("claude-home");
        std::fs::create_dir_all(&home).unwrap();
        f.claude_root = home.clone();
        let pre = f.write_session("old", "11111111-1111-1111-1111-111111111111", 0);
        f.shared.settings.lock().unwrap().claude_source =
            Some(crate::daemon::settings::SourceDeclaration::Watch { path: home.clone() });
        grant_automatic(&f);
        f.settle(Utc::now() + chrono::Duration::hours(30)).await;
        assert_eq!(mode_of(&f, "old"), (ProjectMode::NotifyOnly, false));

        // Claude Code makes its store, and writes there after the grant.
        f.claude_root = home.join("projects");
        let new = f.write_session("new", "22222222-2222-2222-2222-222222222222", 0);
        let old_later = f.write_session("old", "33333333-3333-3333-3333-333333333333", 0);
        for h in 31..35 {
            f.settle(Utc::now() + chrono::Duration::hours(h)).await;
        }

        assert_eq!(
            mode_of(&f, "new"),
            (ProjectMode::AutoUpload, true),
            "a project new in the store after the grant was not armed"
        );
        assert_eq!(
            mode_of(&f, "old"),
            (ProjectMode::NotifyOnly, false),
            "a project on disk at the grant was armed"
        );
        let queue = f.shared.queue.lock().unwrap();
        assert!(
            queue
                .all()
                .iter()
                .any(|e| e.path == new && e.state == QueueState::Approved),
            "the store's new session is approved"
        );
        for e in queue
            .all()
            .iter()
            .filter(|e| e.path == pre || e.path == old_later)
        {
            assert_ne!(
                e.state,
                QueueState::Approved,
                "a session of a project on disk at the grant was approved unattended"
            );
        }
    }

    /// The carry-over is only for a store that did not exist when the home
    /// was recorded. A `projects` link is not a store (`declared_store`
    /// never follows one), so the home is read as it is; when a real store
    /// replaces the link, nothing says its sessions were written after the
    /// grant, and it is recorded afresh: nothing in it arms.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_store_that_was_a_link_at_the_grant_is_recorded_afresh() {
        let mut f = WatcherFixture::new();
        f.shared
            .store
            .save_config(&grant_test_cfg(&["debugging_evaluation"]))
            .unwrap();
        let home = f._dir.path().join("claude-home");
        let elsewhere = f._dir.path().join("elsewhere");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::os::unix::fs::symlink(&elsewhere, home.join("projects")).unwrap();
        f.shared.settings.lock().unwrap().claude_source =
            Some(crate::daemon::settings::SourceDeclaration::Watch { path: home.clone() });
        grant_automatic(&f);
        f.settle(Utc::now() + chrono::Duration::hours(30)).await;

        std::fs::remove_file(home.join("projects")).unwrap();
        f.claude_root = home.join("projects");
        let moved = f.write_session("moved", "44444444-4444-4444-4444-444444444444", 0);
        for h in 31..35 {
            f.settle(Utc::now() + chrono::Duration::hours(h)).await;
        }

        assert_eq!(mode_of(&f, "moved"), (ProjectMode::NotifyOnly, false));
        let queue = f.shared.queue.lock().unwrap();
        for e in queue.all().iter().filter(|e| e.path == moved) {
            assert_ne!(e.state, QueueState::Approved);
        }
    }

    /// Only a full pass records what is on disk; before it, the grant arms
    /// nothing, however the session arrives.
    #[tokio::test]
    async fn the_grant_arms_nothing_before_a_full_pass_has_recorded_the_disk() {
        let f = WatcherFixture::new();
        f.shared
            .store
            .save_config(&grant_test_cfg(&["debugging_evaluation"]))
            .unwrap();
        grant_automatic(&f);
        assert!(
            f.shared
                .policy
                .lock()
                .unwrap()
                .automatic_grant
                .as_ref()
                .unwrap()
                .recorded_sources
                .is_empty(),
            "a scoped pass records nothing"
        );
        let path = f.write_session("fresh", "11111111-1111-1111-1111-111111111111", 0);
        let session_at: SessionAt<'_> =
            &|source, p| source.discover().ok()?.into_iter().find(|r| r.path == p);
        let now = Utc::now() + chrono::Duration::hours(30);
        tick_paths(&f.shared, now, std::slice::from_ref(&path), session_at)
            .await
            .unwrap();
        tick_paths(&f.shared, now, &[path], session_at)
            .await
            .unwrap();
        assert_eq!(mode_of(&f, "fresh"), (ProjectMode::NotifyOnly, false));
        assert!(
            f.shared
                .policy
                .lock()
                .unwrap()
                .automatic_grant
                .as_ref()
                .unwrap()
                .recorded_sources
                .is_empty(),
            "a scoped pass records nothing"
        );
    }

    fn claude_line(
        cwd: &str,
        session: &str,
        uuid: &str,
        at: &str,
        role: &str,
        text: &str,
    ) -> String {
        format!(
            "{{\"type\":\"{role}\",\"message\":{{\"role\":\"{role}\",\"content\":\"{text}\"}},\
             \"cwd\":\"{cwd}\",\"timestamp\":\"{at}\",\"version\":\"2.0.1\",\
             \"sessionId\":\"{session}\",\"uuid\":\"{uuid}\"}}\n"
        )
    }

    /// K1: a watched session reaches `list_pending` with its shape -- the
    /// span across its delegated work, and only the person's own prompts --
    /// and its project's row in `list_projects` counts the sessions still on
    /// this machine.
    #[tokio::test]
    async fn a_watched_session_carries_its_shape_to_the_queue_and_its_project() {
        let f = WatcherFixture::new();
        let session = "11111111-1111-1111-1111-111111111111";
        let project_dir = f.claude_root.join("-Users-testuser-code-proj");
        std::fs::create_dir_all(project_dir.join(session).join("subagents")).unwrap();
        let cwd = abs_json("Users/testuser/code/proj");
        let parent = [
            claude_line(
                &cwd,
                session,
                "a1",
                "2026-08-08T10:00:00Z",
                "user",
                "add a rate limiter",
            ),
            claude_line(
                &cwd,
                session,
                "a2",
                "2026-08-08T10:05:00Z",
                "assistant",
                "done",
            ),
            claude_line(
                &cwd,
                session,
                "a3",
                "2026-08-08T10:20:00Z",
                "user",
                "now add a test",
            ),
        ]
        .concat();
        std::fs::write(project_dir.join(format!("{session}.jsonl")), parent).unwrap();
        std::fs::write(
            project_dir
                .join(session)
                .join("subagents")
                .join("agent-a.jsonl"),
            [
                claude_line(
                    &cwd,
                    session,
                    "s1",
                    "2026-08-08T10:21:00Z",
                    "user",
                    "search for callers",
                ),
                claude_line(
                    &cwd,
                    session,
                    "s2",
                    "2026-08-08T10:29:00Z",
                    "user",
                    "and the tests",
                ),
            ]
            .concat(),
        )
        .unwrap();
        let other = f.write_session("proj", "22222222-2222-2222-2222-222222222222", 0);
        f.settle(Utc::now() + chrono::Duration::hours(30)).await;

        let call = |method: &str| {
            super::super::ipc::handle_request(
                &f.shared,
                &super::super::ipc::Request {
                    id: 1,
                    method: method.to_string(),
                    params: serde_json::json!({}),
                },
            )
            .result
            .unwrap()
        };
        let pending = call("list_pending");
        let entries = pending["pending"].as_array().expect("pending");
        let grouped = entries
            .iter()
            .find(|e| e["user_turns"] == 2)
            .unwrap_or_else(|| panic!("the parent's two prompts, not the subagent's: {entries:?}"));
        assert_eq!(grouped["started_at"], "2026-08-08T10:00:00Z", "{grouped}");
        assert_eq!(grouped["ended_at"], "2026-08-08T10:29:00Z", "{grouped}");
        assert_eq!(grouped["duration_secs"], 29 * 60, "{grouped}");

        let count = |f: &WatcherFixture| {
            let projects = super::super::ipc::handle_request(
                &f.shared,
                &super::super::ipc::Request {
                    id: 1,
                    method: "list_projects".to_string(),
                    params: serde_json::json!({}),
                },
            )
            .result
            .unwrap();
            projects["projects"]
                .as_array()
                .unwrap()
                .iter()
                .find(|p| p["project_label"] == "proj")
                .expect("the project is listed")
                .clone()
        };
        let row = count(&f);
        assert_eq!(row["session_count"], 2, "{row}");
        assert!(row["last_session_at"].is_string(), "{row}");

        // A session deleted from disk stops being counted once a full pass
        // has seen it gone.
        std::fs::remove_file(&other).unwrap();
        f.settle(Utc::now() + chrono::Duration::hours(31)).await;
        assert_eq!(count(&f)["session_count"], 1);
    }

    #[tokio::test]
    async fn repeated_ticks_do_not_duplicate_an_entry() {
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        tick(&f.shared, at("2030-01-01T00:01:00Z")).await.unwrap();
        tick(&f.shared, at("2030-01-01T00:02:00Z")).await.unwrap();
        assert_eq!(f.queue_len(), 1);
    }

    #[tokio::test]
    async fn a_paused_daemon_does_no_work_at_all() {
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        // A real `pause` call always sets both together; `is_paused` trusts
        // `state.paused` once it has taken the state lock (needed so it can
        // return a non-stale answer to a reader that loses a race against a
        // lapsing timed pause -- see `DaemonShared::is_paused`), so the
        // fixture must keep both in sync too.
        f.shared.paused.store(true, Ordering::Relaxed);
        f.shared.state.lock().unwrap().paused = true;
        let report = f.settle(at("2030-01-01T00:00:00Z")).await;
        assert_eq!(report, TickReport::default());
        assert_eq!(f.queue_len(), 0);
    }

    #[tokio::test]
    async fn a_lapsed_timed_pause_resumes_ticking_on_its_own() {
        // An app-side timer dies with the app; the daemon must notice the
        // pause has lapsed itself rather than waiting for an explicit
        // `resume` that might never come.
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.shared.paused.store(true, Ordering::Relaxed);
        f.shared.state.lock().unwrap().paused_until = Some(at("2029-12-31T00:00:00Z"));
        let report = f.settle(at("2030-01-01T00:00:00Z")).await;
        assert_eq!(report.queued, 1, "{report:?}");
        assert!(
            !f.shared.paused.load(Ordering::Relaxed),
            "the lapsed pause should have cleared itself"
        );
    }

    #[tokio::test]
    async fn sessions_from_several_projects_are_all_offered() {
        let f = WatcherFixture::new();
        f.write_session("alpha", "11111111-1111-1111-1111-111111111111", 0);
        f.write_session("beta", "22222222-2222-2222-2222-222222222222", 0);
        let report = f.settle(at("2030-01-01T00:00:00Z")).await;
        assert_eq!(report.queued, 2, "{report:?}");
    }

    /// K11: the watcher records which tool a session came from in the cwd
    /// cache entry it writes, not just the cwd and project key.
    #[tokio::test]
    async fn resolve_cwd_records_the_adapter_that_discovered_the_session() {
        let f = WatcherFixture::new();
        let path = f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;

        let state = f.shared.state.lock().unwrap();
        let entry = state
            .cwd_cache
            .get(path.to_str().unwrap())
            .expect("the session's cwd cache entry must exist after a settled pass");
        assert_eq!(
            entry.tool.as_deref(),
            Some(crate::source::SOURCE_CLAUDE_CODE),
            "a Claude Code session must record its own adapter as the tool"
        );
    }

    #[tokio::test]
    async fn the_queue_and_state_are_persisted_after_a_tick() {
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        assert!(
            f.shared
                .store
                .read_daemon_file(crate::config::DAEMON_STATE_FILE)
                .unwrap()
                .is_some()
        );
        let reloaded = crate::daemon::queue::Queue::load(&f.shared.store).unwrap();
        assert_eq!(reloaded.all().len(), 1);
    }

    #[tokio::test]
    async fn a_queued_entry_records_a_label_and_a_hash() {
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        let queue = f.shared.queue.lock().unwrap();
        let e = &queue.all()[0];
        assert_eq!(e.project_label, "proj");
        assert!(e.session_hash.starts_with("sha256:"));
        assert_eq!(e.source, "claude-code");
        assert!(e.size_bytes > 0);
    }

    #[tokio::test]
    async fn colliding_project_basenames_both_get_suffixed_in_the_same_tick() {
        // Two different repositories both called `api`; one might be the
        // client's. Both must render suffixed once the collision is known --
        // not just whichever one happened to be processed second -- or an
        // operator who has learned "unsuffixed = normal" will misread the
        // bare one as the safe default roughly half the time.
        let f = WatcherFixture::new();
        f.write_session_with_cwd(
            "-Users-testuser-work-api",
            abs("Users/testuser/work/api").as_str(),
            "11111111-1111-1111-1111-111111111111",
        );
        f.write_session_with_cwd(
            "-Users-testuser-client-api",
            abs("Users/testuser/client/api").as_str(),
            "22222222-2222-2222-2222-222222222222",
        );
        f.settle(at("2030-01-01T00:00:00Z")).await;

        let queue = f.shared.queue.lock().unwrap();
        assert_eq!(queue.all().len(), 2, "{:?}", queue.all());
        let by_key: std::collections::BTreeMap<String, String> = queue
            .all()
            .iter()
            .map(|e| (e.project_key.clone(), e.project_label.clone()))
            .collect();
        let labels: Vec<&str> = by_key.values().map(String::as_str).collect();
        assert_ne!(
            labels[0], labels[1],
            "colliding projects must render distinct labels: {labels:?}"
        );
        for label in &labels {
            assert!(
                label.starts_with("api ("),
                "expected every colliding member suffixed, got {label}"
            );
            assert!(
                !label.contains("work") && !label.contains("client") && !label.contains('/'),
                "label must not leak a path segment: {label}"
            );
        }
    }

    #[tokio::test]
    async fn a_bare_label_is_relabelled_once_a_collision_appears_in_a_later_tick() {
        // Project queued first, alone, with a unique basename -- correctly
        // bare. A colliding project only shows up afterwards. Because
        // `Queue::upsert` never rewrites an existing entry, only the
        // end-of-tick relabel pass can fix the first entry's now-stale bare
        // label.
        let f = WatcherFixture::new();
        f.write_session_with_cwd(
            "-Users-testuser-work-api",
            abs("Users/testuser/work/api").as_str(),
            "11111111-1111-1111-1111-111111111111",
        );
        f.settle(at("2030-01-01T00:00:00Z")).await;
        {
            let queue = f.shared.queue.lock().unwrap();
            assert_eq!(queue.all().len(), 1);
            assert_eq!(queue.all()[0].project_label, "api");
        }

        // A second, colliding project shows up in a later tick.
        f.write_session_with_cwd(
            "-Users-testuser-client-api",
            abs("Users/testuser/client/api").as_str(),
            "22222222-2222-2222-2222-222222222222",
        );
        f.settle(at("2030-01-01T00:10:00Z")).await;

        let queue = f.shared.queue.lock().unwrap();
        assert_eq!(queue.all().len(), 2, "{:?}", queue.all());
        let first = queue
            .all()
            .iter()
            .find(|e| {
                e.project_key == project_key_for(Some(abs("Users/testuser/work/api").as_str()))
            })
            .unwrap();
        let second = queue
            .all()
            .iter()
            .find(|e| {
                e.project_key == project_key_for(Some(abs("Users/testuser/client/api").as_str()))
            })
            .unwrap();
        assert!(
            first.project_label.starts_with("api ("),
            "the first-queued entry must be relabelled once it collides, got {}",
            first.project_label
        );
        assert!(second.project_label.starts_with("api ("));
        assert_ne!(first.project_label, second.project_label);
    }

    #[tokio::test]
    async fn a_unique_basename_stays_bare_and_is_untouched_by_the_relabel_pass() {
        let f = WatcherFixture::new();
        f.write_session("solo", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        tick(&f.shared, at("2030-01-01T00:03:00Z")).await.unwrap();
        let queue = f.shared.queue.lock().unwrap();
        assert_eq!(queue.all().len(), 1);
        assert_eq!(queue.all()[0].project_label, "solo");
    }

    #[tokio::test]
    async fn list_projects_and_the_queue_render_the_same_label_when_a_collision_exists() {
        let f = WatcherFixture::new();
        f.write_session_with_cwd(
            "-Users-testuser-work-api",
            abs("Users/testuser/work/api").as_str(),
            "11111111-1111-1111-1111-111111111111",
        );
        f.write_session_with_cwd(
            "-Users-testuser-client-api",
            abs("Users/testuser/client/api").as_str(),
            "22222222-2222-2222-2222-222222222222",
        );
        f.settle(at("2030-01-01T00:00:00Z")).await;

        // Configure both projects in policy too (with distinct modes so the
        // `list_projects` rows can be told apart, since that surface
        // deliberately never echoes the project key).
        f.set_mode_for_key(
            abs("Users/testuser/work/api").as_str(),
            ProjectMode::NotifyOnly,
        );
        f.set_mode_for_key(
            abs("Users/testuser/client/api").as_str(),
            ProjectMode::Ignore,
        );

        let resp = crate::daemon::ipc::handle_request(
            &f.shared,
            &crate::daemon::ipc::Request {
                id: 1,
                method: "list_projects".to_string(),
                params: serde_json::json!({}),
            },
        );
        let projects = resp.result.unwrap()["projects"].clone();
        let work_row = projects
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["mode"] == serde_json::json!("notify_only"))
            .expect("work/api row");
        let list_label = work_row["project_label"].as_str().unwrap();

        let queue = f.shared.queue.lock().unwrap();
        let queue_entry = queue
            .all()
            .iter()
            .find(|e| {
                e.project_key == project_key_for(Some(abs("Users/testuser/work/api").as_str()))
            })
            .unwrap();
        assert_eq!(
            list_label, queue_entry.project_label,
            "the same project key must render identically on both surfaces"
        );
        assert!(
            list_label.starts_with("api ("),
            "expected a collision suffix, got {list_label}"
        );
    }

    #[tokio::test]
    async fn a_session_and_its_subagents_are_offered_as_one_card() {
        // The whole point: 911 files describing 69 conversations became 911
        // cards. One conversation is one decision.
        let f = WatcherFixture::new();
        let session = "11111111-1111-1111-1111-111111111111";
        f.write_session("proj", session, 0);
        f.write_subagent("proj", session, "agent-a");
        f.write_subagent("proj", session, "agent-b");
        let report = f.settle(at("2030-01-01T00:00:00Z")).await;
        assert_eq!(report.queued, 1, "{report:?}");
        assert_eq!(f.queue_len(), 1);
        let queue = f.shared.queue.lock().unwrap();
        let e = &queue.all()[0];
        assert_eq!(e.subagent_count, 2, "the card must state its own extent");
        assert_eq!(e.subagents_dropped, 0);
        assert!(e.path.ends_with(format!("{session}.jsonl")), "{:?}", e.path);
    }

    #[tokio::test]
    async fn a_subagent_still_being_written_holds_the_whole_group_back() {
        // The trap this change exists to avoid. `Observation` used to come
        // from a re-stat of the parent file, so a subagent appearing or
        // growing was invisible: the daemon would call a conversation
        // finished while a delegate was mid-write. The parent here is
        // deliberately old; only the member is fresh.
        let f = WatcherFixture::new();
        let session = "11111111-1111-1111-1111-111111111111";
        f.write_session("proj", session, 0);
        f.write_subagent("proj", session, "agent-a");
        let report = f.settle(Utc::now()).await;
        assert_eq!(
            report.queued, 0,
            "a group with a live delegate must not be offered: {report:?}"
        );
    }

    #[tokio::test]
    async fn a_new_subagent_supersedes_the_offer_it_invalidates() {
        // Membership is part of the description a contributor consents to.
        // When it moves, the old offer dies and a fresh one is made -- one
        // card, not one card per delegation.
        let f = WatcherFixture::new();
        let session = "11111111-1111-1111-1111-111111111111";
        f.write_session("proj", session, 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        let first_hash = {
            let queue = f.shared.queue.lock().unwrap();
            assert_eq!(queue.all().len(), 1);
            queue.all()[0].session_hash.clone()
        };

        f.write_subagent("proj", session, "agent-a");
        f.settle(at("2030-01-02T00:00:00Z")).await;

        let queue = f.shared.queue.lock().unwrap();
        assert_eq!(queue.all().len(), 2, "{:?}", queue.all());
        let old = queue
            .all()
            .iter()
            .find(|e| e.session_hash == first_hash)
            .unwrap();
        assert_eq!(old.state, QueueState::Superseded);
        assert_eq!(
            old.reason_label.as_deref(),
            Some(crate::daemon::queue::REASON_CHANGED)
        );
        assert_eq!(queue.pending().len(), 1, "exactly one live offer");
        let fresh = queue.pending()[0];
        assert_ne!(fresh.session_hash, first_hash, "the hash must have moved");
        assert_eq!(fresh.subagent_count, 1);
    }

    #[tokio::test]
    async fn a_new_subagent_releases_the_preview_the_old_offer_was_pinned_to() {
        // The end of the same story: the artifact a contributor was shown is
        // stored on disk and pinned to the entry that was offered. Once that
        // offer is superseded the stored bytes describe a conversation
        // nobody will now be asked about, so the sweep must delete them --
        // an entry the contributor never resolved must not leave redacted
        // trace content lying around.
        let f = WatcherFixture::new();
        let session = "11111111-1111-1111-1111-111111111111";
        f.write_session("proj", session, 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;

        let entry_id = {
            let queue = f.shared.queue.lock().unwrap();
            queue.all()[0].entry_id
        };
        // Exactly what `preview` does: build the envelope, store it, pin the
        // entry to it.
        let src = crate::source::claude_code::ClaudeCodeSource::new(f.claude_root.clone());
        let session_ref = src.discover().unwrap().remove(0);
        let (summary, _body, envelope) =
            crate::daemon::preview::build_preview(&f.shared.store, None, &src, &session_ref)
                .await
                .unwrap();
        crate::daemon::approved_envelope::save(&f.shared.store, entry_id, &envelope).unwrap();
        {
            let mut queue = f.shared.queue.lock().unwrap();
            assert!(queue.record_previewed_envelope(
                entry_id,
                &summary.envelope_digest,
                None,
                Some(summary.would_send_bytes as u64)
            ));
        }
        assert!(
            crate::daemon::approved_envelope::load(&f.shared.store, entry_id)
                .unwrap()
                .is_some(),
            "the shown artifact should be on disk before the change"
        );

        f.write_subagent("proj", session, "agent-a");
        f.settle(at("2030-01-02T00:00:00Z")).await;

        {
            let queue = f.shared.queue.lock().unwrap();
            assert_eq!(queue.get(entry_id).unwrap().state, QueueState::Superseded);
        }
        assert!(
            crate::daemon::approved_envelope::load(&f.shared.store, entry_id)
                .unwrap()
                .is_none(),
            "the superseded offer's stored preview must be swept"
        );
    }

    #[tokio::test]
    async fn an_approved_group_is_superseded_when_a_subagent_lands() {
        // The same rule, one state later: an approval covers a description,
        // and a delegate arriving after it is a different description. The
        // approval must not carry over.
        let f = WatcherFixture::new();
        let session = "11111111-1111-1111-1111-111111111111";
        f.write_session("proj", session, 0);
        f.set_mode("proj", ProjectMode::AutoUpload);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        assert_eq!(f.states(), vec![QueueState::Approved]);

        f.write_subagent("proj", session, "agent-a");
        f.settle(at("2030-01-02T00:00:00Z")).await;

        let queue = f.shared.queue.lock().unwrap();
        let superseded = queue
            .all()
            .iter()
            .filter(|e| e.state == QueueState::Superseded)
            .count();
        assert_eq!(superseded, 1, "{:?}", queue.all());
    }

    #[tokio::test]
    async fn an_unqueued_eligible_session_is_loaded_exactly_once() {
        // The baseline the skip is measured against: settling a fresh
        // session costs one load -- nothing on the first sighting (still
        // `Unstable`), one on the poll that actually offers it. Two would
        // mean `resolve_cwd` is reading the file as well as `load`.
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        let c = loads();
        let report = f.settle_counted(at("2030-01-01T00:00:00Z"), &c);
        assert_eq!(report.queued, 1, "{report:?}");
        assert_eq!(
            count(&c),
            1,
            "settling one session must cost exactly one load"
        );
    }

    /// A stop asked for mid-pass ends the visit before the next
    /// session, so a core handed to the Gateway stops without reading the
    /// rest of a large folder. The pass then claims nothing about the
    /// sessions it did not reach, and the next pass reads them (`handover`).
    #[tokio::test]
    async fn a_stop_ends_the_pass_before_the_next_session() {
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.shared.shutdown.store(true, Ordering::Relaxed);
        let c = loads();
        let report = f.settle_counted(at("2030-01-01T00:00:00Z"), &c);
        assert_eq!(report.queued, 0, "{report:?}");
        assert_eq!(count(&c), 0, "a stopped pass read a session");
        assert!(
            report.gate_blocked.is_none(),
            "an ended pass is not exhaustive"
        );

        f.shared.shutdown.store(false, Ordering::Relaxed);
        let report = f.settle_counted(at("2030-01-01T00:00:00Z"), &c);
        assert_eq!(report.queued, 1, "{report:?}");
    }

    #[tokio::test]
    async fn a_queued_session_that_has_not_moved_is_never_loaded_again() {
        // The bug. `eligibility::evaluate` only knows about prior *uploads*,
        // so a session sitting `Pending` came back `Eligible` on every poll
        // and the pass read, parsed and hashed the whole group again --
        // 11 GB of transcripts a minute on the machine that reported this --
        // only for `replace_live_at_path` to find it already tracked.
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        assert_eq!(f.queue_len(), 1);

        let c = loads();
        for minute in 1..=5 {
            f.tick_counted(at(&format!("2030-01-01T00:0{minute}:00Z")), &c);
        }
        assert_eq!(
            count(&c),
            0,
            "five polls over an unchanged queued session must load nothing"
        );
        assert_eq!(f.queue_len(), 1, "and must not disturb the queue");
        assert_eq!(f.states(), vec![QueueState::Pending]);
    }

    #[tokio::test]
    async fn a_corpus_of_queued_sessions_costs_nothing_on_a_later_poll() {
        // The property that actually matters at scale: the reported machine
        // had 498 entries in the queue and re-hashed the lot every sixty
        // seconds. N queued sessions, zero loads on the next poll.
        let f = WatcherFixture::new();
        for i in 0..30u32 {
            f.write_session(
                "proj",
                &format!("1111111{i:02}-1111-1111-1111-111111111111"),
                0,
            );
        }
        let first = loads();
        let report = f.settle_counted(at("2030-01-01T00:00:00Z"), &first);
        assert_eq!(report.queued, 30, "{report:?}");
        assert_eq!(
            count(&first),
            30,
            "each session is loaded once, when it is offered"
        );

        let later = loads();
        f.tick_counted(at("2030-01-01T00:01:00Z"), &later);
        assert_eq!(
            count(&later),
            0,
            "a poll over 30 unchanged queued sessions must load nothing"
        );
        assert_eq!(f.queue_len(), 30);
    }

    /// Send one request through the synchronous dispatcher and return its
    /// result, failing the test on a refusal.
    fn ipc_ok(f: &WatcherFixture, method: &str, params: serde_json::Value) -> serde_json::Value {
        let resp = ipc_call(f, method, params);
        assert!(resp.error.is_none(), "{method}: {:?}", resp.error);
        resp.result.unwrap()
    }

    fn ipc_call(
        f: &WatcherFixture,
        method: &str,
        params: serde_json::Value,
    ) -> super::super::ipc::Response {
        super::super::ipc::handle_request(
            &f.shared,
            &super::super::ipc::Request {
                id: 1,
                method: method.to_string(),
                params,
            },
        )
    }

    /// `set_project_mode auto_upload` through the real IPC arm, under a config
    /// the arming can take terms from. `None` sends no `include_backlog`
    /// parameter at all, so it exercises the default; `Some(b)` sends `b`.
    fn arm_via_ipc(
        f: &WatcherFixture,
        project: &str,
        include_backlog: Option<bool>,
    ) -> serde_json::Value {
        if f.shared.store.load_config().unwrap().is_none() {
            f.shared
                .store
                .save_config(&grant_test_cfg(&["debugging_evaluation"]))
                .unwrap();
        }
        let mut params = serde_json::json!({
            "project_key": project_key_for(Some(&abs(&format!("Users/testuser/code/{project}")))),
            "mode": "auto_upload",
        });
        if let Some(b) = include_backlog {
            params["include_backlog"] = serde_json::Value::Bool(b);
        }
        ipc_ok(f, "set_project_mode", params)
    }

    /// The state of the live entry at `path` (or, failing that, the latest),
    /// and whether it was approved unattended.
    fn state_at(f: &WatcherFixture, path: &Path) -> (QueueState, bool) {
        let queue = f.shared.queue.lock().unwrap();
        let at_path: Vec<&QueueEntry> = queue.all().iter().filter(|e| e.path == path).collect();
        let e = at_path
            .iter()
            .find(|e| matches!(e.state, QueueState::Pending | QueueState::Approved))
            .or(at_path.last())
            .unwrap_or_else(|| panic!("no entry at {path:?}"));
        (e.state, e.approved_unattended)
    }

    fn live_entries(f: &WatcherFixture) -> Vec<QueueEntry> {
        f.shared
            .queue
            .lock()
            .unwrap()
            .all()
            .iter()
            .filter(|e| matches!(e.state, QueueState::Pending | QueueState::Approved))
            .cloned()
            .collect()
    }

    /// Recording an empty replacement root can release the send-time hold
    /// on a queued path no longer in the listing, without changing the queue.
    #[tokio::test]
    async fn recording_armings_publishes_a_policy_only_decision_count_change() {
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        arm_via_ipc(&f, "proj", Some(false));
        let before_queue = serde_json::to_value(live_entries(&f)).unwrap();
        assert_eq!(f.shared.decisions_owed_value(), 1);

        let roots = f.shared.source_roots_with_routing();
        let sources = all_sources(&roots);
        let ctx = PassContext::read(
            &f.shared,
            at("2030-01-02T00:00:00Z"),
            500,
            roots.source_identities(),
        );
        let armings = f.shared.policy.lock().unwrap().armings_from_now();
        let discovered = vec![(sources[0].as_ref(), Vec::new())];
        let mut rx = f.shared.events.subscribe();

        record_sources_for_armings(&f.shared, &ctx, &armings, &discovered);

        assert_eq!(f.shared.decisions_owed_value(), 0);
        assert_eq!(
            serde_json::to_value(live_entries(&f)).unwrap(),
            before_queue
        );
        assert_eq!(
            rx.try_recv()
                .expect("policy-only count change must wake the badge")
                .event,
            super::super::ipc::EVENT_STATUS_CHANGED
        );
        record_sources_for_armings(&f.shared, &ctx, &armings, &discovered);
        assert!(rx.try_recv().is_err(), "an unchanged count needs no event");
    }

    /// A renewed grant records an already-armed project's pending session
    /// as backlog. Its queue state stays Pending, but a person now decides it.
    #[tokio::test]
    async fn recording_a_grant_publishes_a_policy_only_decision_count_change() {
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        f.shared
            .store
            .save_config(&grant_test_cfg(&["debugging_evaluation"]))
            .unwrap();
        let key = live_entries(&f)[0].project_key.clone();
        let terms = crate::daemon::grant_terms::GrantTerms::in_force(&f.shared).unwrap();
        f.shared
            .policy
            .lock()
            .unwrap()
            .arm_by_grant(&key, Utc::now(), terms)
            .unwrap();
        grant_automatic(&f);
        let before_queue = serde_json::to_value(live_entries(&f)).unwrap();
        assert_eq!(f.shared.decisions_owed_value(), 0);

        let roots = f.shared.source_roots_with_routing();
        let sources = all_sources(&roots);
        let ctx = PassContext::read(
            &f.shared,
            at("2030-01-02T00:00:00Z"),
            500,
            roots.source_identities(),
        );
        let discovered: Vec<_> = sources
            .iter()
            .map(|source| (source.as_ref(), source.discover().unwrap()))
            .collect();
        let grant = f.shared.policy.lock().unwrap().grant_id().unwrap();
        let mut rx = f.shared.events.subscribe();

        record_sources_for_grant(&f.shared, &ctx, grant, &discovered);

        assert_eq!(f.shared.decisions_owed_value(), 1);
        assert_eq!(
            serde_json::to_value(live_entries(&f)).unwrap(),
            before_queue
        );
        assert_eq!(
            rx.try_recv()
                .expect("policy-only count change must wake the badge")
                .event,
            super::super::ipc::EVENT_STATUS_CHANGED
        );
        record_sources_for_grant(&f.shared, &ctx, grant, &discovered);
        assert!(rx.try_recv().is_err(), "an unchanged count needs no event");
    }

    /// Re-reading a Pending offer can discover an older-content hold even
    /// when its content hash still deduplicates, so the policy must wake the
    /// badge independently of inserting or superseding a queue entry.
    #[tokio::test]
    async fn holding_older_content_publishes_a_policy_only_decision_count_change() {
        let f = WatcherFixture::new();
        let path = f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        arm_via_ipc(&f, "proj", Some(false));
        let key = live_entries(&f)[0].project_key.clone();
        let roots = f.shared.source_roots_with_routing();
        let sources = all_sources(&roots);
        let source = sources
            .iter()
            .find(|s| s.name() == crate::source::SOURCE_CLAUDE_CODE)
            .unwrap();
        let ctx = PassContext::read(
            &f.shared,
            at("2030-01-02T00:00:00Z"),
            500,
            roots.source_identities(),
        );
        {
            let mut policy = f.shared.policy.lock().unwrap();
            let armings = policy.armings_from_now();
            policy.record_source_for_armings(
                &armings,
                &ctx.source_key(source.name()),
                Default::default(),
            );
        }
        let before_queue = serde_json::to_value(live_entries(&f)).unwrap();
        assert_eq!(f.shared.decisions_owed_value(), 0);
        let mut rx = f.shared.events.subscribe();

        hold_if_older_than_arming(
            &f.shared,
            &ctx,
            source.as_ref(),
            &key,
            &path,
            Some(at("2026-08-08T10:00:00Z")),
        );

        assert_eq!(f.shared.decisions_owed_value(), 1);
        assert_eq!(
            serde_json::to_value(live_entries(&f)).unwrap(),
            before_queue
        );
        assert_eq!(
            rx.try_recv()
                .expect("policy-only count change must wake the badge")
                .event,
            super::super::ipc::EVENT_STATUS_CHANGED
        );
        hold_if_older_than_arming(
            &f.shared,
            &ctx,
            source.as_ref(),
            &key,
            &path,
            Some(at("2026-08-08T10:00:00Z")),
        );
        assert!(rx.try_recv().is_err(), "an unchanged count needs no event");
    }

    /// K5, `include_backlog: false`: arming from now never approves a
    /// session that was already queued, or already on disk unqueued, when
    /// the project was armed -- each waits for the contributor -- while a
    /// session that first appears afterwards is approved unattended as in any
    /// armed folder.
    #[tokio::test]
    async fn arming_from_now_leaves_the_backlog_waiting_and_sends_new_sessions() {
        let f = WatcherFixture::new();
        let queued = f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        assert_eq!(state_at(&f, &queued), (QueueState::Pending, false));
        // On disk, never seen by a pass.
        let unseen = f.write_session("proj", "22222222-2222-2222-2222-222222222222", 0);

        let armed = arm_via_ipc(&f, "proj", Some(false));
        assert_eq!(armed["from_now"], true);
        let first = f.settle(at("2030-01-02T00:00:00Z")).await;
        let later = f.settle(at("2030-01-03T00:00:00Z")).await;
        assert_eq!((first.auto_ready, later.auto_ready), (0, 0), "{later:?}");
        assert_eq!(state_at(&f, &queued), (QueueState::Pending, false));
        assert_eq!(state_at(&f, &unseen), (QueueState::Pending, false));

        let fresh = f
            .write_fresh_session("proj", "33333333-3333-3333-3333-333333333333")
            .await;
        let after = f.settle(at("2030-01-04T00:00:00Z")).await;
        assert_eq!(after.auto_ready, 1, "{after:?}");
        assert_eq!(state_at(&f, &fresh), (QueueState::Approved, true));
        assert_eq!(state_at(&f, &queued), (QueueState::Pending, false));
        assert_eq!(state_at(&f, &unseen), (QueueState::Pending, false));

        // The audit row is the plain arming's, labelled.
        let audit = crate::daemon::audit::load(&f.shared.store).unwrap();
        let row = audit
            .iter()
            .find(|e| e.action == "armed-auto-upload")
            .unwrap();
        assert_eq!(row.detail.as_deref(), Some("from-now"));
        assert_eq!(row.project_label.as_deref(), Some("proj"));
    }

    /// Set the saved config's scope-choice record, as an enrollment, a choice,
    /// or a config that predates the record would leave it.
    fn set_chosen(f: &WatcherFixture, chosen: Option<bool>) {
        let mut cfg = f.shared.store.load_config().unwrap().unwrap();
        cfg.consent_scopes_chosen = chosen;
        f.shared.store.save_config(&cfg).unwrap();
    }

    /// An armed folder approves nothing on anyone's behalf while the
    /// enrollment's scopes were never chosen -- an arming left from before a
    /// new enrollment, say. The session waits for a person (whose `approve`
    /// is refused too), and once the scopes are chosen the next pass
    /// approves it as in any armed folder.
    #[tokio::test]
    async fn an_unchosen_enrolment_approves_nothing_unattended() {
        let f = WatcherFixture::new();
        // The folder is known to the daemon before it is armed.
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        arm_via_ipc(&f, "proj", Some(false));
        // A pass records what was on disk at the arming (K5).
        f.settle(at("2030-01-02T00:00:00Z")).await;
        set_chosen(&f, Some(false));
        let fresh = f
            .write_fresh_session("proj", "33333333-3333-3333-3333-333333333333")
            .await;
        let first = f.settle(at("2030-01-04T00:00:00Z")).await;
        let later = f.settle(at("2030-01-05T00:00:00Z")).await;
        assert_eq!((first.auto_ready, later.auto_ready), (0, 0), "{later:?}");
        assert_eq!(state_at(&f, &fresh), (QueueState::Pending, false));

        set_chosen(&f, Some(true));
        f.settle(at("2030-01-06T00:00:00Z")).await;
        assert_eq!(state_at(&f, &fresh), (QueueState::Approved, true));
    }

    /// The same armed folder under a config that predates the record sends
    /// as it always did: the migration rule reaches the watcher too.
    #[tokio::test]
    async fn a_legacy_config_still_approves_unattended() {
        let f = WatcherFixture::new();
        // The folder is known to the daemon before it is armed.
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        arm_via_ipc(&f, "proj", Some(false));
        // A pass records what was on disk at the arming (K5).
        f.settle(at("2030-01-02T00:00:00Z")).await;
        set_chosen(&f, None);
        let fresh = f
            .write_fresh_session("proj", "33333333-3333-3333-3333-333333333333")
            .await;
        let pass = f.settle(at("2030-01-04T00:00:00Z")).await;
        assert_eq!(pass.auto_ready, 1, "{pass:?}");
        assert_eq!(state_at(&f, &fresh), (QueueState::Approved, true));
    }

    /// K6: a full pass can move `status.decisions_owed` with no queue change.
    /// Until a pass records what was on disk for an arming from now, the
    /// hold covers every session in the folder, so a waiting entry there
    /// counts; the record releases one that was not on disk, and nothing in
    /// the queue moves. The pass must say so with `status_changed`, or a
    /// shell that refreshes status only on `queue_changed` keeps the old
    /// badge.
    #[tokio::test]
    async fn a_full_pass_that_moves_decisions_owed_publishes_status_changed() {
        let f = WatcherFixture::new();
        let key = "/w/k6-pass";
        let now = at("2030-01-01T00:00:00Z");
        {
            let mut policy = f.shared.policy.lock().unwrap();
            policy.set_mode(key, ProjectMode::AutoUpload, now).unwrap();
            policy.arm_from_now(key, now);
        }
        f.shared
            .queue
            .lock()
            .unwrap()
            .upsert(
                QueueEntry {
                    entry_id: uuid::Uuid::new_v4(),
                    session_hash: "sha256:k6-pass".to_string(),
                    source: "claude-code".to_string(),
                    project_key: key.to_string(),
                    project_label: "k6-pass".to_string(),
                    // Not on disk, so no source lists it and the pass never
                    // visits it: only the record can move it.
                    path: PathBuf::from("/nowhere/k6-pass.jsonl"),
                    size_bytes: 1,
                    discovered_at: now,
                    ..Default::default()
                },
                500,
            )
            .unwrap();
        assert_eq!(f.shared.decisions_owed_value(), 1, "nothing recorded yet");
        let states_before = f.states();
        let mut rx = f.shared.events.subscribe();

        tick(&f.shared, now).await.unwrap();

        assert_eq!(f.states(), states_before, "the queue did not move");
        assert_eq!(f.shared.decisions_owed_value(), 0, "the record released it");
        let mut saw_status = false;
        while let Ok(event) = rx.try_recv() {
            saw_status |= event.event == super::super::ipc::EVENT_STATUS_CHANGED;
        }
        assert!(saw_status, "the badge moved; status_changed must say so");
    }

    /// `include_backlog: true` sends the backlog, queued or not: it is
    /// approved unattended once it settles. The same as the default when a
    /// folder moves into Automatic.
    #[tokio::test]
    async fn arming_with_include_backlog_sends_the_backlog() {
        let f = WatcherFixture::new();
        let queued = f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        let unseen = f.write_session("proj", "22222222-2222-2222-2222-222222222222", 0);

        let armed = arm_via_ipc(&f, "proj", Some(true));
        assert_eq!(armed["from_now"], false);
        f.settle(at("2030-01-02T00:00:00Z")).await;
        assert_eq!(state_at(&f, &queued), (QueueState::Approved, true));
        assert_eq!(state_at(&f, &unseen), (QueueState::Approved, true));
        let audit = crate::daemon::audit::load(&f.shared.store).unwrap();
        assert_eq!(
            audit
                .iter()
                .find(|e| e.action == "armed-auto-upload")
                .unwrap()
                .detail,
            None
        );
    }

    /// Re-arming from now over a plain arming takes back what that arming
    /// approved unattended and has not sent: it was on disk, so it is
    /// backlog, and it waits for the contributor from then on.
    #[tokio::test]
    async fn arming_from_now_returns_an_earlier_unattended_backlog_to_waiting() {
        let f = WatcherFixture::new();
        let path = f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        arm_via_ipc(&f, "proj", Some(true));
        f.settle(at("2030-01-01T01:00:00Z")).await;
        assert_eq!(state_at(&f, &path), (QueueState::Approved, true));

        let r = arm_via_ipc(&f, "proj", Some(false));
        assert_eq!(r["retracted"], 1);
        assert_eq!(state_at(&f, &path), (QueueState::Pending, false));
        let report = f.settle(at("2030-01-02T00:00:00Z")).await;
        assert_eq!(report.auto_ready, 0, "{report:?}");
        assert_eq!(state_at(&f, &path), (QueueState::Pending, false));
    }

    /// `include_backlog` is a boolean, and only for `auto_upload`.
    #[tokio::test]
    async fn include_backlog_is_refused_outside_an_arming() {
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        let key = project_key_for(Some(&abs("Users/testuser/code/proj")));
        for (params, label) in [
            (
                serde_json::json!({"project_key": key, "mode": "notify_only", "include_backlog": true}),
                "include-backlog-requires-auto-upload",
            ),
            (
                serde_json::json!({"project_key": key, "mode": "auto_upload", "include_backlog": "yes"}),
                "include-backlog-invalid",
            ),
        ] {
            let resp = ipc_call(&f, "set_project_mode", params);
            assert_eq!(resp.error.unwrap().message, label);
        }
        assert_eq!(mode_of(&f, "proj"), (ProjectMode::NotifyOnly, false));
    }

    /// Re-sending Automatic with no `include_backlog` over an arming from now
    /// keeps the hold: the folder is already Automatic, so the call is a
    /// shell re-sending the setting, and it keeps the record of the first
    /// arming, so the backlog still waits and a session that arrived in
    /// between is still new.
    #[tokio::test]
    async fn a_plain_re_arm_over_an_arming_from_now_keeps_the_hold() {
        let f = WatcherFixture::new();
        let queued = f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        arm_via_ipc(&f, "proj", Some(false));
        f.settle(at("2030-01-02T00:00:00Z")).await;
        let between = f
            .write_fresh_session("proj", "22222222-2222-2222-2222-222222222222")
            .await;
        f.settle(at("2030-01-03T00:00:00Z")).await;
        assert_eq!(state_at(&f, &between), (QueueState::Approved, true));
        let key = project_key_for(Some(&abs("Users/testuser/code/proj")));
        let before = f.shared.policy.lock().unwrap().armed_from_now[&key].clone();

        // No parameter: the folder is already Automatic, so this is a shell
        // re-sending the setting, and it keeps what the folder had.
        let r = arm_via_ipc(&f, "proj", None);
        assert_eq!(r["from_now"], true, "the hold is kept");
        assert_eq!(
            r["retracted"], 0,
            "what arrived after the arming is not backlog"
        );
        assert_eq!(
            f.shared.policy.lock().unwrap().armed_from_now[&key],
            before,
            "the first arming's record is kept"
        );
        f.settle(at("2030-01-04T00:00:00Z")).await;
        assert_eq!(state_at(&f, &queued), (QueueState::Pending, false));
        assert_eq!(state_at(&f, &between), (QueueState::Approved, true));
    }

    /// The default: switching a folder from Ask to Automatic with no
    /// `include_backlog` sends what is already in it. No arming-from-now
    /// record is kept, the waiting session and the one on disk but never seen
    /// are both approved unattended once they settle, and the audit row
    /// carries no from-now label.
    #[tokio::test]
    async fn switching_a_folder_to_automatic_sends_its_backlog_by_default() {
        let f = WatcherFixture::new();
        let queued = f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        assert_eq!(state_at(&f, &queued), (QueueState::Pending, false));
        let unseen = f.write_session("proj", "22222222-2222-2222-2222-222222222222", 0);

        let armed = arm_via_ipc(&f, "proj", None);
        assert_eq!(armed["from_now"], false, "the default includes the backlog");
        let key = project_key_for(Some(&abs("Users/testuser/code/proj")));
        {
            let policy = f.shared.policy.lock().unwrap();
            assert!(!policy.is_armed_from_now(&key));
            assert_eq!(policy.armed_from_now_at(&key), None);
            assert!(!policy.waits_for_a_person_at_send(&key, &queued.to_string_lossy()));
        }
        assert_eq!(
            f.shared.decisions_owed_value(),
            0,
            "nothing waits for a person"
        );
        f.settle(at("2030-01-02T00:00:00Z")).await;
        assert_eq!(state_at(&f, &queued), (QueueState::Approved, true));
        assert_eq!(state_at(&f, &unseen), (QueueState::Approved, true));

        let audit = crate::daemon::audit::load(&f.shared.store).unwrap();
        let row = audit
            .iter()
            .find(|e| e.action == "armed-auto-upload")
            .unwrap();
        assert_eq!(row.detail, None);
        assert_eq!(row.project_label.as_deref(), Some("proj"));
    }

    /// Re-sending Automatic with no `include_backlog` over an arming that
    /// already included the backlog keeps it as it was: nothing goes back to
    /// waiting and no hold starts.
    #[tokio::test]
    async fn re_sending_automatic_over_a_backlog_arming_changes_nothing() {
        let f = WatcherFixture::new();
        let path = f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        arm_via_ipc(&f, "proj", None);
        f.settle(at("2030-01-01T01:00:00Z")).await;
        assert_eq!(state_at(&f, &path), (QueueState::Approved, true));

        let r = arm_via_ipc(&f, "proj", None);
        assert_eq!(r["from_now"], false);
        assert_eq!(r["retracted"], 0);
        assert_eq!(state_at(&f, &path), (QueueState::Approved, true));
        let key = project_key_for(Some(&abs("Users/testuser/code/proj")));
        assert!(!f.shared.policy.lock().unwrap().is_armed_from_now(&key));
    }

    /// The folder's own mode decides whether a call is a re-send, not the
    /// mode an override resolves it to. A folder armed from now under an Ask
    /// override reads as Ask, and re-sending Automatic for it must still keep
    /// its hold, or clearing the override would send the backlog the
    /// contributor held back.
    #[tokio::test]
    async fn re_sending_automatic_under_an_ask_override_keeps_the_hold() {
        let f = WatcherFixture::new();
        let queued = f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        arm_via_ipc(&f, "proj", Some(false));
        let key = project_key_for(Some(&abs("Users/testuser/code/proj")));
        ipc_ok(
            &f,
            "set_contribution_override",
            serde_json::json!({"mode": "notify_only"}),
        );
        let before = f.shared.policy.lock().unwrap().armed_from_now[&key].clone();

        let r = arm_via_ipc(&f, "proj", None);
        assert_eq!(r["from_now"], true);
        assert_eq!(r["overridden_by"], "notify_only");
        assert_eq!(
            f.shared.policy.lock().unwrap().armed_from_now[&key],
            before,
            "the first arming's record is kept"
        );

        ipc_ok(&f, "clear_contribution_override", serde_json::json!({}));
        f.settle(at("2030-01-02T00:00:00Z")).await;
        f.settle(at("2030-01-03T00:00:00Z")).await;
        assert_eq!(state_at(&f, &queued), (QueueState::Pending, false));
    }

    /// A folder an Automatic override arms has its backlog held by the
    /// override's record. Setting the folder itself to Automatic with no
    /// `include_backlog` is read as a re-send, the conservative reading, so
    /// it arms from now and the backlog keeps waiting.
    #[tokio::test]
    async fn automatic_under_an_automatic_override_keeps_a_hold() {
        let f = WatcherFixture::new();
        let queued = f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        f.shared
            .store
            .save_config(&grant_test_cfg(&["debugging_evaluation"]))
            .unwrap();
        ipc_ok(
            &f,
            "set_contribution_override",
            serde_json::json!({"mode": "auto_upload", "confirm": true}),
        );

        let r = arm_via_ipc(&f, "proj", None);
        assert_eq!(r["from_now"], true);
        let key = project_key_for(Some(&abs("Users/testuser/code/proj")));
        assert!(f.shared.policy.lock().unwrap().is_armed_from_now(&key));

        ipc_ok(&f, "clear_contribution_override", serde_json::json!({}));
        f.settle(at("2030-01-02T00:00:00Z")).await;
        f.settle(at("2030-01-03T00:00:00Z")).await;
        assert_eq!(state_at(&f, &queued), (QueueState::Pending, false));
    }

    /// A folder the Flow 1 grant armed holds what was on disk at the grant.
    /// Re-sending Automatic for it with no `include_backlog` must not drop
    /// that hold: it arms from now instead, as it did before the default
    /// changed.
    #[tokio::test]
    async fn re_sending_automatic_for_a_grant_armed_folder_keeps_a_hold() {
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        f.shared
            .store
            .save_config(&grant_test_cfg(&["debugging_evaluation"]))
            .unwrap();
        let key = project_key_for(Some(&abs("Users/testuser/code/proj")));
        let terms = crate::daemon::grant_terms::GrantTerms::in_force(&f.shared).unwrap();
        f.shared
            .policy
            .lock()
            .unwrap()
            .arm_by_grant(&key, Utc::now(), terms)
            .unwrap();

        let r = arm_via_ipc(&f, "proj", None);
        assert_eq!(r["from_now"], true);
        assert!(f.shared.policy.lock().unwrap().is_armed_from_now(&key));
    }

    /// Defence in depth: content that predates the arming at a path the
    /// record never listed -- a resumed conversation written to a new file --
    /// is held when its first event is older than the arming.
    #[tokio::test]
    async fn an_older_session_at_a_new_path_is_held_after_arming_from_now() {
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        arm_via_ipc(&f, "proj", Some(false));
        f.settle(at("2030-01-02T00:00:00Z")).await;
        // A new file, after the record, whose conversation began in August.
        let resumed = f.write_session("proj", "22222222-2222-2222-2222-222222222222", 0);
        let report = f.settle(at("2030-01-03T00:00:00Z")).await;
        assert_eq!(report.auto_ready, 0, "{report:?}");
        assert_eq!(state_at(&f, &resumed), (QueueState::Pending, false));
        // And it stays held on the passes after, from the persisted record.
        f.settle(at("2030-01-04T00:00:00Z")).await;
        assert_eq!(state_at(&f, &resumed), (QueueState::Pending, false));
    }

    /// Make the Claude Code root unreadable for the duration of `during`, and
    /// report whether permission bits bind for this user at all (they do not
    /// for root, where the probe proves nothing).
    #[cfg(unix)]
    async fn with_unreadable_claude_root<F: std::future::Future<Output = ()>>(
        f: &WatcherFixture,
        during: impl FnOnce() -> F,
    ) -> bool {
        use std::os::unix::fs::PermissionsExt;
        let root = f.claude_root.clone();
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o000)).unwrap();
        let binds = std::fs::read_dir(&root).is_err();
        during().await;
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o755)).unwrap();
        binds
    }

    /// Zaki's probe on #1134: a pending session, the folder armed from now,
    /// then the Claude root unreadable during the pass that would record it.
    /// The source must stay unrecorded, so once the root is readable again
    /// the session is recorded as on disk and still waits.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_unreadable_root_at_the_recording_pass_does_not_release_the_backlog() {
        let f = WatcherFixture::new();
        let path = f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        arm_via_ipc(&f, "proj", Some(false));
        let binds = with_unreadable_claude_root(&f, || async {
            f.settle(at("2030-01-02T00:00:00Z")).await;
        })
        .await;
        if !binds {
            eprintln!("permission bits do not bind for this user; probe skipped");
            return;
        }
        f.settle(at("2030-01-03T00:00:00Z")).await;
        f.settle(at("2030-01-04T00:00:00Z")).await;
        assert_eq!(state_at(&f, &path), (QueueState::Pending, false));
    }

    /// The same flaw in the automatic grant's recording: an unreadable root
    /// at the grant's first pass recorded the source as empty, so a project
    /// already on disk read as new once the root came back, and was armed.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_unreadable_root_at_the_grants_record_arms_nothing_on_disk() {
        let f = WatcherFixture::new();
        f.shared
            .store
            .save_config(&grant_test_cfg(&["debugging_evaluation"]))
            .unwrap();
        let path = f.write_session("old", "11111111-1111-1111-1111-111111111111", 0);
        grant_automatic(&f);
        let binds = with_unreadable_claude_root(&f, || async {
            f.settle(Utc::now() + chrono::Duration::hours(30)).await;
        })
        .await;
        if !binds {
            eprintln!("permission bits do not bind for this user; probe skipped");
            return;
        }
        f.settle(Utc::now() + chrono::Duration::hours(31)).await;
        assert_eq!(mode_of(&f, "old"), (ProjectMode::NotifyOnly, false));
        assert_eq!(state_at(&f, &path), (QueueState::Pending, false));
    }

    /// A keep pressed on a card the watcher approved on the folder's behalf
    /// revokes that approval and keeps it, rather than losing the race.
    #[tokio::test]
    async fn keep_takes_back_an_unattended_approval_in_the_same_step() {
        let f = WatcherFixture::new();
        let path = f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        arm_via_ipc(&f, "proj", Some(true));
        f.settle(at("2030-01-02T00:00:00Z")).await;
        assert_eq!(state_at(&f, &path), (QueueState::Approved, true));
        let entry_id = live_entries(&f)[0].entry_id;
        ipc_ok(&f, "keep", serde_json::json!({"entry_id": entry_id}));
        let e = f
            .shared
            .queue
            .lock()
            .unwrap()
            .get(entry_id)
            .unwrap()
            .clone();
        assert!(e.is_kept());
        assert!(!e.approved_unattended && e.approved_scopes.is_none());
    }

    /// An undo respects the folder rule and the queue cap: a folder set to
    /// Never does not get the card back, and neither does a full queue.
    #[tokio::test]
    async fn undo_keep_respects_never_folders_and_the_queue_cap() {
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.write_session("other", "22222222-2222-2222-2222-222222222222", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        let key = project_key_for(Some(&abs("Users/testuser/code/proj")));
        let entry_id = f
            .shared
            .queue
            .lock()
            .unwrap()
            .pending()
            .iter()
            .find(|e| e.project_key == key)
            .unwrap()
            .entry_id;
        ipc_ok(&f, "keep", serde_json::json!({"entry_id": entry_id}));

        f.set_max_queue_entries(1);
        let full = ipc_call(&f, "undo_keep", serde_json::json!({"entry_id": entry_id}));
        assert_eq!(full.error.unwrap().message, "queue-full");
        f.set_max_queue_entries(500);

        f.set_mode_via_ipc("proj", ProjectMode::Ignore);
        let never = ipc_call(&f, "undo_keep", serde_json::json!({"entry_id": entry_id}));
        assert_eq!(never.error.unwrap().message, "project-ignored");
        assert!(
            f.shared
                .queue
                .lock()
                .unwrap()
                .get(entry_id)
                .unwrap()
                .is_kept()
        );
    }

    /// K5, open decision #4: a kept session is out of `list_pending` and the
    /// badge, stays kept across passes -- growing included -- is never sent
    /// unattended even after its folder is armed, and can be undone; the undo
    /// waits for a person rather than going out under the folder's rule.
    #[tokio::test]
    async fn a_kept_session_stays_kept_is_never_sent_unattended_and_can_be_undone() {
        let f = WatcherFixture::new();
        let name = "11111111-1111-1111-1111-111111111111";
        let path = f.write_session("proj", name, 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        let entry_id = f.shared.queue.lock().unwrap().pending()[0].entry_id;

        let kept = ipc_ok(&f, "keep", serde_json::json!({"entry_id": entry_id}));
        assert_eq!(kept["kept"], true);
        let pending = ipc_ok(&f, "list_pending", serde_json::json!({}));
        assert_eq!(pending["pending"].as_array().unwrap().len(), 0);
        assert_eq!(f.shared.status_value()["queue_depth"], 0, "not owed");

        // Armed plainly afterwards, and the conversation keeps growing.
        arm_via_ipc(&f, "proj", Some(true));
        f.append_to_session(&path, "proj", name);
        let report = f.settle(at("2030-01-02T00:00:00Z")).await;
        assert_eq!(report.auto_ready, 0, "{report:?}");
        assert_eq!(report.kept, 1, "{report:?}");
        assert!(live_entries(&f).is_empty(), "no new card, nothing approved");
        let listed = ipc_ok(&f, "list_kept", serde_json::json!({}));
        let listed = listed["kept"].as_array().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0]["entry_id"], entry_id.to_string());
        assert_eq!(listed[0]["reason_label"], "kept-on-this-mac");

        let undone = ipc_ok(&f, "undo_keep", serde_json::json!({"entry_id": entry_id}));
        assert_eq!(undone["kept"], false);
        // It grew while kept, so this pass supersedes the old bytes; the new
        // offer still waits for the contributor, in an armed folder.
        let report = f.settle(at("2030-01-03T00:00:00Z")).await;
        assert_eq!(report.auto_ready, 0, "{report:?}");
        let live = live_entries(&f);
        assert_eq!(live.len(), 1, "{live:?}");
        assert_eq!(live[0].state, QueueState::Pending);
        assert_ne!(live[0].entry_id, entry_id, "the grown content, re-offered");
        assert!(live[0].returned_from_keep());
        assert!(f.shared.queue.lock().unwrap().kept().is_empty());
    }

    /// Undoing a keep of an unchanged session in an armed folder: the same
    /// entry comes back and is not approved on the contributor's behalf.
    #[tokio::test]
    async fn an_undone_keep_is_not_approved_by_a_standing_opt_in() {
        let f = WatcherFixture::new();
        let path = f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        let entry_id = f.shared.queue.lock().unwrap().pending()[0].entry_id;
        ipc_ok(&f, "keep", serde_json::json!({"entry_id": entry_id}));
        arm_via_ipc(&f, "proj", Some(true));
        f.settle(at("2030-01-02T00:00:00Z")).await;
        ipc_ok(&f, "undo_keep", serde_json::json!({"entry_id": entry_id}));
        let report = f.settle(at("2030-01-03T00:00:00Z")).await;
        assert_eq!(report.auto_ready, 0, "{report:?}");
        assert_eq!(state_at(&f, &path), (QueueState::Pending, false));
        let pending = ipc_ok(&f, "list_pending", serde_json::json!({}));
        assert_eq!(pending["pending"].as_array().unwrap().len(), 1);
    }

    /// `dismiss` is unchanged and still permanent: the keep's undo cannot
    /// reach it, and the session is not offered again as it grows, armed.
    #[tokio::test]
    async fn dismiss_is_still_permanent_and_undo_keep_cannot_reach_it() {
        let f = WatcherFixture::new();
        let name = "11111111-1111-1111-1111-111111111111";
        let path = f.write_session("proj", name, 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        let entry_id = f.shared.queue.lock().unwrap().pending()[0].entry_id;
        ipc_ok(&f, "dismiss", serde_json::json!({"entry_id": entry_id}));

        let resp = ipc_call(&f, "undo_keep", serde_json::json!({"entry_id": entry_id}));
        assert_eq!(resp.error.unwrap().message, "not-kept");
        let listed = ipc_ok(&f, "list_kept", serde_json::json!({}));
        assert!(listed["kept"].as_array().unwrap().is_empty());

        arm_via_ipc(&f, "proj", Some(true));
        f.append_to_session(&path, "proj", name);
        let report = f.settle(at("2030-01-02T00:00:00Z")).await;
        assert_eq!(report.dismissed, 1, "{report:?}");
        assert!(f.shared.queue.lock().unwrap().dismissed_at_path(&path));
        assert!(live_entries(&f).is_empty());
    }

    /// The past-session picker reads one folder at a time: `list_pending`
    /// with a `project_id` returns that project's waiting sessions only, and
    /// refuses an id the daemon does not know rather than answering empty.
    #[tokio::test]
    async fn list_pending_filters_to_one_project_for_the_picker() {
        let f = WatcherFixture::new();
        f.write_session("alpha", "11111111-1111-1111-1111-111111111111", 0);
        f.write_session("alpha", "22222222-2222-2222-2222-222222222222", 0);
        f.write_session("beta", "33333333-3333-3333-3333-333333333333", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        let all = ipc_ok(&f, "list_pending", serde_json::json!({}));
        assert_eq!(all["pending"].as_array().unwrap().len(), 3);
        let alpha_id = super::super::policy::project_id_for(&project_key_for(Some(&abs(
            "Users/testuser/code/alpha",
        ))));
        let alpha = ipc_ok(
            &f,
            "list_pending",
            serde_json::json!({"project_id": alpha_id}),
        );
        let alpha = alpha["pending"].as_array().unwrap();
        assert_eq!(alpha.len(), 2);
        assert!(alpha.iter().all(|e| e["project_id"] == alpha_id));

        for (params, label) in [
            (
                serde_json::json!({"project_id": "p-unknown"}),
                "project-id-unrecognized",
            ),
            (serde_json::json!({"project_id": 7}), "project_id-invalid"),
        ] {
            let resp = ipc_call(&f, "list_pending", params);
            assert_eq!(resp.error.unwrap().message, label);
        }
    }

    /// Push a session file's mtime a day back, so a call answered at the
    /// wall clock (every IPC handler) reads it as quiescent.
    fn backdate(path: &Path) {
        let file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
        file.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(86_400))
            .unwrap();
    }

    fn alpha_key() -> String {
        project_key_for(Some(&abs("Users/testuser/code/alpha")))
    }

    fn row_states(rows: &[serde_json::Value]) -> Vec<String> {
        let mut states: Vec<String> = rows
            .iter()
            .map(|r| r["state"].as_str().unwrap().to_string())
            .collect();
        states.sort();
        states
    }

    /// The first-run picker lists a folder's past sessions whatever the
    /// queue knows of them: one waiting, one aged out, one never visited.
    /// The unvisited one carries date and size only -- nothing is loaded
    /// before the person chooses.
    #[tokio::test]
    async fn list_past_sessions_lists_queued_expired_and_unqueued_sessions() {
        let f = WatcherFixture::new();
        f.write_session("alpha", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        f.write_session("alpha", "22222222-2222-2222-2222-222222222222", 0);
        f.settle(at("2030-02-01T00:00:00Z")).await;
        let expired = f
            .shared
            .queue
            .lock()
            .unwrap()
            .expire(at("2030-02-05T00:00:00Z"), 30, false);
        assert_eq!(expired, 1);
        f.write_session("alpha", "33333333-3333-3333-3333-333333333333", 0);

        let rows = super::super::past_sessions::list_past_sessions(
            &f.shared,
            &alpha_key(),
            at("2030-02-06T00:00:00Z"),
        );
        let rows: Vec<serde_json::Value> = rows
            .iter()
            .map(|r| serde_json::to_value(r).unwrap())
            .collect();
        assert_eq!(rows.len(), 3, "{rows:?}");
        assert_eq!(row_states(&rows), vec!["expired", "not_queued", "pending"]);
        for row in &rows {
            assert_eq!(row["selectable"], true, "{row}");
            assert!(row["session_id"].as_str().is_some_and(|s| !s.is_empty()));
            if row["state"] == "not_queued" {
                assert!(row["title"].is_null(), "{row}");
                assert!(row["duration_secs"].is_null(), "{row}");
                assert!(row["entry_id"].is_null(), "{row}");
                assert!(row["started_at"].is_string(), "{row}");
                assert!(row["size_bytes"].as_u64().unwrap() > 0, "{row}");
            } else {
                assert!(row["entry_id"].is_string(), "{row}");
            }
        }
    }

    /// Review Focus 5: Rules can be shown seconds after Folders started the
    /// daemon, before any pass has run. The listing walks the declared
    /// sources itself, so the folder is known and its sessions are there.
    #[tokio::test]
    async fn list_past_sessions_lists_sessions_the_watcher_has_not_seen() {
        let f = WatcherFixture::new();
        for name in [
            "11111111-1111-1111-1111-111111111111",
            "22222222-2222-2222-2222-222222222222",
        ] {
            backdate(&f.write_session("alpha", name, 0));
        }
        assert!(f.shared.queue.lock().unwrap().all().is_empty());
        let project_id = super::super::policy::project_id_for(&alpha_key());
        let listed = ipc_ok(
            &f,
            "list_past_sessions",
            serde_json::json!({"project_id": project_id}),
        );
        let rows = listed["sessions"].as_array().unwrap();
        assert_eq!(rows.len(), 2, "{listed}");
        assert_eq!(listed["total"], 2);
        assert_eq!(listed["project_mode"], "notify_only");
        assert_eq!(row_states(rows), vec!["not_queued", "not_queued"]);
        assert!(rows.iter().all(|r| r["selectable"] == true));
    }

    /// Customize lists a repo's rule seconds after the first run started
    /// the daemon, before a session has queued. Asked with `include_found`,
    /// the listing walks the declared sources for repos with past
    /// sessions; asked without, it stays the configured and queued ones.
    #[tokio::test]
    async fn list_projects_includes_repos_found_on_disk_when_asked() {
        let f = WatcherFixture::new();
        for name in [
            "11111111-1111-1111-1111-111111111111",
            "22222222-2222-2222-2222-222222222222",
        ] {
            backdate(&f.write_session("alpha", name, 0));
        }
        assert!(f.shared.queue.lock().unwrap().all().is_empty());
        let project_id = super::super::policy::project_id_for(&alpha_key());

        let plain = ipc_ok(&f, "list_projects", serde_json::json!({}));
        assert!(
            plain["projects"]
                .as_array()
                .unwrap()
                .iter()
                .all(|p| p["project_id"] != serde_json::json!(project_id)),
            "{plain}"
        );

        let found = ipc_ok(
            &f,
            "list_projects",
            serde_json::json!({"include_found": true}),
        );
        let rows: Vec<&serde_json::Value> = found["projects"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|p| p["project_id"] == serde_json::json!(project_id))
            .collect();
        assert_eq!(rows.len(), 1, "{found}");
        let row = rows[0];
        assert_eq!(row["configured"], false);
        assert_eq!(row["mode"], "notify_only");
        assert_eq!(row["session_count"], 2);
        assert_eq!(row["project_label"], "alpha");
        assert_eq!(row["tools"][0]["source"], "claude-code");
        assert_eq!(row["tools"][0]["session_count"], 2);
    }

    /// A rule set on a repo only the walk has found is kept, and the repo
    /// then lists without `include_found` as a configured row.
    #[tokio::test]
    async fn set_project_mode_takes_the_id_of_a_repo_found_on_disk() {
        let f = WatcherFixture::new();
        backdate(&f.write_session("alpha", "11111111-1111-1111-1111-111111111111", 0));
        let project_id = super::super::policy::project_id_for(&alpha_key());
        ipc_ok(
            &f,
            "set_project_mode",
            serde_json::json!({"project_id": project_id, "mode": "ignore"}),
        );
        let listed = ipc_ok(&f, "list_projects", serde_json::json!({}));
        let row = listed["projects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["project_id"] == serde_json::json!(project_id))
            .expect("the repo lists once it has a rule")
            .clone();
        assert_eq!(row["configured"], true);
        assert_eq!(row["mode"], "ignore");

        let resp = ipc_call(
            &f,
            "set_project_mode",
            serde_json::json!({"project_id": "proj_0000000000000000", "mode": "ignore"}),
        );
        assert!(resp.error.is_some(), "an id nothing places is refused");
    }

    /// Fail closed: an id the daemon cannot place is refused, never answered
    /// with an empty list a shell would draw as "no past sessions".
    #[tokio::test]
    async fn list_past_sessions_refuses_an_unknown_project() {
        let f = WatcherFixture::new();
        f.write_session("alpha", "11111111-1111-1111-1111-111111111111", 0);
        for (params, label) in [
            (
                serde_json::json!({"project_id": "proj_0000000000000000"}),
                "project-id-unrecognized",
            ),
            (
                serde_json::json!({"project_id": "p-unknown"}),
                "project-id-unrecognized",
            ),
            (serde_json::json!({"project_id": 7}), "project_id-invalid"),
            (serde_json::json!({}), "project_id-invalid"),
        ] {
            let resp = ipc_call(&f, "list_past_sessions", params.clone());
            assert_eq!(resp.error.unwrap().message, label, "{params}");
        }
    }

    /// A folder set to Never still lists its sessions, so the picker can say
    /// "rule is Never", but none of them can be ticked.
    #[tokio::test]
    async fn list_past_sessions_marks_a_never_folder_unselectable() {
        let f = WatcherFixture::new();
        f.write_session("alpha", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        backdate(&f.write_session("alpha", "22222222-2222-2222-2222-222222222222", 0));
        ipc_ok(
            &f,
            "set_project_mode",
            serde_json::json!({"project_key": alpha_key(), "mode": "ignore"}),
        );
        let project_id = super::super::policy::project_id_for(&alpha_key());
        let listed = ipc_ok(
            &f,
            "list_past_sessions",
            serde_json::json!({"project_id": project_id}),
        );
        let rows = listed["sessions"].as_array().unwrap();
        assert_eq!(rows.len(), 2, "{listed}");
        assert_eq!(listed["project_mode"], "ignore");
        assert!(
            rows.iter()
                .all(|r| r["state"] == "never" && r["selectable"] == false),
            "{listed}"
        );
    }

    /// A session written moments ago may still be growing: it lists, but as
    /// `still_active`, and cannot be ticked.
    #[tokio::test]
    async fn list_past_sessions_marks_a_session_still_being_written() {
        let f = WatcherFixture::new();
        f.write_session("alpha", "11111111-1111-1111-1111-111111111111", 0);
        let project_id = super::super::policy::project_id_for(&alpha_key());
        let listed = ipc_ok(
            &f,
            "list_past_sessions",
            serde_json::json!({"project_id": project_id}),
        );
        let rows = listed["sessions"].as_array().unwrap();
        assert_eq!(rows.len(), 1, "{listed}");
        assert_eq!(rows[0]["state"], "still_active");
        assert_eq!(rows[0]["selectable"], false);
    }

    /// Hash-only on the wire: no session path, no folder path, no cwd.
    #[tokio::test]
    async fn list_past_sessions_puts_no_path_in_the_response() {
        let f = WatcherFixture::new();
        f.write_session("alpha", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        backdate(&f.write_session("alpha", "22222222-2222-2222-2222-222222222222", 0));
        let project_id = super::super::policy::project_id_for(&alpha_key());
        let resp = ipc_call(
            &f,
            "list_past_sessions",
            serde_json::json!({"project_id": project_id}),
        );
        assert!(resp.error.is_none(), "{resp:?}");
        assert_eq!(
            resp.result.as_ref().unwrap()["sessions"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        let wire = serde_json::to_string(&resp).unwrap();
        let tmp = f._dir.path().to_string_lossy().to_string();
        assert!(!wire.contains(&tmp), "{wire}");
        assert!(!wire.contains("Users/testuser"), "{wire}");
        assert!(!wire.contains("11111111-1111"), "{wire}");
        assert!(!wire.contains(".jsonl"), "{wire}");
    }

    // -- `include_past_sessions`: the picker's Continue --------------------

    /// `include_past_sessions` for the alpha fixture project, through the
    /// real async dispatcher.
    async fn include(f: &WatcherFixture, ids: &[String]) -> super::super::ipc::Response {
        include_in(f, &alpha_key(), ids).await
    }

    async fn include_in(
        f: &WatcherFixture,
        project_key: &str,
        ids: &[String],
    ) -> super::super::ipc::Response {
        super::super::ipc::handle_request_async(
            &f.shared,
            &super::super::ipc::Request {
                id: 1,
                method: "include_past_sessions".to_string(),
                params: serde_json::json!({
                    "project_id": super::super::policy::project_id_for(project_key),
                    "session_ids": ids,
                }),
            },
        )
        .await
    }

    fn sid(path: &Path) -> String {
        super::super::past_sessions::session_id_for(path)
    }

    /// A quiescent alpha session, written and backdated a day.
    fn past(f: &WatcherFixture, name: &str) -> PathBuf {
        let path = f.write_session("alpha", name, 0);
        backdate(&path);
        path
    }

    fn included_rows(f: &WatcherFixture) -> Vec<super::super::audit::AuditEntry> {
        super::super::audit::load(&f.shared.store)
            .unwrap()
            .into_iter()
            .filter(|e| e.action == "past-sessions-included")
            .collect()
    }

    /// The latest entry at `path` that is not superseded, if any.
    fn entry_at(f: &WatcherFixture, path: &Path) -> Option<QueueEntry> {
        f.shared
            .queue
            .lock()
            .unwrap()
            .all()
            .iter()
            .rev()
            .find(|e| e.path == path && e.state != QueueState::Superseded)
            .cloned()
    }

    const S1: &str = "11111111-1111-1111-1111-111111111111";
    const S2: &str = "22222222-2222-2222-2222-222222222222";
    const S3: &str = "33333333-3333-3333-3333-333333333333";

    /// The person ticks two of three: exactly those two are approved, as a
    /// person's approval, and one audit row says how many.
    #[tokio::test]
    async fn include_approves_only_the_chosen_subset() {
        let f = WatcherFixture::new();
        enrol(&f);
        let (a, b, c) = (past(&f, S1), past(&f, S2), past(&f, S3));
        // One already offered, two never visited.
        f.settle(at("2030-01-01T00:00:00Z")).await;
        let c_entry = entry_at(&f, &c).expect("settled");
        assert_eq!(c_entry.state, QueueState::Pending);

        let r = include(&f, &[sid(&a), sid(&b)]).await;
        assert!(r.error.is_none(), "{r:?}");
        let v = r.result.unwrap();
        assert_eq!(v["approved"], 2, "{v}");
        assert_eq!(v["skipped"].as_array().unwrap().len(), 0, "{v}");
        for path in [&a, &b] {
            let e = entry_at(&f, path).expect("approved entry");
            assert_eq!(e.state, QueueState::Approved);
            assert!(!e.approved_unattended, "a person's approval");
            assert!(e.previewed_envelope_digest.is_some(), "pinned to a preview");
            assert!(e.approved_at.is_some(), "held for the undo window");
        }
        assert_eq!(entry_at(&f, &c).unwrap().state, QueueState::Pending);
        let rows = included_rows(&f);
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0].detail.as_deref(), Some("2"));
        assert_eq!(rows[0].project_label.as_deref(), Some("alpha"));
    }

    /// The selection is a person's decision: it outlives the folder's rule
    /// going back to Ask, which retracts only unattended approvals.
    #[tokio::test]
    async fn include_survives_switching_the_folder_to_ask_me() {
        let f = WatcherFixture::new();
        enrol(&f);
        let a = past(&f, S1);
        // Known to the daemon, so the folder can be armed.
        f.settle(at("2030-01-01T00:00:00Z")).await;
        arm_via_ipc(&f, "alpha", Some(false));
        let r = include(&f, &[sid(&a)]).await;
        assert!(r.error.is_none(), "{r:?}");
        assert_eq!(r.result.unwrap()["approved"], 1);
        ipc_ok(
            &f,
            "set_project_mode",
            serde_json::json!({"project_key": alpha_key(), "mode": "notify_only"}),
        );
        let e = entry_at(&f, &a).unwrap();
        assert_eq!(e.state, QueueState::Approved);
        assert!(!e.approved_unattended);
    }

    /// Review Focus 1: today's session, ticked while the agent still writes
    /// it, is skipped by name and never queued half-written.
    #[tokio::test]
    async fn include_skips_a_session_that_is_not_quiescent() {
        let f = WatcherFixture::new();
        enrol(&f);
        let done = past(&f, S1);
        let live = f.write_session("alpha", S2, 0);
        let r = include(&f, &[sid(&done), sid(&live)]).await;
        assert!(r.error.is_none(), "{r:?}");
        let v = r.result.unwrap();
        assert_eq!(v["approved"], 1, "{v}");
        let skipped = v["skipped"].as_array().unwrap();
        assert_eq!(skipped.len(), 1, "{v}");
        assert_eq!(skipped[0]["session_id"], sid(&live));
        assert_eq!(skipped[0]["label"], "session-still-active");
        assert!(entry_at(&f, &live).is_none(), "nothing queued for it");
    }

    /// Review Focus 2: the folder turned Never between the listing and
    /// Continue. Every session is refused and no record of an inclusion is
    /// written.
    #[tokio::test]
    async fn include_is_refused_after_the_folder_turns_never() {
        let f = WatcherFixture::new();
        enrol(&f);
        let a = past(&f, S1);
        let b = past(&f, S2);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        let listed = ipc_ok(
            &f,
            "list_past_sessions",
            serde_json::json!({"project_id": super::super::policy::project_id_for(&alpha_key())}),
        );
        assert_eq!(listed["total"], 2);
        ipc_ok(
            &f,
            "set_project_mode",
            serde_json::json!({"project_key": alpha_key(), "mode": "ignore"}),
        );
        let r = include(&f, &[sid(&a), sid(&b)]).await;
        assert_eq!(r.error.unwrap().message, "project-mode-never");
        assert!(included_rows(&f).is_empty());
        assert!(
            !f.states().contains(&QueueState::Approved),
            "{:?}",
            f.states()
        );
    }

    /// Review Focus 4: one id from another folder, a path, or an empty
    /// string refuses the whole call before anything is approved.
    #[tokio::test]
    async fn include_refuses_the_whole_call_on_one_foreign_id() {
        let f = WatcherFixture::new();
        enrol(&f);
        let a = past(&f, S1);
        let foreign = f.write_session("beta", S2, 0);
        backdate(&foreign);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        for bad in [
            sid(&foreign),
            a.to_string_lossy().to_string(),
            String::new(),
            "sess_0000".to_string(),
        ] {
            let r = include(&f, &[sid(&a), bad.clone()]).await;
            let err = r.error.unwrap_or_else(|| panic!("{bad:?} must refuse"));
            assert_eq!(err.message, "session-id-unrecognized", "{bad:?}");
        }
        assert!(included_rows(&f).is_empty());
        assert!(!f.states().contains(&QueueState::Approved));
    }

    /// An offer that aged out is offered again and approved: the person
    /// chose it, so expiry is no answer.
    #[tokio::test]
    async fn include_revives_an_expired_session() {
        let f = WatcherFixture::new();
        enrol(&f);
        let a = past(&f, S1);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        let entry_id = entry_at(&f, &a).unwrap().entry_id;
        assert_eq!(
            f.shared
                .queue
                .lock()
                .unwrap()
                .expire(at("2030-03-01T00:00:00Z"), 30, false),
            1
        );
        let r = include(&f, &[sid(&a)]).await;
        assert!(r.error.is_none(), "{r:?}");
        assert_eq!(r.result.unwrap()["approved"], 1);
        let e = entry_at(&f, &a).unwrap();
        assert_eq!(e.entry_id, entry_id, "the same offer, revived");
        assert_eq!(e.state, QueueState::Approved);
    }

    /// The queue cap stops the watcher offering more; it does not stop a
    /// person choosing a session they can see.
    #[tokio::test]
    async fn include_lands_past_the_queue_cap() {
        let f = WatcherFixture::new();
        enrol(&f);
        let cap = f.shared.settings.lock().unwrap().max_queue_entries;
        assert_eq!(cap, 500, "the default cap, DEFAULT_MAX_QUEUE_ENTRIES");
        {
            let mut queue = f.shared.queue.lock().unwrap();
            for i in 0..cap {
                queue
                    .upsert(
                        QueueEntry {
                            entry_id: uuid::Uuid::new_v4(),
                            session_hash: format!("sha256:filler-{i}"),
                            source: "claude-code".into(),
                            project_key: "/elsewhere".into(),
                            project_label: "elsewhere".into(),
                            path: f._dir.path().join(format!("filler-{i}.jsonl")),
                            size_bytes: 1,
                            discovered_at: Utc::now(),
                            ..Default::default()
                        },
                        cap,
                    )
                    .unwrap();
            }
            assert!(!queue.load_can_land(&f._dir.path().join("new"), cap));
        }
        let a = past(&f, S1);
        let r = include(&f, &[sid(&a)]).await;
        assert!(r.error.is_none(), "{r:?}");
        assert_eq!(r.result.unwrap()["approved"], 1);
        assert_eq!(entry_at(&f, &a).unwrap().state, QueueState::Approved);
    }

    /// The record is written before anything moves: an audit log that cannot
    /// be written approves nothing, revives nothing and queues nothing.
    #[tokio::test]
    async fn include_writes_the_audit_row_first() {
        let f = WatcherFixture::new();
        enrol(&f);
        let a = past(&f, S1);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        let b = past(&f, S2);
        f.shared
            .store
            .write_daemon_file(crate::config::DAEMON_AUDIT_FILE, &[0xff, 0xfe, 0xff])
            .unwrap();
        let r = include(&f, &[sid(&a), sid(&b)]).await;
        assert_eq!(r.error.unwrap().message, "audit-write-failed");
        assert_eq!(entry_at(&f, &a).unwrap().state, QueueState::Pending);
        assert!(entry_at(&f, &b).is_none(), "nothing queued");
    }

    /// Including past sessions approves them, so it is refused whole under
    /// an enrollment whose scopes nobody chose: nothing is revived, queued,
    /// approved or recorded.
    #[tokio::test]
    async fn include_is_refused_while_consent_scopes_are_not_chosen() {
        let f = WatcherFixture::new();
        enrol(&f);
        set_chosen(&f, Some(false));
        let a = past(&f, S1);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        let b = past(&f, S2);
        let r = include(&f, &[sid(&a), sid(&b)]).await;
        assert_eq!(
            r.error.map(|e| e.message),
            Some(crate::config::CONSENT_SCOPES_NOT_CHOSEN.to_string())
        );
        assert_eq!(entry_at(&f, &a).unwrap().state, QueueState::Pending);
        assert!(entry_at(&f, &b).is_none(), "nothing queued");
        assert!(included_rows(&f).is_empty(), "nothing recorded");
    }

    /// The first-run bug, at the daemon: an enrollment is held and its scopes
    /// were never chosen, and a watch-only Start sends what Custom collected
    /// -- an Automatic rule left on a folder and past-session picks -- then
    /// approves everything. Every call is refused, and no pass approves or
    /// sends anything.
    #[tokio::test]
    async fn a_watch_only_start_under_an_unchosen_enrolment_sends_nothing() {
        let f = WatcherFixture::new();
        enrol(&f);
        set_chosen(&f, Some(false));
        let a = past(&f, S1);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        let b = past(&f, S2);
        let project_id = super::super::policy::project_id_for(&alpha_key());

        let rule = ipc_call(
            &f,
            "set_project_mode",
            serde_json::json!({"project_id": project_id, "mode": "auto_upload"}),
        );
        let picks = include(&f, &[sid(&a), sid(&b)]).await;
        let all = super::super::ipc::handle_request_async(
            &f.shared,
            &super::super::ipc::Request {
                id: 1,
                method: "approve".to_string(),
                params: serde_json::json!({"all": true}),
            },
        )
        .await;
        for r in [rule, picks, all] {
            assert_eq!(
                r.error.map(|e| e.message),
                Some(crate::config::CONSENT_SCOPES_NOT_CHOSEN.to_string())
            );
        }
        // Nothing approved means nothing for the uploader to send; an entry
        // approved before the hold is held there (see `daemon::tests`).
        f.settle(at("2030-01-02T00:00:00Z")).await;
        let queue = f.shared.queue.lock().unwrap();
        assert!(
            queue
                .all()
                .iter()
                .all(|e| e.state == QueueState::Pending && e.approved_scopes.is_none()),
            "nothing approved: {:?}",
            queue.all().iter().map(|e| e.state).collect::<Vec<_>>()
        );
    }

    /// `include_past_sessions` called directly over a walk taken now, as
    /// the IPC handler takes one.
    async fn include_direct(
        f: &WatcherFixture,
        ids: &[String],
        now: DateTime<Utc>,
    ) -> super::super::past_sessions::IncludeOutcome {
        let discovered = super::super::past_sessions::discover_sessions(&f.shared);
        super::super::past_sessions::include_past_sessions(
            &f.shared,
            &discovered,
            &alpha_key(),
            ids,
            now,
        )
        .await
        .expect("include")
    }

    /// Kristi b#3: the undo window runs from when the approval lands, not
    /// from when the call began. An include that took longer than the hold
    /// (here, one whose clock started an hour ago) still leaves the whole
    /// window, and says when it ends and which entries it covers, so a shell
    /// can offer Undo.
    #[tokio::test]
    async fn include_holds_for_the_undo_window_from_when_the_approval_lands() {
        let f = WatcherFixture::new();
        enrol(&f);
        f.shared.settings.lock().unwrap().approval_hold_secs = 600;
        let a = past(&f, S1);
        let started = Utc::now();
        let outcome = include_direct(&f, &[sid(&a)], started - chrono::Duration::hours(1)).await;
        assert_eq!(outcome.approved, 1, "{outcome:?}");
        let e = entry_at(&f, &a).unwrap();
        assert_eq!(outcome.approved_entry_ids, vec![e.entry_id]);
        assert!(e.approved_at.unwrap() >= started, "{:?}", e.approved_at);
        let hold_until = outcome.hold_until.expect("a hold to undo within");
        assert!(hold_until > Utc::now(), "{hold_until}");
        assert_eq!(Some(hold_until), e.hold_until(600));
    }

    /// Kristi a#1: for an evidence-admitted contributor, an include leaves
    /// out what a group approve leaves out. A queued session marked
    /// ineligible lists unselectable, and naming it anyway skips it with
    /// its own label, as does a never-offered one found ineligible on read.
    #[tokio::test]
    async fn include_leaves_out_an_ineligible_session_for_an_evidence_admitted_contributor() {
        let f = WatcherFixture::new();
        f.admitted_on_evidence();
        let queued = past(&f, S1);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        assert_eq!(
            entry_at(&f, &queued).unwrap().eligibility.as_deref(),
            Some(crate::daemon::contribution_eligibility::STATE_INELIGIBLE_PERMANENT)
        );
        let fresh = past(&f, S2);
        let listed = ipc_ok(
            &f,
            "list_past_sessions",
            serde_json::json!({"project_id": super::super::policy::project_id_for(&alpha_key())}),
        );
        let row = listed["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["session_id"] == sid(&queued))
            .unwrap()
            .clone();
        assert_eq!(row["state"], "ineligible", "{row}");
        assert_eq!(row["selectable"], false, "{row}");

        let r = include(&f, &[sid(&queued), sid(&fresh)]).await;
        assert!(r.error.is_none(), "{r:?}");
        let v = r.result.unwrap();
        assert_eq!(v["approved"], 0, "{v}");
        let mut labels: Vec<_> = v["skipped"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["label"].as_str().unwrap().to_string())
            .collect();
        labels.sort();
        assert_eq!(labels, vec!["session-ineligible", "session-ineligible"]);
        assert!(!f.states().contains(&QueueState::Approved));
    }

    /// Kristi a#3: an offer held for a person's review lists unselectable,
    /// since an include always skips it; the picker's count stays true.
    #[tokio::test]
    async fn list_past_sessions_marks_a_held_offer_unselectable() {
        let f = WatcherFixture::new();
        let a = past(&f, S1);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        {
            let mut queue = f.shared.queue.lock().unwrap();
            let id = queue.all()[0].entry_id;
            queue.set_state(
                id,
                QueueState::Pending,
                Some(crate::daemon::queue::REASONS_NEEDING_A_PERSON[0].to_string()),
            );
            assert!(queue.get(id).unwrap().held_for_review());
        }
        let listed = ipc_ok(
            &f,
            "list_past_sessions",
            serde_json::json!({"project_id": super::super::policy::project_id_for(&alpha_key())}),
        );
        let rows = listed["sessions"].as_array().unwrap();
        assert_eq!(rows.len(), 1, "{listed}");
        assert_eq!(rows[0]["session_id"], sid(&a));
        assert_eq!(rows[0]["state"], "held_for_review");
        assert_eq!(rows[0]["selectable"], false);
    }

    /// Kristi a#5: a revive is the person's choice and stands even when the
    /// approval cannot land -- here, watching only, with no enrollment to
    /// approve under. The session waits again, and the badge counts it.
    #[tokio::test]
    async fn include_revives_an_expired_session_even_when_the_approval_cannot_land() {
        let f = WatcherFixture::new();
        let a = past(&f, S1);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        f.shared
            .queue
            .lock()
            .unwrap()
            .expire(at("2030-03-01T00:00:00Z"), 30, false);
        let r = include(&f, &[sid(&a)]).await;
        assert!(r.error.is_none(), "{r:?}");
        let v = r.result.unwrap();
        assert_eq!(v["approved"], 0, "{v}");
        assert_eq!(v["skipped"][0]["label"], "not-enrolled", "{v}");
        assert_eq!(entry_at(&f, &a).unwrap().state, QueueState::Pending);
        let owed = crate::daemon::queue::decisions_owed(
            &f.shared.queue.lock().unwrap(),
            &f.shared.policy.lock().unwrap(),
            crate::daemon::settings::ScrubCheck::Automatic,
        );
        assert_eq!(owed, 1, "the revived session is a decision owed");
    }

    /// Kristi b#14: two sessions with identical bytes are one queue entry.
    /// The include approves it once, and names the second session a
    /// duplicate, so every session asked for is answered exactly once.
    #[tokio::test]
    async fn include_answers_two_sessions_with_identical_bytes_once_each() {
        let f = WatcherFixture::new();
        enrol(&f);
        let a = past(&f, S1);
        let b = a.with_file_name(format!("{S2}.jsonl"));
        std::fs::copy(&a, &b).unwrap();
        backdate(&b);
        let r = include(&f, &[sid(&a), sid(&b)]).await;
        assert!(r.error.is_none(), "{r:?}");
        let v = r.result.unwrap();
        assert_eq!(v["approved"], 1, "{v}");
        let skipped = v["skipped"].as_array().unwrap();
        assert_eq!(skipped.len(), 1, "{v}");
        assert_eq!(skipped[0]["label"], "session-duplicate", "{v}");
        assert_eq!(v["approved_entry_ids"].as_array().unwrap().len(), 1, "{v}");
    }

    /// Kristi b#4: Never set while an include is under way. The approval is
    /// the last barrier: an entry whose folder turned Never before the
    /// approval lands is skipped, never approved.
    #[tokio::test]
    async fn an_approval_skips_an_entry_whose_folder_turned_never() {
        let f = WatcherFixture::new();
        enrol(&f);
        let a = past(&f, S1);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        let id = entry_at(&f, &a).unwrap().entry_id;
        // The policy alone, not `set_project_mode`: the entry stays
        // `Pending`, as one an include created after its own check would.
        f.set_mode("alpha", ProjectMode::Ignore);
        let r = super::super::ipc::handle_request_async(
            &f.shared,
            &super::super::ipc::Request {
                id: 1,
                method: "approve".to_string(),
                params: serde_json::json!({"entry_id": id.to_string()}),
            },
        )
        .await;
        assert!(r.error.is_none(), "{r:?}");
        let v = r.result.unwrap();
        assert_eq!(v["approved"], 0, "{v}");
        assert_eq!(v["skipped"][0]["reason_label"], "project-mode-never", "{v}");
        assert_eq!(entry_at(&f, &a).unwrap().state, QueueState::Pending);
    }

    /// Kristi N5: a Never set after the include does not take the person's
    /// approval back, any more than Ask does.
    #[tokio::test]
    async fn include_survives_switching_the_folder_to_never() {
        let f = WatcherFixture::new();
        enrol(&f);
        let a = past(&f, S1);
        let r = include(&f, &[sid(&a)]).await;
        assert_eq!(r.result.unwrap()["approved"], 1);
        ipc_ok(
            &f,
            "set_project_mode",
            serde_json::json!({"project_key": alpha_key(), "mode": "ignore"}),
        );
        let e = entry_at(&f, &a).unwrap();
        assert_eq!(e.state, QueueState::Approved);
        assert!(!e.approved_unattended);
    }

    /// Owner decision (2026-10-05): sessions a person included do not count
    /// against the watcher's queue cap, so a large include never starves the
    /// folders the watcher offers from.
    #[tokio::test]
    async fn an_included_session_does_not_count_against_the_watchers_cap() {
        let f = WatcherFixture::new();
        enrol(&f);
        f.set_max_queue_entries(1);
        let a = past(&f, S1);
        let r = include(&f, &[sid(&a)]).await;
        assert_eq!(r.result.unwrap()["approved"], 1);
        let e = entry_at(&f, &a).unwrap();
        assert!(e.person_included, "{e:?}");
        assert!(
            f.shared
                .queue
                .lock()
                .unwrap()
                .load_can_land(&f._dir.path().join("new.jsonl"), 1),
            "the watcher still has its one place"
        );
        f.write_session("alpha", S2, 0);
        let report = f.settle(at("2030-01-01T00:00:00Z")).await;
        assert_eq!(report.queued, 1, "{report:?}");
    }

    /// Owner decision (2026-10-05): live person-included entries have a
    /// total limit. An include that could go past it is refused as a whole,
    /// with a fixed label, before any record or change.
    #[tokio::test]
    async fn include_is_refused_above_the_live_included_limit() {
        let f = WatcherFixture::new();
        enrol(&f);
        let limit = super::super::past_sessions::MAX_LIVE_INCLUDED_SESSIONS;
        {
            let mut queue = f.shared.queue.lock().unwrap();
            for i in 0..limit {
                queue
                    .upsert(
                        QueueEntry {
                            entry_id: uuid::Uuid::new_v4(),
                            session_hash: format!("sha256:included-{i}"),
                            source: "claude-code".into(),
                            project_key: "/elsewhere".into(),
                            project_label: "elsewhere".into(),
                            path: f._dir.path().join(format!("included-{i}.jsonl")),
                            size_bytes: 1,
                            discovered_at: Utc::now(),
                            state: QueueState::Approved,
                            person_included: true,
                            ..Default::default()
                        },
                        usize::MAX,
                    )
                    .unwrap();
            }
        }
        let a = past(&f, S1);
        let r = include(&f, &[sid(&a)]).await;
        assert_eq!(r.error.unwrap().message, "included-sessions-limit");
        assert!(included_rows(&f).is_empty());
        assert!(entry_at(&f, &a).is_none());
    }

    /// Owner decision (2026-10-05): the picker lists a folder's newest
    /// sessions up to the per-include limit and says how many more there
    /// are, so "Include every past session" is one call that fits.
    #[tokio::test]
    async fn list_past_sessions_lists_the_newest_up_to_the_limit_and_counts_the_rest() {
        let f = WatcherFixture::new();
        let limit = super::super::past_sessions::MAX_SESSIONS_PER_INCLUDE;
        for i in 0..limit + 2 {
            past(&f, &format!("{:08x}-1111-4111-8111-111111111111", i));
        }
        let listed = ipc_ok(
            &f,
            "list_past_sessions",
            serde_json::json!({"project_id": super::super::policy::project_id_for(&alpha_key())}),
        );
        assert_eq!(listed["sessions"].as_array().unwrap().len(), limit);
        assert_eq!(listed["total"], limit);
        assert_eq!(listed["not_listed"], 2);
    }

    /// Kristi b#17: an uploaded, unchanged session is not offered again by
    /// an include: it answers `not-pending`.
    #[tokio::test]
    async fn include_refuses_an_uploaded_unchanged_session() {
        let f = WatcherFixture::new();
        enrol(&f);
        let a = past(&f, S1);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        {
            let mut queue = f.shared.queue.lock().unwrap();
            let id = queue.all()[0].entry_id;
            queue.set_state(id, QueueState::Uploaded, None);
        }
        let r = include(&f, &[sid(&a)]).await;
        let v = r.result.unwrap();
        assert_eq!(v["approved"], 0, "{v}");
        assert_eq!(v["skipped"][0]["label"], "not-pending", "{v}");
    }

    /// Kristi b#13: an expired offer whose session changed since is not
    /// revived with its old hash; the session is read again and offered
    /// fresh, so what is approved is what is there now.
    #[tokio::test]
    async fn include_reoffers_an_expired_session_that_changed() {
        let f = WatcherFixture::new();
        enrol(&f);
        let a = past(&f, S1);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        let old = entry_at(&f, &a).unwrap();
        f.shared
            .queue
            .lock()
            .unwrap()
            .expire(at("2030-03-01T00:00:00Z"), 30, false);
        f.append_to_session(&a, "alpha", S1);
        backdate(&a);
        let r = include(&f, &[sid(&a)]).await;
        assert_eq!(r.result.unwrap()["approved"], 1);
        let e = entry_at(&f, &a).unwrap();
        assert_ne!(e.entry_id, old.entry_id);
        assert_ne!(e.session_hash, old.session_hash);
        assert_eq!(e.state, QueueState::Approved);
    }

    /// Kristi a#4: whether a grouped session is still being written is
    /// judged at the read from a fresh walk, not from the walk the caller
    /// took before: a delegated transcript written in between holds it.
    #[tokio::test]
    async fn include_judges_a_grouped_session_from_a_fresh_walk() {
        let f = WatcherFixture::new();
        enrol(&f);
        let a = past(&f, S1);
        let stale = super::super::past_sessions::discover_sessions(&f.shared);
        f.write_subagent("alpha", S1, "agent-1");
        let outcome = super::super::past_sessions::include_past_sessions(
            &f.shared,
            &stale,
            &alpha_key(),
            &[sid(&a)],
            Utc::now(),
        )
        .await
        .expect("include");
        assert_eq!(outcome.approved, 0, "{outcome:?}");
        assert_eq!(outcome.skipped[0].label, "session-still-active");
        assert!(entry_at(&f, &a).is_none());
    }

    #[tokio::test]
    async fn a_dismissed_session_is_not_re_offered_after_it_grows() {
        // "Not this one" is a decision about the conversation, not about the
        // byte range it happened to have when the card was drawn. The
        // dismissal used to be recorded against the content hash alone: the
        // next few keystrokes in the same session produced a new hash, the
        // watcher had nothing telling it the contributor had already said
        // no, and `replace_live_at_path` pushed a fresh `Pending` card for
        // the very session that had just been declined.
        let f = WatcherFixture::new();
        let name = "11111111-1111-1111-1111-111111111111";
        let path = f.write_session("proj", name, 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        assert_eq!(f.states(), vec![QueueState::Pending]);
        let entry_id = f.shared.queue.lock().unwrap().pending()[0].entry_id;

        let r = crate::daemon::ipc::handle_request(
            &f.shared,
            &serde_json::from_value(serde_json::json!({
                "id": 1,
                "method": "dismiss",
                "params": { "entry_id": entry_id.to_string() },
            }))
            .unwrap(),
        );
        assert!(r.error.is_none(), "{r:?}");
        assert!(
            f.shared.queue.lock().unwrap().pending().is_empty(),
            "the dismissal must take the card off the pending list at once"
        );

        f.append_to_session(&path, "proj", name);
        f.settle(at("2030-01-02T00:00:00Z")).await;

        let queue = f.shared.queue.lock().unwrap();
        assert!(
            !queue
                .all()
                .iter()
                .any(|e| matches!(e.state, QueueState::Pending | QueueState::Approved)),
            "a declined session must not come back the moment it grows: {:?}",
            queue.all()
        );
    }

    #[tokio::test]
    async fn a_dismissed_session_is_not_re_offered_by_a_standing_opt_in() {
        // The same decision, in an armed project. Arming a project is a
        // standing "yes" to sessions the contributor has not ruled on; it is
        // not an override of one they have explicitly declined. So the
        // re-offer must not come back as `Approved` either -- that one needs
        // no second click and the uploader would send it unattended.
        let f = WatcherFixture::new();
        let name = "11111111-1111-1111-1111-111111111111";
        let path = f.write_session("proj", name, 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        let entry_id = f.shared.queue.lock().unwrap().pending()[0].entry_id;
        {
            let mut queue = f.shared.queue.lock().unwrap();
            queue.set_state(
                entry_id,
                QueueState::Refused,
                Some(crate::daemon::queue::REASON_DISMISSED.to_string()),
            );
        }

        f.set_mode("proj", ProjectMode::AutoUpload);
        f.append_to_session(&path, "proj", name);
        f.settle(at("2030-01-02T00:00:00Z")).await;

        let queue = f.shared.queue.lock().unwrap();
        assert!(
            !queue
                .all()
                .iter()
                .any(|e| matches!(e.state, QueueState::Pending | QueueState::Approved)),
            "{:?}",
            queue.all()
        );
    }

    #[tokio::test]
    async fn ignoring_a_project_clears_what_is_already_waiting() {
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        assert_eq!(f.shared.queue.lock().unwrap().pending().len(), 1);

        f.set_mode_via_ipc("proj", ProjectMode::Ignore);

        let queue = f.shared.queue.lock().unwrap();
        assert!(queue.pending().is_empty(), "{:?}", queue.all());
        assert_eq!(
            queue.all()[0].reason_label.as_deref(),
            Some(crate::daemon::queue::REASON_PROJECT_IGNORED)
        );
    }

    #[tokio::test]
    async fn un_ignoring_a_project_lets_its_sessions_be_offered_again() {
        // The confirmation copy promises this is undoable in Settings. Without
        // this test that promise is unverified.
        let f = WatcherFixture::new();
        let path = f.write_session("proj", "22222222-2222-2222-2222-222222222222", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        f.set_mode_via_ipc("proj", ProjectMode::Ignore);
        assert!(f.shared.queue.lock().unwrap().pending().is_empty());

        f.set_mode_via_ipc("proj", ProjectMode::NotifyOnly);
        f.append_to_session(&path, "proj", "22222222-2222-2222-2222-222222222222");
        f.settle(at("2030-01-02T00:00:00Z")).await;

        assert!(
            !f.shared.queue.lock().unwrap().pending().is_empty(),
            "un-ignoring must let the watcher offer the project again"
        );
    }

    #[tokio::test]
    async fn un_ignoring_a_project_re_offers_a_session_that_never_changes() {
        // The ordinary case, and the one the confirmation copy is actually
        // about: the sessions cleared by an ignore are *finished*. The work
        // is done, the files will never be written to again. If undo only
        // works for a session that happens to grow afterwards, "You can undo
        // this in Settings" is false for every trace it was written for.
        let f = WatcherFixture::new();
        f.write_session("proj", "33333333-3333-3333-3333-333333333333", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        assert_eq!(f.shared.queue.lock().unwrap().pending().len(), 1);

        f.set_mode_via_ipc("proj", ProjectMode::Ignore);
        assert!(f.shared.queue.lock().unwrap().pending().is_empty());

        f.set_mode_via_ipc("proj", ProjectMode::NotifyOnly);
        // Deliberately no `append_to_session`: the file is untouched from
        // here on, exactly as a finished session would be.
        f.settle(at("2030-01-02T00:00:00Z")).await;

        assert!(
            !f.shared.queue.lock().unwrap().pending().is_empty(),
            "un-ignoring must re-offer a session that never changes again: {:?}",
            f.shared.queue.lock().unwrap().all()
        );
    }

    #[tokio::test]
    async fn a_dismissed_session_costs_no_further_reads() {
        // The skip belongs in front of `source.load`, not after it. A
        // conversation the contributor declined and then kept working in
        // would otherwise be read, parsed and group-hashed on every poll
        // for the rest of its life, for a result the queue throws away.
        let f = WatcherFixture::new();
        let name = "11111111-1111-1111-1111-111111111111";
        let path = f.write_session("proj", name, 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        let entry_id = f.shared.queue.lock().unwrap().pending()[0].entry_id;
        {
            let mut queue = f.shared.queue.lock().unwrap();
            queue.set_state(
                entry_id,
                QueueState::Refused,
                Some(crate::daemon::queue::REASON_DISMISSED.to_string()),
            );
        }

        f.append_to_session(&path, "proj", name);
        let c = loads();
        f.settle_counted(at("2030-01-02T00:00:00Z"), &c);
        assert_eq!(count(&c), 0, "a declined session must not be re-read");
    }

    /// Enroll the fixture, so `approve` has a config to build an envelope
    /// against. Without one it skips every entry `not-enrolled` and never
    /// reaches the size check at all.
    fn enrol(f: &WatcherFixture) {
        let device = crate::identity::DeviceIdentity::load_or_generate(&f.shared.store).unwrap();
        let cfg = crate::config::ContributorConfig {
            inference_receipt_endpoint: None,
            consent_scopes_chosen: Some(true),
            witness_origin: None,
            account_identity: None,
            inference_receipt_check_attestation: false,
            schema_version: crate::config::CONTRIBUTOR_CONFIG_SCHEMA_VERSION.into(),
            issuer_url: "http://issuer.invalid".into(),
            ingest_url: "http://ingest.invalid".into(),
            audience: "trace-commons-upload".into(),
            tenant_id: "tenant-abc".into(),
            instance_id: "instance-1".into(),
            user_subject: "alice".into(),
            device_key_id: device.device_key_id.clone(),
            consent_scopes: vec!["debugging_evaluation".into()],
            allowed_hosts: None,
            display_handle: None,
            public_bio: None,
            public_since: None,
            witness: None,
        };
        f.shared.store.save_config(&cfg).unwrap();
    }

    /// A real source whose `load` always fails, so a test can choose which
    /// *kind* of failure the pass sees.
    ///
    /// Wrapping the genuine adapter rather than faking one keeps discovery,
    /// grouping and eligibility exactly as they are in production: the only
    /// thing that differs is the one call this is about.
    struct RefusingSource {
        inner: Box<dyn TraceSource>,
        err: fn() -> anyhow::Error,
    }

    impl TraceSource for RefusingSource {
        fn name(&self) -> &'static str {
            self.inner.name()
        }
        fn discover(&self) -> Result<Vec<SessionRef>> {
            self.inner.discover()
        }
        fn load(&self, _r: &SessionRef) -> Result<crate::source::SessionTranscript> {
            Err((self.err)())
        }
    }

    /// The refusal `source::codex` raises for a rollout past its byte
    /// budget, built here rather than by writing a 512 MiB file: this is a
    /// test about what the *watcher* does with the refusal, and the refusal
    /// itself is pinned in `source::codex`'s own suite.
    fn too_large() -> anyhow::Error {
        crate::source::SessionTooLarge {
            label: "rollout-too-large",
            declared_bytes: crate::source::MAX_SESSION_BYTES + 1,
            budget_bytes: crate::source::MAX_SESSION_BYTES,
        }
        .into()
    }

    /// A read that failed because of what the machine was doing at that
    /// instant, not because of what the session is.
    fn transient_io() -> anyhow::Error {
        std::io::Error::from(std::io::ErrorKind::PermissionDenied).into()
    }

    impl WatcherFixture {
        /// One pass over sources that refuse every `load` with `err`.
        fn tick_refusing(&self, now: DateTime<Utc>, err: fn() -> anyhow::Error) -> TickReport {
            let (max_queue_entries, source_roots) = {
                let s = self.shared.settings.lock().unwrap();
                (s.max_queue_entries, s.source_roots(&self.shared.store))
            };
            let sources = all_sources(&source_roots)
                .into_iter()
                .map(|inner| Box::new(RefusingSource { inner, err }) as Box<dyn TraceSource>)
                .collect();
            tick_over(&self.shared, now, sources, &source_roots, max_queue_entries).unwrap()
        }

        fn health_label(&self) -> Option<String> {
            self.shared.health.lock().unwrap().last_error_label.clone()
        }
    }

    #[tokio::test]
    async fn a_session_refused_by_name_is_counted_and_flagged() {
        // The bug: the pass used to drop `source.load`'s error on the floor
        // with a bare `continue`. `source::codex` declines an oversized
        // rollout *by name*, and its comment says so deliberately -- and
        // then nothing counted it, nothing recorded it, and no shell could
        // ever say why a session the contributor finished never appeared.
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        let now = at("2030-01-01T00:00:00Z");
        f.tick_refusing(now, too_large);
        let r = f.tick_refusing(now, too_large);

        assert_eq!(r.unloadable, 1, "the failure must be counted: {r:?}");
        assert_eq!(r.too_large, 1, "and classified: {r:?}");
        assert_eq!(
            f.health_label().as_deref(),
            Some(health::LABEL_SESSION_TOO_LARGE),
            "a refusal that recurs on every poll must reach the status surface"
        );
    }

    #[tokio::test]
    async fn a_transient_read_failure_is_counted_but_raises_no_standing_flag() {
        // The other half of the classification. A read that failed because
        // of what the machine was doing at that instant will very likely
        // succeed on the next poll sixty seconds later, and a status flag
        // that a single blip pins on a healthy daemon is worse than no flag
        // at all. It is still counted -- nothing is discarded unseen.
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        let now = at("2030-01-01T00:00:00Z");
        f.tick_refusing(now, transient_io);
        let r = f.tick_refusing(now, transient_io);

        assert_eq!(r.unloadable, 1, "{r:?}");
        assert_eq!(r.too_large, 0, "an IO blip is not a verdict: {r:?}");
        assert_eq!(
            f.health_label(),
            None,
            "one failed read must not flag the daemon"
        );
    }

    #[tokio::test]
    async fn unsupported_export_version_is_visible_and_resolves_after_repair() {
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        let now = at("2030-01-01T00:00:00Z");
        let refusal = || crate::source::opencode::UnsupportedExportVersion.into();
        f.tick_refusing(now, refusal);
        f.tick_refusing(now, refusal);
        assert_eq!(
            f.health_label().as_deref(),
            Some(health::LABEL_OPENCODE_EXPORT_VERSION_UNSUPPORTED)
        );
        f.settle(at("2030-01-02T00:00:00Z")).await;
        assert_eq!(f.health_label(), None);
    }

    #[tokio::test]
    async fn a_full_pass_that_reads_everything_retracts_the_flag() {
        // A condition that cannot retract itself masks every
        // lower-precedence one forever, so the flag has to come off when
        // the corpus is readable again -- and only a pass that asked every
        // source what it has is entitled to say so.
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        let now = at("2030-01-01T00:00:00Z");
        f.tick_refusing(now, too_large);
        f.tick_refusing(now, too_large);
        assert_eq!(
            f.health_label().as_deref(),
            Some(health::LABEL_SESSION_TOO_LARGE)
        );

        f.settle(at("2030-01-02T00:00:00Z")).await;
        assert_eq!(
            f.health_label(),
            None,
            "the session loads now; the flag must not outlive the condition"
        );
    }

    #[tokio::test]
    async fn a_pipeline_refusal_is_not_a_dismissal_and_still_re_offers() {
        // `Refused` is also what the pipeline records when it will not send
        // a trace -- a residual secret, an unavailable privacy filter. That
        // is the daemon's verdict on some bytes, not the contributor's on
        // the conversation, so a grown session must still be offered again.
        // Only the dismissal label suppresses the re-offer.
        let f = WatcherFixture::new();
        let name = "11111111-1111-1111-1111-111111111111";
        let path = f.write_session("proj", name, 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        let entry_id = f.shared.queue.lock().unwrap().pending()[0].entry_id;
        {
            let mut queue = f.shared.queue.lock().unwrap();
            queue.set_state(
                entry_id,
                QueueState::Refused,
                Some("residual-secret".to_string()),
            );
        }

        f.append_to_session(&path, "proj", name);
        f.settle(at("2030-01-02T00:00:00Z")).await;

        let queue = f.shared.queue.lock().unwrap();
        assert_eq!(queue.pending().len(), 1, "{:?}", queue.all());
    }

    #[tokio::test]
    async fn a_queued_session_that_grew_is_loaded_again_and_supersedes() {
        // The skip must not swallow the supersede path: the offer describes
        // content, the content moved, so the old offer dies and a fresh one
        // is made.
        let f = WatcherFixture::new();
        let name = "11111111-1111-1111-1111-111111111111";
        let path = f.write_session("proj", name, 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        let first_hash = {
            let queue = f.shared.queue.lock().unwrap();
            queue.all()[0].session_hash.clone()
        };

        f.append_to_session(&path, "proj", name);
        let c = loads();
        f.settle_counted(at("2030-01-02T00:00:00Z"), &c);
        assert_eq!(count(&c), 1, "a grown session must be re-read exactly once");

        let queue = f.shared.queue.lock().unwrap();
        assert_eq!(queue.all().len(), 2, "{:?}", queue.all());
        let old = queue
            .all()
            .iter()
            .find(|e| e.session_hash == first_hash)
            .unwrap();
        assert_eq!(old.state, QueueState::Superseded);
        assert_eq!(
            old.reason_label.as_deref(),
            Some(crate::daemon::queue::REASON_CHANGED)
        );
        assert_eq!(queue.pending().len(), 1, "exactly one live offer");
        assert_ne!(queue.pending()[0].session_hash, first_hash);
    }

    /// Nudge value addendum, 4.4: an entry is minted with its local-estimate
    /// features, and a session that grew is minted afresh, so the
    /// replacement's features describe the new content and the old entry's
    /// are left behind with it.
    #[tokio::test]
    async fn a_grown_sessions_replacement_carries_fresh_estimate_features() {
        let f = WatcherFixture::new();
        let name = "11111111-1111-1111-1111-111111111111";
        let path = f.write_session("proj", name, 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        let first = {
            let queue = f.shared.queue.lock().unwrap();
            queue.all()[0].clone()
        };
        let first_features = first
            .estimate_features
            .clone()
            .expect("a minted entry carries features");
        assert!(first_features.content_bytes > 0, "{first_features:?}");

        f.append_to_session(&path, "proj", name);
        let c = loads();
        f.settle_counted(at("2030-01-02T00:00:00Z"), &c);

        let queue = f.shared.queue.lock().unwrap();
        let fresh = queue.pending()[0];
        assert_ne!(fresh.session_hash, first.session_hash);
        let fresh_features = fresh
            .estimate_features
            .as_ref()
            .expect("the replacement is minted with features");
        assert!(
            fresh_features.content_bytes > first_features.content_bytes,
            "{fresh_features:?} vs {first_features:?}"
        );
    }

    /// Six waiting sessions, settled, then stripped of their features as an
    /// entry queued before the field existed would be.
    async fn six_without_features() -> WatcherFixture {
        let f = WatcherFixture::new();
        for i in 1..=6_u8 {
            let name = format!("{i}{i}{i}{i}{i}{i}{i}{i}-1111-1111-1111-111111111111");
            f.write_session("proj", &name, 0);
        }
        f.settle(at("2030-01-01T00:00:00Z")).await;
        f.shared
            .queue
            .lock()
            .unwrap()
            .clear_estimate_features_for_test();
        f
    }

    fn with_features(f: &WatcherFixture) -> usize {
        f.shared
            .queue
            .lock()
            .unwrap()
            .pending()
            .iter()
            .filter(|e| e.estimate_features.is_some())
            .count()
    }

    /// OWNER DECISION E13: entries without features are backfilled at most
    /// `ESTIMATE_BACKFILL_PER_PASS` per pass, each re-read through its own
    /// adapter, so a large old queue costs a few loads a pass, not all of
    /// them at once.
    #[tokio::test]
    async fn backfill_loads_at_most_the_bound_per_pass() {
        let f = six_without_features().await;
        assert_eq!(with_features(&f), 0);
        assert_eq!(f.shared.queue.lock().unwrap().pending().len(), 6);

        let c = loads();
        f.tick_counted(at("2030-01-02T00:00:00Z"), &c);
        assert_eq!(count(&c), ESTIMATE_BACKFILL_PER_PASS);
        assert_eq!(with_features(&f), ESTIMATE_BACKFILL_PER_PASS);

        let c = loads();
        f.tick_counted(at("2030-01-02T00:01:00Z"), &c);
        assert_eq!(count(&c), 6 - ESTIMATE_BACKFILL_PER_PASS);
        assert_eq!(with_features(&f), 6);

        // Nothing left to backfill: an unchanged queue is not re-read.
        let c = loads();
        f.tick_counted(at("2030-01-02T00:02:00Z"), &c);
        assert_eq!(count(&c), 0);

        // The backfilled features are the ones a fresh mint records, and
        // they persist with the queue.
        let reloaded = crate::daemon::queue::Queue::load(&f.shared.store).unwrap();
        assert_eq!(
            reloaded
                .pending()
                .iter()
                .filter(|e| e.estimate_features.is_some())
                .count(),
            6
        );
    }

    /// Never while a preview builds or waits to: the preview has the
    /// machine first (OWNER DECISION E13).
    #[tokio::test]
    async fn backfill_waits_while_a_preview_builds() {
        let f = six_without_features().await;
        let entry_id = f.shared.queue.lock().unwrap().pending()[0].entry_id;
        f.shared.previews.request(
            entry_id,
            crate::daemon::preview_scheduler::PreviewKey::for_entry(
                std::path::Path::new("/tmp/previewing.jsonl"),
                1,
                "fingerprint".to_string(),
            ),
            1,
        );
        let c = loads();
        f.tick_counted(at("2030-01-02T00:00:00Z"), &c);
        assert_eq!(count(&c), 0, "queued preview");
        let job = f.shared.previews.take_next().unwrap();
        f.tick_counted(at("2030-01-02T00:01:00Z"), &c);
        assert_eq!(count(&c), 0, "running preview");
        assert_eq!(with_features(&f), 0);
        f.shared.previews.finish(
            &job,
            crate::daemon::preview_scheduler::PreviewOutcome::Failed {
                code: "test",
                label: "test",
            },
        );

        // A preview built directly, outside the scheduler, holds it too.
        {
            let _building = f.shared.preview_build_started();
            f.tick_counted(at("2030-01-02T00:02:00Z"), &c);
            assert_eq!(count(&c), 0, "direct preview");
        }
        f.tick_counted(at("2030-01-02T00:03:00Z"), &c);
        assert_eq!(count(&c), ESTIMATE_BACKFILL_PER_PASS);
    }

    /// A session whose bytes moved since the entry was minted is not given
    /// features from the new bytes: the watcher's own path supersedes it,
    /// and the replacement is minted with its own.
    #[tokio::test]
    async fn backfill_never_attaches_features_of_other_bytes() {
        let f = WatcherFixture::new();
        let name = "11111111-1111-1111-1111-111111111111";
        let path = f.write_session("proj", name, 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        let old_hash = f.shared.queue.lock().unwrap().pending()[0]
            .session_hash
            .clone();
        f.shared
            .queue
            .lock()
            .unwrap()
            .clear_estimate_features_for_test();
        f.append_to_session(&path, "proj", name);
        let c = loads();
        f.settle_counted(at("2030-01-02T00:00:00Z"), &c);
        let queue = f.shared.queue.lock().unwrap();
        let old = queue
            .all()
            .iter()
            .find(|e| e.session_hash == old_hash)
            .unwrap();
        assert!(old.estimate_features.is_none());
        assert_eq!(old.state, QueueState::Superseded);
        assert!(queue.pending()[0].estimate_features.is_some());
    }

    #[tokio::test]
    async fn a_new_subagent_reloads_even_though_the_parent_files_own_stat_is_unchanged() {
        // The trap a naive pre-check falls into. A delegated transcript
        // lands beside the session under `<uuid>/subagents/`; the parent
        // file itself is untouched, so a check against the parent's own
        // stat would call this "unchanged" and never re-offer the
        // conversation. The observation compared is the group's, which is
        // why `SessionRef::size_bytes` and `group_modified_at` exist.
        let f = WatcherFixture::new();
        let session = "11111111-1111-1111-1111-111111111111";
        let parent = f.write_session("proj", session, 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        let first_hash = {
            let queue = f.shared.queue.lock().unwrap();
            queue.all()[0].session_hash.clone()
        };
        let before = std::fs::metadata(&parent).unwrap();

        f.write_subagent("proj", session, "agent-a");
        let after = std::fs::metadata(&parent).unwrap();
        assert_eq!(
            before.len(),
            after.len(),
            "the parent file must be untouched"
        );
        assert_eq!(
            before.modified().unwrap(),
            after.modified().unwrap(),
            "the parent file's own mtime must be untouched -- that is the whole point"
        );

        let c = loads();
        f.settle_counted(at("2030-01-02T00:00:00Z"), &c);
        assert_eq!(count(&c), 1, "the group grew, so it must be re-read");

        let queue = f.shared.queue.lock().unwrap();
        let old = queue
            .all()
            .iter()
            .find(|e| e.session_hash == first_hash)
            .unwrap();
        assert_eq!(old.state, QueueState::Superseded);
        assert_eq!(queue.pending().len(), 1);
        assert_eq!(queue.pending()[0].subagent_count, 1);
    }

    #[tokio::test]
    async fn a_standing_opt_in_still_reaches_an_entry_the_skip_path_finds() {
        // The one thing the discarded per-poll work did do: re-apply a
        // project's standing `auto_upload` to an entry that has since been
        // put back to `Pending`. Skipping the load must not skip that, or
        // arming a project would stop applying to entries already offered.
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        assert_eq!(f.states(), vec![QueueState::Pending]);

        f.set_mode("proj", ProjectMode::AutoUpload);
        let c = loads();
        let report = f.tick_counted(at("2030-01-01T00:01:00Z"), &c);
        assert_eq!(count(&c), 0, "re-approving must not cost a re-read");
        assert_eq!(report.auto_ready, 1, "{report:?}");
        assert_eq!(f.states(), vec![QueueState::Approved]);
    }

    #[tokio::test]
    async fn an_ignored_project_with_a_queued_entry_is_still_reported_ignored() {
        // The skip path reports the same way the load path did, from the
        // entry's own project key rather than a re-resolved cwd.
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        f.set_mode("proj", ProjectMode::Ignore);
        let c = loads();
        let report = f.tick_counted(at("2030-01-01T00:01:00Z"), &c);
        assert_eq!(report.ignored, 1, "{report:?}");
        assert_eq!(count(&c), 0);
    }

    /// U4a: an offer records when its session was last written, from the
    /// same observation it was judged on -- for a claude-code session, the
    /// group's newest write, so a conversation whose delegated transcript
    /// was written after its parent went quiet is idle only from then.
    #[tokio::test]
    async fn a_minted_entry_records_the_groups_last_write() {
        let f = WatcherFixture::new();
        let session = "11111111-1111-1111-1111-111111111111";
        let parent = f.write_session("proj", session, 0);
        let sub = f.write_subagent("proj", session, "agent-a");
        let set = |path: &Path, days: u64| {
            std::fs::OpenOptions::new()
                .write(true)
                .open(path)
                .unwrap()
                .set_modified(
                    std::time::SystemTime::now() - std::time::Duration::from_secs(days * 86_400),
                )
                .unwrap();
            DateTime::<Utc>::from(std::fs::metadata(path).unwrap().modified().unwrap())
        };
        let parent_written = set(&parent, 3);
        let sub_written = set(&sub, 2);
        f.settle(at("2030-01-01T00:00:00Z")).await;

        let queue = f.shared.queue.lock().unwrap();
        let e = &queue.all()[0];
        assert_eq!(e.last_modified_at, Some(sub_written));
        assert_ne!(e.last_modified_at, Some(parent_written));
        assert_eq!(
            e.last_modified_at, e.observed_modified_at,
            "minted from the one observation the offer was judged on"
        );
    }

    #[tokio::test]
    async fn a_queue_entry_records_the_observation_it_was_built_from() {
        // The comparison data lives on the entry, so it cannot drift from
        // the queue it describes.
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        let queue = f.shared.queue.lock().unwrap();
        let e = &queue.all()[0];
        let observed = e
            .observed_modified_at
            .expect("the entry must record its mtime");
        assert!(
            queue
                .unchanged_offer_at_path(&e.path, e.size_bytes, observed)
                .is_some(),
            "the recorded observation must be the one the next poll compares against"
        );
    }

    /// Overwrite the daemon state file with bytes a save would never
    /// produce, so a later write is detectable by the sentinel being gone.
    /// The in-memory state stays authoritative -- the file is only read at
    /// startup -- so this observes writes without disturbing the tick.
    fn plant_state_sentinel(f: &WatcherFixture) {
        std::fs::write(
            f.shared.store.daemon_path(crate::config::DAEMON_STATE_FILE),
            b"SENTINEL",
        )
        .unwrap();
    }

    fn state_sentinel_survived(f: &WatcherFixture) -> bool {
        std::fs::read(f.shared.store.daemon_path(crate::config::DAEMON_STATE_FILE)).unwrap()
            == b"SENTINEL"
    }

    #[tokio::test]
    async fn a_tick_that_moved_nothing_does_not_rewrite_the_state_file() {
        // The second remaining per-poll cost. Every tick re-serialized the
        // whole `DaemonState` and wrote it with an fsync -- 1.24 MB a minute
        // on the reported machine -- even when the pass changed nothing.
        // `observe` runs for every path on every poll, which is why this is
        // asserted against writes rather than against a dirty flag: the
        // bookkeeping is touched either way, and what must not happen is
        // the write.
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        assert_eq!(f.queue_len(), 1);

        plant_state_sentinel(&f);
        for minute in 1..=3 {
            tick(&f.shared, at(&format!("2030-01-01T00:0{minute}:00Z")))
                .await
                .unwrap();
        }
        assert!(
            state_sentinel_survived(&f),
            "three idle polls must not rewrite the state file"
        );
    }

    #[tokio::test]
    async fn a_tick_that_saw_something_new_does_rewrite_the_state_file() {
        // The other half: eliding the write must not lose an observation.
        // A session first sighted on this tick has to be on disk, or a
        // restart would treat it as never seen and the size-stability check
        // would start over.
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        plant_state_sentinel(&f);

        let second = "22222222-2222-2222-2222-222222222222";
        let path = f.write_session("proj", second, 0);
        tick(&f.shared, at("2030-01-01T00:01:00Z")).await.unwrap();
        assert!(
            !state_sentinel_survived(&f),
            "a first sighting must be persisted"
        );
        let reloaded = crate::daemon::state::DaemonState::load(&f.shared.store).unwrap();
        assert!(
            reloaded.previous_size(&path).is_some(),
            "the reloaded state must carry the new session's observation"
        );
    }

    #[tokio::test]
    async fn a_restart_after_idle_polls_still_knows_what_was_offered() {
        // The risk the elision has to be measured against: state that was
        // never written is state a restart cannot see. After idle polls
        // skipped their writes, a daemon reloading from disk must still
        // find the observations and must not re-offer the session it
        // already has a card for.
        let f = WatcherFixture::new();
        let path = f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        for minute in 1..=3 {
            tick(&f.shared, at(&format!("2030-01-01T00:0{minute}:00Z")))
                .await
                .unwrap();
        }

        let reloaded = crate::daemon::state::DaemonState::load(&f.shared.store).unwrap();
        let live = f.shared.state.lock().unwrap();
        assert_eq!(
            reloaded.previous_size(&path),
            live.previous_size(&path),
            "the file must agree with memory about the last observation"
        );
        assert_eq!(
            reloaded.last_observation, live.last_observation,
            "no observation may be lost to a skipped write"
        );
        assert_eq!(reloaded.cwd_cache, live.cwd_cache);
        assert_eq!(reloaded.prior_uploads, live.prior_uploads);
    }

    #[tokio::test]
    async fn queue_full_is_retracted_when_a_new_entry_passes_capacity_check() {
        // When a genuinely new entry is inserted, it passed the capacity check,
        // so queue-full can be safely retracted: space is available.
        let f = WatcherFixture::new();
        // Set queue-full manually to simulate prior failure
        {
            let mut health = f.shared.health.lock().unwrap();
            health.fail(health::LABEL_QUEUE_FULL, at("2026-08-08T12:00:00Z"));
        }
        assert!(!{ f.shared.health.lock().unwrap().ok() });
        // Write a new session and settle it (two ticks to pass eligibility check)
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        // After settling, a new entry was inserted, which proves capacity check passed
        assert_eq!(f.queue_len(), 1);
        // queue-full should be retracted
        assert!({ f.shared.health.lock().unwrap().ok() });
    }

    #[tokio::test]
    async fn queue_full_survives_when_only_dedup_reobservation_occurs() {
        // When only dedup re-observation occurs (session is already queued),
        // Queue::upsert returns Ok(()) BEFORE checking capacity, so the
        // insert says nothing about space. With the queue still at its cap
        // the label must survive; only a full pass counting the queue under
        // its cap retracts it (see the test after this one).
        let f = WatcherFixture::new();
        f.set_max_queue_entries(1);
        // Write a session and settle it so it is queued
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        assert_eq!(f.queue_len(), 1);
        // Set queue-full manually
        {
            let mut health = f.shared.health.lock().unwrap();
            health.fail(health::LABEL_QUEUE_FULL, at("2026-08-08T12:00:00Z"));
        }
        assert!(!{ f.shared.health.lock().unwrap().ok() });
        // Tick again: the same session is re-observed (dedup path)
        tick(&f.shared, at("2030-01-02T00:00:00Z")).await.unwrap();
        // Still exactly one entry (dedup did not insert a duplicate)
        assert_eq!(f.queue_len(), 1);
        // queue-full should SURVIVE because dedup does not check capacity
        assert!(
            !{ f.shared.health.lock().unwrap().ok() },
            "queue-full must persist on dedup re-observation"
        );
    }

    /// The label used to clear only when a new entry was inserted, so a
    /// queue that drained through uploads and decisions, with nothing new
    /// to offer, kept reporting full. A full pass that counts the queue
    /// under its cap retracts it.
    #[tokio::test]
    async fn queue_full_clears_once_a_full_pass_counts_the_queue_under_its_cap() {
        let f = WatcherFixture::new();
        f.set_max_queue_entries(1);
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        let second = f.write_session("proj", "22222222-2222-2222-2222-222222222222", 0);
        f.settle(at("2030-01-01T00:01:00Z")).await;
        assert_eq!(f.queue_len(), 1, "the second session found the queue full");
        assert_eq!(
            f.shared.health.lock().unwrap().last_error_label.as_deref(),
            Some(health::LABEL_QUEUE_FULL)
        );

        // The waiting card is decided, and nothing new is left to offer.
        {
            let mut queue = f.shared.queue.lock().unwrap();
            let id = queue.all()[0].entry_id;
            queue.set_state(
                id,
                QueueState::Refused,
                Some(super::super::queue::REASON_DISMISSED.to_string()),
            );
        }
        std::fs::remove_file(second).unwrap();
        tick(&f.shared, at("2030-01-01T00:03:00Z")).await.unwrap();
        assert!(
            f.shared.health.lock().unwrap().ok(),
            "back under the cap, the queue is no longer full: {:?}",
            f.shared.health.lock().unwrap().last_error_label
        );
    }

    /// A session in an Automatic folder does not wait for a person, so a
    /// queue full of cards that do must not keep it out: it lands approved
    /// and leaves the queue on upload.
    #[tokio::test]
    async fn at_capacity_a_session_in_an_automatic_folder_lands_approved() {
        let f = WatcherFixture::new();
        f.set_max_queue_entries(1);
        f.write_session("ask", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        assert_eq!(f.states(), vec![QueueState::Pending], "the cap is reached");

        f.set_mode("auto", ProjectMode::AutoUpload);
        f.write_session("auto", "22222222-2222-2222-2222-222222222222", 0);
        let report = f.settle(at("2030-01-01T00:01:00Z")).await;
        assert_eq!(report.auto_ready, 1, "{report:?}");
        let mut states = f.states();
        states.sort_by_key(|s| format!("{s:?}"));
        assert_eq!(states, vec![QueueState::Approved, QueueState::Pending]);
    }

    /// The unattended lane past a full queue has its own bound, the same
    /// size as the cap, so an Automatic backlog is still admitted a cap's
    /// worth at a time rather than all at once.
    #[tokio::test]
    async fn at_capacity_the_unattended_lane_is_bounded_by_the_cap_too() {
        let f = WatcherFixture::new();
        f.set_max_queue_entries(1);
        f.write_session("ask", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;

        f.set_mode("auto", ProjectMode::AutoUpload);
        f.write_session("auto", "22222222-2222-2222-2222-222222222222", 0);
        f.write_session("auto", "33333333-3333-3333-3333-333333333333", 0);
        let report = f.settle(at("2030-01-01T00:01:00Z")).await;
        assert_eq!(report.auto_ready, 1, "{report:?}");
        let mut states = f.states();
        states.sort_by_key(|s| format!("{s:?}"));
        assert_eq!(states, vec![QueueState::Approved, QueueState::Pending]);
    }

    /// The cap still bounds what waits for a person: at capacity a session
    /// in an Ask folder is refused, beside an Automatic one that lands.
    #[tokio::test]
    async fn at_capacity_a_session_in_an_ask_folder_is_still_refused_queue_full() {
        let f = WatcherFixture::new();
        f.set_max_queue_entries(1);
        f.write_session("ask", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;

        f.set_mode("auto", ProjectMode::AutoUpload);
        f.write_session("ask", "22222222-2222-2222-2222-222222222222", 0);
        f.write_session("auto", "33333333-3333-3333-3333-333333333333", 0);
        f.settle(at("2030-01-01T00:01:00Z")).await;
        {
            let queue = f.shared.queue.lock().unwrap();
            assert_eq!(queue.all().len(), 2, "{:?}", queue.all());
            assert!(
                queue.all().iter().all(|e| !e
                    .path
                    .ends_with("22222222-2222-2222-2222-222222222222.jsonl")),
                "the second Ask session is not offered"
            );
        }
        assert_eq!(
            f.shared.health.lock().unwrap().last_error_label.as_deref(),
            Some(health::LABEL_QUEUE_FULL)
        );
    }

    /// Only a session that would be approved unattended passes the cap. An
    /// Automatic folder under the Manual Scrub check approves nothing on
    /// anyone's behalf; its session would wait for a person, so at capacity
    /// it is refused like any other.
    #[tokio::test]
    async fn at_capacity_an_automatic_session_that_would_wait_for_a_person_is_refused() {
        let f = WatcherFixture::new();
        f.set_max_queue_entries(1);
        f.write_session("ask", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;

        f.shared.settings.lock().unwrap().scrub_check = crate::daemon::settings::ScrubCheck::Manual;
        f.set_mode("auto", ProjectMode::AutoUpload);
        f.write_session("auto", "22222222-2222-2222-2222-222222222222", 0);
        let c = loads();
        for minute in 1..=3 {
            f.tick_counted(at(&format!("2030-01-01T00:0{minute}:00Z")), &c);
        }
        assert_eq!(
            count(&c),
            0,
            "refused before the read, as any session the full queue cannot hold"
        );
        assert_eq!(f.states(), vec![QueueState::Pending]);
        assert_eq!(
            f.shared.health.lock().unwrap().last_error_label.as_deref(),
            Some(health::LABEL_QUEUE_FULL)
        );
    }

    /// Consent not chosen holds every unattended approval, so it holds the
    /// capacity exemption too.
    #[tokio::test]
    async fn at_capacity_an_automatic_session_without_chosen_consent_is_refused() {
        let f = WatcherFixture::new();
        f.set_max_queue_entries(1);
        f.write_session("ask", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;

        f.admitted_on_evidence();
        let mut cfg = f.shared.store.load_config().unwrap().unwrap();
        cfg.consent_scopes_chosen = Some(false);
        f.shared.store.save_config(&cfg).unwrap();
        f.set_mode("auto", ProjectMode::AutoUpload);
        f.write_session("auto", "22222222-2222-2222-2222-222222222222", 0);
        f.settle(at("2030-01-01T00:01:00Z")).await;
        assert_eq!(f.states(), vec![QueueState::Pending]);
    }

    /// Characterizes the path the "armed after queueing" report suspected:
    /// an entry queued `Pending` before its folder became Automatic is
    /// approved on the next full pass, with nothing about the file changed.
    #[tokio::test]
    async fn a_pending_entry_is_approved_on_the_next_pass_after_its_folder_is_armed() {
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        assert_eq!(f.states(), vec![QueueState::Pending]);

        f.set_mode("proj", ProjectMode::AutoUpload);
        let report = tick(&f.shared, at("2030-01-01T00:01:00Z")).await.unwrap();
        assert_eq!(report.auto_ready, 1, "{report:?}");
        assert_eq!(f.states(), vec![QueueState::Approved]);
    }
    #[tokio::test]
    async fn a_session_a_full_queue_cannot_hold_is_never_loaded() {
        // The bug. With a corpus larger than `max_queue_entries` -- 3,152
        // sessions against a cap of 500 on the machine that reported this
        // -- every session the queue has no room for is eligible, has no
        // unchanged offer to be skipped by, and so was read, parsed and
        // hashed in full on every sixty-second poll, purely to be refused
        // `queue-full` afterwards. 74.6% of one core, on an idle app.
        let f = WatcherFixture::new();
        f.set_max_queue_entries(1);
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        assert_eq!(f.queue_len(), 1, "the queue is now at capacity");

        f.write_session("proj", "22222222-2222-2222-2222-222222222222", 0);
        let c = loads();
        for minute in 1..=3 {
            f.tick_counted(at(&format!("2030-01-01T00:0{minute}:00Z")), &c);
        }
        assert_eq!(
            count(&c),
            0,
            "a session the full queue cannot hold must not be read at all"
        );
        assert_eq!(f.queue_len(), 1, "and nothing lands, exactly as before");
        assert!(
            !{ f.shared.health.lock().unwrap().ok() },
            "the contributor must still be told the queue is full"
        );
    }

    #[tokio::test]
    async fn a_grown_session_with_a_live_card_still_loads_and_supersedes_at_capacity() {
        // The trap the capacity pre-check must not fall into. A naive "the
        // queue is full, skip" would mean a conversation that grew could
        // never supersede its own stale card once the queue filled up, and
        // the contributor would be left looking at an offer describing
        // content that has moved on. `replace_live_at_path` frees the slot
        // it is about to reuse, so this load can land and must happen.
        let f = WatcherFixture::new();
        f.set_max_queue_entries(1);
        let name = "11111111-1111-1111-1111-111111111111";
        let path = f.write_session("proj", name, 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        let first_hash = {
            let queue = f.shared.queue.lock().unwrap();
            queue.all()[0].session_hash.clone()
        };
        assert_eq!(f.queue_len(), 1, "the queue is at capacity");

        f.append_to_session(&path, "proj", name);
        let c = loads();
        f.settle_counted(at("2030-01-02T00:00:00Z"), &c);
        assert_eq!(
            count(&c),
            1,
            "a grown session with a live card must still be re-read at capacity"
        );

        let queue = f.shared.queue.lock().unwrap();
        let old = queue
            .all()
            .iter()
            .find(|e| e.session_hash == first_hash)
            .expect("the first offer is still on record");
        assert_eq!(old.state, QueueState::Superseded, "{:?}", queue.all());
        assert_eq!(queue.pending().len(), 1, "exactly one live offer");
        assert_ne!(
            queue.pending()[0].session_hash,
            first_hash,
            "and it describes the session as it now stands"
        );
    }

    #[tokio::test]
    async fn replacing_at_capacity_keeps_authoritative_status_full_when_health_clears() {
        let f = WatcherFixture::new();
        f.set_max_queue_entries(1);
        let name = "11111111-1111-1111-1111-111111111111";
        let path = f.write_session("proj", name, 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        f.shared
            .health
            .lock()
            .unwrap()
            .fail(health::LABEL_QUEUE_FULL, at("2030-01-01T00:00:01Z"));
        f.append_to_session(&path, "proj", name);
        let counter = loads();
        f.settle_counted(at("2030-01-02T00:00:00Z"), &counter);
        assert_eq!(f.shared.queue.lock().unwrap().pending().len(), 1);
        let status = f.shared.status_value();
        assert!(
            status["health"]["last_error_label"].is_null(),
            "replacement clears the single health slot"
        );
        assert_eq!(status["queue_capacity_used"], 1);
        assert_eq!(
            status["queue_at_capacity"], true,
            "a null health slot is not evidence of available queue space"
        );
    }

    #[tokio::test]
    async fn a_queue_with_room_still_loads_and_offers_every_session() {
        // The other side of the check: below the cap nothing changes, and a
        // second session is read once and queued.
        let f = WatcherFixture::new();
        f.set_max_queue_entries(10);
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;
        assert_eq!(f.queue_len(), 1);

        f.write_session("proj", "22222222-2222-2222-2222-222222222222", 0);
        let c = loads();
        let report = f.settle_counted(at("2030-01-01T00:01:00Z"), &c);
        assert_eq!(report.queued, 1, "{report:?}");
        assert_eq!(count(&c), 1, "the new session is read exactly once");
        assert_eq!(f.queue_len(), 2);
        assert!(
            { f.shared.health.lock().unwrap().ok() },
            "a queue with room must not report queue-full"
        );
    }

    // --- the scoped entry point -------------------------------------------
    //
    // Same body, same epilogue, different answer to "which sessions?". These
    // four pin the difference: what it visits, that it decides the same
    // thing, that the epilogue is a per-pass event and not a per-session one,
    // and that an empty batch is genuinely free.

    #[tokio::test]
    async fn a_scoped_pass_visits_only_the_supplied_sessions_and_never_walks_the_corpus() {
        let f = WatcherFixture::new();
        let target = f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        f.write_session("proj", "22222222-2222-2222-2222-222222222222", 0);
        f.write_session("other", "33333333-3333-3333-3333-333333333333", 0);

        let (l, d) = (loads(), loads());
        let report = f.settle_paths(
            at("2030-01-01T00:00:00Z"),
            &l,
            &d,
            std::slice::from_ref(&target),
        );

        assert_eq!(count(&d), 0, "the scoped pass must not call discover");
        assert_eq!(report.observed, 1, "one supplied path, one session visited");
        assert_eq!(f.queue_len(), 1);
        assert_eq!(
            f.shared.queue.lock().unwrap().all()[0].path,
            target,
            "the queued entry is the supplied session, not a corpus neighbour"
        );
    }

    #[tokio::test]
    async fn a_scoped_pass_reaches_the_same_decision_as_the_full_scan() {
        // Same session, same clock, same policy; only the route differs. The
        // per-session body is shared, so this is really a test that the
        // scoped path feeds it the same observation -- in particular the same
        // `previous_size`, which is what eligibility turns on.
        let name = "11111111-1111-1111-1111-111111111111";
        let now = at("2030-01-01T00:00:00Z");

        let scanned = WatcherFixture::new();
        let scanned_path = scanned.write_session("proj", name, 0);
        scanned.settle(now).await;

        let scoped = WatcherFixture::new();
        let scoped_path = scoped.write_session("proj", name, 0);
        let (l, d) = (loads(), loads());
        scoped.settle_paths(now, &l, &d, std::slice::from_ref(&scoped_path));

        let decision = |f: &WatcherFixture| {
            f.shared
                .queue
                .lock()
                .unwrap()
                .all()
                .iter()
                .map(|e| {
                    (
                        e.session_hash.clone(),
                        e.state,
                        e.project_label.clone(),
                        e.size_bytes,
                    )
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(decision(&scanned).len(), 1);
        assert_eq!(decision(&scoped), decision(&scanned));

        // `observed_modified_at` is a real file mtime, and the two fixtures
        // wrote their copies milliseconds apart, so it is compared against
        // each fixture's own file rather than across them: what matters is
        // that both routes recorded the observation they judged.
        let recorded = |f: &WatcherFixture, path: &Path| {
            let want = DateTime::<Utc>::from(std::fs::metadata(path).unwrap().modified().unwrap());
            f.shared.queue.lock().unwrap().all()[0].observed_modified_at == Some(want)
        };
        assert!(recorded(&scanned, &scanned_path));
        assert!(recorded(&scoped, &scoped_path));
    }

    #[tokio::test]
    async fn a_scoped_pass_runs_the_epilogue_once_for_the_whole_batch() {
        // `queue.save` and `state.save` each rewrite a whole file and the
        // publish wakes every attached shell, so the epilogue belongs to the
        // pass, not to the session. Three sessions landing together must
        // still be one publish.
        let f = WatcherFixture::new();
        let a = f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        let b = f.write_session("proj", "22222222-2222-2222-2222-222222222222", 0);
        let c = f.write_session("other", "33333333-3333-3333-3333-333333333333", 0);

        let mut rx = f.shared.events.subscribe();
        let (l, d) = (loads(), loads());
        let report = f.settle_paths(at("2030-01-01T00:00:00Z"), &l, &d, &[a, b, c]);

        assert_eq!(report.queued, 3);
        assert_eq!(f.queue_len(), 3);
        assert_eq!(
            WatcherFixture::drain_changed(&mut rx),
            1,
            "three sessions in one pass are one queue-changed publish"
        );
    }

    #[tokio::test]
    async fn an_empty_scoped_pass_does_nothing_and_publishes_nothing() {
        // The debounce will hand this path an empty batch whenever every
        // dirty session is still inside its window. That must cost nothing:
        // no publish for the shells to redraw on, and no state rewrite.
        let f = WatcherFixture::new();
        f.write_session("proj", "11111111-1111-1111-1111-111111111111", 0);
        // Settle first: the elision compares against what this process last
        // wrote, so a state file that has never been written is rewritten by
        // any pass at all, scoped or not.
        f.settle(at("2030-01-01T00:00:00Z")).await;

        let mut rx = f.shared.events.subscribe();
        plant_state_sentinel(&f);
        let (l, d) = (loads(), loads());
        let report = f.tick_paths_counted(at("2030-01-01T00:00:00Z"), &l, &d, &[]);

        assert_eq!(report, TickReport::default());
        assert_eq!(f.queue_len(), 1, "the settled entry is untouched");
        assert_eq!(count(&l), 0);
        assert_eq!(count(&d), 0);
        assert_eq!(WatcherFixture::drain_changed(&mut rx), 0);
        assert!(
            state_sentinel_survived(&f),
            "an empty batch moved nothing and must not rewrite the state file"
        );
    }

    /// The entry records its eligibility at the one moment the answer is
    /// free -- the load the watcher had already paid for -- rather than
    /// leaving a list to ask for it later.
    ///
    /// A session with no inference hops is the case the whole surface exists
    /// for: everything a contributor recorded before they started having
    /// their model calls answered here. It is permanent, and the entry says
    /// so before anybody presses anything.
    #[tokio::test]
    async fn a_queued_session_with_no_hops_records_a_permanent_ineligibility() {
        use crate::daemon::contribution_eligibility as ce;
        let f = WatcherFixture::new();
        f.admitted_on_evidence();
        f.write_session("repo", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;

        let queue = f.shared.queue.lock().unwrap();
        let entry = queue.all().first().expect("one entry").clone();
        assert_eq!(
            entry.eligibility.as_deref(),
            Some(ce::STATE_INELIGIBLE_PERMANENT)
        );
        assert_eq!(
            entry.eligibility_reason.as_deref(),
            Some(ce::REASON_NO_CALL)
        );
    }

    /// And an invited contributor's entry records nothing at all, so the
    /// wire has nothing to render. The queue is the same queue; the only
    /// difference is that nobody is being asked a question they do not have.
    #[tokio::test]
    async fn an_invited_contributors_entry_records_no_eligibility() {
        let f = WatcherFixture::new();
        f.write_session("repo", "11111111-1111-1111-1111-111111111111", 0);
        f.settle(at("2030-01-01T00:00:00Z")).await;

        let queue = f.shared.queue.lock().unwrap();
        let entry = queue.all().first().expect("one entry").clone();
        assert_eq!(entry.eligibility, None);
        assert_eq!(entry.eligibility_reason, None);
    }
}
