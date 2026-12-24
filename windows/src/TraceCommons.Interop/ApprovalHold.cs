using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Text.Json;
using System.Text.Json.Serialization;

namespace TraceCommons.Interop;

/// <summary>
/// The <c>approve</c> payload -- one entry, a whole project, or an unrecognised
/// id refused as <c>bad_params</c> -- and the arithmetic behind the undo bar
/// and the submit toast.
///
/// Approving is followed by a real undo, backed by <c>cancel</c>, for as long
/// as the daemon's own hold lasts. It is trivially cheap and it converts a
/// misclick from permanent into a non-event, which is the whole argument for
/// it.
///
/// The countdown is the DAEMON'S deadline, not a timer this app invented. A
/// five-second bar drawn over a hold that already expired would offer an undo
/// that cannot work; one drawn over a longer hold would retire an undo that
/// still would.
///
/// An unrecognised <c>entry_id</c> or <c>project_id</c> is refused by the
/// daemon as <c>bad_params</c>, which arrives as an error frame: <see cref="Parse"/>
/// returns null for it exactly as it does for any other error, and a caller
/// must show that as a refusal rather than as a toast with zero counts --
/// there is no <see cref="SubmitToast"/> to render because there is no result
/// to read one from.
/// </summary>
public sealed class ApprovalHold
{
    [JsonRequired]
    [JsonPropertyName("approved")]
    public ulong Approved { get; set; }

    /// <summary>
    /// The entries this call approved, which is what an Undo of it takes
    /// back. Null from a core older than the field.
    /// </summary>
    [JsonPropertyName("approved_ids")]
    public List<string>? ApprovedIds { get; set; }

    /// <summary>
    /// Identifies this approval on Undo and its retries. Keep the core's exact
    /// precision, which may exceed that of a DateTimeOffset.
    /// </summary>
    [JsonPropertyName("approved_at")]
    public string? ApprovedAt { get; set; }

    /// <summary>How many approved sessions carried a flagged (PII) label.</summary>
    [JsonPropertyName("flagged")]
    public ulong Flagged { get; set; }

    /// <summary>
    /// Redaction counts by category, summed across every entry this call
    /// built a preview for. The toast names only the total -- see
    /// <see cref="RedactionsTotal"/> -- never a category; the preview sheet is
    /// where a contributor sees which detector fired.
    /// </summary>
    [JsonPropertyName("redactions")]
    public Dictionary<string, uint> Redactions { get; set; } = new();

    /// <summary>
    /// Entries this call did not approve, and why, in response order. Neither
    /// the wire label nor the entry id is ever shown to a contributor
    /// directly -- <see cref="Toast"/> renders the human label instead.
    /// </summary>
    [JsonPropertyName("skipped")]
    public List<SubmitSkip> Skipped { get; set; } = new();

    /// <summary>
    /// How many sessions a group approve left out because they could not be
    /// contributed.
    /// </summary>
    /// <remarks>
    /// <b>NULL MEANS THE KEY WAS ABSENT, AND ABSENT IS NOT ZERO.</b> The
    /// daemon sends it only for a group selector (<c>project_id</c> or
    /// <c>all</c>) from a contributor admitted on evidence. It is absent for
    /// an invited contributor and for every single-entry approve, because
    /// zero there would read as "nothing was left out" -- a claim about a
    /// filter that did not run. Present-and-zero is a different, meaningful
    /// answer: the filter ran and took everything.
    ///
    /// <para>
    /// Rendered through <c>tc_contribution_withheld_line</c>, which answers
    /// the empty string for zero, so nothing needs to branch on the count.
    /// </para>
    ///
    /// <para>
    /// Excluded entries never appear in <see cref="Skipped"/>: they were
    /// never selected, and that list stays the account of what the call was
    /// asked to act on.
    /// </para>
    /// </remarks>
    [JsonPropertyName("excluded_ineligible")]
    public long? ExcludedIneligible { get; set; }

    /// <summary>
    /// How many pending sessions a group approve left out because they are
    /// held for a person's review. Null when the key was absent.
    /// </summary>
    [JsonPropertyName("excluded_held")]
    public long? ExcludedHeld { get; set; }

    [JsonPropertyName("hold_secs")]
    public long HoldSecs { get; set; }

    /// <summary>
    /// When the hold runs out, RFC 3339, or null.
    ///
    /// Null is a real answer and means no undo may be offered: nothing was
    /// approved, or the hold is configured off, and in either case the send
    /// cannot be recalled. The bar says so plainly rather than showing a
    /// button that would fail.
    /// </summary>
    [JsonPropertyName("hold_until")]
    public string? HoldUntil { get; set; }

