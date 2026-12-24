//! The app's own name, written once.
//!
//! Every shell prints this name, and until now every shell held its own
//! copy of it: a `const` in the GTK crate, bare literals in `routing_copy`,
//! more bare literals in the Swift views. A name kept in four places is
//! four names that have not diverged *yet* -- the same argument that put
//! the routing words in [`crate::routing_copy`], applied one level up.
//!
//! # Why a macro and not just a `const`
//!
//! Most of the sentences that name us do not *only* name us; they wrap the
//! name in prose. `"Trace Commons could not use the file at {path}."` is one
//! string, and a `const` cannot be pasted into another `const`'s middle:
//! `concat!` takes literals, not `const` items. So the literal lives in
//! [`app_name!`] and [`APP_NAME`] is defined *from* the macro, which makes
//! the macro the source and the constant a view of it rather than a second
//! place to edit.
//!
//! A sentence that needs the name at compile time writes
//! `concat!(crate::app_name!(), " reads ...")`. A caller that needs it at
//! runtime -- a window title, a notification's app id -- takes [`APP_NAME`].

/// The app's name as a string literal, usable inside `concat!`.
///
/// This is the single definition. [`APP_NAME`] is built from it, and so is
/// every sentence on a user-facing surface that names us.
#[macro_export]
macro_rules! app_name {
    () => {
        "NEAR AI Gateway"
    };
}

/// The app's name, for callers that want a value rather than a literal.
pub const APP_NAME: &str = crate::app_name!();

/// Names the app shipped under before [`APP_NAME`], newest first.
///
/// A rename changes what the app writes, not what it already wrote: an
/// install updated in place keeps its old bundle filename, and files and
/// links an older version made still carry the old name. Code that
/// recognises its own earlier output checks these too. Nothing writes them.
pub const FORMER_APP_NAMES: &[&str] = &["Near AI Gateway", "Near.ai"];

/// Whether `name` is this app's current or a former name.
pub fn is_app_name(name: &str) -> bool {
    name == APP_NAME || FORMER_APP_NAMES.contains(&name)
}

/// The commons' name as a string literal, usable inside `concat!`.
///
/// Not the app. The app is what runs on this device; the commons is where
/// its traces go -- the hosted service, the account, the server.
///
/// Nothing a user sees names the commons for now (owner rule, 2026-11-02):
/// a sentence about where a trace ends up says "the server that receives
/// your traces" or similar instead. The macro is kept with no consumers;
/// `tests/no_commons_name_in_copy.rs` fails if anything outside this file
/// uses it, or if user-visible source spells the name out.
#[macro_export]
macro_rules! commons_name {
    () => {
        "Trace Commons"
    };
}

/// The commons' name, for callers that want a value rather than a literal.
pub const COMMONS_NAME: &str = crate::commons_name!();

#[cfg(test)]
mod tests {
    use super::*;

    /// The constant is the macro, not a transcription of it.
    ///
    /// Cheap to assert and it is the whole point of the module: if these
    /// two could disagree, the file would be two sources of truth wearing
    /// one name.
    #[test]
    fn the_constant_and_the_macro_are_the_same_name() {
        assert_eq!(APP_NAME, crate::app_name!());
        assert_eq!(COMMONS_NAME, crate::commons_name!());
    }

    /// A name with a brace in it would be pasted into `format!` templates
    /// on this surface and silently become an argument hole.
    #[test]
    fn the_name_carries_nothing_a_format_string_would_read() {
        assert!(!APP_NAME.contains('{'), "{APP_NAME}");
        assert!(!APP_NAME.contains('}'), "{APP_NAME}");
        assert!(!APP_NAME.is_empty());
        for name in [APP_NAME, COMMONS_NAME] {
            assert!(!name.contains('{'), "{name}");
            assert!(!name.contains('}'), "{name}");
        }
    }

    /// The two names are two things, and a sentence that means one must
    /// not be able to print the other by accident.
    #[test]
    fn the_app_and_the_commons_are_named_differently() {
        assert_ne!(APP_NAME, COMMONS_NAME);
    }

    /// The current name is never also listed as a former one, and a former
    /// name is still recognised as ours.
    #[test]
    fn former_names_are_recognised_but_never_current() {
        assert!(!FORMER_APP_NAMES.contains(&APP_NAME));
        assert!(is_app_name(APP_NAME));
        for name in FORMER_APP_NAMES {
            assert!(is_app_name(name), "{name}");
        }
        assert!(!is_app_name("Near AI"));
        assert!(!is_app_name(COMMONS_NAME));
    }
}
