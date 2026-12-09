using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading.Tasks;

namespace TraceCommons.Interop.Chat;

/// <summary>
/// What Settings' chat tools card reads and writes
/// (ChatToolsSettingsSection.swift): the picked folders from
/// <c>get_settings</c>, whether the Brave key and the GitHub token are
/// stored (their groups' readiness; a value is never read back), and the
/// writes, one at a time. A failed write keeps what was shown and holds the
/// daemon's label. No word is authored here.
/// </summary>
public sealed class ChatToolsSettings
{
    private readonly ChatDaemonClient _client;

    public ChatToolsSettings(DaemonCall call)
    {
        _client = new ChatDaemonClient(call);
    }

    public IReadOnlyList<ChatToolFolder> Folders { get; private set; } = Array.Empty<ChatToolFolder>();

    public bool BraveStored { get; private set; }

    public bool GithubStored { get; private set; }

    /// <summary>A write is out; every action waits.</summary>
    public bool Busy { get; private set; }

    /// <summary>The last failed write's <c>chat-*</c> label, cleared when the next write starts.</summary>
    public string? ErrorLabel { get; private set; }

    /// <summary>Reads both; a read that fails leaves what was shown (<c>try?</c> on the Mac).</summary>
    public async Task ReloadAsync()
    {
        try
        {
            Folders = await _client.GetChatToolFoldersAsync().ConfigureAwait(true);
        }
        catch (ChatCallException)
        {
        }

        try
        {
            ChatToolList list = await _client.ListToolsAsync().ConfigureAwait(true);
            BraveStored = list.Groups.FirstOrDefault(g => g.Group == "web")?.Ready ?? false;
            GithubStored = list.Groups.FirstOrDefault(g => g.Group == "github")?.Ready ?? false;
        }
        catch (ChatCallException)
        {
        }
    }

    public Task AddFolderAsync(string path) => WriteAsync(async () =>
        Folders = await _client.SetChatToolFoldersAsync(add: new[] { path }).ConfigureAwait(true));

    public Task RemoveFolderAsync(string id) => WriteAsync(async () =>
        Folders = await _client.SetChatToolFoldersAsync(remove: new[] { id }).ConfigureAwait(true));

    /// <summary>Stores <paramref name="value"/> for <c>brave</c> or <c>github</c>, or deletes it when null.</summary>
    public Task SetCredentialAsync(string kind, string? value) => WriteAsync(async () =>
    {
        bool stored = await _client.SetToolCredentialAsync(kind, value).ConfigureAwait(true);
        if (kind == "brave")
        {
            BraveStored = stored;
        }
        else if (kind == "github")
        {
            GithubStored = stored;
        }
    });

    private async Task WriteAsync(Func<Task> write)
    {
        if (Busy)
        {
            return;
        }

        Busy = true;
        ErrorLabel = null;
        try
        {
            await write().ConfigureAwait(true);
        }
        catch (ChatCallException error)
        {
            ErrorLabel = ChatStore.ExtractChatErrorLabel(error);
        }
        finally
        {
            Busy = false;
        }
    }
}
