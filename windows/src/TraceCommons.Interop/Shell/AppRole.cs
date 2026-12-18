using System;

namespace TraceCommons.Interop.Shell;

/// <summary>Which of the two Windows packages this process is.</summary>
public enum AppRole
{
    Gateway,
    Chat,
}

/// <summary>
/// Reads the role from the package name. Pure: the caller supplies the
/// package name (null when unpackaged) and the environment override.
/// </summary>
public static class AppRoles
{
    public const string ChatPackageName = "Iqlusion.NearAIChat";

    public const string GatewayPackageName = "Iqlusion.TraceCommons";

    /// <summary>The Gateway's App Installer feed.</summary>
    public static readonly Uri GatewayFeed =
        new("https://storage.googleapis.com/tracecommons-flatpak/windows/NearAIGateway.appinstaller");

    /// <summary>The Chat app's App Installer feed.</summary>
    public static readonly Uri ChatFeed =
        new("https://storage.googleapis.com/tracecommons-flatpak/windows/NearAIChat.appinstaller");

    /// <summary>The environment variable a debug, unpackaged run reads.</summary>
    public const string RoleEnvironmentVariable = "NEAR_AI_APP_ROLE";

    /// <summary>
    /// Chat when the package name is <see cref="ChatPackageName"/>, or when
    /// unpackaged, a debug build, and the override is "chat". Everything else
    /// is the Gateway.
    /// </summary>
    public static AppRole From(string? packageName, string? envOverride, bool isDebugBuild)
    {
        if (packageName is null)
        {
            return isDebugBuild && envOverride == "chat" ? AppRole.Chat : AppRole.Gateway;
        }

        return packageName == ChatPackageName ? AppRole.Chat : AppRole.Gateway;
    }

    /// <summary>The App Installer feed a role updates from: its own, never the other's.</summary>
    public static Uri FeedUriFor(AppRole role) => role == AppRole.Chat ? ChatFeed : GatewayFeed;

    /// <summary>The package name of a role.</summary>
    public static string PackageNameFor(AppRole role) =>
        role == AppRole.Chat ? ChatPackageName : GatewayPackageName;
}
