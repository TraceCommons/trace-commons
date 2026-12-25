using System;
using System.Diagnostics;
using System.Runtime.InteropServices;
using Microsoft.Win32;
using TraceCommons.Interop;
using TraceCommons.Interop.Shell;

namespace TraceCommons.App;

/// <summary>
/// The notification-area presence: the mark in the tray, a tooltip that says
/// what is owed, the shared steady-state menu, and the digest balloon.
/// </summary>
/// <remarks>
/// <para>
/// <b>Why Win32 and not a package.</b> Everything below is
/// <c>Shell_NotifyIcon</c> and friends through P/Invoke against DLLs that are
/// part of Windows. No NuGet package is added for this, and none is needed:
/// the tray API is older than .NET and has not moved.
/// </para>
/// <para>
/// <b>What this may do, and what it may never do.</b> Nothing reachable from
/// the tray or from a notification approves or sends anything. The menu opens
/// the window or Settings, pauses/resumes watching, and asks to quit; the
/// balloon, when clicked, opens the window. That is the same rule the Linux tray
/// (<c>gtk/src/tray.rs</c>) and the Linux notifier (<c>gtk/src/notify.rs</c>)
/// hold: a surface reachable when the contributor is not looking at the
/// window gets the smallest possible vocabulary, because a misfire there
/// ships real transcripts and is unrecoverable.
/// </para>
/// <para>
/// <b>The interruption budget.</b> <see cref="ShowDigest"/> and
/// <see cref="ShowNotice"/> are the only paths in this app that can
/// interrupt. The digest is gated by <see cref="DigestCadence"/> on top of
/// the daemon's own spacing (see that class for why there are two gates); a
/// re-engagement notice is the daemon's alone, under its per-kind switches
/// and caps (daemon/reengage.rs), as on the Mac.
/// </para>
/// <para>
/// <b>Its own window, not the app's.</b> A tray icon needs an HWND to send
/// its callback message to. This creates a private, never-shown popup window
/// rather than subclassing the WinUI window: WinUI owns its message handling,
/// and inserting a subclass into it to catch one custom message is a
/// borrowed-authority bug waiting to happen. A plain popup rather than a
/// message-only (HWND_MESSAGE) window because <c>TrackPopupMenu</c> needs a
/// window that can be brought to the foreground, and a message-only window
/// cannot be.
/// </para>
/// </remarks>
public sealed class TrayIcon : IDisposable
{
    /// <summary>Raised when the contributor asks for the window.</summary>
    public event Action? OpenRequested;

    /// <summary>
    /// A click on the balloon itself. The window decides what that means:
    /// a re-engagement notice's default action, otherwise raising the window.
    /// </summary>
    public event Action? BalloonClicked;

    /// <summary>
    /// A click on the icon itself: the flyout opens (W13; the Mac's menu-bar
    /// item opens its panel). Without a listener, the click opens the window
    /// as it always did.
    /// </summary>
    public event Action<(int X, int Y)>? FlyoutRequested;

    /// <summary>The menu's header line, the tray's own sentence of what is owed.</summary>
    public string HeaderLine => _model.MenuHeader;

    /// <summary>The menu's week line.</summary>
    public string WeekLine => _menu.WeekText;

    /// <summary>The Private AI state line, when the menu shows one.</summary>
    public string? PrivateAILine => _privateInference.Available ? _privateInference.StateText : null;

    /// <summary>The drawn mark's tooltip clause from the core, while a mark is drawn.</summary>
    public string? MarkTooltip => _markWords?.Tooltip;

    public event Action? ReviewRequested;

    public event Action? SettingsRequested;

    /// <summary>The About row (spec W24-D1 (a)).</summary>
    public event Action? AboutRequested;

    /// <summary>Raised when the contributor asks for the model-calls destination.</summary>
    public event Action? PrivateInferenceRequested;

    /// <summary>
    /// Raised when the contributor stops answering model calls from the menu.
    /// </summary>
    /// <remarks>
    /// <para>
    /// One direction only. There is no event on this class that turns model
    /// calls ON: while it is off the row raises
    /// <see cref="PrivateInferenceRequested"/> instead and the window comes up
    /// at the destination, where the sentence about what enabling it exposes
    /// is on screen beside the switch. Turning it off only ever reduces what
    /// this computer will answer, which is why that direction is safe from a
    /// menu and the other is not.
    /// </para>
    /// <para>
    /// A request, like <see cref="QuitRequested"/>, rather than a write. The
    /// only place the daemon's answer to this is rendered is the destination
    /// page, and a menu that changed what this machine answers without
    /// showing that answer would be a change nobody could see the result of.
    /// This class must not shortcut it.
    /// </para>
    /// </remarks>
    public event Action? PrivateInferenceStopRequested;

    public event Action<PauseDuration>? PauseRequested;

    public event Action? ResumeRequested;

    /// <summary>
    /// Raised when the contributor chooses Quit from the menu.
    /// </summary>
    /// <remarks>
    /// Deliberately a request rather than an exit. On Windows this app HOSTS
    /// the daemon in-process, so quitting stops the watcher, and the shared
    /// spec requires the contributor be told that before it happens. The
    /// handler raises the window and asks; this class must not shortcut it.
    /// </remarks>
    public event Action? QuitRequested;

