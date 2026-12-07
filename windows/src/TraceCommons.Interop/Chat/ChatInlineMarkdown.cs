using System;
using System.Collections.Generic;
using System.Net;
using System.Text;

namespace TraceCommons.Interop.Chat;

/// <summary>
/// The inline styles a reply's prose carries. The values are the Mac's
/// <c>InlinePresentationIntent</c> raw values (emphasized 1, stronglyEmphasized
/// 2, code 4, strikethrough 32), as Foundation's Markdown parser sets them.
/// </summary>
[Flags]
public enum ChatInlineStyle
{
    None = 0,
    Emphasis = 1,
    Strong = 2,
    Code = 4,
    Strikethrough = 32,
}

/// <summary>
/// One run of a reply's prose: its text, its styles, and the web address it
/// opens when it is a link. <see cref="Link"/> is only ever an absolute
/// http or https address (<see cref="ChatInlineMarkdown.WebLink"/>).
/// </summary>
public readonly record struct ChatInline(string Text, ChatInlineStyle Style, Uri? Link);

/// <summary>
/// The prose half of the Mac's <c>ChatMarkdownView</c> (ChatThreadView.swift:304-318):
/// <c>AttributedString(markdown:, interpretedSyntax: .inlineOnlyPreservingWhitespace)</c>,
/// Foundation's CommonMark parser with the GFM extensions, inline syntax only
/// and every whitespace kept. Ported: backslash escapes and hard breaks,
/// entities, code spans, <c>*</c>/<c>_</c> emphasis and strong by the
/// CommonMark delimiter rules, <c>~</c>/<c>~~</c> strikethrough, inline links
/// with titles and pointy destinations, images as their alt text, angle
/// autolinks, and the GFM extended autolinks (<c>http://</c>, <c>https://</c>,
/// <c>ftp://</c>, <c>www.</c>) with their trailing-punctuation rules, never
/// inside brackets. Not ported: e-mail autolinks (the text is the same, the
/// link is not a web link) and reference links (Foundation leaves them as
/// text too).
/// </summary>
/// <remarks>
/// <para>
/// Owner, 2026-12-06: a link is clickable only when it is an absolute http or
/// https address. Where the Mac makes a link to any other address
/// (<c>javascript:</c>, <c>file:</c>, <c>mailto:</c>, a relative path, an
/// empty one), the run is its words with no link; where the Mac leaves the
/// source text, so does this.
/// </para>
/// <para>
/// Bounded: one pass over the text with a delimiter stack and a bracket
/// stack, no recursion, and no rescans. Link destinations are found from
/// tables built once (escape pairing, parenthesis depth, the next space);
/// code spans keep the latest closer of each length once the text has been
/// scanned to its end, as commonmark.js does. Every scan is counted
/// (<see cref="Parse(string, out long)"/>).
/// </para>
/// </remarks>
public static class ChatInlineMarkdown
{
    /// <summary>The runs of <paramref name="text"/>, adjacent runs with the same style and link merged.</summary>
    public static IReadOnlyList<ChatInline> Parse(string text) => Parse(text, out _);

    /// <summary><see cref="Parse(string)"/>, with the number of steps it took: the bound's witness.</summary>
    internal static IReadOnlyList<ChatInline> Parse(string text, out long steps)
    {
        if (string.IsNullOrEmpty(text))
        {
            steps = 0;
            return Array.Empty<ChatInline>();
        }

        var parser = new Parser(text);
        IReadOnlyList<ChatInline> result = parser.Run();
        steps = parser.Steps;
        return result;
    }

    /// <summary>
    /// The address a link opens, or null: only an absolute http or https
    /// address with a host. A relative path, <c>javascript:</c>,
    /// <c>file:</c>, <c>mailto:</c>, anything malformed: null.
    /// </summary>
    public static Uri? WebLink(string? href)
    {
        if (string.IsNullOrEmpty(href) || !Uri.TryCreate(href, UriKind.Absolute, out Uri? uri))
        {
            return null;
        }

        if (uri.Scheme != Uri.UriSchemeHttp && uri.Scheme != Uri.UriSchemeHttps)
        {
            return null;
        }

        return string.IsNullOrEmpty(uri.Host) ? null : uri;
    }

