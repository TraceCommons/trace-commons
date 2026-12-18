//! Pinned signed `rts` release archive installed into `<config>/red-team/runtime`.

/// A pinned, signed `rts` release archive (URL and 32-byte SHA-256 digest).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReleasePin {
    pub url: &'static str,
    pub sha256: [u8; 32],
}

impl ReleasePin {
    /// Whether this pin is the all-zero placeholder, i.e. not yet pinned.
    pub const fn is_placeholder(&self) -> bool {
        let mut i = 0;
        while i < 32 {
            if self.sha256[i] != 0 {
                return false;
            }
            i += 1;
        }
        true
    }

    #[cfg(any(all(target_os = "macos", target_arch = "aarch64"), windows))]
    pub fn to_archive(self) -> rts::setup::ReleaseArchive {
        rts::setup::ReleaseArchive {
            url: self.url.to_owned(),
            sha256: self.sha256,
        }
    }
}

/// Pinned `nearai/nearai-red-sandbox` release archive (`v0.1.12`, aarch64-apple-darwin).
/// SHA-256 from the release's `SHA256SUMS` (`9500d1be...`), checked against the
/// downloaded archive.
pub const RTS_RELEASE: ReleasePin = ReleasePin {
    url: "https://github.com/nearai/nearai-red-sandbox/releases/download/v0.1.12/rts-0.1.12-aarch64-apple-darwin.tar.gz",
    sha256: [
        0x95, 0x00, 0xd1, 0xbe, 0xcd, 0x1e, 0x1f, 0xec, 0x41, 0xf8, 0x3d, 0xb4, 0x4b, 0x12, 0x73,
        0xf4, 0x8f, 0x26, 0x2c, 0xbc, 0xcc, 0x86, 0x8e, 0x16, 0x26, 0xe0, 0xb9, 0xe0, 0x1c, 0x63,
        0x2e, 0x4f,
    ],
};

/// Pinned release archive for Windows (`x86_64-pc-windows-msvc`: `rts.exe`,
/// `rts-egress.exe` and the plugin), from the same `nearai/nearai-red-sandbox`
/// `v0.1.12` release as the macOS one. SHA-256 from the release's `SHA256SUMS`
/// (`1477fca0...`), checked against the downloaded archive.
pub const RTS_RELEASE_WINDOWS: ReleasePin = ReleasePin {
    url: "https://github.com/nearai/nearai-red-sandbox/releases/download/v0.1.12/rts-0.1.12-x86_64-pc-windows-msvc.tar",
    sha256: [
        0x14, 0x77, 0xfc, 0xa0, 0xad, 0x39, 0x09, 0xc3, 0xf3, 0xa0, 0x70, 0x64, 0xfa, 0x76, 0xba,
        0xf0, 0xff, 0x49, 0x0e, 0x0c, 0x81, 0x37, 0x0c, 0xae, 0x98, 0xe6, 0x5f, 0x6d, 0xa1, 0x68,
        0x40, 0x43,
    ],
};

/// The pin for this platform's Red Team runtime.
#[cfg(windows)]
pub const fn platform_release() -> ReleasePin {
    RTS_RELEASE_WINDOWS
}

/// The pin for this platform's Red Team runtime.
#[cfg(not(windows))]
pub const fn platform_release() -> ReleasePin {
    RTS_RELEASE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_macos_pin_is_a_real_digest_of_a_github_release() {
        assert!(!RTS_RELEASE.is_placeholder());
        assert!(
            RTS_RELEASE
                .url
                .starts_with("https://github.com/nearai/nearai-red-sandbox/releases/download/")
        );
    }

    #[test]
    fn both_pins_are_the_verified_0_1_12_digests() {
        let hex = |pin: &ReleasePin| {
            pin.sha256
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        };
        assert_eq!(
            hex(&RTS_RELEASE),
            "9500d1becd1e1fec41f83db44b1273f48f262cbccc868e1626e0b9e01c632e4f"
        );
        assert_eq!(
            hex(&RTS_RELEASE_WINDOWS),
            "1477fca0ad3909c3f3a07064fa76baf0ff490e0c81370cae98e65f6da1684043"
        );
        assert!(
            RTS_RELEASE
                .url
                .ends_with("v0.1.12/rts-0.1.12-aarch64-apple-darwin.tar.gz")
        );
    }

    #[test]
    fn a_placeholder_is_recognised() {
        assert!(
            ReleasePin {
                url: "",
                sha256: [0; 32]
            }
            .is_placeholder()
        );
        let mut one = [0; 32];
        one[31] = 1;
        assert!(
            !ReleasePin {
                url: "",
                sha256: one
            }
            .is_placeholder()
        );
    }

    #[test]
    fn the_windows_pin_names_the_msvc_tar_of_the_same_release() {
        assert!(RTS_RELEASE_WINDOWS.url.starts_with(
            "https://github.com/nearai/nearai-red-sandbox/releases/download/v0.1.12/"
        ));
        assert!(
            RTS_RELEASE_WINDOWS
                .url
                .ends_with("rts-0.1.12-x86_64-pc-windows-msvc.tar")
        );
    }

    /// Keeps a placeholder out of a release.
    #[test]
    fn the_windows_pin_is_not_a_placeholder() {
        assert!(
            !RTS_RELEASE_WINDOWS.is_placeholder(),
            "the Windows pin is still the all-zero placeholder"
        );
    }
}
