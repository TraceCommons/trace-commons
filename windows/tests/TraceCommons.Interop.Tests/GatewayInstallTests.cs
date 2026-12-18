using System;
using System.Collections.Generic;
using System.Threading;
using System.Threading.Tasks;
using TraceCommons.Interop.Shell;
using Xunit;

namespace TraceCommons.Interop.Tests;

public class GatewayInstallTests
{
    private const string Ours = "CN=Ours";

    [Theory]
    [InlineData(AppRole.Chat, false, true, true)]
    [InlineData(AppRole.Chat, true, true, false)]
    [InlineData(AppRole.Chat, false, false, false)]
    [InlineData(AppRole.Gateway, false, true, false)]
    public void OffersInstall_cases(AppRole role, bool installed, bool production, bool expected)
    {
        Assert.Equal(expected, GatewayInstall.OffersInstall(role, installed, production));
    }

    [Theory]
    [InlineData("Iqlusion.NearAIChat", "", true)]
    [InlineData("Iqlusion.NearAIChat", "Staging", false)]
    [InlineData(null, "", false)]
    [InlineData("Iqlusion.TraceCommons", "", false)]
    public void IsProductionChat_cases(string? package, string channelLabel, bool expected)
    {
        Assert.Equal(expected, GatewayInstall.IsProductionChat(package, channelLabel));
    }

    [Theory]
    [InlineData(false, false, true)]
    [InlineData(true, false, false)]
    [InlineData(false, true, false)]
    public void ShowsOneTimeOffer_cases(bool seen, bool installed, bool expected)
    {
        Assert.Equal(expected, GatewayInstall.ShowsOneTimeOffer(seen, installed));
    }

    [Theory]
    [InlineData("Iqlusion.TraceCommons", Ours, Ours, true)]
    [InlineData("Iqlusion.NearAIChat", Ours, Ours, false)]
    [InlineData("Iqlusion.TraceCommons", "CN=Someone Else", Ours, false)]
    [InlineData("Iqlusion.TraceCommons", "", "", false)]
    [InlineData("iqlusion.tracecommons", Ours, Ours, false)]
    public void IsOurGateway_cases(string name, string publisher, string expected, bool ours)
    {
        Assert.Equal(ours, GatewayInstall.IsOurGateway(name, publisher, expected));
    }

    [Fact]
    public async Task Installs_only_from_the_constant_feed_and_opens_ours()
    {
        var fake = new FakeInstaller { InstallsPublisher = Ours };
        GatewayInstallOutcome outcome = await GatewayInstall.RunAsync(fake, Ours, new Progress<double>(), CancellationToken.None);

        Assert.Equal(new GatewayInstallOutcome(GatewayInstallState.Done, null), outcome);
        Assert.Equal(GatewayInstall.GatewayFeed, fake.Feed);
        Assert.Equal(new[] { (AppRoles.GatewayPackageName, Ours) }, fake.Launches);
    }

    [Fact]
    public async Task A_foreign_publisher_is_not_ours_and_nothing_opens()
    {
        var fake = new FakeInstaller { InstallsPublisher = "CN=Someone Else" };
        GatewayInstallOutcome outcome = await GatewayInstall.RunAsync(fake, Ours, new Progress<double>(), CancellationToken.None);

        Assert.Equal(new GatewayInstallOutcome(GatewayInstallState.Failed, GatewayInstall.FailureNotOurs), outcome);
        Assert.Empty(fake.Launches);
    }

    [Fact]
    public async Task A_foreign_package_that_appears_is_removed_and_one_already_there_is_left()
    {
        var already = new GatewayPackageIdentity(AppRoles.GatewayPackageName, "CN=Earlier", "earlier_full");
        var fake = new FakeInstaller { InstallsPublisher = "CN=Someone Else" };
        fake.Seed(already);
        GatewayInstallOutcome outcome = await GatewayInstall.RunAsync(fake, Ours, new Progress<double>(), CancellationToken.None);

        Assert.Equal(new GatewayInstallOutcome(GatewayInstallState.Failed, GatewayInstall.FailureNotOurs), outcome);
        Assert.Equal(new[] { "added_full" }, fake.Removed);
        Assert.Equal(new[] { already }, await fake.FindInstalledAsync(AppRoles.GatewayPackageName));
        Assert.Empty(fake.Launches);
    }

