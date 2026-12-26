//! The rows of one generation. Any change to a table, to what a value means or to a number below
//! needs a new [`FORMAT`](super::FORMAT). The text of `facts` alone does not: it is read only
//! from an index whose name has the digest of this very code.
use super::OpenError;
use super::outside::{self, OutsideImport};
use crate::budget::Budget;
use crate::data::{identifiers, is_in_name};
use crate::snapshot::Sha256;
use crate::worktree::{Entry, sha256};
use rusqlite::{Connection, OptionalExtension, Params, Row, Statement, Transaction, params};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use unicode_normalization::UnicodeNormalization;
use zexplore_syntax::edges::{Edge, EdgeKind, Outcome, Reason, Target};
use zexplore_syntax::evidence::EvidenceClass;
use zexplore_syntax::facts::{
    Declaration, Definition, FileFacts, Gaps, Import, Language, Lines, Position, SymbolKind, Token,
};
use zexplore_syntax::resolve::FolderUse;
use zexplore_syntax::written::{Filed, NAMED, Spot, Text, What};

/// References between rows are checked at the commit, so files can be written in any order and an
/// update that leaves an edge without its target publishes nothing.
// AUTOINCREMENT, so that no number is used twice. A new definition would otherwise take over the edges
// of one that the same update removed, and the check of the foreign keys would find nothing wrong.
pub(super) const TABLES: &str = "
CREATE TABLE IF NOT EXISTS generation(
    only_row INTEGER PRIMARY KEY CHECK (only_row = 1),
    number INTEGER NOT NULL,
    snapshot TEXT NOT NULL,
    check_context TEXT
);
CREATE TABLE IF NOT EXISTS file(
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    path TEXT NOT NULL UNIQUE,
    entry INTEGER NOT NULL,
    content TEXT,
    check_record TEXT NOT NULL,
    state INTEGER NOT NULL,
    parse_errors INTEGER NOT NULL,
    depth_cutoffs INTEGER NOT NULL,
    possible_macro_calls INTEGER NOT NULL,
    problem INTEGER NOT NULL,
    writes_constructor INTEGER NOT NULL,
    open_sites INTEGER NOT NULL DEFAULT 0,
    edges_digest TEXT,
    facts BLOB
);
CREATE INDEX IF NOT EXISTS file_constructor ON file(path) WHERE writes_constructor = 1;
CREATE INDEX IF NOT EXISTS file_problem ON file(path) WHERE problem = 1;
CREATE INDEX IF NOT EXISTS file_open_sites ON file(path, open_sites) WHERE open_sites > 0;
CREATE TABLE IF NOT EXISTS definition(
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    file INTEGER NOT NULL REFERENCES file DEFERRABLE INITIALLY DEFERRED,
    qualified_name TEXT NOT NULL,
    name TEXT NOT NULL,
    kind TEXT NOT NULL,
    line INTEGER NOT NULL,
    column INTEGER NOT NULL,
    first INTEGER NOT NULL,
    last INTEGER NOT NULL,
    -- JSON, in source order. NULL if this is the only place that declares it.
    declarations TEXT,
    UNIQUE (file, qualified_name)
);
CREATE INDEX IF NOT EXISTS definition_name ON definition(name);
CREATE TABLE IF NOT EXISTS edge(
    file INTEGER NOT NULL REFERENCES file DEFERRABLE INITIALLY DEFERRED,
    line INTEGER NOT NULL,
    column INTEGER NOT NULL,
    kind INTEGER NOT NULL,
    n INTEGER NOT NULL,
    name TEXT NOT NULL,
    alias TEXT,
    from_definition INTEGER REFERENCES definition DEFERRABLE INITIALLY DEFERRED,
    outcome INTEGER NOT NULL,
    complete INTEGER NOT NULL,
    open INTEGER NOT NULL,
    class INTEGER NOT NULL,
    target INTEGER REFERENCES definition DEFERRABLE INITIALLY DEFERRED,
    whole INTEGER NOT NULL,
    PRIMARY KEY (file, line, column, kind, n)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS edge_target ON edge(target) WHERE target IS NOT NULL;
CREATE INDEX IF NOT EXISTS edge_from ON edge(from_definition) WHERE from_definition IS NOT NULL;
CREATE INDEX IF NOT EXISTS edge_open ON edge(name, open) WHERE open > 0;
CREATE INDEX IF NOT EXISTS edge_any_subject ON edge(file) WHERE open = 2;
CREATE INDEX IF NOT EXISTS edge_for_these ON edge(file) WHERE open = 3;
CREATE TABLE IF NOT EXISTS candidate(
    file INTEGER NOT NULL,
    line INTEGER NOT NULL,
    column INTEGER NOT NULL,
    kind INTEGER NOT NULL,
    n INTEGER NOT NULL,
    target INTEGER NOT NULL REFERENCES definition DEFERRABLE INITIALLY DEFERRED,
    PRIMARY KEY (file, line, column, kind, n, target),
    FOREIGN KEY (file, line, column, kind, n) REFERENCES edge DEFERRABLE INITIALLY DEFERRED
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS candidate_target ON candidate(target);
CREATE TABLE IF NOT EXISTS data_name(
    name TEXT NOT NULL,
    file INTEGER NOT NULL REFERENCES file DEFERRABLE INITIALLY DEFERRED,
    PRIMARY KEY (name, file)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS data_name_file ON data_name(file);
CREATE TABLE IF NOT EXISTS computed_load(
    file INTEGER NOT NULL REFERENCES file DEFERRABLE INITIALLY DEFERRED,
    line INTEGER NOT NULL,
    column INTEGER NOT NULL,
    PRIMARY KEY (file, line, column)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS script(
    file INTEGER PRIMARY KEY REFERENCES file DEFERRABLE INITIALLY DEFERRED
);
CREATE TABLE IF NOT EXISTS globals_read(
    file INTEGER NOT NULL REFERENCES file DEFERRABLE INITIALLY DEFERRED,
    line INTEGER NOT NULL,
    column INTEGER NOT NULL,
    PRIMARY KEY (file, line, column)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS import_place(
    file INTEGER NOT NULL REFERENCES file DEFERRABLE INITIALLY DEFERRED,
    line INTEGER NOT NULL,
    column INTEGER NOT NULL,
    -- 1 if the name can be had without being written, 0 if it is local to a function.
    held INTEGER NOT NULL,
    PRIMARY KEY (file, line, column)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS computed_member(
    file INTEGER NOT NULL REFERENCES file DEFERRABLE INITIALLY DEFERRED,
    line INTEGER NOT NULL,
    column INTEGER NOT NULL,
    -- The name that the key consists of, or NULL.
    key_line INTEGER,
    key_column INTEGER,
    kept INTEGER NOT NULL,
    number INTEGER NOT NULL,
    -- 1 for an item of a collection, which is no member.
    item INTEGER NOT NULL,
    PRIMARY KEY (file, line, column)
) WITHOUT ROWID;
-- Where a TypeScript file writes `export * from`. The edge there has the path for a name.
CREATE TABLE IF NOT EXISTS star(
    file INTEGER NOT NULL REFERENCES file DEFERRABLE INITIALLY DEFERRED,
    line INTEGER NOT NULL,
    column INTEGER NOT NULL,
    PRIMARY KEY (file, line, column)
) WITHOUT ROWID;
-- What a TypeScript file with an `export *` exports itself, by the name that others import and the
-- place where the file writes its own name for it.
CREATE TABLE IF NOT EXISTS own_export(
    file INTEGER NOT NULL REFERENCES file DEFERRABLE INITIALLY DEFERRED,
    name TEXT NOT NULL,
    line INTEGER NOT NULL,
    column INTEGER NOT NULL,
    PRIMARY KEY (file, name, line, column)
) WITHOUT ROWID;
-- The names in TypeScript that stand for nothing when the code runs.
CREATE TABLE IF NOT EXISTS erased(
    file INTEGER NOT NULL REFERENCES file DEFERRABLE INITIALLY DEFERRED,
    line INTEGER NOT NULL,
    column INTEGER NOT NULL,
    PRIMARY KEY (file, line, column)
) WITHOUT ROWID;
-- The names of constants whose value is written out.
CREATE TABLE IF NOT EXISTS written_constant(
    file INTEGER NOT NULL REFERENCES file DEFERRABLE INITIALLY DEFERRED,
    line INTEGER NOT NULL,
    column INTEGER NOT NULL,
    PRIMARY KEY (file, line, column)
) WITHOUT ROWID;
-- The imports and loads that the resolver found no file for.
CREATE TABLE IF NOT EXISTS outside_import(
    file INTEGER NOT NULL REFERENCES file DEFERRABLE INITIALLY DEFERRED,
    n INTEGER NOT NULL,
    line INTEGER NOT NULL,
    column INTEGER NOT NULL,
    module TEXT NOT NULL,
    name TEXT,
    passed_on INTEGER NOT NULL,
    offered INTEGER NOT NULL,
    -- Where its edge is, or its place in `folder_use`.
    edge_line INTEGER NOT NULL,
    edge_column INTEGER NOT NULL,
    PRIMARY KEY (file, n)
) WITHOUT ROWID;
-- The places that stand for a Python package without a file. An import gives it a name.
CREATE TABLE IF NOT EXISTS folder_use(
    file INTEGER NOT NULL REFERENCES file DEFERRABLE INITIALLY DEFERRED,
    n INTEGER NOT NULL,
    line INTEGER NOT NULL,
    column INTEGER NOT NULL,
    folder TEXT NOT NULL,
    name TEXT,
    whole INTEGER NOT NULL,
    PRIMARY KEY (file, n)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS folder_use_folder ON folder_use(folder);
CREATE TABLE IF NOT EXISTS builtin_method_wrapper(
    file INTEGER NOT NULL REFERENCES file DEFERRABLE INITIALLY DEFERRED,
    line INTEGER NOT NULL,
    PRIMARY KEY (file, line)
) WITHOUT ROWID;
-- The names that a file uses for all that they stand for. In Python also those it renames.
CREATE TABLE IF NOT EXISTS whole_name(
    file INTEGER NOT NULL REFERENCES file DEFERRABLE INITIALLY DEFERRED,
    name TEXT NOT NULL,
    PRIMARY KEY (file, name)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS whole_name_name ON whole_name(name);
-- Where a code file writes a name, so that a question about that name need not read the file.
CREATE TABLE IF NOT EXISTS written(
    name INTEGER NOT NULL,
    file INTEGER NOT NULL REFERENCES file DEFERRABLE INITIALLY DEFERRED,
    places BLOB NOT NULL,
    PRIMARY KEY (name, file)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS written_file ON written(file);
-- Where the names stand that a TypeScript file makes its default export.
CREATE TABLE IF NOT EXISTS default_export(
    file INTEGER PRIMARY KEY REFERENCES file DEFERRABLE INITIALLY DEFERRED,
    places BLOB NOT NULL
);
";

// Stored as positions in these lists, so only ever append.
const KINDS: [EdgeKind; 6] = [
    EdgeKind::Calls,
    EdgeKind::References,
    EdgeKind::Imports,
    EdgeKind::ReExports,
    EdgeKind::Implements,
    EdgeKind::Overrides,
];
const CLASSES: [EvidenceClass; 4] = [
    EvidenceClass::CompilerConfirmed,
    EvidenceClass::Syntactic,
    EvidenceClass::Inferred,
    EvidenceClass::Unresolved,
];
const REASONS: [Reason; 6] = [
    Reason::NotFound,
    Reason::Ambiguous,
    Reason::UntypedReceiver,
    Reason::ComputedName,
    Reason::FunctionValue,
    Reason::EvaluatedCode,
];
// The outcomes. An unresolved one is `UNRESOLVED` plus the position of its reason.
const EXACT: u8 = 0;
const DISPATCH: u8 = 1;
const EXTERNAL: u8 = 2;
const UNRESOLVED: u8 = 3;
// Whether a site keeps an answer from being complete: for no subject, for one that it may name,
// or for every subject.
const CLOSED: u8 = 0;
const OPEN: u8 = 1;
const OPEN_FOR_ANY: u8 = 2;
/// Open, but only to the symbols that are candidates: nothing else can run there.
const OPEN_FOR_OFFERED: u8 = 3;
// What lies at a path. Its content is a digest, or the commit of a submodule.
const FILE: u8 = 0;
const LINK: u8 = 1;
const SUBMODULE: u8 = 2;
const NOT_READ: u8 = 3;
// The states of a file.
const CODE: u8 = 0;
const DATA: u8 = 1;
const UNDECODED: u8 = 2;
const UNSUPPORTED: u8 = 3;
const UNREAD: u8 = 4;

fn number<T: PartialEq>(all: &[T], one: T) -> u8 {
    let at = all.iter().position(|x| *x == one).expect("a listed value");
    at as u8
}
fn listed<T: Copy>(all: &[T], number: u8) -> Result<T, OpenError> {
    let unknown = || OpenError::Damaged(format!("unknown code {number}"));
    all.get(usize::from(number)).copied().ok_or_else(unknown)
}
fn damaged(e: impl std::fmt::Display) -> OpenError {
    OpenError::Damaged(e.to_string())
}

/// Text without its quotes, for a value that is written as one JSON string.
fn word(kind: SymbolKind) -> String {
    match serde_json::to_value(kind) {
        Ok(serde_json::Value::String(word)) => word,
        other => unreachable!("a symbol kind is written as {other:?}"),
    }
}

// The resolver records direct writes and setattr, including writes through
// an unknown receiver. A method can also replace a hook on its own class.
fn writes_constructor(facts: &FileFacts) -> bool {
    let hook = |name: &str| match facts.language {
        Language::Python => matches!(
            name,
            "__init__" | "__new__" | "__post_init__" | "__setattr__"
        ),
        Language::TypeScript => name == "constructor",
        Language::Rust => false,
    };
    (facts.language == Language::Python && !facts.rewritten.is_empty())
        || facts
            .assigned_members
            .iter()
            .chain(&facts.patched_members)
            .chain(&facts.replaced_properties)
            .chain(facts.scopes.iter().flat_map(|s| &s.reassigned))
            .any(|name| hook(name))
}

/// What a name is filed under: the first 6 bytes of its digest, so that no name is stored. Most are
/// the whole texts of strings, which no question asks for, but a question could. Two names can share
/// a key, so a question reads the bytes at each place and keeps only those that write its name.
fn filed_as(name: &str) -> i64 {
    let digest = sha256(name.as_bytes());
    let digits = &digest.as_str()[..KEY_DIGITS];
    i64::from_str_radix(digits, 16).expect("a digest is written in hexadecimal")
}

/// This crate's own tests keep one byte, so that names share a key often.
const KEY_DIGITS: usize = if cfg!(test) { 2 } else { 12 };

/// The names that a question may look up to find these places. A word outside ASCII is also under
/// its identifiers, which Python compares in the form NFKC, and one with a character that is only
/// named is also under that character. [`written`] looks them up.
fn by_name(filed: &Filed) -> BTreeMap<i64, Vec<Spot>> {
    let mut found: BTreeMap<i64, Vec<Spot>> = BTreeMap::new();
    for (name, spots) in &filed.names {
        let mut names = BTreeSet::from([filed_as(name)]);
        if !name.is_ascii() && name.chars().all(is_in_name) {
            names.extend(identifiers(name).iter().map(|name| filed_as(name)));
        }
        if name.contains(NAMED) {
            names.insert(filed_as(&NAMED.to_string()));
        }
        for under in names {
            found.entry(under).or_default().extend(spots);
        }
    }
    for spots in found.values_mut() {
        spots.sort_by_key(|spot| spot.at);
        spots.dedup();
    }
    found
}

/// The places in each file that are filed under one of the names, and under the names they may be
/// meant by. `names` has the identifiers of its names outside ASCII already. The bytes of a place
/// say whether it really has one of them.
pub(super) fn written(
    db: &Connection,
    names: &BTreeSet<String>,
) -> Result<BTreeMap<String, Vec<Spot>>, OpenError> {
    let mut keys: BTreeSet<i64> = names.iter().map(|name| filed_as(name)).collect();
    if names.iter().any(|name| !name.is_ascii()) {
        keys.insert(filed_as(&NAMED.to_string()));
    }
    let mut select = db.prepare_cached(
        "SELECT path, places FROM written JOIN file ON file.id = written.file
             WHERE written.name = ?",
    )?;
    let mut found: BTreeMap<String, Vec<Spot>> = BTreeMap::new();
    for key in keys {
        let mut rows = select.query([key])?;
        while let Some(row) = rows.next()? {
            let path: String = row.get(0)?;
            let places: Vec<u8> = row.get(1)?;
            found
                .entry(path)
                .or_default()
                .extend(unpack_places(&places)?);
        }
    }
    Ok(found)
}

/// Where the file's default export names stand, as [`default_exports`] would say.
///
/// [`default_exports`]: zexplore_syntax::written::default_exports
pub(super) fn default_export_places(
    db: &Connection,
    path: &str,
) -> Result<Vec<Range<Position>>, OpenError> {
    let places: Option<Vec<u8>> = db
        .prepare_cached(
            "SELECT places FROM default_export JOIN file ON file.id = default_export.file
             WHERE path = ?",
        )?
        .query_row([path], |row| row.get(0))
        .optional()?;
    places.map_or(Ok(vec![]), |places| unpack_ranges(&places))
}

fn varint(out: &mut Vec<u8>, mut n: u32) {
    while n >= 128 {
        out.push(n as u8 | 128);
        n >>= 7;
    }
    out.push(n as u8);
}

fn read_varint(bytes: &mut &[u8]) -> Result<u32, OpenError> {
    let mut n = 0;
    for shift in (0..32).step_by(7) {
        let (&byte, rest) = bytes.split_first().ok_or_else(|| damaged("a cut number"))?;
        *bytes = rest;
        n |= u32::from(byte & 127) << shift;
        if byte < 128 {
            return Ok(n);
        }
    }
    Err(damaged("a number that is too long"))
}

/// Stored as positions in these lists, so only ever append. An import path has its own.
const WHATS: [What; 11] = [
    What::Naming,
    What::NamingMember,
    What::Declares,
    What::DeclaresType,
    What::Type,
    What::Member,
    What::VariableAndKey,
    What::NotFollowed,
    What::Signature,
    What::Key,
    What::Code,
];
const IMPORT_PATH: u8 = 15;
const TEXTS: [Text; 6] = [
    Text::Word,
    Text::DefaultImport,
    Text::String {
        raw: false,
        annotated: false,
    },
    Text::String {
        raw: true,
        annotated: false,
    },
    Text::String {
        raw: false,
        annotated: true,
    },
    Text::String {
        raw: true,
        annotated: true,
    },
];

/// Each place as its line after the one before, its column, what stands there and how the name is
/// read, its length, and for an import path where the statement starts and ends. `spots` are in
/// source order.
pub(super) fn pack_places(spots: &[Spot]) -> Vec<u8> {
    let (mut out, mut line) = (vec![], 0);
    for spot in spots {
        varint(&mut out, spot.at.line - line);
        line = spot.at.line;
        varint(&mut out, spot.at.column);
        let what = match spot.what {
            What::ImportPath { .. } => IMPORT_PATH,
            what => WHATS.iter().position(|w| *w == what).expect("listed") as u8,
        };
        let text = TEXTS.iter().position(|t| *t == spot.text).expect("listed") as u8;
        out.push(what | text << 4);
        varint(&mut out, spot.length);
        if let What::ImportPath { first, last } = spot.what {
            for n in [first.line, first.column, last.line, last.column] {
                varint(&mut out, n);
            }
        }
    }
    out
}

pub(super) fn unpack_places(mut bytes: &[u8]) -> Result<Vec<Spot>, OpenError> {
    let (mut spots, mut line) = (vec![], 0u32);
    let bytes = &mut bytes;
    while !bytes.is_empty() {
        let after = read_varint(bytes)?;
        line = line
            .checked_add(after)
            .ok_or_else(|| damaged("a line that is too far"))?;
        let column = read_varint(bytes)?;
        let (&kind, rest) = bytes.split_first().ok_or_else(|| damaged("a cut place"))?;
        *bytes = rest;
        let text = TEXTS.get(usize::from(kind >> 4));
        let text = *text.ok_or_else(|| damaged("an unknown kind of text"))?;
        let length = read_varint(bytes)?;
        let what = match kind & 15 {
            IMPORT_PATH => {
                let mut position = || {
                    let line = read_varint(bytes)?;
                    let column = read_varint(bytes)?;
                    Ok::<_, OpenError>(Position { line, column })
                };
                What::ImportPath {
                    first: position()?,
                    last: position()?,
                }
            }
            what => *WHATS
                .get(usize::from(what))
                .ok_or_else(|| damaged("an unknown kind of place"))?,
        };
        let at = Position { line, column };
        spots.push(Spot {
            at,
            length,
            what,
            text,
        });
    }
    Ok(spots)
}

pub(super) fn pack_ranges(ranges: &[Range<Position>]) -> Vec<u8> {
    let mut out = vec![];
    for range in ranges {
        let (first, last) = (range.start, range.end);
        for n in [first.line, first.column, last.line, last.column] {
            varint(&mut out, n);
        }
    }
    out
}

pub(super) fn unpack_ranges(mut bytes: &[u8]) -> Result<Vec<Range<Position>>, OpenError> {
    let mut ranges = vec![];
    while !bytes.is_empty() {
        let mut position = || {
            let line = read_varint(&mut bytes)?;
            let column = read_varint(&mut bytes)?;
            Ok::<_, OpenError>(Position { line, column })
        };
        ranges.push(position()?..position()?);
    }
    Ok(ranges)
}

fn pack(facts: &FileFacts) -> Vec<u8> {
    let json = serde_json::to_vec(facts).expect("facts are plain data");
    lz4_flex::compress_prepend_size(&json)
}
fn unpack(bytes: &[u8]) -> Result<FileFacts, OpenError> {
    let json = lz4_flex::decompress_size_prepended(bytes).map_err(damaged)?;
    serde_json::from_slice(&json).map_err(damaged)
}

fn digest(edges: &[Edge]) -> String {
    let mut text = Vec::new();
    serde_json::to_writer(&mut text, edges).expect("edges are plain data");
    sha256(&text).as_str().to_owned()
}

/// One path of the snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredFile {
    pub path: String,
    pub entry: Entry,
    /// What the change check wants back, not interpreted here.
    pub check_record: String,
}

/// What a file turned out to be.
#[derive(Clone, Copy, Debug)]
pub enum Content<'a> {
    Code(&'a FileFacts),
    /// A format on the list of data files, with the names in it.
    Data {
        names: &'a BTreeSet<String>,
        /// False if the format has escapes and could not be decoded, so names may be missing.
        decoded: bool,
    },
    /// Neither a supported language nor on the list of data files.
    Unsupported,
    Unread,
}

/// Why a file keeps an answer from being complete.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// Code that the parser did not fully see.
    Gaps(Gaps),
    UndecodedData,
    Unsupported,
    Unread,
}

/// The first of a list that can be too long to return.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct First<T> {
    pub total: u64,
    pub rows: Vec<T>,
}

/// Which open sites to list. An open site keeps an answer from being complete: it is unresolved,
/// or it is a dispatch whose candidates are not all known.
#[derive(Clone, Copy, Debug)]
pub enum Open<'a> {
    /// Those with this name, without the ones in `ForAnySubject`, so that no site counts twice.
    Named(&'a str),
    /// Those that may reach any subject: evaluated code and computed names.
    ForAnySubject,
    /// Those that are open to their candidates only, and have this definition among them.
    /// Without one, all that are open so.
    Among(Option<DefinitionKey>),
    /// All of them, for a subject that escapes as a value and may be reached by any name.
    All,
}

/// Changes to the rows, published together or not at all.
pub struct Update<'a>(pub(super) &'a Transaction<'a>, pub(super) u64);

/// Line, column, kind and a number from 0, because one token can name two symbols in the same way:
/// `{ name }` in a literal is a use of the variable and of the field.
type At = (u32, u32, u8, u32);

#[derive(PartialEq, Eq)]
struct EdgeRow {
    name: String,
    alias: Option<String>,
    from: Option<i64>,
    outcome: u8,
    complete: bool,
    class: u8,
    target: Option<i64>,
    /// Whether a module that the edge may lead to is passed on there.
    whole: bool,
    /// See [`Edge::only_offered`].
    only_offered: bool,
    candidates: BTreeSet<i64>,
}

impl EdgeRow {
    fn open(&self) -> u8 {
        let for_any = [Reason::ComputedName, Reason::EvaluatedCode];
        if self.only_offered {
            OPEN_FOR_OFFERED
        } else if for_any
            .map(|r| UNRESOLVED + number(&REASONS, r))
            .contains(&self.outcome)
        {
            OPEN_FOR_ANY
        } else if self.outcome >= UNRESOLVED || (self.outcome == DISPATCH && !self.complete) {
            // An unresolved site stays open even if all its candidates are known, because the
            // source does not say which one runs.
            OPEN
        } else {
            CLOSED
        }
    }
}

impl Update<'_> {
    pub(crate) fn file_counts(&self) -> Result<FileCounts, OpenError> {
        file_counts(self.0)
    }

    /// The number of the generation that this one replaces, or 0. Another process may have
    /// published since the caller looked, and then changes made for the older one do not fit.
    pub fn replaces(&self) -> u64 {
        self.1
    }

    /// Replaces what the change check wants back for a file whose content is the same.
    pub fn put_check_record(&self, path: &str, record: &str) -> Result<(), OpenError> {
        let id = self.file_id(path)?;
        self.0
            .prepare_cached("UPDATE file SET check_record = ? WHERE id = ?")?
            .execute(params![record, id])?;
        Ok(())
    }

    fn file_id(&self, path: &str) -> Result<i64, OpenError> {
        let mut find = self
            .0
            .prepare_cached("SELECT id FROM file WHERE path = ?")?;
        let id = find.query_row([path], |r| r.get(0)).optional()?;
        id.ok_or_else(|| OpenError::Rejected(format!("{path} is not in this snapshot")))
    }

    /// Files where a code file writes each name, and its default exports. [`Self::put_file`] has
    /// removed what was there.
    pub fn put_written(&self, path: &str, filed: &Filed) -> Result<(), OpenError> {
        let id = self.file_id(path)?;
        let mut insert = self
            .0
            .prepare_cached("INSERT INTO written VALUES (?, ?, ?)")?;
        for (name, spots) in by_name(filed) {
            insert.execute(params![name, id, pack_places(&spots)])?;
        }
        if !filed.default_exports.is_empty() {
            self.0
                .prepare_cached("INSERT INTO default_export VALUES (?, ?)")?
                .execute(params![id, pack_ranges(&filed.default_exports)])?;
        }
        Ok(())
    }

    fn clear(&self, file: i64, tables: &[&str]) -> Result<(), OpenError> {
        for table in tables {
            self.0
                .prepare_cached(&format!("DELETE FROM {table} WHERE file = ?"))?
                .execute([file])?;
        }
        Ok(())
    }

    /// Adds a file or replaces what is known of it. A definition that keeps its qualified name
    /// keeps its row, so edges from other files still reach it. The file's own edges stay until
    /// `put_edges` replaces them, and go at once if it is not code.
    pub fn put_file(&self, file: &StoredFile, content: Content) -> Result<(), OpenError> {
        let nothing = BTreeSet::new();
        let (state, facts, names) = match content {
            Content::Code(facts) => (CODE, Some(facts), &nothing),
            Content::Data {
                names,
                decoded: true,
            } => (DATA, None, names),
            Content::Data {
                names,
                decoded: false,
            } => (UNDECODED, None, names),
            Content::Unsupported => (UNSUPPORTED, None, &nothing),
            Content::Unread => (UNREAD, None, &nothing),
        };
        let (entry, text) = match &file.entry {
            Entry::File { sha256 } => (FILE, Some(sha256.as_str())),
            Entry::Link { sha256 } => (LINK, Some(sha256.as_str())),
            Entry::Submodule { commit } => (SUBMODULE, commit.as_deref()),
            Entry::Unread => (NOT_READ, None),
        };
        let gaps = facts.map(|facts| facts.gaps.clone()).unwrap_or_default();
        self.0
            .prepare_cached(
                "INSERT INTO file(path, entry, content, check_record, state, parse_errors, depth_cutoffs,
                     possible_macro_calls, problem, writes_constructor, facts) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                 ON CONFLICT(path) DO UPDATE SET entry = excluded.entry, content = excluded.content,
                     check_record = excluded.check_record, state = excluded.state,
                     parse_errors = excluded.parse_errors, depth_cutoffs = excluded.depth_cutoffs,
                     possible_macro_calls = excluded.possible_macro_calls,
                     problem = excluded.problem, writes_constructor = excluded.writes_constructor,
                     facts = excluded.facts,
                     edges_digest = NULL",
            )?
            .execute(params![
                file.path,
                entry,
                text,
                file.check_record,
                state,
                gaps.parse_errors,
                gaps.depth_cutoffs,
                gaps.possible_macro_calls,
                state > DATA || gaps != Gaps::default(),
                facts.is_some_and(writes_constructor),
                facts.map(pack)
            ])?;
        let id = self.file_id(&file.path)?;
        let by_file = [
            "data_name",
            "computed_load",
            "script",
            "globals_read",
            "import_place",
            "computed_member",
            "written_constant",
            "own_export",
            "star",
            "erased",
            "written",
            "default_export",
        ];
        self.clear(id, &by_file)?;
        let modules = facts.map(|facts| &*facts.modules);
        if modules.is_some_and(|m| m.script) {
            self.0
                .prepare_cached("INSERT INTO script VALUES (?)")?
                .execute([id])?;
        }
        for (places, held) in modules
            .iter()
            .flat_map(|m| [(&m.local_imports, false), (&m.held_imports, true)])
        {
            for at in places {
                self.0
                    .prepare_cached("INSERT OR REPLACE INTO import_place VALUES (?, ?, ?, ?)")?
                    .execute(params![id, at.line, at.column, held])?;
            }
        }
        for at in modules.iter().flat_map(|m| &m.globals_reads) {
            self.0
                .prepare_cached("INSERT OR IGNORE INTO globals_read VALUES (?, ?, ?)")?
                .execute(params![id, at.line, at.column])?;
        }
        for at in facts.iter().flat_map(|facts| &facts.modules.computed_loads) {
            self.0
                .prepare_cached("INSERT OR IGNORE INTO computed_load VALUES (?, ?, ?)")?
                .execute(params![id, at.line, at.column])?;
        }
        for place in facts.iter().flat_map(|facts| &facts.computed.places) {
            let (at, key) = (place.at, place.key);
            // Two at one place count as the one that is kept.
            self.0
                .prepare_cached(
                    "INSERT INTO computed_member VALUES (?, ?, ?, ?, ?, ?, ?, ?)
                     ON CONFLICT DO UPDATE SET kept = max(kept, excluded.kept),
                         number = min(number, excluded.number),
                         item = min(item, excluded.item),
                         key_line = NULL, key_column = NULL",
                )?
                .execute(params![
                    id,
                    at.line,
                    at.column,
                    key.map(|key| key.line),
                    key.map(|key| key.column),
                    place.is_kept,
                    place.is_number,
                    place.is_item
                ])?;
        }
        for at in modules.iter().flat_map(|m| &m.erased) {
            self.0
                .prepare_cached("INSERT INTO erased VALUES (?, ?, ?)")?
                .execute(params![id, at.line, at.column])?;
        }
        for at in facts.map(star_exports).unwrap_or_default() {
            self.0
                .prepare_cached("INSERT OR IGNORE INTO star VALUES (?, ?, ?)")?
                .execute(params![id, at.line, at.column])?;
        }
        for (name, at) in facts
            .map(|f| own_exports(&file.path, f))
            .unwrap_or_default()
        {
            self.0
                .prepare_cached("INSERT OR IGNORE INTO own_export VALUES (?, ?, ?, ?)")?
                .execute(params![id, name, at.line, at.column])?;
        }
        let constants = facts.iter().flat_map(|facts| {
            let computed = &facts.computed;
            computed
                .constants
                .iter()
                .chain(computed.implicit_enum_numbers(&file.path))
        });
        for at in constants {
            self.0
                .prepare_cached("INSERT OR IGNORE INTO written_constant VALUES (?, ?, ?)")?
                .execute(params![id, at.line, at.column])?;
        }
        for name in names {
            self.0
                .prepare_cached("INSERT INTO data_name VALUES (?, ?)")?
                .execute(params![name, id])?;
        }
        if facts.is_none() {
            let tables = [
                "candidate",
                "edge",
                "outside_import",
                "folder_use",
                "builtin_method_wrapper",
                "whole_name",
            ];
            self.clear(id, &tables)?;
            self.count_open_sites(id, 0)?;
        }
        self.put_definitions(id, facts)
    }

    /// Kept with the file, because counting all of them takes longer than the rest of an answer.
    fn count_open_sites(&self, file: i64, count: usize) -> Result<(), OpenError> {
        self.0
            .prepare_cached("UPDATE file SET open_sites = ? WHERE id = ?")?
            .execute(params![count as i64, file])?;
        Ok(())
    }

    fn put_definitions(&self, file: i64, facts: Option<&FileFacts>) -> Result<(), OpenError> {
        let mut old: BTreeMap<String, i64> = self
            .0
            .prepare_cached("SELECT qualified_name, id FROM definition WHERE file = ?")?
            .query_map([file], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        let mut seen = BTreeSet::new();
        // The file's own module. An edge can lead to it, and no token names it.
        let module = facts.map(|facts| Definition {
            kind: SymbolKind::Module,
            property: false,
            is_static: false,
            merged: Vec::new(),
            declarations: Vec::new(),
            name: Token {
                text: String::new(),
                at: Position { line: 1, column: 1 },
            },
            qualified_name: String::new(),
            extent: Lines {
                first: 1,
                last: facts.lines,
            },
            scope: 0,
            body: None,
        });
        for d in module
            .iter()
            .chain(facts.map_or(&[][..], |facts| &facts.definitions))
        {
            if !seen.insert(&d.qualified_name) {
                let what = format!("two definitions are called {}", d.qualified_name);
                return Err(OpenError::Rejected(what));
            }
            let declarations = (!d.declarations.is_empty())
                .then(|| serde_json::to_string(&d.declarations).expect("they are plain numbers"));
            let row = params![
                old.remove(&d.qualified_name),
                file,
                d.qualified_name,
                d.name.text,
                word(d.kind),
                d.name.at.line,
                d.name.at.column,
                d.extent.first,
                d.extent.last,
                declarations,
            ];
            self.0
                .prepare_cached(
                    "INSERT INTO definition VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                     ON CONFLICT(id) DO UPDATE SET name = excluded.name, kind = excluded.kind,
                         line = excluded.line, column = excluded.column,
                         first = excluded.first, last = excluded.last,
                         declarations = excluded.declarations",
                )?
                .execute(row)?;
        }
        for id in old.values() {
            self.0
                .prepare_cached("DELETE FROM definition WHERE id = ?")?
                .execute([id])?;
        }
        Ok(())
    }

    /// Replaces what the file says about modules from elsewhere. `found` tells whether the record
    /// at a place has a target. Returns whether anything changed.
    fn put_outside_imports(
        &self,
        file: i64,
        facts: &FileFacts,
        found: impl Fn(Position) -> bool,
    ) -> Result<bool, OpenError> {
        let imports = outside::imports(facts, &found);
        let names = outside::whole_names(facts, &found);
        let old_imports = self
            .0
            .prepare_cached(
                "SELECT line, column, module, name, passed_on, offered, edge_line, edge_column, NULL
                 FROM outside_import
                 WHERE file = ? ORDER BY n",
            )?
            .query_map([file], |r| outside_import(String::new(), r, 0))?
            .collect::<Result<Vec<_>, _>>()?;
        let old_names = self
            .0
            .prepare_cached("SELECT name FROM whole_name WHERE file = ?")?
            .query_map([file], |r| r.get(0))?
            .collect::<Result<BTreeSet<String>, _>>()?;
        if imports == old_imports && names == old_names {
            return Ok(false);
        }
        self.clear(file, &["outside_import", "whole_name"])?;
        for (n, import) in imports.iter().enumerate() {
            self.0
                .prepare_cached("INSERT INTO outside_import VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)")?
                .execute(params![
                    file,
                    n as i64,
                    import.at.line,
                    import.at.column,
                    import.module,
                    import.name,
                    import.is_passed_on,
                    import.is_offered,
                    import.edge_at.line,
                    import.edge_at.column
                ])?;
        }
        for name in names {
            self.0
                .prepare_cached("INSERT INTO whole_name VALUES (?, ?)")?
                .execute(params![file, name])?;
        }
        Ok(true)
    }

    /// Removes a path with everything that was found in it.
    pub fn remove_file(&self, path: &str) -> Result<(), OpenError> {
        let id = self.file_id(path)?;
        let tables = [
            "candidate",
            "edge",
            "data_name",
            "computed_load",
            "script",
            "globals_read",
            "import_place",
            "computed_member",
            "written_constant",
            "own_export",
            "star",
            "erased",
            "written",
            "default_export",
            "outside_import",
            "folder_use",
            "builtin_method_wrapper",
            "whole_name",
            "definition",
        ];
        self.clear(id, &tables)?;
        self.0
            .prepare_cached("DELETE FROM file WHERE id = ?")?
            .execute([id])?;
        Ok(())
    }

    /// Replaces the places of a file that stand for a package without a file, as `put_edges` does its
    /// edges. Returns whether anything changed.
    pub fn put_folders(&self, path: &str, folders: &[FolderUse]) -> Result<bool, OpenError> {
        let file = self.file_id(path)?;
        let mut old = self.0.prepare_cached(
            "SELECT line, column, folder, name, whole FROM folder_use WHERE file = ? ORDER BY n",
        )?;
        let old = old.query_map([file], |r| {
            Ok(FolderUse {
                at: Position {
                    line: r.get(0)?,
                    column: r.get(1)?,
                },
                folder: r.get(2)?,
                name: r.get(3)?,
                whole: r.get(4)?,
            })
        })?;
        if old.collect::<Result<Vec<_>, _>>()? == folders {
            return Ok(false);
        }
        self.clear(file, &["folder_use"])?;
        for (n, used) in folders.iter().enumerate() {
            self.0
                .prepare_cached("INSERT INTO folder_use VALUES (?, ?, ?, ?, ?, ?, ?)")?
                .execute(params![
                    file,
                    n as i64,
                    used.at.line,
                    used.at.column,
                    used.folder,
                    used.name,
                    used.whole
                ])?;
        }
        Ok(true)
    }

    /// Records the lines whose method wrapper the resolver could prove.
    pub fn put_builtin_method_wrappers(
        &self,
        path: &str,
        lines: &BTreeSet<u32>,
    ) -> Result<(), OpenError> {
        let file = self.file_id(path)?;
        let old = builtin_method_wrappers(self.0, path)?;
        if &old != lines {
            self.clear(file, &["builtin_method_wrapper"])?;
            let mut insert = self
                .0
                .prepare_cached("INSERT INTO builtin_method_wrapper VALUES (?, ?)")?;
            for line in lines {
                insert.execute(params![file, line])?;
            }
        }
        Ok(())
    }

    /// Replaces the edges of a file, after every file that they name was put. `from` counts in
    /// the facts that were put with the file. Returns whether anything changed.
    pub fn put_edges(
        &self,
        path: &str,
        facts: &FileFacts,
        edges: &[Edge],
    ) -> Result<bool, OpenError> {
        let file = self.file_id(path)?;
        // Most files get the edges that they have. `put_file` removes the digest, because an edge
        // counts definitions in the facts, and the same number can mean another one then.
        let digest = digest(edges);
        let mut same = self
            .0
            .prepare_cached("SELECT edges_digest IS ? FROM file WHERE id = ?")?;
        if same.query_row(params![digest, file], |r| r.get(0))? {
            return Ok(false);
        }
        self.0
            .prepare_cached("UPDATE file SET edges_digest = ? WHERE id = ?")?
            .execute(params![digest, file])?;
        let mut new: BTreeMap<At, EdgeRow> = BTreeMap::new();
        for edge in edges {
            let ((line, column, kind), row) = self.row(path, facts, edge)?;
            let mut n = 0;
            for (_, other) in new.range((line, column, kind, 0)..=(line, column, kind, u32::MAX)) {
                if other.target == row.target {
                    let what =
                        format!("two edges of one kind and target at {path}:{line}:{column}");
                    return Err(OpenError::Rejected(what));
                }
                n += 1;
            }
            new.insert((line, column, kind, n), row);
        }
        let has_target: BTreeSet<_> = (new.iter())
            .filter(|(_, row)| row.target.is_some())
            .map(|((line, column, ..), _)| (*line, *column))
            .collect();
        let found = |at: Position| has_target.contains(&(at.line, at.column));
        let has_new_imports = self.put_outside_imports(file, facts, found)?;
        if new == self.edge_rows(file)? {
            return Ok(has_new_imports);
        }
        self.clear(file, &["candidate", "edge"])?;
        let open = new.iter().filter(|(_, row)| row.open() > 0);
        let open: BTreeSet<_> = open.map(|((line, column, ..), _)| (line, column)).collect();
        self.count_open_sites(file, open.len())?;
        let mut edge = self.0.prepare_cached(
            "INSERT INTO edge(file, line, column, kind, n, name, alias, from_definition, outcome,
                 complete, open, class, target, whole)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )?;
        let mut candidate = self
            .0
            .prepare_cached("INSERT INTO candidate VALUES (?, ?, ?, ?, ?, ?)")?;
        for ((line, column, kind, n), row) in new {
            edge.execute(params![
                file,
                line,
                column,
                kind,
                n,
                row.name,
                row.alias,
                row.from,
                row.outcome,
                row.complete,
                row.open(),
                row.class,
                row.target,
                row.whole
            ])?;
            for other in row.candidates {
                candidate.execute(params![file, line, column, kind, n, other])?;
            }
        }
        Ok(true)
    }

    fn row(
        &self,
        path: &str,
        facts: &FileFacts,
        edge: &Edge,
    ) -> Result<((u32, u32, u8), EdgeRow), OpenError> {
        let from = match edge.from {
            None => None,
            Some(n) => {
                let missing = || OpenError::Rejected(format!("{path} has no definition {n}"));
                let from = facts.definitions.get(n).ok_or_else(missing)?;
                Some(self.definition_id(path, &from.qualified_name)?)
            }
        };
        let id = |t: &Target| self.definition_id(&t.path, &t.qualified_name);
        let ids = |all: &[Target]| all.iter().map(id).collect::<Result<BTreeSet<_>, _>>();
        let (outcome, complete, target, candidates) = match &edge.outcome {
            Outcome::Exact { to } => (EXACT, true, Some(id(to)?), BTreeSet::new()),
            Outcome::Dispatch {
                to,
                candidates,
                complete,
            } => (DISPATCH, *complete, Some(id(to)?), ids(candidates)?),
            Outcome::External => (EXTERNAL, true, None, BTreeSet::new()),
            Outcome::Unresolved {
                reason,
                candidates,
                complete,
            } => {
                let outcome = UNRESOLVED + number(&REASONS, *reason);
                (outcome, *complete, None, ids(candidates)?)
            }
        };
        let at = edge.name.at;
        let row = EdgeRow {
            name: edge.name.text.clone(),
            alias: edge.alias.as_ref().map(|alias| alias.text.clone()),
            from,
            outcome,
            complete,
            class: number(&CLASSES, edge.class),
            target,
            whole: edge.whole,
            only_offered: edge.only_offered,
            candidates,
        };
        Ok(((at.line, at.column, number(&KINDS, edge.kind)), row))
    }

    fn definition_id(&self, path: &str, qualified_name: &str) -> Result<i64, OpenError> {
        let id = self
            .0
            .prepare_cached(
                "SELECT d.id FROM definition d JOIN file f ON f.id = d.file
                 WHERE f.path = ? AND d.qualified_name = ?",
            )?
            .query_row([path, qualified_name], |r| r.get(0))
            .optional()?;
        id.ok_or_else(|| OpenError::Rejected(format!("there is no {path}#{qualified_name}")))
    }

    fn edge_rows(&self, file: i64) -> Result<BTreeMap<At, EdgeRow>, OpenError> {
        let mut find = self.0.prepare_cached(
            "SELECT line, column, kind, n, name, alias, from_definition, outcome, complete, class,
                 target, whole, open FROM edge WHERE file = ?",
        )?;
        let row = |r: &Row| {
            let row = EdgeRow {
                name: r.get(4)?,
                alias: r.get(5)?,
                from: r.get(6)?,
                outcome: r.get(7)?,
                complete: r.get(8)?,
                class: r.get(9)?,
                target: r.get(10)?,
                whole: r.get(11)?,
                only_offered: r.get::<_, u8>(12)? == OPEN_FOR_OFFERED,
                candidates: BTreeSet::new(),
            };
            Ok(((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?), row))
        };
        let mut rows = find
            .query_map([file], row)?
            .collect::<Result<BTreeMap<At, EdgeRow>, _>>()?;
        let mut others = self
            .0
            .prepare_cached("SELECT line, column, kind, n, target FROM candidate WHERE file = ?")?;
        let mut others = others.query([file])?;
        while let Some(r) = others.next()? {
            if let Some(row) = rows.get_mut(&(r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)) {
                row.candidates.insert(r.get(4)?);
            }
        }
        Ok(rows)
    }
}

/// Names a definition within one [`View`](super::View). It means nothing in another generation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DefinitionKey(i64);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredDefinition {
    pub key: DefinitionKey,
    pub path: String,
    pub qualified_name: String,
    pub kind: SymbolKind,
    pub name: Token,
    pub extent: Lines,
    /// The other places in the file that declare it, in source order.
    pub declarations: Vec<Declaration>,
}

/// A place that stands for a Python package without a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredFolderUse {
    pub path: String,
    pub at: Position,
    /// What the package is called in the file, if others can take it from there.
    pub name: Option<String>,
    /// Whether all that is in the package is handed on.
    pub is_passed_on: bool,
}

/// A use of a name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredSite {
    pub path: String,
    pub kind: EdgeKind,
    pub name: Token,
    /// The qualified name of what contains it, or `None` for the module.
    pub from: Option<String>,
    pub class: EvidenceClass,
    /// Why the target is not known, for an unresolved site.
    pub reason: Option<Reason>,
}

/// One call, in source order. A candidate is possible even when
/// the site has a syntactic link to the method it declares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredCall {
    pub site: StoredSite,
    /// The target is the declared one. This alone does not prove certainty:
    /// the site's evidence may be inferred.
    pub declared: bool,
    /// Unresolved or dispatched with an incomplete candidate list.
    pub open: bool,
}

