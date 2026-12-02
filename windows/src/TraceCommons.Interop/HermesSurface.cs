using System;
using System.Collections.Generic;
using System.Text.Json;
using System.Text.Json.Serialization;

namespace TraceCommons.Interop;

public sealed class HermesPackStatus
{
    [JsonPropertyName("plugin_installed")]
    public bool PluginInstalled { get; init; }

    [JsonPropertyName("skill_installed")]
    public bool SkillInstalled { get; init; }

    [JsonPropertyName("soul_present")]
    public bool SoulPresent { get; init; }
}

public sealed class HermesDaemonStatus
{
    [JsonPropertyName("binary_found")]
    public bool BinaryFound { get; init; }

    [JsonPropertyName("hermes_home")]
    public string? HermesHome { get; init; }

    [JsonPropertyName("hermes_home_exists")]
    public bool HermesHomeExists { get; init; }

    [JsonPropertyName("config_path")]
    public string? ConfigPath { get; init; }

    [JsonPropertyName("config_exists")]
    public bool ConfigExists { get; init; }

    [JsonPropertyName("wired")]
    public bool Wired { get; init; }

    [JsonPropertyName("profiles")]
    public IReadOnlyList<string> Profiles { get; init; } = Array.Empty<string>();

    [JsonPropertyName("pack")]
    public HermesPackStatus Pack { get; init; } = new();
}

public sealed class HermesPluginInstallReport
{
    [JsonPropertyName("target_dir")]
    public string TargetDir { get; init; } = string.Empty;

    [JsonPropertyName("plugin_path")]
    public string PluginPath { get; init; } = string.Empty;

    [JsonPropertyName("skill_path")]
    public string SkillPath { get; init; } = string.Empty;

    [JsonPropertyName("soul_path")]
    public string? SoulPath { get; init; }

    [JsonPropertyName("soul_written")]
    public bool SoulWritten { get; init; }

    [JsonPropertyName("soul_skipped_existing")]
    public bool SoulSkippedExisting { get; init; }
}

/// <summary>
/// Serialization and parsing helpers for <c>hermes_status</c> and
/// <c>hermes_install_plugin</c> daemon RPCs on Windows.
/// </summary>
public static class HermesSurface
{
    public static string SerializeStatus(string? profile = null)
    {
        var payload = new Dictionary<string, object?>();
        if (!string.IsNullOrEmpty(profile))
        {
            payload["profile"] = profile;
        }
        return JsonSerializer.Serialize(payload);
    }

    public static string SerializeInstallPlugin(
        string? profile = null,
        bool withSoul = false,
        bool forceSoul = false)
    {
        var payload = new Dictionary<string, object?>
        {
            ["with_soul"] = withSoul,
            ["force_soul"] = forceSoul,
        };
        if (!string.IsNullOrEmpty(profile))
        {
            payload["profile"] = profile;
        }
        return JsonSerializer.Serialize(payload);
    }

    public static HermesDaemonStatus? ParseStatus(string json)
    {
        try
        {
            return JsonSerializer.Deserialize<HermesDaemonStatus>(json);
        }
        catch (JsonException)
        {
            return null;
        }
    }

    public static HermesPluginInstallReport? ParseInstallReport(string json)
    {
        try
        {
            return JsonSerializer.Deserialize<HermesPluginInstallReport>(json);
        }
        catch (JsonException)
        {
            return null;
        }
    }
}
