using System;
using System.Collections.Generic;
using System.Text.Json;
using System.Threading.Tasks;

namespace TraceCommons.Interop;

/// <summary>What an Undo came to.</summary>
public enum UndoOutcome
{
    /// <summary>Every entry is local.</summary>
    Undone,

    /// <summary>Some or all had gone; <see cref="UndoApproval.Answer.Message"/> says how much.</summary>
    AlreadySent,

    /// <summary>At least one entry's outcome is still unknown.</summary>
    Unconfirmed,
}

/// <summary>
/// Takes one approval back: the entries that approval covered
/// (<c>approved_ids</c>) and no other approval of the same folder.
/// </summary>
public static class UndoApproval
{
    /// <summary>The outcome, and the core's sentence when it sent one.</summary>
    public sealed record Answer(UndoOutcome Outcome, string? Message);

    /// <param name="call">The daemon call.</param>
    /// <param name="entryIds">The entries the approval covered.</param>
    /// <param name="together">
    /// Whether the core named them itself (<see cref="ApprovalHold.ApprovedIds"/>).
    /// One that did takes them in one call and says how many had gone; an
    /// older one takes one entry at a time.
    /// </param>
    /// <param name="approvedAt">The original approval timestamp, when supplied by the core.</param>
    public static async Task<Answer> RunAsync(
        Func<string, string, Task<DaemonResponse>> call, IReadOnlyList<string> entryIds, bool together, string? approvedAt = null)
    {
        ArgumentNullException.ThrowIfNull(call);
        ArgumentNullException.ThrowIfNull(entryIds);
        if (together)
        {
            string parameters = SubmitParams.ForEntries(entryIds, approvedAt);
            DaemonResponse batch = await call(DaemonProtocol.Methods.Cancel, parameters).ConfigureAwait(true);
            return Read(batch, entryIds.Count);
        }

        // An older core can refuse an unknown or still-uploading entry with
        // bad_params. Only an explicit success confirms each cancellation.
        bool confirmed = true;
        foreach (string entryId in entryIds)
        {
            DaemonResponse response = await call(DaemonProtocol.Methods.Cancel, SubmitParams.ForEntry(entryId)).ConfigureAwait(true);
            if (response.IsError || response.Result is not { ValueKind: JsonValueKind.Object } result
                || !result.TryGetProperty("ok", out JsonElement ok) || ok.ValueKind != JsonValueKind.True)
            {
                confirmed = false;
            }
        }

        return new Answer(confirmed ? UndoOutcome.Undone : UndoOutcome.Unconfirmed, null);
    }

    private static bool TryCount(JsonElement value, out int count)
    {
        count = 0;
        return value.ValueKind == JsonValueKind.Number && value.TryGetInt32(out count) && count >= 0;
    }

    private static Answer Read(DaemonResponse response, int requested)
    {
        // Entries already local can be absent from every count. Older batch
        // replies omit unconfirmed, but always include canceled and sent.
        if (response.IsError || response.Result is not { ValueKind: JsonValueKind.Object } result
            || !result.TryGetProperty("canceled", out JsonElement canceled) || !TryCount(canceled, out int back)
            || !result.TryGetProperty("sent", out JsonElement sent) || !TryCount(sent, out int gone)
            || (long)back + gone > requested
            || (result.TryGetProperty("unconfirmed", out JsonElement pending)
                && (!TryCount(pending, out int unknown) || unknown != 0)))
        {
            return new Answer(UndoOutcome.Unconfirmed, null);
        }

        if (gone == 0)
        {
            return new Answer(UndoOutcome.Undone, null);
        }

        string? line = result.TryGetProperty("message", out JsonElement message) && message.ValueKind == JsonValueKind.String
            ? message.GetString() : null;
        return string.IsNullOrWhiteSpace(line)
            ? new Answer(UndoOutcome.Unconfirmed, null)
            : new Answer(UndoOutcome.AlreadySent, line);
    }
}
