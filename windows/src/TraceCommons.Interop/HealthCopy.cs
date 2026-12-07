using System;
using System.Text.Json;

namespace TraceCommons.Interop;

/// <summary>
/// The health banner's words, transcribed from the shared design's
/// failure-state table (2026-08-08, "Failure states") and split into the
/// title/body pair the visual design draws for the Windows frame
/// (2026-08-17 section 5.1 item 3).
///
/// One rule binds every sentence here, the design's: <b>never name the
/// mechanism.</b> "Privacy filter", "claim", "ingest", "canary" and "PII" are
/// internal words. The label carries them; the sentence must not.
/// </summary>
/// <remarks>
/// <para>
/// This is a pure one-label-to-one-banner mapping and it must stay that way.
/// <c>status.health.last_error_label</c> carries a single label that the
/// daemon has already resolved through its own precedence order
/// (<c>daemon::health::precedence</c>: not-logged-in outranks the near-AI
/// notice, which outranks the self-test failure, and so on down). A client
/// that reconstructed that order would eventually disagree with the daemon
/// about what is wrong, and a contributor would be told one thing by the tray
/// and a different thing by the window. So this renders whichever label
/// arrives and never ranks, merges, or synthesises one. The Linux shell's
/// <c>render_health</c> carries the same note for the same reason.
/// </para>
/// <para>
/// It lives in the interop assembly rather than in a view model for the same
/// reason <see cref="ReadGate"/> does: it is the wording half of a safety
/// surface, and here it is exercised by tests on a machine that cannot build
/// WinUI at all.
/// </para>
/// </remarks>
public sealed class HealthCopy : IEquatable<HealthCopy>
{
    private HealthCopy(string title, string detail, string? actionLabel)
    {
        Title = title;
        Detail = detail;
        ActionLabel = actionLabel;
    }

    /// <summary>The banner's first line, 13px/600 in the frame.</summary>
    public string Title { get; }

    /// <summary>The rest of the sentence, and where the consequence is stated.</summary>
    public string Detail { get; }

    /// <summary>
    /// The banner's action, for conditions with a contributor recovery step.
    /// </summary>
    /// <remarks>
    /// Null for everything else, and deliberately so. The other conditions
    /// clear on their own, and a button that cannot change the condition it
    /// sits beside teaches a contributor that the buttons in this app do
    /// nothing -- which is a lesson they would then apply to Undo.
    /// </remarks>
    public string? ActionLabel { get; }

    /// <summary>
    /// The banner for a health label, or null when there is nothing wrong.
    /// </summary>
    /// <remarks>
    /// A null or empty label is health, not an unknown condition: the daemon
    /// expresses "fine" as the absence of a label.
    /// </remarks>
    /// <summary>
    /// The core's title for a background service that is not running
    /// (<c>health_copy::core_down_copy</c>, <c>tc_health_copy_json</c> with
    /// reachable 0), which the Mac draws over a refused start
    /// (<c>StartupRefusedBanner</c>); empty when the library could not be read.
    /// </summary>
    public static string CoreDownTitle() => CoreDownField("title");

    /// <summary>The core's detail line under <see cref="CoreDownTitle"/> (<c>TracesHealth.coreDownLine.detail</c>); empty when unread.</summary>
    public static string CoreDownDetail() => CoreDownField("detail");

    private static string CoreDownField(string field)
    {
        try
        {
            string? json = NativeMethods.TakeOwnedString(NativeMethods.tc_health_copy_json(0, null, 0));
            if (json is null)
            {
                return string.Empty;
            }

            using JsonDocument document = JsonDocument.Parse(json);
            return document.RootElement.TryGetProperty(field, out JsonElement value)
                && value.ValueKind == JsonValueKind.String
                ? value.GetString() ?? string.Empty
                : string.Empty;
        }
        catch (Exception)
        {
            return string.Empty;
        }
    }