/// An edge as it was put, without the names of its ends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredEdge {
    pub at: Position,
    pub kind: EdgeKind,
    pub class: EvidenceClass,
    /// The target that the source declares. `None` if it is outside the snapshot or not known.
    pub to: Option<DefinitionKey>,
    /// What may run instead, or what an unresolved site may mean.
    pub candidates: Vec<DefinitionKey>,
    /// Whether it keeps an answer from being complete.
    pub open: bool,
}

const DEFINITION: &str =
    "SELECT d.id, f.path, d.qualified_name, d.kind, d.name, d.line, d.column, d.first, d.last,
         d.declarations
     FROM definition d JOIN file f ON f.id = d.file";

fn read_definitions(
    find: &mut Statement,
    by: impl Params,
    budget: Option<&Budget>,
) -> Result<Vec<StoredDefinition>, OpenError> {
    let mut rows = find.query(by)?;
    let mut found = Vec::new();
    while let Some(r) = rows.next()? {
        if budget.is_some_and(|b| b.stop().is_some()) {
            return Err(OpenError::Stopped);
        }
        let kind: String = r.get(3)?;
        found.push(StoredDefinition {
            key: DefinitionKey(r.get(0)?),
            path: r.get(1)?,
            qualified_name: r.get(2)?,
            kind: serde_json::from_value(kind.into()).map_err(damaged)?,
            name: Token {
                text: r.get(4)?,
                at: Position {
                    line: r.get(5)?,
                    column: r.get(6)?,
                },
            },
            extent: Lines {
                first: r.get(7)?,
                last: r.get(8)?,
            },
            declarations: match r.get::<_, Option<String>>(9)? {
                Some(text) => serde_json::from_str(&text).map_err(damaged)?,
                None => Vec::new(),
            },
        });
    }
    Ok(found)
}

