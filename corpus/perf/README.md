# Query list for the speed target

The fixed list of structured requests for EXP-PERF-001 at ZE-M1. It was chosen by the rule below.
No engine has been timed with it. EXP-PERF-001 stays Pending.

**What was known when it was chosen:** the first version came before anyone timed an engine. Only the
storage spike had been timed on these repositories, with names of its own (ZEXP-55). On 23 December
2026 the list was extended: more names, folders for half of the `references`, and absent names no
longer count. By then the unfinished engine had been timed on django, with other names. The seed is
the same, and all but one of the first version's 540 names are still asked in the same way or in a
folder. The other one, a random search in `vercel-error`, was drawn again because more names were
taken before it.

| File | Holds |
| --- | --- |
| `queries.json` | For each of the nine repositories, 10 warm-up and 75 timed requests, 60 of which count |
| `queries.sha256` | The SHA-256 of `queries.json` |

## Rule

Names come from a lexical scan of the Rust, TypeScript and Python files at the pinned commit. No
indexer is involved. Comments and strings are blanked first, and then a **defined name** is the word
after `fn`, `struct`, `enum`, `trait`, `type`, `const`, `static`, `mod` or `union` in Rust; after
`function`, `class`, `interface`, `type`, `enum` or `namespace` in TypeScript, or after `const`,
`let` or `var` at the start of a line or after `export`; and after `def` or `class` in Python.

Each repository gets 20 `definitions`, 20 `references` and 20 literal `search` requests that count,
and 5 more of each for a name that is in no file.

| Stratum | Queries | Names |
| --- | --- | --- |
| `*-common` | 5 per operation | Defined the most times |
| `references-many` | 5 | Other defined names on the most source lines |
| `search-many` | 5 | Other identifiers, keywords included, on the most source lines |
| `definitions-random` | 15 | Defined names not used above |
| `references-random`, `search-random` | 10 each | Defined names not used above |
| `*-absent` | 5 per operation | A defined name plus a six-digit suffix that occurs in no file |

**An absent name does not count.** Its request has `counted: false`, is timed like the others and is
shown beside the figures. An answer that finds nothing says little about the speed of one that does.

**Half of the `references` requests ask in one folder.** Going through the requests with a `path` in
the order of the table, every second one gets a `scope`: one of the folders around that file, chosen
like every other random choice. So the symbol is defined in the folder, and the folders are small and
large. All other requests ask in the whole repository.

The warm-up is 4 `definitions`, 3 `references` and 3 `search` requests for names that are not timed.

Every random choice, the file a `references` request points at and the order of the requests are
sorted by the SHA-256 of the seed in `queries.json`, the repository, the stratum and the value. Ties
in the counted strata go by name bytes.

Every request is version 1 with `limits.results` 200 and `limits.wall_ms` 5000, and no `depth`. A
`references` request names a defining file in `target.path`, except for an absent name. It is a file
in which the scan saw the name defined once, if there is one, because a name defined twice in that
file is several symbols and gets only candidates back. `search`
matches `target.text` exactly, with case, within one line. Each timed entry also records `scan`: the
defining lines and the source lines that hold the name, from the lexical scan. These are not the
expected result counts.

## Timing

