using System;
using System.Collections.Generic;
using System.Threading.Tasks;
using TraceCommons.Interop.Shell;
using Xunit;

namespace TraceCommons.Interop.Tests;

/// <summary>Quitting the Gateway never cuts off what the Chat app is doing on its core.</summary>
public class QuitWaitTests
{
    private const string Clear = "{\"result\":{\"ready\":true,\"streaming_replies\":false,\"temporary_chats\":0,\"coding_sessions\":0,\"sign_ins\":0}}";
    private const string Streaming = "{\"result\":{\"ready\":false,\"streaming_replies\":true,\"temporary_chats\":0,\"coding_sessions\":0,\"sign_ins\":0}}";

    private sealed class App
    {
        public bool ChatRunning = true;
        public string Answer = Streaming;
        public int Asked;
        public int Hidden;
        public List<TimeSpan> Delays { get; } = new();
        public TaskCompletionSource Tick = new();
        public QuitWait Wait { get; }

        public App() => Wait = new QuitWait(
            () => ChatRunning,
            () => { Asked++; return Task.FromResult(DaemonResponse.Parse(Answer)); },
            every => { Delays.Add(every); return Tick.Task; });

        public Task<bool> Quit() => Wait.RunAsync(() => Hidden++);

        public void Next()
        {
            TaskCompletionSource passed = Tick;
            Tick = new TaskCompletionSource();
            passed.SetResult();
        }
    }

    [Theory]
    [InlineData(Clear, false)]
    [InlineData(Streaming, true)]
    [InlineData("{\"result\":{\"ready\":false,\"streaming_replies\":false,\"temporary_chats\":1,\"coding_sessions\":0}}", true)]
    [InlineData("{\"result\":{\"ready\":false,\"streaming_replies\":false,\"temporary_chats\":0,\"coding_sessions\":0,\"sign_ins\":1}}", true)]
    [InlineData("{\"result\":{\"ready\":false,\"streaming_replies\":false,\"temporary_chats\":0,\"coding_sessions\":2,\"sign_ins\":0}}", false)]
    [InlineData("{\"result\":{\"ready\":false,\"streaming_replies\":true,\"temporary_chats\":0,\"coding_sessions\":2}}", true)]
    [InlineData("{\"error\":{\"code\":\"unknown_method\",\"message\":\"x\"}}", false)]
    public void OnlyWhatEndsWithThisProcessHoldsAQuit(string answer, bool holds) =>
        Assert.Equal(holds, QuitWait.HoldsQuit(DaemonResponse.Parse(answer)));

    [Fact]
    public async Task WithoutChatTheQuitDoesNotAsk()
    {
        var app = new App { ChatRunning = false };
        Assert.True(await app.Quit());
        Assert.Equal(0, app.Asked);
        Assert.Equal(0, app.Hidden);
        Assert.False(app.Wait.Active);
    }

    [Fact]
    public async Task ItHidesOnceAsksEveryTwoSecondsAndEndsWhenClear()
    {
        var app = new App();
        Task<bool> quit = app.Quit();
        Assert.True(app.Wait.Waiting);
        app.Next();
        app.Next();
        Assert.False(quit.IsCompleted);
        Assert.Equal(1, app.Hidden);
        Assert.Equal(3, app.Asked);
        Assert.All(app.Delays, every => Assert.Equal(TimeSpan.FromSeconds(2), every));

        app.Answer = Clear;
        app.Next();
        Assert.True(await quit);
        Assert.False(app.Wait.Active);
    }

    [Fact]
    public async Task ItEndsOnceChatHasGone()
    {
        var app = new App();
        Task<bool> quit = app.Quit();
        app.ChatRunning = false;
        app.Next();
        Assert.True(await quit);
        Assert.Equal(1, app.Asked);
    }

    [Fact]
    public async Task OpeningTheAppAgainCancelsItAndALaterQuitStartsOver()
    {
        var app = new App();
        Task<bool> first = app.Quit();
        app.Wait.Cancel();
        Assert.False(app.Wait.Active);

        // The cancelled wait is still between two asks when the next begins.
        Task<bool> second = app.Quit();
        app.Answer = Clear;
        app.Next();
        Assert.False(await first);
        Assert.True(await second);
        Assert.Equal(2, app.Hidden);
    }

    [Fact]
    public async Task ASecondQuitWhileWaitingDoesNothing()
    {
        var app = new App();
        Task<bool> quit = app.Quit();
        Assert.False(await app.Quit());
        Assert.False(quit.IsCompleted);
        Assert.True(app.Wait.Waiting);
    }
}
