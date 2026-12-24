using System;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Xml.Linq;
using TraceCommons.Interop.Shell;
using Xunit;

namespace TraceCommons.Interop.Tests;

/// <summary>
/// The MSIX manifest names the app with the core's name (W10, checklist J1):
/// <c>brand::APP_NAME</c>, read through <c>tc_app_name</c>, which is
/// "NEAR AI Gateway" (crates/trace-commons-contributor/src/brand.rs:28-35).
/// The manifest cannot read the core at install time, so this test is what
/// keeps the two together.
/// </summary>
public class ManifestBrandTests
{
    private static XDocument Manifest() =>
        XDocument.Load(Path.Combine(AppContext.BaseDirectory, "manifest-source", "Package.appxmanifest.txt"));

    [Fact]
    public void TheCoresAppNameIsNearAIGateway()
    {
        // brand.rs:30, the macro's one literal.
        Assert.Equal("NEAR AI Gateway", MonitorWords.AppName);
    }

    /// <summary>
    /// The four names Windows shows for the app: the package's
    /// <c>Properties/DisplayName</c>, the tile's <c>VisualElements</c>
    /// <c>DisplayName</c>, the startup task's, which Settings &gt; Apps &gt;
    /// Startup lists, and the invite protocol's <c>uap:DisplayName</c>, which
    /// is the app name alone (owner decision W10-D2 (a), 2026-11-19).
    /// </summary>
    [Fact]
    public void EveryAppNameTheManifestShowsIsTheCores()
    {
        XDocument manifest = Manifest();
        string package = manifest.Descendants().Single(e => e.Name.LocalName == "Properties")
            .Elements().Single(e => e.Name.LocalName == "DisplayName").Value;
        XElement app = manifest.Descendants().Single(e => e.Name.LocalName == "Application" && (string?)e.Attribute("Id") == "App");
        string tile = app.Elements().Single(e => e.Name.LocalName == "VisualElements")
            .Attribute("DisplayName")!.Value;
        string startup = app.Descendants().Single(e => e.Name.LocalName == "StartupTask")
            .Attribute("DisplayName")!.Value;

        Assert.Equal(MonitorWords.AppName, package);
        Assert.Equal(MonitorWords.AppName, tile);
        Assert.Equal(MonitorWords.AppName, startup);

        string invite = app.Descendants().Single(e => e.Name.LocalName == "Protocol")
            .Elements().Single(e => e.Name.LocalName == "DisplayName").Value;
        Assert.Equal(MonitorWords.AppName, invite);
    }

    /// <summary>
    /// The unpackaged build registers the same protocol in HKCU, and its
    /// display name is the app name alone too (W10-D2 (a)).
    /// </summary>
    [Fact]
    public void TheUnpackagedInviteProtocolIsNamedForTheApp()
    {
        Assert.Equal(MonitorWords.AppName, InviteScheme.DisplayName);
    }

    /// <summary>
    /// The exe's version resource: <c>FileDescription</c> (from
    /// <c>AssemblyTitle</c>) is what Settings &gt; Apps &gt;
    /// Startup shows for an unpackaged build, and <c>ProductName</c> (from
    /// <c>Product</c>) is beside it in the file's properties. Both are the
    /// core's name; without them the SDK writes the assembly name,
    /// "TraceCommons" (checklist J1).
    /// </summary>
    [Fact]
    public void TheExesVersionResourceNamesTheApp()
    {
        XDocument project = XDocument.Load(
            Path.Combine(AppContext.BaseDirectory, "manifest-source", "TraceCommons.App.csproj.txt"));
        string? Property(string name) =>
            project.Descendants().SingleOrDefault(e => e.Name.LocalName == name)?.Value;

        Assert.Equal(MonitorWords.AppName, Property("AssemblyTitle"));
        Assert.Equal(MonitorWords.AppName, Property("Product"));
    }

    /// <summary>
    /// The exe's <c>CompanyName</c>, which Settings &gt; Apps &gt; Startup
    /// shows as the publisher beside the name. Unset, the SDK writes the
    /// assembly name, and it showed "TraceCommons" under "NEAR AI Gateway"
    /// (tc-win-az11, 2026-11-21). It is the publisher the packaged build
    /// shows, the manifest's <c>PublisherDisplayName</c>.
    /// </summary>
    [Fact]
    public void TheExesPublisherIsThePackagesNotTheAssemblyName()
    {
        XDocument project = XDocument.Load(
            Path.Combine(AppContext.BaseDirectory, "manifest-source", "TraceCommons.App.csproj.txt"));
        string? company = project.Descendants().SingleOrDefault(e => e.Name.LocalName == "Company")?.Value;
        string? publisher = Manifest().Descendants().Single(e => e.Name.LocalName == "PublisherDisplayName").Value;

        Assert.False(string.IsNullOrWhiteSpace(publisher));
        Assert.Equal(publisher, company);
        Assert.NotEqual("TraceCommons", company);
    }

