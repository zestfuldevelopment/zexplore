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
target/release/storage-spike scan <work dir> M
```

Timing rows are `store, scale, metric, samples, median, p95, max, unit`. Scales are S (1,000 files), M (10,000) and L (50,000). Each file has 20 definitions and 100 references.

[`results/`](results) holds the output behind the decision record.

## What the tests cover

- `exp_fresh_001_labelled_fixture_and_edits` has two similarly named symbols in different modules. Its comment lists the expected callers, one ambiguous edge and one that cannot be resolved.
- `exp_det_002_incremental_equals_clean` applies 39 generations of edits, renames, deletions and additions. After each, every store must hold the same facts as a clean build that saw the files in reverse order.
- `exp_plat_002_spellings_stay_distinct` stores two Unicode spellings, a case pair and a path with a space.
- `exp_res_001_no_generation_is_an_error_not_an_empty_answer` opens an index that never published.

These exercise the spike. They are not acceptance evidence for zexplore.
