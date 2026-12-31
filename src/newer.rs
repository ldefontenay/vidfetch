//! Whether a newer VidFetch has come out on GitHub, and installing it from
//! Help, Check for a newer version (log entry 14, Q2). It used only to tell
//! (log entry 6, A2).
//!
//! The new vidfetch.exe is checked against the SHA-256 GitHub publishes for
//! it, as yt-dlp is checked. The running program is moved aside, which
//! Windows allows, the new one put in its place, and VidFetch starts it: the
//! one exception to "nothing starts a second process except yt-dlp.exe",
//! which the user agreed to ("Make an exception to the rule"). The old copy
//! is deleted when the new one starts.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use crate::net;

/// The newest release, betas included.
const PATH: &str = "/repos/ldefontenay/vidfetch/releases?per_page=1";
/// The argument VidFetch is started with after updating itself.
pub const UPDATED: &str = "--updated";

/// A release: its tag, such as "v0.7.0-beta.1", and its vidfetch.exe with
/// that file's SHA-256, if GitHub gives them.
#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub tag: String,
    exe: Option<(String, String)>,
}

/// The newest release; None if there is none.
pub fn latest(stop: &AtomicBool) -> Result<Option<Release>, String> {
    let Some(answer) = net::download("api.github.com", PATH, stop, &mut |_, _| {})? else {
        return Ok(None);
    };
    let v: serde_json::Value =
        serde_json::from_slice(&answer).map_err(|e| format!("GitHub's answer: {e}"))?;
    Ok(release_of(&v[0]))
}

fn release_of(v: &serde_json::Value) -> Option<Release> {
    let tag = v["tag_name"].as_str()?.to_string();
    let exe = v["assets"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|a| a["name"].as_str() == Some("vidfetch.exe"))
        .and_then(|a| {
            let url = a["browser_download_url"].as_str()?;
            let sum = a["digest"].as_str()?.strip_prefix("sha256:")?;
            Some((url.to_string(), sum.to_ascii_lowercase()))
        });
    Some(Release { tag, exe })
}

/// The copy moved aside while the new one takes its place.
fn old_copy(exe: &Path) -> PathBuf {
    exe.with_file_name("vidfetch.old.exe")
}

/// Fetches `release`'s vidfetch.exe, checks it, and puts it where this one
/// is; the path to start. This one goes on running, moved aside.
pub fn install(release: &Release, stop: &AtomicBool) -> Result<Option<PathBuf>, String> {
    let exe = std::env::current_exe().map_err(|e| {
        format!(
            "the location of VidFetch could not be \
            determined: {e}"
        )
    })?;
    install_at(release, &exe, stop)
}

/// `install`, in place of `exe`.
fn install_at(release: &Release, exe: &Path, stop: &AtomicBool) -> Result<Option<PathBuf>, String> {
    let Some((url, sum)) = &release.exe else {
        return Err(format!(
            "GitHub does not provide a checksum for version {}, so it cannot be verified",
            release.tag
        ));
    };
    let (host, path) = url
        .strip_prefix("https://")
        .and_then(|r| r.find('/').map(|i| (&r[..i], &r[i..])))
        .ok_or("GitHub provided an invalid address")?;
    let Some(data) = net::download(host, path, stop, &mut |_, _| {})? else {
        return Ok(None);
    };
    if net::hex(&net::sha256(&data)) != *sum || !data.starts_with(b"MZ") {
        return Err(
            "the downloaded file does not match its published checksum, so it was not installed"
                .into(),
        );
    }
    let fresh = exe.with_file_name("vidfetch.new.exe");
    let old = old_copy(exe);
    let cannot = |e: std::io::Error| {
        format!(
            "VidFetch could not be replaced in {}: {e}",
            exe.parent().unwrap_or(Path::new("")).display()
        )
    };
    std::fs::write(&fresh, &data).map_err(cannot)?;
    let _ = std::fs::remove_file(&old);
    if let Err(e) = std::fs::rename(exe, &old) {
        let _ = std::fs::remove_file(&fresh);
        return Err(cannot(e));
    }
    if let Err(e) = crate::library::put_in_place(&fresh, exe) {
        // Put back as it was.
        let _ = std::fs::rename(&old, exe);
        let _ = std::fs::remove_file(&fresh);
        return Err(cannot(e));
    }
    Ok(Some(exe.to_path_buf()))
}

/// Starts the new copy, which waits for this one to close.
pub fn restart(exe: &Path) -> Result<(), String> {
    std::process::Command::new(exe)
        .arg(UPDATED)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("the new version could not be started: {e}"))
}

