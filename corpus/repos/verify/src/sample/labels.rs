//! Reads the labels of the accuracy sample (EXP-ACC-001). The format is in
//! `docs/evaluation/unseen-code.md`, under "Labelling".
//!
//! A fault names a unit and one of a few causes. It never says what the tool
//! expected there, because that could show what the engine said.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use super::draw::Place;
use super::{lex, readable};

/// The names on each line of a file, with their columns.
type Lines<'a> = BTreeMap<usize, Vec<(usize, &'a str)>>;

/// The source, with every name in it by file and line.
pub struct Index<'a> {
    pub files: &'a BTreeMap<String, String>,
    /// What the copy for D does not hold: files that zexplore cannot read,
    /// symlinks and submodules.
    missing: &'a BTreeSet<String>,
    names: BTreeMap<&'a str, Lines<'a>>,
}

impl<'a> Index<'a> {
    pub fn new(files: &'a BTreeMap<String, String>, missing: &'a BTreeSet<String>) -> Index<'a> {
        let mut names: BTreeMap<&str, Lines> = BTreeMap::new();
        for (path, source) in files {
            let Some((language, jsx)) = readable::grammar(path) else {
                continue;
            };
            let (mut line, mut start) = (1, 0);
            let by_line = names.entry(path).or_default();
            for (from, to) in lex::names(language, jsx, source) {
                while let Some(end) = source[start..from].find('\n') {
                    line += 1;
                    start += end + 1;
                }
                by_line
                    .entry(line)
                    .or_default()
                    .push((from - start + 1, &source[from..to]));
            }
        }
        Index {
            files,
            missing,
            names,
        }
    }

    /// The names on one line, with their columns.
    pub fn on_line(&self, path: &str, line: usize) -> &[(usize, &'a str)] {
        let lines = self.names.get(path);
        lines
            .and_then(|lines| lines.get(&line))
            .map_or(&[], Vec::as_slice)
    }

    /// Every name in the files of one language, with its place.
    pub fn all(&self, language: &str) -> impl Iterator<Item = (Place, &'a str)> + '_ {
        let of = |path: &str| readable::grammar(path).map(|(language, _)| language);
        let files = self.names.iter();
        let language = language.to_string();
        files
            .filter(move |(path, _)| of(path) == Some(&language))
            .flat_map(|(path, lines)| {
                lines.iter().flat_map(move |(line, names)| {
                    names.iter().map(move |(column, word)| {
                        let path = path.to_string();
                        let (line, column) = (*line, *column);
                        (Place { path, line, column }, *word)
                    })
                })
            })
    }

    /// The files of one language, also those without a name.
    pub fn paths(&self, language: &str) -> Vec<&'a str> {
        let of = |path: &str| readable::grammar(path).map(|(language, _)| language);
        let paths = self.names.keys().copied();
        paths.filter(|path| of(path) == Some(language)).collect()
    }

    pub fn line(&self, path: &str, line: usize) -> Option<&'a str> {
        let text = self
            .files
            .get(path)?
            .split('\n')
            .nth(line.checked_sub(1)?)?;
        Some(text.trim_end_matches('\r'))
    }

    /// Whether a character starts at this place.
    pub fn exists(&self, place: &Place) -> bool {
        self.line(&place.path, place.line).is_some_and(|text| {
            (1..=text.len()).contains(&place.column) && text.is_char_boundary(place.column - 1)
        })
    }

    /// The name at a place, or an empty text if none starts there. In a string
    /// or a comment, or where the lexer missed a name, it is the word there.
    pub fn word(&self, place: &Place) -> &'a str {
        let names = self.on_line(&place.path, place.line);
        if let Some((_, word)) = names.iter().find(|(column, _)| *column == place.column) {
            return word;
        }
        if !self.exists(place) {
            return "";
        }
        let text = self.line(&place.path, place.line).unwrap_or("");
        let language = readable::grammar(&place.path).map_or("", |(language, _)| language);
        let at = place.column - 1;
        lex::text_name(language, text, at).map_or("", |length| &text[at..at + length])
    }

    /// Where the name itself starts, if a tool counts `r#`, `#` or a quote as
    /// a part of it.
    pub fn normal(&self, place: &Place) -> Place {
        let text = self.line(&place.path, place.line).unwrap_or("");
        let rest = text.get(place.column.saturating_sub(1)..).unwrap_or("");
        let language = readable::grammar(&place.path).map(|(language, _)| language);
        let shift = match language {
            Some("rust") if rest.starts_with("r#") => 2,
            Some("typescript") if rest.starts_with(['#', '\'', '"']) => 1,
            Some("python") if rest.starts_with(['\'', '"']) => 1,
            _ => 0,
        };
        let inside = Place {
            column: place.column + shift,
            ..place.clone()
        };
        if self.word(&inside).is_empty() {
            place.clone()
        } else {
            inside
        }
    }

    fn named(&self, path: &str, line: usize, name: &str) -> Result<Place, Cause> {
        let at = |column| Place {
            path: path.to_string(),
            line,
            column,
        };
        let names = self.on_line(path, line);
        let known = names.iter().filter(|(_, word)| *word == name);
        let mut columns: Vec<usize> = known.map(|(column, _)| *column).collect();
        if columns.is_empty() && !name.is_empty() {
            // Not in code that the lexer knows, so look at the text.
            let length = self.line(path, line).map_or(0, str::len);
            columns = (1..=length)
                .filter(|column| self.word(&at(*column)) == name)
                .collect();
        }
        match columns.as_slice() {
            [] => Err(Cause::NoPlace),
            [column] => Ok(at(*column)),
            _ => Err(Cause::Ambiguous),
        }
    }

    /// Whether the copy for D lacks this path, or a submodule that holds it.
    fn is_missing(&self, path: &str) -> bool {
        let mut ancestors = std::path::Path::new(path).ancestors();
        ancestors.any(|part| {
            part.to_str()
                .is_some_and(|part| self.missing.contains(part))
        })
    }

    /// Reads a place from the front of `words` and says how many it used.
    /// Without a name of its own, it holds the name `name`.
    fn place(&self, words: &[&str], name: &str) -> Result<(Place, usize), Cause> {
        let number = |text: &str| text.parse::<usize>().ok();
        // A path can hold a space, so read on to the first `:<line>`.
        for used in 1..=words.len() {
            let text = words[..used].join(" ");
            let Some((front, last)) = text.rsplit_once(':') else {
                continue;
            };
            let Some(last) = number(last) else {
                continue;
            };
            if let Some((path, Some(line))) = front.rsplit_once(':').map(|(p, l)| (p, number(l))) {
                let place = Place {
                    path: path.to_string(),
                    line,
                    column: last,
                };
                return self
                    .exists(&place)
                    .then_some((place, used))
                    .ok_or(Cause::NoPlace);
            }
            let next = words.get(used).copied();
            let own = next.filter(|word| !after_place(word));
            let place = self.named(front, last, own.unwrap_or(name))?;
            return Ok((place, used + usize::from(own.is_some())));
        }
        Err(Cause::NoPlace)
    }
}

