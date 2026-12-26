//! Whether every place that writes a symbol's name has a record: a use in the answer, a use of
//! something else, a definition or a local.
//!
//! The resolver says nothing about a form that it does not know, and nothing about a local. Its
//! silence is therefore no proof. A place without a record keeps an answer from being complete
//! (EXP-COV-003), and says that the resolver has a gap (EXP-COV-002).
use crate::text::{Encoding, Names};
use std::collections::{BTreeMap, BTreeSet};
use zexplore_index::data::{identifiers, is_in_name, may_spell_ascii};
use zexplore_index::store::{DefinitionKey, OpenError, StoredDefinition, StoredEdge, View};
use zexplore_syntax::edges::EdgeKind;
use zexplore_syntax::evidence::EvidenceClass;
use zexplore_syntax::facts::{
    Binding, FileFacts, Import, Language, Position, Qualifier, ScopeKind, Site, SymbolKind,
};
use zexplore_syntax::lang::{Grammar, extract};
use zexplore_syntax::written::{NAMED, What, Written, unescaped, without_escapes, written};

/// What a file with code writes, for the files that may have one of the names.
pub struct Places {
    pub written: Vec<Written>,
    pub facts: FileFacts,
}

/// The names as whole words. Python takes several spellings for one name.
pub struct Wanted(BTreeSet<String>);

/// The text without its escapes. A zero that one stands for does not make a text binary.
pub fn decoded(bytes: &[u8]) -> String {
    without_escapes(&String::from_utf8_lossy(bytes)).replace('\0', " ")
}

/// Whether a file that no parser here reads may write one of the names or import a default export,
/// which can have any name there. A compiled module has the names in it too. What is compressed
/// cannot be seen.
pub fn may_name(names: &BTreeSet<String>, bytes: &[u8]) -> bool {
    let is_text = matches!(Encoding::of(bytes, false), Encoding::Utf8 | Encoding::Other);
    let words = Names::new(names);
    let may_have = |bytes: &[u8]| match is_text {
        true => words.are_in(bytes) != Some(false),
        false => (names.iter()).any(|name| !name.is_ascii() || has(bytes, name)),
    };
    let may_name = |bytes: &[u8]| {
        names.contains("default") && has(bytes, "import")
            || may_have(bytes)
            || memchr::memchr(b'\\', bytes).is_some() && may_have(decoded(bytes).as_bytes())
    };
    // Each ASCII letter in UTF-16 has a zero beside it.
    let letters = || bytes.iter().copied().filter(|b| *b != 0);
    may_name(bytes) || !is_text && may_name(&letters().collect::<Vec<_>>())
}

impl Wanted {
    pub fn new(names: &BTreeSet<String>) -> Wanted {
        let mut all = names.clone();
        let other = names.iter().filter(|name| !name.is_ascii());
        all.extend(other.flat_map(|name| identifiers(name)));
        Wanted(all)
    }

    /// The names, and for one outside ASCII its identifiers too.
    #[cfg(test)]
    pub(crate) fn names(&self) -> &BTreeSet<String> {
        &self.0
    }

    pub(crate) fn has(&self, word: &str) -> bool {
        if word.is_ascii() || self.0.contains(word) {
            return self.0.contains(word);
        }
        // A text with other characters in it is no name, whatever words it has.
        let is_word = word.chars().all(is_in_name);
        is_word && identifiers(word).iter().any(|word| self.0.contains(word))
            || word.contains(NAMED) && self.0.iter().any(|name| !name.is_ascii())
    }

    /// Whether a file has to be read as code to see whether it writes one of the names. That is
    /// quick to see, and it saves reading most files.
    pub(crate) fn may_write(&self, grammar: Grammar, bytes: &[u8]) -> bool {
        let has_name = |bytes: &[u8]| self.0.iter().any(|name| has(bytes, name));
        let other_spelling = |bytes: &[u8]| {
            let text = String::from_utf8_lossy(bytes);
            let mut words = text.split(|c: char| !is_in_name(c) && c != '#');
            words.any(|word| !word.is_ascii() && self.has(word))
        };
        let has_it = |bytes: &[u8]| has_name(bytes) || !bytes.is_ascii() && other_spelling(bytes);
        // `import x from` names it without writing it.
        let is_default = self.0.contains("default") && has(bytes, "import");
        is_default
            || has_it(bytes)
            // An escape of a number can stand for a letter. Most files that have one, as in a
            // colour code, have no name even then, so it is worth decoding before reading.
            || memchr::memchr_iter(b'\\', bytes).any(|at| may_hide(bytes, at)) && {
                let decoded = unescaped(grammar, bytes);
                has_name(decoded.as_bytes()) || self.may_be_spelled(&decoded)
            }
            || memchr::memchr(b'\\', bytes).is_some() && {
                // In a string of TypeScript `par\se` is `parse`.
                let kept = bytes.iter().filter(|b| **b != b'\\');
                has_it(&kept.copied().collect::<Vec<_>>())
            }
    }

