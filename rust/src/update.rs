//! Whether GitHub has a newer release of the app than this one.

use std::io::Read;
use std::time::Duration;

use crate::net::{self, Identity};

const LATEST: &str = "https://api.github.com/repos/antojainson/Tessa-Downloader/releases/latest";

/// This system's file on the newest release.
pub const DOWNLOAD: &str = if cfg!(windows) {
    "https://github.com/antojainson/Tessa-Downloader/releases/latest/download/Tessa-Downloader-setup.exe"
} else if cfg!(target_os = "macos") {
    "https://github.com/antojainson/Tessa-Downloader/releases/latest/download/Tessa-Downloader-mac.dmg"
} else {
    "https://github.com/antojainson/Tessa-Downloader/releases/latest/download/Tessa-Downloader-linux.AppImage"
};

/// The newest release's version, if it is later than this app's. None also when
/// GitHub cannot be reached, so being offline is never reported as a problem.
pub fn newer_release() -> Option<String> {
    let limit = Some(Duration::from_secs(10));
    let reply = net::get(LATEST, &Identity::default(), None, limit).ok()?;
    if reply.status != 200 {
        return None;
    }
    let mut text = String::new();
    reply.body.take(1024 * 1024).read_to_string(&mut text).ok()?;
    let version = tag(&text)?;
    is_newer(version, env!("CARGO_PKG_VERSION")).then(|| version.to_string())
}

/// The release's tag, without its "v".
fn tag(json: &str) -> Option<&str> {
    let after = json.split_once("\"tag_name\"")?.1;
    let value = after.split_once(':')?.1.trim_start().strip_prefix('"')?;
    Some(value.split_once('"')?.0.trim_start_matches('v'))
}

/// Compared number by number, so 1.10 is later than 1.9 and 1.2 equals 1.2.0.
fn is_newer(found: &str, have: &str) -> bool {
    let numbers = |version: &str| {
        let mut all: Vec<u64> = version.split('.').map_while(|part| part.parse().ok()).collect();
        all.resize(3, 0);
        all
    };
    numbers(found) > numbers(have)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_later_version_is_offered() {
        assert_eq!(tag(r#"{"url":"x","tag_name": "v1.10","name":"y"}"#), Some("1.10"));
        assert!(is_newer("1.10", "1.9.0") && is_newer("2", "1.9"));
        assert!(!is_newer("1.2", "1.2.0") && !is_newer("1.0", "1.2.0") && !is_newer("junk", "1.2.0"));
    }
}
