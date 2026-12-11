//! App profile discovery.
//!
//! Extensible via [`AppKind`]: add a variant, implement discovery in its
//! module, and match in [`AppProfile::discover`].

#![expect(
    clippy::pub_use,
    reason = "re-exports keep the apps API stable across the file split"
)]

pub mod cherry_studio;
pub mod chromium;
pub mod firefox;
pub mod model;
pub mod telegram;

pub use model::AppKind;
pub use model::AppProfile;
pub use model::ProcessMatch;
pub use model::discover_fixed;
pub use model::with_suffix;

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "Test")]
mod tests {
    use super::*;

    use regex::Regex;

    #[test]
    #[expect(clippy::panic, reason = "Test invariant")]
    fn firefox_matcher_covers_nixpkgs_wrapper_command_line() {
        let ProcessMatch::CommandLine(pattern) =
            AppKind::Firefox.process_match()
        else {
            panic!("Firefox must use full-command-line matching");
        };
        let matcher = Regex::new(&format!("^(?:{pattern})$")).unwrap();

        for command_line in [
            "/run/current-system/sw/bin/firefox",
            "/nix/store/hash-firefox-142.0/bin/firefox --name firefox",
        ] {
            assert!(
                matcher.is_match(command_line),
                "did not match {command_line}"
            );
        }
        assert!(!matcher.is_match("/usr/bin/bash -c firefox"));
        assert!(!matcher.is_match("/usr/bin/firefox-helper"));
    }

    #[test]
    #[expect(clippy::panic, reason = "Test invariant")]
    fn telegram_matcher_covers_nixpkgs_command_lines() {
        let ProcessMatch::CommandLine(pattern) =
            AppKind::Telegram.process_match()
        else {
            panic!("Telegram must use full-command-line matching");
        };
        let matcher = Regex::new(&format!("^(?:{pattern})$")).unwrap();

        for command_line in [
            "/nix/store/hash-telegram-desktop-7.0.2/bin/.Telegram-wrapped",
            "/nix/store/hash-telegram-desktop-7.0.2/bin/Telegram -workdir /home/user",
            "/usr/bin/telegram-desktop --startintray",
        ] {
            assert!(
                matcher.is_match(command_line),
                "did not match {command_line}"
            );
        }
        assert!(!matcher.is_match("/usr/bin/bash -c Telegram"));
        assert!(!matcher.is_match("/usr/bin/.Telegram-wrapped-helper"));
    }

    #[test]
    fn fixed_profile_discovers_dangling_managed_path() {
        use fs_err::create_dir_all;
        use fs_err::os::unix::fs::symlink;

        let temp = tempfile::tempdir().unwrap();
        let profile = temp.path().join("app/profile");
        create_dir_all(profile.parent().unwrap()).unwrap();
        symlink(temp.path().join("missing-runtime"), &profile).unwrap();

        let discovered =
            discover_fixed(AppKind::Telegram, "user", profile.clone())
                .unwrap();
        assert_eq!(discovered.len(), 1);
        assert_eq!(discovered.first().unwrap().path, profile);
        assert!(
            discover_fixed(
                AppKind::Telegram,
                "user",
                temp.path().join("missing")
            )
            .unwrap()
            .is_empty()
        );
    }
}