    /// <summary>
    /// Raised after the icon was added again because the taskbar was made
    /// again (<see cref="_taskbarCreated"/>): the window feeds it the current
    /// state, which it may have skipped while the icon was absent.
    /// </summary>
    public event Action? Readded;

    private const uint CallbackMessage = WM_APP + 1;
    private const uint IconId = 1;

    private const int MenuIdReview = 1;
    private const int MenuIdOpen = 2;
    private const int MenuIdSettings = 3;
    private const int MenuIdQuit = 5;
    private const int MenuIdPauseHour = 10;
    private const int MenuIdPauseTomorrow = 11;
    private const int MenuIdPauseUntilResumed = 12;
    private const int MenuIdResume = 13;
    private const int MenuIdPrivateInference = 14;
    private const int MenuIdPrivateInferenceAction = 15;
    private const int MenuIdAbout = 16;

    private readonly WndProc _wndProc;

    /// <summary>
    /// The shell's "TaskbarCreated" message, broadcast to every top-level
    /// window when explorer.exe starts its taskbar: after it crashed or was
    /// restarted, and at sign-in when this app started before the taskbar.
    /// The notification area forgets every icon then; an app that does not
    /// add its icon again on this message has none until it restarts (test
    /// box, 2026-11-20: explorer restarted, the icon was gone for good).
    /// </summary>
    private readonly uint _taskbarCreated;

    /// <summary>The pixel size the current icon was drawn at.</summary>
    private int _drawnSize;
    private readonly string _className;
    private IntPtr _hwnd;
    private IntPtr _hIcon;
    private ushort _classAtom;
    private bool _added;
    private bool _withdrawn;
    private TrayModel _model = TrayModel.Compute(null, isPaused: false, isHealthy: true);

    /// <summary>What the icon draws: the Mac's menu-bar strip without its bars (W12).</summary>
    private Strip _strip = Strip.Loading;

    /// <summary>The core's words for the drawn mark, while one is drawn.</summary>
    private StripMarkWords? _markWords;

    /// <summary>Seconds into a credit arrival's celebration, or null at rest.</summary>
    private double? _burst;
    private TrayMenuModel _menu = TrayMenuModel.Compute(
        new DaemonStatus(),
        Array.Empty<QueueEntry>(),
        new HistoryRollup(),
        Array.Empty<ProjectSetting>());
    private PrivateInferenceTrayEntry _privateInference;
    private bool _disposed;

    /// <summary>
    /// Creates the tray icon, or reports failure by leaving
    /// <see cref="IsPresent"/> false.
    /// </summary>
    /// <remarks>
    /// Failure is never surfaced to the contributor. Same stance as the Linux
    /// tray: the window is the primary surface and it is still there, so a
    /// shell that refuses the icon costs an indicator, not the product. There
    /// is no code path anywhere that tells someone to fix their tray.
    /// <para>
    /// <paramref name="create"/> false leaves it absent from the start, as a
    /// failed creation does: the Chat app has no tray icon (macOS Chat has no
    /// menu-bar item).
    /// </para>
    /// </remarks>
    public TrayIcon(bool create = true)
    {
        // Rooted in a field: the native window class holds a raw function
        // pointer to this delegate for as long as the window lives, and
        // native code holding a pointer does not keep a managed delegate
        // alive. The same rule the subscribe callback in TcDaemon follows,
        // and the same crash if it is dropped.
        _wndProc = OnMessage;
        _taskbarCreated = RegisterWindowMessage("TaskbarCreated");

        // Unique per instance. A class name is process-global, and
        // RegisterClassEx fails on a duplicate -- which would silently cost
        // the tray icon if this were ever constructed twice.
        _className = "TraceCommonsTray_" + Guid.NewGuid().ToString("N");

        if (!create)
        {
            return;
        }

        try
        {
            _hwnd = CreateHostWindow();
            if (_hwnd == IntPtr.Zero)
            {
                return;
            }

            _added = AddIcon();
        }
        catch (DllNotFoundException)
        {
            // A build running somewhere without the shell DLLs. Nothing to
            // say about it.
            Debug.WriteLine("tracecommons tray unavailable");
        }
        catch (EntryPointNotFoundException)
        {
            Debug.WriteLine("tracecommons tray unavailable");
        }
    }

    /// <summary>Whether the icon actually made it into the notification area.</summary>
    public bool IsPresent => _added;

    /// <summary>
    /// Updates the icon, its tooltip and its menu header from daemon state.
    /// </summary>
    /// <remarks>
    /// The menu model has already reduced entries to daemon-derived project
    /// labels, counts and sizes. It has no path or trace-content field.
    /// </remarks>
    public void Update(TrayMenuModel menu, bool isHealthy, Strip strip, StripMarkWords? markWords)
    {
        ArgumentNullException.ThrowIfNull(menu);

        TrayModel model = TrayModel.Compute(menu.DecisionsOwed, menu.IsPaused, isHealthy);
        _model = model;
        _menu = menu;
        _strip = strip;
        _markWords = markWords;

        if (!_added)
        {
            return;
        }

        Redraw(withTip: true);
    }

    /// <summary>The strip alone, as when the status could not be read: the menu keeps its last model.</summary>
    public void ShowStrip(Strip strip, StripMarkWords? markWords)
    {
        _strip = strip;
        _markWords = markWords;
        if (_added)
        {
            Redraw(withTip: true);
        }
    }

