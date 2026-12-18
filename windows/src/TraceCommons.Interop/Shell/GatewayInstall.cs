using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;

namespace TraceCommons.Interop.Shell;

/// <summary>Where the Chat app's install of the Gateway stands.</summary>
public enum GatewayInstallState
{
    Idle,
    Downloading,
    Installing,
    Done,
    Failed,
}

/// <summary>
/// How a run of <see cref="GatewayInstall.RunAsync"/> ended: its state
/// (<see cref="GatewayInstallState.Done"/> or
/// <see cref="GatewayInstallState.Failed"/>) and, for a failure, one of the
/// <see cref="GatewayInstall"/> failure labels. Label only: never a URL, a
/// package name or exception text.
/// </summary>
public readonly record struct GatewayInstallOutcome(GatewayInstallState State, string? FailureLabel);

/// <summary>
/// A package found by name for this user: its name, Publisher and full name
/// (the one identity that tells two installs of one name apart, and what a
/// removal takes).
/// </summary>
public sealed record GatewayPackageIdentity(string Name, string Publisher, string FullName);

/// <summary>
/// The Windows package calls the install makes, behind one seam so the run's
/// decisions are tested against a fake. The App's implementation calls
/// <c>PackageManager</c> and <c>AppListEntry</c>.
/// </summary>
public interface IPackageInstaller
{
    /// <summary>
    /// Adds the package the App Installer file at <paramref name="feed"/>
    /// names, reporting progress as a fraction 0 to 1. Throws on failure;
    /// throws <see cref="OperationCanceledException"/> when cancelled.
    /// </summary>
    Task AddFromFeedAsync(Uri feed, IProgress<double> progress, CancellationToken cancellation);

    /// <summary>
    /// Every package named <paramref name="packageName"/> installed for this
    /// user, from ANY publisher, so a foreign one is seen and refused rather
    /// than filtered out before the check. Empty for none. Runs off the UI
    /// thread.
    /// </summary>
    Task<IReadOnlyList<GatewayPackageIdentity>> FindInstalledAsync(string packageName);

    /// <summary>Removes the package with full name <paramref name="fullName"/>. Throws on failure.</summary>
    Task RemoveAsync(string fullName);

    /// <summary>
    /// Opens the first app entry of the package named
    /// <paramref name="packageName"/> from <paramref name="publisher"/>.
    /// False when Windows refused or found none.
    /// </summary>
    Task<bool> LaunchAsync(string packageName, string publisher);
}

/// <summary>
/// The Chat app's install of the Gateway (spec 2026-12-17 section 4; the
/// macOS flow is <c>GatewayInstall.swift</c>). Pure decisions plus the run
/// over <see cref="IPackageInstaller"/>.
/// </summary>
public static class GatewayInstall
{
    /// <summary>
    /// The Gateway's App Installer feed, the same constant as
    /// <see cref="AppRoles.GatewayFeed"/>. Never read from the network: installing
    /// through it also registers it, so the Gateway keeps updating itself.
    /// </summary>
    public static readonly Uri GatewayFeed = AppRoles.GatewayFeed;

    /// <summary>
    /// The browser download for any failure and for builds that do not
    /// install in place. <c>gateway.near.ai/download/latest</c> serves only
    /// the macOS DMG, and opening the raw feed needs the
    /// <c>ms-appinstaller:</c> protocol, off by default.
    /// </summary>
    public static readonly Uri BrowserFallback =
        new("https://github.com/TraceCommons/trace-commons/releases/latest");

    /// <summary>The add failed or Windows refused the package.</summary>
    public const string FailureDownload = "download";

    /// <summary>The person cancelled.</summary>
    public const string FailureCancelled = "cancelled";

    /// <summary>The package installed is not ours (name or Publisher).</summary>
    public const string FailureNotOurs = "not_ours";

    /// <summary>Installed and ours, but Windows did not open it.</summary>
    public const string FailureLaunch = "launch";

    /// <summary>A package that is not ours appeared and could not be removed.</summary>
    public const string FailureRemove = "remove";

    /// <summary>
    /// The add returned but what is installed could not be read, twice:
    /// nothing is opened and nothing is removed, since only the list tells
    /// a package this install brought from one that was already there.
    /// </summary>
    public const string FailureCheck = "check";

    /// <summary>
    /// Whether Chat offers the in-place install: only the Chat app, only with
    /// no Gateway installed, and only the production Chat package (the feed
    /// serves the production Gateway). Any other build keeps the browser.
    /// </summary>
    public static bool OffersInstall(AppRole role, bool gatewayInstalled, bool isProductionChat) =>
        role == AppRole.Chat && !gatewayInstalled && isProductionChat;

    /// <summary>
    /// Whether this is the production Chat: packaged as
    /// <see cref="AppRoles.ChatPackageName"/> (null when unpackaged) and the
    /// core's channel is production, which the core signals by an empty
    /// staging label (<c>tc_channel_window_label</c>,
    /// <see cref="MonitorWords.ChannelLabel"/>).
    /// </summary>
    public static bool IsProductionChat(string? packageName, string channelLabel) =>
        packageName == AppRoles.ChatPackageName && string.IsNullOrEmpty(channelLabel);

