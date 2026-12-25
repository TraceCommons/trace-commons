using System;
using System.Threading.Tasks;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using TraceCommons.App.ViewModels;
using TraceCommons.Interop;

namespace TraceCommons.App.Controls;

/// <summary>
/// The History screen's markup and wiring.
///
/// Thin by design, like <see cref="PreviewSheet"/>: every decision lives in
/// <see cref="HistoryViewModel"/>, and the part that is contract rather than
/// product -- what a withdrawal confirmation may honestly say -- lives one
/// layer further down in <see cref="WithdrawCopy"/>, so it is tested off
/// Windows. This file wires clicks and shows one dialog.
/// </summary>
public sealed partial class HistoryView : UserControl
{
    public HistoryView(DaemonHost host)
    {
        InitializeComponent();

        ViewModel = new HistoryViewModel((method, parameters) => host.CallAsync(method, parameters), host.Account);
        Loaded += OnFirstLoaded;
    }

    public HistoryViewModel ViewModel { get; }

    /// <summary>
    /// Reads history once the view is on screen rather than in the
    /// constructor. Three IPC calls back this screen and the first one runs
    /// before the pane has been laid out otherwise, which reads as the nav
    /// click having done nothing.
    /// </summary>
    private async void OnFirstLoaded(object sender, RoutedEventArgs e)
    {
        Loaded -= OnFirstLoaded;
        await ViewModel.RefreshAsync();
    }

    private async void OnCheckForUpdates(object sender, RoutedEventArgs e)
    {
        await ViewModel.CheckForUpdatesAsync();
    }

    /// <summary>
    /// Withdrawal, from a row.
    /// </summary>
    /// <remarks>
    /// The confirmation is shown BEFORE the call and is keyed on the record's
    /// local status, because that is all this machine has: the server computes
    /// <c>distribution_reach</c> during the withdrawal, from live export
    /// membership. <see cref="WithdrawCopy.Confirmation"/> decides what may
    /// honestly be said for each stage, and this file does not second-guess
    /// it. Afterwards the row reports the tier the server actually applied.
    ///
    /// Nothing is logged from this handler. The submission id is an account
    /// identifier and the outcome is a fact about someone's own contribution;
    /// neither belongs in a log line.
    /// </remarks>
    private async void OnWithdraw(object sender, RoutedEventArgs e)
    {
        if (RecordOf(sender) is not HistoryRecordViewModel record)
        {
            return;
        }

        if (!await WithdrawDialog.ConfirmAsync(XamlRoot, record.Stage))
        {
            return;
        }

        await ViewModel.WithdrawAsync(record);
    }

    /// <summary>
    /// A folder row: shows that project's contributions.
    /// </summary>
    /// <remarks>
    /// Opened by the folder's KEY, not its label: two projects can share a
    /// label, and a record written before ids reached history is keyed on its
    /// label under a prefix that a real id cannot collide with. Same Tag-first
    /// pattern as every other click on this screen.
    /// </remarks>
    private void OnOpenHistoryFolder(object sender, RoutedEventArgs e)
    {
        if (sender is FrameworkElement { Tag: HistoryFolderViewModel folder })
        {
            ViewModel.OpenFolder(folder.Key);
        }
    }

    /// <summary>
    /// A record was opened: the shell shows its detail in the inspector
    /// (W21; the Mac's History row opens <c>HistoryDetailInspector</c>).
    /// </summary>
    public event Action<HistoryRecordViewModel>? RecordOpened;

    /// <summary>A press on a row, but never one that began on a button inside it.</summary>
    private void OnRecordTapped(object sender, Microsoft.UI.Xaml.Input.TappedRoutedEventArgs e)
    {
        if (e.OriginalSource is DependencyObject source && InsideButton(source, sender as DependencyObject))
        {
            return;
        }

        if (RecordOf(sender) is HistoryRecordViewModel record)
        {
            e.Handled = true;
            RecordOpened?.Invoke(record);
        }
    }

    /// <summary>Enter or Space on a focused row opens it, as a press does.</summary>
    private void OnRecordKeyDown(object sender, Microsoft.UI.Xaml.Input.KeyRoutedEventArgs e)
    {
        if (e.Key is not (Windows.System.VirtualKey.Enter or Windows.System.VirtualKey.Space)
            || !ReferenceEquals(e.OriginalSource, sender))
        {
            return;
        }

        if (RecordOf(sender) is HistoryRecordViewModel record)
        {
            e.Handled = true;
            RecordOpened?.Invoke(record);
        }
    }

    private static bool InsideButton(DependencyObject source, DependencyObject? row)
    {
        for (DependencyObject? node = source; node is not null && !ReferenceEquals(node, row);
             node = Microsoft.UI.Xaml.Media.VisualTreeHelper.GetParent(node))
        {
            if (node is Microsoft.UI.Xaml.Controls.Primitives.ButtonBase)
            {
                return true;
            }
        }

        return false;
    }

    /// <summary>Back to the folder list.</summary>
    private void OnCloseHistoryFolder(object sender, RoutedEventArgs e) =>
        ViewModel.CloseFolder();

    /// <summary>
    /// Which record a click came from.
    /// </summary>
    /// <remarks>
    /// Tag first, DataContext second, matching the queue's own resolution.
    /// The pair is deliberate rather than defensive habit: the record a click
    /// refers to is the one thing on this card that must never be ambiguous,
    /// because acting on the wrong row here means deleting a contribution the
    /// contributor meant to keep.
    /// </remarks>
    private static HistoryRecordViewModel? RecordOf(object sender) =>
        sender is FrameworkElement element
            ? element.Tag as HistoryRecordViewModel ?? element.DataContext as HistoryRecordViewModel
            : null;
}