    /// <summary>
    /// Draws the icon <paramref name="elapsed"/> seconds into a credit
    /// arrival, or at rest for null (<c>GlassMenuBarStrip.creditBurst</c>).
    /// The tooltip does not change: a credit arrival adds no words.
    /// </summary>
    public void ShowCreditFrame(double? elapsed)
    {
        if (_burst == elapsed)
        {
            return;
        }

        _burst = elapsed;
        if (_added)
        {
            Redraw(withTip: false);
        }
    }

    /// <summary>
    /// The tooltip: the shell's sentence, then the drawn mark's sentence
    /// from the core, whole (<c>MenuPanelStatus.markAccessibility</c>,
    /// MenuBarGlassPanel.swift:874-877). The tooltip is also what a screen
    /// reader reads for a tray icon.
    /// </summary>
    private string Tooltip =>
        Clamp(TrayStrip.MarkAccessibility(_model.Tooltip, _markWords), TrayModel.MaxTooltipLength);

    /// <summary>A system setting changed (<see cref="SystemSettingWatch"/>): the mark is drawn again in the taskbar's ink.</summary>
    public void RedrawForSettings()
    {
        if (_added)
        {
            Redraw(withTip: false);
        }
    }

    private void Redraw(bool withTip)
    {
        IntPtr previous = _hIcon;
        _hIcon = CreateMarkIcon();

        var data = NewData();
        data.uFlags = withTip ? NIF_ICON | NIF_TIP | NIF_SHOWTIP : NIF_ICON;
        data.hIcon = _hIcon;
        data.szTip = withTip ? Tooltip : string.Empty;
        Shell_NotifyIcon(NIM_MODIFY, ref data);

        // Destroyed only after the shell has been handed the replacement, so
        // there is no window in which the tray is pointing at a freed icon.
        if (previous != IntPtr.Zero)
        {
            DestroyIcon(previous);
        }
    }

    /// <summary>
    /// Takes the model-calls entry as the window computed it from one
    /// settings read.
    /// </summary>
    /// <remarks>
    /// Whether anything here may be drawn as working is decided in
    /// <see cref="PrivateInferenceTrayEntry"/>, off the daemon's reported
    /// state and never off the switch. This class does not get to decide it,
    /// and it is not a decision that can be tested on Windows only.
    /// </remarks>
    public void UpdatePrivateInference(PrivateInferenceTrayEntry entry)
    {
        _privateInference = entry;
    }

    /// <summary>
    /// Shows the digest, if the cadence allows it.
    /// </summary>
    /// <remarks>
    /// <para>
    /// A balloon rather than a toast with buttons. The spec's digest offers
    /// <c>[ Review ] [ Not now ]</c>; a tray balloon carries no buttons, so
    /// here Review is clicking the balloon and Not now is ignoring it, which
    /// is what "Not now" does anyway -- it "does nothing but dismiss". The
    /// property that matters survives exactly: there is no action on this
    /// notification that sends anything, and the default action opens a
    /// window. A richer toast needs an activation identity this unpackaged
    /// app does not have yet, and is worth revisiting with MSIX.
    /// </para>
    /// <para>
    /// The body is <see cref="DigestText"/>'s, which is the shared spec's
    /// wording transcribed, and carries counts and project labels only.
    /// </para>
    /// </remarks>
    /// <returns>Whether a notification was actually shown.</returns>
    public bool ShowDigest(string body) => ShowNotice(DigestText.Title, body);

    /// <summary>
    /// Shows a balloon with <paramref name="title"/> and
    /// <paramref name="body"/>, unchanged but for the shell's length limits.
    /// A re-engagement notice's words are the daemon's; a balloon carries no
    /// buttons, so a click is its default action and ignoring it is Not now.
    /// </summary>
    /// <returns>Whether a notification was actually shown.</returns>
    public bool ShowNotice(string title, string body)
    {
        ArgumentNullException.ThrowIfNull(title);
        ArgumentNullException.ThrowIfNull(body);

        if (!_added)
        {
            return false;
        }

        var data = NewData();
        data.uFlags = NIF_INFO;
        data.szInfo = Clamp(body, 255);
        data.szInfoTitle = Clamp(title, 63);

        // NIIF_NONE: no system icon in the balloon. NIIF_USER would show the
        // tray icon, which at balloon size is the mark stretched from 16px
        // and looks like a rendering bug.
        data.dwInfoFlags = NIIF_NONE;

        return Shell_NotifyIcon(NIM_MODIFY, ref data);
    }

    /// <summary>
    /// Takes the icon out of the notification area, or puts it back: a quit
    /// waiting for the Chat app has no icon (<see cref="QuitWait"/>).
    /// </summary>
    public void SetShown(bool shown)
    {
        if (_disposed || _hwnd == IntPtr.Zero || _withdrawn == !shown)
        {
            return;
        }

        _withdrawn = !shown;
        if (_withdrawn)
        {
            if (_added)
            {
                var data = NewData();
                Shell_NotifyIcon(NIM_DELETE, ref data);
                _added = false;
            }

            return;
        }

        IntPtr previous = _hIcon;
        _added = AddIcon();
        if (previous != IntPtr.Zero && previous != _hIcon)
        {
            DestroyIcon(previous);
        }
    }