/// Every list is in the order of the graph semantics: path bytes, line, column (EXP-DET-001).
/// No token names a file's own module, so it is never in this one.
pub(super) fn definitions(db: &Connection, name: &str) -> Result<Vec<StoredDefinition>, OpenError> {
    let mut find = db.prepare_cached(&format!(
        "{DEFINITION} WHERE d.name = ? AND d.qualified_name != ''
         ORDER BY f.path, d.line, d.column, d.qualified_name"
    ))?;
    read_definitions(&mut find, [name], None)
}

pub(super) fn definition(
    db: &Connection,
    path: &str,
    qualified_name: &str,
) -> Result<Option<StoredDefinition>, OpenError> {
    let mut find = db.prepare_cached(&format!(
        "{DEFINITION} WHERE f.path = ? AND d.qualified_name = ?"
    ))?;
    Ok(read_definitions(&mut find, [path, qualified_name], None)?.pop())
}

pub(super) fn methods_in(
    db: &Connection,
    class: &StoredDefinition,
    budget: &Budget,
) -> Result<Vec<StoredDefinition>, OpenError> {
    let mut find = db.prepare_cached(&format!(
        "{DEFINITION} WHERE f.path = ? AND d.kind = ? AND d.first >= ? AND d.last <= ?
         ORDER BY d.first, d.last"
    ))?;
    read_definitions(
        &mut find,
        params![
            class.path,
            word(SymbolKind::Method),
            class.extent.first,
            class.extent.last
        ],
        Some(budget),
    )
}

