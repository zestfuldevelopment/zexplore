//! Whether every place that writes a symbol's name has a record: a use in the answer, a use of
//! something else, a definition or a local.
//!
//! The resolver says nothing about a form that it does not know, and nothing about a local. Its
//! silence is therefore no proof. A place without a record keeps an answer from being complete
//! (EXP-COV-003), and says that the resolver has a gap (EXP-COV-002).
use std::collections::BTreeSet;
use zexplore_index::data::{identifiers, is_in_name};
use zexplore_index::store::{DefinitionKey, OpenError, StoredDefinition, StoredEdge, View};
use zexplore_syntax::edges::EdgeKind;
use zexplore_syntax::evidence::EvidenceClass;
use zexplore_syntax::facts::{
    Binding, FileFacts, Import, Language, Position, Qualifier, ScopeKind, Site, SymbolKind,
};
use zexplore_syntax::lang::{Grammar, extract};
use zexplore_syntax::written::{NAMED, What, Written, written};

/// What a file with code writes, for the files that may have one of the names.
pub struct Places {
    pub written: Vec<Written>,
    pub facts: FileFacts,
}

/// The names as whole words. Python takes several spellings for one name.
pub struct Wanted(BTreeSet<String>);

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
        Ok(Subject {
            key: of.key,
            is_top_level: !is_member && !of.qualified_name.contains('.'),
            overrides,
            twins,
        })
    }
}

/// The places in one file that have no record, in source order.
pub fn without_record(places: &Places, edges: &[StoredEdge], subject: &Subject) -> Vec<Position> {
    let types = places.written.iter();
    let types = types.filter(|place| place.what == What::DeclaresType);
    let file = File {
        facts: &places.facts,
        edges,
        subject,
        type_parameters: types.map(|place| place.at).collect(),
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
            // A default export has this name for others, and it is an ordinary word in a text.
            What::Naming if place.name == "default" => return true,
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
        // An import brings each meaning of the name, and here the subject's is not recorded.
        let brings_twin = |edge: &&StoredEdge| {
            matches!(edge.kind, EdgeKind::Imports | EdgeKind::ReExports)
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
        if edge.open {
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
