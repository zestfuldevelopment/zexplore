# 0001 · Index storage and generations

**Status: proposed.** It stays proposed until the parser evidence (ZEXP-13) and the reuse evidence (ZEXP-12) are merged. ZEXP-14 owns this record.

It covers EXP-FRESH-001 and 002, EXP-PERF-001 and 002, EXP-RES-001, EXP-DET-001 and 002, and EXP-PLAT-002 and 004. No verification matrix entry changes: the measurements come from a [spike](../../spikes/storage) on synthetic graphs.

Claims are marked **observed** (this spike), **documented** (by a vendor, not tested here) or **unknown**.

## Decision

1. **Store the index in SQLite, in WAL mode, one database per worktree.** Publish each generation as one transaction.
2. **Never replace or rename an index file that has a published name.** A new schema, parser or configuration gets a new file name.
3. **Export a finished single-file copy for read-only consumers** such as sandboxes, and later for the shared bases in ZE-M4.
4. **Identify a snapshot by its content**, not by its revision or generation number.
5. **Keep what a file says apart from what it resolves to**, and rebind by lookup key when a dependency changes.
6. **Index uncommitted edits from ZE-M1.** This changes the schedule and needs John's approval (see [Uncommitted changes](#uncommitted-changes)).

## Why SQLite

Query speed does not decide this. At 50,000 files every store finds the callers of a symbol in under 5 ms at the median, and the slowest p95 for any query is 28 ms. That p95 comes from names shared by thousands of definitions. The EXP-PERF-001 target is 100 ms, but on a corpus that is not declared yet.

The stores differ in what an update costs and in what happens when several processes share an index.

**10,000 files, 200,000 definitions, 1,000,000 references.** Median / p95 in milliseconds, with the sample count in brackets.

| | sqlite-full | sqlite-normal | sqlite-copy | redb | lmdb | flat |
| --- | --- | --- | --- | --- | --- | --- |
| Bulk load | 2,287 / 2,307 (3) | 2,342 / 2,617 (3) | 2,149 / 2,267 (3) | 3,145 / 3,203 (3) | 1,524 / 1,565 (3) | 164 / 231 (3) |
| Open, then look up one symbol | 0.086 / 0.106 (50) | 0.090 / 0.116 (50) | 0.062 / 0.075 (50) | 0.030 / 0.040 (50) | 0.032 / 0.044 (50) | 0.041 / 0.052 (50) |
| Look up a symbol, warm | 0.004 / 0.013 (2000) | 0.004 / 0.013 (2000) | 0.012 / 0.031 (2000) | 0.009 / 0.025 (2000) | 0.002 / 0.005 (2000) | 0.003 / 0.021 (2000) |
| Callers, depth 3, at most 200 edges | 0.090 / 0.166 (1000) | 0.090 / 0.167 (1000) | 0.406 / 0.751 (1000) | 0.086 / 0.152 (1000) | 0.059 / 0.111 (1000) | 0.039 / 0.071 (1000) |
| Update 1 file | 11.7 / 19.0 (30) | 8.0 / 19.1 (30) | 49.0 / 57.2 (30) | 12.2 / 16.5 (30) | 10.2 / 10.8 (30) | 849 / 907 (7) |
| Update 10 files | 50.6 / 58.2 (30) | 47.6 / 54.1 (30) | 67.2 / 70.1 (30) | 46.4 / 52.5 (30) | 28.9 / 31.2 (30) | 841 / 1,019 (7) |
| Update 100 files | 244 / 258 (25) | 236 / 248 (26) | 201 / 212 (30) | 300 / 333 (20) | 156 / 165 (30) | 1,097 / 1,787 (5) |
| Rename 1 symbol | 9.3 / 16.0 (30) | 5.6 / 15.0 (30) | 52.6 / 58.4 (30) | 9.5 / 11.7 (30) | 4.9 / 6.1 (30) | 1,141 / 1,502 (5) |
| Size after load, MiB | 121 | 121 | 121 | 137 | 147 | 94 |
| Size after the updates, MiB | 135 | 136 | 131 | 547 | 389 | 94 |

**50,000 files, 1,000,000 definitions, 5,000,000 references.** Median / p95 in milliseconds, with the sample count in brackets.

