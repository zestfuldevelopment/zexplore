# Synthetic billing streams

Written from the event shapes of Claude Code 2.1.356 and codex-cli 0.179.0.
Every identifier and count is invented. No line comes from a real session.

| File | Case |
| --- | --- |
| claude-delegate | A parent makes two calls and one subagent makes one. The first response is repeated for two content blocks. |
| claude-missing-field | One model omits `cacheCreationInputTokens`. |
| claude-interrupted | The stream stops before a result. |
| claude-aborted | The CLI prints a result after an interrupt. |
| claude-two-results-cumulative, claude-two-results-separate | Two results that repeat a running total, and two that each cover a part. |
| claude-fallback | The CLI changes model after an error. |
| claude-retry | A request fails with an HTTP error and is retried. |
| claude-retry-lost | A response is cut off and retried. Its tokens are in the result, and no other line mentions it. |
| claude-failed | One response, then a provider error that outlasts the retries. |
| codex-retry-lost | A response is cut off and retried. Its tokens appear nowhere. |
| codex-failed | One response, then a provider error that outlasts the retries. The cause is only in the session record. |
| codex-plain | A turn with cache reads, cache writes and reasoning. |
| codex-missing-field | `cached_input_tokens` is absent. |
| codex-delegate | A subagent runs. Its tokens appear only in its own session record. |
