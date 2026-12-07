using System;
using System.Collections.Generic;
using System.Linq;
using TraceCommons.Interop.Chat;
using Xunit;

namespace TraceCommons.Interop.Tests.Chat;

/// <summary>
/// The prose of a reply, pinned to the Mac. Every expected value below was
/// printed by a Swift probe that ran Foundation's
/// <c>AttributedString(markdown:, options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace))</c>
/// on macOS 27.2 -- the call ChatThreadView.swift:306-309 makes -- and
/// listed each run's text, <c>link</c> and <c>inlinePresentationIntent</c>
/// raw value (emphasized 1, stronglyEmphasized 2, code 4, strikethrough 32).
/// The one rule of the port's own is the owner's (2026-12-06): a run is a
/// link only for an absolute http or https address; where the Mac links any
/// other address, the expected run is the same words with no link.
/// </summary>
/// <remarks>
/// Notation: runs joined by <c>|</c>; <c>#n</c> is the style, <c>@url</c> the link.
/// </remarks>
public sealed class ChatInlineMarkdownTests
{
    private static string Render(IEnumerable<ChatInline> runs) => string.Join("|", runs.Select(r =>
        r.Text + (r.Style == ChatInlineStyle.None ? "" : "#" + (int)r.Style) + (r.Link is null ? "" : "@" + r.Link.OriginalString)));

    /// <summary>http and https links, written, angled, bare and www., as the Mac links them.</summary>
    [Theory]
    [InlineData("see [docs](https://example.com/a?b=1) now", "see |docs@https://example.com/a?b=1| now")]
    [InlineData("[h](http://x.org)", "h@http://x.org")]
    [InlineData("[HTTP](HTTPS://UP.example)", "HTTP@HTTPS://UP.example")]
    [InlineData("<https://auto.example>", "https://auto.example@https://auto.example")]
    [InlineData("bare https://bare.example here", "bare |https://bare.example@https://bare.example| here")]
    [InlineData("visit www.example.com today", "visit |www.example.com@http://www.example.com| today")]
    [InlineData("[a](<https://e.com/x y>)", "a@https://e.com/x%20y")]
    [InlineData("[a](https://e.com \"title\")", "a@https://e.com")]
    [InlineData("[x](https://e.com/a\\)b)", "x@https://e.com/a)b")]
    [InlineData("[x](https://e.com/(p))", "x@https://e.com/(p)")]
    [InlineData("[a](https://e.com/x>y)", "a@https://e.com/x%3Ey")]
    [InlineData("[a](https://e.com/é)", "a@https://e.com/%C3%A9")]
    [InlineData("[link](https://e.com)trail", "link@https://e.com|trail")]
    [InlineData("end https://e.com/a.", "end |https://e.com/a@https://e.com/a|.")]
    [InlineData("(https://e.com/p)", "(|https://e.com/p@https://e.com/p|)")]
    [InlineData("x https://e.com/foo) y", "x |https://e.com/foo@https://e.com/foo|) y")]
    [InlineData("https://x.com/a))", "https://x.com/a@https://x.com/a|))")]
    [InlineData("https://x.com/(a)", "https://x.com/(a)@https://x.com/(a)")]
    [InlineData("https://e.com/&lt;", "https://e.com/@https://e.com/|<")]
    [InlineData("https://x.com/a]b", "https://x.com/a]b@https://x.com/a%5Db")]
    [InlineData("https://x.com/a`b` c", "https://x.com/a`b`@https://x.com/a%60b%60| c")]
    [InlineData("https://x.com/a<b", "https://x.com/a@https://x.com/a|<b")]
    [InlineData("https://x.com/a*b*", "https://x.com/a*b@https://x.com/a*b|*")]
    [InlineData("http://localhost:8080/p", "http://localhost:8080/p@http://localhost:8080/p")]
    [InlineData("https://e", "https://e@https://e")]
    [InlineData("www.x", "www.x@http://www.x")]
    [InlineData("[see https://x.com/a](https://y.com)", "see https://x.com/a@https://y.com")]
    [InlineData("[unclosed](https://e.com", "[unclosed](|https://e.com@https://e.com")]
    [InlineData("[a] (https://e.com)", "[a] (|https://e.com@https://e.com|)")]
    [InlineData("[nest [inner](https://i.com)](https://o.com)", "[nest |inner@https://i.com|](|https://o.com@https://o.com|)")]
    public void WebLinksAreLinks(string markdown, string expected)
    {
        Assert.Equal(expected, Render(ChatInlineMarkdown.Parse(markdown)));
    }

