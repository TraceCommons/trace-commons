using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;
using TraceCommons.Interop.Shell;
using Windows.ApplicationModel;
using Windows.ApplicationModel.Core;
using Windows.Foundation;
using Windows.Management.Deployment;

namespace TraceCommons.App;

/// <summary>
/// The Chat app's install of the Gateway through <c>PackageManager</c> (spec
/// 2026-12-17 section 4). The decisions are <see cref="GatewayInstall"/>'s;
/// this is the Windows side of its <see cref="IPackageInstaller"/> seam.
/// Per-user MSIX: no administrator prompt. Windows itself refuses a package
/// whose signature does not chain to a trusted certificate or whose identity
/// does not match the feed; <see cref="GatewayInstall.RunAsync"/> then
/// requires the name and this package's own Publisher on what was installed.
/// </summary>
internal sealed class GatewayInstaller : IPackageInstaller
{
    /// <summary>
    /// Installs from <see cref="GatewayInstall.GatewayFeed"/>, checks the
    /// package, opens it. Failures are recorded label-only
    /// (<c>gateway-install-download</c>, <c>-not_ours</c>, <c>-remove</c>,
    /// <c>-check</c>, <c>-launch</c>; a cancel is not recorded): never a URL, a package name or exception text. The
    /// Gateway's installed-answer in <see cref="SiblingApp"/> is forgotten
    /// whatever the outcome, so the menu item follows what is installed now.
    /// </summary>
    internal async Task<GatewayInstallOutcome> InstallAsync(IProgress<double> progress, CancellationToken cancellation)
    {
        GatewayInstallOutcome outcome = await GatewayInstall
            .RunAsync(this, OwnPublisher(), progress, cancellation)
            .ConfigureAwait(true);
        SiblingApp.Forget(AppRoles.GatewayPackageName);
        // A cancel is the person's choice, not a fault: not recorded.
        if (outcome.FailureLabel is { } label && label != GatewayInstall.FailureCancelled)
        {
            RecordFailure(label);
        }

        return outcome;
    }

    /// <summary>
    /// Records a failure label. The crash log keeps one entry per exception
    /// type and top stack frame a run, not per label, so each label is thrown
    /// from its own method: one label never hides another.
    /// </summary>
    private static void RecordFailure(string label)
    {
        try
        {
            switch (label)
            {
                case GatewayInstall.FailureDownload:
                    ThrowDownload();
                    break;
                case GatewayInstall.FailureRemove:
                    ThrowRemove();
                    break;
                case GatewayInstall.FailureNotOurs:
                    ThrowNotOurs();
                    break;
                case GatewayInstall.FailureCheck:
                    ThrowCheck();
                    break;
                default:
                    ThrowLaunch();
                    break;
            }
        }
        catch (InvalidOperationException exception)
        {
            CrashGuard.Log.Record("gateway-install-" + label, exception);
        }
    }

    private static void ThrowDownload() => throw new InvalidOperationException();

    private static void ThrowRemove() => throw new InvalidOperationException();

    private static void ThrowNotOurs() => throw new InvalidOperationException();

    private static void ThrowCheck() => throw new InvalidOperationException();

    private static void ThrowLaunch() => throw new InvalidOperationException();

    public async Task AddFromFeedAsync(Uri feed, IProgress<double> progress, CancellationToken cancellation)
    {
        var manager = new PackageManager();
        IAsyncOperationWithProgress<DeploymentResult, DeploymentProgress> operation =
            manager.AddPackageByAppInstallerFileAsync(
                feed,
                AddPackageByAppInstallerOptions.None,
                manager.GetDefaultPackageVolume());
        var fraction = new Progress<DeploymentProgress>(p => progress.Report(Math.Clamp(p.percentage / 100.0, 0.0, 1.0)));

        // Cancel cancels the operation itself.
        DeploymentResult result = await operation.AsTask(cancellation, fraction).ConfigureAwait(true);
        if (result.ExtendedErrorCode is not null)
        {
            // A refused package is a failure, whether or not it threw.
            throw new InvalidOperationException();
        }
    }

    public Task<IReadOnlyList<GatewayPackageIdentity>> FindInstalledAsync(string packageName) =>
        // Every publisher, on purpose: a package of this name from anyone
        // else must be seen, and refused, not filtered out before the check.
        // PackageManager has no by-name query across publishers (the
        // two-string overload takes a family name, which carries the
        // publisher), so this lists the user's packages, off the UI thread.
        Task.Run<IReadOnlyList<GatewayPackageIdentity>>(() => new PackageManager()
            .FindPackagesForUser(string.Empty)
            .Where(package => string.Equals(package.Id.Name, packageName, StringComparison.Ordinal))
            .Select(package => new GatewayPackageIdentity(package.Id.Name, package.Id.Publisher, package.Id.FullName))
            .ToList());

    public async Task RemoveAsync(string fullName)
    {
        DeploymentResult result = await new PackageManager().RemovePackageAsync(fullName).AsTask().ConfigureAwait(true);
        if (result.ExtendedErrorCode is not null)
        {
            throw new InvalidOperationException();
        }
    }

    public async Task<bool> LaunchAsync(string packageName, string publisher)
    {
        Package? package = new PackageManager().FindPackagesForUser(string.Empty, packageName, publisher).FirstOrDefault();
        if (package is null)
        {
            return false;
        }

        IReadOnlyList<AppListEntry> entries = await package.GetAppListEntriesAsync().AsTask().ConfigureAwait(true);
        return entries.Count > 0 && await entries[0].LaunchAsync().AsTask().ConfigureAwait(true);
    }

    /// <summary>The running Chat package's Publisher; empty when unpackaged, which matches nothing.</summary>
    private static string OwnPublisher()
    {
        if (!PackageIdentity.IsPackaged())
        {
            return string.Empty;
        }

        try
        {
            return Package.Current.Id.Publisher;
        }
        catch (InvalidOperationException)
        {
            return string.Empty;
        }
    }
}
