using System;
using System.Collections.Generic;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;

namespace TraceCommons.Interop.Shell;

/// <summary>
/// The three signals the two apps pass about the shared core
/// (<c>CoreHandover.swift</c>'s three notifications). They carry no data.
/// </summary>
public enum HandoverSignal
{
    /// <summary>The Gateway, attached, asks the host for the core.</summary>
    CoreWanted,

    /// <summary>The host stopped its core for the Gateway.</summary>
    CoreReleased,

    /// <summary>The Gateway runs the core now.</summary>
    CoreHosted,
}

/// <summary>How this app holds the core at the moment of a step.</summary>
public enum CoreLink
{
    /// <summary>No core: stopped, dropped, or a start is under way.</summary>
    None,

    /// <summary>This app runs the core in process.</summary>
    Hosting,

    /// <summary>This app is attached to the core another process runs.</summary>
    Attached,
}

/// <summary>What the app does after one step of <see cref="CoreHandover"/>.</summary>
public enum HandoverAction
{
    None,

    /// <summary>The Gateway posts <see cref="HandoverSignal.CoreWanted"/>.</summary>
    PostWanted,

    /// <summary>
    /// The host stops its core and, only when the stop freed it, posts
    /// <see cref="HandoverSignal.CoreReleased"/>.
    /// </summary>
    StopCoreAndPostReleased,

    /// <summary>
    /// The Gateway lets go of the stopping core, runs its own as soon as the
    /// lock frees (<see cref="CoreHandover.WaitForRelease"/>, then the usual
    /// start), and posts <see cref="HandoverSignal.CoreHosted"/> when it ended
    /// up hosting.
    /// </summary>
    StartCoreAndPostHosted,

    /// <summary>The old host starts again on the shared core (the usual start-then-attach).</summary>
    Reattach,

    /// <summary>
    /// An attached app whose host went away drops the dead connection and
    /// starts the usual way, which runs the core when no app does.
    /// </summary>
    StartOwnCore,
}

/// <summary>One step's inputs. <paramref name="Now"/> is a monotonic clock reading.</summary>
/// <param name="Link">How this app holds the core now.</param>
/// <param name="RootsDeclared">
/// Gateway only: the core it is on has both session declarations
/// (<see cref="CoreHandover.RootsDeclaredFrom"/>). A Gateway without them
/// never asks for the core.
/// </param>
/// <param name="GatewayRunning">
/// Non-Gateway only: the Gateway is open on this state directory
/// (<c>CoreHandover.gatewayIsRunning</c> on macOS).
/// </param>
/// <param name="HandoverReady">
/// The host's <c>core_handover_ready</c> answer, read this step because
/// <see cref="CoreHandover.ShouldAskReady"/> said so; null when not asked.
/// </param>
/// <param name="Signal">A signal that arrived, or null for a timer step.</param>
/// <param name="HostGone">The attached connection failed as a closed pipe does (<see cref="CoreHandover.IsHostGone"/>).</param>
/// <param name="Now">The step's time.</param>
public readonly record struct HandoverInput(
    CoreLink Link,
    bool RootsDeclared,
    bool GatewayRunning,
    bool? HandoverReady,
    HandoverSignal? Signal,
    bool HostGone,
    TimeSpan Now);

/// <summary>
/// Hands the shared core to the Gateway, as <c>macos/Sources/TraceCommonsApp/Suite/CoreHandover.swift</c>
/// does (spec 2026-12-17-windows-chat-app section 3):
/// <list type="number">
/// <item>The Gateway, attached and with both session declarations, posts
/// <see cref="HandoverSignal.CoreWanted"/> every <see cref="AskEvery"/> for
/// <see cref="AskFor"/>.</item>
/// <item>The host (Chat) asks its core <c>core_handover_ready</c> every
/// <see cref="CheckEvery"/> while the Gateway runs.</item>
/// <item>Once the answer is ready it stops its core and posts
/// <see cref="HandoverSignal.CoreReleased"/>.</item>
/// <item>The Gateway runs the core as soon as the lock frees and posts
/// <see cref="HandoverSignal.CoreHosted"/>.</item>
/// <item>The old host starts again on hearing it, or after
/// <see cref="WaitForRelease"/>, and attaches.</item>
/// </list>
/// An attached app whose host went away starts its own core: at once, or for
/// a non-Gateway app while the Gateway runs, after
/// <see cref="WaitForGateway"/> (<c>CoreHandover.waitForHost</c>).
/// Pure: time comes in as <see cref="HandoverInput.Now"/>, and every effect
/// is an action the app performs.
/// </summary>
public sealed class CoreHandover
{
    /// <summary>The host's question to its core (<c>daemon/handover.rs</c>): answers <c>{"ready": bool, ...}</c>.</summary>
    public const string ReadyMethod = "core_handover_ready";

    // Timings copied from CoreHandover.swift:35-46.

