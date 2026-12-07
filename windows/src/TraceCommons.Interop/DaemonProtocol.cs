using System;
using System.Collections.Generic;
using System.Linq;
using System.Text.Json;
using System.Text.Json.Serialization;

namespace TraceCommons.Interop;

/// <summary>
/// The wire shapes of the <c>trace_commons.daemon.v1_1</c> IPC contract, as
/// served in-process through <see cref="TcDaemon.Call"/>.
///
/// Mirrors <c>crates/trace-commons-contributor/src/daemon/ipc.rs</c>. Only the
/// subset this app currently drives is modelled; the daemon exposes 27
/// methods and unmodelled ones stay reachable as raw JSON through
/// <see cref="TcDaemon.Call"/> rather than being blocked by this file.
/// </summary>
public static class DaemonProtocol
{
    /// <summary>The schema this client speaks.</summary>
    public const string SchemaVersion = "trace_commons.daemon.v1_1";

    /// <summary>
    /// Versions the daemon accepts. A v1 client remains supported, so a
    /// handshake reporting only v1 is a downgrade to notice, not a failure.
    /// </summary>
    public static readonly string[] SupportedVersions =
    {
        "trace_commons.daemon.v1",
        "trace_commons.daemon.v1_1",
    };

    public static class Methods
    {
        public const string Hello = "hello";
        public const string Status = "status";

        /// <summary>
        /// K11: what leaves this machine, to whom, and what this client
        /// checked. Read-only, no network. Words come from
        /// <see cref="RouteDisclosureSurface"/>, never from here.
        /// </summary>
        public const string RouteDisclosure = "route_disclosure";

        /// <summary>
        /// The held certificate's claims for one pending entry whose
        /// <c>holds_certificate</c> is true.
        /// </summary>
        public const string CertificateDetail = "certificate_detail";
        public const string ListPending = "list_pending";

        /// <summary>
        /// The one project worth offering to arm right now, or an empty
        /// object. A read: asking does not consume the offer.
        /// </summary>
        public const string ArmingSuggestion = "arming_suggestion";

        /// <summary>
        /// "Not now" against one project's arming offer. The daemon silences
        /// it for thirty days; it does not forget it.
        /// </summary>
        public const string DeclineArming = "decline_arming";
        public const string Pause = "pause";
        public const string Resume = "resume";
        public const string Approve = "approve";
        public const string Dismiss = "dismiss";

        /// <summary>
        /// Recalls an approval while the daemon's hold is still running. This
        /// is what the undo bar is made of; without it "Sending…" would be a
        /// label rather than a reprieve.
        /// </summary>
        public const string Cancel = "cancel";
        public const string Shutdown = "shutdown";

        /// <summary>
        /// Drains in-flight uploads and parks the queue, bounded by
        /// <c>timeout_secs</c>. Answered only by the async dispatcher, which
        /// is what <c>tc_call</c> reaches: it routes through
        /// <c>ipc::handle_local</c> to <c>handle_request_async</c>, so the
        /// socket path's "quiesce-requires-async" refusal never applies here.
        /// </summary>
        public const string Quiesce = "quiesce";

        // Onboarding. Every one of these was already in the daemon's pinned
        // METHODS array before this app could call any of them: the gap on
        // Windows was never protocol, only that nothing here asked.
        public const string Enroll = "enroll";
        public const string ConsentOptions = "consent_options";
        public const string SetConsentScopes = "set_consent_scopes";
        public const string GetSettings = "get_settings";
        public const string SetSettings = "set_settings";
        public const string ListProjects = "list_projects";
        public const string SetProjectMode = "set_project_mode";
        public const string ListAudit = "list_audit";

        /// <summary>
        /// Records that the void notices with these ids were shown. Takes
        /// only the ids actually drawn: there is no "all", so a void raised
        /// after the window drew is never cleared unseen. Re-arms nothing.
        /// </summary>
        public const string AcknowledgeGrantVoids = "acknowledge_grant_voids";

        /// <summary>
        /// Records that the notice after a legacy invite migration was
        /// shown. Changes nothing else.
        /// </summary>
        public const string AcknowledgeLegacyInviteMigration = "acknowledge_legacy_invite_migration";

        /// <summary>
        /// Drops this device's enrollment, locally only. The account
        /// section's "Set up again" sends it while the account needs
        /// attention, then the first run starts.
        /// </summary>
        public const string Unenroll = "unenroll";

        /// <summary>
        /// Moves this legacy invite identity to the contributor's NEAR AI
        /// account, because they pressed Move. Blocks for the whole move; a
        /// refusal is an error whose message is a <c>legacy_migration_*</c> label.
        /// </summary>
        public const string LegacyInviteMigrate = "legacy_invite_migrate";

        /// <summary>
        /// Records that the rewording notices with these ids were shown (K5).
        /// Only the ids actually drawn, with no "all". Changes nothing about
        /// the folders.
        /// </summary>
        public const string AcknowledgeArmingRewordings = "acknowledge_arming_rewordings";

        /// <summary>
        /// Asks IronWire which tools on this machine are set to send through
        /// it, one row per tool it knows about.
        ///
        /// The only input to a per-tool word on the routing surface. The
        /// declaration this app holds is not one: declaring IronWire here has
        /// no causal relation to whether a tool is configured to use it.
        /// Called only from a human pressing a switch or a button; nothing on
        /// the submission path calls it.
        /// </summary>
        public const string ProbeRoutedTools = "probe_routed_tools";