    /// <summary>
    /// Every other address the Mac links (javascript:, file:, mailto:,
    /// relative, empty, ftp, e-mail) is its words with no link; text the Mac
    /// leaves as source (a malformed destination, an uppercase WWW, a bad
    /// domain) stays source.
    /// </summary>
    [Theory]
    [InlineData("[js](javascript:alert(1))", "js")]
    [InlineData("<javascript:alert(1)>", "javascript:alert(1)")]
    [InlineData("[f](file:///etc/passwd)", "f")]
    [InlineData("[rel](/relative/path)", "rel")]
    [InlineData("[mail](mailto:a@b.c)", "mail")]
    [InlineData("<mailto:a@b.c>", "mailto:a@b.c")]
    [InlineData("mail a@b.co now", "mail a@b.co now")]
    [InlineData("ftp://files.example/x", "ftp://files.example/x")]
    [InlineData("[a]()", "a")]
    [InlineData("[a](<>)", "a")]
    [InlineData("![alt](https://img.example/a.png)", "alt")]
    [InlineData("[bad](ht tp://x)", "[bad](ht tp://x)")]
    [InlineData("[x https://x.com/a] tail", "[x https://x.com/a] tail")]
    [InlineData("xhttps://x.com", "xhttps://x.com")]
    [InlineData("WWW.X.COM", "WWW.X.COM")]
    [InlineData("www.", "www.")]
    [InlineData("http://", "http://")]
    [InlineData("https://x_y.com/a", "https://x_y.com/a")]
    [InlineData("https://-x.com", "https://-x.com")]
    [InlineData("https://x.com:abc", "https://x.com:abc")]
    [InlineData("[a]", "[a]")]
    [InlineData("[a][b]", "[a][b]")]
    [InlineData("[](https://empty.com)", "")]
    public void OtherAddressesAreText(string markdown, string expected)
    {
        IReadOnlyList<ChatInline> runs = ChatInlineMarkdown.Parse(markdown);
        Assert.Equal(expected, Render(runs));
        Assert.All(runs, r => Assert.Null(r.Link));
    }

    /// <summary>Emphasis, strong, code and strikethrough, nested and unclosed, as the Mac styles them.</summary>
    [Theory]
    [InlineData("**bold *it* x**", "bold #2|it#3| x#2")]
    [InlineData("*a **b** c*", "a #1|b#3| c#1")]
    [InlineData("***both***", "both#3")]
    [InlineData("**a*b**", "a*b#2")]
    [InlineData("__under__ _em_ snake_case_word", "under#2| |em#1| snake_case_word")]
    [InlineData("foo*bar*", "foo|bar#1")]
    [InlineData("_a_b", "_a_b")]
    [InlineData("foo_bar_", "foo_bar_")]
    [InlineData("*unclosed", "*unclosed")]
    [InlineData("**unclosed", "**unclosed")]
    [InlineData("* spaced *", "* spaced *")]
    [InlineData("* a*", "* a*")]
    [InlineData("**", "**")]
    [InlineData("`code **not bold**`", "code **not bold**#4")]
    [InlineData("`` a`b ``", "a`b#4")]
    [InlineData("`unclosed code", "`unclosed code")]
    [InlineData("`https://x.com/a`", "https://x.com/a#4")]
    [InlineData("~~strike~~", "strike#32")]
    [InlineData("a ~one~ b", "a |one#32| b")]
    [InlineData("~~a ~~", "~~a ~~")]
    [InlineData("*https://e.com*", "https://e.com#1@https://e.com")]
    [InlineData("**https://x.com**", "https://x.com#2@https://x.com")]
    [InlineData("~~https://x.com~~", "https://x.com#32@https://x.com")]
    [InlineData("*see [x](https://e.com)*", "see #1|x#1@https://e.com")]
    public void InlineStylesFollowTheMac(string markdown, string expected)
    {
        Assert.Equal(expected, Render(ChatInlineMarkdown.Parse(markdown)));
    }

