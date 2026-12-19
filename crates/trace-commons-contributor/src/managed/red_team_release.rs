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

/// Pinned `nearai/nearai-red-sandbox` release archive (`v0.1.13`, aarch64-apple-darwin).
/// SHA-256 from the release's `SHA256SUMS` (`97ba4b7f...`), checked against the
/// downloaded archive.
pub const RTS_RELEASE: ReleasePin = ReleasePin {
    url: "https://github.com/nearai/nearai-red-sandbox/releases/download/v0.1.13/rts-0.1.13-aarch64-apple-darwin.tar.gz",
    sha256: [
        0x97, 0xba, 0x4b, 0x7f, 0x2b, 0x56, 0xa8, 0xbe, 0x47, 0xf3, 0x96, 0xfe, 0xc8, 0x74, 0xee,
        0xbf, 0x66, 0xb5, 0x3e, 0x20, 0x79, 0x73, 0x46, 0xb9, 0x8f, 0xb6, 0x70, 0xd5, 0xde, 0x60,
        0x12, 0xe6,
    ],
};

/// Pinned release archive for Windows (`x86_64-pc-windows-msvc`: `rts.exe`,
/// `rts-egress.exe` and the plugin), from the same `nearai/nearai-red-sandbox`
/// `v0.1.13` release as the macOS one. SHA-256 from the release's `SHA256SUMS`
/// (`23122ca2...`), checked against the downloaded archive.
pub const RTS_RELEASE_WINDOWS: ReleasePin = ReleasePin {
    url: "https://github.com/nearai/nearai-red-sandbox/releases/download/v0.1.13/rts-0.1.13-x86_64-pc-windows-msvc.tar",
    sha256: [
        0x23, 0x12, 0x2c, 0xa2, 0x15, 0x5f, 0x08, 0xbe, 0x97, 0x4d, 0x98, 0x57, 0x4b, 0x15, 0xa4,
        0x98, 0x5f, 0xb9, 0x3c, 0xfa, 0x78, 0x53, 0x63, 0xf2, 0x93, 0x4f, 0xea, 0x95, 0x08, 0x1e,
        0x4f, 0xc7,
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
    fn both_pins_are_the_verified_0_1_13_digests() {
        let hex = |pin: &ReleasePin| {
            pin.sha256
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        };
        assert_eq!(
            hex(&RTS_RELEASE),
            "97ba4b7f2b56a8be47f396fec874eebf66b53e20797346b98fb670d5de6012e6"
        );
        assert_eq!(
            hex(&RTS_RELEASE_WINDOWS),
            "23122ca2155f08be974d98574b15a4985fb93cfa785363f2934fea95081e4fc7"
        );
        assert!(
            RTS_RELEASE
                .url
                .ends_with("v0.1.13/rts-0.1.13-aarch64-apple-darwin.tar.gz")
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
            "https://github.com/nearai/nearai-red-sandbox/releases/download/v0.1.13/"
        ));
        assert!(
            RTS_RELEASE_WINDOWS
                .url
                .ends_with("rts-0.1.13-x86_64-pc-windows-msvc.tar")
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
