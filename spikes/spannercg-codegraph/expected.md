# Probe fixture labels

Written by hand on 2026-12-22, before either tool was run on the fixture. The fixture is a probe for this evaluation only. It is not the shared ZEXP-9 corpus. These labels live outside `fixture/` so that neither tool can index them.

Line numbers are inclusive and 1-based.

## Callers

| Target | Expected callers (file:line of the call) | Must not be reported as a caller |
| --- | --- | --- |
| `rs/src/config.rs` `parse_config` | `load` (`rs/src/app.rs:4`) | `shadowed` (`app.rs:14` calls a local closure), the comment at `app.rs:11` |
| `rs/src/legacy.rs` `parse_config` | `load_legacy` (`rs/src/app.rs:8`) | `shadowed` |
| `py/config.py` `parse_config` | `load` (`py/app.py:6`), `grüße` (`py/crlf.py:6`), `before_error` (`py/broken.py:5`) | `shadowed` (`py/app.py:16`), the comment at `app.py:13` |
| `py/legacy.py` `parse_config` | `load_legacy` (`py/app.py:10`) | `shadowed` |
| `ts/parsers.ts` `JsonParser.parseConfig` | `loadJson` (`ts/app.ts:4`) | |

## Edges a parser cannot resolve from syntax

A tool may offer a candidate for these if it labels the candidate as inferred. It must not present one as resolved.

| Site | Why |
| --- | --- |
| `rs/src/app.rs:18` `f("d")` in `dispatch` | Function pointer. `wire` (`app.rs:22`) passes `legacy::parse_config` as a value, which is a reference, not a call. |
| `py/app.py:23` `HANDLERS[key]("d")` in `run` | Table lookup. `app.py:19` references `legacy.parse_config` as a value. |
| `py/app.py:27` `getattr(module, name)("e")` in `reflect` | Reflection. No candidate is justified. |
| `ts/app.ts:8` `parser.parseConfig("b")` in `loadAny` | Interface dispatch. `JsonParser` and `LineParser` are both candidates. |
| `ts/app.ts:12` `table[key]()` in `loadByName` | Computed call. No candidate is justified. |

## Coverage expectations

- `py/broken.py` has a syntax error on line 8. A result that depends on it should say coverage is partial (EXP-COV-002).
- `misc/Tool.hs` is Haskell. A tool without a Haskell parser should say it skipped the file (EXP-COV-002). Its `load` must not appear as a caller of any Rust or Python `parse_config`.
- `missing_symbol_zz` does not exist anywhere (EXP-COV-003).

## Execution expectations

Indexing and querying must not create `rs/BUILD_MARKER` or `ts/INSTALL_MARKER` (EXP-PRIV-001).
