//! Accepts one structured request before opening the worktree or its index.

use crate::engine::{Engine, budget_gaps, stopped_before_answer};
use crate::request::{Accepted, Refusal, Refused, Request};
use crate::result::{Failure, FailureCode, Gap, QueryResult, RESULT_VERSION, Status, Usage};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::env;
use std::fs::{self, DirBuilder};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use zexplore_index::budget::{Budget, Cancelled, Stopped};
use zexplore_index::snapshot::Snapshot;
use zexplore_index::store::{FileCounts, OpenError, Reader};
use zexplore_index::update::{Allowed, Checked, UpdateError, Updater};
use zexplore_index::worktree::{ListError, Scope, Worktree};

pub const MAX_REQUEST_BYTES: usize = 1 << 20;

/// The trusted settings for one launch, independent of any request scope.
pub struct Launch {
    pub root: PathBuf,
    pub index_dir: Option<PathBuf>,
    pub grant: Scope,
    pub max_results: Option<u64>,
    pub cancelled: Option<Cancelled>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchError {
    WorktreeRoot,
    IndexDirectory,
    RequestId,
}

/// Notifications the transport may publish while handling one request.
pub enum QueryEvent<'a> {
    Start {
        request_id: &'a str,
        correlation_id: Option<&'a str>,
    },
    LaunchWallLimit,
    IndexNotBuilt,
}

