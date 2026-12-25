using System;
using System.Text.Json;
using System.Threading.Tasks;

namespace TraceCommons.Interop.Shell;

/// <summary>
/// A quit of the Gateway while the Chat app is using its core: the core stays
/// until what only this process holds is over (a reply being written, a
/// temporary chat, a sign-in in the browser), or until Chat has gone. Coding
/// sessions alone do not hold a quit. Pure of any window: the app hides its
/// own in <c>onWaiting</c> and closes once <see cref="RunAsync"/> says so.
/// </summary>
/// <remarks>UI-thread-affine. A session ending does not come through here, so it never waits.</remarks>
public sealed class QuitWait
{
    /// <summary>How often the core is asked again, as a handover's host asks (<see cref="CoreHandover.CheckEvery"/>).</summary>
    public static readonly TimeSpan CheckEvery = CoreHandover.CheckEvery;

    private readonly Func<bool> _chatUsesOurCore;
    private readonly Func<Task<DaemonResponse>> _ask;
    private readonly Func<TimeSpan, Task> _delay;
    private object? _run;

    /// <param name="chatUsesOurCore">This app hosts the core and the Chat app is running.</param>
    /// <param name="ask">Asks the core <see cref="CoreHandover.ReadyMethod"/>.</param>
    /// <param name="delay">The wait between asks; <see cref="Task.Delay(TimeSpan)"/> by default.</param>
    public QuitWait(Func<bool> chatUsesOurCore, Func<Task<DaemonResponse>> ask, Func<TimeSpan, Task>? delay = null)
    {
        _chatUsesOurCore = chatUsesOurCore ?? throw new ArgumentNullException(nameof(chatUsesOurCore));
        _ask = ask ?? throw new ArgumentNullException(nameof(ask));
        _delay = delay ?? Task.Delay;
    }

    /// <summary>A quit is being decided or is waiting.</summary>
    public bool Active => _run is not null;

    /// <summary>The windows are away and the core is still needed.</summary>
    public bool Waiting { get; private set; }

    /// <summary>
    /// True when the app may stop its core and end now; false when the quit
    /// was cancelled, or one is already under way. <paramref name="onWaiting"/>
    /// runs once, only when there is something to wait for.
    /// </summary>
    public async Task<bool> RunAsync(Action onWaiting)
    {
        ArgumentNullException.ThrowIfNull(onWaiting);
        if (Active)
        {
            return false;
        }

        var run = new object();
        _run = run;
        try
        {
            while (_chatUsesOurCore() && HoldsQuit(await _ask().ConfigureAwait(true)))
            {
                if (!ReferenceEquals(_run, run))
                {
                    return false;
                }

                if (!Waiting)
                {
                    Waiting = true;
                    onWaiting();
                }

                await _delay(CheckEvery).ConfigureAwait(true);
                if (!ReferenceEquals(_run, run))
                {
                    return false;
                }
            }

            return ReferenceEquals(_run, run);
        }
        finally
        {
            if (ReferenceEquals(_run, run))
            {
                Cancel();
            }
        }
    }

    /// <summary>The app was opened again, or is closing anyway: the quit under way is off.</summary>
    public void Cancel()
    {
        _run = null;
        Waiting = false;
    }

    /// <summary>
    /// Whether a <c>core_handover_ready</c> answer names something a quit
    /// waits for. An answer that names none (an error, coding sessions alone,
    /// an older core without the field) holds nothing.
    /// </summary>
    public static bool HoldsQuit(DaemonResponse? answer)
    {
        if (answer is not { IsError: false, Result: { ValueKind: JsonValueKind.Object } held } || CoreHandover.ReadyFrom(answer))
        {
            return false;
        }

        return (held.TryGetProperty("streaming_replies", out JsonElement streaming) && streaming.ValueKind == JsonValueKind.True)
            || Counts(held, "temporary_chats")
            || Counts(held, "sign_ins");
    }

    private static bool Counts(JsonElement held, string name) =>
        held.TryGetProperty(name, out JsonElement count) && count.ValueKind == JsonValueKind.Number
        && count.TryGetInt64(out long n) && n > 0;
}
