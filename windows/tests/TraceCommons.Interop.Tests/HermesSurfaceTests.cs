using System.Text.Json;
using TraceCommons.Interop;
using Xunit;

namespace TraceCommons.Interop.Tests;

public sealed class HermesSurfaceTests
{
    [Fact]
    public void SerializeStatusAndInstallPluginRoundTripParams()
    {
        var statusJson = HermesSurface.SerializeStatus("coder");
        using (var doc = JsonDocument.Parse(statusJson))
        {
            Assert.Equal("coder", doc.RootElement.GetProperty("profile").GetString());
        }

        var installJson = HermesSurface.SerializeInstallPlugin("coder", withSoul: true, forceSoul: false);
        using (var doc = JsonDocument.Parse(installJson))
        {
            Assert.Equal("coder", doc.RootElement.GetProperty("profile").GetString());
            Assert.True(doc.RootElement.GetProperty("with_soul").GetBoolean());
            Assert.False(doc.RootElement.GetProperty("force_soul").GetBoolean());
        }

        var planJson = HarnessSurface.SerializePlan("hermes", HarnessSurface.ConnectAction, "coder");
        using (var doc = JsonDocument.Parse(planJson))
        {
            Assert.Equal("hermes", doc.RootElement.GetProperty("id").GetString());
            Assert.Equal("connect", doc.RootElement.GetProperty("action").GetString());
            Assert.Equal("coder", doc.RootElement.GetProperty("profile").GetString());
        }
    }

    [Fact]
    public void ParseStatusAndInstallReportDecodeDaemonPayloads()
    {
        const string statusJson = """
            {
              "binary_found": true,
              "hermes_home": "C:\\Users\\alice\\AppData\\Local\\hermes",
              "hermes_home_exists": true,
              "config_path": "C:\\Users\\alice\\AppData\\Local\\hermes\\config.yaml",
              "config_exists": true,
              "wired": true,
              "profiles": ["coder"],
              "pack": {
                "plugin_installed": true,
                "skill_installed": true,
                "soul_present": false
              }
            }
            """;

        var status = HermesSurface.ParseStatus(statusJson);
        Assert.NotNull(status);
        Assert.True(status!.BinaryFound);
        Assert.True(status.Wired);
        Assert.Equal(new[] { "coder" }, status.Profiles);
        Assert.True(status.Pack.PluginInstalled);
        Assert.True(status.Pack.SkillInstalled);
        Assert.False(status.Pack.SoulPresent);

        const string reportJson = """
            {
              "target_dir": "C:\\Users\\alice\\AppData\\Local\\hermes",
              "plugin_path": "C:\\Users\\alice\\AppData\\Local\\hermes\\plugins\\near-ai",
              "skill_path": "C:\\Users\\alice\\AppData\\Local\\hermes\\skills\\near-ai\\SKILL.md",
              "soul_path": "C:\\Users\\alice\\AppData\\Local\\hermes\\SOUL.md",
              "soul_written": true,
              "soul_skipped_existing": false
            }
            """;

        var report = HermesSurface.ParseInstallReport(reportJson);
        Assert.NotNull(report);
        Assert.True(report!.SoulWritten);
        Assert.False(report.SoulSkippedExisting);
    }
}
