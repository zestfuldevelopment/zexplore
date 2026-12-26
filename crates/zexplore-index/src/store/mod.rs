//! One SQLite database per worktree and configuration, as decision 0001 says.
//!
//! A writer publishes each generation in one transaction, and a reader answers from one read
//! transaction, so it sees a whole generation or none (EXP-RES-001, EXP-PLAT-004). An index that
//! never published is [`OpenError::NoIndex`] and never an empty answer (EXP-COV-003).
mod outside;
mod place;
mod tables;

use crate::budget::Budget;
use crate::snapshot::{Sha256, Snapshot};
pub use outside::{OutsideImport, is_looked_up};
pub use place::{ACCESS_DIGITS, FORMAT, WAIT};
use place::{InUse, Place, Purpose};
use rusqlite::{Connection, ErrorCode, FileControl, OpenFlags, Transaction, TransactionBehavior};
use std::path::Path;
use std::time::{Duration, Instant};
pub use tables::{
    ComputedUse, Content, DefinitionKey, FileCounts, First, Open, Problem, StoredCall,
    StoredDefinition, StoredEdge, StoredFile, StoredFolderUse, StoredSite, Update,
};
use zexplore_syntax::edges::Target;
use zexplore_syntax::facts::{FileFacts, Position};
use zexplore_syntax::written::Spot;

/// Older versions can corrupt a WAL database when a checkpoint races a write.
const OLDEST_SQLITE: i32 = 3_051_003;

#[derive(Debug)]
pub enum OpenError {
    /// Nothing was published for this configuration. Checked, not assumed.
    NoIndex,
    /// Only files that this version must not touch, with the last version found, if it is known.
    Unusable {
        version: Option<u32>,
    },
    /// Another process was still busy after the wait. Try again.
    Locked,
    /// The request stopped while this operation waited or ran.
    Stopped,
    /// A build needs a location that it can write to.
    ReadOnly,
    /// The file is this version's own, but it cannot be read as an index.
    Damaged(String),
    /// The update contradicts itself, for example with an edge to a definition that is not there.
    /// Nothing was published.
    Rejected(String),
    Io(std::io::Error),
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            OpenError::NoIndex => f.write_str("there is no index yet"),
            OpenError::Unusable { version: Some(v) } => {
                write!(
                    f,
                    "the index has format {v}, and this version reads {FORMAT}"
                )
            }
            OpenError::Unusable { version: None } => {
                f.write_str("a file with the index's name is not an index of a known version")
            }
            OpenError::Locked => f.write_str("another process is using the index, try again"),
            OpenError::Stopped => f.write_str("the index operation stopped with the request"),
            OpenError::ReadOnly => f.write_str("the index location cannot be written"),
            OpenError::Rejected(what) => write!(f, "the update was not published: {what}"),
            OpenError::Damaged(what) => write!(f, "the index is damaged: {what}"),
            OpenError::Io(e) => write!(f, "the index cannot be read: {e}"),
        }
    }
}
impl std::error::Error for OpenError {}

impl From<std::io::Error> for OpenError {
    fn from(e: std::io::Error) -> Self {
        OpenError::Io(e)
    }
}
impl From<rusqlite::Error> for OpenError {
    fn from(e: rusqlite::Error) -> Self {
        match e.sqlite_error_code() {
            Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => OpenError::Locked,
            Some(ErrorCode::OperationInterrupted) => OpenError::Stopped,
            Some(ErrorCode::ReadOnly) => OpenError::ReadOnly,
            Some(ErrorCode::ConstraintViolation) => OpenError::Rejected(e.to_string()),
            Some(
                ErrorCode::CannotOpen
                | ErrorCode::PermissionDenied
                | ErrorCode::SystemIoFailure
                | ErrorCode::DiskFull,
            ) => OpenError::Io(std::io::Error::other(e)),
            _ => OpenError::Damaged(e.to_string()),
        }
    }
}