| | sqlite-full | sqlite-normal | sqlite-copy | redb | lmdb | flat |
| --- | --- | --- | --- | --- | --- | --- |
| Bulk load | 14,324 / 14,937 (3) | 15,380 / 16,250 (3) | 12,325 / 12,946 (3) | 19,502 / 20,520 (3) | 10,626 / 11,167 (3) | 912 / 1,079 (3) |
| Open, then look up one symbol | 0.117 / 0.179 (50) | 0.102 / 0.123 (50) | 0.082 / 0.103 (50) | 0.031 / 0.036 (50) | 0.040 / 0.048 (50) | 0.064 / 0.073 (50) |
| Look up a symbol, warm | 0.007 / 6.4 (2000) | 0.007 / 5.8 (2000) | 0.017 / 28.0 (2000) | 0.011 / 4.8 (2000) | 0.003 / 3.7 (2000) | 0.005 / 3.1 (2000) |
| Callers, depth 3, at most 200 edges | 0.161 / 0.318 (1000) | 0.137 / 0.280 (1000) | 4.3 / 12.3 (1000) | 0.099 / 0.192 (1000) | 0.076 / 0.153 (1000) | 0.077 / 0.152 (1000) |
| Update 1 file | 31.2 / 46.5 (30) | 30.6 / 34.5 (30) | 510 / 1,844 (9) | 19.4 / 22.9 (30) | 11.0 / 13.6 (30) | 5,424 / 6,412 (5) |
| Update 10 files | 107 / 137 (30) | 95.2 / 118 (30) | 570 / 792 (10) | 85.7 / 95.3 (30) | 46.3 / 58.5 (30) | 5,692 / 5,983 (5) |
| Update 100 files | 695 / 744 (9) | 636 / 685 (10) | 871 / 951 (7) | 626 / 687 (10) | 341 / 398 (18) | 5,279 / 5,694 (5) |
| Rename 1 symbol | 17.5 / 29.3 (30) | 11.3 / 38.3 (30) | 561 / 634 (11) | 15.0 / 18.1 (30) | 7.2 / 9.8 (30) | 5,511 / 6,019 (5) |
| Size after load, MiB | 615 | 615 | 614 | 1,070 | 735 | 470 |
| Size after the updates, MiB | 659 | 661 | 652 | 2,140 | 1,198 | 470 |

The `sqlite-copy` query times above were taken before the spike opened finished files with `immutable=1`, so each statement took a file lock. With `immutable=1` at 10,000 files, a lookup takes 0.006 / 0.034 ms and callers take 0.105 / 0.188 ms.

| Behaviour (observed) | SQLite WAL | SQLite copy per generation | redb | LMDB | Flat file |
| --- | --- | --- | --- | --- | --- |
| Complete generation after a kill | Yes | Yes | Yes | Yes | Yes |
| Readable after a kill without a writer | Yes | Yes | **No** | Yes | Yes |
| Second writer | Error after the timeout | Error after the timeout | Error after the timeout | **Waits without limit** | Error after the timeout |
| Index size after a reader holds one snapshot for 200 commits | 1.3 GB, then 16 MB after close | 13 MB | **2.2 GB, stays** | **2.0 GB, stays** | 10 MB |
| Read-only directory | Yes, if the WAL files are kept | Yes | Yes | **No** | Yes |
| Read-only mount, snapshot held while a writer commits | Correct | Correct | Correct | **Unreadable** | Correct |

**SQLite is not the fastest.** At 50,000 files LMDB updates in a third to two thirds of the time, and redb is quicker for small edits. Both have a failure in this table that a user would hit. The copied and flat files have none, but each edit costs 0.5 s and 5 s at that size. SQLite in WAL mode avoids both problems, and a one-file update takes 31 ms.

With eight reader processes and one writer at 10,000 files, no store returned an error or a mixed generation (observed). The worst reader's p95 was 0.11 ms for SQLite with `NORMAL`. The spike also killed the writer 390 to 513 times per store beside a live reader, and the reader never saw an error, a mixed generation or an empty index. ZEXP-12 found that a CodeGraph rebuild can fail that check: a kill or a competing reader left an empty index, and the query exited 0 with no results.

### Settings that matter

