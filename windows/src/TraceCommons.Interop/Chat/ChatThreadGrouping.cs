using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;

namespace TraceCommons.Interop.Chat;

/// <summary>The sidebar's groups, in order (<c>ChatThreadGrouping.Bucket</c>, ChatModels.swift:696-704).</summary>
public enum ChatThreadBucket
{
    Pinned,
    Today,
    Yesterday,
    Previous7Days,
    Older,
}

/// <summary>One sidebar group: never empty.</summary>
public sealed record ChatThreadSection(ChatThreadBucket Bucket, IReadOnlyList<ChatThreadSummary> Threads);

/// <summary>
/// The sidebar's grouping and search (<c>ChatThreadGrouping.group</c>,
/// ChatModels.swift:720-768): a case-insensitive match on title or model id
/// (<c>localizedCaseInsensitiveContains</c>: case folded, accents kept),
/// then Pinned, Today, Yesterday, Previous 7 days and Older by
/// <c>updated_at</c> in the local calendar, each newest first and ties by id.
/// </summary>
public static class ChatThreadGrouping
{
    public static IReadOnlyList<ChatThreadSection> Group(
        IReadOnlyList<ChatThreadSummary> threads, string query, DateTimeOffset now, TimeZoneInfo zone, CultureInfo? culture = null)
    {
        ArgumentNullException.ThrowIfNull(threads);
        string needle = Fold((query ?? string.Empty).Trim());
        CompareInfo compare = (culture ?? CultureInfo.CurrentCulture).CompareInfo;
        IEnumerable<ChatThreadSummary> filtered = needle.Length == 0
            ? threads
            : threads.Where(t =>
                compare.IndexOf(Fold(t.Title), needle, CompareOptions.IgnoreCase) >= 0
                || compare.IndexOf(Fold(t.ModelId), needle, CompareOptions.IgnoreCase) >= 0);

        Bounds bounds = DayBounds(now, zone);
        var buckets = new Dictionary<ChatThreadBucket, List<ChatThreadSummary>>();
        foreach (ChatThreadSummary thread in filtered)
        {
            ChatThreadBucket bucket = thread.Pinned ? ChatThreadBucket.Pinned : Recency(thread.UpdatedAt, bounds);
            if (!buckets.TryGetValue(bucket, out List<ChatThreadSummary>? list))
            {
                buckets[bucket] = list = new List<ChatThreadSummary>();
            }

            list.Add(thread);
        }

        return Enum.GetValues<ChatThreadBucket>()
            .Where(b => buckets.ContainsKey(b))
            .Select(b => new ChatThreadSection(b, NewestFirst(buckets[b]).ToList()))
            .ToList();
    }

    /// <summary>
    /// The one full case folding .NET's ignore-case comparison lacks and
    /// Foundation's has: sharp s matches "ss" (probed: "Straße" contains
    /// "STRASSE" in Swift).
    /// </summary>
    private static string Fold(string text) =>
        text.Replace("\u00DF", "ss", StringComparison.Ordinal).Replace("\u1E9E", "ss", StringComparison.Ordinal);

    /// <summary>Newest <c>updated_at</c> first; ties by id, ordinal (<c>lhs.id &lt; rhs.id</c>).</summary>
    public static IEnumerable<ChatThreadSummary> NewestFirst(IEnumerable<ChatThreadSummary> threads) =>
        threads.OrderByDescending(t => t.UpdatedAt).ThenBy(t => t.Id, StringComparer.Ordinal);

    /// <summary>The start of today, yesterday and seven days ago, in <paramref name="zone"/>.</summary>
    public readonly record struct Bounds(DateTimeOffset Today, DateTimeOffset Yesterday, DateTimeOffset Previous7Days);

    /// <summary>
    /// <c>calendar.startOfDay(for: now)</c> and the days one and seven before
    /// it (ChatModels.swift:737-739), counted in local dates so a day across a
    /// clock change is still one day.
    /// </summary>
    public static Bounds DayBounds(DateTimeOffset now, TimeZoneInfo zone)
    {
        ArgumentNullException.ThrowIfNull(zone);
        DateTime today = TimeZoneInfo.ConvertTime(now, zone).Date;
        return new Bounds(StartOfDay(today, zone), StartOfDay(today.AddDays(-1), zone), StartOfDay(today.AddDays(-7), zone));
    }

    /// <summary>The recency bucket of an instant: never Pinned.</summary>
    public static ChatThreadBucket Recency(DateTimeOffset updatedAt, Bounds bounds) =>
        updatedAt >= bounds.Today ? ChatThreadBucket.Today
        : updatedAt >= bounds.Yesterday ? ChatThreadBucket.Yesterday
        : updatedAt >= bounds.Previous7Days ? ChatThreadBucket.Previous7Days
        : ChatThreadBucket.Older;

    private static DateTimeOffset StartOfDay(DateTime localDate, TimeZoneInfo zone)
    {
        // A zone that skips midnight starts the day at the first instant
        // that exists, as Foundation's startOfDay does.
        DateTime start = DateTime.SpecifyKind(localDate, DateTimeKind.Unspecified);
        while (zone.IsInvalidTime(start))
        {
            start = start.AddMinutes(30);
        }

        return new DateTimeOffset(start, zone.GetUtcOffset(start));
    }
}
