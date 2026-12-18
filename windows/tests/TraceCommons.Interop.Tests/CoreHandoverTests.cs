using System;
using System.Linq;
using TraceCommons.Interop.Shell;
using Xunit;

namespace TraceCommons.Interop.Tests;

public class CoreHandoverTests
{
    private static TimeSpan S(double seconds) => TimeSpan.FromSeconds(seconds);

    private static HandoverInput Gateway(
        double now, CoreLink link = CoreLink.Attached, bool roots = true,
        HandoverSignal? signal = null, bool hostGone = false) =>
        new(link, roots, GatewayRunning: true, HandoverReady: null, signal, hostGone, S(now));

    private static HandoverInput Chat(
        double now, CoreLink link = CoreLink.Hosting, bool? ready = null,
        HandoverSignal? signal = null, bool gatewayRunning = true, bool hostGone = false) =>
        new(link, RootsDeclared: false, gatewayRunning, ready, signal, hostGone, S(now));

    [Fact]
    public void gateway_with_roots_takes_core_from_chat()
    {
        var gateway = new CoreHandover(AppRole.Gateway);
        var chat = new CoreHandover(AppRole.Chat);

        // The Gateway, attached with both declarations, asks at once and every 2 s.
        Assert.Equal(HandoverAction.PostWanted, gateway.Step(Gateway(0)));
        Assert.Equal(HandoverAction.None, gateway.Step(Gateway(1)));
        Assert.Equal(HandoverAction.PostWanted, gateway.Step(Gateway(2)));

        // Chat hears it and checks; a busy core holds it (Review Focus 2).
        Assert.Equal(HandoverAction.None, chat.Step(Chat(0, signal: HandoverSignal.CoreWanted)));
        Assert.True(chat.ShouldAskReady(S(0)));
        Assert.Equal(HandoverAction.None, chat.Step(Chat(0, ready: false)));
        Assert.False(chat.ShouldAskReady(S(1)));
        Assert.True(chat.ShouldAskReady(S(2)));
        Assert.Equal(HandoverAction.StopCoreAndPostReleased, chat.Step(Chat(2, ready: true)));
        Assert.False(chat.ShouldAskReady(S(4)));

        // The stop takes 8 s; the 20 s wait for Hosted starts at the post, not before it.
        Assert.Equal(HandoverAction.None, chat.Step(Chat(9, link: CoreLink.None)));
        chat.ReleasePosted(S(10));
        Assert.Equal(HandoverAction.None, chat.Step(Chat(25, link: CoreLink.None)));

        // The Gateway takes it on the release.
        Assert.Equal(
            HandoverAction.StartCoreAndPostHosted,
            gateway.Step(Gateway(3, signal: HandoverSignal.CoreReleased)));
        Assert.Equal(HandoverAction.None, gateway.Step(Gateway(4, link: CoreLink.Hosting)));

        // Chat, stopped, attaches once the Gateway says it runs the core.
        Assert.Equal(HandoverAction.Reattach, chat.Step(Chat(26, link: CoreLink.None, signal: HandoverSignal.CoreHosted)));
        Assert.Equal(HandoverAction.None, chat.Step(Chat(40, link: CoreLink.None)));
    }

    [Fact]
    public void gateway_stops_asking_after_the_window_and_chat_restarts_without_hosted()
    {
        var gateway = new CoreHandover(AppRole.Gateway);
        int posts = Enumerable.Range(0, 40).Count(t => gateway.Step(Gateway(t)) == HandoverAction.PostWanted);
        Assert.Equal(15, posts); // every 2 s for 30 s

        var chat = new CoreHandover(AppRole.Chat);
        chat.Step(Chat(0, signal: HandoverSignal.CoreWanted));
        Assert.Equal(HandoverAction.StopCoreAndPostReleased, chat.Step(Chat(0, ready: true)));
        chat.ReleasePosted(S(5));
        Assert.Equal(HandoverAction.None, chat.Step(Chat(24.9, link: CoreLink.None)));
        Assert.Equal(HandoverAction.Reattach, chat.Step(Chat(25, link: CoreLink.None)));

        // A stop that freed nothing posts no release: no wait, no Reattach.
        var leaked = new CoreHandover(AppRole.Chat);
        leaked.Step(Chat(0, signal: HandoverSignal.CoreWanted));
        Assert.Equal(HandoverAction.StopCoreAndPostReleased, leaked.Step(Chat(0, ready: true)));
        Assert.Equal(HandoverAction.None, leaked.Step(Chat(1, link: CoreLink.Attached)));
        leaked.ReleasePosted(S(2));
        Assert.Equal(HandoverAction.None, leaked.Step(Chat(60, link: CoreLink.None)));
    }

