# 0001 · Index storage and generations

**Status: accepted by the project owner on 2026-12-22.** It rests on this record and on two evaluations: [parsers and SCIP](../evaluation/tree-sitter-scip.md) (ZEXP-13) and [SpannerCG and CodeGraph](../evaluation/spannercg-codegraph.md) (ZEXP-12). Acceptance is a decision and not a test result, so the limits and the reasons to reopen it below still apply. Written under ZEXP-14, updated under ZEXP-39 and ZEXP-49.

It covers EXP-FRESH-001, 002, 004 and 005, EXP-PERF-001 and 002, EXP-RES-001, EXP-DET-001 and 002, EXP-EVAL-003, and EXP-PLAT-002, 004 and 006. No verification matrix entry changes: the measurements come from a [spike](../../spikes/storage) on synthetic graphs.

Claims are marked **observed** (this spike), **documented** (by a vendor, not tested here) or **unknown**.

## Decision

1. **Store the index in SQLite, in WAL mode, one database per worktree.** Publish each generation as one transaction.
2. **Never replace or rename an index file that has a published name.** A new format, parser, launch setting or grant gets a new file name.
3. **Export a finished single-file copy for read-only consumers** such as sandboxes, and later for the shared bases in ZE-M4.
4. **Identify a snapshot by its content**, not by its revision or generation number.
5. **Keep what a file says apart from what it resolves to**, and rebind by lookup key when a dependency changes.
6. **Index uncommitted edits from ZE-M1**, as EXP-FRESH-004 requires (see [Uncommitted changes](#uncommitted-changes)).

## Why SQLite

Query speed does not decide this. At 50,000 files every store finds the callers of a symbol in under 5 ms at the median, and the slowest p95 for any query is 28 ms. That p95 comes from names shared by thousands of definitions.

**The 100 ms target of EXP-PERF-001 is still unproven.** Its [corpus](../verification-matrix.md#performance-reference) is declared: nine pinned repositories, each of which must meet the target. The largest, django, has 2,943 Python files. The spike used larger graphs, but synthetic ones, and timed only the store. It did not run any of the nine repositories, a real parser, or the CLI and MCP layers.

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
| Second writer, index already open | Error after 2 s, as set | Error after 2 s | Error after 2 s | **Waited 6 s**, until the first finished | Error after 2 s |
| Second writer, opening the index | Error after 2 s | Error after 2 s | **Waited 6 s** | **Waited 6 s** | Error after 2 s |
| Index size after a reader holds one snapshot for 200 commits | 1.3 GB, then 16 MB after close | 13 MB | **2.2 GB, stays** | **2.0 GB, stays** | 10 MB |
| Read-only directory | Yes, if the WAL files are kept | Yes | Yes | **No** | Yes |
| Reader beside a running writer, on Windows | Correct | Correct | Correct | **Reader crashed** | Correct |
| Live read-only mount, snapshot held while a writer commits | Correct | Correct | Correct | **Unreadable** | Correct |

**SQLite is not the fastest.** At 50,000 files LMDB updates in a third to two thirds of the time, and redb is quicker for small edits. SQLite is preferred because of how the others behave when processes share an index:

- **redb** refuses every reader after a crash until a writer has repaired the file.
- **LMDB and redb** miss the bounded wait that EXP-PLAT-004 asks for. The holder in the test released after 6 seconds, so 6 seconds is what was observed. LMDB's source has no timeout: it takes the write lock with `pthread_mutex_lock`, or `WaitForSingleObject(…, INFINITE)` on Windows ([`mdb.c`](https://github.com/LMDB/lmdb/blob/mdb.master/libraries/liblmdb/mdb.c), `LOCK_MUTEX0`). An application could add its own lock around either store.
- **LMDB readers crash on Windows.** Beside a writer that was never killed, both read-only readers ended with an access violation (`0xc0000005`) while the file grew from 3 MB to 105 MB (observed). The likely cause, read in the source and not proven, is that a read-only open on Windows maps only the size the file has at that moment (`mdb_env_map`). Opening readers with write access might avoid it. That is untested, and a sandbox could not do it.
- **LMDB** is also unsafe through a live read-only mount. That matters only if a sandbox reads the live index. It would not affect an exported copy.
- **The copied and flat files** have none of these problems, but each edit costs 0.5 s and 5 s at 50,000 files. SQLite in WAL mode takes 31 ms.

**Readers beside a writer**, on the local Linux host (observed). With eight reader processes and one writer at 10,000 files, no store returned an error or a mixed generation, and the writer finished. The worst reader's p95 was 0.28 ms for SQLite. In a second test the writer was killed 179 to 491 times per store beside one live reader. The reader checked two canary rows and one sampled caller query per snapshot, not every row, and found no error or mixed generation. After the last kill, every row matched the oracle.

**Using SQLite is not enough.** CodeGraph 1.6.7 also stores its graph in SQLite, and its rebuild is not atomic ([observed by ZEXP-12](../evaluation/spannercg-codegraph.md#rebuild-and-publication)). With a reader running, 1 of 10 rebuilds failed and left an empty index. After a kill in the first 600 ms, the next query found nothing and exited 0 without a warning. After a later kill, about half the edges were missing. The safety here comes from publishing each generation in one transaction, and from never reporting an unpublished index as an empty answer.

### Settings that matter

- **SQLite 3.51.3 or later.** Versions 3.7.0 to 3.51.2 can corrupt a WAL database when a checkpoint races a write ([documented](https://www.sqlite.org/wal.html), with backports in 3.44.6 and 3.50.7). The spike bundles 3.55.0. Bundle SQLite and refuse to run against an older one.
- **`synchronous=NORMAL`.** A power cut may lose the last commits but should not corrupt the file ([documented](https://www.sqlite.org/pragma.html#pragma_synchronous)). The index can be rebuilt, so that is a fair trade.
- **Keep the WAL files on close** (`SQLITE_FCNTL_PERSIST_WAL`). Without them, a process that may not write to the directory cannot open the index after the writer exits (observed).
- **Never open the live file with `immutable=1`.** Four readers that did so, opening the file afresh for each query while a writer committed, got 612 errors and 38 mixed generations in 20,199 queries (observed).
- **Never hold a snapshot between requests.** The time limit on a query also bounds WAL growth.
- **Check that `PRAGMA journal_mode=WAL` returns `wal`.** WAL needs shared memory between processes on one machine (documented), so refuse network file systems with a clear error. They are untested here.

## Generations and publication

A write transaction replaces the facts of the changed files, rebinds the affected references and sets the generation, then commits. A reader opens a read transaction and reads the generation first. Everything in that query then comes from one generation, and other processes see the new one at their next query.

- **First build.** It is one transaction. If it is interrupted, the file has no generation and a query reports "no index". It must not report an empty answer (EXP-COV-003). Report "no index" only after checking that the schema is empty. Any other failure to read is damage or refusal and needs its own error.
- **New parser version, launch setting or grant.** Their digest is part of the file name. **Changed on 2026-12-23, confirmed by the project owner that day:** this first said "configuration", which also covers files such as `.gitignore` and `tsconfig.json`. A change to one of those is an ordinary update of the same index, with a new [configuration digest](../architecture.md#index-format-version) in the new generation.
  - **Same grant and same ignore rules from the launcher:** the old index may serve until the new one commits, once it stores which producer and version made its claims. ZE-M1 does not store that, and the claims would pass for those of the running program (EXP-ACC-006). So [no old index serves yet](../architecture.md#one-index-for-each-grant) and there is no index until the new one is built. ZE-M1 deletes no old file. A later version may delete one of its own format version, but only while it holds the exclusive [lock](#lock-file) and in the [order for cleanup](../architecture.md#cleaning-up-old-indexes).
  - **Another grant or other ignore rules from the launcher:** the old index [never serves](../architecture.md#one-index-for-each-grant) and is not deleted automatically, in a later version either. Build one for the new grant and rules, or use the fallback.
- **Two writers.** The second waits up to a limit, then returns a "locked, retry" error. It never waits without limit (EXP-PLAT-004).
- **Export.** `VACUUM INTO` writes a temporary file, which is synced and renamed to a new name, `gen-<n>.db`. Consumers take the highest number and open it with `immutable=1`, which is safe because nobody writes that file again.

### Format version

- **Where it is.** The format version is a whole number, raised by any change to the tables or their meaning, to the header or to the lock file. A change to the stored facts of a file alone does not raise it. Only the updater reads them, and the digest in the name covers the code that makes them. It is in the file name, `index-v<format>-<digest>.db`, so two versions normally never open the same file. The first 32 digits of the digest stand for the grant and the launcher's ignore rules, and the last 32 for the rest, such as parser versions. So a name alone shows whether an older index was built for the same access, and no index of another grant is opened to find out. A reader opens only an index with its own full digest. It is also in the SQLite header: `user_version` holds the number and `application_id` marks the file as zexplore's.
- **Creating a file.** Set both fields in one transaction, then switch to WAL, then build the index. In that order the main file's header is right even while later commits are only in the WAL file. Stamped after the switch, the header still read 0 (observed). The number never changes afterwards.
- **Before anything is written.** Read the two fields from the first 100 bytes, without opening the file through SQLite, because opening a database for writing can change it. Reading them changed no file, and `VACUUM INTO` copied both fields to the export (observed). A writer checks again inside its write transaction.
- **Unknown version or marker.** Leave the file untouched and build beside it. A file that is not empty and has no version counts as unknown, even if an interrupted build made it. If the name itself is taken by such a file, add `-2`, `-3` and so on. Look for the index under all of these names before using a free one, because the file that was in the way may be gone later. **Known limit:** two first builds at the same moment can leave two indexes, if a file that is in the way disappears between their searches. No answer becomes wrong, because writers use the first one, and readers do too as soon as it is published. It costs one extra build and some disk space, so there is no extra lock for it. Never overwrite, migrate or delete a file with another format version, because another zexplore may be using it. The cost is disk space, so list such files with their `-wal`, `-shm` and `-journal` companions and let the user remove them. Only a caller granted the whole repository gets the list, because the sizes hint at hidden content.
- **Cannot write.** If there is no file with a known version and none can be built, report the index as unusable and give the version found. Never report an empty answer (EXP-COV-003). The same applies to an exported file in a sandbox.

An empty file with zexplore's own name is a creation that was interrupted, and may be filled. The spike does not implement these rules. ZE-M1 needs a test in which two format versions share a directory.

### Lock file

**Accepted by the project owner on 2026-12-22** with the [cleanup rules](../architecture.md#cleaning-up-old-indexes) (EXP-RES-006). SQLite's own locks do not show that a process has an index open between two queries. A lock file does.

- **Name.** The index's full file name with `.lock` added, for example `index-v<format>-<digest>.db.lock`. It is empty, and nobody writes to it or reads its contents. Windows refuses to read a file that is locked exclusively (observed).
- **Release.** On Linux the lock can last up to about 1 ms after its user has closed it (observed), if that program is starting another process at that moment. The new process has a copy of every open file until its own program runs. Cleanup then finds the index in use and leaves it, which is safe.
- **How it is locked.** The whole file, with Rust's `File::try_lock_shared` by whoever uses the index and `File::try_lock` by whoever removes it. **Neither the name nor the way of locking may ever change,** because every later version relies on both.
- **Order.** Create the lock file, take the shared lock, look for the index again, then open it. The index may have been removed during the wait. Close the index before releasing the lock. What a process sees before it has the lock is only a hint: on Windows, opening a file that is just being removed fails with "access denied" (observed).
- **Waiting.** At most two seconds, then a "locked, try again" error.
- **Last use.** The modification time of the lock file, moved forward at most once a day and never backwards.
- **Read-only location.** Take the lock if the file exists. Create and record nothing.

**Why it is needed (observed).** The spike's [`removal-race`](../../spikes/storage/README.md#removing-an-index-that-others-may-open) kept opening an index while another process removed it. On five hosts there were 7,018 removals with the lock and no fault. Without it, 6,906 removals gave 880 errors and 796 answers from an older generation. The race was widened on purpose, so these counts are not failure rates.

**Unknown.** Power loss during a removal, network file systems, and a lock seen from a sandbox with its own kernel.

### Windows

Tested on Windows Server 2025 with NTFS, on a hosted x86-64 runner (observed):

| What holds the target open | Rename over it | Delete it |
| --- | --- | --- |
| SQLite or LMDB | **Refused**, access denied | **Refused**, in use |
| redb, a memory map or `std::fs::File` | Allowed | Allowed |

Linux and macOS allowed all of these. So a design that swaps in a new SQLite file fails on Windows whenever a reader is open. This design never does that: a commit changes the file in place, and an export, a new launch setting or a new grant gets a new name. Deleting an old file may fail while a reader holds it, so ignore the failure and try again later. Since the lock file, whoever deletes one must hold the exclusive lock first.

All four targets passed the corrected checks, with one known failure: the LMDB reader crash on Windows described [above](#why-sqlite). On each target (observed, [run 51177851379](https://github.com/zestfuldevelopment/zexplore/actions/runs/51177851379)):

- 200 kills per store left the last published generation or the one in flight, with every row matching the oracle, or a confirmed unpublished index on a first build.
- SQLite was killed 98 to 559 times beside a live reader, across its three variants, with no error or mixed generation in the queries that the reader sampled.
- A reader kept its snapshot through 200 commits.
- A second SQLite WAL writer got "database is locked" after 2 to 3.1 seconds. The wait was set to 2 seconds.

Opening the index from a read-only directory is not tested on Windows.

### Sandboxes and read-only mounts

A sandbox that loses its scratch storage needs a prepared index. These results are for a **live** index that a writer outside the mount keeps changing, except for the first row. They used a read-only bind mount and four reader processes on Linux (observed):

| Store | Files it needs | While a writer outside publishes |
| --- | --- | --- |
| Exported SQLite file, `immutable=1` (fits EXP-PLAT-006) | The one file. No lock, journal or shared memory. | Correct. Mount the directory, not the file, to see newer exports. |
| Live SQLite WAL | `-wal` and `-shm` must already exist | Correct, also after the writer was killed |
| redb | Its file | Correct, but refuses to open after a writer was killed |
| LMDB | Its file. It skips its lock file on a read-only file system, so the writer cannot see the reader. | Not safe. A held snapshot became unreadable in [5 of 5 recorded trials](../../spikes/storage/results/read-only-mount-linux-arm64.txt). Short queries failed now and then. In the main log, one of 222,897 queries failed with one environment kept open. With a fresh open per query, one query failed and one of four readers stopped on `MDB_CORRUPTED`. [Six repeats](../../spikes/storage/results/read-only-mount-lmdb-live-repeats.txt) of the first case had no failures. |
| Flat file | The one file | Correct |

**Give sandboxes the exported file.** The live WAL file worked only because both sides shared one kernel. With gVisor or a microVM the shared memory may not be shared, and that is unknown. Exporting a 10,000-file index took 304 ms at the median (10 samples, slowest 1.5 s) and produced 115 MiB, so export when a sandbox starts or after a quiet period, not after every edit. A sandbox cannot update this copy. If its files differ from the snapshot, it must return partial results and name the stale files.

## Snapshot and file identity

**Snapshot identity** is defined in the [architecture](../architecture.md#snapshot-identity) (EXP-FRESH-005). For the store it means:

- Keep one row per path with its kind (file, link, submodule or unread) and its digest. The `zexplore-worktree-1` digest can then be computed for any authorized scope without reading the files again.
- Compute it for the authorized scope, which a request can narrow. **Changed on 2026-12-23, confirmed by the project owner that day:** this record first said that one index can serve callers with different grants. Now [each grant has its own index](../architecture.md#one-index-for-each-grant), because the resolver would otherwise use withheld files to find targets.
- Keep the base revision, tree ID and object format apart from the digest, because only a caller granted the whole repository may see them.
- An export holds only what its consumer's grant covers. Otherwise the withheld rows are readable in the file. `VACUUM INTO` copies the whole index, so export the one that was built for that grant.

The generation number is a local counter and never appears in a citation.

**File identity** (EXP-PLAT-002)

- The identity is the repository-relative path with `/` separators, spelled as the directory listing or Git gives it. Store it as bytes. Do not fold case or normalize Unicode.
- Store a second key, normalized and lowercased, only to find collisions. Two identities with the same key are both kept and reported as a collision. If the file system can hold only one of them, index the bytes that exist and report the other as unavailable.
- Do not follow symbolic links or junctions out of the repository.
- The spike stores a case pair and two Unicode spellings of one name as separate files in every store (observed). It uses text paths. The tests passed on case-insensitive disks (APFS and NTFS), but they only store the names. Walking such a disk is untested, and so are paths that are not valid Unicode. The graph semantics do not support those, so report them as skipped files.

**Symbol identity.** Hash the path, the qualified name and a counter for duplicates. Moving a function within its file then keeps its identity, so edits that only move lines do not touch other files. Order results by path and line, never by an internal number. The spike returns the same truncated results from incremental and clean builds this way (EXP-DET-001).

## Updates and invalidation

**Facts** come from one file and depend only on its bytes and the parser configuration. Each file row keeps its digest, so an unchanged file is never parsed again (EXP-PERF-002). **Bindings** connect a reference to a definition and can change when another file changes.

1. Replace the facts of the changed and deleted files.
2. Compare what each lookup key meant before and after. A key is dirty if its set of definitions **or the target of an alias** changed, even when the names a file offers stay the same.
3. A key that leads to a dirty key through a re-export is dirty too. Follow the chain and stop at cycles.
4. Rebind each reference that looked up a dirty key, **including references that found nothing before**.
5. Commit.

Pointing a re-export from `a::run` to `b::run` shows why the names alone are not enough. The re-export keeps its name and the importer is not edited, but its call now reaches another function. The spike tests this through a chain of two re-exports, with a missing target, a cycle and an ambiguous pair. It also applies 39 generations of random edits, renames, deletions, additions and retargeted re-exports. After each one, every store matched a clean build (observed, EXP-FRESH-001 and EXP-DET-002). Both tests fail if step 3 and the alias target are left out.

A real resolver has more rules, so each binding must record every key it consulted along the way. Glob imports consult the whole export list of a module. Bound every walk over names from source. An early resolver in the parser spike overflowed its stack on 2 of the 9 pinned repositories, on cycles of glob imports. Bounding the walk fixed it ([observed by ZEXP-13](../evaluation/tree-sitter-scip.md#defects-found-by-running-on-real-repositories)).

**Rebinding only what changed is not yet shown with a real resolver.** The ZEXP-13 resolver works on the whole project. On django, parsing and extracting every file on one thread took 2.4 s (median of 5 runs), and one resolution pass took 0.8 s (a single run). The [host was heavily loaded](../evaluation/tree-sitter-scip.md#tree-sitter-cost), so read both as orders of magnitude. ZE-M1 may start by resolving everything after each edit and storing only the bindings that differ. The clean-build comparison applies either way.

**What ZE-M1 does.** An update parses only the changed files and writes only the rows that differ. It still **computes** every reference again, in every file. So "rebind by lookup key" in point 5 holds for what is written and not yet for what is computed. The resolver records the keys, and nothing uses them so far. A key that is missing would give a wrong answer without any sign, so resolving less needs its own proof first.

Files such as `Cargo.toml`, `tsconfig.json`, `package.json` and `__init__.py` change how names resolve. Treat a change to one as dirtying every binding in its package. If the affected set cannot be bounded, rebuild.

**Completeness needs data too.** The graph semantics allow a "no callers" answer only if every file parsed and no unresolved site could reach the symbol. So store the status of each file, including skipped files and parse errors, and keep unresolved references as rows with the key they looked up and the reason. Also store, for each file, how many **possible** calls its macro arguments hold. This is a heuristic: the parser spike counts a name followed by parentheses, so `stringify!(f())` counts as one although nothing calls `f`. The count is not a number of real calls, and zero does not prove that the file is complete.

**Checks for ZE-M1:** the comparison with a clean build runs as a test on every fixture, and `zexplore` offers a command that does the same on a real index.

## Uncommitted changes

EXP-FRESH-004 requires answers from the current bytes of one worktree at ZE-M1, or a partial result that names the known stale files and says whether that list is complete. Agents edit files throughout a session, so an index of the last commit would give wrong lines after the first edit.

Noticing edits is cheap. For 10,000 files on this host, walking the tree and reading metadata took 9.6 ms at the median and 11.4 ms at p95 (30 samples). Reading and hashing every file took 63 ms and 73 ms. The files were in the page cache.

**ZE-M1 must:**

- Index the bytes in the worktree, including untracked files that are not ignored. Each worktree has its own database, so no overlay is needed.
- Check metadata before each query, and hash any file whose size, times or file ID changed. Also hash a file modified at or after the last check, because timestamps can be too coarse to show a second edit.
- Update first if few files changed. Otherwise answer from the old generation, mark the result partial, name the known stale files and say whether the list is complete. It is complete only if the check covered every file in scope.
- Check the file's digest again before quoting lines from it. On a mismatch, update and retry once, then return partial. The index stores digests and no source text.

**ZE-M2 must** run the same check on every MCP request. A file watcher may make it faster but cannot replace it, because watchers can drop events.

**ZE-M2 also adds** a bounded search as a separate result when the index is missing, locked or stale (EXP-FRESH-006). The index never mixes such matches into its own rows.

**EXP-FRESH-003 stays at ZE-M4.** It covers what is really about sharing: one base index for several worktrees, private overlays and their cache keys.

## Compiler-derived data

SCIP data sits beside syntactic data and never overwrites it.

- **Layers.** Each import is a layer with its producer, version, configuration digest, the snapshot it was made from and its coverage. An edge row names its layer. If two layers describe the same site, both rows stay and the query returns both classes.
- **The class is worked out when a query runs.** The layer stores what the producer claimed. A query returns `compiler_confirmed` only if the layer's snapshot and configuration equal the current ones. Otherwise the edge is at most `inferred`, following the graph semantics. This is one comparison per layer, with no rewriting.
- **A stale edge must be checked at both ends before it is returned.** An unchanged caller can still name a definition that was deleted or renamed. Return the edge only if the file at the site is unchanged and the target resolves to a definition in the selected snapshot. Cite the target's lines from that snapshot, never from the layer. Otherwise leave the edge out, mark the result partial and give the reason (EXP-FRESH-001, EXP-EVD-001).
- **An edit anywhere therefore downgrades the whole layer.** That is strict, and it means compiler evidence is rarely current while an agent is editing. ZE-M2 should show it as extra evidence and should not depend on it.
- **zexplore reads SCIP files and never runs a producer.** By default, rust-analyzer's `scip` command ran a build script and a procedural macro from the repository ([observed by ZEXP-13](../evaluation/tree-sitter-scip.md#project-code-execution-exp-priv-001)). That would break EXP-PRIV-001 and 004.
- **The importer must be told which snapshot the data describes.** The SCIP schema has no digest per document, and the producers tested embedded no source text (ZEXP-13). Without a record of the producer's inputs, import the data as `inferred`.
- **The producer can be wrong or silent.** At 4,030 call sites in django, scip-python's target was `DateTimeField` while the site names another class from the same module. ZEXP-13 did not resolve each site independently. All three producers also exited 0 with a dependency missing. So every edge must lead back to its producer and version through its layer, and the layer must list the source files it does not cover.
- **Ranges can span lines.** ZEXP-13 counted 710 such ranges in tokio's index and skipped them. Check both ends of a range against the source before storing it, or skip it, count it and report the gap.
- **Normalize paths on import.** On Windows, rust-analyzer and scip-typescript wrote backslashes, although the SCIP schema requires `/` (ZEXP-13). Convert them only for a file known to come from Windows, before any path check. That conversion is not tested. Elsewhere a backslash can be part of a name, so reject the document and list it as not covered.

## Rejected options

| Option | Why not | What would change this |
| --- | --- | --- |
| One SQLite file per generation as the working index | Copies the whole file for each edit, so the cost grows with the repository | A file system with cheap copies on every target. Kept as the export format. |
| redb 5.0.1 | Refuses readers after a crash until a writer opens the file. Opening it waits for another writer. The file did not shrink. Its multi-process mode is recent. | Read-only recovery and a bounded open, and a reason to avoid C code |
| LMDB (heed 0.23.1) | Read-only readers crash on Windows beside a writer. A second writer waits with no timeout. The file did not shrink. Unsafe through a live read-only mount. | Update speed becoming the main problem, and a fix for the Windows crash. We would add our own write lock and give sandboxes only exported copies. |
| Hand-written flat file | Rewrites everything for each edit, and we would own a file format | Query time becoming a problem, or shared bases that never change. The spike's update is simple and could be made faster. |
| Not measured: RocksDB and fjall | Log-structured stores suit heavy writes, which this is not | Sustained indexing of very large repositories |
| Not measured: DuckDB | Built for scans, while these queries are short lookups | Analytical questions over whole graphs |

**Reopen the decision** if any of these happens:

- On one of the nine pinned repositories, storage takes a large part of a warm median near or above 100 ms.
- Storing a typical edit takes more than about a second, not counting parsing and resolution.
- A power cut or a supported file system damages a published generation.
- The ZE-M1 resolver needs data that these tables cannot hold. The merged parser evidence does not: unresolved sites with reasons, status and heuristic counts for each file, and a producer for each edge all fit as rows.

## Comparison rubric

EXP-EVAL-003 asks for every option on every criterion in the [rubric](../milestones.md#comparison-rubric). SQLite here is the WAL design with its export. *O* is observed in this spike, *S* is read from source or licence files, and unknown means not tested. The last column stands for three options, and each "unknown" there applies to all three.

| Criterion | SQLite, WAL (chosen) | SQLite file per generation | redb | LMDB | Flat file | RocksDB, fjall, DuckDB |
| --- | --- | --- | --- | --- | --- | --- |
| Correctness | Expected callers on this spike's fixture (O). Precision and recall, by language and edge kind: unknown. | Same | Same | Same | Same | Unknown |
| Disclosure | Keeps ambiguous and unresolved references, and tells "no index" from "no callers" (O) | Same | Same | Same | Same | Unknown |
| Offline use | Tests pass with no network (O) | Same | Same | Same | Same | Unknown |
| Execution | Stores rows and runs no repository code (O) | Same | Same | Same | Same | Unknown |
| Updates: one file at 50,000 files, median | 31 ms, equals a clean build (O) | 510 ms, equal (O) | 19 ms, equal (O) | 11 ms, equal (O) | 5.4 s, equal (O) | Unknown |
| Failure: after a killed write | Old or new generation, complete (O) | Same (O) | Complete, but refuses readers until a writer repairs it (O) | Complete (O) | Complete (O) | Unknown |
| Failure: beside a writer | Correct (O) | Correct (O) | Correct (O) | Correct on Linux and macOS. **Readers crash on Windows** (O) | Correct (O) | Unknown |
| Platforms run | All four | All four | All four | All four | All four | None |
| Terms | SQLite is public domain, rusqlite is MIT (S) | Same | MIT or Apache-2.0 (S) | OpenLDAP Public License, heed is MIT (S) | Our own code | RocksDB: GPL-2.0 or Apache-2.0. fjall: MIT or Apache-2.0. DuckDB: MIT (S). |

- **Precision and recall belong to the parser and resolver.** Every store returned the same rows, so the choice of store does not change them. The parser evaluation [scores them by language and edge kind](../evaluation/tree-sitter-scip.md#fixtures-precision-and-recall). It did not use any of these stores.
- **Terms** were read in the crates used, and in each project's repository for the three that were not measured. The licences of the measured stores do not restrict publishing results.

## Limits of the evidence

- **RocksDB, fjall and DuckDB were not run.** Nothing blocked them. They were left out because of their purpose, as the table of rejected options says. Unknown does not count for or against them.
- **Synthetic graphs.** 20 definitions and 100 references per file, with a skewed choice of targets. Repeat with facts from the pinned repositories in ZE-M1.
- **The binding rule is a stand-in**, so update costs show storage work, not resolver work. Parsing is excluded.
- **SQLite's row in the read-only mount table** needs the WAL files to exist, and the spike keeps them.
- **The live reader in the kill test samples.** It would miss damage outside the canaries and the callers it asked for. The other kill tests compare every row.
- **Killing a process is not a power cut.** Behaviour after power loss is unknown.
- **The host was shared**, and its load average ranged from 9 to 35 during the timings. Compare the stores with each other and do not treat the numbers as a baseline.
- **Row IDs are random 64-bit hashes in every store.** They spread writes over many pages, about 6 MB of WAL per 10-file commit at 1,000 files. Try small sequential IDs in ZE-M1.
- **Slow updates have few samples.** Where a cell shows fewer than 20, treat p95 as the slowest value seen.
- **Hosted runners** give behaviour only. Their timings were not used. The Windows size for `sqlite-normal` with a held snapshot, 21 MB against 1.3 GB elsewhere, is unexplained and not relied on.

## Evidence

| What | Where | Code |
| --- | --- | --- |
| Timings and worktree scan | [`S`, `M`, `L`, `scan`](../../spikes/storage/results) | `bb2536b` |
| Export and `M-immutable` timings | [`export`, `M-immutable`](../../spikes/storage/results) | `e15f423` |
| Readers beside a writer, read-only mounts | [`concurrent`, `read-only-mount*`](../../spikes/storage/results) | `477b95f` |
| Format version in the header, with SQLite 3.45.1 from Python | [`format-version`](../../spikes/storage/results/format-version-linux-arm64.txt) | [`format-version.py`](../../spikes/storage/format-version.py) |
| Tests with no network | [`offline`](../../spikes/storage/results/offline-linux-arm64.txt) | `94685b2` |
| Kills, contention, held snapshots, read-only directory | [`checks`](../../spikes/storage/results) | `94685b2` |
| Windows, macOS and both Linux targets | [`native-*`](../../spikes/storage/results), copied from [run 51177851379](https://github.com/zestfuldevelopment/zexplore/actions/runs/51177851379) | `94685b2`, merged into `8f0da42` on `zexp-14-native-spike` |

The first hosted run, [51160526875](https://github.com/zestfuldevelopment/zexplore/actions/runs/51160526875) at `98f04b1`, used checks that could accept a missing or damaged generation. Its logs were replaced and it is not evidence.

**Host for the local results:** Linux 7.0 ARM64 (Ubuntu 24.04), 10 Cortex-X925 and 10 Cortex-A725 cores, 121 GiB of memory, ext4 on NVMe, Rust 1.100.1. Timings were pinned to the X925 cores, except the readers beside a writer. **Stores:** SQLite 3.55.0 through rusqlite 0.44.0, redb 5.0.1, LMDB through heed 0.23.1. The [spike README](../../spikes/storage/README.md) lists the commands.
