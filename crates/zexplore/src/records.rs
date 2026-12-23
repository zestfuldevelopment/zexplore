//! Whether every place that writes a symbol's name has a record: a use in the answer, a use of
//! something else, a definition or a local.
//!
//! The resolver says nothing about a form that it does not know, and nothing about a local. Its
//! silence is therefore no proof. A place without a record keeps an answer from being complete
//! (EXP-COV-003), and says that the resolver has a gap (EXP-COV-002).
use std::collections::{BTreeMap, BTreeSet};
use zexplore_index::data::{identifiers, is_in_name};
use zexplore_index::store::{DefinitionKey, StoredEdge};
use zexplore_syntax::edges::EdgeKind;
use zexplore_syntax::evidence::EvidenceClass;
use zexplore_syntax::facts::{Binding, FileFacts, Import, Position, Qualifier, ScopeKind, Site};
use zexplore_syntax::lang::{Grammar, extract};
use zexplore_syntax::written::{NAMED, What, Written, written};

/// Letters that mean something after `\` in a regular expression only.
const IN_REGEX: &[u8] = b"dDwWsSBpPk";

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
        let has_name = |bytes: &[u8]| {
            (self.0.iter()).any(|n| memchr::memmem::find(bytes, n.as_bytes()).is_some())
        };
        // An escape can stand for a letter, and in both languages a string can go on in the next
        // line.
        let in_word = |b: Option<&u8>| b.is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_');
        let hides = |at: usize| match bytes.get(at + 1) {
            Some(b'u' | b'x' | b'U' | b'N' | b'0'..=b'7') => true,
            Some(b'\r' | b'\n') => {
                let next = bytes[at + 1..].iter().find(|b| !matches!(b, b'\r' | b'\n'));
                at > 0 && in_word(bytes.get(at - 1)) && in_word(next)
            }
            Some(c) => c.is_ascii_alphabetic() && !b"nrtbfv".contains(c) && !IN_REGEX.contains(c),
            None => false,
        };
        // In a string of TypeScript `par\se` is `parse`. Regular expressions are full of such
        // signs, so look for the name without them before parsing.
        let without_signs = || {
            let is_sign = |at: usize| {
                bytes[at] == b'\\' && bytes.get(at + 1).is_some_and(|c| IN_REGEX.contains(c))
            };
            let kept = (0..bytes.len()).filter(|at| !is_sign(*at));
            memchr::memchr(b'\\', bytes).is_some()
                && has_name(&kept.map(|at| bytes[at]).collect::<Vec<_>>())
        };
        let other_spelling = || match std::str::from_utf8(bytes) {
            Ok(text) if !text.is_ascii() => {
                let words = text.split(|c: char| {
                    c.is_whitespace() || c.is_ascii_punctuation() && c != '_' && c != '$'
                });
                words
                    .filter(|word| !word.is_ascii())
                    .any(|word| self.has(word))
            }
            _ => false,
        };
        let may_have = has_name(bytes)
            || memchr::memchr_iter(b'\\', bytes).any(hides)
            || without_signs()
            || other_spelling();
        may_have
            .then(|| written(grammar, bytes, &|word| self.has(word)))
            .filter(|written| !written.is_empty())
            .map(|written| Places {
                written,
                facts: extract(grammar, bytes),
            })
    }
}

/// The symbol that the question is about.
pub struct Subject {
    pub key: DefinitionKey,
    /// Whether it lies in no other symbol. A key or a keyword cannot mean it then.
    pub is_top_level: bool,
    /// The methods that it overrides, up to the first.
    pub overrides: BTreeSet<DefinitionKey>,
}

/// The places in one file that have no record, in source order.
pub fn without_record(places: &Places, edges: &[StoredEdge], subject: &Subject) -> Vec<Position> {
    let file = File {
        facts: &places.facts,
        edges,
        subject,
    };
    let mut missing = BTreeSet::new();
    // Where a local gets its value, by name. The facts do not say where they bound one.
    let mut declared: BTreeMap<&str, Vec<Position>> = BTreeMap::new();
    for place in &places.written {
        match file.has_record(place) {
            Some(true) => {}
            Some(false) => _ = missing.insert(place.at),
            None => declared.entry(&place.name).or_default().push(place.at),
        }
    }
    for (name, at) in declared {
        if file.locals(name) < at.len() {
            missing.extend(at);
        }
    }
    missing.into_iter().collect()
}

struct File<'a> {
    facts: &'a FileFacts,
    edges: &'a [StoredEdge],
    subject: &'a Subject,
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

    /// `None` where a local is declared, which is only known for all of them together.
    fn has_record(&self, place: &Written) -> Option<bool> {
        let (facts, mut at) = (self.facts, place.at);
        if let What::ImportPath { first, last } = place.what {
            let imports = facts.imports.iter();
            let mut here = imports.filter(|i| first <= i.at && i.at < last).peekable();
            let is_read = here.peek().is_some();
            let has_use = |i: &Import| token(i).is_none_or(|at| !self.uses(at).is_empty());
            return Some(is_read && here.all(has_use));
        }
        if facts.definitions.iter().any(|d| d.name.at == at) {
            return Some(true);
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
            return Some(false);
        }
        let sites = facts.sites.iter().filter(|site| site.name.at == at);
        let sites: Vec<&Site> = sites.collect();
        if !uses.is_empty() || !sites.is_empty() {
            // One token can use two symbols, and the resolver can know one of them only.
            let silent = sites.iter().filter(|site| !self.is_harmless(site));
            return Some(silent.count() <= uses.len());
        }
        match place.what {
            What::Declares => None,
            // The signature is a part of the definition.
            What::Signature => Some(facts.definitions.iter().any(|d| {
                let lines = d.extent.first..=d.extent.last;
                d.name.text == place.name && lines.contains(&at.line)
            })),
            What::Key => Some(self.subject.is_top_level),
            _ => Some(false),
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

    /// Whether a use without an edge cannot mean the subject.
    fn is_harmless(&self, site: &Site) -> bool {
        match site.qualifier {
            Qualifier::None => self.is_local(site),
            Qualifier::Field(_) => self.subject.is_top_level,
            _ => false,
        }
    }

    /// Whether the nearest scope with the name has only locals of it.
    fn is_local(&self, site: &Site) -> bool {
        let scopes = &self.facts.scopes;
        let mut next = Some(site.scope);
        while let Some(at) = next {
            let scope = &scopes[at];
            // The members of a type are not seen from the functions in it.
            let is_seen = scope.kind != ScopeKind::Type || at == site.scope;
            if let Some(bound) = scope.names.get(&site.name.text).filter(|_| is_seen) {
                return bound.iter().all(|b| matches!(b, Binding::Local { .. }));
            }
            next = scope.parent;
        }
        false
    }

    /// How many times the file binds a local of this name, or 0 if a scope binds it both as a
    /// local and as something else.
    fn locals(&self, name: &str) -> usize {
        let bound = self.facts.scopes.iter().filter_map(|s| s.names.get(name));
        let mut all = 0;
        for bound in bound {
            let is_local = |b: &&Binding| matches!(b, Binding::Local { .. });
            match bound.iter().filter(is_local).count() {
                0 => {}
                n if n == bound.len() => all += n,
                _ => return 0,
            }
        }
        all
    }
}
