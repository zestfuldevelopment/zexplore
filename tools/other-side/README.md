# What a `complete` answer leaves out

Throwaway tools for ZEXP-100 and ZEXP-102. This branch is not for merging. TypeScript only.

`other_side.py` takes `complete` answers about uses and searches the source as plain text. It lists every place with the name that is neither the definition nor in the answer, in groups. It also lists every place in the whole repository that gives the symbol a new name: `as`, `export =`, `export default`, `import x =`, an assignment, a key or a pattern. It does not list a symbol passed as an argument or returned.

Copy `crates/zexplore/examples/` and this folder into the checkout whose engine you want to ask, then:

```sh
cargo build --release -p zexplore --example complete --example edges
B=target/release/examples
$B/complete REPO INDEX folder answers.jsonl references 1 2 src/tools   # leave out the folder for the whole repository
$B/edges REPO INDEX > edges.txt
python3 -I tools/other-side/other_side.py REPO answers.jsonl edges.txt --scope src/tools --take 30 --seed my-seed
```

- `INDEX` is a new folder for the index, outside `REPO`. The same one serves both programs.
- `1 2` asks for every name, with two threads.
- `--take` picks that many answers by the seed. `--sample` sets how many places it prints for each group, 20 if not given.
- The scope has to be the same in `complete` and in `other_side.py`. Several paths go with commas.
