using System.Linq;
using TraceCommons.Interop.Shell;
using Xunit;

namespace TraceCommons.Interop.Tests;

/// <summary>
/// The Chat sidebar draws the NEAR AI wordmark from the generated path data
/// (NearWordmark.g.cs, from GlassNearWordmark.swift). Every path must parse,
/// or the header draws a broken mark; the box and the blue are the Swift's.
/// </summary>
public class NearWordmarkTests
{
    [Fact]
    public void WordmarkPathsParseInTheSwiftBoxAndBlue()
    {
        // GlassNearWordmark.swift:18 viewBox 730 by 138; :21 brandBlue 0x0091FD.
        Assert.Equal(new LayoutRect(0, 0, 730, 138), NearWordmark.ViewBox);
        Assert.Equal(0xFF0091FDU, NearWordmark.BrandBlue);
        Assert.Equal(4, NearWordmark.Near.Count);
        Assert.Equal(2, NearWordmark.Ai.Count);
        foreach (string data in NearWordmark.Near.Concat(NearWordmark.Ai))
        {
            var steps = SvgPathData.Parse(data);
            Assert.NotNull(steps);
            Assert.NotEmpty(steps!);
        }
    }
}
