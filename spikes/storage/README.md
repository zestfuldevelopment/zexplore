# Storage spike

Evidence for [decision 0001](../../docs/decisions/0001-index-storage.md) (ZEXP-14). This is throwaway code with its own Cargo workspace. Nothing in zexplore depends on it.

It puts one synthetic code graph into six store configurations and compares them. The graph is generated, so its query times say nothing about EXP-PERF-001, which needs the declared corpus. The binding rule is a stand-in for the real semantics in ZEXP-9: a reference resolves when exactly one definition answers to its lookup key.

| Name | What it is |
| --- | --- |
| `sqlite-full`, `sqlite-normal` | One SQLite database in WAL mode, updated in place, with `synchronous` set to FULL or NORMAL |
| `sqlite-copy` | One finished SQLite file per generation. An update copies the last one. |
| `redb` | redb in its multi-process mode |
| `lmdb` | LMDB through heed |
| `flat` | A hand-written, sorted, memory-mapped file per generation. An update rewrites it. |

## Run it

```sh
cargo build --release --locked -j 4
cargo test --release --locked            # labelled fixture, incremental against clean, path spellings
./run-checks.sh <work dir> [jobs]        # kills, contention, held snapshots, open-file replacement
./run-read-only-mount.sh <work dir>      # Linux, needs bubblewrap
./run-timings.sh <work dir> <S|M|L>      # one store at a time, prints TSV
target/release/storage-spike concurrent <work dir> all M 8   # after run-timings at M
target/release/storage-spike export <work dir> M             # after run-timings at M
python3 format-version.py <empty work dir>                   # where SQLite keeps a format version
target/release/storage-spike scan <work dir> M
target/release/removal-race <work dir>                       # about a minute
python3 lock-probe.py <empty work dir>                       # Linux
./run-real-repos.sh <work dir> [out.tsv]                     # 30 s after the first fetch of nine public repositories
```

Timing rows are `store, scale, metric, samples, median, p95, max, unit`. Scales are S (1,000 files), M (10,000) and L (50,000). Each file has 20 definitions and 100 references.

[`results/`](results) holds the output behind the decision record.

The check scripts exit with an error on any outcome they do not expect. Known failures of a store, such as redb refusing readers after a kill, are the expected outcome for that store. LMDB behind a live read-only mount is damaged only now and then, so those rows can say `UNEXPECTED damaged`. That is a finding about LMDB and not a broken script.

## Real repositories

`run-real-repos.sh` loads the parser spike's facts of the [nine pinned repositories](../parsers/repos.tsv) into the chosen store, `sqlite-normal`, and times it (ZEXP-55). It reads the repositories and runs none of their code. This is early evidence for EXP-PERF-001. No verification matrix entry changes.

**The store takes a small part of the 100 ms target on all nine, so nothing here reopens decision 0001.** These are the higher values of [two runs](results/real-repos-linux-arm64.md) on 2026-12-23, as median / p95 in milliseconds:

| Repository | References | Database MiB | Find definitions | Find references | Open the index, then find references | Store an edit of one file | Store an edit of the largest file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| cargo-codesign-rs | 6,717 | 0.5 | 0.003 / 0.006 | 0.008 / 0.040 | 0.26 / 0.36 | 0.45 / 7.48 | 1.88 / 8.60 |
| tellus | 92,026 | 7.3 | 0.004 / 0.082 | 0.063 / 1.22 | 0.25 / 1.16 | 3.56 / 16.8 | 22.9 / 30.8 |
| tokio | 112,443 | 8.2 | 0.005 / 0.12 | 0.086 / 0.64 | 0.27 / 1.22 | 0.29 / 8.67 | 7.05 / 12.9 |
| vercel-error | 4,669 | 0.3 | 0.003 / 0.004 | 0.013 / 0.068 | 0.28 / 0.42 | 0.20 / 3.71 | 0.71 / 0.77 |
| glm-acp-agent | 53,115 | 3.0 | 0.003 / 0.005 | 0.047 / 0.26 | 0.17 / 0.42 | 0.94 / 12.1 | 13.8 / 19.2 |
| vue-core | 169,170 | 10.0 | 0.004 / 0.019 | 0.14 / 1.10 | 0.36 / 1.88 | 0.43 / 10.5 | 16.8 / 22.4 |
| chibi-yomi | 5,793 | 0.4 | 0.003 / 0.004 | 0.008 / 0.013 | 0.092 / 0.11 | 0.47 / 7.28 | 1.11 / 4.36 |
| s7commplus | 88,226 | 6.2 | 0.003 / 0.007 | 0.034 / 0.24 | 0.14 / 0.53 | 1.16 / 11.0 | 14.3 / 20.1 |
| django | 627,959 | 47.2 | 0.004 / 0.043 | 0.23 / 1.66 | 0.47 / 2.15 | 0.58 / 12.4 | 48.7 / 53.3 |

