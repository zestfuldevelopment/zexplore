# Evaluation corpus

[Architecture](../architecture.md) · [Requirements](../requirements.md) · [Verification](../verification-matrix.md)

The ZE-M0 corpus for [EXP-COV-001](../requirements.md#exp-cov-001) and [EXP-PLAT-001](../requirements.md#exp-plat-001):
public repositories at fixed commits, with questions answered from source before any tool is measured.
The matrix entries stay Pending until this evidence is reviewed.

| Path | Holds |
| --- | --- |
| `corpus/repos/<id>/manifest.json` | URL, commit, licence and digest (ZE-M0 manifest schema) |
| `corpus/repos/selection.json` | Why each repository was chosen, counts, agent instruction files |
| `corpus/repos/corpus.lock.json` | Hash of every manifest, question and task file |
| `corpus/repos/verify/` | Rust tool that rebuilds and checks all of the above |
| `corpus/questions/` | Questions with expected answers, and coding tasks |

No third-party source is stored here.

## Repositories

Observed 2026-12-22. Physical lines in files of the primary language, tests included: small < 10000, medium < 100000, large >= 100000.

| Repository | Language | Size | Files | Text lines | Primary files / lines | Licence | Well known | Created |
| --- | --- | --- | ---: | ---: | ---: | --- | --- | --- |
| [cargo-codesign-rs](https://github.com/sassman/cargo-codesign-rs) | rust | small | 84 | 11,196 | 34 / 7,620 | MIT OR Apache-2.0 | no | 2026-03-07 |
| [tellus](https://github.com/tellus-rs/tellus) | rust | medium | 319 | 124,790 | 160 / 98,334 | Apache-2.0 | no | 2026-08-04 |
| [tokio](https://github.com/tokio-rs/tokio) | rust | large | 900 | 209,785 | 824 / 197,486 | MIT | **yes** | 2016-09-09 |
| [vercel-error](https://github.com/vercel-labs/error) | typescript | small | 96 | 11,173 | 42 / 5,640 | MIT | no | 2026-05-13 |
| [glm-acp-agent](https://github.com/natchster/glm-acp-agent) | typescript | medium | 101 | 42,769 | 83 / 39,878 | Apache-2.0 | no | 2026-04-27 |
| [vue-core](https://github.com/vuejs/core) | typescript | large | 705 | 208,245 | 493 / 172,897 | MIT | **yes** | 2018-06-12 |
| [chibi-yomi](https://github.com/simulacra-inc/chibi-yomi) | python | small | 46 | 15,806 | 27 / 3,129 | Apache-2.0 | no | 2026-11-24 |
| [s7commplus](https://github.com/gijzelaerr/s7commplus-python) | python | medium | 257 | 76,944 | 174 / 63,408 | MIT | no | 2026-09-17 |
| [django](https://github.com/django/django) | python | large | 7,109 | 1,125,999 | 2,943 / 533,906 | BSD-3-Clause | **yes** | 2012-04-28 |

| Id | Commit | tree_sha256 | Why |
| --- | --- | --- | --- |
| cargo-codesign-rs | `3ccc786f1a6eec5f717fc4202270f7d40030af53` | `303b1435eb53c240c6d68d57ad02b82d9d1465f9809289cc8bb306f431f8660e` | Small, little-known CLI crate. Per-platform modules with parallel names for lookup and ambiguity questions. |
| tellus | `4217873c55f843fd1ebbf17e2c08308caea69a94` | `204dbba24cf8be5a5f4871ba5435eabdccc0c020c4540c44dbd892fc0cbc878e` | Medium, recent actor framework in a multi-crate workspace. Traits, generics and message dispatch give cross-file and ambiguous cases. |
| tokio | `5215cd5653846f36a767c8a8e3da9801a5fc750a` | `735ab47b555f7f455d5f191291fe780f4861261ffc268ae71b2f6cbbee4373a2` | Large, well-known async runtime. Feature gates and macros give cases that syntax alone cannot settle. |
| vercel-error | `4cc0518fe9b3e967252e078fd7e0b44cef51ca2f` | `bc20e14d5093677b7f53cbf8a1a961894f3231ae72d5496eda5f2b67a380f637` | Small, recent, little-known library with subpath entry points and re-exports. |
| glm-acp-agent | `b0d89f90b56cb9673861b5a38a49eaff6497f410` | `a09d2ed31729677f5254b7904c563ff98e82a80d221d6356c4dcf0a02c977fe3` | Medium, recent agent adapter with a long tool path and runtime tool-name dispatch. |
| vue-core | `132459294e814399d3e9e9f8f0fb8cc5bd30a4e2` | `757b4df8d7ec131ec9cd24de6e6ea440d4400af7ad58510f30633412d1f3395f` | Large, well-known monorepo with cross-package imports and overloads. |
| chibi-yomi | `ed5ebba7e4efe26f8cc51f1da48443aa7d1a0b49` | `7d7382067713c7c71fcb1ea1887834b3373e51705fe457e1f5df6aaa881e0803` | Small, very recent, little-known ML package. Created after most current model cutoffs are likely to fall. |
| s7commplus | `fc35abe41f8e5732b458eaab290840dc0cb1a847` | `00aeff5bb1439ed105538c6ed54ce1933b1a5179fe2271d29ef0d6f9dceadbcf` | Medium, recent repository of a little-known protocol library. Sync and async classes share method names. Parts are ports of older code, so its contents may be in training data. |
| django | `bb4be85f88aa6535bcebf2cf2f7ea5661d8b45b5` | `196165687fd2e49c02c3445803299f5dc2af2108ce8368d35ffd913d24fc91e8` | Large, well-known framework with string-based and metaclass-driven dispatch. |
