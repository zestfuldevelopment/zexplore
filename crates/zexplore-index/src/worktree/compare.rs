//! How the files on disk compare with the commit and the Git index.
use std::collections::{BTreeMap, HashMap};

use unicode_normalization::UnicodeNormalization;

use super::git::{Facts, Git, LINK, Recorded, SUBMODULE, Tree};
use super::stamp::Stamp;
use super::{Collision, Entry, Listing, Reading, read, scope};
use crate::snapshot::ContentState;

pub(crate) struct Compare<'a> {
    pub git: &'a Git<'a>,
    /// Whether the caller was granted the whole repository.
    pub whole_grant: bool,
}

impl Compare<'_> {
    /// Whether Git would report a change in scope.
    pub fn uncommitted(
        &self,
        facts: &Facts,
        readings: &mut BTreeMap<String, Reading>,
        listing: &Listing,
    ) -> Option<bool> {
        let untracked = |path: &String| !facts.index.tree.contains_key(path);
        if facts.commit.tree != facts.index.tree || !facts.index.unmerged.is_empty() {
            return Some(true);
        }
        // From here on, a name that this filesystem spells in another way settles nothing.
        let mut unsure = !listing.collisions.is_empty();
        unsure |= !listing.skipped.is_empty();
        let respelled = |path: &String| {
            let same = |c: &Collision| c.recorded == *path || c.on_disk == *path;
            listing.collisions.iter().any(same)
        };
        let new = |(path, reading): (&String, &Reading)| {
            untracked(path) && !respelled(path) && reading.entry != Entry::Unread
        };
        if readings.iter().any(new) {
            return Some(true);
        }
        let mut converted = Vec::new();
        for (path, recorded) in &facts.index.tree {
            if respelled(path) {
                continue;
            }
            let Some(reading) = readings.get(path) else {
                if facts.index.sparse.contains(path) {
                    continue;
                }
                // Below a directory that could not be listed, a missing file proves nothing.
                if readings.iter().any(|(above, reading)| {
                    reading.entry == Entry::Unread && scope::is_within(path, above)
                }) {
                    unsure = true;
                    continue;
                }
                return Some(true);
            };
            match (&reading.entry, recorded.mode.as_str()) {
                (Entry::Unread, _) => unsure = true,
                (Entry::Submodule { commit: None }, SUBMODULE) => {}
                // Changes inside a submodule are not looked for.
                (Entry::Submodule { commit }, SUBMODULE) => {
                    if commit.as_ref() != Some(&recorded.object) {
                        return Some(true);
                    }
                    unsure = true;
                }
                (Entry::Link { .. }, LINK) => {
                    if reading.object.as_ref() != Some(&recorded.object) {
                        return Some(true);
                    }
                }
                (Entry::File { .. }, mode) if mode != LINK && mode != SUBMODULE => {
                    let executable = reading.stamp.as_ref().is_some_and(Stamp::is_executable);
                    let mode_differs = executable != recorded.is_executable();
                    if cfg!(unix) && mode_differs && self.git.flag("core.filemode") != Some(false) {
                        return Some(true);
                    }
                    if reading.object.as_ref() != Some(&recorded.object) {
                        converted.push((path.as_str(), recorded));
                    }
                }
                // Without support for links, Git writes the target into an ordinary file.
                (Entry::File { .. }, LINK) if reading.object.as_ref() == Some(&recorded.object) => {
                }
                _ => return Some(true),
            }
        }
        match self.any_edited(&facts.head.object_format, &converted, readings) {
            Some(true) => Some(true),
            Some(false) if !unsure => Some(false),
            _ => None,
        }
    }

    /// Of files whose bytes differ from what Git recorded, whether any was edited. Git may have
    /// converted the line endings of the others, or passed them through a filter. Filters are
    /// commands, so they are not run and the answer is then unknown.
    fn any_edited(
        &self,
        format: &str,
        differing: &[(&str, &Recorded)],
        readings: &mut BTreeMap<String, Reading>,
    ) -> Option<bool> {
        if differing.is_empty() {
            return Some(false);
        }
        let paths: Vec<&str> = differing.iter().map(|(path, _)| *path).collect();
        // `.gitattributes` above a limited grant may not be read, and may not shape the answer.
        let attributes = if self.whole_grant {
            Some(self.git.attributes(&paths).ok()?)
        } else {
            None
        };
        let converts_all = self
            .git
            .setting("core.autocrlf")
            .is_some_and(|value| matches!(value.to_lowercase().as_str(), "true" | "input"));
        let mut unknown = false;
        for (path, recorded) in differing {
            let attribute = |name: &str| {
                let of = attributes.as_ref()?.get(*path)?;
                let value = of.get(name)?.as_str();
                (value != "unspecified").then_some(value)
            };
            let on = |name: &str| attribute(name).is_some_and(|value| value != "unset");
            if on("filter") || on("ident") || on("working-tree-encoding") {
                unknown = true;
                continue;
            }
            let reading = readings.get_mut(*path)?;
            if reading.unix_object.is_none() {
                let bytes = std::fs::read(self.git.root.join(path)).ok()?;
                let sha256 = read::sha256(&bytes);
                if reading.entry != (Entry::File { sha256 }) {
                    // It changed again since it was read.
                    return None;
                }
                let unix = without_carriage_returns(&bytes);
                reading.unix_object = read::object_name(format, &unix);
            }
            if reading.unix_object.as_ref() != Some(&recorded.object) {
                return Some(true);
            }
            if attributes.is_none() {
                unknown = true;
                continue;
            }
            let binary = attribute("text") == Some("unset") || attribute("crlf") == Some("unset");
            let converts = on("text") || on("eol") || on("crlf") || converts_all;
            if binary || !converts {
                return Some(true);
            }
        }
        if unknown { None } else { Some(false) }
    }
}