The [performance reference](../../docs/verification-matrix.md#performance-reference) says how an
answer is grouped, which times count and what to report. Its rules are not repeated here.

For this list: run the 10 warm-up requests, then the 75 timed ones once each, in file order. A time
runs from query sent to full response received, so it includes the freshness check before each query
(EXP-FRESH-004). The reference asks for at least 50 timed queries; the 50 in protocol 4.8 belongs to
the evaluation's own warm lookup. With all 60 that count, the median uses the 30th and 31st times
and the 95th percentile is the 57th. With fewer, the positions follow protocol 4.8. **This median
decides, for each repository.**

**Leaving a request out.** The scan is not a parser, so it can take a word for a definition. A
`definitions` or `references` request does not count if its name is no symbol under the
[graph semantics](../../docs/design/graph-semantics.md) on any line where the scan saw it defined.
For a `references` request those are the lines in its `target.path`. This is decided from the source
and never from the engine's answer. The report names each one, with the lines and the reason. At
least 50 requests have to remain. If fewer do, the run gives no result for that repository.

Every other request counts, whatever the engine finds:

- The answer is put in its group first. One that failed, is wrong or was cut short counts as slower
  than every timed answer, also if it is empty.
- If the engine misses a real symbol, the answer is wrong.
- A `search` request that finds nothing is wrong, because the scan saw the text in the file.
- A symbol without any use counts with its time. An empty list of uses is an answer.
- A name with several symbols counts too, as a partial answer.

The run also reports, beyond what the reference asks:

- the same figures for each operation, where 20 queries make the 95th percentile the 19th time, and
  the maximum beside it. If one operation has a median above 100 ms while the whole list is below,
  the first sentence of the report says so;
- the figures of the `references` requests with a folder and of those without;
- the absent names of each operation, and the `complete` answers to `references`, each on a line of
  its own;
- the result count of each query;
- how many `references` requests with a `path` found no symbol of that name there, not counting the
  absent names.

**The requests go to the query engine.** The [request contract](../../docs/architecture.md#limits) has
the CLI and MCP answer `unsupported` to `limits.results` and `limits.wall_ms` until ZE-M2, while the
engine applies both from ZE-M1. A ZE-M1 run through the CLI or MCP would therefore fail every query.
The run uses one process with the index open, and a time goes from the raw request text to the
complete result written as JSON. That leaves out starting a process and the transport, so the report
says so beside the figures. It also gives one figure for opening the index and answering a first
query, which a CLI call pays every time.

## Commands

```sh
cargo run --release --manifest-path corpus/repos/verify/Cargo.toml -- --cache <dir> queries  # rewrite
cargo run --release --manifest-path corpus/repos/verify/Cargo.toml -- --cache <dir> verify   # check
```

`verify` rebuilds the list from the pinned source and compares it byte for byte. A change to the
corpus or the rule shows up there. Do not rewrite the list after any timing has been recorded.

## Running the list

`run/` times the list and writes the report. It is a workspace of its own, so that the root
`Cargo.lock`, which the index's rules digest reads, stays as it is. Its lock takes every version
from the root's. Export each repository first, with `export` of the corpus tool in
`corpus/repos/verify`, into one folder per repository.

```sh
perf="cargo run --release --locked --manifest-path corpus/perf/run/Cargo.toml --"
$perf time corpus/perf/queries.json <exports> <index> <out>   # <index> and <out> must be new
$perf report corpus/perf/queries.json corpus/perf/left-out.json <exports> <out> [<reference out>]
$perf compare corpus/perf/queries.json <out> <other out>      # answers that differ, whatever the time
$perf check-left-out corpus/perf/queries.json corpus/perf/left-out.json <exports>
```

`time` refuses a list whose digest is not the one in `queries.sha256`. It starts one process to
build each index, one to open it and answer a first request, and one for the warm-up and the timed
requests. `report` groups the answers, compares every `search` with a search of its own and prints
the report. It stops if [`left-out.json`](left-out.json) does not name exactly the requests that
the source shows to have no symbol. Figures of a **debug** build say nothing about speed, and the
report names the build.

## Limitations

- The `path` of a `references` request is a file in which the lexical scan saw the name defined. Some
  may be wrong. The answer is then partial with `subject_not_found`, which is usually fast. Such a
  request is [left out](#timing) if the source confirms it. The run reports how many answers were of
  this kind.
- Some paths may still define the name more than once, where every defining file does or the scan
  missed a definition. Such a request gets only candidates back and counts as `several_symbols`.
- The scan is not a parser. It misses methods and fields declared without a keyword, such as
  TypeScript class methods, and it can take a word for a definition in code it reads wrongly, such as
  a TypeScript regular expression that holds a quote.
- A defined name is not always a symbol under the graph semantics. Such a request is
  [left out](#timing), and only the source decides that.
- `search` reads files, so it is likely to dominate a pooled figure. Read the per-operation ones.