- **How it was sampled.** Queries: 2,000 draws per repository from the names that it defines, each as often as its code uses it. The queries that open the index: 100 draws. Edits: up to 200 files, whose lines all move by one. Each edit replaces every row of its file, also where little changed.
- **What was compared.** In "find definitions" and "find references", the number of rows in each answer was compared with the parser's rows, outside the timed part, and not which rows they were. The answers of "open the index, then find references" and of the most used name were timed and not compared. After all edits, the rows of files, texts, definitions and references were compared in full with the expected ones. The lookup keys and the generation number were not. All of this passed for all nine in both runs.
- **The rename is a simulation.** The results call it `store_rename_of_most_used_symbol`. It changes the simple name of a definition and rewrites the uses that pointed to it, but keeps its qualified name and its ID. So the old lookup key stays, and a top-level symbol is still found by its old name. A real rename also writes a new key.
- **Few samples.** The first load was timed 3 times and the rename 11 times, so their p95 is the slowest one.
- **Checking the disk costs more than the query.** On django, `git status` took 63 ms (p95 81), reading size and time of the 7,109 tracked files 9 ms (p95 12), and hashing all of them 51 ms (p95 52).
- **Host.** Shared Linux ARM64, 20 CPUs. The load was 3.9 before the first run, 4.9 after the second and 5.7 at most, so other programs ran too. Between the runs, two of the store's medians below 0.3 ms differed by up to 2.8 times, and no other by more than 1.7.

**What this does not show**

- **It is only the store.** Parsing, resolving, the check for changes, building the answer and the CLI and MCP layers are not in the query times. The target covers all that a warm query does.
- **An edit of a very large file could make the next query take over 100 ms.** Storing django's largest file took 48.7 ms. The product's change check took 27 ms on django in a separate run, so the two add up to about 76 ms before parsing and resolving. That is a sum of two medians and not a measurement of an update. The target is a median of warm queries and does not include an update. ZEXP-64 is to measure the whole update.
- **The product stores more.** The spike keeps a line and not a column, no parser facts and no candidates, so its database is smaller than the real one will be.
- **Most uses have no target.** On django that is 486,582 of 627,959. The spike's resolver leaves them open, and the product's will give other numbers.
- **Latency with a cold cache is unknown.** All files were in the page cache.
- **One host.** macOS, Windows and Linux x86-64 were not timed.

## Removing an index that others may open

`removal-race` is evidence for the cleanup proposal in ZEXP-42 (EXP-RES-006 and EXP-RES-007, both proposed). It first checks the lock file by itself. Next it stops an opener at two chosen points, removes the index and continues, which shows the fault without relying on chance. Then three processes keep opening an index while a fourth removes it and puts it back under the same name. It does this with and without the lock, in two deletion orders, and with the index rebuilt at once or after 60 ms.

- **Older:** the index holds generation 2 only in its `-wal` file, as after a killed writer. An answer of 1 comes from an older generation, with no error.
- **It can fail.** It exits with an error if any fault appears with the lock, or if any case without it shows no fault on Linux. On other hosts the result without the lock is only recorded, because the system may protect open files by itself.
- **The race is widened** by a pause of 0.5 ms after each deletion. The counts show that a fault can happen, not how often it would.

**Results on 2026-12-22**, summed over the four cases with and the four without the lock:

| Host | No lock: removals | Errors | Older | Older, main file first | Lock: removals | Errors | Older |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Linux ARM64, shared host | 1,610 | 290 | 335 | 109 | 843 | 0 | 0 |
| Linux ARM64, hosted | 1,801 | 181 | 117 | 1 | 2,013 | 0 | 0 |
| Linux x86-64, hosted | 1,819 | 125 | 96 | 0 | 2,063 | 0 | 0 |
| macOS ARM64, hosted | 494 | 133 | 84 | 0 | 561 | 0 | 0 |
| Windows x86-64, hosted | 1,182 | 151 | 164 | 0 | 1,538 | 0 | 0 |

- **With the lock:** no fault in 7,018 removals.
- **Without it:** every host gave errors. Removing the main file first gave older answers only on Linux ARM64, and only when the index was rebuilt at once. Their exact cause is not isolated.
- **Windows** refused to delete an index that another process had open, but an opener that had found the index and not yet opened it still failed.
- **Not tested:** power loss, network file systems, and a lock seen from a sandbox with its own kernel.

`lock-probe.py` asks which users of an index are visible through SQLite's own locks.

## What the tests cover

- `exp_fresh_001_labelled_fixture_and_edits` has two similarly named symbols in different modules. Its comment lists the expected callers, one ambiguous edge and one that cannot be resolved.
- `exp_fresh_001_retargeted_re_export_rebinds_an_unchanged_importer` points a re-export at another function and expects a file nobody edited to follow it.
- `exp_plat_004_blocked_writer_does_not_claim_to_publish` holds the write lock and starts a second writer in another process.
- `exp_det_002_incremental_equals_clean` applies 39 generations of edits, renames, deletions, additions and retargeted re-exports. After each, every store must hold the same facts as a clean build that saw the files in reverse order.
- `exp_plat_002_spellings_stay_distinct` stores two Unicode spellings, a case pair and a path with a space.
- `exp_res_001_no_generation_is_an_error_not_an_empty_answer` opens an index that never published.

These exercise the spike. They are not acceptance evidence for zexplore.
