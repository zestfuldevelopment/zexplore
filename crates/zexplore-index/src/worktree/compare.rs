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
        // Nor does a path that could not be read, whether Git tracks it or not.
        unsure |= readings
            .values()
            .any(|reading| reading.entry == Entry::Unread);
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
                    continue;
                }
                return Some(true);
            };
            match (&reading.entry, recorded.mode.as_str()) {
                (Entry::Unread, _) => {}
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
                    if cfg!(unix) && mode_differs && facts.settings.executable {
                        return Some(true);
                    }
                    if reading.object.as_ref() != Some(&recorded.object) {
                        converted.push((path.as_str(), recorded));
                    }
                }
                // Where Git does not make links, it writes the target into an ordinary file.
                (Entry::File { .. }, LINK)
                    if !facts.settings.links
                        && reading.object.as_ref() == Some(&recorded.object) => {}
                _ => return Some(true),
            }
        }
        match self.any_edited(facts, &converted, readings) {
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
        facts: &Facts,
        differing: &[(&str, &Recorded)],
        readings: &mut BTreeMap<String, Reading>,
    ) -> Option<bool> {
        if differing.is_empty() {
            return Some(false);
        }
        if !self.whole_grant {
            // `.gitattributes` above the grant may decide this, and it may not be read.
            return None;
        }
        let paths: Vec<&str> = differing.iter().map(|(path, _)| *path).collect();
        let attributes = self.git.attributes(&paths).ok()?;
        let mut unknown = false;
        for (path, recorded) in differing {
            let of = attributes.get(*path)?;
            let attribute = |name: &str| of.get(name).map_or("unspecified", String::as_str);
            let is_off = |name: &str| matches!(attribute(name), "unspecified" | "unset");
            let others = ["filter", "ident", "working-tree-encoding"];
            if !others.into_iter().all(is_off) {
                unknown = true;
                continue;
            }
            let conversion = conversion(attribute, facts.settings.converts);
            if conversion == Conversion::Never {
                return Some(true);
            }
            let reading = readings.get_mut(*path)?;
            if reading.unix.is_none() {
                let bytes = read::bytes(&self.git.root.join(path), self.git.budget).ok()?;
                let sha256 = read::sha256(&bytes);
                if reading.entry != (Entry::File { sha256 }) {
                    // It changed again since it was read.
                    return None;
                }
                let unix = without_carriage_returns(&bytes);
                let object = read::object_name(&facts.head.object_format, &unix)?;
                let looks = looks(&bytes);
                reading.unix = Some(Unix { object, looks });
            }
            let unix = reading.unix.as_ref()?;
            match (conversion, unix.looks) {
                (Conversion::IfText, Looks::Binary) => return Some(true),
                _ if unix.object != recorded.object => return Some(true),
                (Conversion::IfText, Looks::Unclear) => unknown = true,
                _ => {}
            }
        }
        if unknown { None } else { Some(false) }
    }
}

/// A file as Git would record it if it converts the line endings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Unix {
    pub object: String,
    pub looks: Looks,
}

/// How Git would judge the contents of a file. It guesses from the share of control characters,
/// and that guess is not repeated here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Looks {
    /// No control character that text does not have.
    Text,
    /// A NUL, or a carriage return without a line feed. Git never converts such a file by itself.
    Binary,
    Unclear,
}

fn looks(bytes: &[u8]) -> Looks {
    let lone = |(i, byte): (usize, &u8)| *byte == b'\r' && bytes.get(i + 1) != Some(&b'\n');
    if bytes.contains(&0) || bytes.iter().enumerate().any(lone) {
        return Looks::Binary;
    }
    let plain = |byte: &u8| matches!(byte, 8 | b'\t' | b'\n' | 12 | b'\r' | 27 | 32..=126 | 128..);
    if bytes.iter().all(plain) {
        Looks::Text
    } else {
        Looks::Unclear
    }
}

/// When Git turns CR LF into LF as it records a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Conversion {
    Always,
    Never,
    IfText,
}

/// The order in which Git looks: `text`, then the older `crlf`, then `eol`, then its setting.
fn conversion<'a>(attribute: impl Fn(&str) -> &'a str, setting: bool) -> Conversion {
    for name in ["text", "crlf"] {
        match attribute(name) {
            "set" | "input" => return Conversion::Always,
            "unset" => return Conversion::Never,
            "auto" => return Conversion::IfText,
            _ => {}
        }
    }
    match attribute("eol") {
        "lf" | "crlf" => Conversion::Always,
        _ if setting => Conversion::IfText,
        _ => Conversion::Never,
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
