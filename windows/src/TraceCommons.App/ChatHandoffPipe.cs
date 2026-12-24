using System;
using System.Diagnostics;
using System.IO.Pipes;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Security.Principal;
using System.Threading;
using System.Threading.Tasks;
using Microsoft.Win32.SafeHandles;
using TraceCommons.Interop.Shell;

namespace TraceCommons.App;

/// <summary>
/// A single exchange, offered before the Gateway launches Chat and answered
/// only after Windows accepts the launch. No registry, file, URL or argv.
/// An older app on either side still gets the existing plain activation.
/// </summary>
internal static class ChatHandoffPipe
{
    private const PipeOptions Options = PipeOptions.Asynchronous | PipeOptions.CurrentUserOnly;
    internal static readonly TimeSpan Lifetime = TimeSpan.FromSeconds(12);

    private static string Name(string directory)
    {
        using Process self = Process.GetCurrentProcess();
        return $"NearAI.Chat.v1.{self.SessionId}.{CoreHandover.StateDirDigest(directory)}";
    }

    internal static NamedPipeServerStream? Offer(string directory)
    {
        try
        {
            return new NamedPipeServerStream(Name(directory), PipeDirection.InOut, 1, PipeTransmissionMode.Byte, Options);
        }
        catch (Exception)
        {
            return null;
        }
    }

    internal static async Task AnswerAsync(NamedPipeServerStream pipe, ChatHandoff request, string scope,
        Func<int, string, bool> isSibling, CancellationToken stop)
    {
        try
        {
            await pipe.WaitForConnectionAsync(stop).ConfigureAwait(false);
            if (!GetNamedPipeClientProcessId(pipe.SafePipeHandle, out int pid) || !isSibling(pid, AppRoles.ChatPackageName))
            {
                return;
            }

            var challenge = new byte[16];
            await pipe.ReadExactlyAsync(challenge, stop).ConfigureAwait(false);
            await pipe.WriteAsync(request.Answer(new Guid(challenge), scope), stop).ConfigureAwait(false);
            // Keep the server end alive until the reader has the complete reply.
            await pipe.ReadExactlyAsync(new byte[1], stop).ConfigureAwait(false);
        }
        catch (Exception)
        {
            // Timeout, replacement, unverified peer, or an older sibling: plain open.
        }
    }

    internal static async Task<byte[]?> ReadAsync(string directory, Guid challenge,
        Func<int, string, bool> isSibling, CancellationToken stop)
    {
        try
        {
            using var pipe = new NamedPipeClientStream(".", Name(directory), PipeDirection.InOut, Options,
                TokenImpersonationLevel.Anonymous);
            // The offer must already exist. A normal launch waits for nothing.
            await pipe.ConnectAsync(0, stop).ConfigureAwait(false);
            if (!GetNamedPipeServerProcessId(pipe.SafePipeHandle, out int pid) || !isSibling(pid, AppRoles.GatewayPackageName))
            {
                return null;
            }

            await pipe.WriteAsync(challenge.ToByteArray(), stop).ConfigureAwait(false);
            var answer = new byte[SHA256.HashSizeInBytes];
            await pipe.ReadExactlyAsync(answer, stop).ConfigureAwait(false);
            await pipe.WriteAsync(new byte[] { 1 }, stop).ConfigureAwait(false);
            return answer;
        }
        catch (Exception)
        {
            return null;
        }
    }

    [DllImport("kernel32.dll", ExactSpelling = true)]
    private static extern bool GetNamedPipeClientProcessId(SafePipeHandle pipe, out int processId);

    [DllImport("kernel32.dll", ExactSpelling = true)]
    private static extern bool GetNamedPipeServerProcessId(SafePipeHandle pipe, out int processId);
}
