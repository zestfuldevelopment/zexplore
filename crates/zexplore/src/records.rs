//! Whether every place that writes a symbol's name has a record: a use in the answer, a use of
//! something else, a definition or a local.
//!
//! The resolver says nothing about a form that it does not know, and nothing about a local. Its
//! silence is therefore no proof. A place without a record keeps an answer from being complete
//! (EXP-COV-003), and says that the resolver has a gap (EXP-COV-002).
use crate::text::{Encoding, Names};
use std::collections::{BTreeMap, BTreeSet};
use zexplore_index::data::{identifiers, is_in_name};
use zexplore_index::store::{DefinitionKey, OpenError, StoredDefinition, StoredEdge, View};
use zexplore_syntax::edges::EdgeKind;
use zexplore_syntax::evidence::EvidenceClass;
use zexplore_syntax::facts::{
    Binding, FileFacts, Import, Language, Position, Qualifier, ScopeKind, Site, SymbolKind,
};
use zexplore_syntax::lang::{Grammar, extract};
use zexplore_syntax::written::{NAMED, What, Written, without_escapes, written};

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

    fn has(&self, word: &str) -> bool {
        if word.is_ascii() || self.0.contains(word) {
            return self.0.contains(word);
        }
        // A text with other characters in it is no name, whatever words it has.
        let is_word = word.chars().all(is_in_name);
        is_word && identifiers(word).iter().any(|word| self.0.contains(word))
            || word.contains(NAMED) && self.0.iter().any(|name| !name.is_ascii())
    }

    /// `None` if the file cannot have one of them, not even with an escape in it. That is quick
    /// to see, and it saves reading most files as code.
    pub fn places(&self, grammar: Grammar, bytes: &[u8]) -> Option<Places> {
        let has_name = |bytes: &[u8]| self.0.iter().any(|name| has(bytes, name));
        let other_spelling = |bytes: &[u8]| {
            let text = String::from_utf8_lossy(bytes);
            let mut words = text.split(|c: char| !is_in_name(c) && c != '#');
            words.any(|word| !word.is_ascii() && self.has(word))
        };
        let has_it = |bytes: &[u8]| has_name(bytes) || !bytes.is_ascii() && other_spelling(bytes);
        // `import x from` names it without writing it.
        let is_default = self.0.contains("default") && has(bytes, "import");
        let may_have = is_default
            || has_it(bytes)
            || memchr::memchr_iter(b'\\', bytes).any(|at| may_hide(bytes, at))
            || memchr::memchr(b'\\', bytes).is_some() && {
                // In a string of TypeScript `par\se` is `parse`.
                let kept = bytes.iter().filter(|b| **b != b'\\');
                has_it(&kept.copied().collect::<Vec<_>>())
            };
        may_have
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
        })
    }
}