    /// <summary>
    /// A destination as the Mac's link carries it: every character outside
    /// the URL-safe set percent-encoded as UTF-8 (a space is <c>%20</c>, a
    /// <c>]</c> is <c>%5D</c>, as the probe printed).
    /// </summary>
    internal static string NormalizeHref(string href)
    {
        const string safe = "-_.~!*'();:@&=+$,/?#%";
        StringBuilder? builder = null;
        for (int i = 0; i < href.Length; i++)
        {
            char c = href[i];
            bool keep = c < 128 && (char.IsAsciiLetterOrDigit(c) || safe.IndexOf(c) >= 0);
            if (keep)
            {
                builder?.Append(c);
                continue;
            }

            builder ??= new StringBuilder(href, 0, i, href.Length + 16);
            int width = char.IsHighSurrogate(c) && i + 1 < href.Length && char.IsLowSurrogate(href[i + 1]) ? 2 : 1;
            foreach (byte b in Encoding.UTF8.GetBytes(href.Substring(i, width)))
            {
                builder.Append('%').Append(b.ToString("X2", System.Globalization.CultureInfo.InvariantCulture));
            }

            i += width - 1;
        }

        return builder?.ToString() ?? href;
    }

    private static bool IsAsciiPunctuation(char c) =>
        c is >= '!' and <= '/' or >= ':' and <= '@' or >= '[' and <= '`' or >= '{' and <= '~';

    private static bool IsPunctuation(char c) => IsAsciiPunctuation(c) || char.IsPunctuation(c);

    private sealed class Node
    {
        public bool IsContainer;
        public string Text = string.Empty;

        /// <summary>A delimiter run's remaining markers, counted rather than sliced: a deep run is matched in place.</summary>
        public int DelimiterLeft = -1;
        public ChatInlineStyle Style;
        public bool IsLink;
        public Uri? Link;
        public Node? Prev;
        public Node? Next;
        public Node? First;
        public Node? Last;
    }

    private sealed class Delimiter
    {
        public required Node Node;
        public char Char;
        public int Count;
        public int Original;
        public bool CanOpen;
        public bool CanClose;
        public Delimiter? Prev;
        public Delimiter? Next;
    }

    private sealed class Bracket
    {
        public required Node Node;
        public Delimiter? PrevDelimiter;
        public bool Image;
        public long Order;
        public Bracket? Prev;
    }

    private sealed class Parser
    {
        private readonly string _text;
        private readonly Node _head = new() { IsContainer = true };
        private Node _tail;
        private readonly StringBuilder _pending = new();
        private Delimiter? _delimiters;
        private Bracket? _brackets;
        private long _bracketOrder;
        private long _linkFloor = -1;

        // Code spans (commonmark.js): once a scan has reached the end, the
        // start of the last run of each length is known.
        private readonly Dictionary<int, int> _lastBacktickRun = new();
        private bool _backticksScanned;

        // Link destinations: built on the first "](".
        private bool[]? _escaped;
        private int[]? _depth;
        private int[]? _nextLower;
        private int[]? _nextSpace;

        public long Steps;

        public Parser(string text)
        {
            _text = text;
            _tail = _head;
        }

        public IReadOnlyList<ChatInline> Run()
        {
            int pos = 0;
            while (pos < _text.Length)
            {
                Steps++;
                char c = _text[pos];
                switch (c)
                {
                    case '\\':
                        pos = Backslash(pos);
                        break;
                    case '`':
                        pos = CodeSpan(pos);
                        break;
                    case '*' or '_' or '~':
                        pos = DelimiterRun(pos);
                        break;
                    case '[':
                        PushBracket(pos, "[", image: false);
                        pos++;
                        break;
                    case '!' when pos + 1 < _text.Length && _text[pos + 1] == '[':
                        PushBracket(pos, "![", image: true);
                        pos += 2;
                        break;
                    case ']':
                        pos = CloseBracket(pos);
                        break;
                    case '<':
                        pos = AngleAutolink(pos);
                        break;
                    case '&':
                        pos = Entity(pos);
                        break;
                    case 'h' or 'H' or 'f' or 'F' or 'w':
                        pos = ExtendedAutolink(pos);
                        break;
                    default:
                        _pending.Append(c);
                        pos++;
                        break;
                }
            }

            FlushText();
            ProcessEmphasis(null);
            return Flatten();
        }

        // ---- The node list ------------------------------------------------