pub(super) fn external_non_dispatch_decorator(
    db: &Connection,
    path: &str,
    at: Position,
) -> Result<bool, OpenError> {
    let mut find = db.prepare_cached(
        "SELECT count(*) = 1 AND coalesce(min(
             e.outcome = ? AND e.open = 0
             AND e.name NOT IN ('singledispatch', 'singledispatchmethod')
             AND NOT EXISTS (
                 SELECT 1 FROM edge i WHERE i.file = e.file AND i.kind = ?
                   AND i.name IN ('singledispatch', 'singledispatchmethod')
                   AND i.alias = e.name
             )), 0)
         FROM edge e WHERE e.file = (SELECT id FROM file WHERE path = ?)
           AND e.line = ? AND e.column = ? AND e.kind = ?",
    )?;
    Ok(find.query_row(
        params![
            EXTERNAL,
            number(&KINDS, EdgeKind::Imports),
            path,
            at.line,
            at.column,
            number(&KINDS, EdgeKind::Calls)
        ],
        |r| r.get(0),
    )?)
}

pub(super) fn external_dataclass(
    db: &Connection,
    class: &StoredDefinition,
) -> Result<bool, OpenError> {
    let mut find = db.prepare_cached(
        "SELECT EXISTS (
            SELECT 1 FROM definition d JOIN edge e ON e.file = d.file
            JOIN outside_import b ON b.file = d.file AND b.module = 'dataclasses'
                AND b.name = 'dataclass' AND b.line < e.line
            JOIN edge i ON i.file = d.file AND i.line = b.edge_line AND i.column = b.edge_column
            WHERE d.id = ? AND e.line = d.first AND e.name = 'dataclass'
              AND e.kind = ? AND e.outcome = ?
              AND i.kind = ? AND i.outcome = ? AND i.name = 'dataclass'
        )",
    )?;
    Ok(find.query_row(
        params![
            class.key.0,
            number(&KINDS, EdgeKind::Calls),
            EXTERNAL,
            number(&KINDS, EdgeKind::Imports),
            EXTERNAL
        ],
        |r| r.get(0),
    )?)
}