    [Fact]
    public void gateway_without_roots_never_asks()
    {
        var gateway = new CoreHandover(AppRole.Gateway);
        for (int t = 0; t < 60; t++)
        {
            Assert.Equal(HandoverAction.None, gateway.Step(Gateway(t, roots: false)));
        }

        // Nor takes a core released anyway.
        Assert.Equal(
            HandoverAction.None,
            gateway.Step(Gateway(60, roots: false, signal: HandoverSignal.CoreReleased)));

        // Once the answer is written over the attached handle, the full window starts then.
        Assert.Equal(HandoverAction.PostWanted, gateway.Step(Gateway(100)));
        Assert.Equal(HandoverAction.PostWanted, gateway.Step(Gateway(128)));
        Assert.Equal(HandoverAction.None, gateway.Step(Gateway(130)));
    }

    [Fact]
    public void chat_never_releases_unless_ready_and_the_gateway_runs()
    {
        var chat = new CoreHandover(AppRole.Chat);
        chat.Step(Chat(0, signal: HandoverSignal.CoreWanted));
        for (int t = 0; t < 100; t += 2)
        {
            Assert.Equal(HandoverAction.None, chat.Step(Chat(t, ready: false)));
            Assert.Equal(HandoverAction.None, chat.Step(Chat(t + 1)));
        }

        // The Gateway quit: checking ends, and a late ready answer releases nothing.
        Assert.Equal(HandoverAction.None, chat.Step(Chat(100, gatewayRunning: false)));
        Assert.False(chat.ShouldAskReady(S(102)));
        Assert.Equal(HandoverAction.None, chat.Step(Chat(102, ready: true)));

        // The Gateway never releases, and Chat never asks.
        var gateway = new CoreHandover(AppRole.Gateway);
        Assert.Equal(HandoverAction.None, gateway.Step(Gateway(0, link: CoreLink.Hosting, signal: HandoverSignal.CoreWanted)));
        Assert.Equal(HandoverAction.None, gateway.Step(new HandoverInput(CoreLink.Hosting, true, true, true, null, false, S(1))));
        Assert.Equal(HandoverAction.None, chat.Step(Chat(200, link: CoreLink.Attached)));
    }

    [Fact]
    public void host_gone_starts_own_core_after_timeout()
    {
        // Every app starts at once; only how long it tries attaching first differs.
        var gateway = new CoreHandover(AppRole.Gateway);
        Assert.Equal(HandoverAction.StartOwnCore, gateway.Step(Gateway(0, hostGone: true)));
        var chat = new CoreHandover(AppRole.Chat);
        Assert.Equal(HandoverAction.StartOwnCore, chat.Step(Chat(0, link: CoreLink.Attached, hostGone: true)));

        // macOS waitForHost: attach first for 10 s only in a non-Gateway app while the Gateway runs.
        Assert.Null(CoreHandover.AttachFirstWait(AppRole.Gateway, gatewayRunning: true));
        Assert.Equal(S(10), CoreHandover.AttachFirstWait(AppRole.Chat, gatewayRunning: true));
        Assert.Null(CoreHandover.AttachFirstWait(AppRole.Chat, gatewayRunning: false));
    }

    [Theory]
    // One gone answer is not enough: a timed-out call on a busy core says daemon-disconnected too.
    [InlineData(new[] { "daemon-disconnected" }, false)]
    [InlineData(new[] { "daemon-disconnected", "daemon-disconnected" }, true)]
    [InlineData(new[] { "attached-transport-failed", "daemon-disconnected" }, true)]
    [InlineData(new[] { "daemon-disconnected", "ok", "daemon-disconnected" }, false)]
    public void host_gone_needs_two_answers_in_a_row(string[] answers, bool gone)
    {
        int run = 0;
        foreach (string answer in answers)
        {
            run = CoreHandover.NextGoneRun(run, answer == "ok" ? null : new DaemonError { Code = "unavailable", Message = answer });
        }

        Assert.Equal(gone, run >= CoreHandover.HostGoneConfirmations);
    }

