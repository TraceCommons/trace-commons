using System.Threading.Tasks;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using TraceCommons.App.Controls;
using TraceCommons.Interop.Chat;
using TraceCommons.Interop.Shell;

namespace TraceCommons.App.Chat;

/// <summary>
/// The Chat window's two modals (ChatWindowView.swift:126-172), as content
/// dialogs through <see cref="DialogGuard"/> so one shows at a time. The
/// glass modal's own look (narrow width, the destructive tint) is the
/// system dialog's here (listed as not ported).
/// </summary>
internal static class ChatDialogs
{
    /// <summary>
    /// Delete: the title, the body (the temporary body for a temporary chat)
    /// in body type and secondary ink, Cancel and the destructive action.
    /// Cancel is the default, so Return never deletes (checklist E3).
    /// </summary>
    public static async Task<bool> ConfirmDeleteAsync(XamlRoot root, ChatWords words, ChatThreadSummary thread)
    {
        TextBlock body = ChatLook.Text(
            words.Word(thread.Temporary ? "delete_confirm_temporary_body" : "delete_confirm_body"),
            GlassTokens.Type.Body,
            "TcInkSecondaryBrush",
            wrap: true);
        var dialog = new ContentDialog
        {
            XamlRoot = root,
            Title = words.Word("delete_confirm_title"),
            Content = body,
            PrimaryButtonText = words.Word("delete_confirm_action"),
            CloseButtonText = words.Word("delete_confirm_cancel"),
            DefaultButton = ContentDialogButton.Close,
        };
        return await DialogGuard.ShowOnceAsync(dialog) == ContentDialogResult.Primary;
    }

    /// <summary>
    /// Rename: the title "Rename", a field holding the chat's title, Cancel,
    /// and Rename as the default, enabled only while the field is not blank.
    /// Null when cancelled.
    /// </summary>
    public static async Task<string?> RenameAsync(XamlRoot root, ChatWords words, ChatThreadSummary thread)
    {
        string rename = words.Word("rename");
        var field = new TextBox { Text = thread.Title };
        AutomationProperties.SetName(field, rename);
        var dialog = new ContentDialog
        {
            XamlRoot = root,
            Title = rename,
            Content = field,
            PrimaryButtonText = rename,
            CloseButtonText = words.Word("delete_confirm_cancel"),
            DefaultButton = ContentDialogButton.Primary,
            IsPrimaryButtonEnabled = !string.IsNullOrWhiteSpace(thread.Title),
        };
        field.TextChanged += (_, _) => dialog.IsPrimaryButtonEnabled = !string.IsNullOrWhiteSpace(field.Text);
        field.Loaded += (_, _) =>
        {
            field.Focus(FocusState.Programmatic);
            field.SelectAll();
        };
        ContentDialogResult result = await DialogGuard.ShowOnceAsync(dialog);
        return result == ContentDialogResult.Primary && !string.IsNullOrWhiteSpace(field.Text) ? field.Text : null;
    }
}
