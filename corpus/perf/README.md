# Query list for the speed target

The fixed list of structured requests for EXP-PERF-001 at ZE-M1. It was chosen before anyone timed
anything, by the rule below. EXP-PERF-001 stays Pending.

| File | Holds |
| --- | --- |
| `queries.json` | For each of the nine repositories, 10 warm-up and 60 timed requests |
| `queries.sha256` | The SHA-256 of `queries.json` |

## Rule

Names come from a lexical scan of the Rust, TypeScript and Python files at the pinned commit. No
indexer is involved. Comments and strings are blanked first, and then a **defined name** is the word
after `fn`, `struct`, `enum`, `trait`, `type`, `const`, `static`, `mod` or `union` in Rust; after
`function`, `class`, `interface`, `type`, `enum` or `namespace` in TypeScript, or after `const`,
`let` or `var` at the start of a line or after `export`; and after `def` or `class` in Python.

Each repository gets 20 `definitions`, 20 `references` and 20 literal `search` requests.

| Stratum | Queries | Names |
| --- | --- | --- |
| `definitions-common` | 5 | Defined the most times |
| `references-many` | 5 | Defined names on the most source lines |
| `search-many` | 5 | Any identifier, keywords included, on the most source lines |
| `*-random` | 10 per operation | Defined names not used above |
| `*-absent` | 5 per operation | A defined name plus a six-digit suffix that occurs in no file |

The warm-up is 4 `definitions`, 3 `references` and 3 `search` requests for names that are not timed.

Every random choice, the file a `references` request points at and the order of the requests are
sorted by the SHA-256 of the seed in `queries.json`, the repository, the stratum and the value. Ties
in the counted strata go by name bytes.

## Timing

Run the 10 warm-up requests, then the 60 timed ones once each, in file order, from query sent to
full response received (protocol 4.8). Report each repository on its own, and each operation within
it: sample count, median (the mean of the 30th and 31st of 60), 95th percentile (the 57th) and
failures. Record the host and its load average.

## Commands

```sh
cargo run --release --manifest-path corpus/repos/verify/Cargo.toml -- --cache <dir> queries  # rewrite
cargo run --release --manifest-path corpus/repos/verify/Cargo.toml -- --cache <dir> verify   # check
```

`verify` rebuilds the list from the pinned source and compares it byte for byte. A change to the
corpus or the rule shows up there. Do not rewrite the list after any timing has been recorded.

## Limitations

- The scan is not a parser. It misses methods and fields declared without a keyword, such as
  TypeScript class methods, and it can take a word for a definition in code it reads wrongly, such as
  a TypeScript regular expression that holds a quote.
- A defined name is not always a symbol under the graph semantics. Such a query has an empty answer,
  which is still a request to time.
- Many of the common names match more than one symbol or exceed `limits.results`, so their correct
  answer is `partial`.
