# zexplore-ask

Asks the query engine many questions in one run and writes the answers in the form that the two accuracy scorers read (EXP-ACC-001, EXP-ACC-005). It scores nothing. Nothing depends on it, and it is not published.

It uses only the engine's public interface, so it sees what any caller sees.

```sh
zexplore-eval score questions corpus/fixtures > questions.jsonl
zexplore-ask answers questions.jsonl --fixtures corpus/fixtures --work <empty dir> --out <folder>
zexplore-ask sample --repository <dir> --copy <dir> --work <empty dir> --out <folder> [--threads <n>]
```

- **`answers`** makes a Git repository of each fixture in the work directory. It writes `results.jsonl`, which is each question with the engine's answer as `result`.
- **`sample`** asks for the uses of every name that the repository defines: in the repository, in the copy with only the files that zexplore reads, and for each file that defines the name, in the folder of that file. It writes the files below for the [plan for unseen code](../../docs/evaluation/unseen-code.md).

| File | One line for each | Content |
| --- | --- | --- |
| `reported.jsonl` | Use that the engine reports in the repository | `site`, `target`, `module`, `evidence` |
| `complete.jsonl` | Name, in the repository and in the copy | `name`, `scope`, `operation`, `complete` |
| `folders.jsonl` | File and name that it defines | `file`, `name`, `symbols` (how many of that name it defines), `operation`, `complete` |
| `definitions.jsonl` | Definition that the engine gives for one of the names, in the repository | `name`, `definition`, `kind`, `evidence` |

In `complete.jsonl` and `folders.jsonl`:

- A complete answer also has `definition` and `uses`, as places.
- `reasons` lists why an answer is partial, as the engine's codes.
- `unresolved` holds the sites that the answer names as unresolved, and their `total`. The engine lists 20 at most. So if `total` is higher, nobody can say from this answer whether it disclosed another site.

**Both also write `run.json`** and print it: the commit that the program and its engine were built from, the kind of build, and the SHA-256 of each file. The commit ends in "with changes" if the sources were not those of the commit.

**For `sample`, `run.json` also counts the places in the lists** (`places`), and those that are nowhere in the source that was indexed (`places_that_do_not_exist`): no such file, line or column, or inside a character. That number must be 0. Anything else is a defect of the engine. On a sealed repository, stop before the draw and tell the project lead.

**It never prints a name, a path or an answer,** because whoever runs it on a sealed repository may not see them. An error gives the number of the question, and a crash only the place in our code. Only for the fixtures, which are public, it names the fixture.

**It stops at the first answer that could make a list look whole when it is not,** and then writes nothing:

- one that failed, or that a limit ended
- one that says that files changed since they were indexed
- one that says that a file was skipped, unless it is a link or a submodule. The engine never follows those. `answers_with_links` counts the answers that had them.

**What the lists cannot hold:** uses of a file's own module, because no name leads to it. Sites without a certain target, uses of something outside the repository, and overrides are left out on purpose.

**`sample` can take an hour,** because the engine compares the whole repository with its index for every question. So use a release build.

- It asks 4 questions at a time, or as many as `--threads` says. The lists have the same bytes either way.
- It says on stderr how many questions of each part are answered.
- After every 512 questions it keeps the answers in `answers.jsonl` in the work directory. If it was stopped, run the same command again: it goes on from there, and writes the same bytes as a run without a stop.
- It refuses to go on if the program or a file in the repository or in the copy is another one.
- `answers.jsonl` holds names, places and answers. For a sealed repository, keep the work directory as closed as the lists, and delete it afterwards.

Neither command replaces a file that is there already.
