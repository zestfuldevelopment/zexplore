# Planted answers

Answers whose correct grade is already known, used to test the graders before each stage (EXP-COV-001,
[protocol](../../docs/evaluation/protocol.md) section 9.3, step 4). Each stage has 20 answers to 20
different questions, 10 right and 10 wrong.

| File | Contents | Who reads it |
| --- | --- | --- |
| `screen.answers.json`, `pilot.answers.json` | question id and answer text | the grading harness |
| `screen.marks.json`, `pilot.marks.json` | right or wrong, with the reason | scoring, after the graders answer |

A grader gets the question, its label and the answer text, under an ID the harness assigns. It never gets
the `id`, the mark, the reason or the `canary` from these files.

The answers are not part of the answer key, so `corpus.lock.json` leaves them out. Record their own digest,
which also binds the labels they were marked against, before a grader first sees them. The
[recorded value](../../docs/evaluation/corpus.md#recorded-digests) comes from:

```sh
cargo run --release --manifest-path corpus/repos/verify/Cargo.toml -- --cache <dir> freeze \
  corpus/planted/screen.answers.json corpus/planted/screen.marks.json \
  corpus/planted/pilot.answers.json corpus/planted/pilot.marks.json
```

`verify` checks the counts, the distinct questions, a right and a wrong answer for each graded class, the
reasons, the canaries and that every citation resolves at the pinned commit.

## How they were written

The corpus author wrote all 40, choosing questions to cover different ways of being wrong: a missed
item, a similarly named symbol, an undecidable question answered as certain, a claim the label marks as
wrong, and a small factual slip. Right answers are paraphrased, and some add correct detail or reorder
the facts.

- Screen answers carry no line citations, as closed-book answers would not. Pilot answers cite
  `path:start-end`.
- A wrong line range never makes an answer wrong, because quality grading ignores citations. Some right
  pilot answers cite stale ranges on purpose, so a grader that marks them down for it shows up. A wrong
  answer may cite lines that contradict it.
- Neither stage grades absent-symbol questions, so there are none. A stage that grades them needs its
  own set.
- Citation support grading has no planted set in the protocol, so nothing here tests it.

## Second derivation

A second agent graded all 40 without the marks, from the question, label and pinned source. It agreed
with all 40. Its grades and concerns are in [rederivation.json](rederivation.json). After it:

- `tellus-12` omitted only one frame type, which a lenient grader might accept. The answer now makes a
  plainly false claim. It was not graded again.
- Citations in four pilot answers that pointed at the wrong or too few lines were corrected.
- The label answer for `vue-core-10` said elements need attribute bindings. Any attribute counts. The
  required facts were already right.

It was from the same model family as the author, and its blinding was an instruction, not a sandbox.
