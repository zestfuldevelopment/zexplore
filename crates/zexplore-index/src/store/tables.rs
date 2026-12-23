//! The rows of one generation. Any change to a table, a number below or the text of `facts` needs
//! a new [`FORMAT`](super::FORMAT).
use super::OpenError;
use crate::snapshot::Sha256;
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use std::collections::{BTreeMap, BTreeSet};
use zexplore_syntax::edges::{Edge, EdgeKind, Outcome, Reason, Target};
use zexplore_syntax::evidence::EvidenceClass;
use zexplore_syntax::facts::{Definition, FileFacts, Lines, Position, SymbolKind, Token};

/// References between rows are checked at the commit, so files can be written in any order and an
/// update that leaves an edge without its target publishes nothing.
pub(super) const TABLES: &str = "
CREATE TABLE IF NOT EXISTS generation(
    only_row INTEGER PRIMARY KEY CHECK (only_row = 1),
    number INTEGER NOT NULL,
    snapshot TEXT NOT NULL,
    check_context TEXT
);
CREATE TABLE IF NOT EXISTS file(
    id INTEGER PRIMARY KEY,
    path TEXT NOT NULL UNIQUE,
    sha256 TEXT,
    check_record TEXT NOT NULL,
    facts BLOB
);
CREATE TABLE IF NOT EXISTS definition(
    id INTEGER PRIMARY KEY,
    file INTEGER NOT NULL REFERENCES file DEFERRABLE INITIALLY DEFERRED,
    qualified_name TEXT NOT NULL,
    name TEXT NOT NULL,
    kind TEXT NOT NULL,
    line INTEGER NOT NULL,
    column INTEGER NOT NULL,
    first INTEGER NOT NULL,
    last INTEGER NOT NULL,
    UNIQUE (file, qualified_name)
);
CREATE INDEX IF NOT EXISTS definition_name ON definition(name);
CREATE TABLE IF NOT EXISTS edge(
    file INTEGER NOT NULL REFERENCES file DEFERRABLE INITIALLY DEFERRED,
    line INTEGER NOT NULL,
    column INTEGER NOT NULL,
    kind INTEGER NOT NULL,
    name TEXT NOT NULL,
    from_definition INTEGER REFERENCES definition DEFERRABLE INITIALLY DEFERRED,
    outcome INTEGER NOT NULL,
    complete INTEGER NOT NULL,
    class INTEGER NOT NULL,
    target INTEGER REFERENCES definition DEFERRABLE INITIALLY DEFERRED,
    PRIMARY KEY (file, line, column, kind)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS edge_target ON edge(target) WHERE target IS NOT NULL;
CREATE INDEX IF NOT EXISTS edge_from ON edge(from_definition) WHERE from_definition IS NOT NULL;
CREATE INDEX IF NOT EXISTS edge_open ON edge(name) WHERE complete = 0;
CREATE TABLE IF NOT EXISTS candidate(
    file INTEGER NOT NULL,
    line INTEGER NOT NULL,
    column INTEGER NOT NULL,
    kind INTEGER NOT NULL,
    target INTEGER NOT NULL REFERENCES definition DEFERRABLE INITIALLY DEFERRED,
    PRIMARY KEY (file, line, column, kind, target),
    FOREIGN KEY (file, line, column, kind) REFERENCES edge DEFERRABLE INITIALLY DEFERRED
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS candidate_target ON candidate(target);
CREATE TABLE IF NOT EXISTS data_name(
    name TEXT NOT NULL,
    file INTEGER NOT NULL REFERENCES file DEFERRABLE INITIALLY DEFERRED,
    PRIMARY KEY (name, file)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS data_name_file ON data_name(file);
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

fn pack(facts: &FileFacts) -> Vec<u8> {
    let json = serde_json::to_vec(facts).expect("facts are plain data");
    lz4_flex::compress_prepend_size(&json)
}
fn unpack(bytes: &[u8]) -> Result<FileFacts, OpenError> {
    let json = lz4_flex::decompress_size_prepended(bytes).map_err(damaged)?;
    serde_json::from_slice(&json).map_err(damaged)
}

/// One path of the snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredFile {
    pub path: String,
    /// Of the bytes that were indexed. `None` for what is not a file or could not be read.
    pub sha256: Option<Sha256>,
    /// What the change check wants back, not interpreted here.
    pub check_record: String,
}

/// Changes to the rows, published together or not at all.
pub struct Update<'a>(pub(super) &'a Transaction<'a>);

type EdgeRow = (
    (u32, u32, u8),
    (
        String,
        Option<i64>,
        u8,
        bool,
        u8,
        Option<i64>,
        BTreeSet<i64>,
    ),
);

impl Update<'_> {
    fn file_id(&self, path: &str) -> Result<i64, OpenError> {
        let mut find = self
            .0
            .prepare_cached("SELECT id FROM file WHERE path = ?")?;
        let id = find.query_row([path], |r| r.get(0)).optional()?;
        id.ok_or_else(|| OpenError::Rejected(format!("{path} is not in this snapshot")))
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
    /// `put_edges` replaces them, and go at once if there are no facts.
    pub fn put_file(&self, file: &StoredFile, facts: Option<&FileFacts>) -> Result<(), OpenError> {
        self.0
            .prepare_cached(
                "INSERT INTO file(path, sha256, check_record, facts) VALUES (?, ?, ?, ?)
                 ON CONFLICT(path) DO UPDATE SET sha256 = excluded.sha256,
                     check_record = excluded.check_record, facts = excluded.facts",
            )?
            .execute(params![
                file.path,
                file.sha256.as_ref().map(Sha256::as_str),
                file.check_record,
                facts.map(pack)
            ])?;
        let id = self.file_id(&file.path)?;
        if facts.is_none() {
            self.clear(id, &["candidate", "edge"])?;
        }
        let none = Vec::new();
        self.put_definitions(id, facts.map_or(&none, |facts| &facts.definitions))
    }

    fn put_definitions(&self, file: i64, new: &[Definition]) -> Result<(), OpenError> {
        let mut old: BTreeMap<String, i64> = self
            .0
            .prepare_cached("SELECT qualified_name, id FROM definition WHERE file = ?")?
            .query_map([file], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        let mut seen = BTreeSet::new();
        for d in new {
            if !seen.insert(&d.qualified_name) {
                let what = format!("two definitions are called {}", d.qualified_name);
                return Err(OpenError::Rejected(what));
            }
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
            ];
            self.0
                .prepare_cached(
                    "INSERT INTO definition VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
                     ON CONFLICT(id) DO UPDATE SET name = excluded.name, kind = excluded.kind,
                         line = excluded.line, column = excluded.column,
                         first = excluded.first, last = excluded.last",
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

    /// Removes a path with everything that was found in it.
    pub fn remove_file(&self, path: &str) -> Result<(), OpenError> {
        let id = self.file_id(path)?;
        self.clear(id, &["candidate", "edge", "data_name", "definition"])?;
        self.0
            .prepare_cached("DELETE FROM file WHERE id = ?")?
            .execute([id])?;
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
        let mut new = BTreeMap::new();
        for edge in edges {
            let (at, row) = self.row(path, facts, edge)?;
            if new.insert(at, row).is_some() {
                let what = format!("two edges of one kind at {path}:{}:{}", at.0, at.1);
                return Err(OpenError::Rejected(what));
            }
        }
        if new == self.edge_rows(file)? {
            return Ok(false);
        }
        self.clear(file, &["candidate", "edge"])?;
        let mut edge = self
            .0
            .prepare_cached("INSERT INTO edge VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)")?;
        let mut candidate = self
            .0
            .prepare_cached("INSERT INTO candidate VALUES (?, ?, ?, ?, ?)")?;
        for ((line, column, kind), (name, from, outcome, complete, class, to, others)) in new {
            edge.execute(params![
                file, line, column, kind, name, from, outcome, complete, class, to
            ])?;
            for other in others {
                candidate.execute(params![file, line, column, kind, other])?;
            }
        }
        Ok(true)
    }

    fn row(&self, path: &str, facts: &FileFacts, edge: &Edge) -> Result<EdgeRow, OpenError> {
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
        let (outcome, complete, to, others) = match &edge.outcome {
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
        let class = number(&CLASSES, edge.class);
        Ok((
            (at.line, at.column, number(&KINDS, edge.kind)),
            (
                edge.name.text.clone(),
                from,
                outcome,
                complete,
                class,
                to,
                others,
            ),
        ))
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

    fn edge_rows(&self, file: i64) -> Result<BTreeMap<(u32, u32, u8), EdgeRowRest>, OpenError> {
        let mut rows: BTreeMap<_, _> = self
            .0
            .prepare_cached(
                "SELECT line, column, kind, name, from_definition, outcome, complete, class, target
                 FROM edge WHERE file = ?",
            )?
            .query_map([file], |r| {
                Ok((
                    (r.get(0)?, r.get(1)?, r.get(2)?),
                    (
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                        r.get(7)?,
                        r.get(8)?,
                        BTreeSet::new(),
                    ),
                ))
            })?
            .collect::<Result<BTreeMap<_, EdgeRowRest>, _>>()?;
        let mut others = self
            .0
            .prepare_cached("SELECT line, column, kind, target FROM candidate WHERE file = ?")?;
        let mut others = others.query([file])?;
        while let Some(r) = others.next()? {
            if let Some(row) = rows.get_mut(&(r.get(0)?, r.get(1)?, r.get(2)?)) {
                row.6.insert(r.get(3)?);
            }
        }
        Ok(rows)
    }

    /// Replaces the names that a file without code contains.
    pub fn put_data_names(&self, path: &str, names: &BTreeSet<String>) -> Result<(), OpenError> {
        let file = self.file_id(path)?;
        self.clear(file, &["data_name"])?;
        let mut add = self
            .0
            .prepare_cached("INSERT INTO data_name VALUES (?, ?)")?;
        for name in names {
            add.execute(params![name, file])?;
        }
        Ok(())
    }
}

type EdgeRowRest = (
    String,
    Option<i64>,
    u8,
    bool,
    u8,
    Option<i64>,
    BTreeSet<i64>,
);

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
}

/// Every list is in the order of the graph semantics: path bytes, line, column (EXP-DET-001).
pub(super) fn definitions(db: &Connection, name: &str) -> Result<Vec<StoredDefinition>, OpenError> {
    let mut find = db.prepare_cached(
        "SELECT d.id, f.path, d.qualified_name, d.kind, d.line, d.column, d.first, d.last
         FROM definition d JOIN file f ON f.id = d.file
         WHERE d.name = ? ORDER BY f.path, d.line, d.column",
    )?;
    let mut rows = find.query([name])?;
    let mut found = Vec::new();
    while let Some(r) = rows.next()? {
        let kind: String = r.get(3)?;
        found.push(StoredDefinition {
            key: DefinitionKey(r.get(0)?),
            path: r.get(1)?,
            qualified_name: r.get(2)?,
            kind: serde_json::from_value(kind.into()).map_err(damaged)?,
            name: Token {
                text: name.into(),
                at: Position {
                    line: r.get(4)?,
                    column: r.get(5)?,
                },
            },
            extent: Lines {
                first: r.get(6)?,
                last: r.get(7)?,
            },
        });
    }
    Ok(found)
}

const SITE: &str = "SELECT f.path, e.kind, e.name, e.line, e.column, d.qualified_name, e.class
     FROM edge e JOIN file f ON f.id = e.file LEFT JOIN definition d ON d.id = e.from_definition";

fn site(r: &Row) -> Result<StoredSite, OpenError> {
    Ok(StoredSite {
        path: r.get(0)?,
        kind: listed(&KINDS, r.get(1)?)?,
        name: Token {
            text: r.get(2)?,
            at: Position {
                line: r.get(3)?,
                column: r.get(4)?,
            },
        },
        from: r.get(5)?,
        class: listed(&CLASSES, r.get(6)?)?,
    })
}

/// The sites whose target is this definition. A site that has it only as a candidate names
/// something else, and an override is not a use.
pub(super) fn references(
    db: &Connection,
    target: DefinitionKey,
) -> Result<Vec<StoredSite>, OpenError> {
    let overrides = number(&KINDS, EdgeKind::Overrides);
    let mut find = db.prepare_cached(&format!(
        "{SITE} WHERE e.target = ? AND e.kind != ? ORDER BY f.path, e.line, e.column, e.kind"
    ))?;
    let mut rows = find.query(params![target.0, overrides])?;
    let mut found = Vec::new();
    while let Some(r) = rows.next()? {
        found.push(site(r)?);
    }
    Ok(found)
}

/// The sites with this name that may reach something the resolver does not know.
pub(super) fn open_sites(db: &Connection, name: &str) -> Result<Vec<StoredSite>, OpenError> {
    let mut find = db.prepare_cached(&format!(
        "{SITE} WHERE e.name = ? AND e.complete = 0 ORDER BY f.path, e.line, e.column, e.kind"
    ))?;
    let mut rows = find.query([name])?;
    let mut found = Vec::new();
    while let Some(r) = rows.next()? {
        found.push(site(r)?);
    }
    Ok(found)
}

pub(super) fn data_files(db: &Connection, name: &str) -> Result<Vec<String>, OpenError> {
    let mut find = db.prepare_cached(
        "SELECT f.path FROM data_name n JOIN file f ON f.id = n.file
         WHERE n.name = ? ORDER BY f.path",
    )?;
    let paths = find.query_map([name], |r| r.get(0))?;
    Ok(paths.collect::<Result<_, _>>()?)
}

pub(super) fn files(db: &Connection) -> Result<Vec<StoredFile>, OpenError> {
    let mut find =
        db.prepare_cached("SELECT path, sha256, check_record FROM file ORDER BY path")?;
    let mut rows = find.query([])?;
    let mut found = Vec::new();
    while let Some(r) = rows.next()? {
        let sha256: Option<String> = r.get(1)?;
        found.push(StoredFile {
            path: r.get(0)?,
            sha256: sha256.map(Sha256::try_from).transpose().map_err(damaged)?,
            check_record: r.get(2)?,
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