    /// <summary>
    /// Parses an approve result. A payload that cannot be read yields null,
    /// which callers report as a refusal. An unreadable response cannot
    /// establish that anything was approved.
    /// </summary>
    public static ApprovalHold? Parse(DaemonResponse response)
    {
        ArgumentNullException.ThrowIfNull(response);
        ApprovalHold? hold = response.ResultAs<ApprovalHold>();
        return hold is not null && hold.Redactions is not null && hold.Skipped is not null
            && (hold.ApprovedAt is null || !string.IsNullOrWhiteSpace(hold.ApprovedAt))
            && hold.Skipped.All(skip => skip is not null)
            ? hold
            : null;
    }

    /// <summary>The hold deadline, or null when there is no offerable undo.</summary>
    public DateTimeOffset? Deadline =>
        DateTimeOffset.TryParse(
            HoldUntil,
            CultureInfo.InvariantCulture,
            DateTimeStyles.RoundtripKind,
            out DateTimeOffset parsed)
            ? parsed
            : null;

    /// <summary>
    /// Whole seconds left at <paramref name="now"/>, floored at zero. Zero
    /// means the undo is gone -- including when the daemon sent no deadline
    /// at all.
    /// </summary>
    public int RemainingSeconds(DateTimeOffset now)
    {
        if (Deadline is not DateTimeOffset deadline)
        {
            return 0;
        }

        double seconds = Math.Ceiling((deadline - now).TotalSeconds);
        return seconds <= 0 ? 0 : seconds > int.MaxValue ? int.MaxValue : (int)seconds;
    }

    /// <summary>Whether an undo may still be offered at <paramref name="now"/>.</summary>
    public bool IsLive(DateTimeOffset now) => Approved > 0 && RemainingSeconds(now) > 0;

    /// <summary>
    /// Whether this response is the correction-credential refusal.
    ///
    /// Distinguished from every other skip because it is the only one the
    /// contributor caused and the only one they can fix, and because the
    /// advice that goes with it -- rotate the credential, it has already
    /// been typed -- is not advice any other refusal carries. A caller that
    /// sees this shows <see cref="CorrectionCopy.CredentialHeadline"/> and
    /// its body instead of the ordinary toast.
    /// </summary>
    public bool WasRefusedForACorrectionCredential =>
        Skipped.Any(skip => skip.ReasonLabel == CorrectionCopy.CredentialRefusalLabel);

    /// <summary>The sum of <see cref="Redactions"/>, which is all the toast ever names.</summary>
    public ulong RedactionsTotal => Redactions.Values.Aggregate(0UL, (total, count) => total + count);

    /// <summary>
    /// The one sentence a contributor sees after a one-click submit, and
    /// whether Undo goes with it. See <see cref="SubmitToast"/> for the
    /// wording contract; this is the only place that assembles its inputs
    /// from an actual daemon response.
    /// </summary>
    public SubmitToast Toast => SubmitToast.RenderApproval(
        Approved,
        RedactionsTotal,
        Flagged,
        Skipped.Select(skip => skip.ReasonLabel).ToList(),
        (ulong)Math.Max(ExcludedIneligible ?? 0, 0) + (ulong)Math.Max(ExcludedHeld ?? 0, 0));

    /// <summary>
    /// Which of <paramref name="candidateEntryIds"/> this call actually
    /// approved: the core's own <see cref="ApprovedIds"/>. An older core sends
    /// only a count, so there it is the ids offered less the ones named in
    /// <see cref="Skipped"/>.
    /// </summary>
    public IReadOnlyList<string> ApprovedEntryIds(IEnumerable<string> candidateEntryIds)
    {
        ArgumentNullException.ThrowIfNull(candidateEntryIds);
        if (ApprovedIds is not null)
        {
            return ApprovedIds;
        }

        var skippedIds = new HashSet<string>(
            Skipped.Select(skip => skip.EntryId),
            StringComparer.Ordinal);
        return candidateEntryIds.Where(id => !skippedIds.Contains(id)).ToList();
    }
}

/// <summary>
/// One entry the daemon did not approve, and the wire reason it gave.
///
/// Neither field is shown to a contributor directly: <see cref="ApprovalHold.Toast"/>
/// translates <see cref="ReasonLabel"/> through <see cref="SubmitToast.ReasonLabel"/>
/// and never surfaces <see cref="EntryId"/> at all -- an id in a toast is
/// noise a contributor cannot act on.
/// </summary>
public sealed class SubmitSkip
{
    [JsonPropertyName("entry_id")]
    public string EntryId { get; set; } = string.Empty;

    [JsonPropertyName("reason_label")]
    public string ReasonLabel { get; set; } = string.Empty;
}