    /// Whether a text that escapes stand for may have one of the names in other characters. What
    /// words it makes of them is for the reader to say.
    fn may_be_spelled(&self, decoded: &str) -> bool {
        // [`NAMED`] stands for a character that is not known.
        let any = self.0.iter().any(|name| !name.is_ascii());
        let mut other = decoded.chars().filter(|c| !c.is_ascii());
        other.any(|c| any || c == NAMED || may_spell_ascii(c))
    }

    /// `None` if the file does not write one of them, not even with an escape in it.
    pub fn places(&self, grammar: Grammar, bytes: &[u8]) -> Option<Places> {
        self.may_write(grammar, bytes)
            .then(|| written(grammar, bytes, &|word| self.has(word)))
            .filter(|written| !written.is_empty())
            .map(|written| Places {
                written,
                facts: extract(grammar, bytes),
            })
    }
}

fn has(bytes: &[u8], word: &str) -> bool {
    memchr::memmem::find(bytes, word.as_bytes()).is_some()
}

/// Whether the backslash there may stand for a part of a name that is not in the text without it:
/// the number or the name of a character, or a line that goes on in the next one.
fn may_hide(bytes: &[u8], at: usize) -> bool {
    let after = &bytes[at + 1..];
    let ends = ["\r\n", "\r", "\n", "\u{2028}", "\u{2029}"];
    let next_line = ends
        .iter()
        .find_map(|end| after.strip_prefix(end.as_bytes()));
    match (next_line, after.first()) {
        (Some(next), _) => {
            // A name can also begin or end with an escape.
            let in_name = |b: u8| {
                b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$' | b'\\') || !b.is_ascii()
            };
            at > 0 && in_name(bytes[at - 1]) && next.first().is_some_and(|b| in_name(*b))
        }
        (_, Some(b'u' | b'x' | b'U' | b'N' | b'0'..=b'7')) => true,
        _ => false,
    }
}

/// The symbol that the question is about.
pub struct Subject {
    pub key: DefinitionKey,
    /// Whether it lies in no other symbol and is no member. A key or a keyword cannot mean it then.
    pub is_top_level: bool,
    /// Whether `default` is only what an import calls it, so that it is an ordinary word in a text.
    pub default_is_a_word: bool,
    /// The methods that it overrides, up to the first.
    pub overrides: BTreeSet<DefinitionKey>,
    /// In TypeScript, what else its file declares under its name: a type beside a value. An
    /// import of the name brings each of them.
    pub twins: BTreeSet<DefinitionKey>,
}

impl Subject {
    pub fn new(view: &View, of: &StoredDefinition) -> Result<Subject, OpenError> {
        let mut overrides = BTreeSet::new();
        let mut next = vec![of.key];
        while let Some(by) = next.pop() {
            for key in view.overridden(by)? {
                if overrides.insert(key) {
                    next.push(key);
                }
            }
        }
        let mut twins = BTreeSet::new();
        if Grammar::from_path(&of.path).is_some_and(|g| g.language() == Language::TypeScript) {
            let name = |d: &StoredDefinition| {
                let name = d.qualified_name.split('~').next();
                name.unwrap_or_default().to_owned()
            };
            for other in view.definitions(&of.name.text)? {
                if other.path == of.path && other.key != of.key && name(&other) == name(of) {
                    twins.insert(other.key);
                }
            }
        }
        // A member of an object without a name has no other name before its own.
        let is_member = matches!(
            of.kind,
            SymbolKind::EnumMember | SymbolKind::Field | SymbolKind::Method
        );
        let is_top_level = !is_member && !of.qualified_name.contains('.');
        let language = Grammar::from_path(&of.path).map(|grammar| grammar.language());
        Ok(Subject {
            key: of.key,
            is_top_level,
            // No declaration can have this name in TypeScript, but a member can.
            default_is_a_word: is_top_level && language == Some(Language::TypeScript),
            overrides,
            twins,
        })
    }
}

