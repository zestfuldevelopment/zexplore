# Accuracy on unseen code

[Requirements](../requirements.md) · [Verification](../verification-matrix.md) · [Graph semantics](../design/graph-semantics.md)

**Plan, version 7.** As of 26 December 2026, the six repositories are sealed and the frozen engine is being run on them (step 4). The tool's `claims` command, part of that step, computes the seeded draw in memory, but no drawn unit has been written or shown, nothing has been labelled or scored, and no answer has been opened. [What changed](#versions) is at the end. It covers part of the evidence for [EXP-ACC-001](../requirements.md#exp-acc-001), [EXP-ACC-002](../requirements.md#exp-acc-002) and [EXP-ACC-005](../requirements.md#exp-acc-005) in ZE-M1.

The labelled fixtures are tiny, and the parser spike was tuned on them. Passing them shows no known error. This sample estimates how often the ZE-M1 engine is right on real code that nobody tuned it on. For each language it asks:

1. **How often is a reported reference wrong?** This has a floor.
2. **How many references and definitions does the engine find?** This is published without a floor.
3. **Does it call an answer complete that left something out?** This has a floor. It is asked for TypeScript and Python only, because the engine [never calls a Rust answer complete](#no-whole-answers-for-rust).

## New repositories, not the nine pinned ones

The nine pinned repositories have been seen. The spike ran on all of them, and [three resolver defects](tree-sitter-scip.md#defects-found-by-running-on-real-repositories) were found and fixed that way. Hiding which lines we label would not undo that. The ZE-M0 questions also ask about them, so using others keeps this work away from the frozen answer key.

explore-corpus chooses **six new public repositories, two for each language**: one with 10,000 to 100,000 lines of the language, and one with more. Each one

- has a licence that allows publishing paths, positions and names from it
- is not a pinned repository, a fork or copy of one, or a package in a committed `Cargo.lock`
- is not named in this repository, nor on the project board as far as explore-corpus knows.

**So that nobody can pick an easy one:**

1. For each of the six places, write down one public search query, run it once and keep every result. Record the digest of the six queries and result lists here before looking at any repository.
2. Order each list by the SHA-256 of `<that digest>:<URL>`. Write URLs as `https://github.com/<owner>/<name>` in lower case, without a suffix.
3. Take the first that meets the conditions, at the head of its default branch. Note why each earlier one was passed over.

## Who may see what

| Who | Repositories and positions | Labels |
| --- | --- | --- |
| explore-corpus, first labeller | Yes | Yes |
| A new Gemini session for each repository, or several, second labeller | Yes | Only their own |
| explore-review on Gemini and explore-research on Claude, the two readers who settle differences | Yes | After both labellers are finished, and without names. Until both have decided, not the other's decision. |
| explore-review, who also checks labels | Yes | After both labellers are finished |
| Every session that writes, times or changes the engine | Not before scoring | Not before scoring |
| explore-eval, who writes the draw and the scorer | Not before scoring | Not before scoring |
| explore-lead, who names the engine commit | Not before scoring | Not before scoring |

explore-review also reviews engine changes, and must not use what they know about the sample there. They start the sessions of the second labeller, but label nothing in them and do not read them before their own decisions are written. explore-research reads neither the ticket of this sample nor any label before that.

**Models, for TypeScript.** explore-corpus and explore-research run on Claude. The second labeller, and explore-review as reader and checker, run on Gemini Neon (Low), in new sessions. explore-review reviews code on another Gemini model, and starts a new Neon (Low) session for its part here.

All strands share one machine and one account, so this rests on people keeping to it. Nothing enforces it. Those who know the names tell nobody else, on the board or elsewhere. Anyone who sees them early says so, and the report repeats it. The sealed files stay in one durable folder outside every worktree, which the ticket names.

## Order of work

1. **Trial** on a pinned repository, to measure the effort (below).
2. **Freeze the tools.** The draw tool and the scorer are merged, with tests.
3. **Seal the repositories.** Record the digest of the six URLs and commits here. It is the seed of every draw.
4. **Freeze the engine.** explore-lead names a commit on `main`. explore-corpus runs it on the six repositories, and on the copies for D, and records the digests of its whole output, which `run.json` lists, without opening the answers. For TypeScript and Python they then run `claims` in each repository, which says [whether D can show anything](#too-few-complete-answers).
5. **Draw and label,** one language at a time, TypeScript first and [within its limits](#budget-and-start). Record the digest of the labels here before anything is compared.
6. **Compare the engine's files** with the digests from step 4. They already hold the answers to every question of D and E, so the engine is not asked again.
7. **Score once,** then [check the labels](#labelling) and work the result out again with the corrections. The report gives both. Publish the repositories, draws, labels, engine output and results together, whatever they show.

If the engine changes afterwards, this sample has been seen, and a new claim needs a new sample.

## What counts

[Graph semantics](../design/graph-semantics.md) decides what a symbol and a reference are, and it also decides wherever this plan says something else. **For this sample that is its text as merged with [PR 196](https://github.com/zestfuldevelopment/zexplore/pull/196),** not the text at the frozen engine's commit: labellers and readers follow it. A later change of it doesn't count for this sample unless explore-lead decides so in writing, before any score. For this sample:

| | Counts | Does not count |
| --- | --- | --- |
| **Reference** | An edge of kind `calls`, `references`, `imports`, `re_exports` or `implements` to a measured symbol, `dispatch` included | `overrides`, the name in a definition, locals and parameters, external and unresolvable names |
| **Definition** | A symbol of any kind except `module`. Fields, enum members and functions inside functions are symbols. | Locals and parameters |

**Four things are not measured,** and the report says so:

- **Modules,** in import paths and elsewhere, including TypeScript namespaces and Rust modules with their body in the same file. Their members are measured. Uses of a module are references, but the labels do not cover them. In `from a.b import c`, only `c` can count, and only if it is not a module.
- **Attributes that only a method assigns,** such as `self.x = …` in Python. They are common, but no single place defines them.
- **Keys of an object literal that have a value,** such as `{ m: f }`, if they name no declared field. A method with a body, `{ m() { … } }`, is a symbol.
- **Fields that only a string declares,** such as an entry of `_fields_` in a Python `ctypes` structure, or `namedtuple("P", "x y")`. The line with the string holds no definition of them, and a use such as `p.x` is unmeasured.

A name is **unmeasured** only if the labeller finds no measured symbol that it refers to. How it looks does not decide. A key can name a declared field, and `self.x` can name an attribute or method that the class or a base class declares. Then it is an ordinary reference.

**A name from outside the repository is `external`,** and never unmeasured. That includes the name of a module, such as `struct` in `struct.pack`. Only the repository's own modules are unmeasured.

**The name of a keyword argument,** such as `size` in `f(size=1)`, belongs to what is called:

| What is called | Label |
| --- | --- |
| A dataclass of the repository, where the name sets a field | A reference to the field |
| Another function or class of the repository | `local`, because it names a parameter |
| Something from outside the repository | `external` |
| The source does not say | `unresolvable` |

**One name can refer to two symbols,** as in the shorthand literal `{ name }`, which can name a value and a field. The label lists both. In A, either is right. In B, the name counts as found only if the engine finds both. A name can also define one symbol and refer to another: in `const { name } = c` at the top level of a file, `name` is a new constant and can be a use of a field. The label says both, and the unit counts as a reference.

**The new name in an import, export or re-export,** such as `p` in `import { parse as p }`, is no reference, because `parse` before it is the site. In B it does not count. In A a draw that points from it to the target of the import is left out, and one that points to anything else is wrong. Later uses of `p` are ordinary references.

**One import can reach several TypeScript files.** It does only if `tsc`, Node or a bundler can load each of them from these sources, so a file that all of them pass over is not one. There are four forms:

1. The declarations and the code that runs are different files: a folder's `types` and `main`, or a `.d.ts` file beside a folder.
2. A package's `exports`, `imports` or platform fields name different sources by condition or platform.
3. `moduleSuffixes` picks another file than the plain name.
4. `typesVersions` redirects to another file than the plain path.

The source does not say which file runs, so any one of them alone would be a wrong label:

- A use of such an import gets **one reference entry for each file that can be reached,** not an `unresolvable` one, and the note `# several files`, on a unit's entry and on a `site` line alike. The readers keep the note.
- The site belongs to the whole answer about the symbol in each of these files, in D and, if it lies in the folder asked about, in E. So a complete answer that leaves it out counts as a miss.
- In A, a link to any of these files is right, **also one with stronger evidence than `inferred`, although graph semantics allows `inferred` at most here.** That is lenient towards the engine, so the [report](#what-is-reported) shows how much it decides.
- In B, the unit counts once, and as found only if the engine links every one of them, as for [one name with two symbols](#what-counts). "Not found" can therefore mean that one of two links is there.
- Where the symbols in these files have one name, D's answer about the name is never complete, so D cannot test it.

**A symbol can have several declarations:** overload signatures with one body, a getter and a setter with one name, or TypeScript declarations that merge, such as two interfaces or a function and a namespace. The body of the overloads is the definition, and so is the first of a getter and setter. For merged ones, graph semantics says which it is. The label also names the others, and pointing to any of them is right. In C a line with only another declaration defines nothing.

**Two definitions with one name in one file** are two symbols, for example after a redefinition in Python or under two `#[cfg]` conditions in Rust. A use refers to one of them only if the source shows which, by the rules in graph semantics. Otherwise it is `unresolvable`.

**A TypeScript type and a value can share a name without merging,** such as `interface Config` and `function Config`. They are two symbols, and the place of a use shows which one it means. An import, export or re-export of the name means both, so it gets two entries.

**Constructing a class** is a call to the class. If the engine names its constructor instead, that is right too. So the label is the class, and adds the constructor if the class itself has one: `also <place> constructor` in TypeScript, and in Python `also <place> __init__`, `also <place> __new__` or both. An inherited one is not added.

**In a Python module,** the target of a `for`, `with` or `except` is no symbol, so it is `local` there and where it is used. If a module variable is assigned again, only the first assignment is its definition.

**A call through a field, a key or a computed key gets two entries,** one for the name and one for the call. The call is always `unresolvable`, even if only one function is ever stored there.

| Call | Entries | In A, the engine is |
| --- | --- | --- |
| `self.handler(text)`, where the class declares `handler` | A reference to the field, and `unresolvable` | Right if it names the field, wrong if it names a stored function as certain |
| `handlers.yaml(text)`, where `yaml` is a key that no type declares | `unmeasured`, and `unresolvable` | Left out if it names the key, wrong if it names a stored function as certain |
| `handlers[name](text)`, where `handlers` is a constant and `name` is computed | A reference to the constant, and `unresolvable` | Right if it names the constant, wrong if it names a stored function as certain |

## What is drawn

The draws cover files of the repository's language, tests included. Files that the repository's `.gitattributes` marks as `linguist-generated` or `linguist-vendored` are left out and listed. Nothing else decides that, so nobody has to judge it. Files that Git takes for binary, because one of their first 8,000 bytes is zero, are left out and listed too.

**A file that is not valid UTF-8 is read like any other,** with a `?` for each invalid byte. Columns count bytes, so they stay right. This holds for sites, targets and labels alike, and the sealed file lists these files.

- An **identifier** is a whole name in code, outside comments and strings. Reserved words do not count. Code inside an interpolated string, such as `f"{parse(x)}"`, does.
- A **line** is a physical line that holds at least one identifier.
- The draw tool finds both with its own small lexer, not with the engine's parser. It keeps words that are keywords only in some places, such as `type` or `async`. Where one is a keyword, the labeller writes `none`.
- **Order of B and C:** sort by the SHA-256 of `<seed>:<draw>:<URL>:<path>:<line>:<column>`, with column 0 for a line. Break ties by path, line and column.

| Sample | Drawn from | For each repository | For each language |
| --- | --- | --- | --- |
| **A. Reported references** | Every reference in the frozen output from one of these files to a place in the repository, as a pair of site and target | Until 77 count | 154 |
| **B. References in the source** | Identifiers, in order | Until 50 are references to a measured symbol | 100 |
| **C. Definitions in the source** | Lines, in order | Until 20 hold a definition | 40 |
| **D. Whole answers,** not for Rust | The lines from C that hold a definition, in order | 10 symbols | 20 |
| **E. Answers in a folder,** not for Rust | The answers about one folder that the engine calls complete, in order | 10 symbols | 20 |

- **A has its own order.** List every distinct pair of site and target once, sorted by the path, line and column of the site and then of the target. Draw number `i`, from 1, takes the pair at position `h mod N`, counted from 0. `h` is the SHA-256 of `<seed>:A:<URL>:<i>` read as one big-endian number, and `N` is the number of pairs. If the engine reports a pair more than once, its strongest evidence class is graded. If it names both a file and a symbol at line 1, column 1, that counts as naming the symbol, and explore-review looks at the place.
- **A is drawn with replacement,** each time from all of the repository's reported references. One that is drawn twice is labelled once and counted twice. Candidates that the engine offers for an unresolved site are not reported references. This keeps the draws independent, which the floor needs.
- **A leaves a draw out only if both are true:** the name at the site is unmeasured, and the place the engine points to holds no measured symbol. If only the first is true, the engine has named a wrong target, and the draw counts as wrong. The draws go on in order until 77 count. The report gives the number left out, and says that the floor speaks only for the reported references that count.
- **That does not favour the engine.** Whether a draw is left out depends only on that reported reference, not on the draws before it. So the first 77 that count are still independent draws from all reported references that count. A draw that is wrong because it names a measured symbol is never left out.
- **A stops after 385 draws in a repository,** five times the quota. If fewer than 77 count by then, the repository is undetermined, and what was found is published without a claim. If a quarter of the reported references count, 385 draws reach 77 about 99% of the time. If only a fifth do, about half the time.
- **A holds what a caller can get.** The engine is asked for the references to every name that the repository defines, and all answers are joined. No name leads to a file's own module, so a reference that the engine links to one is not in A.
- **B and C skip nothing.** Every unit up to the last one gets a label, if only "local", "external" or "no definition". B says nothing about wrong reports: stopping at the 50th true reference would make them look rarer than they are.
- **In C the unit is the line.** It counts as found only if the engine finds every definition on it. The report says how many lines hold more than one.
- **D takes the first definition on each line** and asks for all its references. A symbol whose name appears more than 60 times in the repository's code is passed over, so common names are under-represented. At most 2 of the 10 may have a name that appears nowhere but in the definition, and further ones are passed over. If fewer than 10 are left, C's draw continues for D only.
- **Why at most 2 of those:** if nothing else names the symbol, an answer can leave nothing out. The trial drew two symbols, and both were like that: test functions, which a test runner finds by their names. A few stay in, because "no uses" is an answer too. The rule counts names by their text and does not look at the engine's output. The draw tool does the counting, and it is frozen before the draw. A symbol that other files import only under another name, such as some default exports in TypeScript, also counts as one of these.
- **D asks about each symbol twice:** in the whole repository, and in a copy that holds only the files zexplore can read, which are those in a supported language and the listed [data files](../design/graph-semantics.md#data-files). One other file anywhere makes the answer for the whole repository partial, so without the copy there might be no complete claim to test. A listed data file that zexplore searches as text must also be valid UTF-8 without a zero byte and no program, and XML or SVG in it may hold no code and no link to another file, as graph semantics says. In doubt an XML or SVG file is left out: any instruction but the XML declaration, any document type but a bare one and the two published for SVG, and a character written as a number in an attribute or style are enough. One image with a name like `photo.txt` would otherwise make every answer partial. A file in a supported language stays in the copy even if it is not UTF-8, since reading it is the engine's task. So do images and fonts on the list, which zexplore does not search. Symlinks and submodules are left out. The tool makes the copy in the same way for every repository, from the names and bytes of the files and never from what the engine did with them. It lists what it left out and why, and makes one Git commit in the copy, because the engine calls no answer complete without Git. It needs no further labels: the right answer is the same list, without uses in the files left out.
- **A use can depend on a file that was left out,** for example when a TypeScript file imports the symbol through a JavaScript file. In the copy, nothing says any more what that name refers to. So the labeller adds `via` and the path of the file to every such use, and in the copy it is neither expected nor wrong. The report gives their number. In the whole repository they count like any other use.

**The engine can also report a site that is no name.** B never draws one, so on the list it would show where it came from. Therefore:

- **Every list also gets some other words,** one for every ten draws of A and B, taken by hash from comments, strings and keywords. They are labelled like the rest and count for nothing.
- **A site where no name or word starts** is on no list, because it can name no measured symbol. If the engine points to a whole file from there, the draw is left out. Otherwise it is wrong.
- **`r#`, `#` and an opening quote** are not part of a name. A position that includes one is moved to the name behind it.

### No whole answers for Rust

**Rust gets A, B and C, with the same sizes and floors, but neither D nor E.** A macro that is not expanded can define a name or use a symbol without the engine knowing. So in ZE-M1 every answer that covers a Rust file is partial, and there would be no complete claim to test. Labels for whole answers cost the most, and here they would show nothing. The same holds for a folder.

**The report says for Rust:** "Complete answers about references: not tested, because the engine never gives one." That is not a pass. ZE-M1 cannot claim this accuracy for Rust, and the matrix row stays open for it.

**This is checked before any draw.** The finished engine answers the questions of the [first count](#trial) in the pinned Rust repositories and their copies. If it calls even one of those answers complete, D and E come back for Rust in a new version of this plan.

### Too few complete answers

Only an answer that claims to be complete can be falsely complete. On 2026-12-23 the unfinished engine was asked for the references to 2,830 names in copies of the nine pinned repositories, and **none of its answers was complete.** So D will probably have nothing to test, and its labels cost the most.

**D is only about references.** The engine can call an answer about definitions complete where no answer about references is. Such answers are not counted here, and `claims` refuses them. If the report mentions them, they stand on a line of their own that says "definitions", and says that they show nothing about references.

**At least 5 complete claims that are a test are needed in each repository,** so 10 for a language. With 10, finding no failure still allows a rate of up to 26%. With fewer, the result is **"not shown"**, and never a pass. explore-lead approved this number on 2026-12-23, before the draw. It does not go down later.

**`claims` counts the complete answers about references from the engine's output,** for the whole repository and for the copy:

| When | What it counts | Enough if |
| --- | --- | --- |
| Before any label | All names that the repository defines and that appear 2 to 60 times | At least half of them have a complete answer, which is 5 of 10 |
| Once the lines of C are settled, and before any whole answer is labelled | The symbols that D asks about, without those that nothing else names | At least 5 have a complete answer |

- **The whole repositories and the copies are judged apart,** and each needs enough in both repositories of the language. If neither has that, no whole answer is labelled in that language. explore-lead tells the project owner. `draw.json` then gives the reason, the sealed file repeats it, and the report says "not shown" with the number.
- **If only one of them has it,** D is labelled, and the report says "not shown" for the other.
- **Everything else goes on.** A, B, C and [E](#questions-in-a-folder) do not need D. They are labelled first, so no tokens go into D before both counts are known.
- The labellers may hear "enough", but not how many, and nobody hears for which symbols.

### Questions in a folder

A user can also ask who uses a symbol in one folder. In the pinned repositories, the unfinished engine called some of these answers complete, but none about a whole repository. So **E tests the claim `complete` directly:** it is drawn from the answers that make it, as A is drawn from the reported references.

- **The folder** is the one that holds the symbol's file, with all folders below it. The path alone decides that. A symbol in a file at the top of the repository has no such question.
- **What is asked:** `references` for each file and each name that it defines: `"target": {"name": <name>, "path": <file>}` with `"scope": [<folder of the file>]`. So a name that several files of the folder define is not lost, although it is a harder case. Definitions outside the folder do not matter here, because the engine looks for the symbol in the scope only.
- **A file that defines several symbols of one name,** for example two classes with a method `load`, is asked once for all of them. The engine never calls such an answer complete, so E does not hold it. The report gives their number among the questions that can be a test.
- **What can be a test:** the name appears 2 to 60 times in the folder, in code of the repository's language and with its definition. Otherwise an answer could leave nothing out, or its labels would cost too much. Files that the draws leave out hold no symbol of E.
- **The order:** sort the complete answers that can be a test by the SHA-256 of `<seed>:E:<URL>:<file>:<name>`. The first 10 are labelled. With 5 to 9, all are. With fewer, none is, and the result for that repository is "not shown".
- **The label** is every use in the folder, in the form of a [whole answer](#labelling). The tool refuses a use outside it. A use in the folder that is linked through a file outside it is on the list, because the index holds that file.
- **`none` instead of a list** says that no measured symbol is defined at the place. Such a question has no right answer, so it is no test. It stays among the 10, and the report gives the number.
- **There is no `same`,** because a complete answer has one symbol, and the labeller sees each question alone.
- **The second labeller** answers the first and the sixth. Differences, doubts and the check are settled as for whole answers.

**The labellers are not told** that the engine called these answers complete. They get the name, the folder and the question, and neither the sheets nor the tool's messages say more. This plan is public and does say it, so their instructions do not point here for E. Only those who label see which names were drawn, until the labels are sealed.

**This does not say how often the engine is complete.** The report gives that share beside the result: the complete answers among all that can be a test, counted without labels.

**A folder is an easier case than a repository, and a small one more so.** For the symbols of each repository the report gives the number of files of the language in the folder, and how many symbols have a labelled use outside the file that defines them. There is no minimum for either, because it would be chosen after seeing the pinned repositories.

**How the rule was chosen,** observed on 2026-12-23 with the unfinished engine, in a release build on Linux ARM64. The counts are symbols named 2 to 60 times in the folder. About 80 names were asked in each folder, and names were found with a simple pattern, not with the draw tool. They were asked by name alone, so a name that several files of the folder define got a partial answer. Asked with the file, and for every name, the engine gave 376 complete answers to 1,455 questions in glm-acp-agent (by name alone 318 to 1,231) and 58 to 266 in vercel-error (57 to 248). So there is more to draw from, and the share stays about the same.

| Repository | Folder of the file | One folder higher | Highest folder with only readable files |
| --- | --- | --- | --- |
| vercel-error | 38 of 191 | 0 of 130 | 0 of 70 |
| glm-acp-agent | 48 of 246 | 0 of 66 | 0 of 66 |
| vue-core | 171 of 1,177 | 16 of 739 | 36 of 783 |
| chibi-yomi | 31 of 91 | 2 of 56 | 3 of 26 |
| s7commplus | 76 of 187 | 19 of 73 | 65 of 127 |
| django, 132 of its 684 folders | 60 of 283 | 7 of 66 | 18 of 74 |

At 15% to 20% in TypeScript, the 10 symbols of D would give about 2 complete answers, and 5 are needed. So E has symbols of its own.

### What the labellers see

The labellers get A and B as one mixed list of positions. They are not told which draw a position came from, or what the engine said. The draw tool writes only positions. Its messages and errors never show engine output or name the draw. It hands out positions in batches, reads the labels, and says only whether more are needed. How large the batches are is below.

### Batches

**The first batch of each repository has 90 draws of A, 200 names of B and 220 lines of C.** Every unit of a batch is labelled, also after its quota is full, so a batch that is too large costs more than one more round.

- **When `next` says that more names are needed,** the next batch adds 100 names and 15 draws of A. The tool says "names" also when A is short, and not which of the two, because that would show where a unit came from.
- **When it says that more lines are needed,** the next batch adds 100 lines. It names one shortage at a time, so explore-corpus adds the 100 lines to a batch for names too, if fewer than 20 lines in `settled.txt` hold a definition.
- **A later batch goes through the same steps.** Its units have higher numbers. Each reader adds the entries for the new units to their file, keeps the earlier ones, and publishes the new digest before they see the other's.
- **A labeller or a reader takes a repository's later batches in the session that they have,** until it holds about 200 units, so that a batch does not pay again for reading the rules.

## Labelling

- Follow [graph semantics](../design/graph-semantics.md): kind, target, resolution and `requires`. Labels come from reading the source. A text search may find places to read. The output of zexplore, the spike, SCIP, a compiler or a language server may not be used.
- **The lines of C are entered 30 or more to a reply,** from the sheet, which shows each line. A line is entered from the sheet alone only if it shows by itself whether a name is defined on it, as a call shows that none is, and `interface Options {` that one is. Otherwise the labeller first reads the file around it. So `name: string;` can be a field of an interface, a parameter, or a member of a type literal, which is no symbol. What is still undecided after that is `unsure`.
- **Unresolvable and `dispatch` sites** are labelled as such, without a list of candidates. If the engine offered candidates there, explore-review judges those after scoring.
- **Whole answers** list every site that names the symbol, including uses through import aliases and re-exports, which a search for the name misses.
- **The second labeller runs on another model than the first,** in a new session for each repository, or in several if [the cost asks for it](#budget-and-start). In the first trial both ran on the same one, and agreed on 31 of 31 units, which proves little.
- **They** label one unit in five again, the first in a new hash order, without seeing the first labels. That covers every kind of unit, including "local" and "no definition". Of the whole answers, it is the first and the sixth in the order of D, and the same in E.

**Each unit gets a short entry.** The tool numbers the units and shows each with its place, the marked name, and its source line with the name marked again. It reads a plain text file with one line for each fact:

```text
17 text local
18 json external   # imported on line 2
19 options unmeasured
20 parse_config definition
21 parse calls src/config.rs:12 syntax
22 load_old calls src/legacy.rs:7 parse_config syntax   # imported under another name
23 read dispatch calls src/source.rs:4:8 types
24 handler unresolvable
25 name references src/loader.ts:5 syntax
25 name references src/source.ts:9 types
26 convert references src/plugin.ts:3 types
26 convert unresolvable
27 load_old alias src/legacy.rs:7 parse_config
28 load calls src/load.ts:14 syntax also src/load.ts:12 also src/load.ts:13
40 none
41 defines parse_config
42 defines parse_fast expansion
50 site src/loader.rs:9 calls
50 site src/start.ts:4 calls via src/compat.js
50 end
51 same 50
```

- **17 to 28 are identifiers.** Each entry repeats the marked name after the number, and the tool refuses any other. In the second trial `p` in `p.default` was labelled as if `default` were marked, and nothing noticed. `definition` is the name in a definition. `none` is a keyword, or a word in a comment or string that the program does not use as a name. Such a word is never `unmeasured`, so a reported reference there always counts. A quoted key or path that does name something is labelled like any other name. 25 refers to two symbols. 26 is a call through a field. 27 is the new name in an import, with the symbol that it stands for. 28 calls a function with two overload signatures, given after `also`. **40 to 42 are lines.** A line that holds two definitions has two entries. In 42 a Rust macro makes the definition, so it needs `expansion`. **50 is a whole answer,** closed by `end`. **51 is another declaration of the symbol in 50,** such as an overload. It does not count, and the next symbol takes its place. Only the first labeller writes this. The second one does not see the other symbols and always answers in full, and that is compared with the answer for 50.
- **A unit that says `(whole line)`** asks only which symbols are defined there. Uses on the line do not matter. `const a = parse(b)` at the top level of a file gets `defines a`, and `parse(b)` alone gets `none`.
- **A quoted name of several words,** such as `'aria-label'`, is labelled at its first word. Any later word gets `none`.
- **A name that a framework makes from another,** such as `onUpdate` from the key `update`, is `unmeasured`, because no declaration has that name.
- **A name from generated code that is not in the repository** is `external`.
- **`via` is only for a use that needs a file zexplore cannot read.** A path through an ordinary file of the repository gets no `via`, and the tool refuses it.
- **A key of a Python dict defines nothing.** In `{"m": f}`, `"m"` is a string and gets `none`. The name `f` is labelled as usual.
- **What stands before the dot decides** what a member needs. Rust's `::` counts as a dot.

| Before the dot | Example | Needs |
| --- | --- | --- |
| A module or namespace, also under an alias | `config.parse_config(text)`, `geometry.area()` | `syntax` |
| A class | `Loader.create()` | `syntax` |
| An enum | `Color.RED` | `syntax` |
| An instance whose type the source shows: a variable, parameter, field or expression | `source.read()` with `source: Source`, `MemorySource().read()`, and in Rust `MemorySource.read()` on a struct without fields | `types` |
| An instance whose type the source does not show | `source.read()` with an untyped `source` | The label is `unresolvable` |
| `self`, `this` or `cls` as the enclosing type's own receiver | `self.load()` | `syntax` |
| `self` or `this` as something else | `this.load()` in a `function` inside a method | As for an instance |
| `super`, if the source shows which base class is meant | `super().load()` | `syntax` |

- **Two things in Rust come first.** A name inside a macro call, such as `format!("{}", config::parse(text))`, needs `expansion`. A method that is found only through a trait or `Deref` needs `types`.
- **The fixtures label** modules, instances and macros in this way. When this version was written, no fixture had a class, enum, namespace, `self` or `super` before the dot, so those rows rest on [graph semantics](../design/graph-semantics.md#least-evidence) alone.
- **`export * from "./x"` names no symbol,** so it is no site of the symbols that it passes on. `export { parse } from "./x"` names one, and is a site.
- **`unsure`** instead of a label says that the labeller could not decide, as in `17 text unsure`, `40 unsure`, or `50 end unsure` for a whole answer. A note says what is unclear. The two readers settle every such unit, also one that only one labeller had. **`unresolvable` says something about the source, not about the labeller:** it is only for a use where the source leaves more than one target, or none that can be named. A hard case that is labelled so by mistake would make a right answer of the engine count as wrong.
- **A definition** is `defines name`, or `defines name:column` if the name occurs more than once on the line.
- **An answer in a folder** has the form of 50, or `50 none`.
- **A place** is `path:line` if the name occurs once in the code on that line, or once in its text if it is not in the code, `path:line name` if the name there differs from the one at the site, and `path:line:column` if that is still ambiguous. The tool works out the column.
- **A note** after `#` is not scored. The readers see it when settling. If an identifier's entry names no place, its note gives the line that shows it, such as the declaration of a parameter or the import of an external name. `none` and `definition` need no note.
- **An error** gives the unit number and one of these causes: no entry, not a valid entry, no such place, ambiguous, not the marked name, not in the folder, not what the readers decided, or changed after it was fixed.

**Agreement** is published for each language in three parts:

- whether a unit is a reference or definition in the repository, over all units labelled twice
- which target it has, over those that at least one labeller called a reference or definition. A unit that only one of them called that is a disagreement here and in the first part.
- what is needed to find the target, such as `syntax` or `types`, over the references where both name the same target, and those where a labeller was unsure. It has a count of its own because it decides whether the engine's evidence is overclaimed.

**`unsure` counts as not agreed** in each part that the unit belongs to, even if both labellers wrote it. So a doubt can lower these shares and never raise them.

**Two readers settle the differences,** explore-review on Gemini and explore-research on Claude. One reader alone could lean to the answer of their own model.

- The tool shows them the two answers in random order, without saying whose they are. The way an answer is written could still give that away.
- They also settle what a labeller was unsure of. They cannot be unsure themselves.
- Each reader decides from the source, alone, and may give a third answer. They write their decisions to a file and publish its digest before they see the other's.
- **If they agree, that is the label.**
- **If they do not, both decisions stand,** and the [rule for them](#if-the-readers-do-not-agree) says what that means for the result.

**explore-review also checks labels that nobody disagreed on:** a random 10%, at least 40 for each language, which is 20 for each repository over all batches. Half of those are labelled references or definitions. Of the whole answers that only one labeller gave, they check one in ten.

**The report gives the errors that the other model found** as figures of their own: how many of the first labeller's answers both readers rejected, how many of the second one's, and how many labels the check corrected. It also says how often each labeller was unsure, which is no error.

**Only the settled labels fill the quotas.** After the readers have settled the differences and the check is done, the draw tool counts again from the start of the order. A is the first 77 draws that count, in each of the three results, B the first 50 identifiers that qualify, C the first 20 lines, and D the first 10 symbols from those lines, except in Rust. If too few qualify, the next units in order go through both labelling steps, the settling and the check, until the quota is full. If more qualify, the later ones are published but not counted. If a repository runs out of units, take all it has and use the interval for unequal numbers below. Then the labels are sealed. Nothing is added or dropped after that.

**The places that A's unmeasured sites point to** are looked at once those sites are settled, because the labellers must not see them. If the engine reported the kind `module` at line 1, column 1, it means the whole file, and the tool takes that as unmeasured. A namespace has a name, so it is looked at like any other place. For the rest, explore-review gets each place once, in random order, without the sites or how often it was drawn, and says whether it holds a measured symbol. That answer is used again if the place comes up in a later batch. The tool keeps the link between places and sites to itself. A place that cannot be settled is not evidence that nothing is there, so its draws count, as wrong. The labels of those sites cannot change after that. Naming only those would show which they are, so the tool fixes the labels of every unit handed out so far. If fewer than 77 draws then count, the next ones go through the same steps.

**The tool** is `sample` in [the corpus program](../../corpus/repos/verify/src/sample/commands.rs), which lists its files. The [steps](#steps-with-the-tool) are below. It counts the agreement, prepares what explore-review looks at, says what is still missing, and seals the labels. It refuses a folder inside a Git worktree. If a label or an answer in D or E changed that was neither in dispute nor checked, the sealed file says how many did, for each of them apart. The report gives these numbers.

**If there are fewer cases to check than asked for,** check all of them, and fill the gap from the other half where there is one. The report gives the number asked for and the number checked. This also holds for the check after scoring.

If agreement on the target or on what is needed is under 90% in a language, or more than 5% of the checked labels are wrong, find the cause. The rule that caused it is then clarified in a new version of this plan, because labelling again by the same rule would only repeat the error. After that, and only if the project owner agrees, that language is labelled again in full, before scoring.

**After scoring,** a label error would count against the engine, and the floor allows only three wrong answers. So explore-review reads the source again for every answer in A, D and E that was graded wrong or overclaimed in any of the three results, and for every label that proves a complete answer false, and sees both targets without being told which is the engine's. To avoid correcting only in the engine's favour, they do the same for as many answers graded right, and for at least 20 in each language. If one of those turns out wrong, they check all of A in that language. Every correction is listed beside the original label, and the result is published before and after the corrections. A correction applies wherever that position is used. If one changes whether a unit in B or C qualifies, the unit leaves the count and is not replaced.

**In A, a correction never removes or replaces a draw.** If it changes whether a draw counts, that draw is wrong in the corrected result, once for each time it was drawn:

| Correction | In the corrected result |
| --- | --- |
| A draw that counted no longer does | It stays among the 77, as wrong. That is the worst that a replacement could have been. |
| A draw that was left out does count | It is added to the wrong answers, even if the engine turns out to be right, and the 77 stay as they are. This is stricter than needed, so that no judgement after scoring can help the engine. |

The floor still allows at most 3 wrong answers in the language, the added ones included. So a change in what counts can only make the corrected result worse.

### If the readers do not agree

**A disagreement between the readers never improves a result.** Every result that a floor uses is worked out three times, and the worst of the three is the result:

1. with the decisions of the first reader alone
2. with those of the second reader alone
3. strictly, where the engine has to match both

"Not met" is worse than "not shown" and "undetermined", and those are worse than "met". The same holds for the results after corrections. This is what the strict one means:

| Part | If the readers do not agree |
| --- | --- |
| **A, whether a draw counts** | It counts if either says so. If only one of them does, it is wrong. |
| **A, the target or what is needed** | The answer is right only if it is right by both, and overclaimed if it is by either. |
| **B and C** | The unit counts if either calls it a reference or a definition. It is found only if both do and the engine finds what both say. Among those that need only syntax it counts if either says `syntax`. |
| **D, whether something was left out** | A complete claim must hold the uses that either reader lists. |
| **D, whether a claim was a test** | Only if both readers list at least one use. |
| **E** | As in D, for the uses in the folder. `none` lists no use. |

- **In B, C, D and E the strict result is always the worst of the three,** because over the same units it counts at least as many cases, finds at most as many, and has at most as many tests. **In A it is not:** a draw that only one reader counts fills one of the 77 places, so the other reader alone may have fewer than 77. Then the result is undetermined, even if the strict one has 77. Each of the three has its own first 77 draws that count, and the tool hands out units until all have them.
- **D does not ask about a symbol from a line on which the readers do not agree.**
- **The report gives all three, the worst as the result,** and beside them the result without these units, and their number. This is fixed before the draw.

### Steps with the tool

explore-corpus runs every command, in the one sealed folder of each repository: `zexplore-corpus --cache <dir> sample <folder> <command>`. The others get only the sheets named here, and send back a text file.

| Step | Command | Who does what |
| --- | --- | --- |
| 1 | `units` | explore-corpus labels `sheets/units-1.txt` as `first.txt`. The second labeller labels `sheets/second-1.txt` as `second.txt`. |
| 2 | `check first`, `check second` | Each labeller corrects the errors in their own file. |
| 3 | `compare units`, then `check reader-1`, `check reader-2` and `compare readers` | Both readers settle `sheets/differences.txt`, explore-review as `reader-1.txt` and explore-research as `reader-2.txt`. `check` prints the digest that they publish. explore-review alone checks `sheets/check.txt`. |
| 4 | `check settled` | explore-corpus copies `first.txt` to `settled.txt`, and enters what the check corrected and everything from `reader-1.txt`. Where the readers disagree, the tool adds the decision in `reader-2.txt`. For a later batch, they add only the entries of the new units, so that earlier decisions stay. |
| 5 | `next` | It refuses while second labels or readers' decisions are missing, because it can fix the labels. If places are to be looked at, explore-review alone opens `sheets/targets.txt` and answers in `targets.txt`. If more names or lines are needed, add a [batch](#batches) to `draw.json` and go back to step 1 with the new sheets. Repeat until it asks for answers in a folder, or in Rust until it says that everything is there. |
| 6 | `folders`, then `check folder-first`, `check folder-second` | If `folders` says that there are too few, E stops here and step 7 is left out. Otherwise explore-corpus answers `sheets/folder.txt` as `folder-first.txt`, and the second labeller `sheets/folder-second.txt` as `folder-second.txt`. |
| 7 | `compare folder`, then `check folder-reader-1`, `check folder-reader-2` and `compare folder-readers` | As in step 3, with `sheets/folder-differences.txt`, `folder-reader-1.txt` and `folder-reader-2.txt`. explore-review alone checks `sheets/folder-check.txt`. The result is `folder-settled.txt`, made as in step 4. |
| 8 | `cost`, `claims`, then `check whole-first`, `check whole-second` | Only once step 7 is done in both repositories. If the [tokens are not enough](#budget-and-start), or `claims` says that there are too few, D stops here. Otherwise explore-corpus answers `sheets/whole.txt` as `whole-first.txt`, and the second labeller `sheets/whole-second.txt` as `whole-second.txt`. For each `same`, the check asks explore-corpus for one more symbol and adds it to the sheet. |
| 9 | `compare whole`, then `check whole-reader-1`, `check whole-reader-2` and `compare whole-readers` | As in step 3, with `sheets/whole-differences.txt`, `whole-reader-1.txt` and `whole-reader-2.txt`. explore-review alone checks `sheets/whole-check.txt`. The result is `whole-settled.txt`, made as in step 4. If the readers were asked about a `same` and both found it right, or did not agree, it stays or gets the first reader's answer as in step 4. **If a `same` is replaced by an answer,** the symbol that had taken its place is no longer needed. Its entry can stay in the file, and the sealed file leaves it out. If the readers change the answer that a `same` stands for, they settle both symbols. |
| 10 | `next`, then `seal` | `next` says whether anything is missing. `seal` prints the digest to record here. |
| 11 | `score <other folder>` | Only once both repositories are sealed, and explore-lead has said so. explore-corpus runs it and keeps the report. Nobody tells explore-review what it says before step 12 is done. |
| 12 | `again <other folder>` | It writes the answers that are read again as `sheets/again.txt`, `sheets/again-whole.txt` and `sheets/again-folder.txt` in both folders. explore-review alone opens them, and returns the changed entries as `corrected.txt`, `whole-corrected.txt` and `folder-corrected.txt`, in the form of the settled files. |
| 13 | `score <other folder>` again | It gives the results before and after the corrections. If it says that a label behind a right answer was wrong, `again <other folder> all` adds the rest of A to the sheets, and steps 12 and 13 are done once more. |

**Before and after every session,** `cost <other folder>` adds up the tokens of both repositories.

**In a Rust repository,** steps 6 to 9 are left out, and the tool refuses their commands. The sealed file then says why it holds no whole answers, and has no answers in a folder.

**Files that must stay closed,** until the labels are sealed:

- **For both labellers:** `reported.jsonl`, `complete.jsonl`, `folders.jsonl`, `definitions.jsonl`, `sheets/targets.txt` and `targets.txt`. They show what the engine said. explore-corpus puts them in place without opening them.
- **`run.json` is not closed for explore-corpus.** It names the engine's commit and gives the digest of each file and how many answers there are, but no name. The other labeller does not get it. If the engine fails on a repository, `failed.txt` says why, and `reported.jsonl` and `folders.jsonl` are empty.
- **For explore-corpus also:** `second.txt` and the sheets `second-*.txt` until their own `first.txt` passes its check, `folder-second.txt` and `sheets/folder-second.txt` until `folder-first.txt` does, and `whole-second.txt` and `sheets/whole-second.txt` until `whole-first.txt` does. The sheets would show which units someone else labels too. The second labeller opens their sheets and puts both files in place, and `check` shows only unit numbers and causes.
- **For the second labeller also:** everything that comes from the first labels. That is `first.txt`, `settled.txt`, `fixed.txt`, `folder-first.txt`, `folder-settled.txt`, `whole-first.txt`, `whole-settled.txt`, the readers' files, and the sheets for differences and checks.
- **After the labels are sealed,** the sheets `again*.txt` are for explore-review only.
- **For both readers:** the files of the two labellers, and the other reader's file until both digests are published. `sheets/check.txt`, `sheets/folder-check.txt` and `sheets/whole-check.txt` show only the first labeller's answers, so explore-research does not open them. explore-review opens them after publishing their own digest.

**In the trial** nobody settles anything, but `next` still reads `settled.txt`. So explore-corpus copies `first.txt` to it. There are no quotas, no `reported.jsonl`, and only 2 whole answers.

## Trial

On a pinned TypeScript or Python repository, label 50 identifiers, 100 lines and 2 whole answers. Measure the yield, the tokens for each kind of unit and how clear the rules are. The trial is not part of the result.

**Before anyone labels a whole answer of the sample,** run the ZE-M1 engine on the nine pinned repositories and on a copy of each with only the files it can read. Ask for the uses of 10 symbols in each, drawn as for D, and count the answers that claim to be complete. No labels are needed for that. For Rust, that count must find none, or [D comes back](#no-whole-answers-for-rust). If there are almost none in TypeScript or Python, explore-lead decides whether D is worth its labels there. Leaving it out needs a new version of this plan before the draw.

### What the first trial showed

On 2026-12-23, in one pinned Python repository, with a fresh helper on claude-sonnet-5-6 as the first labeller:

| Measured | Result |
| --- | --- |
| Identifiers that are references to a measured symbol | 14 of 50 |
| Lines that hold a definition | 18 of 100 |
| Units labelled twice with the same result | 31 of 31. 8 of them name a symbol, and the targets and what is needed to find them agree too |
| Tokens of the first labeller, cache reads included | 3.63 million, of which 97% were cache reads |

- **It says little about how good the labels are.** Both labellers ran on the same model, so they can share a mistake, and few of the units were hard.
- **Two whole answers with uses were labelled afterwards,** in a pinned TypeScript repository, with 6 and 25 uses. Together they took 0.53 million tokens. Both were easy: distinct names, no alias and no receiver.
- **It does not measure** units in TypeScript or Rust, or a whole answer that is hard.
- The unclear rules it found are settled in this version.

### What the second trial showed

On 2026-12-23, in one pinned TypeScript repository, with a fresh helper on claude-sonnet-5-6. It labelled 50 names and 100 lines as drawn, then 20 harder names and one hard whole answer. The harder names were chosen by their text before anything was labelled: 12 behind a dot, and 8 that an import or export gives another name.

| Measured | Result |
| --- | --- |
| Identifiers that are references to a measured symbol | 17 of 50 |
| Lines that hold a definition | 9 of 100 |
| Tokens for one unit, cache reads included | 12,600 |
| Tokens in all | 2.74 million, of which 95% were cache reads |
| The hard whole answer: a symbol that is exported again under another name, with 9 sites | 0.54 million tokens |

**A reader on another model, explore-review on Gemini, labelled the 20 harder names** without seeing the other labels. The two differed on 2:

| Difference | Cause |
| --- | --- |
| `p` in `p.default`: `external` or `local` | **An error of the helper.** It labelled the word after the dot. explore-corpus runs on a Claude model too, and made the same error when checking. |
| An assignment to a property with a getter and a setter: the getter or the setter | An unclear rule. Both are now declarations of one symbol. |

- **So 1 of 20 labels was wrong, and only the other model found it.** With 20 cases, the true share can be anywhere from 0.1% to 25%, and these names were chosen to be hard.
- **No other model has read the other 155 units,** so nothing is known about errors there.
- In the hard whole answer the helper added `via` to 4 sites that need none. The tool refuses that.

**What follows from it:** each entry repeats the marked name, the second labeller runs on another model, and two readers settle.

**How the first labeller works:** a new helper for each repository and after about 200 units, because every reply reads the whole conversation again. We asked for 20 units in each reply. The second trial reached about 5 for names and 9 for lines, because looking up a name takes replies of its own. So the plan sets a number only for the [lines of C](#labelling), and the estimate uses the measured 12,600 tokens.

A rough count in the pinned repositories, by explore-corpus, suggests 600 to 2,500 identifiers for B and 1,300 to 6,000 lines for C over all six repositories. That is workable only if a unit that is neither takes one short entry.

## Budget and start

**On 2026-12-23 the project owner approved the full sample for TypeScript,** with at most **35 million Claude and 10 million Gemini tokens** in all, cache reads included. That covers both repositories, the first and the second labeller, the settling of differences, the checks, and every session that is started again.

**Not approved:** Python, Rust, and labelling TypeScript a second time. Each needs a new answer from the project owner.

**Before the first session starts, all of this is true:**

1. The ZE-M1 engine is finished, and its commit is frozen and recorded. explore-lead decides in writing if a planned part stays out.
2. This version of the plan and its tools are merged, with explore-review's approval.
3. explore-lead has approved the next version of the fixture floors and the new fixtures. No score is made before that.
4. The scorer is merged and works on the frozen output. So is the tool that asks the engine and writes `reported.jsonl`, `complete.jsonl`, `folders.jsonl`, `definitions.jsonl` and `run.json`, because nobody may open them.
5. Less than 60% of the weekly Claude limit is used, and the weekly Gemini limit has room for the 10 million tokens. Labelling pauses if Claude's use passes 60%, because the baseline runs go first.
6. explore-lead has given their word for that repository. The draw waits for their word too, even if everything else is true.

**Every session is counted.** explore-corpus writes its expected tokens into `tokens.txt` before it starts and the real ones after it, also if it failed. Then they run `cost` with the folders of both repositories, which adds everything up and refuses if a limit is passed. The Gemini program records fresh input, cache reads and output for every call. explore-review adds them up over the whole session, helpers included, after its last turn. It has no figure for cache writes, so that one is 0. If a session's program gives no count, the upper end of its estimate goes in as `estimated`, and the report says how much of the total is estimated. **If the expected tokens of the next session would pass a limit, it does not start.** Labelling stops, and explore-lead asks the project owner.

**The first session of each model stops after its first 20 units,** and its recorded tokens are read. No cost for each unit is known for Gemini yet, and a session reads its own history again at every step, so later units can cost more. It goes on only after this check:

1. explore-eval gets the token counts of every call in those sessions, numbers only and in order. For Gemini, [`agy-calls.py`](../../corpus/repos/verify/agy-calls.py) prints them from the store of `agy`. explore-review runs it for the second labeller's sessions and their own, with the file of each conversation, a helper's too. For Claude they are the `usage` fields of the session record, taken once for each message id. explore-eval opens neither the store nor a record.
2. From these, explore-eval works out the total for both repositories, from the real cost for each unit and from how that cost grows within the session.
3. **If the total is over 28 million Claude or 8 million Gemini tokens, labelling stops,** and explore-lead decides.
4. If units cost more in a longer session, the work is split into several new sessions, each without the history of the one before.

**What the fields of the Gemini store mean is inferred** from their values, as `agy` documents none of them. Until the sum of one session has been compared with a figure that `agy` itself shows, its counts are marked as inferred.

The 20 units are ordinary work and keep their labels, so nothing is done twice.

**The total is worked out again after each batch and after the first repository.** explore-corpus sends explore-eval the number of units handed out and the token counts in `tokens.txt`, and nothing else. The forecast is what has been spent, plus the units still expected at the cost for one so far, plus E. The cost for one is all that the model has spent on units, divided by the units handed out. For a repository that is not finished, the units still expected are 750, half of the [middle figure](#units-expected), less those handed out, and at least 127, the units of a batch for names, also if only lines are missing. For E it takes the upper end of the estimate below, 7 million Claude and 1.5 million Gemini tokens, until answers of E are labelled, and after that their real average for each answer still open. With 12,600 tokens for a unit and 1 million for the Claude reader, the middle case starts at about 27 million Claude tokens against the 28 million, so the rule does not stop the work before it begins. **If the forecast is over 28 million Claude or 8 million Gemini tokens, labelling stops,** and explore-lead asks the project owner for more tokens. The quotas do not get smaller.

**E comes before D, and D only if the tokens are enough.** A, B, C and E are done in both repositories first, and are never cut for D. Whole answers are labelled only if the tokens so far, plus the estimate for all 20 of them, stay under 28 million Claude and 8 million Gemini tokens. One whole answer is estimated at 0.36 million tokens, or at the real average of the answers in E if that is higher. The second labeller answers 4 of the 20. If the tokens are not enough, `whole_left_out` in `draw.json` gives the reason and the count of claims, and the report says "not shown".

### Units expected

A batch is labelled whole, so the units depend on the share of names that are a reference to a measured symbol, and of lines that hold a definition. The second trial found 17 of 50 names and 9 of 100 lines in vue-core. On 2026-12-26 explore-eval sorted 150 names and 100 lines of B's and C's order in glm-acp-agent from the source, in a throwaway draw: 22 names (15%) and 8 lines. That sorting was checked against the engine's records, so it is not independent of them. Simulating the [batches](#batches) over both repositories gives:

| Names that count, lines that hold a definition | Units | Later batches | Second labeller's units |
| --- | --- | --- | --- |
| Low: 34% and 9% in both | 1,200 | 1 | 240 |
| **Middle: 15% in one, 34% in the other, 8% of lines** | **1,500** | 3 | 300 |
| 15% and 8% in both | 1,700 | 4 | 340 |
| High: 11% and 6.5% in both | 2,100 | 6 | 420 |

The two shares of names come from two repositories, and 11% is what the engine alone reports over 700 names of glm-acp-agent. So the range is a judgement, not an interval.

**Estimate for TypeScript,** in million tokens. A, B and C are the units above at 12,600 Claude tokens each for the first labeller, with 1 (0.5 to 2) for the Claude reader. No cost for each unit has been measured for Gemini, so its figure for A, B and C is the earlier one, 3 (2 to 6), scaled to these units. D rests on the two trials. No answer in a folder has been labelled yet, so E is a guess from the whole answers.

| Part | Claude | Gemini |
| --- | --- | --- |
| A, B and C, with the readers and the check | 20 (16 to 29) | 4.5 (3 to 8) |
| E, 20 answers | 4 to 7 | 1 to 1.5 |
| D, 20 answers | 7 (4 to 12) | 1.5 (1 to 2.5) |

So A, B, C and E come to about **25 million Claude tokens (20 to 36)** and 6 million Gemini tokens (4 to 10). **The upper end is above the 28 million at which labelling stops, and above the 35 million that were approved.** If 15% of the names count in both repositories, it is about 28 million. D does not fit under 28 million in the middle case.

**If the 10 answers of E in the first repository cost more than 3.6 million Claude tokens, labelling stops,** and explore-lead decides.

**After TypeScript,** explore-lead gets the real cost beside the estimate, and the wrong labels that the other model found. With that they ask the project owner about Python and Rust. Nothing is scored before that answer. A language that is not labelled is reported as not tested.

## Floors

explore-lead accepted both floors on 2026-12-22, before anything was drawn. The wording here is narrower for the second one, as its paragraph says.

**Wrong or overclaimed references: under 5%, with 95% confidence, in each language.** With 154 draws, that means **at most 3**. The share is the average of the two repositories, each counting the same whatever its size. The exact one-sided binomial bound holds for that average even if one repository is much worse than the other.

| True share of wrong references | Chance of meeting the floor |
| ---: | ---: |
| 0.5% | 99% |
| 1% | 93% |
| 2% | 63% |
| 5% | 5% |

**Each repository is also shown on its own.** A language can pass while one repository is worse than 5%, and 77 draws are too few to rule that out unless none is wrong: one wrong answer already puts that repository's own upper bound at 6%. So the report says plainly, for each repository whose own bound is not under 5%, that it was "not shown to be under 5%, which is not the same as shown to be worse". The sentence stands next to the figures.

If the engine fails on a repository, or fewer than 77 draws there count in any of the [three results](#if-the-readers-do-not-agree), the language is **undetermined**, which does not meet the floor.

**Complete answers about references that left something out: none in D,** neither in the whole repository nor in the copy. An engine that never claims to be complete would pass this without being tested, so the report says one of three things for TypeScript and for Python, for the whole repositories and for the copies apart:

| Result | When |
| --- | --- |
| **Not met** | At least one complete claim left out a labelled use, in this sample or [in another](#floors) |
| **Met, with the number of complete claims that were a test** | At least 5 complete claims in each repository were a test, and none left anything out |
| **Not shown, with the number** | None left anything out, but fewer than 5 were a test in one of the repositories. That includes none at all. |

**The same three results are given for E,** the complete answers in a folder, apart from D. They cover the folder only and never the repository, and the report says so in the same sentence. A false one fails the floor for false completeness like one in D.

**A labelled use that is missing from any complete answer fails the floor too,** whichever sample labelled it. Such an answer is proven false, and it cannot matter which sample found it. So the scorer compares every use that a label in A, B, D or E names with every answer that the engine called complete: about the whole repository, about the copy, and about a folder.

- **If one of the two readers names the use, it counts.** The three results are worked out as for everything else.
- **It never counts as a test.** Only D and E decide whether the floor was tested enough. If B finds no false answer, that adds nothing to the 5.
- **C cannot show one.** Its labels are definitions, and the engine's files hold no claim that a list of definitions is complete.
- **In the copy, a use from A or B may be unproven.** Their labels do not say whether it is linked through a file that the copy lacks. If the copy lacks any file, the result there is then "undetermined", which does not meet the floor. "Not met" would claim more than is known. The labels of D and E do say it, so they prove it.
- **For Rust too:** if a labelled use is missing from a complete answer, the floor is not met, and the report no longer says that it was not tested.

**A complete claim is a test only if the labels list at least one use that the answer should contain,** and those of both readers do where they do not agree. Without one there is nothing to leave out, so the claim cannot fail. The report lists such claims on a line of their own.

For Rust it gives the [sentence above](#no-whole-answers-for-rust).

"Not shown" is not a pass, and ZE-M1 then cannot claim this accuracy on unseen code. The number of complete claims that were a test stands in the headline, with the word "references". The report calls the copy "a copy with only the files zexplore can read" wherever it gives a result for it, and never "the repository".

**Four rules for the report:**

- **It gives the bound for the number that was really tested,** such as "none of 10 false, up to 26% possible". It never gives the bound for 20 if fewer were tested.
- **It gives the whole repositories and the copies apart,** and says in plain words that a copy is an easier case than what a user has. If only the copies reach the number, the sentence is "shown only where every file can be read", and the floor for whole repositories is "not shown".
- **A false complete answer in either one or in a folder fails the floor,** also if fewer than 5 were tested there, and also if another sample found it.
- **It gives the number of files that each copy lacks, by reason,** for each repository.

- **With 20 complete claims that were a test,** finding no failure still allows a rate of up to 14% of such claims. With 10 it allows up to 26%, and with 5 up to 45%.
- **The copy may not be enough.** One unresolved call that might reach the symbol, or evaluated code anywhere, also makes an answer partial. How often that happens is not known, so it is [counted first](#trial).
- **This is only one kind of false completeness.** An answer can also be wrong to claim `complete` because of an unresolved call that might reach the symbol, and D does not label those. The fixtures do.

**References and definitions found: no floor.** We have no labelled evidence of what is achievable on real code, so any number would be a guess. The measured figures can support a floor for a later sample.

The 5% is a judgement: an agent that follows a wrong reference loses more than one that is told the answer is unknown. Missing a floor means that ZE-M1 cannot claim this accuracy. explore-lead then takes the result to the project owner with a recommendation. It does not allow a second scoring of the same sample.

## What is reported

Always with counts:

- **A:** wrong, and right with overclaimed evidence, by evidence class, for each language and each repository
- **B and C:** found, over all labels and over those that need only syntax. A target given only as `inferred` is counted apart, and so are disclosed and silent misses. The engine lists at most 20 unresolved sites. If a missed one is not on a list that was cut, the report counts it as "not known", next to the other two
- **D,** for TypeScript and Python: how many answers claimed to be complete, for the whole repositories and for the copies apart, and how many of those claims were a test. Then how many left something out, as a share of all queries and of the complete claims, and why the other answers were partial. If D gives a result, the report says beside it that it covers only names with one definition in the repository
- **E,** for TypeScript and Python: how many of the 10 claims were a test and how many left something out, the share of folder answers that are complete, the number of questions left out because one file defines several symbols of the name, and the size of the folders
- the number of `# several files` units in B, and how many of them had one correct link, and the number of such units in A and of such sites in D and E. The tool does not count them: they are counted from the settled files and, for the links, from `reported.jsonl`, after the labels are sealed
- the draws of A at a `# several files` unit that link to one of its files with stronger evidence than `inferred`, on their own, and the result of A also with them counted as wrong. The floor is decided as above, without this. The tool does not work this out
- the agreement, the checks and every corrected label
- the errors that the other model found, and the number of units on which the two readers did not agree. The results stand with those units, as the floors use them and for each reader alone, and without them.
- the results before and after corrections, side by side. If a language passes only because of corrections, the headline says so.

If the engine fails on a repository, everything there counts as missed in B and C, and the cause is reported.

**Every figure for a language is the average of its two repositories' shares,** each with the same weight. A share over both together is not reported where the two numbers of cases differ, because it would answer another question: 10 of 10 and 20 of 40 average 75%, but together they are 60%.

| Figure | Two-sided 95% interval | Kind |
| --- | --- | --- |
| One repository, any figure | Clopper-Pearson on its own cases | Exact for independent draws |
| A language, where both repositories have the full quota: A over all draws, B and C over all labels, D over all queries, E over all claims | Clopper-Pearson on both together | Approximate, because the two shares can differ |
| A language, any subset: an evidence class, labels that need only syntax, complete claims, or a quota that is not full | The average of the two lower ends and of the two upper ends of each repository's 97.5% interval | Conservative |
| Agreement, the check and the check after scoring | None. Counts and shares only | Descriptive |

- **The second kind** covered the true average at least 95.1% of the time for every pair of shares in steps of one point, with 10, 20, 50 and 77 cases in each repository. That is a numerical check, not a proof.
- **The third kind** is used for every subset, even if the two numbers happen to be equal. It is wide: 10 of 10 and 20 of 40 give 48% to 84%.
- **An empty subset** has no share. If one repository has no such case, the language figure is "undefined" and only the other repository is shown. If neither has one, both are undefined.
- **B, C, D and E are drawn without replacement,** so their draws are not quite independent. The intervals ignore that. For a subset they take its number of cases as given.
- **The floor for wrong references does not use this table.** It is the one-sided test described above, on the 154 draws.

These are the intervals for figures with a full quota:

| Share found | One repository, 50 references | A language, 100 references | A language, 40 definition lines |
| ---: | --- | --- | --- |
| 50% | 36% to 64% | 40% to 60% | 34% to 66% |
| 80% | 66% to 90% | 71% to 87% | 64% to 91% |
| 90% | 78% to 97% | 82% to 95% | 76% to 97% |

## Limitations

- The results describe these six repositories. Two for each language are too few to say how much repositories differ, or to speak for all code in a language.
- The labels are readings by language models. A different model labels one unit in five again and checks some of the rest. That makes a shared mistake less likely, but does not rule it out, and most units are read by one model only.
- Wrong reports of definitions are not sampled. References inside comments, plain strings and Rust format strings are missing from B. If the engine reports one, A can draw it.
- The few words from comments and strings make it uncertain where such a place came from. They do not hide it perfectly, because the engine may report them in other proportions.
- Whether a Rust answer is complete is not tested at all.
- **D asks by name alone,** so an answer about a name with several definitions anywhere in the repository is never complete. Its claims cover only names with one definition.
- E covers only names that appear 2 to 60 times in the folder of their file, and that the file defines once. It says nothing about larger folders or about answers in a whole repository.
- Modules, attributes that only a method assigns, object keys without a declared field, and fields that only a string declares are not measured. An engine could be poor at them without any figure here showing it.
- If the engine wrongly links a name to a file's own module, A does not show it, because no caller can ask for such a link.
- For the places that unmeasured sites point to, explore-review sees part of the engine's output before the labels are sealed. They do not see the sites, but could guess some.
- The secrecy rests on trust.

## Versions

| Version | Date | Change |
| --- | --- | --- |
| 1 | 2026-12-22 | First plan |
| 2 | 2026-12-23 | Made before anything was drawn. Says what counts as a reference and a definition and what is not measured, when a draw in A is left out, and how a label is written. D also asks in a copy without the files zexplore cannot read, and its floor is "not tested" where no answer claimed to be complete. The sizes and the limits of both floors are unchanged. |
| 3 | 2026-12-23 | Made before anything was drawn. Rust gets no D, because the engine never calls a Rust answer complete, and the report says so. After the trial: at most 2 of the 10 symbols in D may be named nowhere else, and a complete claim counts as a test only if there was something to leave out. This makes the second floor harder to meet. Settles what the trial found unclear: external modules, keyword arguments, fields that a string declares, line units, members of instances, modules and classes, Python dicts and `export *`. The other sizes and the limits of both floors are unchanged. |
| 4 | 2026-12-23 | Made before anything was drawn, and meant as the last version before the draw. After the second trial: each entry repeats the marked name, the second labeller runs on another model, and two readers on different models settle differences. Where they do not agree, every result is worked out for each reader and for both, and the worst one counts, which makes both floors harder to meet. After comparing every rule with graph semantics: the new name in an import is no reference, a symbol can have several declarations, and rules for two definitions with one name, TypeScript types and values that share one, module variables, constructors and definitions made by a macro. A labeller can be unsure, and the readers settle it. A language is labelled again only after the rule behind the error is clarified, and only if the project owner agrees. TypeScript is labelled first, within limits on tokens that the tool adds up after each session. The first session of each model stops after 20 units, to check the expected total. The second floor needs at least 5 complete claims that are a test in each repository, where one was enough before, and D is not labelled if the engine makes too few. D says that it speaks only about references. **E is new:** 10 answers about one folder in each repository, drawn from those that the engine calls complete, with the same minimum of 5 tests. It comes before D, and D is labelled only if the tokens are enough. The copy for D also leaves out data files that are not valid UTF-8, files with a zero byte, programs with the name of a data file, and XML with code or links, which makes a complete claim easier to reach there. Python and Rust wait for a new decision. The sizes and the limits of both floors are unchanged. |
| 5 | 2026-12-23 | Made before anything was drawn. **A labelled use that is missing from any complete answer now fails the floor for false completeness,** whichever sample labelled it. Before, only D and E could. The reason: such an answer is proven false, and a report that says "met" beside a proven failure would mislead. explore-lead decided this for B, and the same reason holds for the uses in A, D and E. It makes the floor harder to meet, and never counts as a test. The labels that prove it are read again after scoring. Misses that the engine's cut list leaves open are reported as "not known". The steps after sealing and the files that they need are now listed. The sizes and the limits of both floors are unchanged. |
| 6 | 2026-12-26 | Made before anything was drawn. **The first batch of each repository is small,** 90 draws of A, 200 names and 220 lines, and later batches add about 100. Before, it was to be large enough that A and B rarely need another. The reason: every unit of a batch is labelled, and the share of names that count was 34% in one pinned repository and 15% in another, so such a batch would have had to be sized for the low share. The lines of C are entered 30 or more to a reply. The total is worked out again after each batch. New expected units and tokens, whose upper end is above both limits. The quotas, the floors, the order of the draw and the rule that every unit of a batch gets a label are unchanged. |
| 7 | 2026-12-26 | Made before any drawn unit was written or shown, and before anything was labelled or scored. **Graph semantics is fixed at its text as merged with [PR 196](https://github.com/zestfuldevelopment/zexplore/pull/196),** which is later than the frozen engine, plus one clarification of an example. **Where one TypeScript import can reach several files, the label has one reference for each,** and the site belongs to the whole answers about each. The reason: the source doesn't say which file runs, so either one alone would be a wrong label, and the older text would hide such a miss, because the frozen engine was written to it. For D and E this can only make a floor harder to meet. In A it works both ways: a link to the second file, which a single label would have counted as wrong, is right. A link in A with stronger evidence than `inferred` is right there too, which is lenient towards the frozen engine, so the report counts those draws on their own and gives the result of A also with them counted as wrong; the floor is unchanged. B, which has no floor, finds such a unit only if every file is linked. The report counts these units on their own. Also: the models are named; to start, the weekly Gemini limit needs room for the 10 million tokens; the sessions that may not see the sample before scoring are named by what they do; and the check after 20 units gets the token counts of every call, because `tokens.txt` has one total for each session and cannot show how the cost grows. The quotas, the floors, the order of the draw and the limits on tokens are unchanged. |
