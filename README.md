# zexplore

**Find the code that matters without filling an agent’s context window.**

Start with a local index and cited answers to questions about symbols and call paths. The same engine will serve the command line and MCP clients. Optional model-assisted investigations can follow when structural search leaves a question open.

> **Design stage.** This repository contains specifications and acceptance criteria. There is no runnable release yet. Performance and token savings are hypotheses pending measurement.

## Proposed usage

```sh
zexplore callers parse_config
zexplore mcp
```

## Review the design

| Document | What to look for |
| --- | --- |
| [Architecture](docs/architecture.md) | Component boundaries and design choices |
| [Requirements](docs/requirements.md) | Observable behaviour and stable EXP identifiers |
| [Verification matrix](docs/verification-matrix.md) | Planned checks, responsible components and evidence |
| [Milestones](docs/milestones.md) | Acceptance criteria from ZE-M0 onward |

Start with a labelled fixture containing two similarly named symbols. Document the expected callers and the cases where the parser cannot resolve an edge.

[Contribute](CONTRIBUTING.md) · [Develop](CONTRIBUTING.md#development) · [Report a security concern](SECURITY.md) · [Apache-2.0](LICENSE)

Part of **Zestful Agents**. The other standalone tools are [zcage](https://github.com/zestfuldevelopment/zcage) and [zrig](https://github.com/zestfuldevelopment/zrig).