/// The modules that the files here can be, for imports that the resolver did not find. It takes such
/// a module for one from elsewhere. But a script can import the file beside it, a project can have
/// more roots than the usual ones, and a bundler can give a folder any name.
pub struct Modules {
    language: Language,
    /// The Python modules that the resolver finds, because the top of the repository is a root.
    found: BTreeSet<String>,
    /// The files by their last part, and in Python also by the name of each folder above.
    by_part: BTreeMap<String, Vec<Vec<String>>>,
}

impl Modules {
    pub fn new<'a>(language: Language, paths: impl Iterator<Item = &'a str>) -> Modules {
        let mut by_part: BTreeMap<String, Vec<Vec<String>>> = BTreeMap::new();
        let mut found = BTreeSet::new();
        for path in paths {
            if language != Language::Python {
                by_part.entry(last_part(path)).or_default();
                continue;
            }
            let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
            let name = name.split('.').next().unwrap_or(name);
            let folders = folder.split('/').filter(|part| !part.is_empty());
            let parts: Vec<String> = folders.chain([name]).map(str::to_owned).collect();
            match path.strip_suffix(".py") {
                Some(_) if name == "__init__" => _ = found.insert(folder.replace('/', ".")),
                Some(path) => _ = found.insert(path.replace('/', ".")),
                None => {}
            }
            for end in 1..=parts.len() {
                let files = by_part.entry(parts[end - 1].clone()).or_default();
                files.push(parts[..end].to_vec());
            }
        }
        for files in by_part.values_mut() {
            files.sort();
            files.dedup();
        }
        Modules {
            language,
            found,
            by_part,
        }
    }

    /// Whether the resolver finds the module. It may still not find the name in it.
    pub fn has_found(&self, module: &str) -> bool {
        self.found.contains(module)
    }

    /// Whether an import may mean another file or folder than this one, which the resolver found. One
    /// with a file comes before a folder without one, wherever it is.
    pub fn may_have_another(&self, module: &str, folder: &str) -> bool {
        let found: Vec<&str> = folder.split('/').collect();
        let written: Vec<&str> = module.split('.').collect();
        let last = found.last().copied().unwrap_or_default();
        // `from app import sub` finds `app/sub`, and `import app.sub` too.
        let with_name = [&written[..], &[last]].concat();
        let written = match () {
            () if found.ends_with(&written) => written,
            () if found.ends_with(&with_name) => with_name,
            // The import takes it from a file that has it from another import, or it is relative.
            // What is written there is not known here, only that it ends with this name.
            () => vec![last],
        };
        let ends = self.by_part.get(last).into_iter().flatten();
        let mut others = ends.filter(|parts| *parts != &found);
        others.any(|parts| {
            parts.len() >= written.len()
                && (parts.iter().rev())
                    .zip(written.iter().rev())
                    .all(|(a, b)| a == b)
        })
    }

    /// Whether one of the files or folders may be meant.
    pub fn may_have(&self, module: &str) -> bool {
        // An escape can stand for any letter.
        if module.contains('\\') {
            return !self.by_part.is_empty();
        }
        if self.language != Language::Python {
            // Node's own modules have a sign that no project can give to a file.
            return !module.starts_with("node:")
                && written_parts(module).any(|part| self.by_part.contains_key(&part));
        }
        // The whole path is written. Only its root is not known.
        let module: Vec<&str> = module.split('.').collect();
        let ends = module.last().and_then(|last| self.by_part.get(*last));
        ends.is_some_and(|ends| {
            ends.iter().any(|parts| {
                parts.len() >= module.len()
                    && (parts.iter().rev())
                        .zip(module.iter().rev())
                        .all(|(a, b)| a == b)
            })
        })
    }
}

/// The last part of a path that imports the file. It stands for its folder if it is an `index` or an
/// `__init__`.
pub fn module_name(path: &str) -> String {
    match path.strip_suffix("/__init__.py") {
        Some(folder) => folder.rsplit('/').next().unwrap_or(folder).to_owned(),
        None => {
            let name = last_part(path);
            let name = name
                .strip_suffix(".py")
                .or(name.strip_suffix(".pyi"))
                .unwrap_or(&name);
            name.to_owned()
        }
    }
}