        /// <summary>
        /// What a running IronWire published about itself: the port its
        /// control API bound to, and where it wrote its credential.
        /// </summary>
        /// <remarks>
        /// Reads one file and opens no connection, and NEVER returns a token
        /// -- the path is for display; the daemon opens it itself, at call
        /// time. Nothing here declares anything: it is what lets the
        /// declaring flow pre-fill instead of asking, which removes the
        /// question without removing the consent.
        ///
        /// A machine without IronWire answers <c>found: false</c>. That is
        /// not an error and must not be rendered as one.
        /// </remarks>
        public const string DiscoverRouting = "discover_routing";

        /// <summary>
        /// The coding tools on this machine, whether each one's settings send
        /// its calls here, and whether a call has actually arrived.
        /// </summary>
        public const string HarnessList = "harness_list";

        /// <summary>
        /// Works out one tool's edit and WRITES NOTHING.
        /// </summary>
        /// <remarks>
        /// Takes <c>{id, action}</c> and answers with the exact changes, the
        /// file they would be made in, and any slot left alone. The pair with
        /// <see cref="HarnessCommit"/> is the whole point of this surface: a
        /// contributor sees the change to somebody else's config file before
        /// it is written, so nothing here may plan and commit in one step.
        /// </remarks>
        public const string HarnessPlan = "harness_plan";

        /// <summary>
        /// Makes an edit that was already shown.
        /// </summary>
        /// <remarks>
        /// Takes a <c>plan_id</c> the daemon minted, and NOTHING else. The
        /// shell cannot assemble a write of its own, cannot commit anything a
        /// contributor was not shown, and cannot replay one: a plan is
        /// single-use and expires.
        /// </remarks>
        public const string HarnessCommit = "harness_commit";

        /// <summary>
        /// Inspects Hermes discovery, routing state, profiles, and NEAR AI plugin status.
        /// </summary>
        public const string HermesStatus = "hermes_status";

        /// <summary>
        /// Installs the bundled NEAR AI Hermes plugin, skill, and optional SOUL.md starter.
        /// </summary>
        public const string HermesInstallPlugin = "hermes_install_plugin";

        // The NEAR AI credential. Four methods, all four already in the
        // daemon's pinned METHODS array, so naming them here adds nothing to
        // the protocol -- the gap was that no shell asked.

        /// <summary>
        /// Begins the sign-in ceremony and hands back where to open the
        /// browser.
        /// </summary>
        /// <remarks>
        /// THE BROWSER URL COMES FROM HERE AND NOWHERE ELSE. No poll re-serves
        /// it, so a shell that dropped it has to start a second ceremony to
        /// get another -- which is a second browser tab in front of somebody
        /// who is already looking at one.
        /// </remarks>
        public const string NearAiCredentialStart = "near_ai_credential_start";

        /// <summary>
        /// What this machine holds, and -- for a caller that can name the
        /// attempt -- how that attempt is going.
        /// </summary>
        /// <remarks>
        /// Always answers, and the resting <c>state</c> is always present.
        /// <c>attempt_id</c> and <c>attempt_status</c> are echoed only to a
        /// caller that already knew the id.
        /// </remarks>
        public const string NearAiCredentialStatus = "near_ai_credential_status";

        /// <summary>Stops waiting on the browser. Requires the attempt id.</summary>
        public const string NearAiCredentialCancel = "near_ai_credential_cancel";

        /// <summary>
        /// One step of changing the NEAR AI login an account uses (F10):
        /// <c>start</c>, <c>status</c>, <c>prove_current</c>,
        /// <c>sign_in_new</c> or <c>confirm</c>. Answers the ceremony's state;
        /// see <see cref="AccountLoginChangeClient"/>.
        /// </summary>
        public const string AccountLoginChange = "account_login_change";

        /// <summary>Drops the change ceremony and any login held aside for it.</summary>
        public const string AccountLoginChangeCancel = "account_login_change_cancel";

        /// <summary>
        /// Removes the stored key from this machine.
        /// </summary>
        /// <remarks>
        /// Answers <c>revoked: false</c>, and that is not a placeholder:
        /// forgetting is local, and the key stays valid at the service until
        /// the contributor removes it in their own account.
        /// </remarks>
        public const string NearAiCredentialForget = "near_ai_credential_forget";

        /// <summary>
        /// What is left in the account this machine's key belongs to.
        /// </summary>
        /// <remarks>
        /// NEVER AN IPC ERROR. The daemon answers a named state in every
        /// outcome -- no session, a refused one, no organization, a read that
        /// did not land, or a figure -- precisely so that a shell has four
        /// different sentences to render rather than one shrug. An error
        /// frame therefore means the call itself failed, and this shell reads
        /// that as unreported: a daemon too old to answer, not an empty
        /// account.
        ///
        /// <para>
        /// This name is dispatched by the daemon but is NOT in its pinned
        /// METHODS array, so <c>hello</c> does not advertise it. Nothing here
        /// consults that array before calling, and an older daemon's refusal
        /// lands on the same unreported path as any other failed read.
        /// </para>
        /// </remarks>
        public const string NearAiBalance = "near_ai_balance";

