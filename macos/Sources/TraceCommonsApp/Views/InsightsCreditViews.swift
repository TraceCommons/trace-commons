import SwiftUI
import TCDesign
import TCShellCore

/// Details' drill-down (product owner, 2026-10-28): the week on screen by
/// project folder, with Claude Code and Codex usage (traces and tokens,
/// from the counter pass's rows) beside NEAR AI spend (the NEAR AI
/// ledger's own charge, from `near_ai_credit`, never a list price); and
/// Claude, Codex and NEAR AI spend by model. By task and By tool were
/// removed (owner, 2026-10-29). Folder names come from this Mac's own
/// folder list and stay on it (owner decision 2026-10-28, over D7 for this
/// view). An unknown figure is the core's dash, never zero.
enum InsightsCreditWords {
    enum Dimension: Hashable { case folder, model }

    private static func text(_ key: String, _ copy: [String: String]) -> String { copy[key] ?? "" }

    /// Integer USD micros as dollars to the cent (owner, 2026-10-29), a
    /// charge under a cent keeping `money`'s digit so it never reads as
    /// $0.00 (`InsightsWorkWords.dollars`); `nil` (unknown) is the dash.
    static func amount(_ micros: Int64?, copy: [String: String]) -> String {
        guard let micros, micros >= 0 else { return text("analytics_unavailable", copy) }
        return InsightsWorkWords.dollars(micros)
    }

    /// Integer USD micros as dollars, as the app's other prices are
    /// (`InferenceViews.money`): two to four decimals, so "$0.50", "$1.00"
    /// and "$0.0412". Under a hundredth of a cent, one significant digit,
    /// so a charge is never shown as zero.
    static func money(_ micros: UInt64) -> String {
        let dollars = Decimal(micros) / 1_000_000
        let style = Decimal.FormatStyle.Currency(code: "USD")
        return micros > 0 && micros < 100
            ? dollars.formatted(style.precision(.significantDigits(1)))
            : dollars.formatted(style.precision(.fractionLength(2...4)))
    }

    /// A token figure with its unit, "1.2M tokens"; the dash when unknown.
    static func tokens(_ tokens: Int64?, copy: [String: String]) -> String {
        guard let tokens, tokens >= 0 else { return text("analytics_unavailable", copy) }
        return InsightsOverviewWords.fill(text("analytics_usage_tokens", copy),
                                          ["t": InsightsOverviewWords.figure(UInt64(tokens), copy: copy)])
    }

    /// A window's or group's spend: the exact figure, else the known part
    /// as it is, with no "at least" (owner, 2026-10-29); the dash only when
    /// nothing is known.
    static func spend(_ exact: Int64?, known: Int64?, copy: [String: String]) -> String {
        amount(exact ?? known, copy: copy)
    }

    /// A window's or group's tokens, as `spend` reads its figure.
    static func tokens(_ exact: Int64?, known: Int64?, copy: [String: String]) -> String {
        tokens(exact ?? known, copy: copy)
    }

    /// A NEAR AI window's spend and tokens together, "$4.12 · 1.2M tokens".
    static func spendAndTokens(_ window: DaemonData.InsightsCreditWindow, copy: [String: String]) -> String {
        spend(window.usdMicros, known: window.usdMicrosKnown, copy: copy) + " · "
            + tokens(window.tokens, known: window.tokensKnown, copy: copy)
    }

    /// A group's name: the folder's own label, or the model's; the unknown
    /// group in the words each list already uses.
    static func label(_ key: String?, dimension: Dimension, copy: [String: String]) -> String {
        switch dimension {
        case .folder:
            return key ?? text("analytics_folder_unknown", copy)
        case .model:
            return key ?? text("analytics_unknown_label", copy)
        }
    }

    /// One By model row: Claude's and Codex's at API prices (`work`), then
    /// NEAR AI's at the ledger's charge, by served model.
    struct ModelLine: Equatable, Identifiable {
        let id: String
        let label: String
        let tool: String
        let tokens: String
        let amount: String
    }

    /// Whether By model has anything to show: Claude or Codex spend at API
    /// prices, or NEAR AI spend by model.
    static func showsModels(_ week: DaemonData.InsightsWeek) -> Bool {
        week.work != nil || !(week.nearAiCredit?.week.byModel ?? []).isEmpty
    }