const KINDS: [&str; 5] = ["calls", "references", "imports", "re_exports", "implements"];
const REQUIRES: [&str; 3] = ["syntax", "types", "expansion"];

/// Words that can follow a place, so they are not a name there. A symbol with
/// one of these names needs its column.
fn after_place(word: &str) -> bool {
    REQUIRES.contains(&word) || KINDS.contains(&word) || ["via", "also"].contains(&word)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    NoEntry,
    Invalid,
    NoPlace,
    Ambiguous,
    /// The entry does not start with the marked name.
    OtherName,
    /// A use outside the folder that the question is about.
    OtherFolder,
    /// The settled label is not the decision of the two readers.
    NotDecided,
    Fixed,
}

impl fmt::Display for Cause {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Cause::NoEntry => "no entry",
            Cause::Invalid => "not a valid entry",
            Cause::NoPlace => "no such place",
            Cause::Ambiguous => "ambiguous, give the column",
            Cause::OtherName => "does not repeat the marked name",
            Cause::OtherFolder => "not in the folder",
            Cause::NotDecided => "not what the readers decided",
            Cause::Fixed => "changed after it was fixed",
        })
    }
}

/// `at` is a unit, or a line of the file if no unit can be read from it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fault {
    pub at: String,
    pub cause: Cause,
}

fn fault(unit: usize, cause: Cause) -> Fault {
    Fault {
        at: format!("unit {unit}"),
        cause,
    }
}

/// The words of each entry by unit, without notes.
pub type Facts<'t> = BTreeMap<usize, Vec<Vec<&'t str>>>;