        private void FlushText()
        {
            if (_pending.Length == 0)
            {
                return;
            }

            Link(new Node { Text = _pending.ToString() });
            _pending.Clear();
        }

        /// <summary>Appends <paramref name="node"/> after any pending text.</summary>
        private Node Append(Node node)
        {
            FlushText();
            Link(node);
            return node;
        }

        private void Link(Node node)
        {
            node.Prev = _tail;
            _tail.Next = node;
            _tail = node;
        }

        private void Unlink(Node node)
        {
            if (node.Prev is { } prev)
            {
                prev.Next = node.Next;
            }

            if (node.Next is { } next)
            {
                next.Prev = node.Prev;
            }
            else
            {
                _tail = node.Prev ?? _head;
            }

            node.Prev = null;
            node.Next = null;
        }

        /// <summary>Moves the nodes strictly between <paramref name="after"/> and <paramref name="before"/> (null: to the end) into <paramref name="container"/>, put in their place.</summary>
        private void Wrap(Node after, Node? before, Node container)
        {
            Node? first = after.Next;
            Node? last = before is null ? (ReferenceEquals(_tail, after) ? null : _tail) : before.Prev;
            if (first is not null && !ReferenceEquals(first, before) && last is not null)
            {
                container.First = first;
                container.Last = last;
                first.Prev = null;
                last.Next = null;
            }

            after.Next = container;
            container.Prev = after;
            container.Next = before;
            if (before is null)
            {
                _tail = container;
            }
            else
            {
                before.Prev = container;
            }
        }

        // ---- Escapes, entities ---------------------------------------------

        private int Backslash(int pos)
        {
            if (pos + 1 < _text.Length)
            {
                char next = _text[pos + 1];
                if (next == '\n')
                {
                    // A hard line break: the break, without the backslash.
                    _pending.Append('\n');
                    return pos + 2;
                }

                if (IsAsciiPunctuation(next))
                {
                    _pending.Append(next);
                    return pos + 2;
                }
            }

            _pending.Append('\\');
            return pos + 1;
        }

        private int Entity(int pos)
        {
            int end = EntityEnd(pos);
            if (end > 0)
            {
                string candidate = _text.Substring(pos, end - pos);
                string decoded = WebUtility.HtmlDecode(candidate);
                if (!string.Equals(decoded, candidate, StringComparison.Ordinal))
                {
                    _pending.Append(decoded);
                    return end;
                }
            }

            _pending.Append('&');
            return pos + 1;
        }

        /// <summary>The end (after <c>;</c>) of an entity-shaped run at <paramref name="pos"/>, or -1. At most 34 characters.</summary>
        private int EntityEnd(int pos)
        {
            int i = pos + 1;
            if (i < _text.Length && _text[i] == '#')
            {
                i++;
                bool hex = i < _text.Length && (_text[i] == 'x' || _text[i] == 'X');
                if (hex)
                {
                    i++;
                }

                int start = i;
                while (i < _text.Length && i - start < 7 && (hex ? char.IsAsciiHexDigit(_text[i]) : char.IsAsciiDigit(_text[i])))
                {
                    Steps++;
                    i++;
                }

                return i > start && i < _text.Length && _text[i] == ';' ? i + 1 : -1;
            }

            int nameStart = i;
            while (i < _text.Length && i - nameStart < 32 && char.IsAsciiLetterOrDigit(_text[i]))
            {
                Steps++;
                i++;
            }

            return i > nameStart && char.IsAsciiLetter(_text[nameStart]) && i < _text.Length && _text[i] == ';' ? i + 1 : -1;
        }

        // ---- Code spans ------------------------------------------------------

        private int RunLength(int pos, char c)
        {
            int end = pos;
            while (end < _text.Length && _text[end] == c)
            {
                Steps++;
                end++;
            }

            return end - pos;
        }

        private int CodeSpan(int pos)
        {
            int ticks = RunLength(pos, '`');
            int after = pos + ticks;
            int close = FindCodeCloser(after, ticks);
            if (close < 0)
            {
                _pending.Append('`', ticks);
                return after;
            }

            string content = _text.Substring(after, close - after).Replace('\n', ' ');
            if (content.Length >= 2 && content[0] == ' ' && content[^1] == ' ' && content.AsSpan().Trim(' ').Length > 0)
            {
                content = content[1..^1];
            }

            FlushText();
            Append(new Node { Text = content, Style = ChatInlineStyle.Code });
            return close + ticks;
        }

