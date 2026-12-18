namespace TraceCommons.Interop.Shell;

/// <summary>What the app does with the core after one start attempt.</summary>
public enum CoreStartStep
{
    /// <summary>The Gateway runs the core in process.</summary>
    Host,

    /// <summary>Chat runs the core in process, chat-only.</summary>
    HostChatOnly,

    /// <summary>Another process holds the core; this app attached to it over the pipe.</summary>
    Attach,

    /// <summary>The Gateway's start needs the session folders declared.</summary>
    NeedsRoots,

    /// <summary>No core could be run or reached.</summary>
    Refused,
}

/// <summary>
/// The start-then-attach rule (spec section 3, "Start"): an app tries to run
/// the core; when another process holds the state directory's lock it
/// attaches over the pipe instead of falling back to the Monitor. Pure: the
/// caller supplies the fixed ABI labels.
/// </summary>
public static class CoreStart
{
    /// <summary>
    /// The step after a start that failed with <paramref name="startErrorLabel"/>
    /// (null when it ran) and, when that was
    /// <see cref="TcException.AlreadyRunningLabel"/>, an attach that failed
    /// with <paramref name="attachErrorLabel"/> (null when it attached).
    /// <see cref="TcException.RootsNotDeclaredLabel"/> is NeedsRoots for the
    /// Gateway only: Chat starts chat-only and never earns it, so it is a
    /// refusal there. Every other label is Refused.
    /// </summary>
    public static CoreStartStep After(AppRole role, string? startErrorLabel, string? attachErrorLabel)
    {
        if (startErrorLabel is null)
        {
            return role == AppRole.Chat ? CoreStartStep.HostChatOnly : CoreStartStep.Host;
        }

        if (startErrorLabel == TcException.AlreadyRunningLabel)
        {
            return attachErrorLabel is null ? CoreStartStep.Attach : CoreStartStep.Refused;
        }

        if (startErrorLabel == TcException.RootsNotDeclaredLabel && role == AppRole.Gateway)
        {
            return CoreStartStep.NeedsRoots;
        }

        return CoreStartStep.Refused;
    }
}
