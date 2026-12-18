//! Background helper processes started by the core.
//!
//! On Windows the core runs inside a GUI app (the Gateway or Chat), which has
//! no console. A console program it starts (git, PowerShell, a tool's CLI)
//! then gets a console window of its own, and with Windows Terminal as the
//! default terminal each one flashes on screen. Every helper the core starts
//! and reads from, rather than shows to the person, goes through
//! [`hide_console_window`].

/// Starts `command` without a console window on Windows; does nothing
/// elsewhere. Only for helpers whose output the core reads: a program the
/// person is meant to see or type into must not use it.
pub fn hide_console_window(command: &mut std::process::Command) -> &mut std::process::Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    }
    command
}

#[cfg(all(test, windows))]
mod tests {
    use super::hide_console_window;

    // The test runner has a console, so a child started without the flag
    // inherits it and sees a console window; with the flag it has none.
    // PowerShell exits 0 only when it finds no console window.
    #[test]
    fn a_hidden_helper_has_no_console_window() {
        let script = "$w = Add-Type -Name W -Namespace C -PassThru -MemberDefinition \
                      '[DllImport(\"kernel32.dll\")] public static extern System.IntPtr GetConsoleWindow();'; \
                      if ($w::GetConsoleWindow() -eq [System.IntPtr]::Zero) { exit 0 } else { exit 3 }";
        let mut command = std::process::Command::new("powershell.exe");
        hide_console_window(&mut command).args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            script,
        ]);
        let status = command.status().expect("powershell runs");
        assert_eq!(
            status.code(),
            Some(0),
            "the helper was given a console window"
        );
    }
}