        // History and withdrawal. Like the onboarding block above, every one
        // of these was already in the daemon's pinned METHODS array before
        // this app could call any of them -- the gap on Windows was never
        // protocol, only that nothing here asked. Adding a name that is NOT
        // in that array would break
        // `hello_advertises_exactly_the_documented_method_set`.
        public const string ListHistory = "list_history";
        public const string HistoryRollup = "history_rollup";
        public const string RefreshHistory = "refresh_history";
        public const string QueueOutcomeCounts = "queue_outcome_counts";

        // W21: an opened History record's detail and its public run
        // (DaemonClient.swift:305-345). All three are in the daemon's
        // METHODS array (ipc.rs:457, :522, :550).
        public const string HistoryDetail = "history_detail";
        public const string PublishPublicRun = "publish_public_run";
        public const string UnpublishPublicRun = "unpublish_public_run";

        /// <summary>
        /// Withdraws one submission and reports the tier the server applied.
        ///
        /// Deliberately paired with no <c>withdraw_bulk</c> constant. Bulk
        /// reports only counts, so a bulk outcome cannot name a per-trace
        /// tier, and the contract's first withdrawal rule -- never a generic
        /// "withdrawn" -- cannot be honoured for it at all. See
        /// <see cref="WithdrawCopy.NoBulk"/>, which says that to the
        /// contributor rather than leaving the affordance silently missing.
        /// </summary>
        public const string Withdraw = "withdraw";

        // The public roster profile. Like the two blocks above, every one of
        // these was already in the daemon's pinned METHODS array before this
        // app could call any of them -- the gap on Windows was never protocol,
        // only that nothing here asked. Adding a name that is NOT in that
        // array would break
        // `hello_advertises_exactly_the_documented_method_set`.
        public const string GetPublicProfile = "get_public_profile";

        /// <summary>
        /// Claims or re-publishes a handle.
        /// </summary>
        /// <remarks>
        /// The whole profile, every time: the server upserts with
        /// <c>bio = excluded.bio</c>, so there is no partial update to
        /// express and the daemon refuses an omitted <c>bio</c> rather than
        /// guessing. <see cref="PublicProfileRequest.Serialize"/> is what
        /// builds the parameters, and it always sends the key.
        /// </remarks>
        public const string SetPublicProfile = "set_public_profile";

        public const string ClearPublicProfile = "clear_public_profile";

        /// <summary>
        /// Asks the daemon's bounded preview scheduler for a card's preview
        /// and returns immediately -- never the pipeline itself. See
        /// <c>docs/superpowers/specs/2026-08-20-preview-scheduler-design.md</c>
        /// and <c>PreviewCardOutcome</c>, which decodes what comes back.
        /// </summary>
        public const string PreviewRequest = "preview_request";

        /// <summary>
        /// Replaces the daemon's idea of which entries are on screen,
        /// wholesale. Decides preview build ORDER, never membership -- an
        /// entry that scrolls away keeps its place in the queue until
        /// <see cref="PreviewCancel"/> drops it.
        /// </summary>
        public const string PreviewVisible = "preview_visible";

        /// <summary>
        /// Drops a queued preview, or discards a running one's result.
        /// <c>dropped: false</c> is a no-op, not an error.
        /// </summary>
        public const string PreviewCancel = "preview_cancel";

        // Gateway Chat (crates/trace-commons-contributor/src/daemon/chat/mod.rs:61-71,
        // CHAT_METHODS). Chat.ChatMethods holds the same names as one list.
        public const string ChatListModels = Chat.ChatMethods.ListModels;
        public const string ChatListThreads = Chat.ChatMethods.ListThreads;
        public const string ChatGetThread = Chat.ChatMethods.GetThread;
        public const string ChatCreateThread = Chat.ChatMethods.CreateThread;
        public const string ChatUpdateThread = Chat.ChatMethods.UpdateThread;
        public const string ChatSendMessage = Chat.ChatMethods.SendMessage;
        public const string ChatCancelStream = Chat.ChatMethods.CancelStream;
        public const string ChatDeleteThread = Chat.ChatMethods.DeleteThread;
        public const string ChatGetReceipt = Chat.ChatMethods.GetReceipt;
    }

    public static class Events
    {
        public const string Snapshot = "snapshot";
        public const string QueueChanged = "queue_changed";
        public const string StatusChanged = "status_changed";
        public const string DigestDue = "digest_due";

        /// <summary>
        /// A re-engagement notification is due (opt-in: delivered only to a
        /// subscriber that declared it, <c>tc_subscribe_with_accepts</c>).
        /// </summary>
        public const string ReengageDue = "reengage_due";
        public const string ResyncRequired = "resync_required";

        /// <summary>
        /// The daemon's feature flags changed. Opt-in: sent only to a
        /// subscriber that declares it (<c>OPT_IN_EVENTS</c>, ipc.rs:745).
        /// </summary>
        public const string FeatureFlagsChanged = "feature_flags_changed";

        /// <summary>
        /// A scheduled preview finished and was delivered. Carries the same
        /// object <c>preview_request</c>'s result would -- see
        /// <see cref="PreviewCardOutcome"/> -- and is published only for a
        /// build that was actually queued or running; a cache hit answers
        /// <c>preview_request</c> directly and publishes no event.
        /// </summary>
        public const string PreviewReady = "preview_ready";

