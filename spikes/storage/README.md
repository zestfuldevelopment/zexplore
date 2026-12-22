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
cargo build --release --locked -j 6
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
```

Timing rows are `store, scale, metric, samples, median, p95, max, unit`. Scales are S (1,000 files), M (10,000) and L (50,000). Each file has 20 definitions and 100 references.

[`results/`](results) holds the output behind the decision record.

The check scripts exit with an error on any outcome they do not expect. Known failures of a store, such as redb refusing readers after a kill, are the expected outcome for that store. LMDB behind a live read-only mount is damaged only now and then, so those rows can say `UNEXPECTED damaged`. That is a finding about LMDB and not a broken script.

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
