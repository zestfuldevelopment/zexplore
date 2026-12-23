# Which macros could hide a definition or a use? (ZEXP-83)

A throwaway count for one decision. Nothing here is part of zexplore, and no test runs it.

- `macros.py <checkout>...` counts the macro uses in Rust files and applies the rule on the ticket. It reads files and runs nothing from the repository.
- `verify.py <checkout>...` searches the files that the rule calls free for known macros of other crates.
- `std_names.py <library directory of rust-src>` lists the names that a standard macro uses without its caller writing them.
- `examples/` shows how a macro can hide a name.

```sh
uv run --with tree-sitter --with tree-sitter-rust==0.24.2 python macros.py <checkout>
cd examples
rustc --edition 2021 --crate-type proc-macro pm.rs
rustc --edition 2021 --extern pm=libpm.so ex.rs && ./ex
```

`glob_derive.rs` and `glob_attribute.rs` must fail with E0659 (compile them with `--test --extern pm=libpm.so`).

**Checkouts:** cargo-codesign-rs `3ccc786f1a6eec5f717fc4202270f7d40030af53`, tellus `4217873c55f843fd1ebbf17e2c08308caea69a94`, tokio `5215cd5653846f36a767c8a8e3da9801a5fc750a`. **Compiler:** rustc 1.100.1.