        /// <summary>
        /// Synthesized by the ABI, not the daemon, when more than 256 events
        /// were published between polls. It carries a skipped count and means
        /// the local view is stale: the correct response is a full refetch,
        /// not an incremental update.
        /// </summary>
        public const string Lagged = "lagged";

        // Gateway Chat's opt-in events, declared through tc_subscribe_with_accepts
        // only while chat_main_experience is on (DaemonDataClient.swift:524-531).
        public const string ChatStreamDelta = Chat.ChatMethods.StreamDelta;
        public const string ChatStreamDone = Chat.ChatMethods.StreamDone;
        public const string ChatStreamError = Chat.ChatMethods.StreamError;
        public const string ChatReceiptUpdated = Chat.ChatMethods.ReceiptUpdated;
        public const string ChatThreadsChanged = Chat.ChatMethods.ThreadsChanged;
    }

    internal static readonly JsonSerializerOptions SerializerOptions = new()
    {
        PropertyNameCaseInsensitive = true,
    };
}

/// <summary>
/// The response envelope: exactly one of <see cref="Result"/> or
/// <see cref="Error"/> is present.
/// </summary>
public sealed class DaemonResponse
{
    [JsonPropertyName("id")]
    public ulong Id { get; set; }

    [JsonPropertyName("result")]
    public JsonElement? Result { get; set; }

    [JsonPropertyName("error")]
    public DaemonError? Error { get; set; }

    public bool IsError => Error is not null;

    /// <summary>
    /// Parses a raw response.
    ///
    /// Malformed JSON is turned into a synthetic error frame rather than an
    /// exception. Every caller of this already has to handle
    /// <see cref="DaemonError"/>, and giving them a second failure channel for
    /// what is the same condition -- the daemon did not answer usefully -- only
    /// multiplies the branches at each call site.
    /// </summary>
    public static DaemonResponse Parse(string json)
    {
        ArgumentNullException.ThrowIfNull(json);

        try
        {
            return JsonSerializer.Deserialize<DaemonResponse>(
                       json,
                       DaemonProtocol.SerializerOptions)
                   ?? MalformedFrame();
        }
        catch (JsonException)
        {
            return MalformedFrame();
        }
    }

    private static DaemonResponse MalformedFrame() => new()
    {
        Error = new DaemonError { Code = "unavailable", Message = "malformed-response" },
    };

    /// <summary>
    /// Deserializes <see cref="Result"/> into <typeparamref name="T"/>, or
    /// returns null when this is an error frame or the payload does not fit.
    /// </summary>
    public T? ResultAs<T>()
        where T : class
    {
        if (Result is null || IsError)
        {
            return null;
        }

        try
        {
            return Result.Value.Deserialize<T>(DaemonProtocol.SerializerOptions);
        }
        catch (JsonException)
        {
            return null;
        }
    }
}

/// <summary>
/// A daemon error. Both fields are fixed labels by the repo's hash-only
/// discipline: no path, token, URL, or trace content appears here, so both are
/// safe to log and safe to show.
/// </summary>
public sealed class DaemonError
{
    [JsonPropertyName("code")]
    public string Code { get; set; } = string.Empty;

    [JsonPropertyName("message")]
    public string Message { get; set; } = string.Empty;
}

/// <summary>The <c>list_pending</c> payload.</summary>
public sealed class PendingList
{
    [JsonPropertyName("pending")]
    public List<QueueEntry> Pending { get; set; } = new();
}

/// <summary>
/// One queue entry, mirroring <c>entry_value</c> in ipc.rs.
///
/// Note what is absent: no session file path and no transcript text. The entry
/// names a project and a size, and the content is reachable only by opening a
/// preview. Keep it that way -- a field added here because it was convenient is
/// a field that ends up in a log.
///
/// <see cref="ProjectPath"/> and <see cref="SessionPath"/> are the two
/// deliberate exceptions, and they are display-only: renderable, never logged,
/// audited, notified, or persisted to history. See their own remarks.
/// </summary>
public sealed class QueueEntry
{
    [JsonPropertyName("entry_id")]
    public string EntryId { get; set; } = string.Empty;

    [JsonPropertyName("session_hash")]
    public string? SessionHash { get; set; }

    /// <summary>Which ADAPTER produced this. Not always the tool the
    /// contributor used -- see <see cref="DeclaredSource"/>.</summary>
    [JsonPropertyName("source")]
    public string? Source { get; set; }

    /// <summary>
    /// What the transcript declares itself to be, when the daemon knew it.
    ///
    /// An imported Antigravity conversation is stored as a trajectory file,
    /// so <see cref="Source"/> says <c>trajectory</c>: the storage format,
    /// and not the word the contributor typed to collect it. Null for every
    /// native adapter, and for a daemon predating the field.
    /// </summary>
    [JsonPropertyName("declared_source")]
    public string? DeclaredSource { get; set; }

    [JsonPropertyName("project_id")]
    public string? ProjectId { get; set; }

    [JsonPropertyName("project_label")]
    public string? ProjectLabel { get; set; }

