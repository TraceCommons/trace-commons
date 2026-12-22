//! The NEAR AI launcher's words (the Apps window, the apps in the menu-bar
//! panel, the rail's mini chat), in one place.
//!
//! Drafted on Ron's concept canvas of 2026-12-07 and shipped as drafted in
//! Gateway 1.0.36 (owner, 2026-12-09). macOS is the only shell drawing the
//! launcher today; the words live here so the other shells say the same
//! thing when they draw it, and a rewording reaches all of them.
//!
//! # What crosses the boundary
//!
//! The same contract [`crate::routing_copy`] states: sentences cross already
//! assembled. The one sentence with a slot, `chat_placeholder_with_model`,
//! carries `{model}` for the shell to fill with a model's display name.

use serde::Serialize;

/// One partner app or site in the launcher's "More apps" list. The shell
/// keeps each one's icon, address and whether it is a partner; the words
/// are here.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PartnerCopy {
    /// Stable id the shell matches its icon and address against.
    pub id: &'static str,
    pub name: &'static str,
    pub line: &'static str,
}

/// Every fixed word on the launcher.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct AppsManagerCopy {
    /// The Apps Manager bundle's own name.
    pub app_name: &'static str,
    /// The launcher's short name: the window's eyebrow and the Monitor's
    /// button.
    pub short_name: &'static str,
    /// The menu command and the Monitor button's accessibility name.
    pub open: &'static str,
    pub title: &'static str,
    pub subtitle: &'static str,
    pub on_this_mac: &'static str,
    pub more_apps: &'static str,
    pub footnote: &'static str,
    /// The tag on a partner's card.
    pub partner: &'static str,
    /// The tag on the menu bar card: it comes with the install.
    pub included: &'static str,
    pub action_open: &'static str,
    pub action_install: &'static str,
    /// The tag on a card with nowhere to send the person yet.
    pub coming_soon: &'static str,
    pub quit: &'static str,
    pub chat_name: &'static str,
    pub chat_line: &'static str,
    pub menu_bar_name: &'static str,
    pub menu_bar_line: &'static str,
    /// The NEAR AI first run's Ready, where the edge rail is off or out of
    /// the app's sight: where to find NEAR AI on this Mac.
    pub menu_bar_ready: &'static str,
    pub gateway_name: &'static str,
    pub gateway_line: &'static str,
    /// The Gateway's line in the menu-bar panel, shorter than its card's.
    pub gateway_menu_line: &'static str,
    /// "Version <version>", with `{version}` for the shell to fill.
    pub version_line: &'static str,
    /// The Chat app's and the rail mini chat's empty heading.
    pub chat_empty_heading: &'static str,
    /// The composer's placeholder naming the model, with `{model}`.
    pub chat_placeholder_with_model: &'static str,
    /// The composer's placeholder with no model named (Ron,
    /// 2026-12-14). The Chat app, the rail's mini chat and the menu-bar
    /// panel's composer say this.
    pub chat_placeholder: &'static str,
    /// The section that took the Apps Manager's list in (Ron,
    /// 2026-12-14): a row in the Chat app's sidebar, and a card and a page
    /// on the Gateway's Home.
    pub explore: &'static str,
    /// The Gateway Private AI tab's card that opens the Chat app (Ron,
    /// 2026-12-14).
    pub open_chat_app: &'static str,
    /// The one-time offer in the Chat app on a Mac with no Gateway (Zaki,
    /// 2026-12-16), and the words of its install flow, below.
    pub gateway_offer_title: &'static str,
    pub gateway_offer_not_now: &'static str,
    pub gateway_downloading: &'static str,
    pub gateway_checking: &'static str,
    pub gateway_installing: &'static str,
    /// Chat installed with Homebrew installs the Gateway the same way.
    pub gateway_homebrew_line: &'static str,
    pub gateway_homebrew_copy: &'static str,
    pub gateway_install_failed: &'static str,
    pub gateway_install_cancel: &'static str,
    /// The fallback: today's download, in the browser.
    pub gateway_download_in_browser: &'static str,
    /// The same install controls in the Gateway, targeting NEAR AI Chat.
    pub chat_downloading: &'static str,
    pub chat_checking: &'static str,
    pub chat_installing: &'static str,
    pub chat_homebrew_line: &'static str,
    pub chat_install_failed: &'static str,
    /// "More apps", in the concept's order.
    pub partners: Vec<PartnerCopy>,
}

/// The launcher's words.
pub fn apps_manager_copy() -> AppsManagerCopy {
    AppsManagerCopy {
        app_name: "NEAR AI Apps Manager",
        // Ron (2026-12-08 and 2026-12-09): the Apps Manager is an app
        // of its own, named beside the NEAR AI logo, and the Gateway does not
        // host it, so it keeps its name; the Gateway's launcher
        // says "Apps" (#2389).
        short_name: "Apps Manager",
        open: "Open Apps Manager",
        title: "Apps",
        subtitle: "Your NEAR AI apps in one place.",
        on_this_mac: "On this Mac",
        more_apps: "More apps",
        footnote: "Partner apps install and sign in on their own. Sites open in your browser.",
        partner: "Partner",
        included: "Included",
        action_open: "Open",
        action_install: "Install",
        coming_soon: "Coming soon",
        quit: "Quit",
        chat_name: "Chat",
        chat_line: "Answered by Private AI, with proof on every reply.",
        menu_bar_name: "Menu bar and edge rail",
        menu_bar_line: "Ask a question or open an app from anywhere on your Mac.",
        menu_bar_ready: "Select the icon in your menu bar.",
        gateway_name: "Gateway",
        gateway_line: "Connect coding tools to Private AI and share the traces you choose.",
        gateway_menu_line: "Coding tools and traces",
        version_line: "Version {version}",
        chat_empty_heading: "What's on your mind?",
        chat_placeholder_with_model: "Ask {model} anything",
        chat_placeholder: "Ask anything",
        explore: "Explore",
        open_chat_app: "Open NEAR AI Chat",
        gateway_offer_title: "Add the Gateway",
        gateway_offer_not_now: "Not now",
        gateway_downloading: "Downloading the Gateway",
        gateway_checking: "Checking the Gateway",
        gateway_installing: "Installing the Gateway",
        gateway_homebrew_line: "Install the Gateway with Homebrew:",
        gateway_homebrew_copy: "Copy",
        gateway_install_failed: "Couldn't install the Gateway.",
        gateway_install_cancel: "Cancel",
        gateway_download_in_browser: "Download in browser",
        chat_downloading: "Downloading NEAR AI Chat",
        chat_checking: "Checking NEAR AI Chat",
        chat_installing: "Installing NEAR AI Chat",
        chat_homebrew_line: "Install NEAR AI Chat with Homebrew",
        chat_install_failed: "Couldn't install NEAR AI Chat.",
        partners: vec![
            PartnerCopy {
                id: "recordless",
                name: "Recordless",
                line: "Meeting notes for your Mac, recorded and summarized on private models.",
            },
            PartnerCopy {
                id: "phone",
                name: "NEAR AI for iPhone",
                line: "Chat on your phone.",
            },
            PartnerCopy {
                id: "market",
                name: "Agent Market",
                line: "Hire an agent for a task. Your payment is held until you accept the work.",
            },
            PartnerCopy {
                id: "financial-agent",
                name: "Financial Agent",
                line: "An agent for questions about markets and your money.",
            },
            PartnerCopy {
                id: "cloud",
                name: "NEAR AI Cloud",
                line: "API keys, credit and usage for Private AI.",
            },
        ],
    }
}