fn connect(path: &Path, flags: OpenFlags, wait: Duration) -> Result<Connection, OpenError> {
    if rusqlite::version_number() < OLDEST_SQLITE {
        let what = format!("SQLite {} is too old", rusqlite::version());
        return Err(OpenError::Io(std::io::Error::other(what)));
    }
    let db = Connection::open_with_flags(path, flags | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    db.busy_timeout(wait.min(Duration::from_millis(i32::MAX as u64)))?;
    Ok(db)
}

fn connect_for_request(
    path: &Path,
    flags: OpenFlags,
    wait: Duration,
    budget: Option<&Budget>,
) -> Result<Connection, OpenError> {
    let mut db = connect(path, flags, wait)?;
    if let Some(budget) = budget.filter(|budget| budget.may_stop()) {
        let waiting = budget.clone();
        let mut lock_started = Instant::now();
        db.busy_handler(Some(move |attempt| {
            if attempt == 0 {
                lock_started = Instant::now();
            }
            let left = waiting.remaining(wait.saturating_sub(lock_started.elapsed()));
            if left.is_zero() || waiting.stop().is_some() {
                return false;
            }
            std::thread::sleep(left.min(Duration::from_millis(5)));
            waiting.stop().is_none()
        }))?;
        let running = budget.clone();
        db.progress_handler(1000, Some(move || running.stop().is_some()))?;
    }
    Ok(db)
}

/// Reads published generations. It never changes the index.
#[derive(Debug)]
pub struct Reader {
    // Fields drop in this order: the index closes before its lock is released.
    db: Connection,
    _in_use: InUse,
}

impl Reader {
    /// The index for this configuration, which includes the code that built it. One that another
    /// build of zexplore made never serves: its claims would pass for those of this one
    /// (EXP-ACC-006). If two builds started at the same moment left two indexes, the first one that
    /// was published serves.
    pub fn open(dir: &Path, configuration: &Sha256) -> Result<Reader, OpenError> {
        Self::opening(dir, configuration, WAIT, None)
    }

    /// Opens with the shared request budget for locks and SQLite operations.
    pub fn open_with_budget(
        dir: &Path,
        configuration: &Sha256,
        budget: &Budget,
    ) -> Result<Reader, OpenError> {
        Self::opening(dir, configuration, WAIT, Some(budget))
    }

    /// Check for a finished generation without waiting for a lock.
    pub fn published_generation(
        dir: &Path,
        configuration: &Sha256,
    ) -> Result<Option<u64>, OpenError> {
        let mut reader = match Self::opening(dir, configuration, Duration::ZERO, None) {
            Err(OpenError::NoIndex) => return Ok(None),
            result => result?,
        };
        match reader.view() {
            Ok(view) => Ok(Some(view.number)),
            Err(OpenError::NoIndex) => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn opening(
        dir: &Path,
        configuration: &Sha256,
        wait: Duration,
        budget: Option<&Budget>,
    ) -> Result<Reader, OpenError> {
        let open = |place| Self::at(place, wait, budget);
        let own = place::find(dir, configuration, Purpose::Read, wait, budget).and_then(open);
        match &own {
            Ok(reader) if generation(&reader.db)?.is_some() => return own,
            Ok(_) | Err(OpenError::NoIndex | OpenError::Unusable { .. }) => {}
            Err(_) => return own,
        }
        for path in place::names(dir, configuration) {
            // One that cannot be read now is no reason to refuse: it is only a stand-in.
            let Ok(Some(place)) = place::enter(&path) else {
                continue;
            };
            if let Ok(reader) = open(place)
                && let Ok(Some(_)) = generation(&reader.db)
            {
                return Ok(reader);
            }
        }
        own
    }

    fn at(
        Place { path, in_use }: Place,
        wait: Duration,
        budget: Option<&Budget>,
    ) -> Result<Reader, OpenError> {
        let db = connect_for_request(&path, OpenFlags::SQLITE_OPEN_READ_ONLY, wait, budget)?;
        Ok(Reader {
            db,
            _in_use: in_use,
        })
    }

    /// One generation, unaffected by later writes. Drop it at the end of the request: while it
    /// lives, the `-wal` file cannot shrink.
    pub fn view(&mut self) -> Result<View<'_>, OpenError> {
        let tx = self.db.transaction()?;
        let (number, snapshot) = generation(&tx)?.ok_or(OpenError::NoIndex)?;
        Ok(View {
            tx,
            number,
            snapshot,
        })
    }
}

pub struct View<'a> {
    tx: Transaction<'a>,
    pub number: u64,
    pub snapshot: Snapshot,
}

impl View<'_> {
    /// Every definition with this simple name.
    pub fn definitions(&self, name: &str) -> Result<Vec<StoredDefinition>, OpenError> {
        tables::definitions(&self.tx, name)
    }
    /// The definition with this identity. An empty qualified name is the file's own module.
    pub fn definition(
        &self,
        path: &str,
        qualified_name: &str,
    ) -> Result<Option<StoredDefinition>, OpenError> {
        tables::definition(&self.tx, path, qualified_name)
    }
    /// Whether a file accepted by the caller can replace a construction hook.
    pub fn writes_constructor(&self, include: impl Fn(&str) -> bool) -> Result<bool, OpenError> {
        let mut find = self
            .tx
            .prepare_cached("SELECT path FROM file WHERE writes_constructor = 1")?;
        let mut paths = find.query([])?;
        while let Some(row) = paths.next()? {
            if include(&row.get::<_, String>(0)?) {
                return Ok(true);
            }
        }
        Ok(false)
    }
    /// Methods whose declarations lie within these lines, including nested classes.
    pub fn methods_in(
        &self,
        class: &StoredDefinition,
        budget: &Budget,
    ) -> Result<Vec<StoredDefinition>, OpenError> {
        tables::methods_in(&self.tx, class, budget)
    }
    /// Whether this decorator token has one proven external call and is not a
    /// known registration-based dispatcher, including under an import alias.
    pub fn external_non_dispatch_decorator(
        &self,
        path: &str,
        at: Position,
    ) -> Result<bool, OpenError> {
        tables::external_non_dispatch_decorator(&self.tx, path, at)
    }
    /// Whether the imported dataclass and the bare decorator both resolve outside the index.
    pub fn external_dataclass(&self, class: &StoredDefinition) -> Result<bool, OpenError> {
        tables::external_dataclass(&self.tx, class)
    }
    /// The sites that name this definition, without overrides and without sites that only may
    /// reach it.
    pub fn references(&self, target: DefinitionKey) -> Result<Vec<StoredSite>, OpenError> {
        tables::references(&self.tx, target)
    }
    /// Calls in the requested files naming this definition or listing it as a
    /// candidate. The caller is the site's enclosing definition or its file.
    /// The caller of this method still has to check the evidence class.
    pub fn incoming_calls(
        &self,
        target: DefinitionKey,
        in_file: impl Fn(&str) -> bool,
    ) -> Result<Vec<StoredCall>, OpenError> {
        tables::incoming_calls(&self.tx, target, in_file)
    }

    /// Calls owned by this definition. A row without a target retains an
    /// unresolved site even when there are no candidates. The caller must
    /// restrict the targets to the current files in the request. With
    /// include_external, calls classified as external also have a row
    /// without a target. A limited grant can hide the file of an import.
    pub fn outgoing_calls(
        &self,
        source: &StoredDefinition,
        include_external: bool,
    ) -> Result<Vec<(StoredCall, Option<Target>)>, OpenError> {
        tables::outgoing_calls(&self.tx, source, include_external)
    }

    /// Type-only positions in one file's indexed facts. Ask once per file
    /// with non-call references, after restricting it to the requested scope.
    pub fn type_only_sites(
        &self,
        path: &str,
    ) -> Result<std::collections::BTreeSet<Position>, OpenError> {
        tables::type_only_sites(&self.tx, path)
    }

    /// The files that export this definition again, and with `imports` those that import it too,
    /// each with the name that it has there, if any.
    pub fn offered_by(
        &self,
        target: DefinitionKey,
        imports: bool,
    ) -> Result<Vec<(String, Option<String>, bool)>, OpenError> {
        tables::offered_by(&self.tx, target, imports)
    }
    /// Whether the TypeScript file certainly exports a value of its own by this name, which hides
    /// what an `export *` in it would bring.
    pub fn hides(&self, path: &str, name: &str) -> Result<bool, OpenError> {
        tables::hides(&self.tx, path, name)
    }
    /// The places that import this definition, or may, under a name that can be had without
    /// being written.
    pub fn held_by_an_import(
        &self,
        target: DefinitionKey,
    ) -> Result<Vec<(String, Position)>, OpenError> {
        tables::held_by_an_import(&self.tx, target)
    }
    /// Whether what the file declares at its top is a member of the global object.
    pub fn is_script(&self, path: &str) -> Result<bool, OpenError> {
        tables::is_script(&self.tx, path)
    }
    /// The places that take from the global object by a computed name, or take the object itself.
    pub fn globals_reads(&self) -> Result<Vec<(String, Position)>, OpenError> {
        tables::globals_reads(&self.tx)
    }
    /// The sites where this module is passed on whole: it is the target there, or a candidate.
    pub fn passed_on(&self, module: DefinitionKey) -> Result<Vec<StoredSite>, OpenError> {
        tables::passed_on(&self.tx, module)
    }
    /// The places that stand for this Python package, which has no file.
    pub fn folder_uses(&self, folder: &str) -> Result<Vec<StoredFolderUse>, OpenError> {
        tables::folder_uses(&self.tx, folder)
    }
    /// Lines where a bare call in a Python class body certainly names a method wrapper.
    pub fn builtin_method_wrappers(
        &self,
        path: &str,
    ) -> Result<std::collections::BTreeSet<u32>, OpenError> {
        tables::builtin_method_wrappers(&self.tx, path)
    }
    /// The places that load a module by a path that is put together at run time, and keep it
    /// whole, in the order of the paths.
    pub fn computed_loads(&self) -> Result<Vec<(String, Position)>, OpenError> {
        tables::computed_loads(&self.tx)
    }

    /// The places that use a member by a computed name.
    pub fn computed_members(&self) -> Result<Vec<ComputedUse>, OpenError> {
        tables::computed_members(&self.tx)
    }
    /// The imports and loads that the resolver found no file for.
    pub fn outside_imports(&self) -> Result<Vec<OutsideImport>, OpenError> {
        tables::outside_imports(&self.tx)
    }
    /// The files that have an open place with this name and keep what the name stands for as a value.
    pub fn kept_by_name(&self, name: &str) -> Result<Vec<String>, OpenError> {
        tables::kept_by_name(&self.tx, name)
    }
    /// The files that use this name for all that it stands for, and in Python also those that give
    /// it another name.
    pub fn whole_name(&self, name: &str) -> Result<Vec<String>, OpenError> {
        tables::whole_name(&self.tx, name)
    }
    /// The sites that keep an answer from being complete, in the files that pass `in_file`. A token
    /// counts once, and the rows are all open edges of the first `limit` tokens.
    pub fn open_sites(
        &self,
        which: Open,
        limit: u32,
        in_file: impl Fn(&str) -> bool,
    ) -> Result<First<StoredSite>, OpenError> {
        tables::open_sites(&self.tx, which, limit, in_file)
    }
    /// The definition's name and the aliases that files passing `in_file` give it. An open site or
    /// a data file with any of them may mean this definition.
    pub fn names(
        &self,
        of: DefinitionKey,
        in_file: impl Fn(&str) -> bool,
    ) -> Result<Vec<String>, OpenError> {
        tables::names(&self.tx, of, in_file)
    }
    /// The files that keep an answer from being complete and pass `in_file`, up to `limit` of them.
    pub fn problem_files(
        &self,
        limit: u32,
        in_file: impl Fn(&str) -> bool,
    ) -> Result<First<(String, Problem)>, OpenError> {
        tables::problem_files(&self.tx, limit, in_file)
    }
    /// The files without code that contain this name.
    pub fn data_files(&self, name: &str) -> Result<Vec<String>, OpenError> {
        tables::data_files(&self.tx, name)
    }
    /// Every edge of one file, in source order. A name in it without one is not known here.
    pub fn edges(&self, path: &str) -> Result<Vec<StoredEdge>, OpenError> {
        tables::edges(&self.tx, path)
    }
    /// Where code files may write one of the names, by file. `names` has the identifiers of its
    /// names outside ASCII already. What is there is to be read from the bytes of the file as
    /// indexed, with [`zexplore_syntax::written::at_spots`].
    pub fn written(
        &self,
        names: &std::collections::BTreeSet<String>,
    ) -> Result<std::collections::BTreeMap<String, Vec<Spot>>, OpenError> {
        tables::written(&self.tx, names)
    }
    /// What the parser saw in a code file, as it was indexed.
    pub fn file_facts(&self, path: &str) -> Result<FileFacts, OpenError> {
        tables::file_facts(&self.tx, path)
    }
    /// The default exports of a file, as [`zexplore_syntax::written::default_exports`] says them.
    pub fn default_export_places(
        &self,
        path: &str,
    ) -> Result<Vec<std::ops::Range<Position>>, OpenError> {
        tables::default_export_places(&self.tx, path)
    }
    /// The methods that this one overrides in its nearest supertypes. Ask again with the result
    /// for those further up.
    pub fn overridden(&self, by: DefinitionKey) -> Result<Vec<DefinitionKey>, OpenError> {
        tables::overridden(&self.tx, by)
    }
    pub(crate) fn file_counts(&self) -> Result<FileCounts, OpenError> {
        tables::file_counts(&self.tx)
    }

    pub fn files(&self) -> Result<Vec<StoredFile>, OpenError> {
        tables::files(&self.tx)
    }
    /// What the change check wants back beside the records of the files.
    pub fn check_context(&self) -> Result<Option<String>, OpenError> {
        let sql = "SELECT check_context FROM generation";
        Ok(self.tx.query_row(sql, [], |r| r.get(0))?)
    }
    /// The facts of every file, to resolve again after an edit. Only for the updater, because their
    /// text can change without a new [`FORMAT`].
    pub(crate) fn facts(&self) -> Result<Vec<(String, FileFacts)>, OpenError> {
        tables::facts(&self.tx)
    }
}