    static func modelLines(_ week: DaemonData.InsightsWeek, copy: [String: String]) -> [ModelLine] {
        let priced = (week.work?.byModel ?? []).map { model in
            ModelLine(id: model.tool + ":" + model.key, label: model.key,
                      tool: InsightsWorkWords.toolName(model.tool, copy: copy),
                      tokens: tokens(model.tokens, copy: copy),
                      amount: InsightsWorkWords.dollars(model.usdMicrosKnown))
        }
        let charged = (week.nearAiCredit?.week.byModel ?? []).map { group in
            ModelLine(id: "near_ai:" + (group.key ?? "\u{0}unknown"),
                      label: label(group.key, dimension: .model, copy: copy),
                      tool: text("analytics_usage_near_ai", copy),
                      tokens: tokens(group.tokens, known: group.tokensKnown, copy: copy),
                      amount: spend(group.usdMicros, known: group.usdMicrosKnown,
                                    copy: copy))
        }
        return priced + charged
    }
}

/// By project: one row per folder, Claude Code and Codex usage beside
/// NEAR AI spend. Kept pure for tests.
enum InsightsProjectRows {
    struct Usage: Equatable {
        /// Traces counted this week.
        let traces: Int
        /// Their tokens; `nil` when any trace's count is unknown.
        let tokens: Int64?
    }

    struct Row: Equatable, Identifiable {
        let id: String
        let label: String
        let claude: Usage?
        let codex: Usage?
        var gemini: Usage? = nil
        var antigravity: Usage? = nil
        /// The NEAR AI amount, or the dash when there was no call or a call
        /// had no charge.
        let nearAi: String
        /// NEAR AI's tokens under its amount, "1.2M tokens"; `nil` with no
        /// NEAR AI call in the folder.
        let nearAiTokens: String?
        /// The known NEAR AI amount, for the order.
        let nearAiMicros: Int64?
        /// Claude and Codex at API prices (product owner, 2026-10-29);
        /// `nil` from a daemon that predates `work`.
        var spend: String? = nil
        var spendMicros: Int64 = 0
    }

    /// Every folder with a trace counted this week or NEAR AI spend this
    /// week. Largest NEAR AI spend first, then most tokens; the unknown
    /// folder last.
    static func rows(_ week: DaemonData.InsightsWeek, copy: [String: String]) -> [Row] {
        var usage: [String?: (claude: Usage?, codex: Usage?, gemini: Usage?, antigravity: Usage?)] = [:]
        func add(_ current: Usage?, tokens: Int64?) -> Usage {
            let traces = (current?.traces ?? 0) + 1
            let known: Int64? = current == nil ? 0 : current?.tokens
            return Usage(traces: traces, tokens: known.flatMap { sum in tokens.map { sum + $0 } })
        }
        for session in week.rollup?.sessions ?? [] {
            var entry = usage[session.folder] ?? (nil, nil, nil, nil)
            switch session.source {
            case "claude_code": entry.claude = add(entry.claude, tokens: session.tokens)
            case "codex": entry.codex = add(entry.codex, tokens: session.tokens)
            case "gemini_cli": entry.gemini = add(entry.gemini, tokens: session.tokens)
            case "antigravity": entry.antigravity = add(entry.antigravity, tokens: session.tokens)
            default: continue
            }
            usage[session.folder] = entry
        }
        let spend = Dictionary((week.nearAiCredit?.week.byFolder ?? []).map { ($0.key, $0) },
                               uniquingKeysWith: { first, _ in first })
        let work = Dictionary((week.work?.byFolder ?? []).map { ($0.key, $0) },
                              uniquingKeysWith: { first, _ in first })
        let folders = Set(usage.keys).union(spend.keys).union(work.keys)
        let unknown = copy["analytics_unavailable"] ?? ""
        let rows = folders.map { folder -> Row in
            let group = spend[folder]
            let totals = work[folder]
            return Row(id: folder ?? "\u{0}unknown",
                       label: InsightsCreditWords.label(folder, dimension: .folder, copy: copy),
                       claude: usage[folder]?.claude, codex: usage[folder]?.codex,
                       gemini: usage[folder]?.gemini, antigravity: usage[folder]?.antigravity,
                       nearAi: group.map {
                           InsightsCreditWords.spend($0.usdMicros, known: $0.usdMicrosKnown,
                                                     copy: copy)
                       } ?? unknown,
                       nearAiTokens: group.map {
                           InsightsCreditWords.tokens($0.tokens, known: $0.tokensKnown,
                                                      copy: copy)
                       },
                       nearAiMicros: group.flatMap { $0.usdMicros ?? $0.usdMicrosKnown },
                       spend: week.work.map { _ in InsightsWorkWords.spend(totals, copy: copy) },
                       spendMicros: totals?.usdMicrosKnown ?? 0)
        }
        func tokens(_ row: Row) -> Int64 {
            let claude: Int64 = row.claude?.tokens ?? 0
            let codex: Int64 = row.codex?.tokens ?? 0
            let gemini: Int64 = row.gemini?.tokens ?? 0
            let antigravity: Int64 = row.antigravity?.tokens ?? 0
            return claude + codex + gemini + antigravity
        }
        return rows.sorted { a, b in
            let (aUnknown, bUnknown) = (a.id.hasPrefix("\u{0}"), b.id.hasPrefix("\u{0}"))
            if aUnknown != bUnknown { return bUnknown }
            let (aSpend, bSpend) = (a.spendMicros + (a.nearAiMicros ?? 0), b.spendMicros + (b.nearAiMicros ?? 0))
            if aSpend != bSpend { return aSpend > bSpend }
            if (a.nearAiMicros ?? -1) != (b.nearAiMicros ?? -1) { return (a.nearAiMicros ?? -1) > (b.nearAiMicros ?? -1) }
            if tokens(a) != tokens(b) { return tokens(a) > tokens(b) }
            return a.label < b.label
        }
    }