    /// <summary>
    /// The project's folder, <c>~</c>-abbreviated, for display only.
    /// </summary>
    /// <remarks>
    /// The daemon relaxed its path rule in exactly one place to send this
    /// (<c>ipc::display_path</c>), because <see cref="ProjectLabel"/> can keep
    /// two projects distinct but can never make them identifiable, and the
    /// queue's folder rows are where that difference is decided. Never
    /// logged, never in a notification, never in a history record.
    ///
    /// Empty against a daemon predating the field; a folder row with no path
    /// renders its label alone.
    /// </remarks>
    [JsonPropertyName("project_path")]
    public string ProjectPath { get; set; } = string.Empty;

    /// <summary>
    /// Where this session actually ran, when that is not the project root.
    /// </summary>
    /// <remarks>
    /// Null both when the daemon predates the field and when the session ran
    /// at the root -- the daemon sends null in the second case rather than
    /// repeating <see cref="ProjectPath"/>, so a row draws this line only
    /// when it says something. Display only, exactly as
    /// <see cref="ProjectPath"/> is.
    /// </remarks>
    [JsonPropertyName("session_path")]
    public string? SessionPath { get; set; }

    [JsonPropertyName("size_bytes")]
    public long SizeBytes { get; set; }

    [JsonPropertyName("discovered_at")]
    public string? DiscoveredAt { get; set; }

    [JsonPropertyName("state")]
    public string? State { get; set; }

    /// <summary>
    /// Why the entry is in its current state, as a fixed label. Shown to the
    /// contributor verbatim; it is already written to be read.
    /// </summary>
    [JsonPropertyName("reason_label")]
    public string? ReasonLabel { get; set; }

    [JsonPropertyName("attempts")]
    public int Attempts { get; set; }

    [JsonPropertyName("retry_after")]
    public string? RetryAfter { get; set; }

    [JsonPropertyName("submission_id")]
    public string? SubmissionId { get; set; }

    /// <summary>
    /// How many delegated subagent transcripts this entry's session covers.
    /// A Claude Code conversation is not one file, and a card standing for
    /// 114 of them has to be able to say so: what is being consented to is
    /// the whole conversation, and its extent is part of the description.
    /// </summary>
    [JsonPropertyName("subagent_count")]
    public int SubagentCount { get; set; }

    /// <summary>
    /// How many delegated subagent transcripts were left out because the
    /// conversation exceeded the source's raw byte budget. The contract
    /// makes surfacing a non-zero value a <b>must</b>: the difference
    /// between a trace the contributor knows was trimmed and one that
    /// silently arrives partial is the whole point of showing it.
    ///
    /// Zero on every source with no such structure, and on any daemon
    /// predating the field -- which is the only safe reading of silence.
    /// </summary>
    [JsonPropertyName("subagents_dropped")]
    public int SubagentsDropped { get; set; }

    /// <summary>
    /// Whether this session can actually be contributed: <c>eligible</c>,
    /// <c>ineligible_permanent</c>, <c>ineligible_configuration</c> or
    /// <c>unknown</c>.
    /// </summary>
    /// <remarks>
    /// <b>NULL MEANS THE KEY WAS ABSENT, AND ABSENT IS NOT <c>unknown</c>.</b>
    /// The daemon omits this field entirely when the contributor was invited
    /// rather than admitted on evidence, or when the setting could not be
    /// read: they have no eligibility question, and a row answering one they
    /// do not have puts a caveat on work that carries none. Such a row
    /// renders exactly as it did before this field existed.
    ///
    /// <para>
    /// <c>unknown</c> is a real state that arrives on the wire -- a row this
    /// build never evaluated, or one whose submission failed transiently --
    /// and it is rendered, with its own sentence and no send control. Never
    /// collapse the two. Every decision that follows from this value is made
    /// in <see cref="ContributionEligibilitySurface"/>, which asks the shared
    /// crate; nothing here or above it branches on the string.
    /// </para>
    /// </remarks>
    [JsonPropertyName("eligibility")]
    public string? Eligibility { get; set; }

    /// <summary>
    /// A stable label naming why, or null. Absent on every <c>eligible</c>
    /// row, and on a daemon that reported no eligibility at all.
    /// </summary>
    /// <remarks>
    /// Rendered only through
    /// <see cref="ContributionEligibilitySurface.ReasonLine"/>, which answers
    /// nothing at all for a label this build does not know -- deliberately
    /// unlike the state line's fallback. An unknown state still has to say
    /// something; an unknown reason has nothing honest to say.
    /// </remarks>
    [JsonPropertyName("eligibility_reason")]
    public string? EligibilityReason { get; set; }

    /// <summary>
    /// Whether this session carries proof of its last model call:
    /// <c>attested</c>, <c>unattested_permanent</c>,
    /// <c>unattested_configuration</c> or <c>unknown</c>.
    /// </summary>
    /// <remarks>
    /// <b>ALWAYS SENT, AND THAT IS THE OPPOSITE RULE TO
    /// <see cref="Eligibility"/>.</b> Eligibility asks whether this
    /// contributor may send this session, and says nothing at all when nobody
    /// asked. The mark states a fact about the trace, which is owed to
    /// everybody -- an invited contributor's queue carries marks even though
    /// it carries no eligibility.
    ///
    /// <para>
    /// So there is no "absent" case to render here. A null means a daemon
    /// predating the field, and the shared table answers <c>unknown</c> for
    /// it: not being told is not evidence that a session carries no proof.
    /// Every decision that follows from this value is made in
    /// <see cref="AttestationMarkSurface"/>; nothing here or above it
    /// branches on the string.
    /// </para>
    /// </remarks>
    [JsonPropertyName("attestation")]
    public string? Attestation { get; set; }