/// The first read of a transaction, which fixes what the rest of it sees.
fn generation(db: &Connection) -> Result<Option<(u64, Snapshot)>, OpenError> {
    // The tables and the first generation commit together, so no tables means none was published.
    let tables: i64 = db.query_row("SELECT count(*) FROM sqlite_schema", [], |r| r.get(0))?;
    if tables == 0 {
        return Ok(None);
    }
    let (number, snapshot): (i64, String) =
        db.query_row("SELECT number, snapshot FROM generation", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    let number = u64::try_from(number).map_err(|e| OpenError::Damaged(e.to_string()))?;
    let snapshot =
        serde_json::from_str(&snapshot).map_err(|e| OpenError::Damaged(e.to_string()))?;
    Ok(Some((number, snapshot)))
}

/// Builds and updates an index. Any number may be open, and one at a time can write.
#[derive(Debug)]
pub struct Writer {
    db: Connection,
    _in_use: InUse,
}

impl Writer {
    pub fn open(dir: &Path, configuration: &Sha256) -> Result<Writer, OpenError> {
        Writer::open_within(dir, configuration, WAIT)
    }

    pub(crate) fn open_with_budget(
        dir: &Path,
        configuration: &Sha256,
        budget: &Budget,
    ) -> Result<Writer, OpenError> {
        Writer::opening(dir, configuration, WAIT, Some(budget))
    }

    pub(crate) fn open_for_index(
        dir: &Path,
        configuration: &Sha256,
        budget: &Budget,
    ) -> Result<Writer, OpenError> {
        Self::opening(
            dir,
            configuration,
            budget.remaining(Duration::MAX),
            Some(budget),
        )
    }

    fn open_within(
        dir: &Path,
        configuration: &Sha256,
        wait: Duration,
    ) -> Result<Writer, OpenError> {
        Writer::opening(dir, configuration, wait, None)
    }

    fn opening(
        dir: &Path,
        configuration: &Sha256,
        wait: Duration,
        budget: Option<&Budget>,
    ) -> Result<Writer, OpenError> {
        let Place { path, in_use } = place::find(dir, configuration, Purpose::Build, wait, budget)?;
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE;
        let mut db = connect_for_request(&path, flags, wait, budget)?;
        // The marker and version come first and in their own transaction. After the switch to WAL
        // they would reach the main file's header only at a checkpoint.
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        match marks(&tx)? {
            (place::APPLICATION_ID, FORMAT) => {}
            (0, 0) if generation(&tx)?.is_none() => {
                tx.pragma_update(None, "application_id", place::APPLICATION_ID)?;
                tx.pragma_update(None, "user_version", FORMAT)?;
            }
            (_, version) => {
                let version = Some(version).filter(|v| *v != 0);
                return Err(OpenError::Unusable { version });
            }
        }
        tx.commit()?;
        let mode: String = db.query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))?;
        if mode != "wal" {
            let what = "this file system does not offer the shared memory that the index needs";
            return Err(OpenError::Io(std::io::Error::other(what)));
        }
        db.execute_batch(
            "PRAGMA synchronous=NORMAL; PRAGMA journal_size_limit=4194304; PRAGMA foreign_keys=ON;",
        )?;
        db.set_prepared_statement_cache_capacity(32);
        // Keeps -wal and -shm on close. Without them, a process that may not write to the
        // directory cannot open the index.
        let mut keep = 1;
        db.file_control(None::<&str>, FileControl::PersistWal(&mut keep))?;
        Ok(Writer {
            db,
            _in_use: in_use,
        })
    }

    /// The published generation in the file that this writes to, or `None` before the first one.
    pub fn view(&mut self) -> Result<Option<View<'_>>, OpenError> {
        let tx = self.db.transaction()?;
        Ok(generation(&tx)?.map(|(number, snapshot)| View {
            tx,
            number,
            snapshot,
        }))
    }

    /// Runs `change` and publishes the result as the next generation, or changes nothing.
    pub fn publish<E: From<OpenError>>(
        &mut self,
        snapshot: &Snapshot,
        check_context: Option<&str>,
        change: impl FnOnce(&Update) -> Result<(), E>,
    ) -> Result<u64, E> {
        self.publish_checked(snapshot, check_context, change, || Ok(()))
    }

    /// The last check runs inside the transaction, immediately before its commit.
    pub(crate) fn publish_checked<E: From<OpenError>>(
        &mut self,
        snapshot: &Snapshot,
        check_context: Option<&str>,
        change: impl FnOnce(&Update) -> Result<(), E>,
        check: impl FnOnce() -> Result<(), E>,
    ) -> Result<u64, E> {
        let sql = |e: rusqlite::Error| E::from(e.into());
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(sql)?;
        // Another version may have written since this process opened the file.
        match marks(&tx)? {
            (place::APPLICATION_ID, FORMAT) => {}
            (_, version) => {
                let version = Some(version).filter(|v| *v != 0);
                return Err(OpenError::Unusable { version }.into());
            }
        }
        let replaced = generation(&tx)?.map_or(0, |(number, _)| number);
        let number = replaced + 1;
        tx.execute_batch(tables::TABLES).map_err(sql)?;
        change(&Update(&tx, replaced))?;
        let text = serde_json::to_string(snapshot).expect("a snapshot is plain data");
        tx.execute(
            "INSERT OR REPLACE INTO generation VALUES (1, ?, ?, ?)",
            (number as i64, text, check_context),
        )
        .map_err(sql)?;
        check()?;
        tx.commit().map_err(sql)?;
        Ok(number)
    }
}

/// The marker and the format version, as SQLite sees them.
fn marks(db: &Connection) -> Result<(u32, u32), OpenError> {
    let read = |pragma| db.pragma_query_value(None, pragma, |r| r.get::<_, i32>(0));
    // The header holds 32 bits, and SQLite reads them as signed.
    Ok((read("application_id")? as u32, read("user_version")? as u32))
}

#[cfg(test)]
mod process_tests;
#[cfg(test)]
mod tables_tests;
#[cfg(test)]
mod tests;
