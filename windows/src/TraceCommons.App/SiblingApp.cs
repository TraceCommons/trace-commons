using System;
using System.Collections.Generic;
using System.Linq;
using System.Runtime.InteropServices;
using System.Threading.Tasks;
using TraceCommons.Interop.Shell;
using Windows.ApplicationModel;
using Windows.ApplicationModel.Core;
using Windows.Management.Deployment;

namespace TraceCommons.App;

/// <summary>
/// The other NEAR AI app on this PC (<c>NearAISuite.isInstalled</c> and
/// <c>NearAISuite.open</c> on macOS): whether its package is installed for
/// this user, from this app's own publisher, and opening it. One helper for
/// both directions: the Gateway asks about <see cref="AppRoles.ChatPackageName"/>,
/// Chat about <see cref="AppRoles.GatewayPackageName"/>.
/// </summary>
/// <remarks>
/// An unpackaged run has no publisher to match, so it finds no sibling and
/// keeps its own windows. Failures are recorded label-only: never a package
/// name, a path or an exception message.
/// </remarks>
internal static class SiblingApp
{
    /// <summary>Whether <paramref name="packageName"/> is installed for this user, from this package's publisher.</summary>
    internal static bool IsInstalled(string packageName) => Find(packageName) is not null;

    /// <summary>
    /// Opens the first app entry of <paramref name="packageName"/>. False when
    /// it is not installed or Windows refused the launch; the caller falls
    /// back to its own window.
    /// </summary>
    internal static async Task<bool> LaunchAsync(string packageName)
    {
        Package? package = Find(packageName);
        if (package is null)
        {
            return false;
        }

        try
        {
            IReadOnlyList<AppListEntry> entries = await package.GetAppListEntriesAsync().AsTask().ConfigureAwait(true);
            if (entries.Count == 0)
            {
                CrashGuard.Log.Record("sibling-app-no-entry", new InvalidOperationException());
                return false;
            }

            bool launched = await entries[0].LaunchAsync().AsTask().ConfigureAwait(true);
            if (!launched)
            {
                CrashGuard.Log.Record("sibling-app-launch-refused", new InvalidOperationException());
            }

            return launched;
        }
        catch (Exception exception) when (exception is UnauthorizedAccessException or COMException or InvalidOperationException)
        {
            CrashGuard.Log.Record("sibling-app-launch", exception);
            return false;
        }
    }

    /// <summary>
    /// The sibling's package, or null. Looked up for the current user (an
    /// empty SID) by name and by this package's own publisher, so a package
    /// of the same name from anyone else is never opened.
    /// </summary>
    private static Package? Find(string packageName)
    {
        if (!PackageIdentity.IsPackaged())
        {
            return null;
        }

        try
        {
            string publisher = Package.Current.Id.Publisher;
            return new PackageManager().FindPackagesForUser(string.Empty, packageName, publisher).FirstOrDefault();
        }
        catch (Exception exception) when (exception is UnauthorizedAccessException or COMException or InvalidOperationException)
        {
            CrashGuard.Log.Record("sibling-app-find", exception);
            return null;
        }
    }
}