        private int FindCodeCloser(int from, int ticks)
        {
            if (_backticksScanned && (!_lastBacktickRun.TryGetValue(ticks, out int last) || last < from))
            {
                return -1;
            }

            int i = from;
            while (i < _text.Length)
            {
                Steps++;
                if (_text[i] != '`')
                {
                    i++;
                    continue;
                }

                int length = RunLength(i, '`');
                _lastBacktickRun[length] = i;
                if (length == ticks)
                {
                    return i;
                }

                i += length;
            }

            _backticksScanned = true;
            return -1;
        }

        // ---- Emphasis and strikethrough -------------------------------------

        private int DelimiterRun(int pos)
        {
            char c = _text[pos];
            int count = RunLength(pos, c);
            int end = pos + count;
            if (c == '~' && count > 2)
            {
                _pending.Append(c, count);
                return end;
            }

            char before = pos == 0 ? '\n' : _text[pos - 1];
            char after = end >= _text.Length ? '\n' : _text[end];
            bool afterSpace = char.IsWhiteSpace(after);
            bool beforeSpace = char.IsWhiteSpace(before);
            bool afterPunct = IsPunctuation(after);
            bool beforePunct = IsPunctuation(before);
            bool leftFlanking = !afterSpace && (!afterPunct || beforeSpace || beforePunct);
            bool rightFlanking = !beforeSpace && (!beforePunct || afterSpace || afterPunct);
            bool canOpen;
            bool canClose;
            if (c == '_')
            {
                canOpen = leftFlanking && (!rightFlanking || beforePunct);
                canClose = rightFlanking && (!leftFlanking || afterPunct);
            }
            else
            {
                canOpen = leftFlanking;
                canClose = rightFlanking;
            }

            FlushText();
            Node node = Append(new Node { Text = new string(c, count) });
            if (canOpen || canClose)
            {
                var delimiter = new Delimiter
                {
                    Node = node, Char = c, Count = count, Original = count, CanOpen = canOpen, CanClose = canClose,
                    Prev = _delimiters,
                };
                if (_delimiters is not null)
                {
                    _delimiters.Next = delimiter;
                }

                _delimiters = delimiter;
            }

            return end;
        }

        private void RemoveDelimiter(Delimiter delimiter)
        {
            if (delimiter.Prev is not null)
            {
                delimiter.Prev.Next = delimiter.Next;
            }

            if (delimiter.Next is null)
            {
                _delimiters = delimiter.Prev;
            }
            else
            {
                delimiter.Next.Prev = delimiter.Prev;
            }
        }

        private static int BottomKey(Delimiter closer) => closer.Char switch
        {
            '~' => 100 + closer.Original,
            '_' => (closer.CanOpen ? 3 : 0) + closer.Original % 3,
            _ => 10 + (closer.CanOpen ? 3 : 0) + closer.Original % 3,
        };