pub fn facts(text: &str) -> Result<Facts<'_>, Vec<Fault>> {
    let mut facts = Facts::new();
    let mut faults = Vec::new();
    for (at, line) in text.lines().enumerate() {
        let words: Vec<&str> = line
            .split_whitespace()
            .take_while(|word| !word.starts_with('#'))
            .collect();
        let Some((unit, words)) = words.split_first() else {
            continue;
        };
        match unit.parse() {
            Ok(unit) if !words.is_empty() => {
                facts.entry(unit).or_default().push(words.to_vec());
            }
            _ => faults.push(Fault {
                at: format!("line {}", at + 1),
                cause: Cause::Invalid,
            }),
        }
    }
    if faults.is_empty() {
        Ok(facts)
    } else {
        Err(faults)
    }
}

/// What a name is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Role {
    Local,
    External,
    Keyword,
    Unmeasured,
    Definition,
    Unresolvable,
    Reference {
        kind: String,
        dispatch: bool,
        target: Place,
        /// Its other declarations, such as overload signatures. A match on one is right too.
        also: Vec<Place>,
        requires: String,
    },
    /// The new name in an import or re-export. It is no site of the target, so a report of the
    /// target here is ignored.
    Alias {
        target: Place,
        also: Vec<Place>,
    },
}

/// The places after each `also`. They hold the name `name`, like the target.
fn also(
    index: &Index,
    mut words: &[&str],
    target: &Place,
    name: &str,
) -> Result<Vec<Place>, Cause> {
    let mut found = Vec::new();
    while let Some((first, rest)) = words.split_first() {
        if *first != "also" {
            return Err(Cause::Invalid);
        }
        let (place, used) = index.place(rest, name)?;
        if place == *target || found.contains(&place) {
            return Err(Cause::Invalid);
        }
        found.push(place);
        words = &rest[used..];
    }
    found.sort();
    Ok(found)
}

/// The entries of the name at `place`, without the name that each one repeats. It shows that the
/// labeller looked at the marked name, and not at one beside it.
pub fn repeated<'t>(
    index: &Index,
    place: &Place,
    entries: &[Vec<&'t str>],
) -> Result<Vec<Vec<&'t str>>, Cause> {
    let word = index.word(place);
    let rest = entries.iter().map(|words| match words.split_first() {
        Some((name, [])) if *name == word => Err(Cause::Invalid),
        Some((name, rest)) if *name == word => Ok(rest.to_vec()),
        _ => Err(Cause::OtherName),
    });
    rest.collect()
}

/// The roles of the name at `place`.
pub fn roles(index: &Index, place: &Place, entries: &[Vec<&str>]) -> Result<Vec<Role>, Cause> {
    let mut roles = Vec::new();
    for words in entries {
        let role = match words.as_slice() {
            ["local"] => Role::Local,
            ["external"] => Role::External,
            ["none"] => Role::Keyword,
            ["unmeasured"] => Role::Unmeasured,
            ["definition"] => Role::Definition,
            ["unresolvable"] => Role::Unresolvable,
            ["alias", rest @ ..] => {
                let (target, used) = index.place(rest, index.word(place))?;
                let also = also(index, &rest[used..], &target, index.word(&target))?;
                Role::Alias { target, also }
            }
            words => {
                let dispatch = words[0] == "dispatch";
                let words = &words[usize::from(dispatch)..];
                let Some((kind, rest)) = words.split_first().filter(|(k, _)| KINDS.contains(k))
                else {
                    return Err(Cause::Invalid);
                };
                let (target, used) = index.place(rest, index.word(place))?;
                let Some((requires, more)) = rest[used..].split_first() else {
                    return Err(Cause::Invalid);
                };
                if !REQUIRES.contains(requires) {
                    return Err(Cause::Invalid);
                }
                let also = also(index, more, &target, index.word(&target))?;
                Role::Reference {
                    kind: kind.to_string(),
                    dispatch,
                    target,
                    also,
                    requires: requires.to_string(),
                }
            }
        };
        if roles.contains(&role) {
            return Err(Cause::Invalid);
        }
        roles.push(role);
    }
    // These say that the name has no role that is measured or left out.
    let alone = [Role::Local, Role::External, Role::Keyword];
    if roles.len() > 1 && roles.iter().any(|role| alone.contains(role)) {
        return Err(Cause::Invalid);
    }
    // A new name has no other role. It can stand for two symbols, such as a type and a value.
    let aliases = roles.iter().filter(|r| matches!(r, Role::Alias { .. }));
    if ![0, roles.len()].contains(&aliases.count()) {
        return Err(Cause::Invalid);
    }
    Ok(roles)
}

