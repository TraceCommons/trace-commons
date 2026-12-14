using System;
using System.Threading.Tasks;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using TraceCommons.Interop;
using TraceCommons.Interop.Chat;
using Windows.Storage;
using Windows.Storage.Pickers;

namespace TraceCommons.App.Controls.Settings;

/// <summary>
/// Settings card for Gateway Chat tools (ChatToolsSettingsSection.swift):
/// the privacy note, the folders the file tools may use (added with the
/// folder picker, removed one by one), and the Brave Search key and GitHub
/// token, stored in the OS credential store and never read back. Every word
/// is the core's (<see cref="ChatWords"/>); nothing is drawn when they did
/// not decode.
/// </summary>
/// <remarks>
/// The card is built once and only its state changes, so a key typed into
/// a <see cref="PasswordBox"/> survives a write starting or ending.
/// </remarks>
internal sealed class ChatToolsSettingsSection : UserControl
{
    private readonly ChatToolsSettings _settings;
    private readonly Func<nint> _ownerHandle;
    private readonly ChatWords? _words;
    private readonly Button _addFolder = new();
    private readonly StackPanel _folders = new() { Spacing = 6 };
    private readonly TextBlock _error;
    private readonly CredentialRow? _brave;
    private readonly CredentialRow? _github;
    private bool _picking;

    public ChatToolsSettingsSection(DaemonHost host, Func<nint> ownerHandle)
    {
        IsTabStop = false;
        _settings = new ChatToolsSettings((method, json) => host.CallAsync(method, json));
        _ownerHandle = ownerHandle;
        _words = ChatWords.Load();
        _error = SettingsCards.Caption(string.Empty);
        if (_words is not { } words)
        {
            Visibility = Visibility.Collapsed;
            return;
        }

        var body = new StackPanel { Spacing = 12 };
        body.Children.Add(SettingsCards.SecondaryCaption(words.Word("tools_privacy_note")));

        // Folders: the files group's name, with an "Add folder" button beside
        // a plus, as the Mac's does, then the list or its needs-folder line.
        string files = words.Word("tool_group_files");
        var head = new Grid { ColumnSpacing = 8 };
        head.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        head.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        TextBlock filesTitle = SettingsCards.Text(files, "TcTitleCardTextStyle");
        filesTitle.VerticalAlignment = VerticalAlignment.Center;
        head.Children.Add(filesTitle);
        _addFolder.Style = (Style)Application.Current.Resources["TcSecondaryButtonStyle"];
        string addFolder = words.Word("settings_add_folder");
        _addFolder.Content = SettingsCards.Row(new SymbolIcon(Symbol.Add), new TextBlock { Text = addFolder, VerticalAlignment = VerticalAlignment.Center });
        AutomationProperties.SetName(_addFolder, addFolder);
        SettingsCards.Key(_addFolder, "chat-tools/add-folder");
        _addFolder.Click += async (_, _) => await PickAsync();
        Grid.SetColumn(_addFolder, 1);
        head.Children.Add(_addFolder);
        body.Children.Add(head);
        body.Children.Add(_folders);

        body.Children.Add(SettingsCards.Hairline());
        _brave = new CredentialRow(this, words, "brave", words.Word("tool_group_web"), words.Word("settings_brave_key_help"));
        body.Children.Add(_brave.Root);
        body.Children.Add(SettingsCards.Hairline());
        _github = new CredentialRow(this, words, "github", words.Word("tool_group_github"), words.Word("settings_github_token_help"));
        body.Children.Add(_github.Root);
        body.Children.Add(_error);

        Content = SettingsCards.Card(words.Word("tools_menu_title"), body);
        Update();
        Loaded += async (_, _) =>
        {
            await _settings.ReloadAsync();
            if (IsLoaded)
            {
                Update();
            }
        };
    }

    private bool Idle => !_settings.Busy && !_picking;

    private void Update()
    {
        if (_words is not { } words)
        {
            return;
        }

        _addFolder.IsEnabled = Idle;
        _folders.Children.Clear();
        if (_settings.Folders.Count == 0)
        {
            _folders.Children.Add(SettingsCards.TertiaryCaption(words.Word("tools_needs_folder")));
        }

        foreach (ChatToolFolder folder in _settings.Folders)
        {
            _folders.Children.Add(FolderRow(words, folder));
        }

        _brave?.Update(_settings.BraveStored, Idle);
        _github?.Update(_settings.GithubStored, Idle);

        string? label = _settings.ErrorLabel;
        _error.Text = string.IsNullOrEmpty(label) ? string.Empty : words.ErrorMessage(label);
        _error.Visibility = _error.Text.Length > 0 ? Visibility.Visible : Visibility.Collapsed;
    }

