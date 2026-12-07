using System;
using System.Threading;
using System.Threading.Tasks;

namespace TraceCommons.Interop.Chat;

/// <summary>The real clock: the machine's time and zone, and <see cref="Task.Delay(TimeSpan, CancellationToken)"/>.</summary>
public sealed class SystemChatClock : IChatClock
{
    public static SystemChatClock Shared { get; } = new();

    public DateTimeOffset Now => DateTimeOffset.Now;

    public TimeZoneInfo Zone => TimeZoneInfo.Local;

    public Task Delay(TimeSpan delay, CancellationToken token) => Task.Delay(delay, token);
}