const SITE: &str = "f.path, e.kind, e.name, e.line, e.column,
     (SELECT qualified_name FROM definition WHERE id = e.from_definition), e.class, e.outcome";

fn sites(find: &mut Statement, values: impl Params) -> Result<Vec<StoredSite>, OpenError> {
    first_sites(find, values, u64::MAX)
}

/// Every row of the first `limit` places in the source. Two edges of one token are at one place.
fn first_sites(
    find: &mut Statement,
    values: impl Params,
    limit: u64,
) -> Result<Vec<StoredSite>, OpenError> {
    let mut rows = find.query(values)?;
    let mut found: Vec<StoredSite> = Vec::new();
    let mut places = 0;
    while let Some(r) = rows.next()? {
        let at = Position {
            line: r.get(3)?,
            column: r.get(4)?,
        };
        if found.last().is_none_or(|last| last.name.at != at) {
            places += 1;
        }
        if places > limit {
            break;
        }
        found.push(read_site(r, at)?);
    }
    Ok(found)
}

fn read_site(r: &Row, at: Position) -> Result<StoredSite, OpenError> {
    let outcome: u8 = r.get(7)?;
    let reason = outcome.checked_sub(UNRESOLVED);
    Ok(StoredSite {
        path: r.get(0)?,
        kind: listed(&KINDS, r.get(1)?)?,
        name: Token {
            text: r.get(2)?,
            at,
        },
        from: r.get(5)?,
        class: listed(&CLASSES, r.get(6)?)?,
        reason: reason.map(|n| listed(&REASONS, n)).transpose()?,
    })
}

