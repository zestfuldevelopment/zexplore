# zexplore-ask

Asks the query engine many questions in one run and writes the answers in the form that the two accuracy scorers read (EXP-ACC-001, EXP-ACC-005). It scores nothing. Nothing depends on it, and it is not published.

It uses only the engine's public interface, so it sees what any caller sees.

```sh
zexplore-eval score questions corpus/fixtures > questions.jsonl
zexplore-ask answers questions.jsonl --fixtures corpus/fixtures --work <empty dir> > results.jsonl
zexplore-ask sample --repository <dir> --copy <dir> --work <empty dir> --out <folder>
```

- **`answers`** makes a Git repository of each fixture in the work directory, and adds the engine's answer to each question as `result`.
- **`sample`** asks for the uses of every name that the repository defines, once in the repository and once in the copy with only the files that zexplore reads. It writes `reported.jsonl` and `complete.jsonl` for the [plan for unseen code](../../docs/evaluation/unseen-code.md), and prints only numbers.

**It stops at the first answer that could make a list look whole when it is not:** one that failed, that a limit ended, or that names files that changed since they were indexed. It then writes nothing. Files that the engine skips by design, such as links and submodules, do not stop it. It prints how many answers had them.

**What the lists cannot hold:** uses of a file's own module, because no name leads to it. Sites without a certain target, uses of something outside the repository, and overrides are left out on purpose.

Use a release build. The engine compares the whole repository with its index for every question.