        /// <summary>commonmark.js <c>processEmphasis</c>, with GFM strikethrough: openers of the same length.</summary>
        private void ProcessEmphasis(Delimiter? stackBottom)
        {
            var bottoms = new Dictionary<int, Delimiter?>();
            Delimiter? closer = _delimiters;
            while (closer is not null && !ReferenceEquals(closer.Prev, stackBottom))
            {
                Steps++;
                closer = closer.Prev;
            }

            while (closer is not null)
            {
                Steps++;
                if (!closer.CanClose)
                {
                    closer = closer.Next;
                    continue;
                }

                int key = BottomKey(closer);
                Delimiter? bottom = bottoms.TryGetValue(key, out Delimiter? b) ? b : stackBottom;
                Delimiter? opener = closer.Prev;
                bool found = false;
                while (opener is not null && !ReferenceEquals(opener, stackBottom) && !ReferenceEquals(opener, bottom))
                {
                    Steps++;
                    bool oddMatch = closer.Char != '~' && (closer.CanOpen || opener.CanClose)
                        && closer.Original % 3 != 0 && (opener.Original + closer.Original) % 3 == 0;
                    if (opener.Char == closer.Char && opener.CanOpen && !oddMatch
                        && (closer.Char != '~' || opener.Count == closer.Count))
                    {
                        found = true;
                        break;
                    }

                    opener = opener.Prev;
                }

                Delimiter oldCloser = closer;
                if (found)
                {
                    int use = closer.Char == '~' ? closer.Count : closer.Count >= 2 && opener!.Count >= 2 ? 2 : 1;
                    opener!.Count -= use;
                    closer.Count -= use;
                    opener.Node.DelimiterLeft = opener.Count;
                    closer.Node.DelimiterLeft = closer.Count;
                    ChatInlineStyle style = closer.Char == '~' ? ChatInlineStyle.Strikethrough
                        : use == 1 ? ChatInlineStyle.Emphasis : ChatInlineStyle.Strong;
                    Wrap(opener.Node, closer.Node, new Node { IsContainer = true, Style = style });

                    // The delimiters between them are now text inside the span.
                    opener.Next = closer;
                    closer.Prev = opener;

                    if (opener.Count == 0)
                    {
                        Unlink(opener.Node);
                        RemoveDelimiter(opener);
                    }

                    if (closer.Count == 0)
                    {
                        Delimiter? next = closer.Next;
                        Unlink(closer.Node);
                        RemoveDelimiter(closer);
                        closer = next;
                    }
                }
                else
                {
                    closer = closer.Next;
                    bottoms[key] = oldCloser.Prev;
                    if (!oldCloser.CanOpen)
                    {
                        RemoveDelimiter(oldCloser);
                    }
                }
            }

            while (_delimiters is not null && !ReferenceEquals(_delimiters, stackBottom))
            {
                Steps++;
                RemoveDelimiter(_delimiters);
            }
        }

        // ---- Links -----------------------------------------------------------

        private void PushBracket(int pos, string marker, bool image)
        {
            FlushText();
            Node node = Append(new Node { Text = marker });
            _brackets = new Bracket { Node = node, PrevDelimiter = _delimiters, Image = image, Order = _bracketOrder++, Prev = _brackets };
        }

        private int CloseBracket(int pos)
        {
            Bracket? opener = _brackets;
            if (opener is null)
            {
                _pending.Append(']');
                return pos + 1;
            }

            // No links inside links: a link deactivates every link bracket opened before it.
            if (!opener.Image && opener.Order <= _linkFloor)
            {
                _brackets = opener.Prev;
                _pending.Append(']');
                return pos + 1;
            }

            if (!TryInlineLinkTail(pos + 1, out int end, out string? href))
            {
                _brackets = opener.Prev;
                _pending.Append(']');
                return pos + 1;
            }

            FlushText();
            ProcessEmphasis(opener.PrevDelimiter);
            var container = new Node
            {
                IsContainer = true,
                // An image is its alt text, never a link (the Mac draws no link for it).
                IsLink = !opener.Image,
                Link = opener.Image ? null : WebLink(NormalizeHref(href!)),
            };
            Wrap(opener.Node, null, container);
            Unlink(opener.Node);
            _brackets = opener.Prev;
            if (!opener.Image)
            {
                _linkFloor = _bracketOrder - 1;
            }

            return end;
        }

        private void BuildDestinationTables()
        {
            int n = _text.Length;
            _escaped = new bool[n];
            _depth = new int[n + 1];
            _nextSpace = new int[n + 1];
            _nextLower = new int[n + 1];
            for (int i = 0; i < n; i++)
            {
                Steps++;
                if (_text[i] == '\\' && !_escaped[i] && i + 1 < n && IsAsciiPunctuation(_text[i + 1]))
                {
                    _escaped[i + 1] = true;
                }

                int delta = _escaped[i] ? 0 : _text[i] == '(' ? 1 : _text[i] == ')' ? -1 : 0;
                _depth[i + 1] = _depth[i] + delta;
            }

            _nextSpace[n] = n;
            for (int i = n - 1; i >= 0; i--)
            {
                Steps++;
                _nextSpace[i] = _text[i] <= ' ' ? i : _nextSpace[i + 1];
            }

            // nextLower[k]: the first k' > k with depth[k'] < depth[k] (a
            // monotonic stack), so a destination starting at k closes at the
            // ')' just before it.
            var stack = new Stack<int>();
            for (int k = n; k >= 0; k--)
            {
                while (stack.Count > 0 && _depth[stack.Peek()] >= _depth[k])
                {
                    Steps++;
                    stack.Pop();
                }

                _nextLower[k] = stack.Count > 0 ? stack.Peek() : -1;
                stack.Push(k);
                Steps++;
            }
        }

