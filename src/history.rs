//! What the user played lately, downloads and videos online alike (log
//! entry 3, idea 9): `%APPDATA%\VidFetch\history.json`, newest first. Each is
//! known by the same key as its place (places.rs), so the list can say where
//! the user stopped, and Enter carries on from there.

use std::path::{Path, PathBuf};

use crate::config::Config;

/// How many are kept.
const KEPT: usize = 100;

#[derive(Clone, Debug, PartialEq)]
pub struct Played {
    /// A file's path, or "youtube:" and the video's id.
    pub key: String,
    pub name: String,
    /// Seconds since 1970.
    pub when: i64,
    /// The web address a download came from; empty if not known, or for one
    /// played online. Kept here, as deleting the file forgets it elsewhere.
    pub page: String,
}

impl Played {
    /// The YouTube video, for one played online.
    pub fn video(&self) -> Option<&str> {
        self.key.strip_prefix("youtube:")
    }

    /// A download whose file has been deleted, not one on a drive that is
    /// not connected.
    fn deleted(&self) -> bool {
        let file = Path::new(&self.key);
        self.video().is_none()
            && !file.exists()
            && file.ancestors().last().is_some_and(Path::exists)
    }
}

fn path() -> Option<PathBuf> {
    Some(Config::dir()?.join("history.json"))
}

pub fn load() -> Vec<Played> {
    let Some(p) = path() else { return Vec::new() };
    let text = std::fs::read_to_string(p).unwrap_or_default();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| {
            Some(Played {
                key: e["key"].as_str()?.to_string(),
                name: e["name"].as_str().unwrap_or_default().to_string(),
                when: e["when"].as_i64().unwrap_or(0),
                page: e["page"].as_str().unwrap_or_default().to_string(),
            })
        })
        .collect()
}

fn save(all: &[Played]) {
    let Some(p) = path() else { return };
    let v: Vec<serde_json::Value> = all
        .iter()
        .map(
            |e| serde_json::json!({ "key": e.key, "name": e.name, "when": e.when, "page": e.page }),
        )
        .collect();
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let part = p.with_extension("part");
    if std::fs::write(&part, serde_json::to_string_pretty(&v).unwrap_or_default()).is_ok() {
        let _ = std::fs::rename(&part, &p);
    }
}

/// Puts `key`, called `name`, first in the list.
pub fn record(key: &str, name: &str) {
    let mut all = load();
    let page = all.iter().find(|e| e.key == key).map(|e| e.page.clone());
    all.retain(|e| e.key != key);
    all.insert(
        0,
        Played {
            key: key.to_string(),
            name: name.to_string(),
            when: crate::youtube::now(),
            page: page.unwrap_or_default(),
        },
    );
    all.truncate(KEPT);
    save(&all);
}

/// Notes where the downloads in the list came from, as `source` knows, before
/// a deletion makes it forgotten.
pub fn learn(source: impl Fn(&Path) -> Option<String>) {
    let mut all = load();
    if learn_in(&mut all, source) {
        save(&all);
    }
}

fn learn_in(all: &mut [Played], source: impl Fn(&Path) -> Option<String>) -> bool {
    let mut changed = false;
    for e in all.iter_mut() {
        if e.video().is_none() && e.page.is_empty() {
            if let Some(page) = source(Path::new(&e.key)) {
                e.page = page;
                changed = true;
            }
        }
    }
    changed
}

/// The list to show. A download from YouTube that has been deleted is from
/// now on the video itself, played online from where the user stopped.
/// `video` gives a YouTube address's video.
pub fn settled(video: impl Fn(&str) -> Option<String>) -> Vec<Played> {
    let mut all = load();
    let moves = settle(&mut all, video);
    for (file, online) in &moves {
        crate::places::carry(file, online);
    }
    if !moves.is_empty() {
        save(&all);
    }
    all
}

/// The keys changed, from and to. Where the video was also played online, the
/// later of the two stays, with its own place.
fn settle(all: &mut Vec<Played>, video: impl Fn(&str) -> Option<String>) -> Vec<(String, String)> {
    let mut moves = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut kept = Vec::new();
    for mut e in std::mem::take(all) {
        let from = e.key.clone();
        if e.deleted() {
            if let Some(id) = video(&e.page) {
                e.key = crate::places::of_video(&id);
                e.page = String::new();
            }
        }
        if seen.insert(e.key.clone()) {
            if from != e.key {
                moves.push((from, e.key.clone()));
            }
            kept.push(e);
        }
    }
    *all = kept;
    moves
}

pub fn remove(key: &str) {
    let mut all = load();
    all.retain(|e| e.key != key);
    save(&all);
}

/// A file or folder was moved or renamed: its entries follow.
pub fn moved(from: &std::path::Path, to: &std::path::Path) {
    let mut all = load();
    let mut changed = false;
    for e in all.iter_mut() {
        if let Ok(rest) = std::path::Path::new(&e.key).strip_prefix(from) {
            let to = if rest.as_os_str().is_empty() {
                to.to_path_buf()
            } else {
                to.join(rest)
            };
            e.key = to.display().to_string();
            changed = true;
        }
    }
    if changed {
        save(&all);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_deleted_download_becomes_its_video() {
        let gone = |n: &str| std::env::temp_dir().join(n).display().to_string();
        let e = |key: String, page: &str| Played {
            key,
            name: "Song".into(),
            when: 1,
            page: page.into(),
        };
        let yt = "https://www.youtube.com/watch?v=aaaaaaaaaaa";
        let id = |p: &str| p.split_once("v=").map(|(_, id)| id.to_string());
        let mut all = vec![
            e(gone("vf-none-1.m4a"), ""),
            e(gone("vf-none-2.m4a"), "https://example.com/a"),
            e(gone("vf-none-3.m4a"), ""),
        ];
        let third = gone("vf-none-1.m4a");
        assert!(learn_in(&mut all, |p| (p == Path::new(&third))
            .then(|| yt.to_string())));
        // The same video played online earlier is not listed twice.
        all.push(e("youtube:aaaaaaaaaaa".into(), ""));
        let moves = settle(&mut all, id);
        assert_eq!(moves, [(third, "youtube:aaaaaaaaaaa".to_string())]);
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].video(), Some("aaaaaaaaaaa"));
        // Not from YouTube, or not known: as they were.
        assert_eq!(all[1].page, "https://example.com/a");
        assert_eq!(all[2].key, gone("vf-none-3.m4a"));
        // One still there stays a download, as does one on no drive.
        let here = std::env::current_exe().unwrap().display().to_string();
        let mut all = vec![e(here, yt), e("?:\\a.m4a".into(), yt)];
        assert!(settle(&mut all, id).is_empty());
    }
}
