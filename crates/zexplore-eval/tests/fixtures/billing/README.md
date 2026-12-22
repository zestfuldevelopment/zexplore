# Synthetic billing streams

Written by hand from the event shapes of Claude Code 2.1.356 and codex-cli
0.179.0. Every identifier and count is invented. No line comes from a real
session.

| Stream | Case |
| --- | --- |
| claude-delegate.jsonl | A parent makes two calls and one subagent makes one. The first message is repeated for two content blocks. |
| claude-missing-field.jsonl | One model omits `cacheCreationInputTokens`. |
| claude-interrupted.jsonl | The stream stops before a result. |
| claude-fallback.jsonl | The CLI changes model after an error. |
| codex-plain.jsonl | A turn with cache reads, cache writes and reasoning. |
| codex-missing-field.jsonl | `cached_input_tokens` is absent. |
| codex-delegate.jsonl | A subagent runs. Its tokens appear nowhere in the stream. |