/// What the last part of a TypeScript path stands for: the folder for an `index`.
pub fn last_part(path: &str) -> String {
    let endings = [
        "js", "jsx", "mjs", "cjs", "ts", "tsx", "mts", "cts", "vue", "svelte",
    ];
    let stem = |name: &str| {
        let ending = name.rsplit_once('.').filter(|(_, e)| endings.contains(e));
        let name = ending.map_or(name, |(name, _)| name);
        name.strip_suffix(".d").unwrap_or(name).to_owned()
    };
    let mut parts = path.rsplit('/').map(stem);
    parts.find(|part| part != "index").unwrap_or_default()
}

/// What the last part of a path in the text of an import can stand for. `./work.ts?worker` is the
/// file `work.ts`. A `#` at the start is a part of the path, as in `#own/work`, and `#work` is
/// often the file `work`.
pub fn written_parts(path: &str) -> impl Iterator<Item = String> {
    let own = without_end(path);
    let bare = own.strip_prefix('#').filter(|bare| !bare.is_empty());
    // A file can have one of these signs in its name.
    [Some(path), Some(own), bare]
        .into_iter()
        .flatten()
        .map(last_part)
}

/// The path without what a bundler reads: from the first `?` or `#`, but for one at the start.
pub fn without_end(path: &str) -> &str {
    let end = path
        .char_indices()
        .skip(1)
        .find(|(_, c)| matches!(c, '?' | '#'));
    end.map_or(path, |(at, _)| &path[..at])
}

/// The places in one file that have no record, in source order. `elsewhere_is_sure` says whether a
/// record that something comes from elsewhere is a proof.
pub fn without_record(
    places: &Places,
    edges: &[StoredEdge],
    subject: &Subject,
    elsewhere_is_sure: &dyn Fn() -> bool,
) -> Vec<Position> {
    let types = places.written.iter();
    let types = types.filter(|place| place.what == What::DeclaresType);
    let file = File {
        facts: &places.facts,
        edges,
        subject,
        type_parameters: types.map(|place| place.at).collect(),
        elsewhere_is_sure,
    };
    let missing = places
        .written
        .iter()
        .filter(|place| !file.has_record(place));
    let missing: BTreeSet<Position> = missing.map(|place| place.at).collect();
    missing.into_iter().collect()
}

struct File<'a> {
    facts: &'a FileFacts,
    edges: &'a [StoredEdge],
    subject: &'a Subject,
    /// Where one with the subject's name is declared.
    type_parameters: BTreeSet<Position>,
    elsewhere_is_sure: &'a dyn Fn() -> bool,
}

/// Where the edges of an import are. `import x from "./m"` names its target `x`.
fn token(import: &Import) -> Option<Position> {
    let token = import.member.as_ref().or(import.local_name.as_ref());
    token.map(|token| token.at)
}

