using System;
using System.IO;
using System.Linq;
using System.Xml.Linq;
using Xunit;

namespace TraceCommons.Interop.Tests;

/// <summary>
/// The Windows App SDK the app ships. In every 1.6 release its resource loader
/// (<c>MrmGetFilePathFromName</c> in MRM.dll) passes a buffer's size in bytes
/// where a count of characters belongs, so starting the app from a long path
/// corrupts the heap and about half of launches die with 0xc0000374 before
/// any window opens. The fix, WindowsAppSDK #4873, is in the 1.6.3 source but
/// first in a shipped binary in 1.7.
/// </summary>
public class AppSdkVersionTests
{
    /// <summary>1.7.0, the first release whose MRM.dll has the fix.</summary>
    private static readonly Version FirstFixed = new(1, 7, 250310001);

    [Theory]
    [InlineData("TraceCommons.App.csproj.txt")]
    [InlineData("TraceCommons.RenderTests.csproj.txt")]
    public void TheWindowsAppSdkHasTheResourceLoaderFix(string file)
    {
        XDocument project = XDocument.Load(Path.Combine(AppContext.BaseDirectory, "manifest-source", file));
        string? pinned = project.Descendants()
            .Single(e => e.Name.LocalName == "PackageReference" && (string?)e.Attribute("Include") == "Microsoft.WindowsAppSDK")
            .Attribute("Version")?.Value;

        Assert.True(Version.TryParse(pinned, out Version? version), $"{file} pins no plain version: {pinned}");
        Assert.True(version >= FirstFixed, $"{file} pins {version}, older than {FirstFixed}.");
    }
}
