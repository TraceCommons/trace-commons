using System;
using System.Collections.Generic;
using System.Linq;

namespace TraceCommons.Interop.Chat;

/// <summary>
/// The reply's blocks: prose and fenced code (<c>ChatMarkdownBlock</c>,
/// ChatModels.swift:777-868). An unclosed fence, as a streaming reply has,
/// is code up to the end. Nothing here runs HTML or loads a URL.
/// </summary>
public abstract record ChatMarkdownBlock
{
    private ChatMarkdownBlock()
    {
    }

    public sealed record Prose(string Text) : ChatMarkdownBlock;

    public sealed record Code(string? Language, string Text) : ChatMarkdownBlock;

    /// <summary>
    /// <c>CharacterSet.newlines</c>: U+000A to U+000D, U+0085, U+2028 and
    /// U+2029, the set prose is trimmed of (ChatModels.swift:797).
    /// </summary>
    private static readonly char[] Newlines = { '\n', '\u000B', '\u000C', '\r', '\u0085', '\u2028', '\u2029' };

    public static IReadOnlyList<ChatMarkdownBlock> Parse(string markdown)
    {
        if (string.IsNullOrEmpty(markdown))
        {
            return Array.Empty<ChatMarkdownBlock>();
        }

        string normalized = markdown.Replace("\r\n", "\n", StringComparison.Ordinal).Replace("\r", "\n", StringComparison.Ordinal);
        string[] lines = normalized.Split('\n');

        var blocks = new List<ChatMarkdownBlock>();
        var proseLines = new List<string>();
        var codeLines = new List<string>();
        int? activeFenceCount = null;
        string? activeLanguage = null;

        void FlushProse()
        {
            if (proseLines.Count == 0)
            {
                return;
            }

            string joined = string.Join("\n", proseLines).Trim(Newlines);
            proseLines.Clear();
            if (joined.Length > 0)
            {
                blocks.Add(new Prose(joined));
            }
        }

        foreach (string line in lines)
        {
            if (activeFenceCount is { } fenceCount)
            {
                if (IsClosingFence(line, fenceCount))
                {
                    blocks.Add(new Code(activeLanguage, string.Join("\n", codeLines)));
                    codeLines.Clear();
                    activeFenceCount = null;
                    activeLanguage = null;
                }
                else
                {
                    codeLines.Add(line);
                }
            }
            else if (ParseOpeningFence(line) is { } opening)
            {
                FlushProse();
                activeFenceCount = opening.Backticks;
                activeLanguage = opening.Language;
            }
            else
            {
                proseLines.Add(line);
            }
        }

        if (activeFenceCount is not null)
        {
            blocks.Add(new Code(activeLanguage, string.Join("\n", codeLines)));
        }
        else
        {
            FlushProse();
        }

        return blocks;
    }

    private static int SkipIndent(string line)
    {
        int i = 0;
        while (i < line.Length && line[i] == ' ' && i < 3)
        {
            i++;
        }

        return i;
    }

    private static int CountBackticks(string line, ref int i)
    {
        int count = 0;
        while (i < line.Length && line[i] == '`')
        {
            i++;
            count++;
        }

        return count;
    }

    /// <summary>:833-851. Info is trimmed of <c>CharacterSet.whitespaces</c> (space separators and tab).</summary>
    private static (int Backticks, string? Language)? ParseOpeningFence(string line)
    {
        int i = SkipIndent(line);
        int backticks = CountBackticks(line, ref i);
        if (backticks < 3)
        {
            return null;
        }

        string info = line[i..].Trim(Whitespaces);
        if (info.Contains('`', StringComparison.Ordinal))
        {
            return null;
        }

        string? language = info.Length == 0
            ? null
            : info.Split((char[]?)null, StringSplitOptions.RemoveEmptyEntries).FirstOrDefault();
        return (backticks, language);
    }

    /// <summary>:853-867: at least as many backticks, then only spaces or tabs.</summary>
    private static bool IsClosingFence(string line, int minBackticks)
    {
        int i = SkipIndent(line);
        int backticks = CountBackticks(line, ref i);
        if (backticks < minBackticks)
        {
            return false;
        }

        for (; i < line.Length; i++)
        {
            if (line[i] is not (' ' or '\t'))
            {
                return false;
            }
        }

        return true;
    }

    /// <summary><c>CharacterSet.whitespaces</c>: the space separators (Zs) and tab.</summary>
    private static readonly char[] Whitespaces = Enumerable.Range(0, 0x10000)
        .Select(c => (char)c)
        .Where(c => c == '\t' || char.GetUnicodeCategory(c) == System.Globalization.UnicodeCategory.SpaceSeparator)
        .ToArray();
}
