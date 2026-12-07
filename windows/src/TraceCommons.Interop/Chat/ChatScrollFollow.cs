namespace TraceCommons.Interop.Chat;

/// <summary>
/// Whether the transcript keeps to its newest line (<c>ChatScrollFollow</c>,
/// ChatThreadView.swift:101-121), fed from the scroll viewer's offset,
/// content height and viewport height. A reader scrolling up away from the
/// bottom stops following; scrolling back down to within
/// <see cref="NearBottom"/> resumes it. A change of content or viewport size
/// is growth, not the reader, and is skipped.
/// </summary>
public sealed class ChatScrollFollow
{
    /// <summary>How close to the bottom counts as at it, in points (:113).</summary>
    public const double NearBottom = 32;

    private double? _previousOffset;
    private double? _previousExtent;
    private double? _previousViewport;

    public bool Following { get; private set; } = true;

    /// <summary>One reading of the viewer. The Mac's frame top is minus the offset; its bottom is the extent less the offset.</summary>
    public void Observe(double offset, double extent, double viewport)
    {
        double? previousOffset = _previousOffset;
        double? previousExtent = _previousExtent;
        double? previousViewport = _previousViewport;
        _previousOffset = offset;
        _previousExtent = extent;
        _previousViewport = viewport;
        if (previousOffset is not { } before || previousExtent != extent || previousViewport != viewport)
        {
            return;
        }

        double topChange = -(offset - before);
        bool nearBottom = extent - offset - viewport <= NearBottom;
        if (topChange > 0 && !nearBottom)
        {
            Following = false;
        }
        else if (topChange < 0 && nearBottom)
        {
            Following = true;
        }
    }

    /// <summary>Jump to latest, or a new thread: follow again from a fresh reading.</summary>
    public void Reset()
    {
        Following = true;
        _previousOffset = null;
        _previousExtent = null;
        _previousViewport = null;
    }
}