    /// <summary>
    /// A stable label naming why, or null. The same thirteen labels
    /// <see cref="EligibilityReason"/> takes, with <b>different sentences</b>.
    /// </summary>
    /// <remarks>
    /// <b>ITS PRESENCE VARIES WITHIN A SINGLE MARK.</b> <c>attested</c> never
    /// carries one and both unattested marks always do, so a shell can look
    /// right while deciding from the mark. <c>unknown</c> is where that
    /// breaks: absent when the row was never evaluated, and
    /// <c>receipt_unavailable</c> when a send was refused because the receipt
    /// service was down -- a retraction rather than a refusal, and the only
    /// signal saying the session may attest later. Branch on the key, never
    /// on the mark.
    /// </remarks>
    [JsonPropertyName("attestation_reason")]
    public string? AttestationReason { get; set; }

    /// <summary>
    /// Whether a witness certificate is held for the bytes this row was
    /// pinned to. True after either witness route.
    /// </summary>
    /// <remarks>
    /// <b>A missing key is silently false here</b>, because System.Text.Json
    /// defaults it -- so a daemon that stopped sending it, or a key renamed
    /// on one side only, yields an EMPTY certificate-held section, which is
    /// exactly what a contributor with no certificates sees. The section's
    /// empty sentence is what tells those two apart, and
    /// <c>CertificateSurfaceTests</c> pins that the key decodes.
    ///
    /// The three shells disagree about an absent field and each is pinned
    /// separately: GTK defaults it, this defaults it, and macOS would throw
    /// and fail the whole list. They agree because they are each held to it,
    /// not because they share a mechanism.
    ///
    /// Not <see cref="Attestation"/>. That says whether the session carries a
    /// copy of its last model call; this says whether a
    /// certificate is held over the reviewed bytes.
    /// </remarks>
    [JsonPropertyName("holds_certificate")]
    public bool HoldsCertificate { get; set; }
}

/// <summary>
/// The <c>status</c> payload -- "the tray's whole world in one object", as
/// <c>ipc.rs</c> puts it.
/// </summary>
/// <remarks>
/// Only the fields the tray needs are modelled. Note what is deliberately not
/// read here even though the daemon sends it: <c>consent_scopes</c> is policy,
/// and does not belong on a surface that renders a tooltip. <c>tenant_id</c>
/// is read for one purpose only, <see cref="TenantId"/>: its digest keys the
/// local marker for a dismissed legacy migration card. It is never rendered
/// or logged.
/// </remarks>
public sealed class DaemonStatus
{
    /// <summary>
    /// The enrolled tenant. Hashed to key a local marker
    /// (<see cref="LegacyMigrationOffers.TenantDigest"/>); never shown.
    /// </summary>
    [JsonPropertyName("tenant_id")]
    public string? TenantId { get; set; }

    /// <summary>
    /// The account the daemon's account-scoped answers belong to: an opaque
    /// hash (<c>status.account_scope</c>), null until one is settled. Compared,
    /// never shown (AppModel.swift <c>settleAutomaticGrantOwner</c>); a change
    /// is an account boundary (<see cref="AccountGeneration"/>).
    /// </summary>
    [JsonPropertyName("account_scope")]
    public string? AccountScope { get; set; }

    [JsonPropertyName("logged_in")]
    public bool LoggedIn { get; set; }

    [JsonPropertyName("account_signed_in")]
    public bool? AccountSignedIn { get; set; }

    [JsonPropertyName("account_login")]
    public string? AccountLogin { get; set; }

    /// <summary>CLI setup completion for the current enrollment; absent on older daemons.</summary>
    [JsonPropertyName("setup_complete")]
    public bool? SetupComplete { get; set; }

    [JsonPropertyName("paused")]
    public bool Paused { get; set; }

    /// <summary>All pending entries, whether or not a contributor decision is required.</summary>
    [JsonPropertyName("queue_depth")]
    public int QueueDepth { get; set; }

    /// <summary>Unresolved decisions reported by the daemon; absent on older daemons.</summary>
    [JsonPropertyName("decisions_owed")]
    public int? DecisionsOwed { get; set; }

    /// <summary>The scopes currently granted by this contributor.</summary>
    [JsonPropertyName("consent_scopes")]
    public List<string> ConsentScopes { get; set; } = new();

    [JsonPropertyName("health")]
    public DaemonHealth? Health { get; set; }

    /// <summary>
    /// What the daemon is seeing from the local proxy it was told about.
    /// Null on a daemon older than the block, which reads as the state that
    /// claims nothing.
    /// </summary>
    [JsonPropertyName("routing")]
    public RoutingStatusSnapshot? Routing { get; set; }

    /// <summary>
    /// The routing state, or empty when the daemon did not report the block.
    /// </summary>
    public string RoutingState => Routing?.State ?? string.Empty;