/// One request and one result. The transport supplies its absolute launch deadline.
pub fn query(
    input: &[u8],
    launch: Launch,
    launch_until: Instant,
    notify: impl FnMut(QueryEvent<'_>),
) -> Result<QueryResult, LaunchError> {
    query_with(input, launch, launch_until, notify, |_| ())
}

/// `between` runs after the index was updated and before the query reads it. A test changes things
/// there, or takes the update's check away.
fn query_with(
    input: &[u8],
    launch: Launch,
    launch_until: Instant,
    mut notify: impl FnMut(QueryEvent<'_>),
    between: impl FnOnce(&mut Option<Checked>),
) -> Result<QueryResult, LaunchError> {
    let request_id = request_id()?;
    let mut accepted = match accept(input, &launch.grant) {
        Ok(accepted) => accepted,
        Err(refused) => {
            notify(QueryEvent::Start {
                request_id: &request_id,
                correlation_id: refused.correlation_id.as_deref(),
            });
            return Ok(QueryResult::refused(request_id, refused));
        }
    };
    let started = Instant::now();
    let request_until = accepted
        .limits
        .wall_ms
        .and_then(|ms| started.checked_add(Duration::from_millis(ms)));
    let until = request_until.map_or(launch_until, |request| request.min(launch_until));
    let budget = Budget::new(Some(until), accepted.limits.bytes_read, launch.cancelled);
    if let Some(max) = launch.max_results {
        accepted.limits.results = Some(accepted.limits.results.unwrap_or(max).min(max));
    }

    let updater = locate(launch.root, launch.index_dir, launch.grant, &budget)?;
    notify(QueryEvent::Start {
        request_id: &request_id,
        correlation_id: accepted.correlation_id.as_deref(),
    });
    let result = match updater {
        Some(updater) => run(
            updater,
            request_id,
            accepted,
            started,
            &budget,
            &mut notify,
            between,
        ),
        None => stopped(request_id, accepted, started, &budget),
    };
    let launch_limited = request_until.is_none_or(|request| launch_until <= request);
    if launch_limited
        && result.completeness.as_ref().is_some_and(|coverage| {
            coverage
                .reasons
                .iter()
                .any(|gap| matches!(gap, Gap::LimitReached { limit } if limit == "wall_ms"))
        })
    {
        notify(QueryEvent::LaunchWallLimit);
    }
    Ok(result)
}

/// The result of an explicit index build.
#[derive(Serialize)]
pub struct IndexResult {
    version: u32,
    operation: &'static str,
    pub request_id: String,
    pub status: Status,
    generation: Option<u64>,
    usage: Usage,
    #[serde(skip_serializing_if = "Option::is_none")]
    outcome: Option<IndexOutcome>,
    #[serde(skip_serializing_if = "Option::is_none")]
    snapshot: Option<Snapshot>,
    #[serde(skip_serializing_if = "Option::is_none")]
    files: Option<FileCounts>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<IndexLimit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    failure: Option<Failure>,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum IndexOutcome {
    Updated,
    Unchanged,
}

#[derive(Serialize)]
struct IndexLimit {
    code: &'static str,
    limit: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    phase: Option<&'static str>,
}

pub fn index(
    launch: Launch,
    entered: Instant,
    until: Instant,
    bytes_read: Option<u64>,
    mut notify: impl FnMut(QueryEvent<'_>),
) -> Result<IndexResult, LaunchError> {
    let request_id = request_id()?;
    let budget = Budget::new(Some(until), bytes_read, launch.cancelled);
    let updater = locate(launch.root, launch.index_dir, launch.grant, &budget)?;
    notify(QueryEvent::Start {
        request_id: &request_id,
        correlation_id: None,
    });
    let mut result = IndexResult {
        version: RESULT_VERSION,
        operation: "index",
        request_id,
        status: Status::Complete,
        generation: None,
        usage: usage(entered, &budget),
        outcome: None,
        snapshot: None,
        files: None,
        reason: None,
        failure: None,
    };
    let mut stopped = budget.stop();
    let mut waiting_for_lock = false;
    let mut had_index = None;
    if let Some(updater) = &updater
        && stopped.is_none()
    {
        let built = create_private_dir(&updater.index)
            .map_err(|error| UpdateError::Index(OpenError::Io(error)))
            .and_then(|()| updater.build_with_budget(&budget));
        match built {
            Ok(updated) => {
                let details = updated
                    .details
                    .expect("an explicit build reports its generation");
                result.generation = Some(updated.generation);
                result.outcome = Some(if details.published {
                    IndexOutcome::Updated
                } else {
                    IndexOutcome::Unchanged
                });
                result.snapshot = Some(details.snapshot);
                result.files = Some(details.files);
            }
            Err(UpdateError::Stopped {
                reason,
                had_index: had_generation,
                waiting_for_lock: waiting,
            }) => {
                stopped = Some(reason);
                had_index = had_generation;
                waiting_for_lock = waiting;
            }
            Err(UpdateError::Index(OpenError::Stopped) | UpdateError::List(ListError::Stopped))
                if budget.recorded_stop().is_some() =>
            {
                stopped = budget.recorded_stop();
            }
            Err(_) => {
                result.status = Status::Failed;
                result.failure = Some(Failure {
                    code: FailureCode::ReadError,
                    part: None,
                    text: "the index could not be built".into(),
                });
            }
        }
    }

    if let Some(stopped) = stopped {
        if let Some(limit) = stopped.limit() {
            result.status = Status::Partial;
            result.reason = Some(IndexLimit {
                code: "limit_reached",
                limit,
                phase: waiting_for_lock.then_some("lock"),
            });
        } else {
            result.status = Status::Cancelled;
        }
    }
    if result.status != Status::Complete
        && let Some(updater) = updater
    {
        // Report a published generation without waiting for another writer.
        if let Ok(generation) =
            Reader::published_generation(&updater.index, &updater.configuration())
        {
            had_index = Some(generation.is_some());
            result.generation = generation;
        }
    }
    if result.status == Status::Partial && had_index == Some(false) {
        notify(QueryEvent::IndexNotBuilt);
    }
    if stopped == Some(Stopped::Wall) {
        notify(QueryEvent::LaunchWallLimit);
    }
    result.usage = usage(entered, &budget);
    Ok(result)
}

fn locate(
    root: PathBuf,
    index_dir: Option<PathBuf>,
    grant: Scope,
    budget: &Budget,
) -> Result<Option<Updater>, LaunchError> {
    let root = root.canonicalize().map_err(|_| LaunchError::WorktreeRoot)?;
    let worktree = Worktree {
        root,
        grant,
        outer_ignore_rules: String::new(),
    };
    match worktree.git_root_with_budget(budget) {
        Some(true) => {
            let index = index_directory(&worktree.root, index_dir)?;
            Ok(Some(Updater { worktree, index }))
        }
        Some(false) => Err(LaunchError::WorktreeRoot),
        None => Ok(None),
    }
}

fn accept(input: &[u8], grant: &Scope) -> Result<Accepted, Refusal> {
    let input = (input.len() <= MAX_REQUEST_BYTES)
        .then(|| std::str::from_utf8(input).ok())
        .flatten()
        .ok_or_else(|| Refusal {
            refused: Refused::Invalid("the request must be UTF-8 and at most 1 MiB".into()),
            correlation_id: None,
        })?;
    Request::parse(input)
        .and_then(|request| request.accept(grant))
        .map_err(|mut refusal| {
            // Parser diagnostics can quote input. Keep the wire code and validated ID.
            if matches!(refusal.refused, Refused::Invalid(_)) {
                refusal.refused =
                    Refused::Invalid("the request does not match the contract".into());
            }
            refusal
        })
}

fn request_id() -> Result<String, LaunchError> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|_| LaunchError::RequestId)?;
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let digits = format!("{:032x}", u128::from_be_bytes(bytes));
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &digits[..8],
        &digits[8..12],
        &digits[12..16],
        &digits[16..20],
        &digits[20..]
    ))
}