/// What [`Modules::imported`] says of an import that it cannot read.
pub const ANY: &str = "*";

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

    /// Whether an import of it may mean one of them without the resolver knowing. If it finds the
    /// module and not the name in it, the import that brings the name there counts.
    pub fn may_be_unsure(&self, module: &str) -> bool {
        !module.starts_with('.') && !self.found.contains(module) && self.may_have(module)
    }

    /// The modules that the file may import and that may mean one of these without the resolver
    /// knowing. One that this cannot read is [`ANY`]. It looks only at the text around the imports,
    /// which is much quicker than reading the file as code, and rather finds too many.
    pub fn imported(&self, bytes: &[u8]) -> BTreeSet<String> {
        let mut found = BTreeSet::new();
        let mut add = |module: &[u8]| {
            let module = String::from_utf8_lossy(module);
            if module == ANY || self.may_be_unsure(&module) {
                found.insert(module.into_owned());
            }
        };
        let is_in_module =
            |b: &u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.') || *b > 127;
        if self.language != Language::Python {
            // `from "a"`, `import "a"`, `import("a")` or `require("a")`.
            for start in memchr::memchr3_iter(b'"', b'\'', b'`', bytes) {
                let before = bytes[..start].trim_ascii_end();
                let call = before.strip_suffix(b"(").map(<[u8]>::trim_ascii_end);
                // A comment can stand before the path or before the bracket.
                let words: &[&[u8]] = match call {
                    Some(_) => &[b"import", b"require", b"*/", b">"],
                    None => &[b"from", b"import", b"*/"],
                };
                let before = call.unwrap_or(before);
                if words.iter().any(|word| before.ends_with(word)) {
                    let rest = &bytes[start + 1..];
                    let end = rest.iter().position(|b| *b == bytes[start]);
                    let path = &rest[..end.unwrap_or(rest.len())];
                    let has_escape = path.contains(&b'\\');
                    add(if has_escape { ANY.as_bytes() } else { path });
                }
            }
            return found;
        }
        for at in memchr::memmem::find_iter(bytes, "import") {
            let (before, after) = (&bytes[..at], &bytes[at + "import".len()..]);
            let is_word = |b: Option<&u8>| b.is_some_and(|b| is_in_module(b) && *b != b'.');
            if is_word(before.last()) || is_word(after.first()) {
                continue;
            }
            let before = before.trim_ascii_end();
            let start = before.iter().rposition(|b| !is_in_module(b));
            let (rest, module) = before.split_at(start.map_or(0, |at| at + 1));
            let rest = rest.trim_ascii_end();
            if !module.is_empty() && rest.ends_with(b"from") {
                add(module);
                continue;
            }
            // `from a . b import c` is allowed, and a line can go on after `\`.
            if module.starts_with(b".") || rest.ends_with(b".") || rest.ends_with(b"\\") {
                add(ANY.as_bytes());
                continue;
            }
            let line = after.split(|b| *b == b'\n').next().unwrap_or_default();
            if line.contains(&b'\\') {
                add(ANY.as_bytes());
            }
            for part in line.split(|b| matches!(b, b',' | b';')) {
                let part = part.trim_ascii_start();
                let end = part.iter().position(|b| !is_in_module(b));
                let (module, rest) = part.split_at(end.unwrap_or(part.len()));
                let has_more = rest.trim_ascii_start().starts_with(b".");
                add(if has_more { ANY.as_bytes() } else { module });
            }
        }
        found
    }

    /// Whether one of the files or folders may be meant.
    pub fn may_have(&self, module: &str) -> bool {
        if self.language != Language::Python {
            // Node's own modules have a sign that no project can give to a file.
            return !module.starts_with("node:") && self.by_part.contains_key(&last_part(module));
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

/// An import that the resolver takes for one from elsewhere, and that may be a file here.
#[derive(Clone)]
pub struct Unsure {
    pub path: String,
    pub at: Position,
    pub module: String,
    /// Whether the file uses what it gets as a whole, as in `register(module)`.
    pub is_passed_on: bool,
    /// Whether others get it from this file.
    pub is_offered: bool,
    /// What it is called there.
    pub name: Option<String>,
    /// Where its record would be.
    record: Position,
}

impl Unsure {
    /// Those in one file, before its records are asked.
    pub fn all(path: &str, grammar: Grammar, bytes: &[u8], modules: &Modules) -> Vec<Unsure> {
        let facts = extract(grammar, bytes);
        // The resolver looks for a relative path itself, and one that it does not find is open.
        let may_be = |module: &str| modules.may_be_unsure(module);
        let imports: Vec<_> = facts.imports.iter().filter(|i| may_be(&i.module)).collect();
        let whole = match imports.is_empty() {
            true => BTreeSet::new(),
            false => used_whole(&facts, bytes),
        };
        let is_python = grammar.language() == Language::Python;
        let imported = imports.into_iter().map(|import| Unsure {
            path: path.to_owned(),
            at: import.at,
            module: import.module.clone(),
            // `export * as name from` gives the module a name that has no record.
            is_passed_on: import.local_name.as_ref().is_some_and(|name| {
                whole.contains(&name.text) || import.re_export && import.member.is_none()
            }),
            // In Python an imported name is one of the module's own.
            is_offered: is_python || import.re_export,
            name: (import.local_name.as_ref()).map(|name| name.text.clone()),
            record: token(import).unwrap_or(import.at),
        });
        let required = facts
            .modules
            .required
            .iter()
            .filter(|path| may_be(&path.text));
        let required = required.map(|module| Unsure {
            path: path.to_owned(),
            at: module.at,
            module: module.text.clone(),
            is_passed_on: facts.modules.whole.contains(&module.at),
            is_offered: false,
            name: None,
            record: module.at,
        });
        imported.chain(required).collect()
    }

    /// Whether the resolver did not find a file for it.
    pub fn has_no_target(&self, edges: &[StoredEdge]) -> bool {
        let mut here = edges.iter().filter(|edge| edge.at == self.record);
        !here.any(|edge| edge.to.is_some())
    }
}

/// The names in the file that are used other than to read a member from them.
fn used_whole(facts: &FileFacts, bytes: &[u8]) -> BTreeSet<String> {
    let lines: Vec<&[u8]> = bytes.split(|b| *b == b'\n').collect();
    let names = facts.modules.whole.iter().map(|at| {
        let line = lines.get(at.line as usize - 1);
        let rest = line.and_then(|line| line.get(at.column as usize - 1..));
        let rest = String::from_utf8_lossy(rest.unwrap_or_default());
        rest.chars().take_while(|c| is_in_name(*c)).collect()
    });
    names.collect()
}

/// Whether the file uses one of these members as a whole or gives it another name. No record says
/// what the member is, because the resolver does not know what it stands for in its own file.
pub fn uses_whole(names: &BTreeSet<&str>, grammar: Grammar, bytes: &[u8]) -> bool {
    if !names.iter().any(|name| has(bytes, name)) {
        return false;
    }
    let facts = extract(grammar, bytes);
    let is_renamed = facts.imports.iter().any(|import| {
        let member = import.member.as_ref().map(|member| &*member.text);
        let name = import.local_name.as_ref().map(|name| &*name.text);
        member.is_some_and(|member| names.contains(member)) && member != name
    });
    is_renamed || (used_whole(&facts, bytes).iter()).any(|name| names.contains(&**name))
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