    /// <summary>How often the Gateway asks (<c>askEvery</c>).</summary>
    public static readonly TimeSpan AskEvery = TimeSpan.FromSeconds(2);

    /// <summary>For how long the Gateway asks (<c>askFor</c>).</summary>
    public static readonly TimeSpan AskFor = TimeSpan.FromSeconds(30);

    /// <summary>How often a busy host asks its core again (<c>checkEvery</c>).</summary>
    public static readonly TimeSpan CheckEvery = TimeSpan.FromSeconds(2);

    /// <summary>
    /// How long the Gateway waits for a released core's lock, and the old
    /// host for the Gateway to say it runs the core (<c>waitForRelease</c>).
    /// </summary>
    public static readonly TimeSpan WaitForRelease = TimeSpan.FromSeconds(20);

    /// <summary>How long an app whose host quit waits for the Gateway to run the core (<c>waitForGateway</c>).</summary>
    public static readonly TimeSpan WaitForGateway = TimeSpan.FromSeconds(10);

    /// <summary>Wait between host-first attempts (<c>Thread.sleep(forTimeInterval: 0.25)</c>, DaemonStartup.swift:144).</summary>
    public static readonly TimeSpan HostFirstRetry = TimeSpan.FromMilliseconds(250);

    /// <summary>
    /// The named event for <paramref name="signal"/> on the state directory
    /// whose digest is <paramref name="stateDirDigest"/>: in the session's
    /// <c>Local\</c> namespace, never naming the path.
    /// </summary>
    public static string SignalName(HandoverSignal signal, string stateDirDigest) =>
        $"Local\\NearAI.{signal}.{stateDirDigest}";

    /// <summary>
    /// The first 16 lowercase hex characters of the SHA-256 of
    /// <paramref name="stateDir"/>'s UTF-8 bytes: the digest
    /// <c>win_pipe::pipe_name</c> puts in the pipe's name. Rust hashes the
    /// directory string exactly as it was passed to the C ABI
    /// (<c>ConfigStore::open</c> does not canonicalise it), so pass the same
    /// string the app starts the core with.
    /// </summary>
    public static string StateDirDigest(string stateDir)
    {
        ArgumentNullException.ThrowIfNull(stateDir);
        byte[] hash = SHA256.HashData(Encoding.UTF8.GetBytes(stateDir));
        return Convert.ToHexString(hash, 0, 8).ToLowerInvariant();
    }

    /// <summary>
    /// The signals <paramref name="role"/> waits on. Each event is auto-reset,
    /// so a set wakes one waiter: each signal has exactly one listening role,
    /// and a poster never waits on its own signal.
    /// </summary>
    public static IReadOnlyList<HandoverSignal> ListensFor(AppRole role) =>
        role == AppRole.Gateway
            ? new[] { HandoverSignal.CoreReleased }
            : new[] { HandoverSignal.CoreWanted, HandoverSignal.CoreHosted };

    /// <summary>
    /// Whether an attached call's error frame is the host going away: the
    /// C ABI's <c>unavailable</c> frame for a closed or failed pipe
    /// (<c>daemon-disconnected</c>, <c>attached-transport-failed</c>). A core
    /// that answers with any other refusal is still there.
    /// </summary>
    public static bool IsHostGone(DaemonError? error) =>
        error is { Code: "unavailable", Message: "daemon-disconnected" or "attached-transport-failed" };

    /// <summary>
    /// The host's <c>core_handover_ready</c> answer, failing closed: true only
    /// for a success frame whose <c>ready</c> is exactly true.
    /// </summary>
    public static bool ReadyFrom(DaemonResponse? response) =>
        response is { IsError: false, Result: { ValueKind: JsonValueKind.Object } result }
        && result.TryGetProperty("ready", out JsonElement ready)
        && ready.ValueKind == JsonValueKind.True;

    /// <summary>
    /// Whether a <c>get_settings</c> answer carries both session declarations.
    /// The rule is <c>daemon::settings::roots_declared</c> (claude and codex
    /// declared); this only reads their presence, which <c>get_settings</c>
    /// reports as <c>claude_source_mode</c> / <c>codex_source_mode</c>:
    /// <c>watch</c> or <c>off</c> is declared, <c>unset</c> or anything else is
    /// not. An error frame is undeclared.
    /// </summary>
    public static bool RootsDeclaredFrom(DaemonResponse? response)
    {
        if (response is not { IsError: false, Result: { ValueKind: JsonValueKind.Object } result })
        {
            return false;
        }

        return Declared(result, "claude_source_mode") && Declared(result, "codex_source_mode");

        static bool Declared(JsonElement settings, string key) =>
            settings.TryGetProperty(key, out JsonElement mode)
            && mode.ValueKind == JsonValueKind.String
            && mode.GetString() is "watch" or "off";
    }