        private int SkipSpaces(int i)
        {
            bool newline = false;
            while (i < _text.Length && (_text[i] == ' ' || _text[i] == '\t' || (_text[i] == '\n' && !newline)))
            {
                Steps++;
                newline |= _text[i] == '\n';
                i++;
            }

            return i;
        }

        /// <summary><c>(destination "title")</c> after a <c>]</c>.</summary>
        private bool TryInlineLinkTail(int pos, out int end, out string? href)
        {
            end = pos;
            href = null;
            if (pos >= _text.Length || _text[pos] != '(')
            {
                return false;
            }

            if (_escaped is null)
            {
                BuildDestinationTables();
            }

            int i = SkipSpaces(pos + 1);
            if (i >= _text.Length)
            {
                return false;
            }

            int destEnd;
            if (_text[i] == '<')
            {
                int j = i + 1;
                while (j < _text.Length && _text[j] != '>' && _text[j] != '<' && _text[j] != '\n')
                {
                    Steps++;
                    j += _text[j] == '\\' && j + 1 < _text.Length && IsAsciiPunctuation(_text[j + 1]) ? 2 : 1;
                }

                if (j >= _text.Length || _text[j] != '>')
                {
                    return false;
                }

                href = Unescape(i + 1, j);
                destEnd = j + 1;
            }
            else
            {
                int close = _nextLower![i] - 1;
                int space = _nextSpace![i];
                if (close >= 0 && close < space)
                {
                    href = Unescape(i, close);
                    destEnd = close;
                }
                else if (space > i && _depth![space] == _depth[i])
                {
                    href = Unescape(i, space);
                    destEnd = space;
                }
                else
                {
                    return false;
                }
            }

            int k = SkipSpaces(destEnd);
            if (k < _text.Length && k > destEnd && _text[k] is '"' or '\'' or '(')
            {
                char closer = _text[k] == '(' ? ')' : _text[k];
                int t = k + 1;
                while (t < _text.Length && !(_text[t] == closer && !_escaped![t]))
                {
                    Steps++;
                    if (_text[k] == '(' && _text[t] == '(' && !_escaped![t])
                    {
                        return false;
                    }

                    t++;
                }

                if (t >= _text.Length)
                {
                    return false;
                }

                k = SkipSpaces(t + 1);
            }

            if (k >= _text.Length || _text[k] != ')')
            {
                return false;
            }

            end = k + 1;
            return true;
        }

        /// <summary>A destination's characters: escapes resolved and entities decoded, as cmark reads them.</summary>
        private string Unescape(int start, int end)
        {
            var builder = new StringBuilder(end - start);
            int i = start;
            while (i < end)
            {
                Steps++;
                char c = _text[i];
                if (c == '\\' && i + 1 < end && IsAsciiPunctuation(_text[i + 1]))
                {
                    builder.Append(_text[i + 1]);
                    i += 2;
                }
                else if (c == '&' && EntityEnd(i) is int entityEnd && entityEnd > 0 && entityEnd <= end)
                {
                    builder.Append(WebUtility.HtmlDecode(_text.Substring(i, entityEnd - i)));
                    i = entityEnd;
                }
                else
                {
                    builder.Append(c);
                    i++;
                }
            }

            return builder.ToString();
        }

        private void AppendLink(string text, string href)
        {
            FlushText();
            var container = new Node { IsContainer = true, IsLink = true, Link = WebLink(NormalizeHref(href)) };
            var child = new Node { Text = text };
            container.First = child;
            container.Last = child;
            Append(container);
        }

        /// <summary><c>&lt;scheme:...&gt;</c> and <c>&lt;user@host&gt;</c>; anything else is a <c>&lt;</c>.</summary>
        private int AngleAutolink(int pos)
        {
            int j = pos + 1;
            while (j < _text.Length && _text[j] != '>' && _text[j] != '<' && _text[j] > ' ')
            {
                Steps++;
                j++;
            }

            if (j < _text.Length && _text[j] == '>' && j > pos + 1)
            {
                string inner = _text.Substring(pos + 1, j - pos - 1);
                if (IsUriAutolink(inner))
                {
                    AppendLink(inner, inner);
                    return j + 1;
                }

                if (IsEmailAutolink(inner))
                {
                    // A mailto: link on the Mac; not a web link, so its words.
                    _pending.Append(inner);
                    return j + 1;
                }
            }

            _pending.Append('<');
            return pos + 1;
        }

