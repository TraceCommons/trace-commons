using System;
using System.Collections.Generic;
using System.Linq;
using System.Text.Json;
using System.Threading.Tasks;

namespace TraceCommons.Interop;

/// <summary>
/// One consent box's write (<c>AppModel.toggleConsentScope</c> on the Mac):
/// the list sent is what the daemon reports now with that one scope changed,
/// never the boxes on screen, which another window or account may have left
/// behind.
/// </summary>
public static class ConsentScopeChange
{
    /// <summary>What a press came to.</summary>
    /// <param name="Before">The scopes the daemon held just before the write.</param>
    /// <param name="Confirmed">The scopes it confirmed, or null when it confirmed none.</param>
    /// <param name="Failed">The read or the write was refused.</param>
    /// <param name="Overtaken">The account changed meanwhile: nothing here belongs on screen.</param>
    public sealed record Outcome(
        IReadOnlyList<string> Before,
        IReadOnlyList<string>? Confirmed,
        bool Failed,
        bool Overtaken);

    /// <summary>The list to send (<c>ConsentScopeRows.nextScopes</c>, ConsentSection.swift:9).</summary>
    public static IReadOnlyList<string> Next(
        IEnumerable<string> reported, IEnumerable<string> alwaysOn, string scope, bool granted)
    {
        var next = new List<string>(reported.Concat(alwaysOn).Distinct(StringComparer.Ordinal));
        if (!granted)
        {
            if (!alwaysOn.Contains(scope, StringComparer.Ordinal))
            {
                next.RemoveAll(name => string.Equals(name, scope, StringComparison.Ordinal));
            }
        }
        else if (!next.Contains(scope, StringComparer.Ordinal))
        {
            next.Add(scope);
        }

        return next;
    }

    /// <summary>
    /// Reads the current scopes and writes them with the one change. A read
    /// that does not answer writes nothing: the list would be a guess.
    /// </summary>
    public static async Task<Outcome> WriteAsync(
        Func<string, string, Task<DaemonResponse>> call,
        AccountGeneration account,
        IReadOnlyCollection<string> alwaysOn,
        string scope,
        bool granted)
    {
        ArgumentNullException.ThrowIfNull(call);
        ArgumentNullException.ThrowIfNull(account);
        long pressedUnder = account.Current;
        IReadOnlyList<string> none = Array.Empty<string>();

        DaemonResponse status = await call(DaemonProtocol.Methods.Status, "{}").ConfigureAwait(true);
        if (!account.IsCurrent(pressedUnder))
        {
            return new Outcome(none, null, Failed: false, Overtaken: true);
        }

        if (SentTracesTrainingState.ConfirmedScopes(status) is not { } before)
        {
            return new Outcome(none, null, Failed: true, Overtaken: false);
        }

        DaemonResponse written = await call(
            DaemonProtocol.Methods.SetConsentScopes,
            JsonSerializer.Serialize(new { scopes = Next(before, alwaysOn, scope, granted) })).ConfigureAwait(true);
        return account.IsCurrent(pressedUnder)
            ? new Outcome(before, SentTracesTrainingState.ConfirmedScopes(written), written.IsError, Overtaken: false)
            : new Outcome(before, null, Failed: false, Overtaken: true);
    }
}