impl File<'_> {
    /// The uses that are recorded at a place. That a method overrides another is none.
    fn uses(&self, at: Position) -> Vec<&StoredEdge> {
        let here = self.edges.iter().filter(|edge| edge.at == at);
        here.filter(|e| e.kind != EdgeKind::Overrides).collect()
    }

    /// Whether something is recorded at a place, and all of it is shown.
    fn has_shown_uses(&self, at: Position) -> bool {
        let uses = self.uses(at);
        !uses.is_empty() && uses.iter().all(|edge| self.is_shown(edge))
    }

    fn has_record(&self, place: &Written) -> bool {
        let (facts, mut at) = (self.facts, place.at);
        match place.what {
            What::ImportPath { first, last } => {
                let imports = facts.imports.iter();
                let mut here = imports.filter(|i| first <= i.at && i.at < last).peekable();
                let is_read = here.peek().is_some();
                // `export * from "./parse"` has no record that shows whether the file was found.
                let has_use = |i: &Import| token(i).is_some_and(|at| self.has_shown_uses(at));
                return is_read && here.all(has_use);
            }
            What::NotFollowed => return false,
            What::Naming if place.name == "default" && self.subject.default_is_a_word => {
                return true;
            }
            What::Member => return self.has_shown_uses(at),
            _ => {}
        }
        // An answer lists the other declarations of a symbol with it.
        let mut declared = facts.definitions.iter();
        if declared.any(|d| d.name.at == at || d.declarations.iter().any(|o| o.at == at)) {
            return true;
        }
        // A new name in an import or export has its record where the old one stands.
        let imported = facts.imports.iter().find(|import| {
            let local = import.local_name.as_ref();
            local.is_some_and(|local| local.at == at)
        });
        let exported = facts.exports.iter().find(|e| e.exported.at == at);
        if let Some(old) = imported.and_then(token).or(exported.map(|e| e.local.at)) {
            at = old;
        }
        let uses = self.uses(at);
        if !uses.iter().all(|edge| self.is_shown(edge)) {
            return false;
        }
        if (uses.iter()).any(|edge| edge.to == Some(self.subject.key)) {
            return true;
        }
        // An import or export brings each meaning of the name, and here the subject's is not
        // recorded. `export { a }` without a path is recorded as a reference that has no site.
        let has_site = facts.sites.iter().any(|site| site.name.at == at);
        let brings_twin = |edge: &&StoredEdge| {
            (!has_site || matches!(edge.kind, EdgeKind::Imports | EdgeKind::ReExports))
                && edge.to.is_some_and(|to| self.subject.twins.contains(&to))
        };
        if uses.iter().any(brings_twin) {
            return false;
        }
        let sites = facts.sites.iter().filter(|site| site.name.at == at);
        let sites: Vec<&Site> = sites.collect();
        if place.what == What::VariableAndKey && sites.len() < 2 {
            return false;
        }
        if !uses.is_empty() || !sites.is_empty() {
            // One token can use two symbols, and the resolver can know one of them only. A local
            // has no edge. A field has one if its type is known, so an edge can be the field's.
            let is_type = place.what == What::Type;
            let is_local = |site: &&&Site| {
                matches!(site.qualifier, Qualifier::None | Qualifier::Type)
                    && self.is_local(site, is_type)
            };
            let not_local: Vec<_> = sites.iter().filter(|site| !is_local(site)).collect();
            let is_key = |site: &&&Site| matches!(site.qualifier, Qualifier::Field(_));
            return not_local.len() <= uses.len()
                || self.subject.is_top_level && not_local.iter().all(is_key);
        }
        match place.what {
            What::Declares | What::DeclaresType => self.binds_local(&place.name, at),
            // The signature is a part of the definition.
            What::Signature => facts.definitions.iter().any(|d| {
                let lines = d.extent.first..=d.extent.last;
                d.name.text == place.name && lines.contains(&at.line)
            }),
            What::Key => self.subject.is_top_level,
            _ => false,
        }
    }

    /// Whether the edge names the subject, or shows that something else is meant.
    fn is_shown(&self, edge: &StoredEdge) -> bool {
        let subject = self.subject;
        if edge.open || edge.to.is_none() && !(self.elsewhere_is_sure)() {
            return false;
        }
        let may_run_it = edge.candidates.contains(&subject.key)
            || edge.to.is_some_and(|to| subject.overrides.contains(&to));
        edge.to == Some(subject.key) || edge.class != EvidenceClass::Inferred && !may_run_it
    }

    /// Whether the nearest scope with the name has only locals of it. In TypeScript a type
    /// parameter does not hide a value, nor a variable a type.
    fn is_local(&self, site: &Site, is_type: bool) -> bool {
        let scopes = &self.facts.scopes;
        let mut next = Some(site.scope);
        while let Some(at) = next {
            let scope = &scopes[at];
            // The members of a type are not seen from the functions in it.
            let is_seen = scope.kind != ScopeKind::Type || at == site.scope;
            let bound = scope.names.get(&site.name.text).filter(|_| is_seen);
            // In `let read = read();` the call does not see the new local yet.
            let mut bound = (bound.into_iter().flatten())
                .filter(|b| !matches!(b, Binding::Local { from: Some(from), .. } if site.name.at < *from))
                .peekable();
            if bound.peek().is_some() {
                return bound.all(|b| match b {
                    // A name in a Rust pattern may be a constant.
                    Binding::Local {
                        name_at,
                        or_constant: None,
                        ..
                    } => self.type_parameters.contains(name_at) == is_type,
                    _ => false,
                });
            }
            next = scope.parent;
        }
        false
    }

    /// Whether the file binds a local there, in a scope where the name is nothing else.
    fn binds_local(&self, name: &str, at: Position) -> bool {
        let is_local = |b: &Binding| matches!(b, Binding::Local { .. });
        let is_here = |b: &Binding| matches!(b, Binding::Local { name_at, .. } if *name_at == at);
        let mut bound = self.facts.scopes.iter().filter_map(|s| s.names.get(name));
        bound.any(|bound| bound.iter().all(is_local) && bound.iter().any(is_here))
    }
}