    /// Whether NEAR AI was called from this Mac in the week on screen.
    static func hasNearAi(_ week: DaemonData.InsightsWeek) -> Bool {
        guard let credit = week.nearAiCredit else { return false }
        return credit.week.calls != 0
    }

    /// The columns By project draws: a tool's only while some folder has a
    /// trace of it this week, NEAR AI only while it was called, spend and
    /// spend only while some folder has it. A Claude user sees no Codex
    /// column of dashes, and the reverse.
    struct Columns: Equatable {
        var spend = false, claude = false, codex = false, gemini = false, antigravity = false, nearAi = false
    }

    static func columns(_ week: DaemonData.InsightsWeek, rows: [Row]) -> Columns {
        let folders = week.work?.byFolder ?? []
        return Columns(spend: rows.contains { $0.spend != nil } && folders.contains { InsightsWorkWords.knowsSpend($0) },
                       claude: rows.contains { $0.claude != nil }, codex: rows.contains { $0.codex != nil },
                       gemini: rows.contains { $0.gemini != nil }, antigravity: rows.contains { $0.antigravity != nil },
                       nearAi: hasNearAi(week))
    }

    /// A tool's cell: its tokens, or the dash.
    static func tokens(_ usage: Usage?, copy: [String: String]) -> String {
        guard let usage else { return copy["analytics_unavailable"] ?? "" }
        return InsightsOverviewWords.figure(usage.tokens.map { UInt64(max(0, $0)) }, copy: copy)
    }

    /// A tool's trace count under its tokens, "1 trace" or "{n} traces";
    /// `nil` without traces.
    static func traces(_ usage: Usage?, copy: [String: String]) -> String? {
        usage.map { usage in
            let key = usage.traces == 1 ? "analytics_projects_traces_one" : "analytics_projects_traces"
            return InsightsOverviewWords.fill(copy[key] ?? "", ["n": String(usage.traces)])
        }
    }
}

/// Details' drill-down: By project (the default, and what each Overview
/// usage card's "By project" opens) and By model.
struct InsightsDetailsTable: View {
    let week: DaemonData.InsightsWeek
    let copy: [String: String]
    @Binding var dimension: InsightsCreditWords.Dimension

    private func text(_ key: String) -> String { copy[key] ?? "" }

    /// The views this week has something for: By project always; By model
    /// as `InsightsCreditWords.showsModels` says. By task and By tool were
    /// removed (owner, 2026-10-29).
    static func dimensions(_ week: DaemonData.InsightsWeek) -> [InsightsCreditWords.Dimension] {
        InsightsCreditWords.showsModels(week) ? [.folder, .model] : [.folder]
    }