    /// <summary>
    /// Whether the Gateway's host-first start tries running the core again:
    /// only while the released core still holds the lock
    /// (<see cref="TcException.AlreadyRunningLabel"/>) and before
    /// <paramref name="deadline"/> (DaemonStartup.swift:138-146). After it,
    /// the usual start-then-attach runs.
    /// </summary>
    public static bool ShouldRetryHost(string? startLabel, TimeSpan now, TimeSpan deadline) =>
        startLabel == TcException.AlreadyRunningLabel && now < deadline;

    private readonly AppRole _role;

    // The Gateway's asking round: started when it is first attached with both
    // declarations, so a slow roots answer cannot spend the window.
    private bool _askedThisAttachment;
    private TimeSpan? _askUntil;
    private TimeSpan _nextAsk;

    // The host's checking.
    private bool _checking;
    private TimeSpan _nextCheck;
    private TimeSpan? _awaitingHostedUntil;

    // An attached app whose host went away.
    private TimeSpan? _hostGoneUntil;

    public CoreHandover(AppRole role) => _role = role;

    /// <summary>
    /// Whether to read <c>core_handover_ready</c> before the step at
    /// <paramref name="now"/>: only while checking for a Gateway that asked,
    /// every <see cref="CheckEvery"/>.
    /// </summary>
    public bool ShouldAskReady(TimeSpan now) => _checking && now >= _nextCheck;

    /// <summary>One step: a signal that arrived, or a timer tick.</summary>
    public HandoverAction Step(HandoverInput input)
    {
        TimeSpan now = input.Now;

        if (input.Link != CoreLink.Attached)
        {
            _askedThisAttachment = false;
            _askUntil = null;
            _hostGoneUntil = null;
        }

        if (input.Link != CoreLink.Hosting)
        {
            _checking = false;
        }

        // The host went away: start as usual, at once, or for a non-Gateway
        // app while the Gateway runs, after waitForGateway so the Gateway
        // gets to run it (AppModel.takeOverCoreIfHostQuit, CoreHandover.waitForHost).
        if (input.Link == CoreLink.Attached && input.HostGone)
        {
            _hostGoneUntil ??= now + (_role != AppRole.Gateway && input.GatewayRunning ? WaitForGateway : TimeSpan.Zero);
            if (now >= _hostGoneUntil)
            {
                _hostGoneUntil = null;
                _askedThisAttachment = false;
                _askUntil = null;
                return HandoverAction.StartOwnCore;
            }

            return HandoverAction.None;
        }

        switch (input.Signal)
        {
            case HandoverSignal.CoreReleased
                when _role == AppRole.Gateway && input.Link == CoreLink.Attached && input.RootsDeclared:
                // The next attachment is a new one: it asks again (macOS asks
                // whenever its start lands attached).
                _askedThisAttachment = false;
                _askUntil = null;
                return HandoverAction.StartCoreAndPostHosted;

            case HandoverSignal.CoreWanted
                when _role != AppRole.Gateway && input.Link == CoreLink.Hosting
                    && !_checking && _awaitingHostedUntil is null:
                _checking = true;
                _nextCheck = now;
                break;

            case HandoverSignal.CoreHosted when _role != AppRole.Gateway && _awaitingHostedUntil is not null:
                _awaitingHostedUntil = null;
                return input.Link == CoreLink.None ? HandoverAction.Reattach : HandoverAction.None;
        }

        // The old host, its core stopped, waits for the Gateway to say it runs
        // it, then starts again either way.
        if (_awaitingHostedUntil is TimeSpan until)
        {
            if (input.Link != CoreLink.None)
            {
                // The stop did not free the core, or the app started again already.
                _awaitingHostedUntil = null;
            }
            else if (now >= until)
            {
                _awaitingHostedUntil = null;
                return HandoverAction.Reattach;
            }
        }

        // The host checks while the Gateway runs, and stops its core only on
        // a ready answer.
        if (_checking)
        {
            if (!input.GatewayRunning)
            {
                _checking = false;
            }
            else if (input.HandoverReady is bool ready)
            {
                _nextCheck = now + CheckEvery;
                if (ready)
                {
                    _checking = false;
                    _awaitingHostedUntil = now + WaitForRelease;
                    return HandoverAction.StopCoreAndPostReleased;
                }
            }
        }

        // The Gateway asks, attached and with both declarations only.
        if (_role == AppRole.Gateway && input.Link == CoreLink.Attached && input.RootsDeclared)
        {
            if (!_askedThisAttachment)
            {
                _askedThisAttachment = true;
                _askUntil = now + AskFor;
                _nextAsk = now;
            }

            if (_askUntil is TimeSpan askUntil && now < askUntil && now >= _nextAsk)
            {
                _nextAsk = now + AskEvery;
                return HandoverAction.PostWanted;
            }
        }

        return HandoverAction.None;
    }
}