    /// <summary>
    /// Grants the daemon voided that no shell has shown yet (R6 of the
    /// connect-and-forget design), each kept as the daemon sent it so it can
    /// go back to the ABI for its words. Null from a daemon older than the
    /// field, which has voided nothing it can report.
    /// </summary>
    [JsonPropertyName("grant_voids")]
    public List<JsonElement>? GrantVoids { get; set; }

    /// <summary>
    /// Whether moving a legacy invite identity to a NEAR AI account is
    /// offered, and the notice after it moved, kept as the daemon sent it so
    /// the notice can go back to the ABI for its words. Null from a daemon
    /// older than the field.
    /// </summary>
    [JsonPropertyName("legacy_invite_migration")]
    public JsonElement? LegacyInviteMigration { get; set; }

    /// <summary>
    /// Approved sessions held because the privacy witness is busy, and when
    /// the first is tried again.
    /// </summary>
    /// <remarks>
    /// Read independently of <see cref="Health"/>: the daemon sets a
    /// <c>witness-saturated</c> label too, but a higher label can hold the
    /// single slot while these sessions are still waiting. Null from a daemon
    /// that predates the field, which holds nothing on the witness.
    /// </remarks>
    [JsonPropertyName("witness_capacity")]
    public WitnessCapacity? WitnessCapacity { get; set; }

    /// <summary>
    /// Armed folders whose arming wording no longer claims a model scrubs
    /// them, not yet shown by any shell (K5), each kept as the daemon sent it
    /// so it can go back to the ABI for its words. Null from a daemon older
    /// than the field.
    /// </summary>
    [JsonPropertyName("arming_rewordings")]
    public List<JsonElement>? ArmingRewordings { get; set; }

    /// <summary>
    /// What the automatic-contribution gate held at the daemon's last full
    /// pass, kept as the daemon sent it for the ABI to word. Read
    /// independently of <see cref="Health"/>: a higher label can hold the
    /// slot while armed folders are held. Null from a daemon older than the
    /// field, which holds nothing.
    /// </summary>
    [JsonPropertyName("automatic_contribution_held")]
    public JsonElement? AutomaticContributionHeld { get; set; }

    /// <summary>
    /// The core's re-engagement nudge, kept as the daemon sent it. The tray
    /// reads only its <c>mark</c> and <c>mark_text</c>
    /// (<see cref="TraceCommons.Interop.Shell.TrayStrip.FromStatus"/>): the
    /// core lights the mark after its own mute, cooldowns and news window.
    /// Null from a daemon older than the field, which lights nothing.
    /// </summary>
    [JsonPropertyName("nudge")]
    public JsonElement? Nudge { get; set; }

    /// <summary>
    /// Whether there is nothing to report.
    /// </summary>
    /// <remarks>
    /// Health is expressed as the label of the last error and when it
    /// started, so "healthy" is the absence of a label rather than a flag.
    /// Reading it as the absence means a label this client has never heard of
    /// still counts as unhealthy, which is the safe direction: an unknown
    /// problem should not render as fine.
    /// </remarks>
    public bool IsHealthy => string.IsNullOrEmpty(Health?.LastErrorLabel);
}

/// <summary>
/// The health sub-object. A fixed label and a timestamp; never a path, a URL
/// or a message from a server.
/// </summary>
public sealed class DaemonHealth
{
    [JsonPropertyName("last_error_label")]
    public string? LastErrorLabel { get; set; }

    [JsonPropertyName("since")]
    public string? Since { get; set; }
}

/// <summary>
/// <c>status.witness_capacity</c>: approved sessions held on a busy privacy
/// witness. A count and one timestamp; nothing identifying can appear here.
/// </summary>
public sealed class WitnessCapacity
{
    [JsonPropertyName("waiting_sessions")]
    public long WaitingSessions { get; set; }

    /// <summary>When the first held session is tried again, as the daemon reported it.</summary>
    [JsonPropertyName("next_retry_at")]
    public string? NextRetryAt { get; set; }

    /// <summary>Whether any approved session is waiting on the witness.</summary>
    public bool Waiting => WaitingSessions > 0;

    /// <summary>
    /// The object handed to the Rust, which words the notice. The count is
    /// all the words depend on, so it is all that crosses.
    /// </summary>
    public string WireJson =>
        JsonSerializer.Serialize(new Dictionary<string, long>
        {
            ["waiting_sessions"] = Math.Max(0, WaitingSessions),
        });

    /// <summary><see cref="NextRetryAt"/> parsed, or null when absent or unreadable.</summary>
    public DateTimeOffset? NextRetryAtUtc =>
        DateTimeOffset.TryParse(
            NextRetryAt,
            System.Globalization.CultureInfo.InvariantCulture,
            System.Globalization.DateTimeStyles.AdjustToUniversal
                | System.Globalization.DateTimeStyles.AssumeUniversal,
            out var parsed)
            ? parsed
            : null;
}

/// <summary>
/// The <c>hello</c> payload: the handshake that establishes the daemon speaks
/// a schema this client understands.
/// </summary>
public sealed class DaemonHello
{
    [JsonPropertyName("schema_version")]
    public string SchemaVersion { get; set; } = string.Empty;

    [JsonPropertyName("supported_versions")]
    public List<string> SupportedVersions { get; set; } = new();

