# Sample results

These files are for testing a program that reads zexplore's results. [Reading a result](../../architecture.md#reading-a-result) has the rules.

**The format is not stable before ZE-M2.** Until the CLI and MCP return results, names can change, and the version stays 1. Copy the files together with the commit they came from.

## Real results

zexplore's own types wrote these, and a test compares them with the files.

| File | What it shows | How to read it |
| --- | --- | --- |
| [complete.json](complete.json) | All uses of one Python function, with a correlation ID | Complete |
| [partial.json](partial.json) | Uses of a Rust function, with the reason `unexpanded_macros`. Every answer about Rust symbols has it for now. | Partial. These uses are valid, and there may be others. |
| [declarations.json](declarations.json) | Where a Python property is defined, with its setter in `declarations` | Complete. The property is defined at its getter. The setter is a further place of the same symbol. |
| [denied.json](denied.json) | A request for a path outside the grant | Refused. No work started. |
| [unsupported.json](unsupported.json) | An operation that this version does not offer | Failed. No work started. |

**They are not a measurement.** The query engine wrote the first three, from three small made-up projects. A person gave the links between the files, although the results name the resolver, as every reference does. The request IDs, byte counts, times, the configuration digest and the digest of the rules (`0123456789ab`) are fixed values.

The [first-index limit fixture](../../../crates/zexplore/tests/data/mcp-contract/first-index-limit.json) labels the expected version 1 result for a first build that stops at a byte limit. The sample is checked against the result generator when the shared reason is implemented.

## Made-up results

zexplore never writes these. Each is one of the files above with something changed: a value that no reader can know, or a key that occurs twice.

| File | What was changed | How to read it |
| --- | --- | --- |
| [unknown-version.json](unknown-version.json) | The version is 2 | Outcome unknown. Interpret nothing else, although the status says `complete`. |
| [unknown-status.json](unknown-status.json) | The status | Outcome unknown, and not complete, although `completeness.complete` is true. |
| [unknown-failure-code.json](unknown-failure-code.json) | The code of the failure | An ordinary failure. Work may have started. |
| [unknown-partial-reason.json](unknown-partial-reason.json) | The only reason why the answer is partial | Partial. These uses are valid, and there may be others. |
| [unknown-field-and-class.json](unknown-field-and-class.json) | A field, and the evidence class of the last site | Complete. The class of that site is unknown, and weaker than every known one. |
| [unreadable-repeated-key.json](unreadable-repeated-key.json) | `status` occurs twice, first as `partial` and then as `complete` | Unreadable, so the outcome is unknown. Many JSON readers keep the last one without a word and would call this complete. |