    public static HealthCopy? ForLabel(string? label)
    {
        if (string.IsNullOrEmpty(label))
        {
            return null;
        }

        if (label == "opencode-export-version-unsupported")
        {
            var copy = SourceChecks.ReadSettingsCopy();
            if (copy?.OpenCodeVersionTitle is string title &&
                copy.OpenCodeVersionDetail is string detail)
                return new HealthCopy(title, detail, null);
        }

        // An upload outage is retried on its own (#1358, #2095). Its words are
        // the core's (`health_copy::health_copy_for_label`), the same ones
        // macOS and Tauri draw, rather than a fourth transcription here.
        if (label is "claim-mint-failed" or "ingest-unreachable" && FromCore(label) is HealthCopy outage)
        {
            return outage;
        }

        return label switch
        {
            "not-logged-in" => new HealthCopy(
                "Not connected.",
                "",
                "Reconnect"),
            "privacy-filter-canary-failed" => new HealthCopy(
                "Privacy scan failed its self-test.",
                "",
                null),
            "pii-filter-unavailable" => new HealthCopy(
                "Waiting on the privacy scan.",
                "",
                null),
            "queue-full" => new HealthCopy(
                Shell.MonitorWords.AppName + " has stopped queuing new traces",
                "-- 500 are already waiting. Review or clear some to start again.",
                "Review"),
            // An unrecognised label is still a real condition, and the daemon
            // is free to grow labels this build has never heard of. Say the
            // thing that holds for every blocking label rather than inventing
            // a cause, and never render the raw label as the explanation: a
            // label is an internal name, and showing it would break the
            // never-name-the-mechanism rule by the most direct route there is.
            _ => new HealthCopy(
                "Contributions on hold.",
                "",
                null),
        };
    }

    /// <summary>
    /// The core's banner for a label the daemon reported
    /// (<c>tc_health_copy_json</c>), or null when the library could not be
    /// read; the caller then falls through to the on-hold banner.
    /// </summary>
    private static HealthCopy? FromCore(string label)
    {
        try
        {
            string? json = NativeMethods.TakeOwnedString(NativeMethods.tc_health_copy_json(1, label, 0));
            if (json is null)
            {
                return null;
            }

            using JsonDocument document = JsonDocument.Parse(json);
            JsonElement root = document.RootElement;
            if (root.TryGetProperty("title", out JsonElement title) && title.ValueKind == JsonValueKind.String &&
                root.TryGetProperty("detail", out JsonElement detail) && detail.ValueKind == JsonValueKind.String)
            {
                string? action = root.TryGetProperty("action", out JsonElement a) && a.ValueKind == JsonValueKind.String
                    ? a.GetString()
                    : null;
                return new HealthCopy(title.GetString()!, detail.GetString()!, action);
            }

            return null;
        }
        catch (Exception e) when (e is DllNotFoundException or EntryPointNotFoundException or JsonException)
        {
            return null;
        }
    }

    /// <summary>
    /// The banner for approved sessions held on a busy privacy witness, in
    /// the Rust's words: its title, its counted body, and the next try in
    /// local time when the daemon gave one. Null when nothing is waiting or
    /// there is no notice to show.
    /// </summary>
    /// <remarks>
    /// Not part of <see cref="ForLabel"/> because a higher label can hold the daemon's
    /// single health slot while these sessions are still waiting. No action
    /// label: the daemon retries on its own, and there is nothing to press.
    /// The notice is passed in rather than fetched here, so this stays
    /// testable without the cdylib; see <see cref="WitnessCapacitySurface"/>.
    /// </remarks>
    public static HealthCopy? ForWitnessCapacity(
        WitnessCapacity? capacity,
        WitnessCapacityNotice? notice)
    {
        if (capacity is null || !capacity.Waiting || notice is null)
        {
            return null;
        }

        var next = capacity.NextRetryAtUtc;
        var detail = next is null
            ? notice.Body
            : $"{notice.Body} {notice.NextCheck}: {next.Value.ToLocalTime():t}.";
        return new HealthCopy(notice.Title, detail, null);
    }

    public bool Equals(HealthCopy? other) =>
        other is not null
        && Title == other.Title
        && Detail == other.Detail
        && ActionLabel == other.ActionLabel;

    public override bool Equals(object? obj) => Equals(obj as HealthCopy);

    public override int GetHashCode() => HashCode.Combine(Title, Detail, ActionLabel);
}