    private UIElement FolderRow(ChatWords words, ChatToolFolder folder)
    {
        var row = new Grid { ColumnSpacing = 8 };
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        var names = new StackPanel { Spacing = 2 };
        names.Children.Add(SettingsCards.Text(folder.DisplayName));
        TextBlock path = SettingsCards.TertiaryCaption(folder.Path);
        path.MaxLines = 1;
        path.TextTrimming = TextTrimming.CharacterEllipsis;
        path.TextWrapping = TextWrapping.NoWrap;
        path.IsTextSelectionEnabled = true;
        ToolTipService.SetToolTip(path, folder.Path);
        names.Children.Add(path);
        row.Children.Add(names);

        string delete = words.Word("delete");
        var remove = new Button
        {
            Style = (Style)Application.Current.Resources["TcSecondaryButtonStyle"],
            Content = new SymbolIcon(Symbol.Delete),
            IsEnabled = Idle,
            VerticalAlignment = VerticalAlignment.Center,
        };
        AutomationProperties.SetName(remove, delete);
        ToolTipService.SetToolTip(remove, delete);
        SettingsCards.Key(remove, "chat-tools/remove/" + folder.Id);
        string id = folder.Id;
        remove.Click += async (_, _) => await RunAsync(() => _settings.RemoveFolderAsync(id));
        Grid.SetColumn(remove, 1);
        row.Children.Add(remove);
        return row;
    }

    private async Task PickAsync()
    {
        nint owner = _ownerHandle();
        if (!Idle || owner == 0)
        {
            return;
        }

        _picking = true;
        Update();
        string? path = null;
        try
        {
            var picker = new FolderPicker();
            picker.FileTypeFilter.Add("*");
            WinRT.Interop.InitializeWithWindow.Initialize(picker, owner);
            StorageFolder? folder = await picker.PickSingleFolderAsync();
            path = folder?.Path;
        }
        finally
        {
            _picking = false;
        }

        if (!IsLoaded)
        {
            return;
        }

        if (path is { Length: > 0 } picked)
        {
            await RunAsync(() => _settings.AddFolderAsync(picked));
        }
        else
        {
            Update();
        }
    }

    private async Task RunAsync(Func<Task> write)
    {
        if (!Idle)
        {
            return;
        }

        Task pending = write();
        Update();
        await pending;
        if (IsLoaded)
        {
            Update();
        }
    }

    /// <summary>One stored credential: its group's name, a check while stored with Delete, the help line, and the field with its save button.</summary>
    private sealed class CredentialRow
    {
        private readonly TextBlock _stored;
        private readonly Button _delete;
        private readonly PasswordBox _input;
        private readonly Button _save;
        private bool _idle;

        public CredentialRow(ChatToolsSettingsSection owner, ChatWords words, string kind, string title, string help)
        {
            var head = new Grid { ColumnSpacing = 8 };
            head.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            head.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            head.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            head.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            TextBlock name = SettingsCards.Text(title, "TcTitleCardTextStyle");
            name.VerticalAlignment = VerticalAlignment.Center;
            head.Children.Add(name);

            // The Mac's checkmark.circle.fill in the status-on ink, hidden
            // from Narrator as it is from VoiceOver.
            _stored = new TextBlock
            {
                Style = SettingsCards.Named("SettingsChipOnTextStyle"),
                FontFamily = new FontFamily("Segoe Fluent Icons,Segoe MDL2 Assets"),
                Text = "",
                VerticalAlignment = VerticalAlignment.Center,
            };
            AutomationProperties.SetAccessibilityView(_stored, Microsoft.UI.Xaml.Automation.Peers.AccessibilityView.Raw);
            Grid.SetColumn(_stored, 1);
            head.Children.Add(_stored);

            _delete = SettingsCards.Key(
                SettingsCards.Button(words.Word("delete"), async (_, _) => await owner.RunAsync(() => owner._settings.SetCredentialAsync(kind, null))),
                "chat-tools/" + kind + "/delete");
            Grid.SetColumn(_delete, 3);
            head.Children.Add(_delete);

            _input = SettingsCards.Key(new PasswordBox
            {
                PlaceholderText = words.Word("settings_credential_placeholder"),
                MinWidth = 240,
            }, "chat-tools/" + kind + "/input");
            AutomationProperties.SetName(_input, title);
            _input.PasswordChanged += (_, _) => UpdateSave();

            _save = new Button
            {
                Style = (Style)Application.Current.Resources["TcPrimaryButtonStyle"],
                Content = new SymbolIcon(Symbol.Accept),
                VerticalAlignment = VerticalAlignment.Center,
            };
            AutomationProperties.SetName(_save, words.Word("settings_save"));
            ToolTipService.SetToolTip(_save, title);
            SettingsCards.Key(_save, "chat-tools/" + kind + "/save");
            _save.Click += async (_, _) =>
            {
                string value = _input.Password;
                _input.Password = string.Empty;
                await owner.RunAsync(() => owner._settings.SetCredentialAsync(kind, value));
            };

            var field = new Grid { ColumnSpacing = 8 };
            field.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            field.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            field.Children.Add(_input);
            Grid.SetColumn(_save, 1);
            field.Children.Add(_save);

            var stack = new StackPanel { Spacing = 6 };
            stack.Children.Add(head);
            stack.Children.Add(SettingsCards.SecondaryCaption(help));
            stack.Children.Add(field);
            Root = stack;
        }

        public UIElement Root { get; }

        public void Update(bool stored, bool idle)
        {
            _idle = idle;
            _stored.Visibility = stored ? Visibility.Visible : Visibility.Collapsed;
            _delete.Visibility = stored ? Visibility.Visible : Visibility.Collapsed;
            _delete.IsEnabled = idle;
            _input.IsEnabled = idle;
            UpdateSave();
        }

        private void UpdateSave() => _save.IsEnabled = _idle && _input.Password.Trim().Length > 0;
    }
}
