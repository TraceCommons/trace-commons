using System;
using System.Threading.Tasks;

namespace TraceCommons.Interop.Chat;

/// <summary>
/// The Chat notice owns its own verified funding row. The Private AI page
/// may never be loaded, or may be showing a different row at the same time.
/// </summary>
public sealed class ChatFunding
{
    private readonly NearAiFunding _row;
    private bool _active;

    public ChatFunding(NearAiFunding row)
    {
        _row = row;
        _row.PropertyChanged += (_, change) =>
        {
            if (change.PropertyName == nameof(NearAiFunding.Enabled))
            {
                Changed?.Invoke();
            }
        };
    }

    public event Action? Changed;

    public string Label => _active && _row.Enabled && _row.CanAddFunds ? _row.AddFundsLabel : string.Empty;

    /// <summary>Start a read only when an eligible notice appears. Leaving it cancels any pending open.</summary>
    public Task UpdateAsync(string? error, ChatHostSnapshot host, bool accountBusy)
    {
        bool show = !accountBusy && host.CoreAvailable && !host.SigningIn
            && ChatPresentation.Recovery(error, host.OffersNearAiSignIn) == ChatRecovery.Funding;
        if (show == _active)
        {
            return Task.CompletedTask;
        }

        if (!show)
        {
            Hide();
            return Task.CompletedTask;
        }

        _active = true;
        return _row.ActivateAsync();
    }

    /// <summary>Only an explicit click requests an open, bound to the destination already shown.</summary>
    public Task AddFundsAsync() => Label.Length > 0 ? _row.AddFundsAsync() : Task.CompletedTask;

    public void Hide()
    {
        if (_active)
        {
            _active = false;
            _row.Deactivate();
        }
    }
}