/// The files that export this target again, and with `imports` also those that import it, as the
/// target or as a candidate. Each comes once for each name that it gives the target, and says
/// whether it does so by `export *`. The name is then none for a relative path, and otherwise the
/// path, which is no name that anybody takes. Far fewer rows than all the sites of a module that
/// much code uses.
pub(super) fn offered_by(
    db: &Connection,
    target: DefinitionKey,
    imports: bool,
) -> Result<Vec<(String, Option<String>, bool)>, OpenError> {
    let again = number(&KINDS, EdgeKind::ReExports);
    let taken = match imports {
        true => number(&KINDS, EdgeKind::Imports),
        false => again,
    };
    // An import that is local to a function is no name of the module.
    let mut find = db.prepare_cached(
        "SELECT f.path, COALESCE(e.alias, iif(e.name GLOB '.*', NULL, e.name)),
         EXISTS(SELECT 1 FROM star s WHERE s.file = e.file AND s.line = e.line AND s.column = e.column)
         FROM edge e JOIN file f ON f.id = e.file
         WHERE e.target = ?1 AND e.kind IN (?2, ?3)
         AND NOT EXISTS(SELECT 1 FROM import_place p WHERE p.file = e.file
                        AND p.line = e.line AND p.column = e.column AND NOT p.held)
         UNION
         SELECT f.path, COALESCE(e.alias, iif(e.name GLOB '.*', NULL, e.name)),
         EXISTS(SELECT 1 FROM star s WHERE s.file = e.file AND s.line = e.line AND s.column = e.column)
         FROM candidate c
         JOIN edge e USING (file, line, column, kind, n) JOIN file f ON f.id = e.file
         WHERE c.target = ?1 AND e.kind IN (?2, ?3)
         AND NOT EXISTS(SELECT 1 FROM import_place p WHERE p.file = e.file
                        AND p.line = e.line AND p.column = e.column AND NOT p.held)",
    )?;
    let paths = find.query_map(params![target.0, again, taken], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
    })?;
    Ok(paths.collect::<Result<_, _>>()?)
}

/// Where a TypeScript file writes `export * from`.
fn star_exports(facts: &FileFacts) -> Vec<Position> {
    let is_star = |i: &&Import| i.re_export && i.local_name.is_none() && i.member.is_none();
    match facts.language {
        Language::TypeScript => facts.imports.iter().filter(is_star).map(|i| i.at).collect(),
        _ => Vec::new(),
    }
}

/// What a file with an `export *` exports itself, which hides the same name there: each name, and
/// where the edge or the definition of its own stands. A `.d.ts` only describes another file.
fn own_exports<'f>(path: &str, facts: &'f FileFacts) -> Vec<(&'f str, Position)> {
    let is_star = |i: &Import| i.re_export && i.scope == 0 && i.local_name.is_none();
    if facts.language != Language::TypeScript
        || [".d.ts", ".d.mts", ".d.cts"]
            .iter()
            .any(|end| path.ends_with(end))
        || !facts.imports.iter().any(is_star)
    {
        return Vec::new();
    }
    let declared = facts.exports.iter().filter(|e| e.scope == 0);
    let declared = declared.map(|e| (e.exported.text.as_str(), e.local.at));
    let again = facts.imports.iter().filter(|i| i.re_export && i.scope == 0);
    let again = again.filter_map(|i| Some((i.local_name.as_ref()?.text.as_str(), i.at)));
    let erased = &facts.modules.erased;
    let all = declared.chain(again).filter(|(_, at)| !erased.contains(at));
    all.collect()
}

/// Whether the file certainly exports a value of its own by this name, so that no `export *` in it
/// brings another one.
///
/// If the name stands for a type, the compiler can drop the line, and the other one is there when
/// the code runs. So the definition has to be a value, and no edge to it or to a whole module may
/// come from an `export type` or `import type`, because the name can come by way of that.
pub(super) fn hides(db: &Connection, path: &str, name: &str) -> Result<bool, OpenError> {
    let values = [
        SymbolKind::Function,
        SymbolKind::Class,
        SymbolKind::Constant,
        SymbolKind::Variable,
    ]
    .map(|kind| format!("'{}'", word(kind)))
    .join(", ");
    let again = number(&KINDS, EdgeKind::ReExports);
    let mut find = db.prepare_cached(&format!(
        "SELECT EXISTS(
             SELECT 1 FROM own_export o JOIN file f ON f.id = o.file
             WHERE f.path = ?1 AND o.name = ?2 AND (
                 EXISTS(SELECT 1 FROM definition d
                        WHERE (d.file, d.line, d.column) = (o.file, o.line, o.column)
                        AND d.kind IN ({values}))
                 OR EXISTS(SELECT 1 FROM edge e JOIN definition d ON d.id = e.target
                           WHERE (e.file, e.line, e.column) = (o.file, o.line, o.column)
                           AND e.outcome = {EXACT} AND d.kind IN ({values})
                           AND NOT EXISTS(SELECT 1 FROM erased r
                                          WHERE (r.file, r.line, r.column) = (d.file, d.line, d.column))
                           AND NOT EXISTS(SELECT 1 FROM edge t
                                          JOIN erased r USING (file, line, column)
                                          WHERE t.target = d.id))))
         AND NOT EXISTS(
             SELECT 1 FROM erased r JOIN edge t USING (file, line, column)
             JOIN definition m ON m.id = t.target
             WHERE t.kind = {again} AND m.qualified_name = '')"
    ))?;
    Ok(find.query_row([path, name], |r| r.get(0))?)
}

/// The places that import this definition, or may, under a name that can be had without being
/// written.
pub(super) fn held_by_an_import(
    db: &Connection,
    target: DefinitionKey,
) -> Result<Vec<(String, Position)>, OpenError> {
    let mut find = db.prepare_cached(
        "SELECT f.path, e.line, e.column FROM edge e JOIN file f ON f.id = e.file
         JOIN import_place p ON p.file = e.file AND p.line = e.line AND p.column = e.column
         WHERE e.target = ?1 AND p.held
         UNION
         SELECT f.path, e.line, e.column FROM candidate c
         JOIN edge e USING (file, line, column, kind, n) JOIN file f ON f.id = e.file
         JOIN import_place p ON p.file = e.file AND p.line = e.line AND p.column = e.column
         WHERE c.target = ?1 AND p.held",
    )?;
    let places = find.query_map([target.0], |r| {
        let (line, column) = (r.get(1)?, r.get(2)?);
        Ok((r.get(0)?, Position { line, column }))
    })?;
    Ok(places.collect::<Result<_, _>>()?)
}

pub(super) fn builtin_method_wrappers(
    db: &Connection,
    path: &str,
) -> Result<BTreeSet<u32>, OpenError> {
    let mut query = db.prepare_cached(
        "SELECT b.line FROM builtin_method_wrapper b JOIN file f ON f.id = b.file WHERE f.path = ?",
    )?;
    let lines = query.query_map([path], |row| row.get(0))?;
    Ok(lines.collect::<Result<_, _>>()?)
}

/// The places that stand for this package without a file. An import that no other file can take the
/// name from is none, as in [`offered_by`].
pub(super) fn folder_uses(
    db: &Connection,
    folder: &str,
) -> Result<Vec<StoredFolderUse>, OpenError> {
    let mut find = db.prepare_cached(
        "SELECT f.path, u.line, u.column, iif(p.held IS 0, NULL, u.name),
                u.whole OR COALESCE(p.held, 0)
         FROM folder_use u JOIN file f ON f.id = u.file
         LEFT JOIN import_place p ON p.file = u.file AND p.line = u.line AND p.column = u.column
         WHERE u.folder = ? ORDER BY f.path, u.n",
    )?;
    let uses = find.query_map([folder], |r| {
        Ok(StoredFolderUse {
            path: r.get(0)?,
            at: Position {
                line: r.get(1)?,
                column: r.get(2)?,
            },
            name: r.get(3)?,
            is_passed_on: r.get(4)?,
        })
    })?;
    Ok(uses.collect::<Result<_, _>>()?)
}

/// Whether what the file declares at its top is a member of the global object.
pub(super) fn is_script(db: &Connection, path: &str) -> Result<bool, OpenError> {
    let mut find = db.prepare_cached(
        "SELECT EXISTS(SELECT 1 FROM script s JOIN file f ON f.id = s.file WHERE f.path = ?)",
    )?;
    Ok(find.query_row([path], |r| r.get(0))?)
}