    [JsonPropertyName("methods")]
    public List<string> Methods { get; set; } = new();

    [JsonPropertyName("events")]
    public List<string> Events { get; set; } = new();

    [JsonPropertyName("max_line_bytes")]
    public long MaxLineBytes { get; set; }

    /// <summary>
    /// Whether the daemon accepts the schema this client speaks.
    ///
    /// Checked against the daemon's <c>supported_versions</c> list rather than
    /// against its own <c>schema_version</c>: the daemon may run a newer
    /// schema than us and still support ours, which is the entire reason the
    /// list is on the wire.
    /// </summary>
    public bool AcceptsClientSchema =>
        SupportedVersions.Contains(DaemonProtocol.SchemaVersion, StringComparer.Ordinal);
}

/// <summary>
/// An event frame delivered to a <see cref="TcDaemon.Subscribe"/> handler.
/// </summary>
public sealed class DaemonEvent
{
    [JsonPropertyName("event")]
    public string Event { get; set; } = string.Empty;

    [JsonPropertyName("data")]
    public JsonElement? Data { get; set; }

    /// <summary>
    /// Parses an event frame, or returns null if it is not one. Callbacks
    /// arrive on a Rust thread where throwing is not an option, so this
    /// reports failure by value.
    /// </summary>
    public static DaemonEvent? Parse(string json)
    {
        try
        {
            var parsed = JsonSerializer.Deserialize<DaemonEvent>(
                json,
                DaemonProtocol.SerializerOptions);
            return string.IsNullOrEmpty(parsed?.Event) ? null : parsed;
        }
        catch (JsonException)
        {
            return null;
        }
    }

    /// <summary>
    /// How many events the ABI dropped, for a <c>lagged</c> frame. Any nonzero
    /// answer means the local view must be refetched rather than patched.
    /// </summary>
    public int SkippedCount => IntField("skipped");

    /// <summary>
    /// How many decisions are owed, for a <c>digest_due</c> frame.
    /// </summary>
    /// <remarks>
    /// Zero on a frame that carries no count, which reads downstream as
    /// "nothing to say" and suppresses the notification. That is the safe
    /// direction: a malformed frame must not produce an interruption claiming
    /// an unknown number of sessions.
    /// </remarks>
    public int PendingCount => IntField("pending");

    /// <summary>
    /// How many sessions were contributed without being asked about since the
    /// last digest, for a <c>digest_due</c> frame.
    /// </summary>
    /// <remarks>
    /// Zero on a frame that carries no count, including every frame from a
    /// daemon predating this field. That degrades the digest to the
    /// waiting-only one that shipped before rather than to a wrong number.
    /// An armed project never queues anything, so this is the only count that
    /// is ever nonzero for a contributor who armed everything.
    /// </remarks>
    public int ContributedCount => IntField("contributed");

    /// <summary>
    /// The contribution sentence exactly as the core composed it, credit
    /// wording and rounding included ("2 traces contributed from api. 4.3
    /// credit earned."), or null from a daemon that predates the field. The
    /// shell posts it unchanged: only the core words credit.
    /// </summary>
    public string? Contribution =>
        Data is { } data
        && data.ValueKind == JsonValueKind.Object
        && data.TryGetProperty("contribution", out JsonElement text)
        && text.ValueKind == JsonValueKind.String
        && text.GetString() is { Length: > 0 } sentence
            ? sentence
            : null;

    /// <summary>
    /// Pending credit carried by those contributions, for the fallback
    /// sentence a daemon that sent no <see cref="Contribution"/> gets.
    /// Pending, never earned.
    /// </summary>
    public double CreditPending =>
        Data is { } data
        && data.ValueKind == JsonValueKind.Object
        && data.TryGetProperty("credit_pending", out JsonElement credit)
        && credit.TryGetDouble(out double value)
            ? value
            : 0;

    /// <summary>
    /// The project labels those contributions came from. Labels only: the
    /// daemon has already reduced them from paths, and these go straight into
    /// notification text that Windows may persist in its notification centre.
    /// </summary>
    public IReadOnlyList<string> ContributedProjects
    {
        get
        {
            if (Data is not { } data
                || data.ValueKind != JsonValueKind.Object
                || !data.TryGetProperty("contributed_projects", out JsonElement projects)
                || projects.ValueKind != JsonValueKind.Array)
            {
                return Array.Empty<string>();
            }

            var labels = new List<string>();
            foreach (JsonElement item in projects.EnumerateArray())
            {
                if (item.ValueKind == JsonValueKind.String
                    && item.GetString() is { Length: > 0 } label)
                {
                    labels.Add(label);
                }
            }

            return labels;
        }
    }

    /// <summary>
    /// The decoded payload of a <see cref="DaemonProtocol.Events.PreviewReady"/>
    /// frame, or null for any other event or a payload that does not fit.
    /// </summary>
    public PreviewCardOutcome? PreviewOutcome =>
        Data is { } data ? PreviewCardOutcome.Parse(data) : null;

    private int IntField(string name) =>
        Data is { } data
        && data.ValueKind == JsonValueKind.Object
        && data.TryGetProperty(name, out JsonElement field)
        && field.TryGetInt32(out int value)
            ? value
            : 0;
}
