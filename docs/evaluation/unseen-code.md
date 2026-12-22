# Accuracy on unseen code

[Requirements](../requirements.md) · [Verification](../verification-matrix.md) · [Graph semantics](../design/graph-semantics.md)

**Plan, version 1. Nothing has been drawn, labelled or scored.** It covers part of the evidence for [EXP-ACC-001](../requirements.md#exp-acc-001), [EXP-ACC-002](../requirements.md#exp-acc-002) and [EXP-ACC-005](../requirements.md#exp-acc-005) in ZE-M1.

The labelled fixtures are tiny, and the parser spike was tuned on them. Passing them shows no known error. This sample estimates how often the ZE-M1 engine is right on real code that nobody tuned it on.

## Use new repositories, not the nine pinned ones

The nine pinned repositories have been seen. The spike ran on all of them, and [three resolver defects](tree-sitter-scip.md#defects-found-by-running-on-real-repositories) were found and fixed that way. Hiding which lines we label would not undo that. The ZE-M0 questions also ask about them, so using others keeps this work away from the frozen answer key.

explore-corpus chooses **six new public repositories, two for each language**:

- one with 10,000 to 100,000 lines of the language, and one with more
- a licence that allows publishing paths, positions and names from it
- not a pinned repository, not a fork or copy of one, and not a dependency of zexplore
- not named in this repository or on the project board

Write down at least three candidates for each of the six places, sort them by the SHA-256 of their URL, and take the first. This keeps anyone from picking an easy one.

## Who may see what

| Who | Repositories and drawn sites | Labels |
| --- | --- | --- |
| explore-corpus, first labeller | Yes | Yes |
| explore-research, second labeller | Yes | Only their own, until both are finished |
| explore-review, who settles differences and checks labels | Yes | After both are finished |
| explore-parsers, explore-index, explore-graph | Not before scoring | Not before scoring |
| explore-eval, who writes the draw and the scorer | Not before scoring | Not before scoring |
| explore-lead, who names the engine commit to score | Not before scoring | Not before scoring |

explore-graph is included because they are expected to write the query engine. explore-review also reviews engine changes, and must not use what they know about the sample there. All strands share one machine and one account, so this rests on people keeping to it. Nothing enforces it. The names therefore stay off the board and out of this repository until scoring, and those who know them tell nobody else. Anyone who sees them early says so, and the report repeats it.

## What is drawn

All draws cover the files of the repository's language, tests included. Generated and vendored files are left out if the repository marks them as such, and the report lists them.

| Draw | Unit | Continue until each repository has | For each language |
| --- | --- | --- | --- |
| References | One identifier in code, outside comments and strings | 80 references to a symbol in the repository | 160 |
| Definitions | One line | 30 definitions | 60 |
| Whole answers | One definition from the second draw | 10 symbols | 20 |

**Order.** Sort every unit by the SHA-256 of `<seed>:<path>:<line>:<column>`, with column 1 for a line. Take them in that order and skip none, except as said under whole answers. The seed is the digest of the sealed list of repositories and commits, so nobody can choose it.

**Every unit taken gets a label,** including those that turn out to be a local, an external name or no definition. This is what lets one draw measure both kinds of error. Among the labelled references we see what the engine misses. Among everything taken we see what it reports wrongly.

**Definitions need their own draw** because they are rare. In the nine pinned repositories, about 1% to 6% of identifiers define something. This was a rough count with regular expressions.

**Whole answers** ask for every reference to one symbol. Skip a symbol whose name appears more than 60 times in the repository's code, and take the next. In the pinned repositories 91% to 100% of defined names stay under that limit. Common names are therefore under-represented, and the report says so.

## Labelling

- Follow [graph semantics](../design/graph-semantics.md): kind, target, resolution and `requires`. Labels come from reading the source. A text search may find places to read. The output of zexplore, the spike, SCIP, a compiler or a language server may not be used.
- For a whole answer, list every site that names the symbol. Do not label whether the answer could be proved complete, because in a large repository one unresolved call anywhere can prevent that.
- **Second labeller:** labels one unit in five again, chosen by the same order, without seeing the first labels. Publish agreement for each language, separately for "is this a reference or definition", "which target" and `requires`.
- **explore-review settles the differences** from the source. Both labellers run on the same model, so they can share a mistake that their agreement hides. explore-review runs on a different one.
- **explore-review also checks labels nobody disagreed on:** a random 10% in each language, whether labelled once or twice, and at least 40. Half of them are labelled references or definitions, so that the check is not mostly about names that are neither.
- **When the labels are not good enough.** If the labellers agree on fewer than 90% of targets in a language, or explore-review finds more than 5% of the checked labels wrong, find the cause, correct the rule and label that language again in full.

**Trial first.** Label 50 identifiers and 100 lines in one pinned repository to measure the yield, the time and how clear the rules are. The trial is not part of the result. Report the measured effort to explore-lead before the full labelling starts. If the sizes above are not practical, change this plan before the real draw.

## Scoring, once

1. Record the digest of the sealed list in this repository before labelling, and the digest of the labels before scoring.
2. explore-lead names the engine commit to score. It must be on `main` before the labels are opened.
3. Run the engine on all six repositories and score it with the EXP-ACC-005 scorer.
4. Publish the repositories, draws, labels and results together, whatever they show.

If the engine crashes or times out on a repository, that repository's units count as missed and the cause is reported. If the engine changes afterwards, this sample has been seen, and a new claim needs a new sample.

## What is reported

For each language, with counts and exact 95% intervals:

- **References and definitions found,** over all of them and over those that need only syntax. A target given only as `inferred` is counted apart.
- **Wrong answers,** as a share of everything the engine reported at the drawn units.
- **Right targets with overclaimed evidence.**
- **Misses,** disclosed and silent apart.
- **Whole answers:** complete claims, and how many of them left out a labelled reference.

| If the engine finds | 160 references: interval | 60 definitions: interval |
| --- | --- | --- |
| 50% | 42% to 58% | 37% to 63% |
| 80% | 73% to 86% | 68% to 89% |
| 90% | 84% to 94% | 80% to 96% |
| 95% | 90% to 98% | 86% to 99% |

Each repository is also shown alone. Both repositories of a language have the same number of labelled references and definitions, whatever their size. The intervals cover the draw within these six repositories, and not all code in a language. Six is too few to say how much repositories differ.

## Floors

explore-lead accepted these on 2026-12-22, before anything was drawn.

- **Wrong or overclaimed references: a floor.** The one-sided 95% upper bound must be under 5% in each language. With fewer than 59 reported references no result can meet it, so the language counts as undetermined.

| References the engine reported | Wrong or overclaimed allowed |
| ---: | ---: |
| 59 to 92 | 0 |
| 93 to 123 | 1 |
| 124 to 152 | 2 |
| 153 or more | By the same exact test |

- **False complete answers: a floor of 0,** as on the fixtures. This can only find a common fault. With 20 answers in a language, none wrong still allows a rate of up to 14%. Over all 60 it allows up to 5%.
- **References and definitions found: no floor.** We have no labelled evidence of what is achievable on real code, so any number would be a guess. The measured figures are published and can support a floor for the next sample.

The 5% is a judgement: an agent that follows a wrong reference loses more than one that is told the answer is unknown. The floor is strict. With 124 reported references, an engine that is truly wrong 1% of the time still fails in about 13% of samples for each language. Missing a floor means that ZE-M1 cannot claim this accuracy. explore-lead then takes the result to the project owner with a recommendation. It does not allow a second scoring of the same sample.

## Limitations

- Six repositories, chosen by us, in three languages.
- The labels are readings by language models. The check by a different model makes a shared mistake less likely, but does not rule it out.
- The effort is unknown until the trial. Labelling uses the same subscriptions as the other work, so it starts only after the answer-key digest and the query list are finished.
- Text matches in comments and strings are outside the draws. The fixtures test them.
