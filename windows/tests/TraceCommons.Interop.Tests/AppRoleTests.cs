using TraceCommons.Interop.Shell;
using Xunit;

namespace TraceCommons.Interop.Tests;

public class AppRoleTests
{
    [Theory]
    [InlineData("Iqlusion.NearAIChat", null, false, AppRole.Chat)]
    [InlineData("Iqlusion.TraceCommons", "chat", true, AppRole.Gateway)]
    [InlineData(null, "chat", true, AppRole.Chat)]
    [InlineData(null, "chat", false, AppRole.Gateway)]
    [InlineData(null, null, true, AppRole.Gateway)]
    public void From_cases(string? package, string? env, bool debug, AppRole expected)
    {
        Assert.Equal(expected, AppRoles.From(package, env, debug));
    }
}
