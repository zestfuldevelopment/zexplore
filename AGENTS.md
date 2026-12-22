# Working on zexplore

Read [the design](docs/architecture.md), [milestones](docs/milestones.md) and [verification matrix](docs/verification-matrix.md) before changing behaviour. Use Rust for host code by default. Keep standalone operation independent of sibling checkouts.

Start with a labelled fixture containing two similarly named symbols. Document the expected callers and the cases where the parser cannot resolve an edge.

Use the EXP IDs in tests and change descriptions. Report commands actually run and limitations. Never weaken a requirement to make a check pass. Keep verification pending until evidence is available for review. Keep real credentials and private transcripts out of fixtures.