    var body: some View {
        let dimensions = Self.dimensions(week)
        // A view this week has nothing for falls back to By project.
        let shown = dimensions.contains(dimension) ? dimension : .folder
        VStack(alignment: .leading, spacing: GlassTokens.Space.s3) {
            InsightsSectionTitle(text("analytics_credit_title"), info: [text("analytics_credit_scope")])
            VStack(alignment: .leading, spacing: GlassTokens.Space.s4) {
                if dimensions.count > 1 {
                    GlassSegmentedTabs(text("analytics_credit_title"), selection: Binding(
                        get: { shown }, set: { dimension = $0 }), segments: dimensions.map { dimension in
                        switch dimension {
                        case .folder: GlassSegment(text("analytics_card_by_project"), value: dimension)
                        case .model: GlassSegment(text("analytics_card_by_model"), value: dimension)
                        }
                    })
                }
                switch shown {
                case .folder: projects
                case .model: models
                }
            }
            .insightsCardBody()
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .insightsSection()
    }

    /// One table: a row per folder, Claude Code and Codex tokens with their
    /// traces, and NEAR AI spend.
    @ViewBuilder private var projects: some View {
        let rows = InsightsProjectRows.rows(week, copy: copy)
        let columns = InsightsProjectRows.columns(week, rows: rows)
        if rows.isEmpty {
            Text(text("analytics_unavailable")).insightsNote()
        } else {
            Grid(alignment: .leading, horizontalSpacing: GlassTokens.Space.s6, verticalSpacing: GlassTokens.Space.s3) {
                GridRow {
                    Text(text("analytics_projects_project")).insightsCaption()
                    if columns.spend {
                        Text(text("analytics_column_spend")).insightsCaption().gridColumnAlignment(.trailing)
                    }
                    if columns.claude {
                        Text(text("analytics_credit_tool_claude_code")).insightsCaption().gridColumnAlignment(.trailing)
                    }
                    if columns.codex {
                        Text(text("analytics_credit_tool_codex")).insightsCaption().gridColumnAlignment(.trailing)
                    }
                    if columns.gemini {
                        Text(text("analytics_credit_tool_gemini_cli")).insightsCaption().gridColumnAlignment(.trailing)
                    }
                    if columns.antigravity {
                        Text(text("analytics_credit_tool_antigravity")).insightsCaption().gridColumnAlignment(.trailing)
                    }
                    if columns.nearAi {
                        Text(text("analytics_usage_near_ai")).insightsCaption().gridColumnAlignment(.trailing)
                    }
                }
                GlassHairline()
                ForEach(rows) { row in
                    GridRow(alignment: .firstTextBaseline) {
                        Text(row.label).lineLimit(2)
                        if columns.spend { Text(row.spend ?? text("analytics_unavailable")).insightsMono() }
                        if columns.claude { usage(row.claude) }
                        if columns.codex { usage(row.codex) }
                        if columns.gemini { usage(row.gemini) }
                        if columns.antigravity { usage(row.antigravity) }
                        if columns.nearAi {
                            VStack(alignment: .trailing, spacing: 0) {
                                Text(row.nearAi).insightsMono()
                                if let tokens = row.nearAiTokens { Text(tokens).insightsCaption() }
                            }
                        }
                    }
                    .accessibilityElement(children: .combine)
                }
            }
        }
    }

    private func usage(_ usage: InsightsProjectRows.Usage?) -> some View {
        VStack(alignment: .trailing, spacing: 0) {
            Text(InsightsProjectRows.tokens(usage, copy: copy)).insightsMono()
            if let traces = InsightsProjectRows.traces(usage, copy: copy) {
                Text(traces).insightsCaption()
            }
        }
    }

    /// Claude and Codex spend by model at API prices, then NEAR AI spend
    /// by model at the ledger's charge, each with its tokens.
    @ViewBuilder private var models: some View {
        let lines = InsightsCreditWords.modelLines(week, copy: copy)
        if !lines.isEmpty {
            VStack(spacing: 0) {
                ForEach(Array(lines.enumerated()), id: \.element.id) { index, line in
                    GlassTableRow(first: index == 0) {
                        HStack(alignment: .firstTextBaseline) {
                            VStack(alignment: .leading, spacing: 0) {
                                Text(line.label)
                                Text(line.tool).insightsCaption()
                            }
                            Spacer(minLength: GlassTokens.Space.s4)
                            Text(line.tokens).insightsCaption()
                            Text(line.amount).insightsMono().frame(minWidth: 72, alignment: .trailing)
                        }
                        .accessibilityElement(children: .combine)
                    }
                }
            }
            if let work = week.work, work.week.cacheSavingsUsdMicrosKnown > 0 {
                InsightsUsageRow(label: text("analytics_cache_savings"),
                                 value: InsightsOverviewWords.fill(text("analytics_cache_savings_value"), [
                                     "x": InsightsCreditWords.amount(work.week.cacheSavingsUsdMicrosKnown, copy: copy),
                                 ]))
            }
        } else {
            Text(text("analytics_unavailable")).insightsNote()
        }
    }
}