/// A definition on a line of C.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Defined {
    pub place: Place,
    /// Whether a macro makes it, so that it exists only after expansion.
    pub expansion: bool,
}

/// The definitions on a line, in the order of their columns.
pub fn definitions(
    index: &Index,
    at: &Place,
    entries: &[Vec<&str>],
) -> Result<Vec<Defined>, Cause> {
    let mut found: Vec<Defined> = Vec::new();
    for words in entries {
        match words.as_slice() {
            ["none"] if entries.len() == 1 => {}
            ["defines", name, needs @ ..] if matches!(needs, [] | ["expansion"]) => {
                let place = match name.rsplit_once(':') {
                    None => index.named(&at.path, at.line, name)?,
                    // The lexer can miss a name, so compare the text itself.
                    Some((name, column)) => {
                        let column = column.parse().map_err(|_| Cause::Invalid)?;
                        let place = Place {
                            column,
                            ..at.clone()
                        };
                        let text = index.line(&at.path, at.line).unwrap_or("");
                        let there = index.exists(&place) && text[column - 1..].starts_with(name);
                        there.then_some(place).ok_or(Cause::NoPlace)?
                    }
                };
                if found.iter().any(|known| known.place == place) {
                    return Err(Cause::Invalid);
                }
                let expansion = !needs.is_empty();
                found.push(Defined { place, expansion });
            }
            _ => return Err(Cause::Invalid),
        }
    }
    found.sort();
    Ok(found)
}

/// One use of a symbol. `via` is a file that zexplore cannot read, if the use
/// reaches the symbol only through it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Use {
    pub place: Place,
    pub kind: String,
    pub via: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Whole {
    Uses(Vec<Use>),
    /// Another declaration of the symbol in this unit, such as an overload.
    Same(usize),
}

/// Every use of the symbol defined at `symbol`. Someone who does not see the
/// other symbols cannot say that this is the `same` as one of them.
pub fn whole(
    index: &Index,
    symbol: &Place,
    entries: &[Vec<&str>],
    sees_all: bool,
) -> Result<Whole, Cause> {
    if let [words] = entries {
        if let ["same", unit] = words.as_slice() {
            if !sees_all {
                return Err(Cause::Invalid);
            }
            return unit.parse().map(Whole::Same).map_err(|_| Cause::Invalid);
        }
    }
    let Some((end, sites)) = entries.split_last() else {
        return Err(Cause::NoEntry);
    };
    if end.as_slice() != ["end"] {
        return Err(Cause::NoEntry);
    }
    let mut uses: Vec<Use> = Vec::new();
    for words in sites {
        let ["site", rest @ ..] = words.as_slice() else {
            return Err(Cause::Invalid);
        };
        let (place, used) = index.place(rest, index.word(symbol))?;
        let (kind, via) = match &rest[used..] {
            [kind] => (*kind, None),
            [kind, "via", path @ ..] if !path.is_empty() => (*kind, Some(path.join(" "))),
            _ => return Err(Cause::Invalid),
        };
        if !KINDS.contains(&kind) || uses.iter().any(|u| u.place == place && u.kind == kind) {
            return Err(Cause::Invalid);
        }
        if let Some(path) = &via {
            if !index.is_missing(path) {
                let known = index.files.contains_key(path);
                return Err(if known {
                    Cause::Invalid
                } else {
                    Cause::NoPlace
                });
            }
        }
        let kind = kind.to_string();
        uses.push(Use { place, kind, via });
    }
    uses.sort_by(|a, b| (&a.place, &a.kind).cmp(&(&b.place, &b.kind)));
    Ok(Whole::Uses(uses))
}

/// Reads the entries of every unit in `wanted` with `read`. All faults are
/// returned together, so that they can be corrected in one go.
pub fn read<T, U>(
    facts: &Facts,
    wanted: &BTreeMap<usize, U>,
    read: impl Fn(&U, &[Vec<&str>]) -> Result<T, Cause>,
) -> (BTreeMap<usize, T>, Vec<Fault>) {
    let (mut found, mut faults) = (BTreeMap::new(), Vec::new());
    for (unit, about) in wanted {
        let entries = facts.get(unit).map_or(&[][..], Vec::as_slice);
        let result = if entries.is_empty() {
            Err(Cause::NoEntry)
        } else {
            read(about, entries)
        };
        match result {
            Ok(value) => drop(found.insert(*unit, value)),
            Err(cause) => faults.push(fault(*unit, cause)),
        }
    }
    (found, faults)
}