        private static bool IsUriAutolink(string inner)
        {
            int colon = inner.IndexOf(':', StringComparison.Ordinal);
            if (colon < 2 || colon > 32 || !char.IsAsciiLetter(inner[0]))
            {
                return false;
            }

            for (int i = 1; i < colon; i++)
            {
                if (!(char.IsAsciiLetterOrDigit(inner[i]) || inner[i] is '+' or '.' or '-'))
                {
                    return false;
                }
            }

            return true;
        }

        private static bool IsEmailAutolink(string inner)
        {
            int at = inner.IndexOf('@', StringComparison.Ordinal);
            if (at < 1 || at == inner.Length - 1)
            {
                return false;
            }

            for (int i = 0; i < at; i++)
            {
                if (!(char.IsAsciiLetterOrDigit(inner[i]) || ".!#$%&'*+/=?^_`{|}~-".IndexOf(inner[i]) >= 0))
                {
                    return false;
                }
            }

            foreach (string label in inner[(at + 1)..].Split('.'))
            {
                if (label.Length is 0 or > 63 || label[0] == '-' || label[^1] == '-')
                {
                    return false;
                }

                foreach (char c in label)
                {
                    if (!(char.IsAsciiLetterOrDigit(c) || c == '-'))
                    {
                        return false;
                    }
                }
            }

            return true;
        }

        /// <summary>
        /// The GFM extended autolink at <paramref name="pos"/>: <c>www.</c>
        /// after a space, the start or one of <c>*_~(</c>; a scheme
        /// (<c>http</c>, <c>https</c>, <c>ftp</c>, any case) not preceded by a
        /// letter. Never inside brackets (cmark-gfm's in-bracket check: the
        /// probe left <c>[x https://x.com/a] tail</c> as text).
        /// </summary>
        private int ExtendedAutolink(int pos)
        {
            if (_brackets is null && MatchExtendedAutolink(pos) is (int end, string href))
            {
                AppendLink(_text.Substring(pos, end - pos), href);
                return end;
            }

            _pending.Append(_text[pos]);
            return pos + 1;
        }

        private (int End, string Href)? MatchExtendedAutolink(int pos)
        {
            char before = pos == 0 ? '\n' : _text[pos - 1];
            int domainStart;
            bool www;
            if (_text[pos] == 'w')
            {
                if (string.CompareOrdinal(_text, pos, "www.", 0, 4) != 0
                    || !(char.IsWhiteSpace(before) || before is '*' or '_' or '~' or '('))
                {
                    return null;
                }

                www = true;
                domainStart = pos;
            }
            else
            {
                if (char.IsAsciiLetter(before))
                {
                    return null;
                }

                int scheme = StartsWithIgnoreCase(pos, "https://") ? 8
                    : StartsWithIgnoreCase(pos, "http://") ? 7
                    : StartsWithIgnoreCase(pos, "ftp://") ? 6
                    : 0;
                if (scheme == 0)
                {
                    return null;
                }

                www = false;
                domainStart = pos + scheme;
            }

            int domainEnd = domainStart;
            while (domainEnd < _text.Length && (char.IsAsciiLetterOrDigit(_text[domainEnd]) || _text[domainEnd] is '-' or '_' or '.'))
            {
                Steps++;
                domainEnd++;
            }

            if (!ValidDomain(domainStart, domainEnd, www))
            {
                return null;
            }

            int i = domainEnd;
            if (i < _text.Length && _text[i] == ':' && i + 1 < _text.Length && _text[i + 1] > ' ')
            {
                // A port: digits only ("https://x.com:abc" stays text).
                int digits = i + 1;
                while (digits < _text.Length && char.IsAsciiDigit(_text[digits]))
                {
                    Steps++;
                    digits++;
                }

                if (digits == i + 1)
                {
                    return null;
                }

                i = digits;
            }

            while (i < _text.Length && _text[i] > ' ' && _text[i] != '<' && !char.IsWhiteSpace(_text[i]))
            {
                Steps++;
                i++;
            }

            int end = TrimAutolink(pos, domainEnd, i);
            string text = _text.Substring(pos, end - pos);
            return (end, www ? "http://" + text : text);
        }