/// The places that take from the global object by a computed name, or take the object itself.
pub(super) fn globals_reads(db: &Connection) -> Result<Vec<(String, Position)>, OpenError> {
    let mut find = db.prepare_cached(
        "SELECT f.path, g.line, g.column FROM globals_read g JOIN file f ON f.id = g.file",
    )?;
    let places = find.query_map([], |r| {
        let (line, column) = (r.get(1)?, r.get(2)?);
        Ok((r.get(0)?, Position { line, column }))
    })?;
    Ok(places.collect::<Result<_, _>>()?)
}

/// The sites where a module is passed on, with this one as the target or as a candidate. A
/// dispatch can come twice, and the order is not fixed.
pub(super) fn passed_on(
    db: &Connection,
    module: DefinitionKey,
) -> Result<Vec<StoredSite>, OpenError> {
    let mut find = db.prepare_cached(&format!(
        "SELECT {SITE} FROM edge e JOIN file f ON f.id = e.file
         WHERE e.target = ?1 AND e.whole
         UNION ALL
         SELECT {SITE} FROM candidate c
         JOIN edge e USING (file, line, column, kind, n) JOIN file f ON f.id = e.file
         WHERE c.target = ?1 AND e.whole"
    ))?;
    sites(&mut find, params![module.0])
}

fn outside_import(path: String, r: &Row, first: usize) -> rusqlite::Result<OutsideImport> {
    Ok(OutsideImport {
        path,
        at: Position {
            line: r.get(first)?,
            column: r.get(first + 1)?,
        },
        module: r.get(first + 2)?,
        name: r.get(first + 3)?,
        is_passed_on: r.get(first + 4)?,
        is_offered: r.get(first + 5)?,
        edge_at: Position {
            line: r.get(first + 6)?,
            column: r.get(first + 7)?,
        },
        folder: r.get(first + 8)?,
    })
}

/// The imports and loads that the resolver found no file for, in the order of the paths.
pub(super) fn outside_imports(db: &Connection) -> Result<Vec<OutsideImport>, OpenError> {
    let mut find = db.prepare_cached(
        "SELECT f.path, i.line, i.column, i.module, i.name, i.passed_on, i.offered,
                i.edge_line, i.edge_column, u.folder
         FROM outside_import i JOIN file f ON f.id = i.file
         LEFT JOIN folder_use u
         ON u.file = i.file AND u.line = i.edge_line AND u.column = i.edge_column
         ORDER BY f.path, i.n",
    )?;
    let imports = find.query_map([], |r| outside_import(r.get(0)?, r, 1))?;
    Ok(imports.collect::<Result<_, _>>()?)
}

/// The Python files that use this name for all that it stands for, or give it another name.
pub(super) fn whole_name(db: &Connection, name: &str) -> Result<Vec<String>, OpenError> {
    let mut find = db.prepare_cached(
        "SELECT f.path FROM whole_name w JOIN file f ON f.id = w.file WHERE w.name = ?
         ORDER BY f.path",
    )?;
    let name: String = name.nfkc().collect();
    let paths = find.query_map([name], |r| r.get(0))?;
    Ok(paths.collect::<Result<_, _>>()?)
}

/// An edge without a target does not say that its place keeps the value, so the names of the file do.
pub(super) fn kept_by_name(db: &Connection, name: &str) -> Result<Vec<String>, OpenError> {
    let mut find = db.prepare_cached(
        "SELECT DISTINCT f.path FROM edge e INDEXED BY edge_open
         JOIN whole_name w ON w.file = e.file AND w.name = ?2
         JOIN file f ON f.id = e.file
         WHERE e.open > 0 AND e.open = 1 AND e.name = ?1 ORDER BY f.path",
    )?;
    let composed: String = name.nfkc().collect();
    let paths = find.query_map([name, &composed], |r| r.get(0))?;
    Ok(paths.collect::<Result<_, _>>()?)
}

/// The places that load a module by a computed path, in the order of the paths.
pub(super) fn computed_loads(db: &Connection) -> Result<Vec<(String, Position)>, OpenError> {
    let mut find = db.prepare_cached(
        "SELECT f.path, c.line, c.column FROM computed_load c JOIN file f ON f.id = c.file
         ORDER BY f.path, c.line, c.column",
    )?;
    let row = |r: &Row| {
        let at = Position {
            line: r.get(1)?,
            column: r.get(2)?,
        };
        Ok((r.get(0)?, at))
    };
    let loads = find.query_map([], row)?;
    Ok(loads.collect::<Result<_, _>>()?)
}

/// A place that uses a member by a computed name, as in `obj[key]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComputedUse {
    pub path: String,
    pub at: Position,
    /// Whether the value can get anywhere else from there.
    pub is_kept: bool,
    /// Whether the key gives a number.
    pub is_number: bool,
    /// The file of the constant that is the key, if its value is written out there. Whoever may
    /// read that file sees the name, and nothing is computed.
    pub constant: Option<String>,
    /// Whether it is an item of a collection and no member.
    pub is_item: bool,
}

/// The places that use a member by a computed name, in the order of the paths.
pub(super) fn computed_members(db: &Connection) -> Result<Vec<ComputedUse>, OpenError> {
    let mut find = db.prepare_cached(
        "SELECT f.path, c.line, c.column, c.kept, c.number, c.item,
             (SELECT g.path FROM edge e JOIN definition d ON d.id = e.target
              JOIN written_constant w ON (w.file, w.line, w.column) = (d.file, d.line, d.column)
              JOIN file g ON g.id = d.file
              WHERE (e.file, e.line, e.column) = (c.file, c.key_line, c.key_column) AND e.open = 0)
         FROM computed_member c JOIN file f ON f.id = c.file
         ORDER BY f.path, c.line, c.column",
    )?;
    let row = |r: &Row| {
        Ok(ComputedUse {
            path: r.get(0)?,
            at: Position {
                line: r.get(1)?,
                column: r.get(2)?,
            },
            is_kept: r.get(3)?,
            is_number: r.get(4)?,
            is_item: r.get(5)?,
            constant: r.get(6)?,
        })
    };
    let places = find.query_map([], row)?;
    Ok(places.collect::<Result<_, _>>()?)
}

/// The sites whose target is this definition. A site that has it only as a candidate names
/// something else, and an override is not a use.
pub(super) fn references(
    db: &Connection,
    target: DefinitionKey,
) -> Result<Vec<StoredSite>, OpenError> {
    let overrides = number(&KINDS, EdgeKind::Overrides);
    let mut find = db.prepare_cached(&format!(
        "SELECT {SITE} FROM edge e JOIN file f ON f.id = e.file
         WHERE e.target = ? AND e.kind != ? ORDER BY f.path, e.line, e.column, e.kind, e.n"
    ))?;
    sites(&mut find, params![target.0, overrides])
}

pub(super) fn incoming_calls(
    db: &Connection,
    target: DefinitionKey,
    in_file: impl Fn(&str) -> bool,
) -> Result<Vec<StoredCall>, OpenError> {
    // Keep both reverse indexes usable. A dispatch can list its declared
    // method among its candidates too. An unresolved edge has a NULL target.
    let mut find = db.prepare_cached(&format!(
        "SELECT {SITE}, 1 AS declared, e.open, e.n
         FROM edge e JOIN file f ON f.id = e.file
         WHERE e.target = ?1 AND e.kind = ?2
         UNION ALL
         SELECT {SITE}, 0 AS declared, e.open, e.n
         FROM candidate c JOIN edge e USING (file, line, column, kind, n)
         JOIN file f ON f.id = e.file
         WHERE c.target = ?1 AND c.kind = ?2 AND e.target IS NOT ?1
         ORDER BY f.path, e.line, e.column, e.n"
    ))?;
    let mut rows = find.query(params![target.0, number(&KINDS, EdgeKind::Calls)])?;
    let mut calls = Vec::new();
    while let Some(r) = rows.next()? {
        if !in_file(r.get_ref(0)?.as_str().map_err(damaged)?) {
            continue;
        }
        calls.push(read_call(r)?);
    }
    Ok(calls)
}

fn read_call(r: &Row) -> Result<StoredCall, OpenError> {
    let at = Position {
        line: r.get(3)?,
        column: r.get(4)?,
    };
    Ok(StoredCall {
        site: read_site(r, at)?,
        declared: r.get(8)?,
        open: r.get::<_, u8>(9)? != CLOSED,
    })
}

pub(super) fn outgoing_calls(
    db: &Connection,
    source: &StoredDefinition,
    include_external: bool,
) -> Result<Vec<(StoredCall, Option<Target>)>, OpenError> {
    // File-level calls have a NULL owner. Named modules, like functions,
    // have a definition key. Never infer ownership from overlapping spans.
    let owner = if source.qualified_name.is_empty() {
        "file = (SELECT file FROM definition WHERE id = ?1) AND from_definition IS NULL"
    } else {
        "from_definition = ?1"
    };
    // Keep the unresolved row even if all candidates fall outside the
    // request. Order by symbol identity, independent of insertion order.
    let mut find = db.prepare_cached(&format!(
        "WITH calls AS (SELECT * FROM edge WHERE {owner} AND kind = ?2 AND (outcome != ?3 OR ?4))
         SELECT {SITE}, e.declared, e.open, dest.path, d.qualified_name
         FROM (
             SELECT calls.*, target AS callee, target IS NOT NULL AS declared FROM calls
             UNION ALL
             SELECT a.*, c.target, 0 FROM calls a JOIN candidate c USING(file,line,column,kind,n)
             WHERE a.target IS NOT c.target
         ) e JOIN file f ON f.id = e.file
         LEFT JOIN definition d ON d.id = e.callee LEFT JOIN file dest ON dest.id = d.file
         ORDER BY e.line, e.column, e.n, e.declared DESC, dest.path, d.qualified_name"
    ))?;
    let mut rows = find.query(params![
        source.key.0,
        number(&KINDS, EdgeKind::Calls),
        EXTERNAL,
        include_external
    ])?;
    let mut calls = Vec::new();
    while let Some(r) = rows.next()? {
        let target = match r.get(10)? {
            Some(path) => Some(Target {
                path,
                qualified_name: r.get(11)?,
            }),
            None => None,
        };
        calls.push((read_call(r)?, target));
    }
    Ok(calls)
}

pub(super) fn file_facts(db: &Connection, path: &str) -> Result<FileFacts, OpenError> {
    let mut find =
        db.prepare_cached("SELECT facts FROM file WHERE path = ? AND facts IS NOT NULL")?;
    let mut rows = find.query([path])?;
    let row = rows.next()?;
    let row = row.ok_or_else(|| OpenError::Damaged(format!("no facts of {path}")))?;
    unpack(row.get_ref(0)?.as_blob().map_err(damaged)?)
}