fn without_carriage_returns(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    for (i, byte) in bytes.iter().enumerate() {
        if !(*byte == b'\r' && bytes.get(i + 1) == Some(&b'\n')) {
            out.push(*byte);
        }
    }
    out
}

/// Recorded paths that are missing under their own name while another spelling is there.
pub(crate) fn collisions(tracked: &Tree, readings: &BTreeMap<String, Reading>) -> Vec<Collision> {
    let missing: Vec<_> = tracked
        .keys()
        .filter(|path| !readings.contains_key(*path))
        .collect();
    if missing.is_empty() {
        return Vec::new();
    }
    let fold = |path: &str| path.nfc().flat_map(char::to_lowercase).collect::<String>();
    let on_disk: HashMap<String, &String> =
        readings.keys().map(|path| (fold(path), path)).collect();
    let collision = |recorded: &String| {
        let on_disk = (*on_disk.get(&fold(recorded))?).clone();
        let recorded = recorded.clone();
        Some(Collision { recorded, on_disk })
    };
    missing.into_iter().filter_map(collision).collect()
}

pub(crate) fn content_state(
    facts: &Facts,
    readings: &BTreeMap<String, Reading>,
    listing: &Listing,
    ignored: bool,
) -> ContentState {
    let unknown = !listing.collisions.is_empty()
        || !listing.skipped.is_empty()
        || facts
            .commit
            .tree
            .values()
            .any(|recorded| recorded.mode == SUBMODULE)
        || readings
            .values()
            .any(|reading| matches!(reading.entry, Entry::Unread | Entry::Submodule { .. }));
    if unknown {
        return ContentState::Unknown;
    }
    let same = |(path, recorded): (&String, &Recorded)| {
        readings.get(path).is_some_and(|reading| {
            let is_link = matches!(reading.entry, Entry::Link { .. });
            is_link == (recorded.mode == LINK) && reading.object.as_ref() == Some(&recorded.object)
        })
    };
    if facts.head.base.is_some()
        && !ignored
        && readings.len() == facts.commit.tree.len()
        && facts.commit.tree.iter().all(same)
    {
        ContentState::ExactCommit
    } else {
        ContentState::CommitPlusChanges
    }
}
