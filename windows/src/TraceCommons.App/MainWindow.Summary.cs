using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using TraceCommons.App.Controls;
using TraceCommons.Interop.Shell;

namespace TraceCommons.App;

/// <summary>
/// The inspector with nothing open: the Summary (<c>SummaryInspector</c>),
/// as the Mac's <c>TracesInspectorHost</c> draws it when no History row and
/// no selection is shown (<see cref="InspectorShown"/>). Before it the
/// inspector opened on Traces with nothing selected was an empty pane.
/// </summary>
/// <remarks>
/// The inspector's markup is the W2 shell's; its layers (the open folder's
/// traces, the Summary, an opened History row) are stacked here from code,
/// so the shell's XAML is untouched.
/// </remarks>
public sealed partial class MainWindow
{
    private Grid? _inspectorLayers;
    private SummaryInspectorView? _summary;

    /// <summary>The inspector's layers, made once over its existing content.</summary>
    private Grid InspectorLayers()
    {
        if (_inspectorLayers is null)
        {
            UIElement? existing = InspectorPane.Child;
            InspectorPane.Child = null;
            _inspectorLayers = new Grid();
            if (existing is not null)
            {
                _inspectorLayers.Children.Add(existing);
            }

            InspectorPane.Child = _inspectorLayers;
        }

        return _inspectorLayers;
    }

    /// <summary>The Summary, fed by the map's reads as the tree is.</summary>
    private void InitializeSummary(TracesMapView map)
    {
        _summary = new SummaryInspectorView(_host);
        InspectorLayers().Children.Add(_summary);
        map.SnapshotRead += snapshot => _summary.Feed(snapshot);
        ApplyInspectorContent();
    }

    /// <summary>Shows the Summary exactly when neither a History row nor a folder is the inspector's.</summary>
    private void ApplyInspectorContent()
    {
        if (_summary is null)
        {
            return;
        }

        bool historyRow = _historyInspectorHost?.Visibility == Visibility.Visible;
        _summary.Shown = InspectorShown.For(historyRow, ViewModel.IsInQueueFolder) == InspectorContent.Summary;
    }
}
