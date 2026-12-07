using System;
using System.Collections.Generic;
using System.Globalization;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using TraceCommons.App.Look;
using TraceCommons.Interop.Chat;
using TraceCommons.Interop.Shell;

namespace TraceCommons.App.Chat;

/// <summary>
/// The model picker (ChatModelPickerView.swift): a button with the tier's
/// dot, the model's name and chevron.down at 10, padded s5, at least
/// controlLarge high, on the control fill; disabled while a reply streams
/// or with no catalog. Its popover is 310 wide and at most 380 high: the
/// models by tier in the catalog's order, each under the core's group
/// heading and the tier's tag, and opening it reads the cached catalog.
/// The popover's own appearance is the system's (plan 2.12).
/// </summary>
internal sealed class ChatModelPicker
{
    private const double PopoverWidth = 310;
    private const double PopoverMaxHeight = 380;

    private readonly ChatViewContext _context;
    private readonly Button _button = new();
    private readonly Flyout _flyout = new() { Placement = FlyoutPlacementMode.BottomEdgeAlignedLeft };

    public ChatModelPicker(ChatViewContext context)
    {
        _context = context;
        _button.Padding = new Thickness(GlassTokens.Space.S5, 0, GlassTokens.Space.S5, 0);
        _button.MinHeight = GlassTokens.Size.ControlLarge;
        _button.CornerRadius = new CornerRadius(GlassTokens.Radius.Control);
        _button.BorderThickness = new Thickness(0);
        _button.Flyout = _flyout;
        // Opening reads the cached catalog (ChatWindowView.swift:213).
        _flyout.Opening += (_, _) =>
        {
            _flyout.Content = Popover();
            _ = _context.Store.LoadModelsAsync(cacheOnly: true);
        };
    }

    public FrameworkElement Root => _button;

    private ChatWords Words => _context.Words;

    public void Refresh()
    {
        ChatStore store = _context.Store;
        string name = store.ActiveModelDisplayName ?? string.Empty;
        var label = new StackPanel { Orientation = Orientation.Horizontal, Spacing = GlassTokens.Space.S3, VerticalAlignment = VerticalAlignment.Center };
        label.Children.Add(ChatLook.Dot(ChatPresentation.TierDot(store.ActiveTier), GlassTokens.Size.Dot));
        label.Children.Add(ChatLook.Text(name, GlassTokens.Type.Label, "TcInkPrimaryBrush", weight: 600));
        label.Children.Add(ChatLook.Glyph("chevron.down", 10, "TcInkTertiaryBrush"));
        _button.Content = label;
        _button.Background = ThemeBrushes.Get("TcGlassControlBrush");
        _button.IsEnabled = !store.IsStreaming && store.Catalog is { Models.Count: > 0 };
        AutomationProperties.SetName(_button, Words.ModelPickerLabel(name));
        if (_flyout.IsOpen)
        {
            _flyout.Content = Popover();
        }
    }

    /// <summary>The sections, spaced s5; each heading row padded s3 across, its rows spaced s1 (:69-96).</summary>
    private UIElement Popover()
    {
        var sections = new StackPanel { Spacing = GlassTokens.Space.S5, Width = PopoverWidth };
        if (_context.Store.Catalog is { } catalog)
        {
            foreach (ChatPickerSection section in ChatPresentation.PickerSections(catalog))
            {
                var group = new StackPanel { Spacing = GlassTokens.Space.S2 };
                var head = new Grid { ColumnSpacing = GlassTokens.Space.S2, Padding = new Thickness(GlassTokens.Space.S3, 0, GlassTokens.Space.S3, 0) };
                head.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
                head.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
                // The core's managed group heading; the rest under the
                // unknown tier's badge (:32, :38).
                string heading = ChatPresentation.PickerHeading(section, _context.Host.ManagedText, Words);
                TextBlock title = ChatLook.Text(heading, GlassTokens.Type.Eyebrow, "TcInkTertiaryBrush");
                AutomationProperties.SetHeadingLevel(title, AutomationHeadingLevel.Level2);
                head.Children.Add(title);
                Border tag = ChatLook.Tag(Words.TierBadge(section.Tier), ChatPresentation.TierTone(section.Tier));
                Grid.SetColumn(tag, 1);
                head.Children.Add(tag);
                group.Children.Add(head);

                var rows = new StackPanel { Spacing = GlassTokens.Space.S1 };
                foreach (ChatModel model in section.Models)
                {
                    rows.Children.Add(Row(model, catalog));
                }

                group.Children.Add(rows);
                sections.Children.Add(group);
            }
        }

        return new ScrollViewer
        {
            Content = sections,
            MaxHeight = PopoverMaxHeight,
            VerticalScrollBarVisibility = ScrollBarVisibility.Hidden,
            HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled,
        };
    }

    /// <summary>
    /// One model (:100-149): the dot, the name (semibold when chosen, else
    /// medium), the id when it differs, "verified at" and the date when the
    /// catalog has one, and accent checkmark at 11 on the chosen row, which
    /// sits on the row hover fill; padded s4 by s3 on the control radius.
    /// </summary>
    private UIElement Row(ChatModel model, ChatModelCatalog catalog)
    {
        bool selected = model.Id == _context.Store.SelectedModelId;
        var lines = new StackPanel { Spacing = 1 };
        lines.Children.Add(ChatLook.Text(model.DisplayName, GlassTokens.Type.Label, "TcInkPrimaryBrush", weight: selected ? 600 : 500));
        if (ChatPresentation.ShowsModelId(model))
        {
            // .truncationMode(.middle) (:119): by characters (plan 5.1.5).
            TextBlock id = ChatLook.Text(ChatPresentation.MiddleTruncate(model.Id, 44), GlassTokens.Type.Caption, "TcInkTertiaryBrush");
            lines.Children.Add(id);
        }

        // date.formatted(date: .abbreviated, time: .shortened) (:124-125).
        string? verified = ChatPresentation.DeploymentVerifiedLine(
            catalog, model.Id, Words, at => ChatPresentation.AbbreviatedDateTime(at, TimeZoneInfo.Local, CultureInfo.CurrentCulture));
        if (verified is not null)
        {
            lines.Children.Add(ChatLook.Text(verified, GlassTokens.Type.Caption, "TcInkSecondaryBrush"));
        }

        var content = new Grid { ColumnSpacing = GlassTokens.Space.S3, Padding = new Thickness(GlassTokens.Space.S4, GlassTokens.Space.S3, GlassTokens.Space.S4, GlassTokens.Space.S3) };
        content.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        content.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        content.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        content.Children.Add(ChatLook.Dot(ChatPresentation.TierDot(model.TierLabel), GlassTokens.Size.Dot));
        Grid.SetColumn(lines, 1);
        content.Children.Add(lines);
        if (selected)
        {
            FontIcon check = ChatLook.Glyph("checkmark", 11, "TcAccentTextBrush");
            Grid.SetColumn(check, 2);
            content.Children.Add(check);
        }

        var surface = new Border
        {
            CornerRadius = new CornerRadius(GlassTokens.Radius.Control),
            Background = selected ? ThemeBrushes.Get("TcGlassRowHoverBrush") : null,
            Child = content,
        };
        Button row = ChatLook.PlainButton(surface, model.DisplayName, () =>
        {
            _context.Store.SelectModel(model.Id);
            _flyout.Hide();
        });
        row.HorizontalAlignment = HorizontalAlignment.Stretch;
        row.HorizontalContentAlignment = HorizontalAlignment.Stretch;
        return row;
    }
}
