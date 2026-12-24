//! The word for the computer a build runs on.
//!
//! Owner, 2026-12-22: text a person reads says "this Mac" on a Mac and "this
//! computer" everywhere else, never "this machine" or "this device". The core
//! is compiled for the platform it runs on, so the word is chosen here, once,
//! and shared copy pastes it with `concat!`. "Device" stays where it names an
//! entry in the account's list of linked devices.

/// "this Mac" or "this computer", inside a sentence.
#[cfg(target_os = "macos")]
#[macro_export]
macro_rules! this_computer {
    () => {
        "this Mac"
    };
}

/// "this Mac" or "this computer", inside a sentence.
#[cfg(not(target_os = "macos"))]
#[macro_export]
macro_rules! this_computer {
    () => {
        "this computer"
    };
}

/// "This Mac" or "This computer", where the sentence starts with it.
#[cfg(target_os = "macos")]
#[macro_export]
macro_rules! this_computer_start {
    () => {
        "This Mac"
    };
}

/// "This Mac" or "This computer", where the sentence starts with it.
#[cfg(not(target_os = "macos"))]
#[macro_export]
macro_rules! this_computer_start {
    () => {
        "This computer"
    };
}
