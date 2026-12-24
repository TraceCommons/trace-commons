using System;

namespace TraceCommons.Interop.Tests;

/// <summary>
/// The interop tests load the native library for the host running the tests.
/// Its device noun is fixed at compile time in contributor-platform/src/words.rs.
/// Keep Windows fixture text exact and adapt only that noun on macOS.
/// </summary>
internal static class NativeCopyExpectation
{
    internal static string ForHost(string windowsText) => OperatingSystem.IsMacOS()
        ? windowsText.Replace("this computer", "this Mac", StringComparison.Ordinal)
                     .Replace("This computer", "This Mac", StringComparison.Ordinal)
        : windowsText;
}