        private bool StartsWithIgnoreCase(int pos, string prefix) =>
            pos + prefix.Length <= _text.Length
            && string.Compare(_text, pos, prefix, 0, prefix.Length, StringComparison.OrdinalIgnoreCase) == 0;

        /// <summary>
        /// cmark-gfm's <c>check_domain</c>, as the probe showed it: an
        /// alphanumeric first character, no empty label (a final dot is
        /// trailing punctuation), no underscore in the last two labels, and
        /// for <c>www.</c> a label after it.
        /// </summary>
        private bool ValidDomain(int start, int end, bool www)
        {
            if (end > start && _text[end - 1] == '.')
            {
                end--;
            }

            if (end <= start || !char.IsAsciiLetterOrDigit(_text[start]))
            {
                return false;
            }

            string[] labels = _text.Substring(start, end - start).Split('.');
            if (www && labels.Length < 2)
            {
                return false;
            }

            for (int i = 0; i < labels.Length; i++)
            {
                if (labels[i].Length == 0 || (i >= labels.Length - 2 && labels[i].Contains('_', StringComparison.Ordinal)))
                {
                    return false;
                }
            }

            return true;
        }

        /// <summary>GFM's trailing rules: <c>?!.,:*_~</c> off the end, an unmatched <c>)</c>, an entity-shaped <c>&amp;x;</c>.</summary>
        private int TrimAutolink(int start, int domainEnd, int end)
        {
            int open = 0;
            int close = 0;
            for (int i = start; i < end; i++)
            {
                Steps++;
                if (_text[i] == '(')
                {
                    open++;
                }
                else if (_text[i] == ')')
                {
                    close++;
                }
            }

            while (end > start)
            {
                Steps++;
                char last = _text[end - 1];
                if (last is '?' or '!' or '.' or ',' or ':' or '*' or '_' or '~')
                {
                    end--;
                }
                else if (last == ')' && close > open)
                {
                    close--;
                    end--;
                }
                else if (last == ';')
                {
                    int amp = end - 2;
                    while (amp > start && char.IsAsciiLetterOrDigit(_text[amp]))
                    {
                        Steps++;
                        amp--;
                    }

                    if (amp >= start && amp < end - 2 && _text[amp] == '&')
                    {
                        end = amp;
                    }
                    else
                    {
                        break;
                    }
                }
                else
                {
                    break;
                }
            }

            // Never into the domain, which was valid: at most its final dot goes.
            int floor = _text[domainEnd - 1] == '.' ? domainEnd - 1 : domainEnd;
            return Math.Max(end, floor);
        }

        // ---- Output ------------------------------------------------------------

        private IReadOnlyList<ChatInline> Flatten()
        {
            var spans = new List<ChatInline>();
            var builder = new StringBuilder();
            ChatInlineStyle runStyle = ChatInlineStyle.None;
            Uri? runLink = null;

            void Emit(string text, ChatInlineStyle style, Uri? link)
            {
                if (text.Length == 0)
                {
                    return;
                }

                if (builder.Length > 0 && (style != runStyle || !ReferenceEquals(link, runLink)))
                {
                    spans.Add(new ChatInline(builder.ToString(), runStyle, runLink));
                    builder.Clear();
                }

                runStyle = style;
                runLink = link;
                builder.Append(text);
            }

            var stack = new Stack<(Node? Next, ChatInlineStyle Style, Uri? Link, bool InLink)>();
            Node? current = _head.Next;
            ChatInlineStyle style = ChatInlineStyle.None;
            Uri? link = null;
            bool inLink = false;
            while (true)
            {
                Steps++;
                if (current is null)
                {
                    if (stack.Count == 0)
                    {
                        break;
                    }

                    (current, style, link, inLink) = stack.Pop();
                    continue;
                }

                if (!current.IsContainer)
                {
                    string text = current.DelimiterLeft >= 0 ? current.Text[..current.DelimiterLeft] : current.Text;
                    Emit(text, style | current.Style, link);
                    current = current.Next;
                    continue;
                }

                stack.Push((current.Next, style, link, inLink));
                style |= current.Style;
                if (current.IsLink && !inLink)
                {
                    // The outer link wins: a link's words are never a second link.
                    link = current.Link;
                    inLink = true;
                }

                current = current.First;
            }

            if (builder.Length > 0)
            {
                spans.Add(new ChatInline(builder.ToString(), runStyle, runLink));
            }

            return spans;
        }
    }
}
