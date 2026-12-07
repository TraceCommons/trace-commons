using System;
using System.IO;
using System.Text;

namespace TraceCommons.Interop.Chat;

/// <summary>
/// Reads a file for a Chat turn (<c>ChatStore.addAttachment</c>,
/// ChatStore.swift:905-948): a regular file, never a link or other reparse
/// point; read whole only when within <see cref="ChatStore.MaxAttachmentBytes"/>;
/// strict UTF-8. Null is refused; an oversized file comes back unread with
/// its size so the store can say too large.
/// </summary>
public static class ChatAttachmentReader
{
    private static readonly UTF8Encoding StrictUtf8 = new(encoderShouldEmitUTF8Identifier: false, throwOnInvalidBytes: true);

    public static ChatAttachmentFile? Read(string path)
    {
        if (string.IsNullOrEmpty(path))
        {
            return null;
        }

        try
        {
            var info = new FileInfo(path);
            if (!info.Exists || (info.Attributes & (FileAttributes.ReparsePoint | FileAttributes.Directory | FileAttributes.Device)) != 0
                || info.LinkTarget is not null)
            {
                return null;
            }

            string name = info.Name;
            string mediaType = ChatStore.MediaType(info.Extension);
            if (info.Length > ChatStore.MaxAttachmentBytes)
            {
                return new ChatAttachmentFile(name, mediaType, string.Empty, info.Length);
            }

            byte[] bytes;
            using (var stream = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.Read))
            {
                // Read at most one byte past the cap: a file that grew is still refused.
                var buffer = new byte[ChatStore.MaxAttachmentBytes + 1];
                int total = 0;
                int read;
                while (total < buffer.Length && (read = stream.Read(buffer, total, buffer.Length - total)) > 0)
                {
                    total += read;
                }

                bytes = buffer.AsSpan(0, total).ToArray();
            }

            if (bytes.Length > ChatStore.MaxAttachmentBytes)
            {
                return new ChatAttachmentFile(name, mediaType, string.Empty, bytes.Length);
            }

            string text;
            try
            {
                text = StrictUtf8.GetString(bytes);
            }
            catch (DecoderFallbackException)
            {
                return null;
            }

            return new ChatAttachmentFile(name, mediaType, text, bytes.Length);
        }
        catch (Exception exception) when (exception is IOException or UnauthorizedAccessException or ArgumentException or NotSupportedException
                                              or System.Security.SecurityException)
        {
            return null;
        }
    }
}