    /// <summary>Escapes, entities, hard breaks, whitespace and HTML, as the Mac's text.</summary>
    [Theory]
    [InlineData("a\\*not\\* b", "a*not* b")]
    [InlineData("\\[not\\](link)", "[not](link)")]
    [InlineData("\\", "\\")]
    [InlineData("a\\\nb", "a\nb")]
    [InlineData("line1\nline2\n\n  spaced", "line1\nline2\n\n  spaced")]
    [InlineData("line  \nbreak", "line  \nbreak")]
    [InlineData("a &amp; b &copy; &#65;", "a & b © A")]
    [InlineData("<b>html</b>", "<b>html</b>")]
    [InlineData("# heading not", "# heading not")]
    [InlineData("- list item", "- list item")]
    public void TextIsTheMacsText(string markdown, string expected)
    {
        Assert.Equal(expected, Render(ChatInlineMarkdown.Parse(markdown)));
    }

    /// <summary>The owner's rule itself: only an absolute http or https address with a host opens.</summary>
    [Theory]
    [InlineData("https://example.com/a", true)]
    [InlineData("http://example.com", true)]
    [InlineData("HTTPS://EXAMPLE.COM", true)]
    [InlineData("javascript:alert(1)", false)]
    [InlineData("JavaScript:alert(1)", false)]
    [InlineData("file:///etc/passwd", false)]
    [InlineData("/relative/path", false)]
    [InlineData("relative/path", false)]
    [InlineData("mailto:a@b.c", false)]
    [InlineData("ftp://files.example/x", false)]
    [InlineData("data:text/html,<script>", false)]
    [InlineData("https://", false)]
    [InlineData("", false)]
    [InlineData(null, false)]
    public void OnlyWebAddressesOpen(string? href, bool opens)
    {
        Assert.Equal(opens, ChatInlineMarkdown.WebLink(href) is not null);
    }

    /// <summary>
    /// Pathological replies take a number of steps linear in their length:
    /// unclosed and nested markers, brackets, backticks, link openers and
    /// angle brackets, 200,000 characters each. The bound is counted, not
    /// timed, so it does not flake under load.
    /// </summary>
    [Theory]
    [InlineData("[")]
    [InlineData("]")]
    [InlineData("*a")]
    [InlineData("_a ")]
    [InlineData("*_")]
    [InlineData("*a a_ ")]
    [InlineData("**a ")]
    [InlineData("~")]
    [InlineData("`")]
    [InlineData("``a`")]
    [InlineData("[a](")]
    [InlineData("[a](b \"")]
    [InlineData("[a](((")]
    [InlineData("](")]
    [InlineData("<a:")]
    [InlineData("<")]
    [InlineData("![")]
    [InlineData("&#")]
    [InlineData("(https://x.co/")]
    [InlineData("www.a.b ")]
    public void PathologicalRepliesTakeLinearSteps(string unit)
    {
        string text = string.Concat(Enumerable.Repeat(unit, 200_000 / unit.Length));
        ChatInlineMarkdown.Parse(text, out long steps);
        Assert.True(steps <= 20L * text.Length, $"{unit}: {steps} steps for {text.Length} characters");
    }

    /// <summary>
    /// Nested markers and brackets, deep: no recursion, linear steps, and the
    /// Mac's runs. The probe printed, at depth 3,
    /// <c>[[[a](https://e.com)](https://e.com)](https://e.com)</c> as
    /// <c>[[</c>, <c>a</c> linked, <c>](https://e.com)](</c>, the bare
    /// address linked, <c>)</c> (only the innermost bracket is a link, and the
    /// last address autolinks once no bracket is open); six and five stars
    /// round <c>x</c> as strong (2) and strong emphasis (3).
    /// </summary>
    [Theory]
    [InlineData(3)]
    [InlineData(50_000)]
    public void DeepNestingIsTheMacsAndLinear(int depth)
    {
        const string url = "https://e.com";
        string links = new string('[', depth) + "a" + string.Concat(Enumerable.Repeat("](" + url + ")", depth));
        string expected = new string('[', depth - 1) + "|a@" + url + "|"
            + string.Concat(Enumerable.Repeat("](" + url + ")", depth - 2)) + "](|" + url + "@" + url + "|)";
        Assert.Equal(expected, Render(ChatInlineMarkdown.Parse(links, out long steps)));
        Assert.True(steps <= 20L * links.Length, $"{steps} steps");

        foreach ((int stars, string style) in new[] { (2 * depth, "#2"), (2 * depth - 1, "#3") })
        {
            string text = new string('*', stars) + "x" + new string('*', stars);
            Assert.Equal("x" + style, Render(ChatInlineMarkdown.Parse(text, out steps)));
            Assert.True(steps <= 20L * text.Length, $"{steps} steps");
        }
    }
}
