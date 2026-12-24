using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Threading.Tasks;
using Microsoft.Win32.SafeHandles;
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
    /// <summary>How long an answer of <see cref="IsInstalled"/> is kept.</summary>
    private static readonly TimeSpan InstalledFor = TimeSpan.FromSeconds(30);

    private static readonly Dictionary<string, (bool Installed, long At)> Installed = new(StringComparer.Ordinal);

    /// <summary>
    /// Whether <paramref name="packageName"/> is installed for this user,
    /// from this package's publisher. Kept for <see cref="InstalledFor"/>, so
    /// the package query does not run on the UI thread at every Chat entry
    /// point. UI thread only.
    /// </summary>
    internal static bool IsInstalled(string packageName)
    {
        long now = Environment.TickCount64;
        if (Installed.TryGetValue(packageName, out var kept) && now - kept.At < (long)InstalledFor.TotalMilliseconds)
        {
            return kept.Installed;
        }

        bool installed = Find(packageName) is not null;
        Installed[packageName] = (installed, now);
        return installed;
    }

    /// <summary>
    /// Drops the kept answer for <paramref name="packageName"/>, so the next
    /// <see cref="IsInstalled"/> asks Windows again: after Chat installs the
    /// Gateway, its "Add the Gateway" item goes at once. UI thread only.
    /// </summary>
    internal static void Forget(string packageName) => Installed.Remove(packageName);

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

        IReadOnlyList<AppListEntry> entries;
        try
        {
            entries = await package.GetAppListEntriesAsync().AsTask().ConfigureAwait(true);
            if (entries.Count == 0)
            {
                // Thrown for its stack frame, so the log keeps it apart from the other labels.
                throw new InvalidOperationException();
            }
        }
        catch (Exception exception)
        {
            // Any failure here means the caller opens its own window.
            CrashGuard.Log.Record("sibling-app-no-entry", exception);
            return false;
        }

        try
        {
            if (!await entries[0].LaunchAsync().AsTask().ConfigureAwait(true))
            {
                throw new InvalidOperationException();
            }

            return true;
        }
        catch (Exception exception)
        {
            CrashGuard.Log.Record("sibling-app-launch", exception);
            return false;
        }
    }

    // The pipe ACL alone only proves the user. Require the expected signed
    // package from this publisher, its actual entry exe in the install folder
    // (not a child that inherited package identity), and this desktop session.
    internal static bool IsEntry(int pid, string name)
    {
        using Process peer = Process.GetProcessById(pid);
        using Process self = Process.GetCurrentProcess();
        if (peer.SessionId != self.SessionId || Find(name) is not Package expected)
        {
            return false;
        }

        var fullName = new char[256];
        int length = fullName.Length;
        return GetPackageFullName(peer.SafeHandle, ref length, fullName) == 0
            && new string(fullName, 0, length - 1) == expected.Id.FullName
            && string.Equals(peer.MainModule?.FileName, Path.Combine(expected.InstalledLocation.Path, "TraceCommons.exe"),
                StringComparison.OrdinalIgnoreCase);
    }

    [DllImport("kernel32.dll", ExactSpelling = true, CharSet = CharSet.Unicode)]
    private static extern int GetPackageFullName(SafeProcessHandle process, ref int length, [Out] char[] name);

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
        catch (Exception exception)
        {
            // Any failure reads as not installed: the caller keeps its own window.
            CrashGuard.Log.Record("sibling-app-find", exception);
            return null;
        }
    }
}
