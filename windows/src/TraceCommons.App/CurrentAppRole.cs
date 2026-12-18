using System;
using TraceCommons.Interop.Shell;

namespace TraceCommons.App;

/// <summary>
/// This process's role, Gateway or Chat, read once: the package name when
/// packaged, otherwise <see cref="AppRoles.RoleEnvironmentVariable"/> in a
/// Debug build (<see cref="AppRoles.From"/>). The one place the app decides
/// its role; everything else reads <see cref="Value"/>.
/// </summary>
internal static class CurrentAppRole
{
    private static readonly Lazy<AppRole> Resolved = new(Resolve);

    /// <summary>The role, resolved on first read.</summary>
    internal static AppRole Value => Resolved.Value;

    private static AppRole Resolve()
    {
#if DEBUG
        const bool isDebugBuild = true;
#else
        const bool isDebugBuild = false;
#endif
        return AppRoles.From(
            PackageName(),
            Environment.GetEnvironmentVariable(AppRoles.RoleEnvironmentVariable),
            isDebugBuild);
    }

    /// <summary>The package name, or null when unpackaged.</summary>
    private static string? PackageName()
    {
        if (!PackageIdentity.IsPackaged())
        {
            return null;
        }

        try
        {
            return Windows.ApplicationModel.Package.Current.Id.Name;
        }
        catch (InvalidOperationException)
        {
            return null;
        }
    }
}