- **SQLite 3.51.3 or later.** Versions 3.7.0 to 3.51.2 can corrupt a WAL database when a checkpoint races a write ([documented](https://www.sqlite.org/wal.html), with backports in 3.44.6 and 3.50.7). The spike bundles 3.55.0. Bundle SQLite and refuse to run against an older one.
- **`synchronous=NORMAL`.** A power cut may lose the last commits but should not corrupt the file ([documented](https://www.sqlite.org/pragma.html#pragma_synchronous)). The index can be rebuilt, so that is a fair trade.
- **Keep the WAL files on close** (`SQLITE_FCNTL_PERSIST_WAL`). Without them, a process that may not write to the directory cannot open the index after the writer exits (observed).
- **Never open the live file with `immutable=1`.** Four readers that did so, opening the file afresh for each query while a writer committed, got 1,226 errors and 142 mixed generations in 69,157 queries (observed).
- **Never hold a snapshot between requests.** The time limit on a query also bounds WAL growth.
- **Check that `PRAGMA journal_mode=WAL` returns `wal`.** WAL needs shared memory between processes on one machine (documented), so refuse network file systems with a clear error. They are untested here.

## Generations and publication

A write transaction replaces the facts of the changed files, rebinds the affected references and sets the generation, then commits. A reader opens a read transaction and reads the generation first. Everything in that query then comes from one generation, and other processes see the new one at their next query.

- **First build.** It is one transaction. If it is interrupted, the file has no generation and a query reports "no index". It must not report an empty answer (EXP-COV-003).
- **New schema, parser version or configuration.** Their digest is part of the file name, `index-<digest>.db`. The old index keeps serving until the new one commits, and two zexplore versions do not fight over one file. Old files are deleted later, on a best-effort basis.
- **Two writers.** The second waits up to a limit, then returns a "locked, retry" error. It never waits without limit (EXP-PLAT-004).
- **Export.** `VACUUM INTO` writes a temporary file, which is synced and renamed to a new name, `gen-<n>.db`. Consumers take the highest number and open it with `immutable=1`, which is safe because nobody writes that file again.

### Windows

Tested on Windows Server 2025 with NTFS, on a hosted x86-64 runner (observed):

| What holds the target open | Rename over it | Delete it |
| --- | --- | --- |
| SQLite or LMDB | **Refused**, access denied | **Refused**, in use |
| redb, a memory map or `std::fs::File` | Allowed | Allowed |

Linux and macOS allowed all of these. So a design that swaps in a new SQLite file fails on Windows whenever a reader is open. This design never does that: a commit changes the file in place, and an export or a new configuration gets a new name. Deleting an old file may fail while a reader holds it, so ignore the failure and try again later.

On all four targets a reader kept its snapshot through 200 commits, a killed writer left a complete generation, and a second SQLite writer got "database is locked" after two to three seconds. The wait was set to two seconds.

Opening the index from a read-only directory is not tested on Windows.

### Sandboxes and read-only mounts

A sandbox that loses its scratch storage needs a prepared index. Results through a read-only bind mount with four reader processes, on Linux (observed):

| Store | Files it needs | While a writer outside publishes |
| --- | --- | --- |
| Exported SQLite file, `immutable=1` | The one file. No lock, journal or shared memory. | Correct. Mount the directory, not the file, to see newer exports. |
| Live SQLite WAL | `-wal` and `-shm` must already exist | Correct, also after the writer was killed |
| redb | Its file | Correct, but refuses to open after a writer was killed |
| LMDB | Its file. It cannot register the reader. | Not safe. A held snapshot became unreadable in 5 of 5 tries. |
| Flat file | The one file | Correct |

**Give sandboxes the exported file.** The live WAL file worked only because both sides shared one kernel. With gVisor or a microVM the shared memory may not be shared, and that is unknown. Exporting a 10,000-file index took 304 ms at the median (10 samples, slowest 1.5 s) and produced 115 MiB, so export when a sandbox starts or after a quiet period, not after every edit. A sandbox cannot update this copy. If its files differ from the snapshot, it must return partial results and name the stale files.

## Snapshot and file identity

**Snapshot ID.** Extend the tree digest from the [graph semantics](https://github.com/zestfuldevelopment/zexplore/pull/2) draft (ZEXP-9), which is SHA-256 over the sorted file digests and paths. That draft leaves working trees undecided. This record proposes:

- Hash the bytes on disk, including changed and untracked files that are not ignored. EXP-PLAT-003 requires line ranges to match the exact indexed bytes. LF and CRLF checkouts of one commit therefore have different snapshot IDs.
- List what was not hashed, such as links, submodules and unreadable files, and include link targets and submodule commits in the digest.
- Put a version number in the digest input.

Every result returns this digest, a configuration digest, the base revision and whether the tree has uncommitted changes (EXP-FRESH-002). The configuration digest covers parser versions, language settings and ignore rules. The generation number is a local counter and never appears in a citation.

**File identity** (EXP-PLAT-002)

- The identity is the repository-relative path with `/` separators, spelled as the directory listing or Git gives it. Store it as bytes. Do not fold case or normalize Unicode.
- Store a second key, normalized and lowercased, only to find collisions. Two identities with the same key are both kept and reported as a collision. If the file system can hold only one of them, index the bytes that exist and report the other as unavailable.
- Do not follow symbolic links or junctions out of the repository.
- The spike stores a case pair and two Unicode spellings of one name as separate files in every store (observed). It uses text paths. The tests passed on case-insensitive disks (APFS and NTFS), but they only store the names. Walking such a disk is untested, and so are paths that are not valid Unicode. The ZEXP-9 draft does not support those, so report them as skipped files.

**Symbol identity.** Hash the path, the qualified name and a counter for duplicates. Moving a function within its file then keeps its identity, so edits that only move lines do not touch other files. Order results by path and line, never by an internal number. The spike returns the same truncated results from incremental and clean builds this way (EXP-DET-001).

## Updates and invalidation

**Facts** come from one file and depend only on its bytes and the parser configuration. Each file row keeps its digest, so an unchanged file is never parsed again (EXP-PERF-002). **Bindings** connect a reference to a definition and can change when another file changes.

1. Replace the facts of the changed and deleted files.
2. Compare the old and new definitions of those files. Every lookup key that gained or lost a definition is dirty.
3. Rebind each reference that looked up a dirty key, **including references that found nothing before**.
4. Commit.

The spike applied 39 generations of edits, renames, deletions and additions to every store. After each one the facts matched a clean build (observed, EXP-DET-002). Its lookup rule is one step. A real resolver follows imports and re-exports, so each binding must record every key it consulted along the way. Glob imports consult the whole export list of a module.

Files such as `Cargo.toml`, `tsconfig.json`, `package.json` and `__init__.py` change how names resolve. Treat a change to one as dirtying every binding in its package. If the affected set cannot be bounded, rebuild.

**Completeness needs data too.** The ZEXP-9 draft allows a "no callers" answer only if every file parsed and no unresolved site could reach the symbol. So store the status of each file, including skipped files and parse errors, and keep unresolved references as rows with the key they looked up.

**Checks for ZE-M1:** the comparison with a clean build runs as a test on every fixture, and `zexplore` offers a command that does the same on a real index.

## Uncommitted changes

EXP-FRESH-003 is planned for ZE-M4, but agents edit files throughout a session. An index of the last commit would give wrong lines after the first edit, and ZE-M2 is the first standalone release.

Noticing edits is cheap. For 10,000 files on this host, walking the tree and reading metadata took 9.6 ms at the median and 11.4 ms at p95 (30 samples). Reading and hashing every file took 63 ms and 73 ms. The files were in the page cache.

**ZE-M1 must:**

- Index the bytes in the worktree, including untracked files that are not ignored. Each worktree has its own database, so no overlay is needed.
- Check metadata before each query, and hash any file whose size, times or file ID changed. Also hash a file modified at or after the last check, because timestamps can be too coarse to show a second edit.
- Update first if few files changed. Otherwise answer from the old generation, mark the result partial and name the stale files.
- Check the file's digest again before quoting lines from it. On a mismatch, update and retry once, then return partial. The index stores digests and no source text.

**ZE-M2 must** run the same check on every MCP request. A file watcher may make it faster but cannot replace it, because watchers can drop events.

**ZE-M4 keeps** what is really about sharing: one base index for several worktrees, private overlays and their cache keys.

**Proposed requirement change, for John through ZEXP-18.** Add an ID at ZE-M1: *"Answer from the current bytes of the active worktree, including new, changed and deleted files, or name the files that are stale."* Leave EXP-FRESH-003 at ZE-M4 for overlays on a shared base. The cost of not doing this is a ZE-M2 release that is wrong whenever the user has edited something.

## Compiler-derived data

SCIP data sits beside syntactic data and never overwrites it.

- **Layers.** Each import is a layer with its producer, version, configuration digest, the snapshot it was made from and its coverage. An edge row names its layer. If two layers describe the same site, both rows stay and the query returns both classes.
- **The class is worked out when a query runs.** The layer stores what the producer claimed. A query returns `compiler_confirmed` only if the layer's snapshot and configuration equal the current ones. Otherwise the edge is at most `inferred`, following the rule in the ZEXP-9 draft. Edges at sites in changed files are left out, because their lines are wrong. This is one comparison per layer and one per file, with no rewriting.
- **An edit anywhere therefore downgrades the whole layer.** That is strict, and it means compiler evidence is rarely current while an agent is editing. ZE-M2 should show it as extra evidence and should not depend on it.
- **zexplore reads SCIP files and never runs a producer.** explore-parsers observed rust-analyzer's SCIP command running a build script and a procedural macro from the repository (ZEXP-13, not merged yet). That would break EXP-PRIV-001.
- **The importer must be told which snapshot the data describes.** As explore-parsers understands the format, SCIP carries no source digest. Without one, import the data as `inferred`.

## Rejected options

| Option | Why not | What would change this |
| --- | --- | --- |
| One SQLite file per generation as the working index | Copies the whole file for each edit, so the cost grows with the repository | A file system with cheap copies on every target. Kept as the export format. |
| redb 5.0.1 | Refuses readers after a crash until a writer opens the file. The file does not shrink. Its multi-process mode is recent. | Read-only recovery, and a reason to avoid C code |
| LMDB (heed 0.23.1) | Unsafe through a read-only mount while a writer runs. A second writer waits without limit. | Dropping the sandbox requirement. It has the fastest updates. |
| Hand-written flat file | Rewrites everything for each edit, and we would own a file format | Query time becoming a problem, or shared bases that never change. The spike's update is simple and could be made faster. |
| Not measured: RocksDB and fjall | Log-structured stores suit heavy writes, which this is not | Sustained indexing of very large repositories |
| Not measured: DuckDB | Built for scans, while these queries are short lookups | Analytical questions over whole graphs |

**Reopen the decision** if the pinned corpus shows a warm median near 100 ms, if updates after a typical edit exceed about a second, or if the parser evidence needs a data model this one cannot hold.

## Limits of the evidence

- **Synthetic graphs.** 20 definitions and 100 references per file, with a skewed choice of targets. Repeat with real facts once a parser exists.
- **The binding rule is a stand-in**, so update costs show storage work, not resolver work. Parsing is excluded.
- **SQLite's row in the read-only mount table** needs the WAL files to exist, and the spike keeps them.
- **Killing a process is not a power cut.** Behaviour after power loss is unknown.
- **The host was shared**, and its load average ranged from 9 to 35 during the timings. Compare the stores with each other and do not treat the numbers as a baseline.
- **Row IDs are random 64-bit hashes in every store.** They spread writes over many pages, about 6 MB of WAL per 10-file commit at 1,000 files. Try small sequential IDs in ZE-M1.
- **Slow updates have few samples.** Where a cell shows fewer than 20, treat p95 as the slowest value seen.
- **Hosted runners** give behaviour only. Their timings were not used. The Windows size for `sqlite-normal` with a held snapshot, 21 MB against 1.3 GB elsewhere, is unexplained and not relied on.

## Evidence

| What | Where | Code |
| --- | --- | --- |
| Timings, readers beside a writer, worktree scan | [`S`, `M`, `L`, `concurrent`, `scan`](../../spikes/storage/results) | `bb2536b` |
| Kills, contention, held snapshots, read-only mounts, export, `M-immutable` | [`checks`, `read-only-mount`, `export`](../../spikes/storage/results) | `e15f423` |
| Windows, macOS and both Linux targets | [`native-*`](../../spikes/storage/results), copied from [run 51160526875](https://github.com/zestfuldevelopment/zexplore/actions/runs/51160526875) | `98f04b1` on `zexp-14-native-spike` |

**Host for the local results:** Linux 7.0 ARM64 (Ubuntu 24.04), 10 Cortex-X925 and 10 Cortex-A725 cores, 121 GiB of memory, ext4 on NVMe, Rust 1.100.1. Timings were pinned to the X925 cores, except the readers beside a writer. **Stores:** SQLite 3.55.0 through rusqlite 0.44.0, redb 5.0.1, LMDB through heed 0.23.1. The [spike README](../../spikes/storage/README.md) lists the commands.