/// The copy an update moved aside, deleted once it has closed.
pub fn tidy_after_update() {
    if let Ok(exe) = std::env::current_exe() {
        let old = old_copy(&exe);
        for _ in 0..20 {
            if !old.exists() || std::fs::remove_file(&old).is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
    }
}

/// 1.2.3 as numbers, and which beta: a release is later than all its betas.
fn rank(version: &str) -> (Vec<u64>, u64) {
    let version = version.trim().trim_start_matches(['v', 'V']);
    let (main, beta) = match version.split_once('-') {
        Some((main, beta)) => {
            let n = beta
                .rsplit('.')
                .next()
                .and_then(|n| n.parse().ok())
                .unwrap_or(0);
            (main, n)
        }
        None => (version, u64::MAX),
    };
    let mut numbers: Vec<u64> = main.split('.').map(|n| n.parse().unwrap_or(0)).collect();
    numbers.resize(3, 0);
    (numbers, beta)
}

pub fn is_newer(tag: &str, mine: &str) -> bool {
    rank(tag) > rank(mine)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_release_and_its_checked_exe() {
        let v = serde_json::json!({
            "tag_name": "v0.8.0-beta.1",
            "assets": [
                { "name": "vidfetch.zip", "browser_download_url": "https://github.com/x/vidfetch.zip",
                  "digest": "sha256:AA" },
                { "name": "vidfetch.exe", "browser_download_url": "https://github.com/x/vidfetch.exe",
                  "digest": "sha256:86C5E8" }
            ]
        });
        let r = release_of(&v).unwrap();
        assert_eq!(r.tag, "v0.8.0-beta.1");
        assert_eq!(
            r.exe,
            Some(("https://github.com/x/vidfetch.exe".into(), "86c5e8".into()))
        );
        // No checksum: nothing to check it against, so nothing to install.
        let bare = serde_json::json!({ "tag_name": "v1.0.0", "assets": [
            { "name": "vidfetch.exe", "browser_download_url": "https://github.com/x/vidfetch.exe" } ] });
        assert_eq!(release_of(&bare).unwrap().exe, None);
    }

    /// The real thing, from GitHub, into a scratch folder: the newest
    /// release replaces a stand-in, which is kept aside as the old copy.
    /// `cargo test installs -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn installs_the_newest_release_in_place() {
        let dir = std::env::temp_dir().join("vidfetch-update-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("vidfetch.exe");
        std::fs::write(&exe, b"MZ the old one").unwrap();
        let stop = AtomicBool::new(false);
        let r = latest(&stop).unwrap().unwrap();
        println!("newest: {}", r.tag);
        let put = install_at(&r, &exe, &stop).unwrap().unwrap();
        assert_eq!(put, exe);
        let new = std::fs::read(&exe).unwrap();
        assert!(new.len() > 100_000 && new.starts_with(b"MZ"));
        assert_eq!(std::fs::read(old_copy(&exe)).unwrap(), b"MZ the old one");
        assert!(!dir.join("vidfetch.new.exe").exists());
        // A file that does not match is refused, and nothing is moved.
        let mut wrong = r.clone();
        if let Some((_, sum)) = &mut wrong.exe {
            *sum = "0".repeat(64);
        }
        assert!(install_at(&wrong, &exe, &stop).is_err());
        assert_eq!(std::fs::read(&exe).unwrap(), new);
        let _ = std::fs::remove_dir_all(&dir);
        println!("installed {} bytes, checked", new.len());
    }

    /// Windows and screen readers read the version from the resource, not from Cargo.toml.
    #[test]
    fn the_file_properties_have_the_same_version() {
        let rc = include_str!("../vidfetch.rc");
        let number = env!("CARGO_PKG_VERSION").split('-').next().unwrap();
        let commas = format!("{},0", number.replace('.', ","));
        let after = |word: &str| {
            let line = rc.lines().find(|l| l.trim_start().starts_with(word));
            line.unwrap().trim_start()[word.len()..].trim().to_string()
        };
        assert_eq!(after("FILEVERSION"), commas);
        assert_eq!(after("PRODUCTVERSION"), commas);
        assert_eq!(after("VALUE \"FileVersion\","), format!("\"{number}.0\""));
        assert_eq!(after("VALUE \"ProductVersion\","), format!("\"{number}\""));
    }

    #[test]
    fn versions_compare_as_numbers() {
        assert!(is_newer("v0.7.0-beta.2", "0.7.0-beta.1"));
        assert!(is_newer("v0.7.0-beta.10", "0.7.0-beta.9"));
        assert!(is_newer("v0.7.0", "0.7.0-beta.9"));
        assert!(is_newer("v0.10.0-beta.1", "0.9.0"));
        assert!(!is_newer("v0.7.0-beta.1", "0.7.0-beta.1"));
        assert!(!is_newer("v0.6.0", "0.7.0-beta.1"));
    }
}