    /// <summary>
    /// NEAR AI Chat ships as its own package, derived from the Gateway's
    /// manifest by derive-chat-manifest.ps1. Runs the script on the real
    /// manifest (pwsh, else Windows PowerShell) and checks the result.
    /// </summary>
    [Fact]
    public void Chat_manifest_is_derived()
    {
        string source = Path.Combine(AppContext.BaseDirectory, "manifest-source");
        string output = Path.Combine(Path.GetTempPath(), $"chat-manifest-{Guid.NewGuid():N}.appxmanifest");
        try
        {
            RunPowerShell(Path.Combine(source, "derive-chat-manifest.ps1"),
                Path.Combine(source, "Package.appxmanifest.txt"), output);

            XDocument gateway = Manifest();
            XDocument chat = XDocument.Load(output);
            static XElement Only(XContainer c, string name) => c.Descendants().Single(e => e.Name.LocalName == name);

            XElement identity = Only(chat, "Identity");
            Assert.Equal("Iqlusion.NearAIChat", (string?)identity.Attribute("Name"));
            // Stamping owns these two; the derivation must not touch them.
            XElement gatewayIdentity = Only(gateway, "Identity");
            Assert.Equal((string?)gatewayIdentity.Attribute("Publisher"), (string?)identity.Attribute("Publisher"));
            Assert.Equal((string?)gatewayIdentity.Attribute("Version"), (string?)identity.Attribute("Version"));

            Assert.Equal("NEAR AI Chat", Only(Only(chat, "Properties"), "DisplayName").Value);

            // The one application stays "App": UpdateRelaunch.ApplicationId.
            XElement app = Assert.Single(chat.Descendants(), e => e.Name.LocalName == "Application");
            Assert.Equal("App", (string?)app.Attribute("Id"));
            Assert.Equal("NEAR AI Chat", (string?)Only(app, "VisualElements").Attribute("DisplayName"));
            Assert.Equal("Private chat with NEAR AI models", (string?)Only(app, "VisualElements").Attribute("Description"));

            Assert.DoesNotContain(chat.Descendants(), e => e.Name.LocalName == "Protocol");
            Assert.DoesNotContain(chat.Descendants(), e => e.Name.LocalName == "StartupTask");
            Assert.DoesNotContain(chat.Descendants(), e => e.Name.LocalName == "AppExecutionAlias");
            Assert.DoesNotContain(chat.Descendants(), e => e.Name.LocalName == "Extensions");

            string[] capabilities = chat.Descendants().Where(e => e.Name.LocalName == "Capability")
                .Select(e => (string)e.Attribute("Name")!).OrderBy(n => n).ToArray();
            Assert.Equal(new[] { "packageManagement", "runFullTrust", "unvirtualizedResources" }, capabilities);
            Assert.Equal("disabled", Only(chat, "FileSystemWriteVirtualization").Value);
            Assert.Equal("disabled", Only(chat, "RegistryWriteVirtualization").Value);
        }
        finally
        {
            File.Delete(output);
        }
    }

    private static void RunPowerShell(string script, string gateway, string output)
    {
        foreach (string exe in new[] { "pwsh", "powershell" })
        {
            ProcessStartInfo start = new(exe) { RedirectStandardOutput = true, RedirectStandardError = true };
            foreach (string a in new[] { "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File", script, "-GatewayManifest", gateway, "-OutPath", output })
            {
                start.ArgumentList.Add(a);
            }

            Process? process;
            try
            {
                process = Process.Start(start);
            }
            catch (System.ComponentModel.Win32Exception)
            {
                continue; // not installed; try the next
            }

            using (process!)
            {
                // Drain stdout concurrently so a chatty script cannot fill the pipe and block.
                var stdout = process!.StandardOutput.ReadToEndAsync();
                string error = process.StandardError.ReadToEnd();
                stdout.GetAwaiter().GetResult();
                process.WaitForExit();
                Assert.True(process.ExitCode == 0, $"{exe} exited {process.ExitCode}: {error}");
                return;
            }
        }

        Assert.Fail("Neither pwsh nor powershell is on PATH.");
    }
}