    /// <summary>
    /// Whether the one-time offer shows: never seen (dismissed or used), and
    /// no Gateway installed.
    /// </summary>
    public static bool ShowsOneTimeOffer(bool offerSeen, bool gatewayInstalled) =>
        !offerSeen && !gatewayInstalled;

    /// <summary>
    /// Whether an installed package is our Gateway: the Gateway's package
    /// name and exactly the expected Publisher (the running Chat package's
    /// own). An empty expected Publisher (an unpackaged run) matches nothing.
    /// </summary>
    public static bool IsOurGateway(string packageName, string publisher, string expectedPublisher) =>
        !string.IsNullOrEmpty(expectedPublisher)
        && string.Equals(packageName, AppRoles.GatewayPackageName, StringComparison.Ordinal)
        && string.Equals(publisher, expectedPublisher, StringComparison.Ordinal);

    /// <summary>
    /// The stage a progress fraction shows: downloading until the operation
    /// reports it is complete, then installing (registration and the check
    /// that follows). The operation's progress does not tell the two apart.
    /// </summary>
    public static GatewayInstallState StageFor(double fraction) =>
        fraction >= 1.0 ? GatewayInstallState.Installing : GatewayInstallState.Downloading;

    /// <summary>
    /// The install: add from <see cref="GatewayFeed"/>, require
    /// <see cref="IsOurGateway"/> on what is installed, then open it. Done
    /// only when all three hold; a cancel is
    /// <see cref="GatewayInstallState.Failed"/> with
    /// <see cref="FailureCancelled"/>, never Done. A package that is not ours
    /// is never opened.
    /// </summary>
    public static async Task<GatewayInstallOutcome> RunAsync(
        IPackageInstaller installer,
        string expectedPublisher,
        IProgress<double> progress,
        CancellationToken cancellation)
    {
        ArgumentNullException.ThrowIfNull(installer);
        ArgumentNullException.ThrowIfNull(progress);

        // No Publisher to match (an unpackaged run): nothing could be checked,
        // so nothing is installed.
        if (string.IsNullOrEmpty(expectedPublisher))
        {
            return Failed(FailureNotOurs);
        }

        // What is installed under the Gateway's name before the add, from
        // any publisher, by (Name, Publisher), which fixes the package
        // family: an add that updates a package already there gives it a new
        // full name (the version is part of it) in the same family, so the
        // full name cannot tell "updated" from "appeared". Only a family
        // absent here is ever removed. Unreadable means no install, rather
        // than a removal that could reach a package that was already there.
        HashSet<(string Name, string Publisher)> before;
        try
        {
            before = (await installer.FindInstalledAsync(AppRoles.GatewayPackageName).ConfigureAwait(true))
                .Select(package => (package.Name, package.Publisher))
                .ToHashSet();
        }
        catch (Exception)
        {
            return Failed(FailureDownload);
        }

        try
        {
            await installer.AddFromFeedAsync(GatewayFeed, progress, cancellation).ConfigureAwait(true);
        }
        catch (OperationCanceledException)
        {
            return Failed(FailureCancelled);
        }
        catch (Exception)
        {
            // Any failure of the add: label only, the caller logs the label.
            return Failed(FailureDownload);
        }

        // From here a cancel that came late is ignored: the add returned, so
        // what it registered is checked, never reported as cancelled.
        // The lookup is read a second time when the first throws. When both
        // throw, nothing is removed: a removal needs the full name only the
        // list gives, and the rule "absent before" can only be applied to a
        // list. A foreign package the add brought may then stay installed,
        // but it is never opened, and nothing that was there before is
        // touched.
        IReadOnlyList<GatewayPackageIdentity>? after = null;
        for (int attempt = 0; attempt < 2 && after is null; attempt++)
        {
            try
            {
                after = await installer.FindInstalledAsync(AppRoles.GatewayPackageName).ConfigureAwait(true);
            }
            catch (Exception)
            {
            }
        }

        if (after is null)
        {
            return Failed(FailureCheck);
        }

        // Anything not ours whose family this install brought is removed,
        // beside ours or not. A family that was there before (updated in
        // place or not), or one with our Publisher, is never touched.
        bool removeFailed = false;
        var appeared = after
            .Where(package => !before.Contains((package.Name, package.Publisher))
                && !string.Equals(package.Publisher, expectedPublisher, StringComparison.Ordinal))
            .ToList();
        foreach (GatewayPackageIdentity foreign in appeared)
        {
            try
            {
                await installer.RemoveAsync(foreign.FullName).ConfigureAwait(true);
            }
            catch (Exception)
            {
                removeFailed = true;
            }
        }

        if (removeFailed)
        {
            return Failed(FailureRemove);
        }

        // Only the package of the expected Publisher is ever opened.
        bool ours = after.Any(package => IsOurGateway(package.Name, package.Publisher, expectedPublisher));
        if (!ours || appeared.Count > 0)
        {
            return Failed(FailureNotOurs);
        }

        bool launched;
        try
        {
            launched = await installer.LaunchAsync(AppRoles.GatewayPackageName, expectedPublisher).ConfigureAwait(true);
        }
        catch (Exception)
        {
            launched = false;
        }

        return launched
            ? new GatewayInstallOutcome(GatewayInstallState.Done, null)
            : Failed(FailureLaunch);
    }

    private static GatewayInstallOutcome Failed(string label) => new(GatewayInstallState.Failed, label);
}