/// Units that have entries but are not in `wanted`.
pub fn unknown<U>(facts: &Facts, wanted: &BTreeMap<usize, U>) -> Vec<Fault> {
    let extra = facts.keys().filter(|unit| !wanted.contains_key(unit));
    extra.map(|unit| fault(*unit, Cause::Invalid)).collect()
}

/// Units whose entries differ from those that were fixed earlier.
pub fn changed(facts: &Facts, fixed: &Facts) -> Vec<Fault> {
    let changed = fixed
        .iter()
        .filter(|(unit, entries)| facts.get(unit) != Some(*entries));
    changed
        .map(|(unit, _)| fault(*unit, Cause::Fixed))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // Two similar names, `parse` and `parse_config`, and a caller of each.
    const LIB: &str = "def parse(x): return x\ndef parse_config(x): return x\n";
    const APP: &str =
        "from lib import parse, parse_config as pc\npc(parse(1)); parse(2)\nclass A: b = b\n";

    fn missing() -> BTreeSet<String> {
        ["glue.js", "sub"].map(str::to_string).into()
    }

    fn files() -> BTreeMap<String, String> {
        [("lib.py", LIB), ("my app.py", APP), ("glue.js", "x\n")]
            .map(|(path, text)| (path.to_string(), text.to_string()))
            .into()
    }

    fn at(path: &str, line: usize, column: usize) -> Place {
        let path = path.to_string();
        Place { path, line, column }
    }

    fn entries(text: &str) -> Vec<Vec<&str>> {
        let mut facts = facts(text).unwrap();
        facts.remove(&1).unwrap()
    }

    #[test]
    fn exp_acc_001_a_place_needs_a_column_only_when_it_is_ambiguous() {
        let files = files();
        let missing = missing();
        let index = Index::new(&files, &missing);
        let target = |site: &Place, text: &str| {
            let roles = roles(&index, site, &entries(text))?;
            match &roles[0] {
                Role::Reference { target, .. } => Ok(target.clone()),
                other => panic!("{other:?}"),
            }
        };
        let (parse, alias) = (at("my app.py", 2, 4), at("my app.py", 2, 1));
        assert_eq!(
            target(&parse, "1 calls lib.py:1 syntax"),
            Ok(at("lib.py", 1, 5))
        );
        // The alias `pc` names `parse_config`, and `parse` must not match it.
        let named = "1 calls lib.py:2 parse_config syntax  # an alias";
        assert_eq!(target(&alias, named), Ok(at("lib.py", 2, 5)));
        assert_eq!(
            target(&alias, "1 calls lib.py:2 syntax"),
            Err(Cause::NoPlace)
        );
        assert_eq!(
            target(&parse, "1 calls lib.py:2 syntax"),
            Err(Cause::NoPlace)
        );
        assert_eq!(
            target(&parse, "1 calls gone.py:2 syntax"),
            Err(Cause::NoPlace)
        );
        assert_eq!(
            target(&parse, "1 calls lib.py:2:99 syntax"),
            Err(Cause::NoPlace)
        );
        // A path with a space, and a line that holds the name twice.
        assert_eq!(
            target(&parse, "1 calls my app.py:2 syntax"),
            Err(Cause::Ambiguous)
        );
        let column = "1 dispatch calls my app.py:2:15 types";
        assert_eq!(target(&parse, column), Ok(at("my app.py", 2, 15)));
    }

    #[test]
    fn exp_acc_001_a_name_can_have_several_roles() {
        let files = files();
        let missing = missing();
        let index = Index::new(&files, &missing);
        let read = |text: &str| roles(&index, &at("my app.py", 2, 4), &entries(text));
        let field = "1 references lib.py:1 types\n1 unresolvable";
        assert_eq!(read(field).unwrap().len(), 2);
        assert_eq!(
            read("1 definition\n1 references lib.py:1 types")
                .unwrap()
                .len(),
            2
        );
        assert_eq!(read("1 unmeasured\n1 unresolvable").unwrap().len(), 2);
        for wrong in [
            "1 local\n1 external",
            "1 none\n1 calls lib.py:1 syntax",
            "1 local\n1 local",
            "1 calls lib.py:1",
            "1 calls lib.py:1 syntax syntax",
            "1 overrides lib.py:1 syntax",
            "1 dispatch",
            "1 maybe",
        ] {
            assert_eq!(read(wrong), Err(Cause::Invalid), "{wrong}");
        }
    }

    /// In the trial `p` in `p.default` was labelled as if `default` were marked.
    #[test]
    fn exp_acc_001_an_entry_repeats_the_marked_name() {
        let files = [("a.ts", "map(p => p.default); local")];
        let files = files.map(|(path, text)| (path.to_string(), text.to_string()));
        let (files, missing) = (files.into(), BTreeSet::new());
        let index = Index::new(&files, &missing);
        let read = |column, text: &str| {
            let place = at("a.ts", 1, column);
            roles(&index, &place, &repeated(&index, &place, &entries(text))?)
        };
        assert_eq!(read(10, "1 p local"), Ok(vec![Role::Local]));
        assert_eq!(read(10, "1 default external"), Err(Cause::OtherName));
        assert_eq!(read(10, "1 external"), Err(Cause::OtherName));
        assert_eq!(read(10, "1 p"), Err(Cause::Invalid));
        // Every entry of a unit repeats it.
        let second = "1 p unmeasured\n1 unresolvable";
        assert_eq!(read(10, second), Err(Cause::OtherName));
        // A name can look like a label.
        assert_eq!(read(22, "1 local external"), Ok(vec![Role::External]));
        assert_eq!(read(22, "1 local"), Err(Cause::Invalid));
    }

    /// A symbol can have several declarations, and a new name in an import has only one role.
    #[test]
    fn exp_acc_001_other_declarations_and_new_names() {
        let files = files();
        let missing = missing();
        let index = Index::new(&files, &missing);
        let read_at = |column, text: &str| {
            let place = at("my app.py", 1, column);
            roles(&index, &place, &entries(text))
        };
        let two = "1 calls lib.py:1 syntax also my app.py:2:15 also my app.py:2:4";
        let two = read_at(17, two).unwrap();
        let [Role::Reference { also, .. }] = &two[..] else {
            panic!()
        };
        assert_eq!(also, &[at("my app.py", 2, 4), at("my app.py", 2, 15)]);
        let alias = Role::Alias {
            target: at("lib.py", 2, 5),
            also: vec![],
        };
        assert_eq!(
            read_at(40, "1 alias lib.py:2 parse_config"),
            Ok(vec![alias])
        );
        for wrong in [
            "1 calls lib.py:1 syntax also lib.py:1",
            "1 calls lib.py:1 syntax also my app.py:2:4 also my app.py:2:4",
            "1 calls lib.py:1 also my app.py:2:4 syntax",
            "1 alias lib.py:1 syntax",
            "1 alias lib.py:1\n1 imports lib.py:1 syntax",
            "1 alias lib.py:1\n1 unmeasured",
        ] {
            assert_eq!(read_at(17, wrong), Err(Cause::Invalid), "{wrong}");
        }
    }

    /// A word that is no known evidence is taken for the name at the target.
    #[test]
    fn exp_acc_001_an_unknown_word_after_a_place_is_a_name() {
        let files = files();
        let missing = missing();
        let index = Index::new(&files, &missing);
        let entries = entries("1 calls lib.py:1 runtime");
        let read = roles(&index, &at("my app.py", 2, 4), &entries);
        assert_eq!(read, Err(Cause::NoPlace));
    }

    #[test]
    fn exp_acc_001_a_name_starts_after_its_marks() {
        let files: BTreeMap<String, String> = [
            ("a.rs", "r#type; r"),
            ("a.ts", "this.#parse; { 'my-key': 1 }; catch() {}"),
        ]
        .map(|(path, text)| (path.to_string(), text.to_string()))
        .into();
        let missing = BTreeSet::new();
        let index = Index::new(&files, &missing);
        let normal = |path, column| index.normal(&at(path, 1, column)).column;
        assert_eq!([1, 3, 9].map(|column| normal("a.rs", column)), [3, 3, 9]);
        assert_eq!(
            [6, 7, 16, 12].map(|column| normal("a.ts", column)),
            [7, 7, 17, 12]
        );
        let word = |column| index.word(&at("a.ts", 1, column));
        assert_eq!(
            [7, 17, 31, 8, 12].map(word),
            ["parse", "my-key", "catch", "", ""]
        );
    }

    #[test]
    fn exp_acc_001_definitions_on_a_line() {
        let files = files();
        let missing = missing();
        let index = Index::new(&files, &missing);
        let read = |line, text: &str| {
            let place = at("my app.py", line, 0);
            definitions(&index, &place, &entries(text))
                .map(|found| found.iter().map(|d| d.place.column).collect::<Vec<_>>())
        };
        assert_eq!(read(2, "1 none"), Ok(vec![]));
        assert_eq!(read(3, "1 defines b"), Err(Cause::Ambiguous));
        assert_eq!(read(3, "1 defines b:10\n1 defines A"), Ok(vec![7, 10]));
        assert_eq!(read(3, "1 defines b:11"), Err(Cause::NoPlace));
        assert_eq!(read(3, "1 defines parse"), Err(Cause::NoPlace));
        for wrong in [
            "1 none\n1 defines A",
            "1 defines A\n1 defines A",
            "1 defines",
            "1 defines A types",
            "1 defines A expansion\n1 defines A",
        ] {
            assert_eq!(read(3, wrong), Err(Cause::Invalid), "{wrong}");
        }
        let made = entries("1 defines b:10\n1 defines A expansion");
        let made = definitions(&index, &at("my app.py", 3, 0), &made).unwrap();
        let made: Vec<_> = made.iter().map(|d| d.expansion).collect();
        assert_eq!(made, [true, false], "A is made by a macro, b is not");
    }

    #[test]
    fn exp_acc_005_whole_answers() {
        let files = files();
        let missing = missing();
        let index = Index::new(&files, &missing);
        let read = |text: &str| whole(&index, &at("lib.py", 2, 5), &entries(text), true);
        let text = "1 site my app.py:2 pc calls via glue.js\n1 site my app.py:1 imports\n1 end";
        let Whole::Uses(uses) = read(text).unwrap() else {
            panic!()
        };
        let places: Vec<_> = uses
            .iter()
            .map(|u| (u.place.line, u.place.column))
            .collect();
        assert_eq!(places, [(1, 24), (2, 1)]);
        assert_eq!(uses[1].via.as_deref(), Some("glue.js"));
        assert_eq!(read("1 end"), Ok(Whole::Uses(vec![])));
        assert_eq!(read("1 same 7"), Ok(Whole::Same(7)));
        // Without `end` the answer may be unfinished.
        assert_eq!(read("1 site my app.py:1 imports"), Err(Cause::NoEntry));
        assert_eq!(
            read("1 site my app.py:1 imports via gone.js\n1 end"),
            Err(Cause::NoPlace)
        );
        let inside = "1 site my app.py:1 imports via sub/lib.py\n1 end";
        assert!(read(inside).is_ok());
        let alone = whole(&index, &at("lib.py", 2, 5), &entries("1 same 7"), false);
        assert_eq!(alone, Err(Cause::Invalid));
        // zexplore can read this file, so nothing depends on its absence.
        assert_eq!(
            read("1 site my app.py:1 imports via lib.py\n1 end"),
            Err(Cause::Invalid)
        );
        let twice = "1 site my app.py:1 imports\n1 site my app.py:1 imports\n1 end";
        assert_eq!(read(twice), Err(Cause::Invalid));
    }

    #[test]
    fn exp_acc_001_faults_name_a_unit_and_a_cause_only() {
        let files = files();
        let missing = missing();
        let index = Index::new(&files, &missing);
        assert_eq!(facts("x local\n\n# note\n3").unwrap_err().len(), 2);
        let facts = facts("1 local # sure\n2 calls secret.py:3 syntax\n9 local").unwrap();
        let wanted: BTreeMap<usize, Place> =
            [1, 2, 3].map(|unit| (unit, at("my app.py", 2, 4))).into();
        let (found, mut faults) = read(&facts, &wanted, |p, e| roles(&index, p, e));
        faults.extend(unknown(&facts, &wanted));
        assert_eq!(found.keys().collect::<Vec<_>>(), [&1]);
        let shown: Vec<_> = faults
            .iter()
            .map(|f| format!("{}: {}", f.at, f.cause))
            .collect();
        assert_eq!(
            shown,
            [
                "unit 2: no such place",
                "unit 3: no entry",
                "unit 9: not a valid entry"
            ]
        );
        let fixed = super::facts("1 external\n2 calls secret.py:3 syntax").unwrap();
        assert_eq!(changed(&facts, &fixed), [fault(1, Cause::Fixed)]);
    }
}
