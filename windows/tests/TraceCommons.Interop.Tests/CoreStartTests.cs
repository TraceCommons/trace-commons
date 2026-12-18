using TraceCommons.Interop.Shell;
using Xunit;

namespace TraceCommons.Interop.Tests;

public class CoreStartTests
{
    [Theory]
    [InlineData(AppRole.Gateway, null, null, CoreStartStep.Host)]
    [InlineData(AppRole.Chat, null, null, CoreStartStep.HostChatOnly)]
    [InlineData(AppRole.Gateway, "already-running", null, CoreStartStep.Attach)]
    [InlineData(AppRole.Chat, "already-running", null, CoreStartStep.Attach)]
    [InlineData(AppRole.Chat, "already-running", "no-daemon-listening", CoreStartStep.Refused)]
    [InlineData(AppRole.Gateway, "already-running", "attach-failed", CoreStartStep.Refused)]
    [InlineData(AppRole.Gateway, "roots-not-declared", null, CoreStartStep.NeedsRoots)]
    [InlineData(AppRole.Chat, "roots-not-declared", null, CoreStartStep.Refused)]
    [InlineData(AppRole.Chat, "daemon-start-failed", null, CoreStartStep.Refused)]
    [InlineData(AppRole.Gateway, "state-directory-not-writable", null, CoreStartStep.Refused)]
    [InlineData(AppRole.Gateway, "some-future-label", null, CoreStartStep.Refused)]
    public void After_cases(AppRole role, string? start, string? attach, CoreStartStep expected)
    {
        Assert.Equal(expected, CoreStart.After(role, start, attach));
    }
}