    public void Dispose()
    {
        if (_disposed)
        {
            return;
        }

        _disposed = true;

        if (_added)
        {
            var data = NewData();
            Shell_NotifyIcon(NIM_DELETE, ref data);
            _added = false;
        }

        if (_hIcon != IntPtr.Zero)
        {
            DestroyIcon(_hIcon);
            _hIcon = IntPtr.Zero;
        }

        if (_hwnd != IntPtr.Zero)
        {
            DestroyWindow(_hwnd);
            _hwnd = IntPtr.Zero;
        }

        if (_classAtom != 0)
        {
            UnregisterClass(_className, GetModuleHandle(null));
            _classAtom = 0;
        }
    }

    private IntPtr CreateHostWindow()
    {
        IntPtr module = GetModuleHandle(null);

        var wc = new WNDCLASSEX
        {
            cbSize = Marshal.SizeOf<WNDCLASSEX>(),
            lpfnWndProc = Marshal.GetFunctionPointerForDelegate(_wndProc),
            hInstance = module,
            lpszClassName = _className,
        };

        _classAtom = RegisterClassEx(ref wc);
        if (_classAtom == 0)
        {
            return IntPtr.Zero;
        }

        // Not WS_VISIBLE: this window exists to receive a message and to be
        // something TrackPopupMenu can anchor to. It is never shown.
        return CreateWindowEx(
            0,
            _className,
            TraceCommons.Interop.Shell.MonitorWords.AppName,
            WS_POPUP,
            0, 0, 0, 0,
            IntPtr.Zero,
            IntPtr.Zero,
            module,
            IntPtr.Zero);
    }

    private bool AddIcon()
    {
        _hIcon = CreateMarkIcon();

        var data = NewData();
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        data.uCallbackMessage = CallbackMessage;
        data.hIcon = _hIcon;
        data.szTip = Tooltip;

        // NIM_ADD fails when the shell still holds the icon (a
        // TaskbarCreated that did not forget it); updating it in place is
        // then what is wanted, and it proves the icon is present.
        if (!Shell_NotifyIcon(NIM_ADD, ref data) && !Shell_NotifyIcon(NIM_MODIFY, ref data))
        {
            return false;
        }

        // Version 4 changes the callback packing (the message is in the low
        // word of lParam and the cursor position arrives in wParam) and is
        // what makes the tooltip and the balloon behave like every other
        // modern tray icon. Asked for after NIM_ADD, which is the documented
        // order.
        var version = NewData();
        version.uVersionOrTimeout = NOTIFYICON_VERSION_4;
        Shell_NotifyIcon(NIM_SETVERSION, ref version);

        return true;
    }

    private NOTIFYICONDATA NewData() => new()
    {
        cbSize = Marshal.SizeOf<NOTIFYICONDATA>(),
        hWnd = _hwnd,
        uID = IconId,
        szTip = string.Empty,
        szInfo = string.Empty,
        szInfoTitle = string.Empty,
    };

    private IntPtr OnMessage(IntPtr hwnd, uint message, IntPtr wParam, IntPtr lParam)
    {
        if (_taskbarCreated != 0 && message == _taskbarCreated && !_disposed && !_withdrawn)
        {
            // The new taskbar holds no icon of ours, whatever _added says.
            IntPtr previous = _hIcon;
            _added = AddIcon();
            if (previous != IntPtr.Zero && previous != _hIcon)
            {
                DestroyIcon(previous);
            }

            if (_added)
            {
                Readded?.Invoke();
            }

            return IntPtr.Zero;
        }

        // The display scale changed: Windows broadcasts these to every
        // top-level window, this hidden one included (it gets no
        // WM_DPICHANGED). Drawn again a moment later, once the taskbar has
        // laid itself out at the new scale: an icon handed over at once was
        // copied at the old size and stretched (test box, 2026-11-20). Only
        // when the size moved.
        if ((message == WM_DISPLAYCHANGE || message == WM_SETTINGCHANGE) && _added && !_disposed)
        {
            SetTimer(_hwnd, ScaleTimerId, ScaleSettleMilliseconds, IntPtr.Zero);
        }

        if (message == WM_TIMER && wParam == ScaleTimerId)
        {
            KillTimer(_hwnd, ScaleTimerId);
            if (_added && !_disposed && IconSize() != _drawnSize)
            {
                Redraw(withTip: false);
            }

            return IntPtr.Zero;
        }

        if (message == CallbackMessage)
        {
            // Version 4 packing: the notification is the low word of lParam.
            uint notification = (uint)(lParam.ToInt64() & 0xFFFF);

            switch (notification)
            {
                case NIN_SELECT:
                case NIN_KEYSELECT:
                    // A click on the icon opens the flyout, which only
                    // re-houses what the tray says and leads into the app.
                    // The icon's anchor, from wParam: after a keyboard select
                    // the cursor can be anywhere (checklist M3).
                    if (FlyoutRequested is { } flyout)
                    {
                        flyout(TrayAnchor.From(wParam.ToInt64(), ToolWindows.Cursor()));
                    }
                    else
                    {
                        OpenRequested?.Invoke();
                    }

                    return IntPtr.Zero;

                case NIN_BALLOONUSERCLICK:
                    // A click on the balloon: the window decides, and
                    // nothing it can decide sends a trace.
                    BalloonClicked?.Invoke();
                    return IntPtr.Zero;

                case WM_CONTEXTMENU:
                    // Cursor position is in wParam under version 4, in screen
                    // coordinates already.
                    (int x, int y) = TrayAnchor.From(wParam.ToInt64(), ToolWindows.Cursor());
                    ShowMenu(x, y);
                    return IntPtr.Zero;
            }
        }

        return DefWindowProc(hwnd, message, wParam, lParam);
    }