pub(super) fn type_only_sites(
    db: &Connection,
    path: &str,
) -> Result<BTreeSet<Position>, OpenError> {
    let mut find =
        db.prepare_cached("SELECT facts FROM file WHERE path = ? AND facts IS NOT NULL")?;
    let mut rows = find.query([path])?;
    let Some(r) = rows.next()? else {
        return Ok(BTreeSet::new());
    };
    let facts = unpack(r.get_ref(0)?.as_blob().map_err(damaged)?)?;
    Ok(facts.type_only_sites())
}

/// Every edge of one file, in source order.
pub(super) fn edges(db: &Connection, path: &str) -> Result<Vec<StoredEdge>, OpenError> {
    let mut find = db.prepare_cached(
        "SELECT e.line, e.column, e.kind, e.class, e.target, e.open, c.target
         FROM edge e JOIN file f ON f.id = e.file
         LEFT JOIN candidate c ON (c.file, c.line, c.column, c.kind, c.n)
             = (e.file, e.line, e.column, e.kind, e.n)
         WHERE f.path = ? ORDER BY e.line, e.column, e.kind, e.n, c.target",
    )?;
    let mut rows = find.query([path])?;
    let mut found: Vec<StoredEdge> = Vec::new();
    let mut last = None;
    while let Some(r) = rows.next()? {
        let candidate = r.get::<_, Option<i64>>(6)?.map(DefinitionKey);
        let at = Position {
            line: r.get(0)?,
            column: r.get(1)?,
        };
        let kind: u8 = r.get(2)?;
        let to = r.get::<_, Option<i64>>(4)?.map(DefinitionKey);
        // No two edges have the same place, kind and target, so other rows are its candidates.
        let this = Some((at, kind, to));
        if last != this {
            last = this;
            found.push(StoredEdge {
                at,
                kind: listed(&KINDS, kind)?,
                class: listed(&CLASSES, r.get(3)?)?,
                to,
                candidates: Vec::new(),
                open: r.get::<_, u8>(5)? != CLOSED,
            });
        }
        if let Some(edge) = found.last_mut() {
            edge.candidates.extend(candidate);
        }
    }
    Ok(found)
}

/// What a method fulfils or replaces in its nearest supertypes that have it.
pub(super) fn overridden(
    db: &Connection,
    by: DefinitionKey,
) -> Result<Vec<DefinitionKey>, OpenError> {
    let mut find = db.prepare_cached(
        "SELECT DISTINCT target FROM edge
         WHERE from_definition = ? AND kind = ? AND target IS NOT NULL ORDER BY target",
    )?;
    let overrides = number(&KINDS, EdgeKind::Overrides);
    let found = find.query_map(params![by.0, overrides], |r| Ok(DefinitionKey(r.get(0)?)))?;
    Ok(found.collect::<Result<_, _>>()?)
}

pub(super) fn open_sites(
    db: &Connection,
    which: Open,
    limit: u32,
    in_file: impl Fn(&str) -> bool,
) -> Result<First<StoredSite>, OpenError> {
    // SQLite would look through all edges of a file for the few that can reach any subject.
    let key;
    let (index, condition, name) = match which {
        Open::Named(name) => (
            "INDEXED BY edge_open",
            "e.open > 0 AND e.open = 1 AND e.name = ?1",
            name,
        ),
        Open::ForAnySubject => ("INDEXED BY edge_any_subject", "e.open = 2 AND ?1 = ''", ""),
        Open::Among(None) => ("INDEXED BY edge_for_these", "e.open = 3 AND ?1 = ''", ""),
        Open::Among(Some(definition)) => {
            key = definition.0.to_string();
            (
                "INDEXED BY edge_for_these",
                "e.open = 3 AND EXISTS(SELECT 1 FROM candidate c
                     WHERE (c.file, c.line, c.column, c.kind, c.n)
                         = (e.file, e.line, e.column, e.kind, e.n)
                     AND c.target = CAST(?1 AS INTEGER))",
                key.as_str(),
            )
        }
        Open::All => ("", "e.open > 0 AND ?1 = ''", ""),
    };
    let count = match which {
        Open::All => "SELECT id, path, open_sites FROM file WHERE open_sites > 0 AND ?1 = ''
                      ORDER BY path"
            .into(),
        _ => format!(
            "SELECT f.id, f.path, c.sites FROM
                 (SELECT file, count(*) AS sites FROM
                     (SELECT DISTINCT e.file, e.line, e.column FROM edge e {index}
                      WHERE {condition})
                  GROUP BY file) c
             JOIN file f ON f.id = c.file ORDER BY f.path"
        ),
    };
    let mut find = db.prepare_cached(&format!(
        "SELECT {SITE} FROM edge e {index} JOIN file f ON f.id = e.file
         WHERE {condition} AND e.file = ?2 ORDER BY e.line, e.column, e.kind, e.n"
    ))?;
    let mut count = db.prepare_cached(&count)?;
    let mut files = count.query([name])?;
    let (mut total, mut found) = (0, Vec::new());
    while let Some(r) = files.next()? {
        let path = r.get_ref(1)?.as_str().map_err(damaged)?;
        if !in_file(path) {
            continue;
        }
        let left = u64::from(limit).saturating_sub(total);
        total += r.get::<_, i64>(2)? as u64;
        if left > 0 {
            let id: i64 = r.get(0)?;
            found.extend(first_sites(&mut find, params![name, id], left)?);
        }
    }
    let rows = found;
    Ok(First { total, rows })
}

/// The name of a definition and every alias that an import or re-export in one of the files gives
/// it, sorted. The file's own module has only aliases.
pub(super) fn names(
    db: &Connection,
    of: DefinitionKey,
    in_file: impl Fn(&str) -> bool,
) -> Result<Vec<String>, OpenError> {
    let mut find = db.prepare_cached(
        "SELECT name, NULL FROM definition WHERE id = ?1 AND qualified_name != ''
         UNION SELECT e.alias, f.path FROM edge e JOIN file f ON f.id = e.file
         WHERE e.target = ?1 AND e.alias IS NOT NULL ORDER BY 1",
    )?;
    let mut rows = find.query([of.0])?;
    let mut names = Vec::new();
    while let Some(r) = rows.next()? {
        let path: Option<String> = r.get(1)?;
        if path.is_none_or(|path| in_file(&path)) {
            names.push(r.get(0)?);
        }
    }
    names.dedup();
    Ok(names)
}

/// The files that keep an answer from being complete.
pub(super) fn problem_files(
    db: &Connection,
    limit: u32,
    in_file: impl Fn(&str) -> bool,
) -> Result<First<(String, Problem)>, OpenError> {
    let mut find = db.prepare_cached(
        "SELECT path, state, parse_errors, depth_cutoffs, possible_macro_calls FROM file
         WHERE problem = 1 ORDER BY path",
    )?;
    let mut rows = find.query([])?;
    let (mut total, mut found) = (0, Vec::new());
    while let Some(r) = rows.next()? {
        if !in_file(r.get_ref(0)?.as_str().map_err(damaged)?) {
            continue;
        }
        total += 1;
        if total > u64::from(limit) {
            continue;
        }
        let problem = match r.get::<_, u8>(1)? {
            CODE => Problem::Gaps(Gaps {
                parse_errors: r.get(2)?,
                depth_cutoffs: r.get(3)?,
                possible_macro_calls: r.get(4)?,
            }),
            UNDECODED => Problem::UndecodedData,
            UNSUPPORTED => Problem::Unsupported,
            UNREAD => Problem::Unread,
            other => return Err(damaged(format!("unknown file state {other}"))),
        };
        found.push((r.get(0)?, problem));
    }
    Ok(First { total, rows: found })
}

pub(super) fn data_files(db: &Connection, name: &str) -> Result<Vec<String>, OpenError> {
    let mut find = db.prepare_cached(
        "SELECT f.path FROM data_name n JOIN file f ON f.id = n.file
         WHERE n.name = ? ORDER BY f.path",
    )?;
    let paths = find.query_map([name], |r| r.get(0))?;
    Ok(paths.collect::<Result<_, _>>()?)
}

/// Coverage counts for a finished generation.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct FileCounts {
    pub indexed: u64,
    pub skipped: u64,
    pub with_parse_errors: u64,
}

pub(super) fn file_counts(db: &Connection) -> Result<FileCounts, OpenError> {
    let sql = "SELECT count(*) FILTER (WHERE state IN (?1, ?2)),
                      count(*) FILTER (WHERE state NOT IN (?1, ?2)),
                      count(*) FILTER (WHERE parse_errors > 0)
               FROM file";
    let (indexed, skipped, with_parse_errors): (i64, i64, i64) =
        db.query_row(sql, [CODE, DATA], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?;
    let count = |value| u64::try_from(value).map_err(damaged);
    Ok(FileCounts {
        indexed: count(indexed)?,
        skipped: count(skipped)?,
        with_parse_errors: count(with_parse_errors)?,
    })
}

pub(super) fn files(db: &Connection) -> Result<Vec<StoredFile>, OpenError> {
    let mut find =
        db.prepare_cached("SELECT path, entry, content, check_record FROM file ORDER BY path")?;
    let mut rows = find.query([])?;
    let mut found = Vec::new();
    while let Some(r) = rows.next()? {
        let content: Option<String> = r.get(2)?;
        let digest = |text: Option<String>| Sha256::try_from(text.unwrap_or_default());
        let entry = match r.get::<_, u8>(1)? {
            FILE => Entry::File {
                sha256: digest(content).map_err(damaged)?,
            },
            LINK => Entry::Link {
                sha256: digest(content).map_err(damaged)?,
            },
            SUBMODULE => Entry::Submodule { commit: content },
            NOT_READ => Entry::Unread,
            other => return Err(damaged(format!("unknown entry {other}"))),
        };
        found.push(StoredFile {
            path: r.get(0)?,
            entry,
            check_record: r.get(3)?,
        });
    }
    Ok(found)
}

/// The facts of every file that has some, in path order.
pub(super) fn facts(db: &Connection) -> Result<Vec<(String, FileFacts)>, OpenError> {
    let mut find =
        db.prepare_cached("SELECT path, facts FROM file WHERE facts IS NOT NULL ORDER BY path")?;
    let mut rows = find.query([])?;
    let mut found = Vec::new();
    while let Some(r) = rows.next()? {
        let bytes = r.get_ref(1)?.as_blob().map_err(damaged)?;
        found.push((r.get(0)?, unpack(bytes)?));
    }
    Ok(found)
}