    [Fact]
    public async Task A_package_already_there_that_the_add_updates_is_never_removed()
    {
        // The add updates a Gateway that was already installed under a
        // foreign Publisher: same name and Publisher, new full name (the
        // version is in it). It was there before, so it is not removed.
        var already = new GatewayPackageIdentity(AppRoles.GatewayPackageName, "CN=Someone Else", "earlier_full");
        var fake = new FakeInstaller { InstallsPublisher = "CN=Someone Else", ReplacesSameIdentity = true };
        fake.Seed(already);
        GatewayInstallOutcome outcome = await GatewayInstall.RunAsync(fake, Ours, new Progress<double>(), CancellationToken.None);

        Assert.Equal(new GatewayInstallOutcome(GatewayInstallState.Failed, GatewayInstall.FailureNotOurs), outcome);
        Assert.Empty(fake.Removed);
        Assert.Equal(
            new[] { new GatewayPackageIdentity(AppRoles.GatewayPackageName, "CN=Someone Else", "added_full") },
            await fake.FindInstalledAsync(AppRoles.GatewayPackageName));
        Assert.Empty(fake.Launches);
    }

    [Fact]
    public async Task An_unreadable_result_removes_nothing_and_opens_nothing()
    {
        var already = new GatewayPackageIdentity(AppRoles.GatewayPackageName, "CN=Earlier", "earlier_full");
        var fake = new FakeInstaller { InstallsPublisher = "CN=Someone Else", FindFailsAfterAdd = true };
        fake.Seed(already);
        GatewayInstallOutcome outcome = await GatewayInstall.RunAsync(fake, Ours, new Progress<double>(), CancellationToken.None);

        Assert.Equal(new GatewayInstallOutcome(GatewayInstallState.Failed, GatewayInstall.FailureCheck), outcome);
        Assert.Empty(fake.Removed);
        Assert.Empty(fake.Launches);
    }

    [Fact]
    public async Task cancel_leaves_state_failed_not_done()
    {
        var fake = new FakeInstaller { InstallsPublisher = Ours, WaitsForCancel = true };
        using var cancel = new CancellationTokenSource();
        Task<GatewayInstallOutcome> run = GatewayInstall.RunAsync(fake, Ours, new Progress<double>(), cancel.Token);
        await fake.Started.Task;
        cancel.Cancel();
        GatewayInstallOutcome outcome = await run;

        Assert.Equal(new GatewayInstallOutcome(GatewayInstallState.Failed, GatewayInstall.FailureCancelled), outcome);
        Assert.Empty(await fake.FindInstalledAsync(AppRoles.GatewayPackageName));
        Assert.Empty(fake.Launches);
    }

    /// <summary>
    /// Installs one package named as the Gateway from
    /// <see cref="InstallsPublisher"/> when the add completes; a cancelled
    /// add installs nothing.
    /// </summary>
    private sealed class FakeInstaller : IPackageInstaller
    {
        private readonly List<GatewayPackageIdentity> _installed = new();

        public string InstallsPublisher { get; init; } = string.Empty;

        public bool WaitsForCancel { get; init; }

        /// <summary>The add replaces a package of the same name and Publisher, as an update does.</summary>
        public bool ReplacesSameIdentity { get; init; }

        /// <summary>Every lookup after the add throws.</summary>
        public bool FindFailsAfterAdd { get; init; }

        private bool _added;

        public TaskCompletionSource Started { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);

        public Uri? Feed { get; private set; }

        public List<string> Removed { get; } = new();

        public void Seed(GatewayPackageIdentity package) => _installed.Add(package);

        public List<(string Name, string Publisher)> Launches { get; } = new();

        public async Task AddFromFeedAsync(Uri feed, IProgress<double> progress, CancellationToken cancellation)
        {
            Feed = feed;
            Started.TrySetResult();
            if (WaitsForCancel)
            {
                await Task.Delay(Timeout.Infinite, cancellation);
            }

            if (ReplacesSameIdentity)
            {
                _installed.RemoveAll(p => p.Name == AppRoles.GatewayPackageName && p.Publisher == InstallsPublisher);
            }

            _installed.Add(new GatewayPackageIdentity(AppRoles.GatewayPackageName, InstallsPublisher, "added_full"));
            _added = true;
        }

        public Task<IReadOnlyList<GatewayPackageIdentity>> FindInstalledAsync(string packageName)
        {
            if (FindFailsAfterAdd && _added)
            {
                throw new InvalidOperationException();
            }

            return Task.FromResult<IReadOnlyList<GatewayPackageIdentity>>(_installed.FindAll(p => p.Name == packageName));
        }

        public Task RemoveAsync(string fullName)
        {
            Removed.Add(fullName);
            _installed.RemoveAll(p => p.FullName == fullName);
            return Task.CompletedTask;
        }

        public Task<bool> LaunchAsync(string packageName, string publisher)
        {
            Launches.Add((packageName, publisher));
            return Task.FromResult(true);
        }
    }
}