    /// <summary>
    /// The context menu.
    /// </summary>
    /// <remarks>
    /// <para>
    /// The header line carries the icon state so it is never communicated by
    /// colour alone. Waiting and armed rows are deliberately inert: the only
    /// forward path is Review, which opens the queue and its preview gate.
    /// </para>
    /// <para>
    /// Nothing here approves, dismisses or sends.
    /// </para>
    /// </remarks>
    private void ShowMenu(int x, int y)
    {
        IntPtr menu = CreatePopupMenu();
        if (menu == IntPtr.Zero)
        {
            return;
        }

        try
        {
            AppendMenu(menu, MF_STRING | MF_DISABLED | MF_GRAYED, IntPtr.Zero, _model.MenuHeader);

            foreach (TrayProjectLine waiting in _menu.Waiting)
            {
                AppendMenu(
                    menu,
                    MF_STRING | MF_DISABLED | MF_GRAYED,
                    IntPtr.Zero,
                    "   " + waiting.Text);
            }

            if (_menu.DecisionsOwed > 0 || _menu.Waiting.Count > 0)
            {
                AppendMenu(menu, MF_STRING, MenuIdReview, "Review waiting traces…");
            }

            if (_menu.ArmedProjects.Count > 0)
            {
                AppendMenu(menu, MF_SEPARATOR, IntPtr.Zero, null);
                AppendMenu(
                    menu,
                    MF_STRING | MF_DISABLED | MF_GRAYED,
                    IntPtr.Zero,
                    $"Armed: {_menu.ArmedProjects.Count} project(s) — contributed without asking");
                foreach (string project in _menu.ArmedProjects)
                {
                    AppendMenu(
                        menu,
                        MF_STRING | MF_DISABLED | MF_GRAYED,
                        IntPtr.Zero,
                        "   " + project);
                }
            }

            AppendMenu(menu, MF_SEPARATOR, IntPtr.Zero, null);
            AppendMenu(
                menu,
                MF_STRING | MF_DISABLED | MF_GRAYED,
                IntPtr.Zero,
                _menu.WeekText);
            AppendMenu(menu, MF_SEPARATOR, IntPtr.Zero, null);

            if (_menu.IsPaused)
            {
                AppendMenu(menu, MF_STRING, MenuIdResume, MonitorShellCopy.ResumeWatcher);
            }
            else
            {
                IntPtr pauseMenu = CreatePopupMenu();
                if (pauseMenu != IntPtr.Zero)
                {
                    // The core's pause lengths (button rule, 2026-10-08).
                    AppendMenu(pauseMenu, MF_STRING, MenuIdPauseHour, "1 hour");
                    AppendMenu(pauseMenu, MF_STRING, MenuIdPauseTomorrow, "Until morning");
                    AppendMenu(pauseMenu, MF_STRING, MenuIdPauseUntilResumed, "Until resumed");
                    AppendMenu(menu, MF_STRING | MF_POPUP, pauseMenu, MonitorShellCopy.PauseWatcher);
                }
            }

            // Model calls: the state sentence, then the destination, then the
            // switch. Every word is the payload's; the check mark is the
            // switch's own position, and the state sentence beside it is what
            // actually happened. Nothing here is drawn from ReadsAsWorking
            // except the tick on the state line, which is the one thing that
            // may claim the listener is answering.
            if (_privateInference.Available)
            {
                AppendMenu(menu, MF_SEPARATOR, IntPtr.Zero, null);
                AppendMenu(
                    menu,
                    MF_STRING | MF_DISABLED | MF_GRAYED,
                    IntPtr.Zero,
                    (_privateInference.ReadsAsWorking ? "\u2713 " : "   ")
                        + _privateInference.StateText);
                AppendMenu(menu, MF_STRING, MenuIdPrivateInference, _privateInference.Label);

                // An action row, not a checked switch. A check mark invites a
                // press to clear it, and on this surface the press that
                // enables answering is the one that must not exist here: it
                // changes what everything else on this machine may send
                // through, charged to the contributor's accounts, and the
                // sentence saying so is on the destination screen. So the row
                // says one of two things and does one of two things -- turn
                // off, or open the screen -- and which is decided in
                // PrivateInferenceTrayEntry where it can be tested.
                AppendMenu(
                    menu,
                    MF_STRING,
                    MenuIdPrivateInferenceAction,
                    _privateInference.ActionText);
                AppendMenu(menu, MF_SEPARATOR, IntPtr.Zero, null);
            }

            AppendMenu(menu, MF_STRING, MenuIdOpen, $"Open {TraceCommons.Interop.Shell.MonitorWords.AppName}");
            AppendMenu(menu, MF_STRING, MenuIdSettings, "Settings");
            // About (spec W24-D1 (a)), in the core's words.
            AppendMenu(menu, MF_STRING, MenuIdAbout, AboutLines.Title);

            AppendMenu(menu, MF_SEPARATOR, IntPtr.Zero, null);
            AppendMenu(menu, MF_STRING, MenuIdQuit, "Quit…");

            // Required before TrackPopupMenu, and the reason this class owns a
            // real popup window rather than a message-only one: without the
            // foreground window being ours, the menu does not dismiss when the
            // contributor clicks away from it and is left stranded on screen.
            SetForegroundWindow(_hwnd);

            int command = TrackPopupMenuEx(
                menu,
                TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
                x,
                y,
                _hwnd,
                IntPtr.Zero);

            switch (command)
            {
                case MenuIdReview:
                    ReviewRequested?.Invoke();
                    break;

                case MenuIdOpen:
                    OpenRequested?.Invoke();
                    break;

                case MenuIdSettings:
                    SettingsRequested?.Invoke();
                    break;

                case MenuIdAbout:
                    AboutRequested?.Invoke();
                    break;

                case MenuIdPrivateInference:
                    PrivateInferenceRequested?.Invoke();
                    break;

                case MenuIdPrivateInferenceAction:
                    // Off writes nothing: it is the same request the
                    // destination row above makes.
                    if (_privateInference.ActionWrites)
                    {
                        PrivateInferenceStopRequested?.Invoke();
                    }
                    else
                    {
                        PrivateInferenceRequested?.Invoke();
                    }

                    break;

                case MenuIdPauseHour:
                    PauseRequested?.Invoke(PauseDuration.OneHour);
                    break;

                case MenuIdPauseTomorrow:
                    PauseRequested?.Invoke(PauseDuration.TomorrowMorning);
                    break;

                case MenuIdPauseUntilResumed:
                    PauseRequested?.Invoke(PauseDuration.UntilResumed);
                    break;

                case MenuIdResume:
                    ResumeRequested?.Invoke();
                    break;

                case MenuIdQuit:
                    QuitRequested?.Invoke();
                    break;
            }
        }
        finally
        {
            DestroyMenu(menu);
        }
    }

