//! Complete answers that lack a labelled use, whichever sample labelled it.
//!
//! D and E decide whether the floor for false completeness was tested enough. But a labelled use
//! that is missing from any complete answer proves that answer false, so it fails the floor too.
//! See "Floors" in the plan.

use std::collections::BTreeSet;

use super::{at, text, Kind, Repository, Use};
use crate::sample::draw::Place;
use crate::Result;

/// One use that a label names.
struct Labelled {
    /// The unit, whole answer or folder answer with the label.
    by: (Kind, usize),
    site: Place,
    /// The symbol and its other declarations.
    targets: Vec<Place>,
    name: String,
    in_the_copy: InCopy,
}

enum InCopy {
    Yes,
    No,
    /// The label of a unit does not say whether the use is linked through a file that the copy
    /// lacks.
    Open,
}

/// The complete answers that lack a labelled use.
#[derive(Default)]
pub struct Proven {
    /// By name.
    pub whole: BTreeSet<String>,
    pub copy: BTreeSet<String>,
    /// Those that may lack it because of a file that is not in the copy.
    pub open: BTreeSet<String>,
    /// By the place of the symbol.
    pub folders: BTreeSet<String>,
    /// Whose labels show it.
    pub by: BTreeSet<(Kind, usize)>,
}

/// How an answer in a folder is named here.
pub fn key(symbol: &Place) -> String {
    format!("{}:{}:{}", symbol.path, symbol.line, symbol.column)
}

impl Repository {
    fn labelled(&self, reading: usize, corrected: bool) -> Result<Vec<Labelled>> {
        let missing = self.sealed["not_in_the_copy"].as_object();
        let lacks = |place: &Place| missing.is_some_and(|m| m.contains_key(&place.path));
        let nothing_lacks = missing.is_none_or(|m| m.is_empty());
        let mut all = Vec::new();
        for unit in self.labels.keys() {
            let site = at(&self.sealed["units"][format!("{unit:06}")])?;
            for label in self.by(*unit, reading, corrected)? {
                for reference in &label.references {
                    let first = &reference.targets[0];
                    let in_the_copy = if lacks(&site) || lacks(first) {
                        InCopy::No
                    } else if nothing_lacks {
                        InCopy::Yes
                    } else {
                        InCopy::Open
                    };
                    all.push(Labelled {
                        by: (Kind::Unit, *unit),
                        site: site.clone(),
                        targets: reference.targets.clone(),
                        name: self.names[first].clone(),
                        in_the_copy,
                    });
                }
            }
        }
        for (part, kind, claims, new) in [
            ("d", Kind::Whole, &self.whole, &self.whole_corrected),
            ("e", Kind::Folder, &self.folders, &self.folders_corrected),
        ] {
            for (claim, asked) in claims.iter().zip(self.asked(part)) {
                let labels = claim.by(reading, corrected, new);
                let uses: Vec<&Use> = labels.into_iter().flatten().flatten().collect();
                for one in uses {
                    all.push(Labelled {
                        by: (kind, claim.number),
                        site: one.place.clone(),
                        targets: vec![at(&asked["symbol"])?],
                        name: text(asked, "name")?.to_string(),
                        in_the_copy: if self.there("copy", one) {
                            InCopy::Yes
                        } else {
                            InCopy::No
                        },
                    });
                }
            }
        }
        Ok(all)
    }

    /// Every complete answer that the labels of this reading prove false.
    pub fn proven(&self, reading: usize, corrected: bool) -> Result<Proven> {
        let mut proven = Proven::default();
        for one in self.labelled(reading, corrected)? {
            let lacks = |scope: &str| {
                let answer = self.answers.get(&(scope.to_string(), one.name.clone()));
                answer.is_some_and(|answer| answer.complete && !answer.uses.contains(&one.site))
            };
            let mut found = false;
            if lacks("whole") {
                found = true;
                proven.whole.insert(one.name.clone());
            }
            let copy = match one.in_the_copy {
                InCopy::Yes => Some(&mut proven.copy),
                InCopy::Open => Some(&mut proven.open),
                InCopy::No => None,
            };
            if let Some(copy) = copy.filter(|_| lacks("copy")) {
                found = true;
                copy.insert(one.name.clone());
            }
            for symbol in &one.targets {
                let Some(uses) = self.in_folders.get(symbol) else {
                    continue;
                };
                // The question was about the folder of the symbol's file.
                let folder = symbol
                    .path
                    .rsplit_once('/')
                    .map_or("", |(folder, _)| folder);
                let rest = one.site.path.strip_prefix(folder);
                let inside = rest.is_some_and(|rest| rest.starts_with('/'));
                if inside && !uses.contains(&one.site) {
                    found = true;
                    proven.folders.insert(key(symbol));
                }
            }
            if found {
                proven.by.insert(one.by);
            }
        }
        // What one label proves is not open any more.
        proven.open.retain(|name| !proven.copy.contains(name));
        Ok(proven)
    }
}