    [Fact]
    public void signal_names_differ_per_state_dir()
    {
        string a = CoreHandover.StateDirDigest(@"C:\Users\alice\AppData\Local\trace-commons");
        string b = CoreHandover.StateDirDigest(@"C:\Users\bob\AppData\Local\trace-commons");

        // Vectors computed from win_pipe::pipe_name's rule: the first 16 hex
        // of SHA-256 over the directory string's UTF-8 bytes
        // (printf '%s' '<dir>' | shasum -a 256 | cut -c1-16).
        Assert.Equal("6b1f8eac9f69b9e9", a);
        Assert.Equal("80d43296d654124d", b);
        Assert.Equal("70e4558e95d57dda", CoreHandover.StateDirDigest("C:\\Users\\zo\u00eb\\AppData\\Local\\trace-commons"));

        Assert.Equal(@"Local\NearAI.CoreWanted.6b1f8eac9f69b9e9", CoreHandover.SignalName(HandoverSignal.CoreWanted, a));
        foreach (HandoverSignal signal in Enum.GetValues<HandoverSignal>())
        {
            Assert.NotEqual(CoreHandover.SignalName(signal, a), CoreHandover.SignalName(signal, b));
            Assert.DoesNotContain("alice", CoreHandover.SignalName(signal, a));
        }

        // Each signal has one listening role, so an auto-reset set wakes the right app.
        var heard = CoreHandover.ListensFor(AppRole.Gateway).Concat(CoreHandover.ListensFor(AppRole.Chat)).ToList();
        Assert.Equal(Enum.GetValues<HandoverSignal>().OrderBy(s => s), heard.OrderBy(s => s));
    }

    [Theory]
    [InlineData("{\"id\":1,\"result\":{\"ready\":true,\"streaming_replies\":false}}", true)]
    [InlineData("{\"id\":1,\"result\":{\"ready\":false,\"streaming_replies\":true}}", false)]
    [InlineData("{\"id\":1,\"result\":{\"ready\":\"true\"}}", false)]
    [InlineData("{\"id\":1,\"result\":{}}", false)]
    [InlineData("{\"id\":1,\"error\":{\"code\":\"unavailable\",\"message\":\"daemon-disconnected\"}}", false)]
    public void ready_fails_closed(string json, bool expected)
    {
        Assert.Equal(expected, CoreHandover.ReadyFrom(DaemonResponse.Parse(json)));
    }

    [Theory]
    [InlineData("{\"id\":1,\"result\":{\"roots_declared\":true}}", true)]
    [InlineData("{\"id\":1,\"result\":{\"roots_declared\":false,\"claude_source_mode\":\"watch\",\"codex_source_mode\":\"off\"}}", false)]
    [InlineData("{\"id\":1,\"result\":{\"claude_source_mode\":\"watch\",\"codex_source_mode\":\"off\"}}", false)]
    [InlineData("{\"id\":1,\"error\":{\"code\":\"unavailable\",\"message\":\"daemon-disconnected\"}}", false)]
    public void roots_declared_is_the_cores_answer(string json, bool expected)
    {
        Assert.Equal(expected, CoreHandover.RootsDeclaredFrom(DaemonResponse.Parse(json)));
    }

    [Theory]
    [InlineData("unavailable", "daemon-disconnected", true)]
    [InlineData("unavailable", "attached-transport-failed", true)]
    [InlineData("unavailable", "daemon-stopped", false)]
    [InlineData("refused", "attached-stop-refused", false)]
    public void host_gone_is_a_closed_pipe_only(string code, string message, bool expected)
    {
        Assert.Equal(expected, CoreHandover.IsHostGone(new DaemonError { Code = code, Message = message }));
    }

    [Theory]
    [InlineData("already-running", 0, 20, true)]
    [InlineData("already-running", 20, 20, false)]
    [InlineData("roots-not-declared", 0, 20, false)]
    [InlineData(null, 0, 20, false)]
    public void host_first_retries_only_while_the_lock_is_held(string? label, double now, double deadline, bool expected)
    {
        Assert.Equal(expected, CoreHandover.ShouldRetryHost(label, S(now), S(deadline)));
    }
}