fn run(
    updater: Updater,
    request_id: String,
    accepted: Accepted,
    started: Instant,
    budget: &Budget,
    mut notify: impl FnMut(QueryEvent<'_>),
    between: impl FnOnce(&mut Option<Checked>),
) -> QueryResult {
    if budget.stop().is_some() {
        return stopped(request_id, accepted, started, budget);
    }
    let update = create_private_dir(&updater.index)
        .map_err(|error| UpdateError::Index(OpenError::Io(error)))
        .and_then(|()| {
            updater.update_for_query(
                Allowed {
                    require_git_facts: true,
                    ..Allowed::default()
                },
                budget,
            )
        });
    let mut read_only = false;
    let mut handed = None;
    match update {
        Ok((_, seen)) => handed = seen,
        Err(UpdateError::Index(OpenError::Locked)) => {}
        Err(UpdateError::Index(OpenError::ReadOnly)) => read_only = true,
        Err(UpdateError::Index(OpenError::Io(error)))
            if matches!(
                error.kind(),
                ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem
            ) =>
        {
            read_only = true;
        }
        Err(UpdateError::Index(OpenError::Unusable { version })) => {
            return stopped_before_answer(
                request_id,
                accepted,
                usage(started, budget),
                vec![Gap::UnusableIndex { version }],
            );
        }
        Err(UpdateError::Stopped {
            reason, had_index, ..
        }) => {
            if matches!(reason, Stopped::Wall | Stopped::Bytes) && had_index == Some(false) {
                notify(QueryEvent::IndexNotBuilt);
            }
            return stopped(request_id, accepted, started, budget);
        }
        Err(UpdateError::List(ListError::Stopped) | UpdateError::Index(OpenError::Stopped))
            if budget.recorded_stop().is_some() =>
        {
            return stopped(request_id, accepted, started, budget);
        }
        Err(_) => {
            return QueryResult::failed(
                request_id,
                accepted.correlation_id,
                FailureCode::ReadError,
                "the worktree could not be indexed".into(),
                usage(started, budget),
            );
        }
    }
    if budget.stop().is_some() {
        return stopped(request_id, accepted, started, budget);
    }

    let engine = Engine {
        configuration: updater.configuration(),
        worktree: updater.worktree,
        index: updater.index,
        #[cfg(test)]
        forces_a_grant_on_a_wider_index: false,
        #[cfg(test)]
        only_definition: None,
    };
    between(&mut handed);
    let mut result =
        engine.answer_after_update(request_id, accepted.clone(), started, budget, handed);
    if read_only
        && result.status != Status::Cancelled
        && result.snapshot.is_none()
        && !result.completeness.as_ref().is_some_and(|coverage| {
            coverage.reasons.iter().any(|reason| {
                matches!(reason, Gap::UnusableIndex { .. } | Gap::LimitReached { .. })
            })
        })
    {
        return stopped_before_answer(
            result.request_id,
            accepted,
            usage(started, budget),
            vec![Gap::UnusableIndex { version: None }],
        );
    }
    if let Some(failure) = &mut result.failure {
        failure.text = "the query could not be completed".into();
    }
    result.usage.wall_ms = Some(elapsed_ms(started));
    result
}

fn stopped(
    request_id: String,
    accepted: Accepted,
    started: Instant,
    budget: &Budget,
) -> QueryResult {
    let reason = budget.recorded_stop().expect("the request stopped");
    let usage = usage(started, budget);
    match reason {
        Stopped::Cancelled => QueryResult::cancelled(request_id, accepted.correlation_id, usage),
        reason => stopped_before_answer(request_id, accepted, usage, budget_gaps(reason)),
    }
}

fn elapsed_ms(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

fn usage(started: Instant, budget: &Budget) -> Usage {
    Usage {
        bytes_read: Some(budget.bytes_read()),
        wall_ms: Some(elapsed_ms(started)),
    }
}

fn create_private_dir(path: &Path) -> io::Result<()> {
    let mut dir = DirBuilder::new();
    dir.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        dir.mode(0o700);
    }
    dir.create(path)
}

fn index_directory(root: &Path, supplied: Option<PathBuf>) -> Result<PathBuf, LaunchError> {
    let path = match supplied {
        Some(path) => path,
        None => {
            let cache = user_cache().ok_or(LaunchError::IndexDirectory)?;
            let identity = Sha256::digest(root.as_os_str().as_encoded_bytes());
            cache
                .join("zexplore")
                .join("worktrees")
                .join(format!("{identity:x}"))
        }
    };
    let path = absolute_directory(&path).map_err(|_| LaunchError::IndexDirectory)?;
    if path.starts_with(root) {
        return Err(LaunchError::IndexDirectory);
    }
    Ok(path)
}

/// Resolve existing parents before appending an as-yet missing directory name.
fn absolute_directory(path: &Path) -> io::Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    let mut at = absolute.as_path();
    let mut missing = Vec::new();
    let mut resolved = loop {
        match at.canonicalize() {
            Ok(resolved) => break resolved,
            Err(error) if error.kind() == ErrorKind::NotFound => match fs::symlink_metadata(at) {
                Ok(metadata) if metadata.is_dir() => {
                    // A second invocation created the directory after canonicalize.
                    break at.canonicalize()?;
                }
                Err(metadata_error) if metadata_error.kind() == ErrorKind::NotFound => {
                    let (Some(name), Some(parent)) = (at.file_name(), at.parent()) else {
                        return Err(error);
                    };
                    missing.push(name);
                    at = parent;
                }
                _ => return Err(error),
            },
            Err(error) => return Err(error),
        }
    };
    if !resolved.is_dir() {
        return Err(io::ErrorKind::NotADirectory.into());
    }
    resolved.extend(missing.into_iter().rev());
    Ok(resolved)
}

fn user_cache() -> Option<PathBuf> {
    let absolute = |key| {
        env::var_os(key)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    if cfg!(windows) {
        absolute("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        absolute("HOME").map(|home| home.join("Library").join("Caches"))
    } else {
        absolute("XDG_CACHE_HOME").or_else(|| absolute("HOME").map(|home| home.join(".cache")))
    }
}

#[cfg(test)]
#[path = "hand_over_tests.rs"]
mod hand_over;
