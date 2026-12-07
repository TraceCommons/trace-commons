using System;
using System.IO;
using System.Text.Json;
using TraceCommons.Interop.Chat;
using Xunit;

namespace TraceCommons.Interop.Tests;

/// <summary>
/// <see cref="TcDaemon.Redeclare"/> against the real daemon (TCDaemon.swift:448):
/// the chat events are declared on the live subscription without a second
/// one, and shutdown still frees the handle afterwards.
/// </summary>
public sealed class ChatRedeclareTests : IDisposable
{
    // Short for the 104-byte unix socket path cap (see NativeRoundTripTests.ShortTempDir).
    private readonly string _configDir = Path.Combine(Path.GetTempPath(), "tc-" + Guid.NewGuid().ToString("n")[..8]);

    public void Dispose()
    {
        try
        {
            Directory.Delete(_configDir, recursive: true);
        }
        catch (IOException)
        {
        }
    }

    [Fact]
    public void RedeclareSwapsTheLiveRegistrationAndShutdownStillFrees()
    {
        string claude = Path.Combine(_configDir, "claude");
        string codex = Path.Combine(_configDir, "codex");
        Directory.CreateDirectory(claude);
        Directory.CreateDirectory(codex);
        var daemon = new TcDaemon(_configDir, JsonSerializer.Serialize(new { claude_root = claude, codex_root = codex }));

        Assert.False(daemon.Redeclare(ChatMethods.OptInEvents));

        TcSubscription? subscription = daemon.Subscribe(_ => { });
        Assert.NotNull(subscription);
        ulong first = subscription!.Token;
        Assert.True(daemon.Redeclare(ChatMethods.OptInEvents));
        Assert.NotEqual(first, subscription.Token);
        Assert.True(subscription.RootsHeld);
        Assert.True(daemon.Redeclare(null));

        Assert.Equal(TcDaemon.ShutdownOutcome.Freed, daemon.Shutdown(subscription));
    }
}
