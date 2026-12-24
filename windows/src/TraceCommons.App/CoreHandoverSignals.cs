using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading;
using TraceCommons.Interop.Shell;

namespace TraceCommons.App;

/// <summary>
/// The handover's signals between the two NEAR AI apps (<see cref="CoreHandover"/>,
/// spec section 3): named kernel events in the session's <c>Local\</c>
/// namespace, one per signal, keyed by the state directory's digest and never
/// its path, carrying no data.
/// </summary>
/// <remarks>
/// <para>
/// Auto-reset, so a set wakes one waiter. Each signal therefore has exactly
/// one listening role (<see cref="CoreHandover.ListensFor"/>): this app
/// creates and holds the events it listens for, and opens the other app's
/// only to post, which also means a post with nobody listening is dropped,
/// not latched for later.
/// </para>
/// <para>
/// The Gateway holds <see cref="HandoverSignal.CoreReleased"/> for its whole
/// life, so for Chat that event's existence is "the Gateway is open on this
/// state directory" (<c>CoreHandover.gatewayIsRunning</c> on macOS).
/// </para>
/// <para>
/// The waits run on one background thread; <see cref="Received"/> is raised
/// there, and the caller hops to its UI thread.
/// </para>
/// </remarks>
internal sealed class CoreHandoverSignals : IDisposable
{
    private readonly AppRole _role;
    private readonly string _digest;
    private readonly HandoverSignal[] _listening;
    private readonly EventWaitHandle[] _handles;
    private readonly ManualResetEvent _stop = new(false);
    private readonly Thread _waiter;
    private bool _disposed;

    /// <summary>A signal this app listens for arrived. Raised on the waiting thread.</summary>
    public event Action<HandoverSignal>? Received;

    /// <param name="role">This app's role: which signals it listens for.</param>
    /// <param name="stateDir">The state directory string the core is started with (its digest keys the names).</param>
    public CoreHandoverSignals(AppRole role, string stateDir)
    {
        _role = role;
        _digest = CoreHandover.StateDirDigest(stateDir);
        _listening = CoreHandover.ListensFor(role).ToArray();
        var handles = new List<EventWaitHandle>();
        try
        {
            foreach (HandoverSignal signal in _listening)
            {
                var handle = new EventWaitHandle(false, EventResetMode.AutoReset, Name(signal));
                // A set from before this app listened says nothing about now.
                handle.Reset();
                handles.Add(handle);
            }
        }
        catch
        {
            foreach (EventWaitHandle handle in handles)
            {
                handle.Dispose();
            }

            _stop.Dispose();
            throw;
        }

        _handles = handles.ToArray();
        _waiter = new Thread(Wait) { IsBackground = true, Name = "core-handover-signals" };
        _waiter.Start();
    }

    /// <summary>
    /// Whether the Gateway is open on this state directory. Always true in
    /// the Gateway itself; the input only matters to the other app.
    /// </summary>
    public bool GatewayRunning
    {
        get
        {
            if (_role == AppRole.Gateway)
            {
                return true;
            }

            return HeldByOther(HandoverSignal.CoreReleased);
        }
    }

    /// <summary>
    /// Whether the Chat app is open on this state directory: it holds
    /// <see cref="HandoverSignal.CoreWanted"/> as the Gateway holds
    /// <see cref="HandoverSignal.CoreReleased"/>. Always true in Chat itself.
    /// </summary>
    public bool ChatRunning => _role == AppRole.Chat || HeldByOther(HandoverSignal.CoreWanted);

    private bool HeldByOther(HandoverSignal signal)
    {
        if (!EventWaitHandle.TryOpenExisting(Name(signal), out EventWaitHandle? held))
        {
            return false;
        }

        held.Dispose();
        return true;
    }

    /// <summary>Posts <paramref name="signal"/> to the app listening for it, if one is.</summary>
    public void Post(HandoverSignal signal)
    {
        if (_disposed)
        {
            return;
        }

        if (EventWaitHandle.TryOpenExisting(Name(signal), out EventWaitHandle? handle))
        {
            using (handle)
            {
                handle.Set();
            }
        }
    }

    /// <summary>Clears a pending <paramref name="signal"/> this app listens for.</summary>
    public void Reset(HandoverSignal signal)
    {
        int index = Array.IndexOf(_listening, signal);
        if (!_disposed && index >= 0)
        {
            _handles[index].Reset();
        }
    }

    private string Name(HandoverSignal signal) => CoreHandover.SignalName(signal, _digest);

    private void Wait()
    {
        WaitHandle[] waits = _handles.Cast<WaitHandle>().Append(_stop).ToArray();
        int stopIndex = waits.Length - 1;
        while (true)
        {
            int index = WaitHandle.WaitAny(waits);
            if (index == stopIndex || index == WaitHandle.WaitTimeout)
            {
                return;
            }

            Received?.Invoke(_listening[index]);
        }
    }

    public void Dispose()
    {
        if (_disposed)
        {
            return;
        }

        _disposed = true;
        _stop.Set();
        _waiter.Join(TimeSpan.FromSeconds(2));
        foreach (EventWaitHandle handle in _handles)
        {
            handle.Dispose();
        }

        _stop.Dispose();
    }
}