    /// <summary>
    /// The small-icon size at the DPI of the monitor the notification area is
    /// on. Not this class's own window's DPI: that window is never shown, and
    /// a hidden window keeps the DPI it was created at, so after the display
    /// scale changed the icon stayed a 16-pixel raster stretched to 20 (test
    /// box, 2026-11-20, 100 to 125 percent).
    /// </summary>
    private int IconSize()
    {
        uint dpi = 0;
        IntPtr taskbar = FindWindow("Shell_TrayWnd", null);
        if (taskbar != IntPtr.Zero)
        {
            IntPtr monitor = MonitorFromWindow(taskbar, MONITOR_DEFAULTTOPRIMARY);
            if (monitor == IntPtr.Zero || GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, out dpi, out _) != 0)
            {
                dpi = 0;
            }
        }

        if (dpi == 0 && _hwnd != IntPtr.Zero)
        {
            dpi = GetDpiForWindow(_hwnd);
        }

        int size = GetSystemMetricsForDpi(SM_CXSMICON, Math.Max(96u, dpi));
        return size > 0 ? size : 16;
    }

    /// <summary>
    /// Rasterizes the mark at the current small-icon size and turns it into
    /// an HICON.
    /// </summary>
    /// <remarks>
    /// The pixels come from <see cref="TrayStrip"/>, which is in the
    /// platform-neutral assembly and is unit-tested; everything here is the
    /// GDI ceremony of getting a byte array into an icon handle.
    /// </remarks>
    private IntPtr CreateMarkIcon()
    {
        int size = IconSize();
        _drawnSize = size;

        // The Mac's strip in the logo kit's single ink for the bar it sits
        // on: white on a dark taskbar, black on a light one (menuItemMark),
        // its badge cut from that ink and never red, the news ring (macOS
        // and GTK now draw a solid dot; not yet ported here) and halo
        // in purpleText, the attention capsule in menuModeNever. Every
        // colour is a generated token (HomeTrayInks); the taskbar, not the
        // app window, decides which appearance, as Windows does not recolour
        // a tray icon.
        byte[] pixels = TrayStrip.Render(_strip, darkTaskbar: !IsTaskbarLight(), size, _burst).ToBgra();
        return IconFromPixels(pixels, size);
    }

    /// <summary>
    /// Whether the taskbar is drawing itself light.
    /// </summary>
    /// <remarks>
    /// <c>SystemUsesLightTheme</c> rather than <c>AppsUseLightTheme</c>: they
    /// are separate settings and the tray icon sits on the taskbar, which
    /// follows the system one. Absent or unreadable means the Windows
    /// default, which is a dark taskbar.
    /// </remarks>
    internal static bool IsTaskbarLight() => SystemSettingWatch.TaskbarLight;

    /// <summary>The registry read behind <see cref="IsTaskbarLight"/>, made once and on each setting change (<see cref="SystemSettingWatch"/>).</summary>
    internal static bool ReadTaskbarLight()
    {
        try
        {
            using RegistryKey? key = Registry.CurrentUser.OpenSubKey(
                @"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");

            return key?.GetValue("SystemUsesLightTheme") is int value && value != 0;
        }
        catch (Exception e) when (e is UnauthorizedAccessException or System.Security.SecurityException)
        {
            return false;
        }
    }

    /// <summary>
    /// BGRA pixels to an HICON, via a top-down 32bpp DIB.
    /// </summary>
    /// <remarks>
    /// The mask bitmap is all zeros and is required rather than useful: a
    /// 32bpp icon is composited from its alpha channel, but
    /// <c>CreateIconIndirect</c> still demands an <c>hbmMask</c>, and a
    /// non-zero one would punch holes through the anti-aliasing.
    /// </remarks>
    internal static IntPtr IconFromPixels(byte[] pixels, int size)
    {
        var header = new BITMAPINFOHEADER
        {
            biSize = Marshal.SizeOf<BITMAPINFOHEADER>(),
            biWidth = size,

            // Negative: top-down, matching the order PixelCanvas writes rows
            // in. A positive height would render the mark upside down, which
            // on a symmetric-looking mark is the kind of bug that ships.
            biHeight = -size,
            biPlanes = 1,
            biBitCount = 32,
            biCompression = BI_RGB,
        };

        IntPtr colour = CreateDIBSection(
            IntPtr.Zero, ref header, DIB_RGB_COLORS, out IntPtr bits, IntPtr.Zero, 0);

        if (colour == IntPtr.Zero || bits == IntPtr.Zero)
        {
            if (colour != IntPtr.Zero)
            {
                DeleteObject(colour);
            }

            return IntPtr.Zero;
        }

        Marshal.Copy(pixels, 0, bits, pixels.Length);

        // 1bpp scanlines are padded to 4-byte boundaries.
        int maskStride = (size + 31) / 32 * 4;
        var maskBits = new byte[maskStride * size];
        IntPtr mask = CreateBitmap(size, size, 1, 1, maskBits);

        if (mask == IntPtr.Zero)
        {
            DeleteObject(colour);
            return IntPtr.Zero;
        }

        var info = new ICONINFO
        {
            fIcon = true,
            hbmMask = mask,
            hbmColor = colour,
        };

        IntPtr icon = CreateIconIndirect(ref info);

        // CreateIconIndirect copies both bitmaps, so the originals are ours
        // to release immediately whether or not it succeeded.
        DeleteObject(mask);
        DeleteObject(colour);

        return icon;
    }

    /// <summary>
    /// Trims to a fixed-size native buffer, on a character boundary.
    /// <c>szInfo</c> is 256 wide characters including the terminator and
    /// <c>szInfoTitle</c> is 64; overflowing either is a marshalling
    /// exception rather than a truncation.
    /// </summary>
    private static string Clamp(string text, int max) =>
        text.Length <= max ? text : text.Substring(0, max);

    // ---- Win32 -----------------------------------------------------------

    private const uint WM_APP = 0x8000;
    private const uint WM_CONTEXTMENU = 0x007B;
    private const uint WM_DISPLAYCHANGE = 0x007E;
    private const uint WM_TIMER = 0x0113;
    private static readonly IntPtr ScaleTimerId = new(0x7463);
    private const uint ScaleSettleMilliseconds = 1000;
    private const uint WM_SETTINGCHANGE = 0x001A;
    private const uint MONITOR_DEFAULTTOPRIMARY = 1;
    private const int MDT_EFFECTIVE_DPI = 0;
    private const uint NIN_SELECT = 0x0400;
    private const uint NIN_KEYSELECT = 0x0401;
    private const uint NIN_BALLOONUSERCLICK = 0x0405;

    private const uint WS_POPUP = 0x80000000;

    private const uint NIM_ADD = 0x00000000;
    private const uint NIM_MODIFY = 0x00000001;
    private const uint NIM_DELETE = 0x00000002;
    private const uint NIM_SETVERSION = 0x00000004;

    private const uint NIF_MESSAGE = 0x00000001;
    private const uint NIF_ICON = 0x00000002;
    private const uint NIF_TIP = 0x00000004;
    private const uint NIF_INFO = 0x00000010;
    private const uint NIF_SHOWTIP = 0x00000080;

    private const uint NIIF_NONE = 0x00000000;
    private const uint NOTIFYICON_VERSION_4 = 4;

    private const uint MF_STRING = 0x00000000;
    private const uint MF_SEPARATOR = 0x00000800;
    private const uint MF_POPUP = 0x00000010;
    private const uint MF_DISABLED = 0x00000002;
    private const uint MF_GRAYED = 0x00000001;

    private const uint TPM_RIGHTBUTTON = 0x0002;
    private const uint TPM_RETURNCMD = 0x0100;
    private const uint TPM_NONOTIFY = 0x0080;

    private const int SM_CXSMICON = 49;
    private const uint BI_RGB = 0;
    private const uint DIB_RGB_COLORS = 0;

    private delegate IntPtr WndProc(IntPtr hwnd, uint message, IntPtr wParam, IntPtr lParam);

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct NOTIFYICONDATA
    {
        public int cbSize;
        public IntPtr hWnd;
        public uint uID;
        public uint uFlags;
        public uint uCallbackMessage;
        public IntPtr hIcon;

        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)]
        public string szTip;

        public uint dwState;
        public uint dwStateMask;

        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 256)]
        public string szInfo;

        /// <summary>A union in the header: uTimeout on old shells, uVersion under NIM_SETVERSION.</summary>
        public uint uVersionOrTimeout;

        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 64)]
        public string szInfoTitle;

        public uint dwInfoFlags;
        public Guid guidItem;
        public IntPtr hBalloonIcon;
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct WNDCLASSEX
    {
        public int cbSize;
        public uint style;
        public IntPtr lpfnWndProc;
        public int cbClsExtra;
        public int cbWndExtra;
        public IntPtr hInstance;
        public IntPtr hIcon;
        public IntPtr hCursor;
        public IntPtr hbrBackground;

        [MarshalAs(UnmanagedType.LPWStr)]
        public string? lpszMenuName;

        [MarshalAs(UnmanagedType.LPWStr)]
        public string lpszClassName;

        public IntPtr hIconSm;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct BITMAPINFOHEADER
    {
        public int biSize;
        public int biWidth;
        public int biHeight;
        public ushort biPlanes;
        public ushort biBitCount;
        public uint biCompression;
        public uint biSizeImage;
        public int biXPelsPerMeter;
        public int biYPelsPerMeter;
        public uint biClrUsed;
        public uint biClrImportant;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct ICONINFO
    {
        [MarshalAs(UnmanagedType.Bool)]
        public bool fIcon;

        public int xHotspot;
        public int yHotspot;
        public IntPtr hbmMask;
        public IntPtr hbmColor;
    }

    [DllImport("shell32.dll", CharSet = CharSet.Unicode, EntryPoint = "Shell_NotifyIconW")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool Shell_NotifyIcon(uint message, ref NOTIFYICONDATA data);

    [DllImport("user32.dll")]
    private static extern UIntPtr SetTimer(IntPtr hwnd, IntPtr id, uint elapse, IntPtr proc);

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool KillTimer(IntPtr hwnd, IntPtr id);

    [DllImport("user32.dll", CharSet = CharSet.Unicode, EntryPoint = "FindWindowW")]
    private static extern IntPtr FindWindow(string className, string? windowName);

    [DllImport("user32.dll")]
    private static extern IntPtr MonitorFromWindow(IntPtr hwnd, uint flags);

    [DllImport("shcore.dll")]
    private static extern int GetDpiForMonitor(IntPtr monitor, int type, out uint dpiX, out uint dpiY);

    [DllImport("user32.dll", CharSet = CharSet.Unicode, EntryPoint = "RegisterWindowMessageW")]
    private static extern uint RegisterWindowMessage(string name);

    [DllImport("user32.dll", CharSet = CharSet.Unicode, EntryPoint = "RegisterClassExW")]
    private static extern ushort RegisterClassEx(ref WNDCLASSEX wc);

    [DllImport("user32.dll", CharSet = CharSet.Unicode, EntryPoint = "UnregisterClassW")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool UnregisterClass(string className, IntPtr instance);

    [DllImport("user32.dll", CharSet = CharSet.Unicode, EntryPoint = "CreateWindowExW")]
    private static extern IntPtr CreateWindowEx(
        uint exStyle,
        string className,
        string windowName,
        uint style,
        int x,
        int y,
        int width,
        int height,
        IntPtr parent,
        IntPtr menu,
        IntPtr instance,
        IntPtr param);

    [DllImport("user32.dll", CharSet = CharSet.Unicode, EntryPoint = "DefWindowProcW")]
    private static extern IntPtr DefWindowProc(IntPtr hwnd, uint message, IntPtr wParam, IntPtr lParam);

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool DestroyWindow(IntPtr hwnd);

    [DllImport("user32.dll")]
    private static extern IntPtr CreatePopupMenu();

    [DllImport("user32.dll", CharSet = CharSet.Unicode, EntryPoint = "AppendMenuW")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool AppendMenu(IntPtr menu, uint flags, IntPtr id, string? item);

    [DllImport("user32.dll", CharSet = CharSet.Unicode, EntryPoint = "AppendMenuW")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool AppendMenu(IntPtr menu, uint flags, int id, string? item);

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool DestroyMenu(IntPtr menu);

    [DllImport("user32.dll")]
    private static extern int TrackPopupMenuEx(
        IntPtr menu, uint flags, int x, int y, IntPtr hwnd, IntPtr parameters);

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool SetForegroundWindow(IntPtr hwnd);

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool DestroyIcon(IntPtr icon);

    [DllImport("user32.dll")]
    private static extern IntPtr CreateIconIndirect(ref ICONINFO info);

    [DllImport("user32.dll")]
    private static extern uint GetDpiForWindow(IntPtr hwnd);

    [DllImport("user32.dll")]
    private static extern int GetSystemMetricsForDpi(int index, uint dpi);

    [DllImport("gdi32.dll")]
    private static extern IntPtr CreateDIBSection(
        IntPtr dc,
        ref BITMAPINFOHEADER header,
        uint usage,
        out IntPtr bits,
        IntPtr section,
        uint offset);

    [DllImport("gdi32.dll")]
    private static extern IntPtr CreateBitmap(
        int width, int height, uint planes, uint bitsPerPixel, byte[] bits);

    [DllImport("gdi32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool DeleteObject(IntPtr handle);

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, EntryPoint = "GetModuleHandleW")]
    private static extern IntPtr GetModuleHandle(string? moduleName);
}
