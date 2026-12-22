import Foundation

/// Ron's #1146 Settings section names (`features/settings/sections.ts`;
/// `preview_copy::MonitorSettingsNavCopy`): the Settings modal's section
/// list, and the rule that opens each section in its body. Plain labels,
/// in his order.
public struct MonitorSettingsNavCopy: MonitorWordTable {
    /// Ron's name for the section macOS calls Account; decoded so the
    /// export's every field is consumed, but no longer drawn here.
    public let connection: String
    /// The Account section (owner, 2026-11-04, D1).
    public let account: String
    /// The Payouts section (owner, 2026-11-04, D2).
    public let payouts: String
    /// The General section: appearance, the edge rail, the Traces map's
    /// style and Home's promotions. Decoded so the export's every field is
    /// consumed; the section draws `SettingsWords.general`, the same word.
    public let general: String
    public let startup: String
    public let watching: String
    public let uses: String
    public let profile: String
    public let folders: String
    public let tools: String
    public let privateAI: String
    public let witness: String
    public let projects: String
    public let log: String
    public let compute: String
    /// The list's one row for the sharing group: Projects, Data uses, the
    /// public profile and the change log (owner, 2026-12-21: shrink
    /// Settings).
    public let sharing: String
    /// The list's one row for the advanced group: the redaction witness
    /// and Compute (owner, 2026-12-21).
    public let advanced: String

    enum CodingKeys: String, CodingKey, CaseIterable {
        case connection
        case account
        case payouts
        case general
        case startup
        case watching
        case uses
        case profile
        case folders
        case tools
        case privateAI = "private_ai"
        case witness
        case projects
        case log
        case compute
        case sharing
        case advanced
    }

    public static var consumedFields: [String] { CodingKeys.allCases.map(\.rawValue) }
}
