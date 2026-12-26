# ZE-M1 gate evidence

**Two targets are not met.** TypeScript gives 13 of 16 listed complete answers where the target is 15 ([EXP-ACC-005](#exp-acc-005-scores-on-the-labelled-fixtures)), and [EXP-FRESH-004](#exp-fresh-004-current-bytes-or-named-stale-files) is not met at the frozen engine. The project owner decided on 26 December 2026 to go on with both: without the rule that the TypeScript target needs (04:45 UTC), and with the frozen engine as it is (18:35 UTC). By the [milestones](../milestones.md), a gate that cannot be met is recorded as Blocked with its cause, and the milestone stays open until the project owner decides. ZE-M1 stays open.

**On tellus, tokio, glm-acp-agent and django the median of `references` alone is over 100 ms** (141, 125, 149 and 160 ms; release build, Linux ARM64, shared machine, one run, preliminary), although all nine whole-list medians, which decide [EXP-PERF-001](#exp-perf-001-speed), are under 100 ms.

**On hosted macOS and Windows runners django's median over the whole list is 296 to 362 ms** (release build, shared virtual machines, three runs each), over the 100 ms that is the target on Linux ARM64. Users will meet that. The macOS runners were overloaded, and the cause is not measured (ZEXP-178).

The ZE-M1 engine was declared frozen at `0b501e36115f1f7dbaebe02981ba15d76ba1891c` on 26 December 2026, 10:25 UTC. This document changes no status: all 19 ZE-M1 rows stay **Pending** in the [verification matrix](../verification-matrix.md). explore-review has judged the 19 rows in three comments on [PR 172](https://github.com/zestfuldevelopment/zexplore/pull/172): 4 shown, 12 shown with a limit, 2 not met (ACC-005 and FRESH-004) and 1 open (PERF-001). Part 1 read this document at `67820b7`, parts 2 and 3 at `af2a35d`. Since then the text has changed: among other things the verdicts were added, rows of tests say where an index is written by hand, and [A patched parser version](#a-patched-parser-version) was extended. Added after those judgements: the owner's decision on EXP-FRESH-004, the figures of the [repaired tables](#cases-that-could-not-run), a tenth known gap and [a hosted run on the frozen engine](#exp-res-008-versions). No verdict is recorded in the matrix yet.

[Open points](#said-openly) · [Runs and hosts](#runs-and-hosts) · [Checks before the freeze](#checks-before-the-freeze) · [Summary](#summary) · [Rows](#rows) · [What still lacks](#rows-that-still-lack-evidence)

## Said openly

1. **The TypeScript target for complete answers is missed: 13 of 16, target at least 15.** Each of the three misses is a `partial` answer with `unresolved_sites` for a call by a computed name: `all[name](text)` on a namespace import (two answers, `typescript-star-exports`) and `handlers[name](text)` on an object (one, `typescript-similar-names`). The rule planned for the namespace call was in PR 136; testing found a `complete` answer with a use missing that came from the rule, and the PR was closed without merging. **On 26 December 2026, 04:45 UTC, the project owner decided to go on without the rule and record the miss.** The rule goes to ZE-M2, as does the object call (ZEXP-156). The target and the floors are unchanged. The floors test passes because it lists the three misses as known failures, so a green run is not a met floor.
2. **Speed:** `references` alone is over 100 ms on four repositories, as above. tokio's 95th percentile is "none", because three of its answers are wrong. On hosted macOS and Windows runners django's whole-list median is also over 100 ms ([figures](#figures-on-the-four-hosted-hosts)). In the [last timing before the freeze](#last-timing-before-the-freeze), on a busy machine, all of the frozen engine's medians over a longer django list were above 100 ms. EXP-PERF-001 stays open until the run on a quiet machine.
3. **At most 20 changed files are named.** A longer list says that it is incomplete and gives no total (EXP-FRESH-004, explore-lead's decision on ZEXP-68, 2026-12-25). Giving the total is ZEXP-175, in ZE-M2.
4. **EXP-FRESH-004 is not met at the frozen engine.** It can call its list of stale files complete when it is not. If a file is found to have changed while a question is answered, it joins the list, but the list stays marked complete although nothing is compared again. A file that the request leaves out, read to see which other names it gives the subject, does not even join it: no `stale_files` is reported for it. The answer stays partial either way, through `stale_files` or through another reason such as `unresolved_sites`, so no answer reads `complete` because of this. The repair (ZEXP-177, PR 157) is on `main`, after the candidate. **On 26 December 2026, 18:35 UTC, the project owner decided that the frozen engine stays and that EXP-FRESH-004 is recorded as not met** (ZEXP-68). The row takes its evidence for this case from `6c3b2b2f23a439296eb6684a1eca9ba635e3730d`, which shows the repair and not the frozen engine.
5. **The frozen engine can answer `complete` and be wrong, or call a wrong link certain.** These forms are known, have open tickets and were left for after ZE-M1 by explore-lead's decisions. All are rare but the last, whose share of answers is not measured. The list is what was known on 26 December, not a proof that there are no others. A repair on `main` does not change the frozen engine.
   - `super()` below a base written inline as `Annotated[A, …]` leaves the call out (ZEXP-167).
   - A call through a class name or `super` past a class with a computed member name is linked as certain (ZEXP-169).
   - `this.load()` in a class that also has a computed member `[k]()` is linked as certain and the answer reads `complete`, although the computed one can run; from a subclass with a static computed member the link is inferred and the answer still `complete` (ZEXP-182).
   - A key from a declared TypeScript enum without a value (`declare enum E { A }`, `o[E.A]`) is taken as a number, so `references` can be `complete` although the key may be any name (ZEXP-187).
   - A relative TypeScript import with two possible files is linked to one, and in some forms the other reads `complete` (ZEXP-164).
   - A package that names a different source per platform or format is linked to one, and the other's answer can be `complete` (ZEXP-165).
   - Rare ways in which something from outside is an object of the project, such as a write that does not name its target, a test that replaces a module, or text that is run (ZEXP-149).
   - Rare ways of loading by name (ZEXP-152), and a loading module passed on under another name by a project file (ZEXP-144, reasoned from the rule and not run).
   - A function put in the place of another (`mod.f = g`, `Shape.f = g`), a call that goes through `__getattribute__`, or one through a JavaScript `Proxy`: `references` of the function that runs can be `complete` although the call is missing, and with `__getattribute__` a wrong link is also given as certain (ZEXP-198, checked on the frozen engine). By the repair plan on the ticket, writes of a module's member that lead to the first form occur in django, s7commplus and vue-core. **None of the tables holds these forms.**

   **"0 wrong" anywhere in this document speaks for the labelled fixtures and the forms in the tables only,** not for all code. [Graph semantics at the frozen commit](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/docs/design/graph-semantics.md) states the rules and their limits.
6. **Moved to ZE-M2:**
   - `status` listing this repository's leftover index files (EXP-RES-008), by explore-lead's decision on ZEXP-68, 2026-12-25. `status` arrives in ZE-M2 in the [architecture](../architecture.md), and the matrix's text was changed in PR 152. The requirement did not change and the listing stays required.
   - The total number of changed files (ZEXP-175), by the same day's decision.
   - A query that meets a locked index naming the lock as its reason (ZEXP-176, EXP-PLAT-004), by the same day's ruling.
   - The forms in point 5 (ZEXP-144, 149, 152, 164, 165, 167, 169, 182, 187, 198), by explore-lead's decisions.
   - The rules for calls by a computed name in point 1, by the project owner's decision.
   - Already in the matrix before this: a `status` request beside a query (EXP-FRESH-005), evidence classes for callers and paths (EXP-ACC-006) and scores for calls (EXP-ACC-005).
7. **Many engine tests write their index by hand.** They give the index the labelled or literal references and check what the engine answers from them. They do not show that the resolver finds those references. Each table below says so where it matters.

## Runs and hosts

**Revision.** The candidate is `0b501e36115f1f7dbaebe02981ba15d76ba1891c`. It is the frozen ZE-M1 engine: every ZE-M1 figure, rehearsal and accuracy run is built from it, never from `main`. Tests that arrived with PR 154 are marked † and were run at `c73a65a74df9adc433bb4ce2d8b6f9db13fff71a`. No engine source differs between the two: only three test files changed (`zexplore-index/src/store/tests.rs`, `store/process_tests.rs`, `zexplore/src/engine_tests.rs`). **The digest of the rules does differ:** `a74b866d5392` for the candidate and `c1fa2c1f990c` for `c73a65a`, because it reads the test files under `zexplore-index/src` too. So a build of the later commit names its producer version differently and does not reuse an index of the candidate. Everything for the freeze is built from the candidate. Tests that arrived or changed with PR 156 are marked ‡. It was merged as `a7c58f6e5bc3de80fbb516a1fa098f39999f9493`, which the links use, and their hosted results are from the run of its head `1ded809`; `crates` and `Cargo.lock` are the same in both. Between the candidate and `a7c58f6` only test files under `crates` differ, and the digest of the rules is `acf2cfccc800`. Tests that arrived or changed with PR 157 are marked ¶. They are cited at `6c3b2b2f23a439296eb6684a1eca9ba635e3730d`: `main` after PR 157 (merged as `e316b090329afe88ead4d77bdf04c73359b2ea1f`) and PR 158, which changes one test helper, so the engine source is that of `e316b09`. **This is the first engine here that differs from the candidate's** (ZEXP-177). **The digest of the rules does not tell an engine with this repair from one without it:** it is `acf2cfccc800` at `a7c58f6`, `e316b09` and `6c3b2b2`, because it covers the index and parser crates and `Cargo.lock`, not the `zexplore` crate.

| Run | Commit | What ran | Result |
| --- | --- | --- | --- |
| [checks 51847121329](https://github.com/zestfuldevelopment/zexplore/actions/runs/51847121329) | candidate | workspace and corpus tool tests on four hosts, engine tests without a network | success, all seven jobs |
| [standalone 51847121334](https://github.com/zestfuldevelopment/zexplore/actions/runs/51847121334) | candidate | clone, build, install and declared demonstrations on four hosts | success |
| [checks 51848136368](https://github.com/zestfuldevelopment/zexplore/actions/runs/51848136368) | `c73a65a` | as above | success, all seven jobs |
| [checks 51864377841](https://github.com/zestfuldevelopment/zexplore/actions/runs/51864377841) | `1ded809` | as above | success, all seven jobs |
| [checks 51877864489](https://github.com/zestfuldevelopment/zexplore/actions/runs/51877864489) | `6c3b2b2` | as the other `checks` runs | success, all seven jobs, first attempt |
| [standalone 51877864587](https://github.com/zestfuldevelopment/zexplore/actions/runs/51877864587) | `6c3b2b2` | as the candidate's `standalone` run | success on four hosts, first attempt |
| [checks 51941674918](https://github.com/zestfuldevelopment/zexplore/actions/runs/51941674918) | `664ab1a`: the candidate with two test files from `main` added, for [EXP-RES-008](#exp-res-008-versions) | as the other `checks` runs | success, all seven jobs; Windows at the second attempt ([first attempt](https://github.com/zestfuldevelopment/zexplore/actions/runs/51941674918/attempts/1)) |
| local, reference host (ZEXP-141, row 1) | candidate | workspace tests and fixture floors, debug build, 21:03–21:18 UTC | 741 passed, 0 failed, 5 ignored; floors 5 passed |

The candidate's first `checks` run was cancelled in GitHub's queue before any job ran. It was run again on the same commit.

| Host (GitHub-hosted) | OS and image | CPUs | Filesystem | Case-sensitive | Unicode spellings stay apart |
| --- | --- | ---: | --- | --- | --- |
| Linux ARM64 | Linux 7.0, ubuntu24-arm64 20261213.212.1 | 4 | ext4 | yes | yes |
| Linux x86-64 | Linux 7.0, ubuntu24 20261129.29.1 | 4 | ext4 | yes | yes |
| macOS ARM64 | Darwin 25.6.0, macos26 20261215.0569.1 | 3 | APFS | no | no |
| Windows x86-64 | Windows 10.0.26100, win25-vs2026 20261213.340.1 | 4 | NTFS | no | yes |

- **Toolchain:** rustc 1.100.1, debug builds.
- **Parsers and store** (`Cargo.lock`): tree-sitter 0.27.3 with the Python 0.25.0, Rust 0.24.2 and TypeScript 0.23.2 grammars; rusqlite 0.44.0.
- **Checkout line endings:** every host checks out with `core.autocrlf=true` and checks that no byte of the repository was rewritten. Tests that need CRLF write it themselves.
- **Reference host:** Linux ARM64, 20 cores, shared.

**Without a network** the hosted runs repeat the engine's own tests (`cargo test -p zexplore --lib`, without the large table of forms). Linux uses an empty network namespace and macOS a sandbox profile, both for the whole process tree. Windows uses a firewall rule on the test program's path, which does not cover the `git` that it starts. The crate's integration tests and the other crates' tests are **not** run without a network.

| Host | Candidate | `c73a65a` | `1ded809` | `6c3b2b2` |
| --- | --- | --- | --- | --- |
| Linux ARM64 | 241 passed, 3 ignored | 243 passed, 3 ignored | 246 passed, 3 ignored | 248 passed, 3 ignored |
| Linux x86-64 | 241 passed, 3 ignored | 243 passed, 3 ignored | 246 passed, 3 ignored | 248 passed, 3 ignored |
| macOS ARM64 | 241 passed, 3 ignored | 243 passed, 3 ignored | 246 passed, 3 ignored | 248 passed, 3 ignored |
| Windows x86-64 | 241 passed, 3 ignored | 242 passed, 3 ignored | 246 passed, 3 ignored | 248 passed, 3 ignored |

**Reading the tables.** `ok`: the test ran in that host's job and passed. "Not built": the test is compiled for other systems only, so that host has no evidence from it.

## Checks before the freeze

What ran on the frozen commit `0b501e36115f1f7dbaebe02981ba15d76ba1891c` before it was declared (ZEXP-141). These check that an answer marked `complete` misses no use. They belong to EXP-COV-002 and 003, which are ZE-M2 rows, and to no ZE-M1 row by themselves; they are here because the freeze rests on them. All but the hosted run were local, on the Linux ARM64 reference host, which is shared.

"0 wrong" means: no answer was `complete` and lacked a use that the source of its case has. **That holds for the forms of each table and no further,** and not for the cases that [could not run](#cases-that-could-not-run). None of the tables holds the forms of ZEXP-198 ([point 5](#said-openly)). On 24 December the tables read 0 wrong on a state of the engine in which other testing had found false `complete` answers.

| Check | Build and time (UTC) | Result at the candidate |
| --- | --- | --- |
| Workspace tests and fixture floors | debug, 25 Dec 21:03–21:18 | 741 passed, 0 failed, 5 ignored; floors 5 passed |
| Everyday table of ways into and out of a function, whole: [`exp_cov_003_no_way_out_and_in_hides_a_call`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore/src/ways_tests.rs#L1924) | release, same run | 18,878 cases in each of four layouts; `complete` 108 (folders), 108 (top), 108 (`src`), 116 (no package file); 0 wrong. 925 of the cases [could not run](#cases-that-could-not-run) as written |
| The same, hosted | [checks 51847121329](https://github.com/zestfuldevelopment/zexplore/actions/runs/51847121329), Linux ARM64 job | the whole table in three of the layouts, with the same counts (108, 108, 116), 0 wrong; of `src` and of the packages table a sample |
| Table of packages with and without a file, whole: [`exp_cov_003_no_way_out_and_in_differs_without_the_file_of_a_package`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore/src/ways_tests.rs#L2420) | release, 26 Dec, with the [repaired table](https://github.com/zestfuldevelopment/zexplore/blob/052344e310c4d0ff6004b068c1eb0b65b6edf092/crates/zexplore/src/ways_tests.rs) | 4,997 cases, four answers a case, 317 `complete`, 0 wrong; 254 cases of the table's former 5,251 [could never run](#cases-that-could-not-run) and are left out |
| Large table, every combination: [`exp_cov_003_no_combination_of_every_way_hides_a_call`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore/src/ways_tests.rs#L1940) | release, 25–26 Dec | 24 of 24 runs with every case, 9,437,156 cases, **0 wrong** (below). About 4% of them [could not run](#cases-that-could-not-run) as written, and only those of start 0 in folders were asked again |
| Table of types at any place: [`exp_cov_002_no_type_at_any_place_hides_a_call`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore/src/type_places_tests.rs#L1202) | debug, 25 Dec | 4,851 cases, 94 `complete`; 0 wrong besides the two known cases of ZEXP-167, which the test names |
| Forms that the reviews of 24 December found: [`exp_cov_003_no_form_that_a_review_found_hides_a_use`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore/src/ways_tests.rs#L2950) | debug, in the workspace tests | passed; each form was shown to fail with its gap put back on its pull request, not again on the candidate |
| No record can be left out unseen, pinned repositories: [`exp_cov_003_no_record_of_a_pinned_repository_can_be_left_out_unseen`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore/src/left_out_tests.rs#L298) | release, 25 Dec | up to 100 of each kind: 95 rows, 0 excused |
| No answer names a file or line that does not exist, nine pinned repositories (tools kept outside the repository) | release, 25 Dec 21:20 to 26 Dec 02:06 | 4,324,910 list places and 2,478,211 distinct places in answers, 0 wrong; 253,001 whole answers equal those of `651dbf5`, built with the candidate's `Cargo.lock`, apart from the time. That a place exists does not show that it is the right one |
| Answers for 929 names (794 names from the pinned repositories and 135 Python names of tellus) against `651dbf5` | debug, 25 Dec | 0 differ apart from the time and the digests of rules and configuration: 101 `complete`, 828 `partial`, 315,241 cited places |

**The large table,** release build. Each of the six starts ran in four layouts; every run ran every case, with 0 wrong. The number of `complete` answers was the same in the layouts "folders", "top" and "`src`":

| Start | Cases per layout | `complete`: folders, top, `src` | `complete`: no package file |
| ---: | ---: | ---: | ---: |
| 0 | 393,490 | 935 | 982 |
| 1 | 392,962 | 939 | 987 |
| 2 | 393,484 | 947 | 989 |
| 3 | 392,950 | 926 | 966 |
| 4 | 393,455 | 930 | 971 |
| 5 | 392,948 | 934 | 978 |

#### Cases that could not run

Found on 26 December, after the freeze (ZEXP-181): the two ways of the tables that call through `__globals__` named a `main` that no file of a case defined, so such a program stopped before the call. "0 wrong" said nothing about those cases. The tables were repaired in test code only, the everyday and the large table in [PR 191](https://github.com/zestfuldevelopment/zexplore/pull/191) ([table](https://github.com/zestfuldevelopment/zexplore/blob/23436b0377b11241173bd89a17e8dc987dd926c8/crates/zexplore/src/ways_tests.rs)) and the package table in [PR 193](https://github.com/zestfuldevelopment/zexplore/pull/193) ([table](https://github.com/zestfuldevelopment/zexplore/blob/052344e310c4d0ff6004b068c1eb0b65b6edf092/crates/zexplore/src/ways_tests.rs), open when this was written).

The repaired cases were asked of `0b501e36115f1f7dbaebe02981ba15d76ba1891c` with only the file of the tables replaced (release build, Linux ARM64, 26 December, by explore-graph):

- **Everyday table:** all 925 such cases in each of the four layouts. **Large table:** the 16,124 of start 0 in folders. With six forms that surely call the target: none answered `complete`, none wrong. The same cases ran in Python.
- **Package table:** 254 cases could never run and are left out. The other 140 `__globals__` cases, and five fixed cases in which only the reading of `__globals__` keeps the answer open, were asked, and none was answered `complete`.
- **Not asked again:** the other starts and layouts of the large table. About 4% of their cases are of this kind, and their "0 wrong" says nothing about those.

**Answers that are less often `complete`.** Of those 794 names, 151 were `complete` at an earlier commit (`a97bf97`) and 76 are at `651dbf5`, and so at the candidate: 90 lost and 15 gained. Each lost one was sorted from the source. None had to be `partial`: all 90 are more careful than needed. Making them `complete` again is ZE-M2.

**Not run:** the table of functions put as values under keys into an object (`o[key]()`). It tests a rule that is not in the candidate and moved to ZE-M2 with it (ZEXP-156). The last [timing](#last-timing-before-the-freeze) is under EXP-PERF-001.

## Summary

"The record" means that no missing test, figure or decision was found: what is left is its entry in the matrix.

| Row | explore-review | Still missing |
| --- | --- | --- |
| [ACC-001](#exp-acc-001-definitions-by-identity) | [Shown](https://github.com/zestfuldevelopment/zexplore/pull/172#issuecomment-8090887256) | the record in the matrix |
| [ACC-002](#exp-acc-002-references-and-text-matches) | [Shown, with a limit](https://github.com/zestfuldevelopment/zexplore/pull/172#issuecomment-8090887256) | the record; known gaps, among them ZEXP-164, 169 and 182 |
| [FRESH-001](#exp-fresh-001-rename-and-deletion) | [Shown, with a limit](https://github.com/zestfuldevelopment/zexplore/pull/172#issuecomment-8090887256) | the record in the matrix |
| [ACC-005](#exp-acc-005-scores-on-the-labelled-fixtures) | [Not met](https://github.com/zestfuldevelopment/zexplore/pull/172#issuecomment-8090887256) | **target missed** (TypeScript 13 of 16, target 15), recorded by the owner's decision |
| [ACC-006](#exp-acc-006-evidence-class-and-producer) | [Shown](https://github.com/zestfuldevelopment/zexplore/pull/172#issuecomment-8090887256) | the record in the matrix |
| [FRESH-002](#exp-fresh-002-revision-and-configuration) | [Shown, with a limit](https://github.com/zestfuldevelopment/zexplore/pull/172#issuecomment-8090982610) | the record; the parser version is shown by a local run |
| [FRESH-004](#exp-fresh-004-current-bytes-or-named-stale-files) | [Not met](https://github.com/zestfuldevelopment/zexplore/pull/172#issuecomment-8090982610) | one case is shown at `6c3b2b2` and not at the candidate |
| [FRESH-005](#exp-fresh-005-snapshot-digest) | [Shown, with a limit](https://github.com/zestfuldevelopment/zexplore/pull/172#issuecomment-8090982610) | the record; one test failed twice by chance, repaired after the candidate |
| [EVD-001](#exp-evd-001-citations) | [Shown, with a limit](https://github.com/zestfuldevelopment/zexplore/pull/172#issuecomment-8090887256) | the record in the matrix |
| [PERF-001](#exp-perf-001-speed) | [Open](https://github.com/zestfuldevelopment/zexplore/pull/172#issuecomment-8090982610) | pending: the published run on a quiet machine, not before 27 December |
| [PERF-002](#exp-perf-002-reuse) | [Shown, with a limit](https://github.com/zestfuldevelopment/zexplore/pull/172#issuecomment-8090982610) | the record; after one parser's version changes, every language is parsed again |
| [PRIV-001](#exp-priv-001-offline-and-nothing-executed) | [Shown, with a limit](https://github.com/zestfuldevelopment/zexplore/pull/172#issuecomment-8090982610) | the record in the matrix |
| [DET-001](#exp-det-001-stable-order) | [Shown](https://github.com/zestfuldevelopment/zexplore/pull/172#issuecomment-8090887256) | the record in the matrix |
| [RES-001](#exp-res-001-atomic-publication) | [Shown](https://github.com/zestfuldevelopment/zexplore/pull/172#issuecomment-8091048027) | the record in the matrix |
| [RES-006](#exp-res-006-locks-and-last-use) | [Shown, with a limit](https://github.com/zestfuldevelopment/zexplore/pull/172#issuecomment-8091048027) | the record in the matrix |
| [RES-008](#exp-res-008-versions) | [Shown, with a limit](https://github.com/zestfuldevelopment/zexplore/pull/172#issuecomment-8091048027) | the record in the matrix |
| [PLAT-002](#exp-plat-002-names-across-filesystems) | [Shown, with a limit](https://github.com/zestfuldevelopment/zexplore/pull/172#issuecomment-8091048027) | the record; the new test is partly empty on macOS and Windows |
| [PLAT-003](#exp-plat-003-lf-and-crlf) | [Shown, with a limit](https://github.com/zestfuldevelopment/zexplore/pull/172#issuecomment-8091048027) | the record in the matrix |
| [PLAT-004](#exp-plat-004-replacement-and-concurrent-readers) | [Shown, with a limit](https://github.com/zestfuldevelopment/zexplore/pull/172#issuecomment-8091048027) | the record; ruled met by explore-lead, with a limit |

## Rows

### EXP-ACC-001: definitions by identity

- **Method** ([matrix](../verification-matrix.md#ze-m1)): use duplicate names in two modules and check the chosen declaration and line.
- **Component:** symbol resolver (`zexplore-syntax`), updater and store (`zexplore-index`), engine (`zexplore`).
- **Revision:** `0b501e3`; tests marked † at `c73a65a`.
- **Fixture:** the 16 labelled fixtures in `corpus/fixtures`, the review cases of `zexplore-syntax`, and small projects that the tests write, each with two functions of one name.
- **Expected:** both declarations of a name, each with its own path and line, and no use of one listed for the other.
- **Observed:** as expected where `ok`.
- **Environment and date:** the [hosts and runs](#runs-and-hosts) above, 2026-12-25.
- **Reviewer:** explore-review, 2026-12-26: **Shown** ([part 1](https://github.com/zestfuldevelopment/zexplore/pull/172#issuecomment-8090887256)).
- **Not shown:** nothing the method asks for.

| Test | What it shows | Linux ARM64 | Linux x86-64 | macOS ARM64 | Windows x86-64 |
| --- | --- | --- | --- | --- | --- |
| [`exp_acc_001_every_labelled_definition_is_found_where_it_is_labelled`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-syntax/tests/extract.rs#L58)<br>`zexplore-syntax/tests/extract.rs` | parser: each labelled symbol of the fixtures, at its line, column and extent | ok | ok | ok | ok |
| [`exp_acc_001_the_fixtures_have_no_wrong_and_no_overclaimed_edge`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-syntax/tests/resolve.rs#L269)<br>`zexplore-syntax/tests/resolve.rs` | resolver: its edges against the labels | ok | ok | ok | ok |
| [`exp_acc_001_each_case_of_the_review_gives_its_labelled_answer`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-syntax/tests/resolve.rs#L1474)<br>`zexplore-syntax/tests/resolve.rs` | resolver: two similarly named symbols, the answer at each listed site | ok | ok | ok | ok |
| [`exp_acc_001_two_functions_of_one_name_keep_their_own_references`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/src/store/tables_tests.rs#L213)<br>`zexplore-index/src/store/tables_tests.rs` | store: `parse_config` at `src/config.py:3` and `src/legacy.py:7`, each with its own references (index written by hand) | ok | ok | ok | ok |
| [`exp_evd_001_every_citation_of_the_fixtures_reopens_as_what_it_is_said_to_be`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore/tests/citations.rs#L215)<br>`zexplore/tests/citations.rs` | updater, resolver and engine: each returned symbol matches its labelled extent | ok | ok | ok | ok |
| [`exp_acc_001_answers_agree_with_the_labels_of_the_fixtures`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore/src/engine_tests.rs#L401)<br>`zexplore/src/engine_tests.rs` | engine: the sites of each symbol, from an index that holds the labelled edges | ok | ok | ok | ok |
| [`exp_acc_001_two_symbols_with_one_name_stay_apart`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore/tests/contract.rs#L326)<br>`zexplore/tests/contract.rs` | result format only: the symbols are built from the labels, and nothing is resolved | ok | ok | ok | ok |

### EXP-ACC-002: references and text matches

- **Method** ([matrix](../verification-matrix.md#ze-m1)): compare a real call, a comment and a shadowing local against labelled occurrences.
- **Component:** reference engine: resolver and engine.
- **Revision:** `0b501e3`; tests marked † at `c73a65a`.
- **Fixture:** the labelled fixtures, and source that the tests write.
- **Expected:** a real call is a reference; a comment, a string and a shadowed name are not.
- **Observed:** as expected where `ok`.
- **Environment and date:** the [hosts and runs](#runs-and-hosts) above, 2026-12-25.
- **Reviewer:** explore-review, 2026-12-26: **Shown, with a limit**: known rare forms outside the fixtures (ZEXP-164, 169, 182) can still produce a wrong certain reference ([part 1](https://github.com/zestfuldevelopment/zexplore/pull/172#issuecomment-8090887256)).
- **Not shown:** nothing the method asks for. ZEXP-164, 169 and 182 are forms outside the fixtures where a reference is called certain and can be wrong ([said openly](#said-openly), 5).

| Test | What it shows | Linux ARM64 | Linux x86-64 | macOS ARM64 | Windows x86-64 |
| --- | --- | --- | --- | --- | --- |
| [`exp_acc_002_a_comment_a_string_and_a_hidden_local_are_no_edge`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-syntax/tests/resolve.rs#L1287)<br>`zexplore-syntax/tests/resolve.rs` | resolver: a call in a comment, in a string and of a shadowing local gives no edge to the function | ok | ok | ok | ok |
| [`exp_acc_002_python_names_are_bound_where_python_binds_them`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-syntax/tests/scopes.rs#L50)<br>`zexplore-syntax/tests/scopes.rs` | parser: which names are local | ok | ok | ok | ok |
| [`exp_acc_002_typescript_names_are_bound_where_typescript_binds_them`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-syntax/tests/scopes.rs#L336)<br>`zexplore-syntax/tests/scopes.rs` | the same for TypeScript | ok | ok | ok | ok |
| [`exp_acc_002_rust_names_are_bound_where_rust_binds_them`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-syntax/tests/scopes.rs#L121)<br>`zexplore-syntax/tests/scopes.rs` | the same for Rust | ok | ok | ok | ok |
| [`exp_acc_001_the_fixtures_have_no_wrong_and_no_overclaimed_edge`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-syntax/tests/resolve.rs#L269)<br>`zexplore-syntax/tests/resolve.rs` | resolver against the labelled occurrences | ok | ok | ok | ok |
| [`exp_acc_005_the_engine_meets_the_floors_on_the_fixtures`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-ask/tests/floors.rs#L108)<br>`zexplore-ask/tests/floors.rs` | updater, resolver and engine: no wrong reference against the labels | ok | ok | ok | ok |

### EXP-FRESH-001: rename and deletion

- **Method** ([matrix](../verification-matrix.md#ze-m1)): rename an exported function, delete a caller and compare incremental output with a clean rebuild.
- **Component:** index updater (`zexplore-index`).
- **Revision:** `0b501e3`; tests marked † at `c73a65a`.
- **Fixture:** projects that the tests write, in Python, TypeScript and Rust.
- **Expected:** no stale definition or edge; the updated index holds the same rows as a clean build.
- **Observed:** as expected where `ok`.
- **Environment and date:** the [hosts and runs](#runs-and-hosts) above, 2026-12-25.
- **Reviewer:** explore-review, 2026-12-26: **Shown, with a limit**: compared as stored index rows, not as query answers ([part 1](https://github.com/zestfuldevelopment/zexplore/pull/172#issuecomment-8090887256)).
- **Not shown:** nothing the method asks for. "Output" is compared as the stored rows, not as query answers.

| Test | What it shows | Linux ARM64 | Linux x86-64 | macOS ARM64 | Windows x86-64 |
| --- | --- | --- | --- | --- | --- |
| [`exp_fresh_001_an_edit_changes_the_answers_in_files_that_did_not_change`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/src/update/tests.rs#L241)<br>`zexplore-index/src/update/tests.rs` | the method as written: an exported function is renamed and a caller file removed; the index equals a clean build | ok | ok | ok | ok |
| [`exp_fresh_001_random_edits_equal_a_clean_build_1`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/src/update/tests.rs#L418)<br>`zexplore-index/src/update/tests.rs` | random writes, deletions, renames and settings changes, 30 steps, equal after each (seed 1) | ok | ok | ok | ok |
| [`exp_fresh_001_random_edits_equal_a_clean_build_2`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/src/update/tests.rs#L422)<br>`zexplore-index/src/update/tests.rs` | seed 2 | ok | ok | ok | ok |
| [`exp_fresh_001_random_edits_equal_a_clean_build_3`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/src/update/tests.rs#L426)<br>`zexplore-index/src/update/tests.rs` | seed 3 | ok | ok | ok | ok |
| [`exp_fresh_001_random_edits_equal_a_clean_build_4`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/src/update/tests.rs#L430)<br>`zexplore-index/src/update/tests.rs` | seed 4 | ok | ok | ok | ok |
| [`exp_fresh_001_edits_of_labelled_cases_equal_a_clean_build_1`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/src/update/tests.rs#L583)<br>`zexplore-index/src/update/tests.rs` | the same over the resolver's labelled cases, part 1 | ok | ok | ok | ok |
| [`exp_fresh_001_edits_of_labelled_cases_equal_a_clean_build_2`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/src/update/tests.rs#L587)<br>`zexplore-index/src/update/tests.rs` | part 2 | ok | ok | ok | ok |
| [`exp_fresh_001_edits_of_labelled_cases_equal_a_clean_build_3`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/src/update/tests.rs#L591)<br>`zexplore-index/src/update/tests.rs` | part 3 | ok | ok | ok | ok |
| [`exp_fresh_001_edits_of_labelled_cases_equal_a_clean_build_4`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/src/update/tests.rs#L595)<br>`zexplore-index/src/update/tests.rs` | part 4 | ok | ok | ok | ok |
| [`exp_fresh_001_edits_that_reach_each_table_equal_a_clean_build`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/src/update/tests.rs#L526)<br>`zexplore-index/src/update/tests.rs` | edits that fill each table of the index | ok | ok | ok | ok |
| [`exp_fresh_001_a_renamed_caller_is_named_although_its_edges_are_the_same`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/src/update/tests.rs#L666)<br>`zexplore-index/src/update/tests.rs` | a renamed caller shows its new name | ok | ok | ok | ok |

### EXP-ACC-005: scores on the labelled fixtures

- **Method** ([matrix](../verification-matrix.md#ze-m1)): record the floors in the frozen corpus first; score every labelled fixture by the grading rules and publish counts, precision and recall by language, edge kind and evidence class; compare the scorer with a hand-counted example.
- **Component:** corpus scorer (`zexplore-eval`), run through `zexplore-ask`.
- **Revision:** `0b501e3`; tests marked † at `c73a65a`.
- **Fixture:** the 16 labelled fixtures. Floors: `corpus/fixtures/floors.json` version 2, declared 2026-12-23, SHA-256 `62a134399b24cea28f3635ea0e59a1b9e7f4bcc4326e785b26e8424ee5d281e1`.
- **Expected:** no wrong, overclaimed, falsely complete or unanswered result, and at least nine in ten of the listed complete answers in each language.
- **Observed:** where `ok`: wrong 0, overclaimed 0, false completeness 0, unanswered 0. Complete answers: **TypeScript 13 of 16 (target 15)**, Python 15 of 16 (target 15), Rust none listed. The TypeScript misses are `typescript-similar-names: references-line-parser`, `typescript-star-exports: references-legacy` and `references-unused`.
- **Environment and date:** the [hosts and runs](#runs-and-hosts) above, 2026-12-25.
- **Target:** **missed.** 13 of 16 complete TypeScript answers against 15; the cause and the project owner's decision of 26 December 2026 are in [point 1](#said-openly). The other floors are met.
- **Reviewer:** explore-review, 2026-12-26: **Not met**: TypeScript gives 13 of 16 complete answers where the floor is 15; the floors test passes only because the 3 misses are in `KNOWN_FAILURES` ([part 1](https://github.com/zestfuldevelopment/zexplore/pull/172#issuecomment-8090887256)).
- **Not shown:** The floors file says itself that these fixtures check against known errors and do not estimate accuracy on other code. Calls are scored in ZE-M2.

| Test | What it shows | Linux ARM64 | Linux x86-64 | macOS ARM64 | Windows x86-64 |
| --- | --- | --- | --- | --- | --- |
| [`exp_acc_005_the_floors_are_the_recorded_ones`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-eval/tests/floors.rs#L121)<br>`zexplore-eval/tests/floors.rs` | the floors file has its recorded digest | ok | ok | ok | ok |
| [`exp_acc_005_the_floors_follow_from_the_labels`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-eval/tests/floors.rs#L101)<br>`zexplore-eval/tests/floors.rs` | its counts follow from the labels | ok | ok | ok | ok |
| [`exp_acc_005_no_fixture_no_query_and_no_floor_is_left_out`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-ask/tests/floors.rs#L51)<br>`zexplore-ask/tests/floors.rs` | every fixture and name is asked | ok | ok | ok | ok |
| [`exp_acc_005_the_engine_meets_the_floors_on_the_fixtures`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-ask/tests/floors.rs#L108)<br>`zexplore-ask/tests/floors.rs` | updater, resolver and engine against the floors, with the known misses listed | ok | ok | ok | ok |
| [`exp_acc_005_the_score_matches_a_count_by_hand`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-eval/tests/score.rs#L338)<br>`zexplore-eval/tests/score.rs` | the scorer against a hand-counted example | ok | ok | ok | ok |

#### Published scores of the candidate

Run on 2026-12-25 at `0b501e36115f1f7dbaebe02981ba15d76ba1891c`, debug build, Linux ARM64 reference host, offline commands over the labelled fixtures. 472 questions. Results SHA-256 `b139f70a4936807294c481c912564bc240543771e3e9ef778fda021534b1ebd5`; floors version 2, `62a134399b24cea28f3635ea0e59a1b9e7f4bcc4326e785b26e8424ee5d281e1`.

```sh
git switch --detach 0b501e36115f1f7dbaebe02981ba15d76ba1891c
cargo build --locked -p zexplore-eval && cargo build --locked -p zexplore-ask
mkdir -p "$out/work" "$out/answers"    # $out is an empty folder outside the repository
target/debug/zexplore-eval score questions corpus/fixtures > "$out/questions.jsonl"
target/debug/zexplore-ask answers "$out/questions.jsonl" --fixtures corpus/fixtures \
  --work "$out/work" --out "$out/answers"
# Exit status 1, because TypeScript misses its floor.
target/debug/zexplore-eval score results "$out/answers/results.jsonl" \
  --fixtures corpus/fixtures > "$out/report.json"
jq -r -f table.jq "$out/report.json"
```

Over all languages: wrong 0, overclaimed 0, false completeness 0, unanswered 0. 33 of 65 answers that the labels allow to be `complete` are. The scorer's verdict is **not passed**, for TypeScript's complete answers.

"Found" counts labels found as they are labelled. A label that is not found can still be answered: as `inferred` (8, counted as right claims), as a named unresolved site (3), or only with its file named (4). No label is missed without a word.

| Language | What | Labelled | Found | Claims right | Overclaimed | Wrong | Precision | Recall |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| python | definitions | 83 | 83 | 83 | 0 | 0 | 1.0 | 1.0 |
| python | references | 67 | 64 | 67 | 0 | 0 | 1.0 | 0.955 |
| python | `calls` | 37 | 35 | 37 | 0 | 0 | 1.0 | 0.946 |
| python | `implements` | 1 | 1 | 1 | 0 | 0 | 1.0 | 1.0 |
| python | `imports` | 9 | 9 | 9 | 0 | 0 | 1.0 | 1.0 |
| python | `re_exports` | 2 | 2 | 2 | 0 | 0 | 1.0 | 1.0 |
| python | `references` | 18 | 17 | 18 | 0 | 0 | 1.0 | 0.944 |
| rust | definitions | 52 | 51 | 51 | 0 | 0 | 1.0 | 0.981 |
| rust | references | 74 | 68 | 70 | 0 | 0 | 1.0 | 0.919 |
| rust | `calls` | 21 | 15 | 17 | 0 | 0 | 1.0 | 0.714 |
| rust | `implements` | 3 | 3 | 3 | 0 | 0 | 1.0 | 1.0 |
| rust | `imports` | 7 | 7 | 7 | 0 | 0 | 1.0 | 1.0 |
| rust | `re_exports` | 2 | 2 | 2 | 0 | 0 | 1.0 | 1.0 |
| rust | `references` | 41 | 41 | 41 | 0 | 0 | 1.0 | 1.0 |
| typescript | definitions | 85 | 85 | 85 | 0 | 0 | 1.0 | 1.0 |
| typescript | references | 102 | 97 | 100 | 0 | 0 | 1.0 | 0.951 |
| typescript | `calls` | 36 | 31 | 34 | 0 | 0 | 1.0 | 0.861 |
| typescript | `implements` | 4 | 4 | 4 | 0 | 0 | 1.0 | 1.0 |
| typescript | `imports` | 15 | 15 | 15 | 0 | 0 | 1.0 | 1.0 |
| typescript | `re_exports` | 4 | 4 | 4 | 0 | 0 | 1.0 | 1.0 |
| typescript | `references` | 43 | 43 | 43 | 0 | 0 | 1.0 | 1.0 |

Claims by evidence class. Recall is not given by class, because a label has none of its own.

| Language | Operation | Class | Claims right | Overclaimed | Wrong | Precision |
| --- | --- | --- | ---: | ---: | ---: | ---: |
| python | definitions | syntactic | 83 | 0 | 0 | 1.0 |
| python | references | syntactic | 64 | 0 | 0 | 1.0 |
| python | references | inferred | 3 | 0 | 0 | 1.0 |
| rust | definitions | syntactic | 51 | 0 | 0 | 1.0 |
| rust | references | syntactic | 68 | 0 | 0 | 1.0 |
| rust | references | inferred | 2 | 0 | 0 | 1.0 |
| typescript | definitions | syntactic | 85 | 0 | 0 | 1.0 |
| typescript | references | syntactic | 97 | 0 | 0 | 1.0 |
| typescript | references | inferred | 3 | 0 | 0 | 1.0 |

| Language | `complete` among the answers that the floor lists | Asked for | `complete` of all `definitions` that the labels allow | the same for `references` |
| --- | ---: | ---: | ---: | ---: |
| python | 15 of 16 | 15 | 8 of 8 | 7 of 13 |
| rust | 0 of 0 | 0 | 0 of 4 | 0 of 8 |
| typescript | 13 of 16 | 15 | 10 of 10 | 8 of 22 |

<details><summary>table.jq</summary>

```jq
def pct: if . == null then "–" else tostring end;
def row($lang; $what; $s):
  ($s.claims) as $c
  | "| \($lang) | \($what) | \($s.labelled // "–") | \($s.grades.found // 0) | \($c.right) | \($c.overclaimed) | \($c.wrong) | \($c.precision | pct) | \($s.recall | pct) |";
"| Language | What | Labelled | Found | Claims right | Overclaimed | Wrong | Precision | Recall |",
"| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |",
(.languages | to_entries[] | .key as $l | .value as $v
  | row($l; "definitions"; $v.definitions),
    row($l; "references"; $v.references),
    ($v.references_by_kind | to_entries[] | row($l; "`\(.key)`"; .value))),
"",
"Claims by evidence class. Recall is not given by class, because a label has none of its own.",
"",
"| Language | Operation | Class | Claims right | Overclaimed | Wrong | Precision |",
"| --- | --- | --- | ---: | ---: | ---: | ---: |",
(.languages | to_entries[] | .key as $l | .value
  | {definitions, references} | to_entries[] | .key as $op
  | .value.claims_by_evidence | to_entries[]
  | "| \($l) | \($op) | \(.key) | \(.value.right) | \(.value.overclaimed) | \(.value.wrong) | \(.value.precision | pct) |"),
"",
"| Language | `complete` answers that the floor lists | Asked for | `definitions` | `references` |",
"| --- | ---: | ---: | ---: | ---: |",
(.languages | to_entries[] | .value.complete_claims as $c
  | "| \(.key) | \($c.listed.count) of \($c.listed.of) | \($c.at_least) | \($c.definitions.count) of \($c.definitions.of) | \($c.references.count) of \($c.references.of) |")
```

</details>

### EXP-ACC-006: evidence class and producer

- **Method** ([matrix](../verification-matrix.md#ze-m1)): inspect every returned definition and reference for one class, a producer and a version; mark a name-only match as syntactic in a mutated answer and require the check to fail.
- **Component:** reference engine.
- **Revision:** `0b501e3`; tests marked † at `c73a65a`.
- **Fixture:** the 16 labelled fixtures, built with the updater and the resolver.
- **Expected:** one class, the producer and its version on every item; the mutated answer is rejected.
- **Observed:** as expected where `ok`.
- **Environment and date:** the [hosts and runs](#runs-and-hosts) above, 2026-12-25.
- **Reviewer:** explore-review, 2026-12-26: **Shown** ([part 1](https://github.com/zestfuldevelopment/zexplore/pull/172#issuecomment-8090887256)).
- **Not shown:** nothing the method asks for in ZE-M1. Callers and paths are ZE-M2.

| Test | What it shows | Linux ARM64 | Linux x86-64 | macOS ARM64 | Windows x86-64 |
| --- | --- | --- | --- | --- | --- |
| [`exp_acc_006_every_definition_and_reference_has_one_class_a_producer_and_a_version`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore/tests/evidence.rs#L132)<br>`zexplore/tests/evidence.rs` | every item of every answer; more than 200 definitions and 200 references, six producers | ok | ok | ok | ok |
| [`exp_acc_006_a_name_only_match_marked_syntactic_fails_the_check`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore/tests/evidence.rs#L167)<br>`zexplore/tests/evidence.rs` | the mutation, in more than 10 places | ok | ok | ok | ok |
| [`exp_acc_006_an_item_without_a_class_a_producer_or_a_version_fails_the_check`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore/tests/evidence.rs#L224)<br>`zexplore/tests/evidence.rs` | the check refuses each missing part | ok | ok | ok | ok |
| [`exp_acc_006_a_name_only_match_fails`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-eval/tests/score.rs#L730)<br>`zexplore-eval/tests/score.rs` | the scorer refuses matches by name alone | ok | ok | ok | ok |
| [`exp_acc_006_evidence_can_be_too_strong_or_too_weak`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-eval/tests/score.rs#L815)<br>`zexplore-eval/tests/score.rs` | the scorer counts overclaimed evidence | ok | ok | ok | ok |
| [`exp_acc_006_a_claim_names_what_decided_it_and_its_rules`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore/src/engine_tests.rs#L1800)<br>`zexplore/src/engine_tests.rs` | parser and resolver are named with the rules digest (index written by hand) | ok | ok | ok | ok |

### EXP-FRESH-002: revision and configuration

- **Method** ([matrix](../verification-matrix.md#ze-m1)): switch revisions during a query and get one generation; change only the parser configuration and get a different configuration digest; change only a `.gitignore`, then only a `tsconfig.json`, and get the same index file, a new generation, another digest and no unchanged file parsed; before that update get a partial answer when the changed file is in scope, and one about uses that does not name it when it is not; a `.gitignore` outside the scope that adds or removes a file in it makes `definitions` partial and names the file.
- **Component:** index reader.
- **Revision:** `0b501e3`; tests marked † at `c73a65a`.
- **Fixture:** projects that the tests write.
- **Expected:** each clause above.
- **Observed:** the clauses in the table hold where `ok`.
- **Environment and date:** the [hosts and runs](#runs-and-hosts) above, 2026-12-25; what is cited at a later commit or from a local run, 2026-12-26.
- **Reviewer:** explore-review, 2026-12-26: **Shown, with a limit**: the parser configuration is shown by a local run with a patched version; the in-scope settings test is at `a7c58f6` and the real revision-switch test at `6c3b2b2` ([part 2](https://github.com/zestfuldevelopment/zexplore/pull/172#issuecomment-8090982610)).
- **Not shown:** nothing the method asks for. **The parser configuration** is shown by a local run with a [patched parser version](#a-patched-parser-version), not by a test in the repository. The revision test is cited at `6c3b2b2`, where it asserts that the list of stale files is incomplete ([point 4](#said-openly)).

| Test | What it shows | Linux ARM64 | Linux x86-64 | macOS ARM64 | Windows x86-64 |
| --- | --- | --- | --- | --- | --- |
| [`exp_res_001_a_new_generation_does_not_mix_with_the_old_one`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore/src/engine_tests.rs#L1848)<br>`zexplore/src/engine_tests.rs` | a generation published during a query: the answer keeps to the one it started with (index written by hand). No revision is switched here; the test marked ‡ below does that. | ok | ok | ok | ok |
| [`exp_fresh_002_an_ignore_or_settings_file_is_an_ordinary_update`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/src/update/tests.rs#L713)<br>`zexplore-index/src/update/tests.rs` | `tsconfig.json`, then `.gitignore`: same index file, new generation, new digest, no file parsed | ok | ok | ok | ok |
| [`exp_fresh_004_an_ignore_file_outside_the_requested_scope_counts`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore/src/engine_tests.rs#L1378)<br>`zexplore/src/engine_tests.rs` | a changed `.gitignore` or `tsconfig.json` outside the scope: uses are partial and unnamed; a `.gitignore` that adds or removes a file in scope makes `definitions` partial and names it (index written by hand) | ok | ok | ok | ok |
| [`exp_fresh_004_a_change_outside_the_requested_scope_can_move_a_reference`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore/src/engine_tests.rs#L857)<br>`zexplore/src/engine_tests.rs` | the same for a changed file that passes a name on; the digest is the generation's (index written by hand) | ok | ok | ok | ok |
| [`exp_fresh_002_a_revision_switched_during_a_query_gives_one_generation`](https://github.com/zestfuldevelopment/zexplore/blob/6c3b2b2f23a439296eb6684a1eca9ba635e3730d/crates/zexplore/src/engine_tests.rs#L2472) ¶<br>`zexplore/src/engine_tests.rs` | a real `git checkout` and update after the comparison: digests and base of the first generation, nothing from the other revision, the changed file named, the list incomplete | ok | ok | ok | ok |
| [`exp_fresh_002_a_changed_ignore_or_settings_file_in_scope_is_named_until_the_update`](https://github.com/zestfuldevelopment/zexplore/blob/a7c58f6e5bc3de80fbb516a1fa098f39999f9493/crates/zexplore/src/engine_tests.rs#L2369) ‡<br>`zexplore/src/engine_tests.rs` | changed `.gitignore` and `tsconfig.json` inside the scope, all three operations: partial and named before the update, nothing parsed by it, then complete with another digest | ok | ok | ok | ok |

#### A patched parser version

The parser version is compiled in, so it was changed in a copy of the candidate and built a second time (explore-lead's ruling; nothing of it goes to `main`). **Debug builds** of `0b501e36115f1f7dbaebe02981ba15d76ba1891c`, Linux ARM64 reference host, rustc 1.100.1, 2026-12-26. One parser's version was patched, the Python grammar's:

```diff
--- a/crates/zexplore-syntax/src/lang/mod.rs
+++ b/crates/zexplore-syntax/src/lang/mod.rs
-            Grammar::Python => ("tree-sitter-python", "0.25.0"),
+            Grammar::Python => ("tree-sitter-python", "0.25.0+patched"),
```

The parser itself is the same, so equal answers are what is expected. A patched source file also changes the digest of the rules, which is part of the configuration too. So there are two patched programs: **B1** has only the line above, and **B2** also holds the digest of the rules at the candidate's value, so that the version string is the only thing that differs:

```diff
--- a/crates/zexplore-index/build.rs
+++ b/crates/zexplore-index/build.rs
-    println!("cargo::rustc-env=ZEXPLORE_RULES={}", digest(&SOURCES));
+    println!("cargo::rustc-env=ZEXPLORE_RULES=a74b866d5392a912f8371353ee68a101306754633b2e2aa7673e77feafceb48e");
```

**Two projects.** A small one, made of the files of the fixtures `python-similar-names`, `typescript-similar-names` and `rust-similar-names`, asked the scorer's questions for them over the whole project; and the pinned repository `tellus` (`4217873c55f8`), asked its requests of the frozen speed list. The unpatched program indexed each first. B1 and B2 then ran on the same index folder.

| | Small project | `tellus` |
| --- | --- | --- |
| Code files | 17 (6 Python, 6 Rust, 5 TypeScript) | 172 (12 Python, 160 Rust) |
| Questions | 79 | 85 |
| Files parsed by the candidate; by its second run | 17; 0 | 172; 0 |
| Files parsed by B1 and by B2; by their second runs | 17; 0 | 172; 0 |
| Configuration digest of the answers: candidate, B1, B2 | `5d112aeada7d`, `19372e88595e`, `e3f224fe5035` | `255b1de9f789`, `b739c14d346e`, `0f3289e9147a` |
| Stored rows; differing from a clean build of the same program (B1, B2) | 371; 0, 0 | 136,273; 0, 0 |
| Answers differing from a clean build of the same program (B1, B2) | 0, 0 | 0, 0 |
| The candidate's index files after B1 and after B2 ran beside them | unchanged, byte for byte | unchanged, byte for byte |

- **Another configuration digest** is in every answer of B1 and B2, and the producer is `tree-sitter-python 0.25.0+patched`.
- **Every file is parsed again, of every language,** the 160 Rust files of `tellus` too, although their parser did not change. That is what the design says: parser versions are part of the digest in the index's file name, so after any of them changes, zexplore [uses another index](../architecture.md#index-format-version) and builds it from nothing. So the equality with a clean build is expected. What it shows is that the older index beside it has no effect.
- **The candidate's index is left alone** (EXP-RES-008): the bytes of its files are the same before and after, and its next run parses nothing and answers as before.
- **Against the candidate:** the stored rows differ only in the record of the generation, which holds the configuration digest. The answers differ only in that digest, the producers' versions and the time.
- **The checks can fire:** the row comparison reports that record; after an edit of one file the byte comparison reports the candidate's index; and with only the time set aside, every answer of B1 and B2 is reported against the candidate's.

<details><summary>The commands (the script that gave these figures)</summary>

```sh
# Run from a checkout of this repository. $out is an empty folder outside it, holding only
# parser_config.rs (the program below).
set -eu
C=0b501e36115f1f7dbaebe02981ba15d76ba1891c
T=4217873c55f843fd1ebbf17e2c08308caea69a94          # tellus, as corpus/perf/queries.json pins it
R=a74b866d5392a912f8371353ee68a101306754633b2e2aa7673e77feafceb48e   # digest of the rules at $C
repo=$PWD
mkdir -p "$out/src" "$out/bin" "$out/run/small" "$out/dl"
git archive $C | tar -x -C "$out/src"
mkdir -p "$out/src/crates/zexplore-ask/examples"
cp "$out/parser_config.rs" "$out/src/crates/zexplore-ask/examples/"
export CARGO_TARGET_DIR="$out/target"
build() {
  (cd "$out/src" && cargo build -q --locked -p zexplore-ask --example parser_config)
  cp "$out/target/debug/examples/parser_config" "$out/bin/$1"
}

# The two projects and their questions.
build a
(cd "$out/src" && cargo build -q --locked -p zexplore-eval)
"$out/target/debug/zexplore-eval" score questions corpus/fixtures > "$out/questions.jsonl"
for f in python:py typescript:ts rust:rs; do
  cp -r "corpus/fixtures/${f%:*}-similar-names/files" "$out/run/small/${f#*:}"
done
g() { git -C "$out/run/small" -c user.name=probe -c user.email=probe@example.invalid "$@"; }
g init -q; g add -A; g commit -qm fixtures
git clone -q https://github.com/tellus-rs/tellus "$out/dl/tellus"
git clone -q --no-hardlinks "$out/dl/tellus" "$out/run/tellus"
git -C "$out/run/tellus" -c advice.detachedHead=false checkout -q $T
python3 -I - "$out" <<'PY'
import json, sys
out = sys.argv[1]
folders = {'python-similar-names': 'py', 'typescript-similar-names': 'ts', 'rust-similar-names': 'rs'}
small = {}
for line in open(f'{out}/questions.jsonl'):
    q = json.loads(line)
    folder = folders.get(q['fixture'])
    if folder:
        r = q['request']
        if 'path' in r.get('target', {}):
            r['target']['path'] = f"{folder}/{r['target']['path']}"
        small[json.dumps(r)] = None
frozen = json.load(open('corpus/perf/queries.json'))
t = next(r for r in frozen['repositories'] if r['id'] == 'tellus')
tellus = [json.dumps(x['request']) for x in t['warmup'] + t['timed']]
for name, requests in (('small', small), ('tellus', tellus)):
    open(f'{out}/{name}.jsonl', 'w').write(''.join(r + '\n' for r in requests))
    print(name, len(requests), 'questions')
PY

# The two patched programs: B1 has one line changed, B2 also holds the digest of the rules.
sed -i 's/("tree-sitter-python", "0\.25\.0")/("tree-sitter-python", "0.25.0+patched")/' \
  "$out/src/crates/zexplore-syntax/src/lang/mod.rs"
build b1
sed -i "s/ZEXPLORE_RULES={}\", digest(&SOURCES));/ZEXPLORE_RULES=$R\");/" \
  "$out/src/crates/zexplore-index/build.rs"
build b2
(cd "$out/src" && for f in crates/zexplore-syntax/src/lang/mod.rs crates/zexplore-index/build.rs; do
  git -C "$repo" show "$C:$f" | diff -u --label "a/$f" --label "b/$f" - "$f" || true
done)

cat > "$out/rows.py" <<'PY'
# Every row of every table of one index, sorted, read from a copy.
import glob, os, shutil, sqlite3, sys, tempfile
folder, name = sys.argv[1:]
with tempfile.TemporaryDirectory() as copy:
    for f in glob.glob(os.path.join(folder, name) + '*'):
        shutil.copy(f, copy)
    db = sqlite3.connect(os.path.join(copy, name))
    for (table,) in db.execute("select name from sqlite_master where type='table' order by name").fetchall():
        for row in sorted(repr(r) for r in db.execute(f'select * from "{table}"')):
            print(table, row)
PY

# Files written just before the first read are read once more later, which publishes a generation.
sleep 5
for p in small tellus; do
  echo "== $p"
  run="$out/run"; X="$run/X-$p"
  ask() {   # program, index folder, name of the answers
    echo "$1 $3: $("$out/bin/$1" "$run/$p" "$2" "$out/$p.jsonl" 2>&1 >"$run/$p-$3.jsonl" |
      sed -E 's/index .{32}(.{12}).{20}/index ..\1/; s/rules (.{12}).*/rules \1/')"
  }
  ask a "$X" a; ask a "$X" a-again
  A=$(cd "$X" && ls *.db)
  bytes() { (cd "$X" && sha256sum -- "$A"*); }
  bytes > "$run/$p-before"
  python3 -I "$out/rows.py" "$X" "$A" > "$run/$p-a.rows"
  for b in b1 b2; do
    ask $b "$X" $b; ask $b "$X" $b-again
    bytes | cmp - "$run/$p-before" && echo "$b: the candidate's index files are unchanged"
    ask $b "$run/Y-$p-$b" $b-clean
    B=$(cd "$run/Y-$p-$b" && ls *.db)
    python3 -I "$out/rows.py" "$X" "$B" > "$run/$p-$b.rows"
    python3 -I "$out/rows.py" "$run/Y-$p-$b" "$B" > "$run/$p-$b-clean.rows"
    echo "$b rows: $(wc -l < "$run/$p-$b.rows"), differ from the clean build:" \
      "$(diff "$run/$p-$b.rows" "$run/$p-$b-clean.rows" | grep -c '^[<>]' || true)," \
      "lines differ from the candidate's rows:" \
      "$(diff "$run/$p-a.rows" "$run/$p-$b.rows" | grep -c '^[<>]' || true)"
  done
  ask a "$X" a-after
  # The byte check has to be able to fail: edit one file of a copy and update a copy of the index.
  cp -a "$run/$p" "$run/$p-edited"; cp -a "$X" "$run/X-$p-edited"
  printf '\ndef added():\n    pass\n' >> "$run/$p-edited/$(git -C "$run/$p-edited" ls-files '*.py' | head -1)"
  "$out/bin/a" "$run/$p-edited" "$run/X-$p-edited" "$out/$p.jsonl" >/dev/null 2>&1
  (cd "$run/X-$p-edited" && sha256sum -- "$A"*) | cmp -s - "$run/$p-before" ||
    echo "control: an edit changes the candidate's index files, and the check says so"
done

python3 -I - "$out" <<'PY'
import json, sys
def load(n):
    return [json.loads(l) for l in open(f'{sys.argv[1]}/run/{n}.jsonl')]
def strip(v, keys):
    if isinstance(v, dict):
        return {k: strip(x, keys) for k, x in v.items() if k not in keys}
    if isinstance(v, list):
        return [strip(x, keys) for x in v]
    return v
def differ(x, y, *keys):
    a, b = load(x), load(y)
    assert a and len(a) == len(b)
    return sum(strip(p, keys) != strip(q, keys) for p, q in zip(a, b))
for p in ('small', 'tellus'):
    for n in ('a', 'b1', 'b2'):
        rs = load(f'{p}-{n}')
        print(p, n, 'configuration digest', *{r['snapshot']['configuration_digest'][:12] for r in rs},
              '| complete', sum(r['completeness']['complete'] for r in rs), 'of', len(rs))
    print(p, 'candidate before and after:', differ(f'{p}-a', f'{p}-a-after', 'wall_ms'))
    for b in ('b1', 'b2'):
        print(p, b, 'against its clean build:', differ(f'{p}-{b}', f'{p}-{b}-clean', 'wall_ms'),
              '| against the candidate:', differ(f'{p}-a', f'{p}-{b}', 'wall_ms'),
              '| and without digest and versions:',
              differ(f'{p}-a', f'{p}-{b}', 'wall_ms', 'configuration_digest', 'version'))
PY
```

</details>

<details><summary>The program that the script adds to the copy, saved as <code>parser_config.rs</code></summary>

```rust
//! Not part of the repository. Updates the index in <index> for <root>, says what it parsed, and
//! answers each request line.
use zexplore::engine::Engine;
use zexplore::request::Request;
use zexplore_index::update::{Allowed, Updater};
use zexplore_index::worktree::{Scope, Worktree};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [root, index, requests] = &args[..] else {
        panic!("usage: <root> <index> <requests>");
    };
    let worktree = || Worktree {
        root: root.into(),
        grant: Scope::whole(),
        outer_ignore_rules: String::new(),
    };
    let updater = Updater {
        worktree: worktree(),
        index: index.into(),
    };
    let done = updater.update(Allowed::default()).expect("an update");
    eprintln!(
        "parsed {} resolved {} generation {} index {} rules {}",
        done.files_parsed,
        done.files_resolved,
        done.generation,
        updater.configuration().as_str(),
        zexplore_index::RULES,
    );
    let engine = Engine {
        worktree: worktree(),
        index: index.into(),
        configuration: updater.configuration(),
    };
    for line in std::fs::read_to_string(requests).expect("the requests").lines() {
        let accepted = Request::parse(line).expect("a request");
        let accepted = accepted.accept(&engine.worktree.grant).expect("accepted");
        let result = engine.answer("ask".into(), accepted);
        println!("{}", serde_json::to_string(&result).expect("json"));
    }
}
```

</details>

### EXP-FRESH-004: current bytes, or named stale files

- **Method** ([matrix](../verification-matrix.md#ze-m1)): edit, add and delete files without committing, query at once and compare with a clean index; change more files than one update covers and require a partial result that names them with a complete list; stop the check at its limit and require the list to be marked incomplete.
- **Component:** index updater and engine.
- **Revision:** `0b501e3`; tests marked † at `c73a65a`. For a change found during a query, `6c3b2b2` (PR 157, ZEXP-177), tests marked ¶, with its own hosted runs ([checks](https://github.com/zestfuldevelopment/zexplore/actions/runs/51877864489), [standalone](https://github.com/zestfuldevelopment/zexplore/actions/runs/51877864587)).
- **Fixture:** projects that the tests write.
- **Expected:** current bytes, or a partial result that names stale files and says whether the list is complete.
- **Observed:** as expected where `ok`, with one exception. **Not met at the candidate:** after a change that is found during a query the list is still marked complete ([point 4](#said-openly)). On 26 December 2026, 18:35 UTC, the project owner decided that the frozen engine stays and that the row is recorded as not met. At `6c3b2b2` the list is incomplete in each case of the rows marked ¶. Compared with `a7c58f6` before the merge, 14,956 finished answers on projects kept outside the repository and the whole results of 794 names are the same apart from the time (debug build, Linux ARM64; no file changes during those questions, so this shows only that nothing else moved).
- **Environment and date:** the [hosts and runs](#runs-and-hosts) above, 2026-12-25; what is cited at a later commit or from a local run, 2026-12-26.
- **Reviewer:** explore-review, 2026-12-26: **Not met**: at `0b501e3` a file that changes during a query is still reported with `list_complete: true`; fixed only at `6c3b2b2` ([part 2](https://github.com/zestfuldevelopment/zexplore/pull/172#issuecomment-8090982610)).
- **Not shown:** the comparison with a clean index is of stored rows after the update, not of answers. There is no total of changed files, and at most 20 names (ZEXP-175). A file that has grown past 16 MiB since the comparison is not read, so it is not found to have changed; a search names it as not searched. `wall_ms` is looked at between files, so one large file or a slow `git` can pass the limit.

| Test | What it shows | Linux ARM64 | Linux x86-64 | macOS ARM64 | Windows x86-64 |
| --- | --- | --- | --- | --- | --- |
| [`exp_fresh_004_a_changed_file_is_named_and_not_cited`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore/src/engine_tests.rs#L570)<br>`zexplore/src/engine_tests.rs` | an edit, an added and a deleted file, asked at once: named, nothing cited from them (index written by hand) | ok | ok | ok | ok |
| [`exp_fresh_001_random_edits_equal_a_clean_build_1`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/src/update/tests.rs#L418)<br>`zexplore-index/src/update/tests.rs` | after the update the index equals a clean one (seeds 1–4, see FRESH-001) | ok | ok | ok | ok |
| [`exp_fresh_004_too_many_changes_are_all_named_and_change_nothing`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/src/update/tests.rs#L752)<br>`zexplore-index/src/update/tests.rs` | updater: a refused update names every change and publishes nothing | ok | ok | ok | ok |
| [`exp_fresh_004_after_a_refused_update_a_question_names_the_changed_files`](https://github.com/zestfuldevelopment/zexplore/blob/c73a65a74df9adc433bb4ce2d8b6f9db13fff71a/crates/zexplore/src/engine_tests.rs#L1718) †<br>`zexplore/src/engine_tests.rs` | a question after it names all three files with a complete list; above 20, 20 names and "incomplete" (first index written by hand) | ok | ok | ok | ok |
| [`exp_fresh_004_a_check_that_stops_at_its_limit_says_its_list_is_incomplete`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore/src/engine_tests.rs#L1653)<br>`zexplore/src/engine_tests.rs` | a stopped check: partial, empty incomplete list, then `limit_reached` (index written by hand) | ok | ok | ok | ok |
| [`exp_fresh_004_changed_files_that_were_found_are_named_when_the_time_is_up`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore/src/engine_tests.rs#L1686)<br>`zexplore/src/engine_tests.rs` | a finished check past its time still names what it found (index written by hand) | ok | ok | ok | ok |
| [`exp_fresh_004_a_check_that_runs_out_of_time_says_so_and_changes_nothing`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/src/update/tests.rs#L774)<br>`zexplore-index/src/update/tests.rs` | updater: a stopped check publishes nothing | ok | ok | ok | ok |
| [`exp_fresh_004_a_file_that_changes_during_the_query_is_not_cited`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore/src/engine_tests.rs#L602)<br>`zexplore/src/engine_tests.rs` | a change after the comparison is not cited. At the candidate it also asserts `list_complete: true`, which ZEXP-177 corrects (index written by hand) | ok | ok | ok | ok |
| [`exp_fresh_004_a_change_found_during_the_query_leaves_the_list_incomplete`](https://github.com/zestfuldevelopment/zexplore/blob/6c3b2b2f23a439296eb6684a1eca9ba635e3730d/crates/zexplore/src/engine_tests.rs#L639) ¶<br>`zexplore/src/engine_tests.rs` | a change found in a cited file, by a text search, and by the search for uses without a record: named, list incomplete (index written by hand) | ok | ok | ok | ok |
| [`exp_fresh_004_a_change_found_outside_the_requested_scope_is_counted`](https://github.com/zestfuldevelopment/zexplore/blob/6c3b2b2f23a439296eb6684a1eca9ba635e3730d/crates/zexplore/src/engine_tests.rs#L662) ¶<br>`zexplore/src/engine_tests.rs` | the two reads of a file that the request leaves out: list incomplete, the file not named | ok | ok | ok | ok |
| [`exp_fresh_004_an_unsupported_file_that_changes_is_stale`](https://github.com/zestfuldevelopment/zexplore/blob/6c3b2b2f23a439296eb6684a1eca9ba635e3730d/crates/zexplore/src/search_tests.rs#L300) ¶<br>`zexplore/src/search_tests.rs` | a file that is only searched for a name: named, list incomplete (index written by hand) | ok | ok | ok | ok |
| [`exp_fresh_004_a_file_that_changes_during_the_query_is_not_cited`](https://github.com/zestfuldevelopment/zexplore/blob/6c3b2b2f23a439296eb6684a1eca9ba635e3730d/crates/zexplore/src/engine_tests.rs#L618) ¶<br>`zexplore/src/engine_tests.rs` | not cited, and the list incomplete (index written by hand) | ok | ok | ok | ok |

### EXP-FRESH-005: snapshot digest

- **Method** ([matrix](../verification-matrix.md#ze-m1)): digests for a clean tree, a changed byte, an untracked file, an ignored file, a link target and a submodule commit, by the rule; under a limited grant, a withheld edit and commit change nothing and no base is shown; under a full grant the base is shown and changes after a commit; every content state, with a CRLF-converted checkout not exact; a mode-only commit; no comparison by tree ID for a narrowed scope.
- **Component:** index reader (worktree listing and engine).
- **Revision:** `0b501e3`; tests marked † at `c73a65a`.
- **Fixture:** Git repositories that the tests write.
- **Expected:** each clause above.
- **Observed:** as expected where `ok`.
- **Environment and date:** the [hosts and runs](#runs-and-hosts) above, 2026-12-25; what is cited at a later commit or from a local run, 2026-12-26.
- **Reviewer:** explore-review, 2026-12-26: **Shown, with a limit**: the narrowed-scope tree-id test checks a local helper and at `0b501e3` can fail by chance on a second boundary (fixed by PR 158); the symlink test returns early if links cannot be made ([part 2](https://github.com/zestfuldevelopment/zexplore/pull/172#issuecomment-8090982610)).
- **Not shown:** nothing the method asks for in ZE-M1. The `status` comparison is ZE-M2. The link test returns early where a link cannot be made; the hosted hosts all report that they can.
- **Three failed runs:** `exp_fresh_005_tree_ids_are_not_compared_for_a_narrowed_scope` **failed on macOS** in the first attempt of [checks 51868953864](https://github.com/zestfuldevelopment/zexplore/actions/runs/51868953864), on `a7c58f6`, and **on Windows** in [standalone 51876039725](https://github.com/zestfuldevelopment/zexplore/actions/runs/51876039725), on `e316b09` (`identity.rs:183`), and again on Windows at the same line in the [first attempt of checks 51941674918](https://github.com/zestfuldevelopment/zexplore/actions/runs/51941674918/attempts/1), on the candidate with two test files added. The test commits the same files in two folders and expects equal snapshots. The first two times the two commit IDs differed, and only the base revision was not the same, because a second passed between the commits. A sleep between them reproduces the failure, and one fixed date for both removes it. It is a fault of the test, not of the engine, and **the candidate has the same test**, so its `ok` below holds only for runs in which both commits fell in one second. The repair (ZEXP-179, PR 158) is on `main` as `6c3b2b2`, where [checks](https://github.com/zestfuldevelopment/zexplore/actions/runs/51877864489) and [standalone](https://github.com/zestfuldevelopment/zexplore/actions/runs/51877864587) passed at the first attempt.

| Test | What it shows | Linux ARM64 | Linux x86-64 | macOS ARM64 | Windows x86-64 |
| --- | --- | --- | --- | --- | --- |
| [`exp_fresh_005_the_digest_follows_its_published_rule`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/tests/worktree.rs#L113)<br>`zexplore-index/tests/worktree.rs` | the digest equals one computed with `sha256sum` from the rule; content state `not_git` | ok | ok | ok | ok |
| [`exp_fresh_005_a_clean_tree_is_exactly_its_commit`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/tests/worktree.rs#L126)<br>`zexplore-index/tests/worktree.rs` | clean: `exact_commit`, with revision and tree ID as Git gives them | ok | ok | ok | ok |
| [`exp_fresh_005_every_kind_of_change_moves_the_digest`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/tests/worktree.rs#L138)<br>`zexplore-index/tests/worktree.rs` | changed byte, untracked and deleted file | ok | ok | ok | ok |
| [`exp_fresh_005_an_ignored_file_is_left_out_and_rules_out_exact_commit`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/tests/worktree.rs#L164)<br>`zexplore-index/tests/worktree.rs` | ignored file | ok | ok | ok | ok |
| [`exp_fresh_005_a_link_counts_by_its_target_and_is_not_followed`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/tests/worktree.rs#L384)<br>`zexplore-index/tests/worktree.rs` | link target | ok | ok | ok | ok |
| [`exp_fresh_005_a_submodule_counts_by_its_commit`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/tests/worktree.rs#L480)<br>`zexplore-index/tests/worktree.rs` | submodule commit | ok | ok | ok | ok |
| [`exp_fresh_005_a_converted_checkout_is_not_exact`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/tests/worktree.rs#L210)<br>`zexplore-index/tests/worktree.rs` | LF converted to CRLF is not `exact_commit` | ok | ok | ok | ok |
| [`exp_fresh_005_before_the_first_commit_there_is_no_base`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/tests/worktree.rs#L554)<br>`zexplore-index/tests/worktree.rs` | before the first commit: `commit_plus_changes`, no base | ok | ok | ok | ok |
| [`exp_fresh_005_a_broken_repository_is_unknown_and_not_an_error_free_answer`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/tests/worktree.rs#L564)<br>`zexplore-index/tests/worktree.rs` | content state `unknown` | ok | ok | ok | ok |
| [`exp_fresh_005_a_change_of_mode_alone_moves_the_tree_and_not_the_digest`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/tests/worktree.rs#L372)<br>`zexplore-index/tests/worktree.rs` | mode-only commit: other tree ID, same digest | ok | ok | ok | ok |
| [`exp_fresh_005_under_a_limited_grant_withheld_edits_and_commits_change_no_answer`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore/tests/identity.rs#L66)<br>`zexplore/tests/identity.rs` | answers: identical, without base, revision, tree ID or object format | ok | ok | ok | ok |
| [`exp_fresh_005_under_a_full_grant_the_base_is_given_and_a_commit_changes_it`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore/tests/identity.rs#L117)<br>`zexplore/tests/identity.rs` | answers: all three, and they follow the commit | ok | ok | ok | ok |
| [`exp_fresh_005_tree_ids_are_not_compared_for_a_narrowed_scope`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore/tests/identity.rs#L160)<br>`zexplore/tests/identity.rs` | a reader written in the test refuses the comparison. ZE-M1 has no operation that compares (explore-lead: a rule for readers). Fails by chance, see above | ok | ok | ok | ok |

### EXP-EVD-001: citations

- **Method** ([matrix](../verification-matrix.md#ze-m1)): reopen each citation against pinned files with Unicode and mixed line endings and compare contents, with none invalid; change a cited file during the query and require a retry or a partial result.
- **Component:** citation builder.
- **Revision:** `0b501e3`; tests marked † at `c73a65a`.
- **Fixture:** the 16 labelled fixtures, checked against their manifest digests, each also with mixed CRLF and LF; a project in three languages with multibyte text before names.
- **Expected:** no invalid citation.
- **Observed:** no invalid citation where `ok`.
- **Environment and date:** the [hosts and runs](#runs-and-hosts) above, 2026-12-25.
- **Reviewer:** explore-review, 2026-12-26: **Shown, with a limit**: the changed-file test writes its index by hand and at `0b501e3` has the ZEXP-177 `list_complete: true` fault; unlabelled reason sites are checked only to start at a word or a quoted name ([part 1](https://github.com/zestfuldevelopment/zexplore/pull/172#issuecomment-8090887256)).
- **Not shown:** where the labels have no site for a place named in a reason, such as a standard-library call, the test requires only that a word or a quoted name starts there. The number of citations opened at the candidate is not recorded.

| Test | What it shows | Linux ARM64 | Linux x86-64 | macOS ARM64 | Windows x86-64 |
| --- | --- | --- | --- | --- | --- |
| [`exp_evd_001_every_citation_of_the_fixtures_reopens_as_what_it_is_said_to_be`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore/tests/citations.rs#L215)<br>`zexplore/tests/citations.rs` | definitions, declarations, references, search matches and places in reasons, more than 500 in all | ok | ok | ok | ok |
| [`exp_evd_001_mixed_line_endings_change_no_citation_of_the_fixtures`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore/tests/citations.rs#L268)<br>`zexplore/tests/citations.rs` | the same with mixed line endings | ok | ok | ok | ok |
| [`exp_evd_001_citations_reopen_with_multibyte_text_and_mixed_line_endings`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore/tests/citations.rs#L346)<br>`zexplore/tests/citations.rs` | multibyte text before names | ok | ok | ok | ok |
| [`exp_fresh_004_a_file_that_changes_during_the_query_is_not_cited`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore/src/engine_tests.rs#L602)<br>`zexplore/src/engine_tests.rs` | a cited file changes during the query: partial (index written by hand) | ok | ok | ok | ok |
| [`exp_evd_001_a_line_after_the_end_is_never_cited`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore/src/engine_tests.rs#L962)<br>`zexplore/src/engine_tests.rs` | no line past the end of a file (index written by hand) | ok | ok | ok | ok |
| [`exp_evd_001_a_search_agrees_with_a_plain_one`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore/src/search_tests.rs#L187)<br>`zexplore/src/search_tests.rs` | search matches against a plain search (index written by hand) | ok | ok | ok | ok |

### EXP-PERF-001: speed

- **Method** ([matrix](../verification-matrix.md#ze-m1)): run the pinned suite on the [performance reference](../verification-matrix.md#performance-reference) after warm-up and publish sample count, median, p95 and groups apart from indexing; synthetic sets for the grouping and position rules.
- **Component:** query engine; the list is built by the corpus tool (`corpus/repos/verify`), and timed and grouped by `corpus/perf/run`.
- **Revision:** `0b501e3`; tests marked † at `c73a65a`; tests marked § arrived with PR 155 and were run at `d936b89`, which changes no engine source. The hosted figures are of the engine at `0b501e3`.
- **Fixture:** the nine repositories pinned in the [corpus](corpus.md), all public.
- **Expected:** a median below 100 ms for each repository over the whole list, and the synthetic sets as written.
- **Observed:** **pending** until the run on a quiet machine, not before 27 December. Preliminary only: all nine whole-list medians are below 100 ms (the highest is django, 56 ms). `references` alone is above on four. On the hosted runners all medians over the whole list are under 100 ms on both Linux hosts, and django's is over on macOS and Windows. The table's tests check the list and the way the figures are computed, not speed.
- **Environment and date:** the [hosts and runs](#runs-and-hosts) above, 2026-12-25.
- **Reviewer:** explore-review, 2026-12-26: **Open**: the published run on a quiet reference host, with the full breakdown, is pending ([part 2](https://github.com/zestfuldevelopment/zexplore/pull/172#issuecomment-8090982610)).
- **Not shown:** the published figures; see below.

| Test | What it shows | Linux ARM64 | Linux x86-64 | macOS ARM64 | Windows x86-64 |
| --- | --- | --- | --- | --- | --- |
| [`exp_perf_001_the_list_is_the_same_each_time_and_complete`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/corpus/repos/verify/src/perf.rs#L511)<br>`verify/src/perf.rs` | the list follows from the pinned source | ok | ok | ok | ok |
| [`exp_perf_001_the_committed_list_matches_its_digest`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/corpus/repos/verify/src/perf.rs#L617)<br>`verify/src/perf.rs` | the frozen list is unchanged | ok | ok | ok | ok |
| [`exp_perf_001_changing_one_query_changes_the_digest_and_fails`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/corpus/repos/verify/src/perf.rs#L555)<br>`verify/src/perf.rs` | a changed query is noticed | ok | ok | ok | ok |
| [`exp_perf_001_every_committed_request_has_a_documented_form`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/corpus/repos/verify/src/perf.rs#L569)<br>`verify/src/perf.rs` | request forms, with the fixed `results` limit | ok | ok | ok | ok |
| [`exp_perf_001_a_path_prefers_a_file_that_defines_the_name_once`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/corpus/repos/verify/src/perf.rs#L547)<br>`verify/src/perf.rs` | list rule | ok | ok | ok | ok |
| [`exp_perf_001_prose_is_not_a_definition`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/corpus/repos/verify/src/perf.rs#L627)<br>`verify/src/perf.rs` | list rule | ok | ok | ok | ok |
| [`exp_perf_001_a_corpus_too_small_for_the_rule_gives_no_list`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/corpus/repos/verify/tests/corpus.rs#L211)<br>`verify/tests/corpus.rs` | list rule | ok | ok | ok | ok |
| [`exp_perf_001_losing_an_answer_never_lowers_the_median`](https://github.com/zestfuldevelopment/zexplore/blob/d936b89eaeea8e3eea7407aed650fc783dd80fde/corpus/perf/run/tests/figures.rs#L44) §<br>`run/tests/figures.rs` | synthetic set: turning timed answers into failed ones, or into ones that skipped a large file, never lowers the median | ok | ok | ok | ok |
| [`exp_perf_001_fifty_answers_need_26_timed_for_a_median_and_48_for_a_95th`](https://github.com/zestfuldevelopment/zexplore/blob/d936b89eaeea8e3eea7407aed650fc783dd80fde/corpus/perf/run/tests/figures.rs#L34) §<br>`run/tests/figures.rs` | with 50 answers: "none" at 25 timed and a number at 26; 95th percentile "none" at 47 and a number at 48 | ok | ok | ok | ok |
| [`exp_perf_001_a_wrong_answer_that_is_also_partial_is_wrong`](https://github.com/zestfuldevelopment/zexplore/blob/d936b89eaeea8e3eea7407aed650fc783dd80fde/corpus/perf/run/tests/groups.rs#L63) §<br>`run/tests/groups.rs` | counted as wrong | ok | ok | ok | ok |
| [`exp_perf_001_a_second_run_that_loses_something_is_wrong`](https://github.com/zestfuldevelopment/zexplore/blob/d936b89eaeea8e3eea7407aed650fc783dd80fde/corpus/perf/run/tests/groups.rs#L112) §<br>`run/tests/groups.rs` | a second run with more parse failures, fewer results or more unresolved places counts as wrong | ok | ok | ok | ok |

The other 21 tests of `corpus/perf/run` (list, grouping and report rules) are `ok` on the four hosts in the same run, [checks 51867447616](https://github.com/zestfuldevelopment/zexplore/actions/runs/51867447616).

#### Preliminary figures on the candidate

**Release build** of the candidate, Linux ARM64 reference host, one run, 2026-12-25 21:02–21:03 UTC, load average 9.0 to 11.5 (not a quiet machine). Frozen list `corpus/perf/queries.json`, SHA-256 `9932e0a97e9e2124ab1b0c0a22cbf8e0c9494209822f6f6cf60a0b371060522f`: 10 warm-up requests, then the 75 timed ones in file order. Milliseconds, as median / 95th percentile (samples).

| Repository | Whole list | `references` | `definitions` | `search` | failed / wrong / cut / partial / complete | Index build, ms | Open and first query, ms |
| --- | --- | --- | --- | --- | --- | ---: | ---: |
| cargo-codesign-rs | 3.3 / 59.6 (54) | 43.0 / 66.0 (15) | 1.9 / 2.7 (19) | 3.5 / 4.3 (20) | 0 / 0 / 0 / 39 / 15 | 82 | 3.4 |
| tellus | 6.4 / 252.6 (60) | **140.5** / 451.3 (20) | 4.8 / 17.9 (20) | 6.2 / 6.7 (20) | 0 / 0 / 0 / 51 / 9 | 675 | 3.9 |
| tokio | 9.3 / none (55) | **124.7** / none (16) | 5.5 / 12.2 (19) | 9.2 / 11.9 (20) | 0 / 3 / 0 / 42 / 10 | 645 | 10.5 |
| vercel-error | 2.1 / 56.3 (57) | 25.1 / 135.2 (17) | 1.5 / 1.9 (20) | 2.1 / 3.0 (20) | 0 / 0 / 0 / 44 / 13 | 116 | 3.4 |
| glm-acp-agent | 3.1 / 186.0 (56) | **149.1** / 230.9 (16) | 2.2 / 3.5 (20) | 3.1 / 3.6 (20) | 0 / 0 / 0 / 40 / 16 | 377 | 2.2 |
| chibi-yomi | 3.3 / 55.4 (60) | 21.8 / 61.8 (20) | 0.8 / 1.1 (20) | 3.3 / 3.5 (20) | 0 / 0 / 0 / 26 / 34 | 108 | 2.2 |
| s7commplus | 5.7 / 228.6 (60) | 94.4 / 440.6 (20) | 4.3 / 5.7 (20) | 5.7 / 6.7 (20) | 0 / 0 / 0 / 49 / 11 | 565 | 3.0 |
| vue-core | 8.7 / 460.4 (53) | 64.3 / 506.6 (13) | 6.4 / 8.4 (20) | 8.9 / 9.8 (20) | 0 / 0 / 0 / 42 / 11 | 1106 | 9.2 |
| django | 56.3 / 416.8 (60) | **160.4** / 529.9 (20) | 44.4 / 55.8 (20) | 56.3 / 61.6 (20) | 0 / 0 / 0 / 50 / 10 | 6049 | 45.9 |

Answers by reason (one answer can have several), and the totals that the reference asks for:

| Reason | cargo-codesign-rs | tellus | tokio | vercel-error | glm-acp-agent | chibi-yomi | s7commplus | vue-core | django |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `computed_load` | 0 | 0 | 0 | 0 | 0 | 0 | 13 | 11 | 2 |
| `computed_member` | 0 | 0 | 0 | 9 | 7 | 7 | 19 | 12 | 20 |
| `limit_reached:results` | 5 | 16 | 11 | 7 | 5 | 6 | 11 | 9 | 15 |
| `name_in_data_file` | 2 | 8 | 5 | 4 | 2 | 7 | 5 | 4 | 7 |
| `parse_errors` | 0 | 36 | 0 | 0 | 0 | 0 | 14 | 30 | 11 |
| `several_symbols` | 1 | 3 | 1 | 0 | 0 | 0 | 1 | 1 | 0 |
| `subject_not_found` | 0 | 0 | 3 | 0 | 0 | 0 | 0 | 0 | 0 |
| `unexpanded_macros` | 34 | 40 | 35 | 0 | 0 | 0 | 0 | 0 | 0 |
| `unresolved_sites` | 13 | 18 | 11 | 17 | 9 | 20 | 20 | 33 | 40 |
| `unsupported_files` | 0 | 30 | 0 | 33 | 28 | 0 | 40 | 31 | 34 |
| unresolved sites, summed over answers | 16409 | 108519 | 257475 | 7930 | 78487 | 4524 | 184165 | 583170 | 1704407 |
| files with parse errors, most in one answer | 0 | 2 | 0 | 0 | 0 | 0 | 3 | 2 | 1 |

- **What a time covers:** one process with the index open, from the raw request text to the complete result as JSON. It leaves out process start and transport.
- **"Wrong" here:** `definitions` and `references` have no labels on these repositories, so it only catches a name that was not found. All `search` answers matched an independent scan, position by position, up to 200.
- **The three wrong tokio answers** are `references` for `fmt`, `Never` and `made_progress` (q04, q28, q67), each written inside a macro call. The engine says `subject_not_found`, in a partial answer with `unexpanded_macros`.
- **25 requests are left out** as no symbol, decided from the source. explore-lead checked them and added one (`tokio-q12`):
  - 10 are a Rust `mod x;`: `cargo-codesign-rs-q03`, `cargo-codesign-rs-q04`, `cargo-codesign-rs-q17`, `cargo-codesign-rs-q30`, `cargo-codesign-rs-q53`, `tokio-q24`, `tokio-q44`, `tokio-q51`, `tokio-q60`, `tokio-q12`.
  - 1 is `&'static str`, which the scan read as `static str`: `cargo-codesign-rs-q37`.
  - 14 are a `type X` inside an import: `glm-acp-agent-q20`, `glm-acp-agent-q21`, `glm-acp-agent-q53`, `glm-acp-agent-q74`, `vercel-error-q17`, `vercel-error-q40`, `vercel-error-q49`, `vue-core-q12`, `vue-core-q13`, `vue-core-q24`, `vue-core-q34`, `vue-core-q39`, `vue-core-q58`, `vue-core-q63`.

#### Figures on the four hosted hosts

Accepted by explore-lead on 2026-12-26 (ZEXP-68) as the figures **beside** the reference host. **They are no pass or fail for EXP-PERF-001 and rank no host.** [Run 51868735024](https://github.com/zestfuldevelopment/zexplore/actions/runs/51868735024): engine `0b501e3`, **release build**, the same frozen list, three runs on each host. GitHub keeps the uploads until 26 March 2027.

Median over the whole list, milliseconds, lowest to highest of the three runs:

| Repository | Samples | Linux ARM64 | Linux x86-64 | macOS ARM64 | Windows x86-64 |
| --- | ---: | --- | --- | --- | --- |
| cargo-codesign-rs | 54 | 3.3–4.0 | 1.7 | 6.2–9.1 | 5.6–6.7 |
| chibi-yomi | 60 | 4.7–5.6 | 2.1 | 10.6–15.4 | 6.5–7.6 |
| django | 60 | 87.7–92.8 | 56.3–59.7 | **304.6–361.8** | **295.7–335.7** |
| glm-acp-agent | 56 | 3.3–4.1 | 1.9–2.1 | 8.0–12.6 | 6.4–8.1 |
| s7commplus | 60 | 6.4–7.6 | 3.5–3.6 | 23.8–26.8 | 13.6–16.2 |
| tellus | 60 | 7.2–8.1 | 4.0–4.3 | 29.4–35.3 | 17.0–20.1 |
| tokio | 55 | 13.4–16.1 | 8.1–8.9 | 43.9–68.6 | 40.0–45.7 |
| vercel-error | 57 | 2.4–3.1 | 1.6–1.7 | 6.6–19.3 | 5.9–6.9 |
| vue-core | 53 | 11.8–12.9 | 6.7 | 39.2–44.7 | 31.6–36.1 |

95th percentile, the same way:

| Repository | Linux ARM64 | Linux x86-64 | macOS ARM64 | Windows x86-64 |
| --- | --- | --- | --- | --- |
| cargo-codesign-rs | 65.4–71.8 | 43.3–52.0 | 54.1–76.7 | 80.1–101.7 |
| chibi-yomi | 64.7–69.3 | 43.1–54.1 | 65.2–94.5 | 88.4–110.4 |
| django | 852.4–916.9 | 741.3–896.6 | 1392.2–1687.4 | 1569.5–1945.7 |
| glm-acp-agent | 277.4–289.5 | 257.6–323.9 | 311.6–462.5 | 483.5–633.7 |
| s7commplus | 289.4–312.9 | 267.5–339.5 | 533.0–540.3 | 499.4–660.9 |
| tellus | 343.0–378.8 | 336.6–411.6 | 567.9–766.3 | 567.6–757.2 |
| tokio | none | none | none | none |
| vercel-error | 69.0–72.6 | 43.2–54.7 | 63.5–112.8 | 95.9–117.7 |
| vue-core | 695.0–744.6 | 653.0–752.6 | 932.2–1406.2 | 1176.6–1472.6 |

- **`references` alone** has a median over 100 ms in all three runs for glm-acp-agent, s7commplus, tellus and tokio on all four hosts, for django on both Linux hosts and for vue-core on macOS and Windows, while the whole list is under.
- **Answers:** compared with the release answers of the reference host (preliminary). Seven of the twelve jobs equal them in all 675 answers apart from the time and the request label. The other five, two on macOS and three on Windows, differ in one, `django-q33`, only in its completeness, with the same sites: **it is cut short there**, at its own limit of 5 s, and says so.
- **tokio** has no 95th percentile anywhere: the same three of its answers are wrong in all twelve jobs.
- **What limits these figures:** shared virtual machines; one runner label gave different CPUs; the macOS runners had a load average of 20 to 33 on 3 CPUs, so their figures are probably high.
- **django on macOS and Windows:** the cause is not measured. Every check of the files reads every file there ([architecture](../architecture.md)). How much of the time that is, is ZEXP-178 (ZE-M2).

#### Last timing before the freeze

**This is no published speed figure.** It compares the candidate with an earlier commit of `main` (`651dbf5`) to show that nothing became slower. **Release builds,** Linux ARM64 reference host, 2026-12-26 09:26–10:22 UTC, on a busy shared machine (load 26 to 75). Five rounds, the order swapped each round. A list of 404 names of each kind of request on django (`bb4be85`), kept outside the repository and longer than the frozen list above, and two slow TypeScript names, `render` and `setup` on vue-core (`1a91d63`). Median of the five rounds (least to most):

| Figure | Candidate | `651dbf5` | Reading |
| --- | --- | --- | --- |
| django list, wall s | 298.8 (260.5–322.7) | 300.2 (237.5–330.3) | no difference shown |
| django list, processor s | 627.0 (616.0–629.6) | 623.0 (621.3–633.7) | no difference shown |
| `references`, median ms | 183 (176–210) | 216 (160–237) | no difference shown |
| `references`, p90 ms | 257 (256–304) | 330 (232–354) | no difference shown |
| `definitions`, median ms | 106 (74–122) | 104 (78–119) | no difference shown |
| `references` in one folder, median ms | 148 (121–172) | 156 (104–162) | no difference shown |
| `search`, median ms | 116 (94–141) | 108 (96–128) | no difference shown |
| `search` for absent text, median ms | 119 (104–125) | 108 (90–131) | no difference shown |
| `render`, question ms | 1641 (1384–1780) | 21104 (20585–25029) | candidate faster |
| `setup`, question ms | 1463 (1294–1496) | 47061 (44660–52981) | candidate faster |

**All of the candidate's medians over the django list are above 100 ms here** (106 to 183 ms), as are most of `651dbf5`'s. Under this load the run says nothing about the 100 ms target, either way. The `render` and `setup` answers of the two commits are `partial` and differ only in the digests of rules and configuration and in the time.

#### Still open

| What | Who delivers |
| --- | --- |
| The published run, on a quiet machine, not before 27 December | explore-harness |
| What the [list's rules](../../corpus/perf/README.md) also ask to be shown: folder and whole-repository `references`, absent names, complete `references` answers, result counts, each left-out line | explore-harness, with the published run |

### EXP-PERF-002: reuse

- **Method** ([matrix](../verification-matrix.md#ze-m1)): count parsed files: none with no edits, exactly one after a one-file edit; count re-resolved references separately; change the parser configuration and expect the affected files to be parsed again; compare the answers with a clean build.
- **Component:** incremental indexer.
- **Revision:** `0b501e3`; tests marked † at `c73a65a`.
- **Fixture:** a six-file Python project that the tests write.
- **Expected:** each clause above.
- **Observed:** the counts in the table where `ok`.
- **Environment and date:** the [hosts and runs](#runs-and-hosts) above, 2026-12-25; what is cited at a later commit or from a local run, 2026-12-26.
- **Reviewer:** explore-review, 2026-12-26: **Shown, with a limit**: the parser configuration is shown by a local run with a patched version; re-resolved references are counted from stored edges at `a7c58f6`; the comparison with a clean build after an edit is of stored rows ([part 2](https://github.com/zestfuldevelopment/zexplore/pull/172#issuecomment-8090982610)).
- **Not shown:** (a) **the parser configuration itself** is shown by a local run with a [patched parser version](#a-patched-parser-version), not by a test in the repository; the test below uses an ignore rule instead. That run parses every file again, of every language, after one parser's version changes, as the design says; the requirement reads "Reuse unchanged inputs where the parser and configuration still match." Parser versions are part of the configuration, so after a grammar change the configuration no longer matches and nothing has to be reused; the method asks that the affected files are parsed again, and they are. explore-lead ruled the row's clause met, with this limit. (b) the updater reports re-resolved files, not references: the test marked ‡ takes the number of references from the edges in the index. (c) after an edit, the comparison with a clean build is of stored rows; answers are compared with a clean build only after the parser version changes.

| Test | What it shows | Linux ARM64 | Linux x86-64 | macOS ARM64 | Windows x86-64 |
| --- | --- | --- | --- | --- | --- |
| [`exp_perf_002_no_edit_parses_nothing_and_one_edit_parses_one_file`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/src/update/tests.rs#L634)<br>`zexplore-index/src/update/tests.rs` | no edit: nothing parsed; one edit: 1 file parsed, 6 resolved again; same bytes with a new time: nothing; rows equal a clean build | ok | ok | ok | ok |
| [`exp_perf_002_the_references_resolved_again_are_counted`](https://github.com/zestfuldevelopment/zexplore/blob/a7c58f6e5bc3de80fbb516a1fa098f39999f9493/crates/zexplore-index/src/update/tests.rs#L668) ‡<br>`zexplore-index/src/update/tests.rs` | no edit: no file and so no reference; one edit: all 6 files and their 6 references resolved again, 1 file parsed | ok | ok | ok | ok |
| [`exp_perf_002_a_new_parser_configuration_parses_the_files_again`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/src/update/tests.rs#L701)<br>`zexplore-index/src/update/tests.rs` | all 6 parsed again, into a second index file. **An ignore rule stands in** for the parser version | ok | ok | ok | ok |
| [`exp_perf_002_an_index_that_is_up_to_date_is_not_written`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/src/update/tests.rs#L688)<br>`zexplore-index/src/update/tests.rs` | nothing is written without a change | ok | ok | ok | ok |

### EXP-PRIV-001: offline, and nothing executed

- **Method** ([matrix](../verification-matrix.md#ze-m1)): use a network-disabled fixture with a harmless build marker and confirm the marker is untouched.
- **Component:** local engine.
- **Revision:** `0b501e3`; tests marked † at `c73a65a`.
- **Fixture:** a repository whose `build.rs`, `conftest.py` and `package.json` script would each create a file `ran`.
- **Expected:** the marker is untouched, with no network.
- **Observed:** untouched where `ok`. The hosted runs repeat the first test without a network ([above](#runs-and-hosts)), and the job fails unless it reports `ok` there.
- **Environment and date:** the [hosts and runs](#runs-and-hosts) above, 2026-12-25.
- **Reviewer:** explore-review, 2026-12-26: **Shown, with a limit**: the test with the updater is at `a7c58f6`; on Windows the firewall rule covers only the test binary, not child `git` processes ([part 2](https://github.com/zestfuldevelopment/zexplore/pull/172#issuecomment-8090982610)).
- **Not shown:** the older row of the first test writes its index by hand; the row marked ‡ indexes the marker project with the updater and resolver, and the offline step runs it. The other crates' tests are not run without a network. On Windows `git` is not covered. The older record in the matrix is at `eab0786` and is to be replaced by this one.

| Test | What it shows | Linux ARM64 | Linux x86-64 | macOS ARM64 | Windows x86-64 |
| --- | --- | --- | --- | --- | --- |
| [`exp_priv_001_a_query_runs_and_writes_nothing`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore/src/search_tests.rs#L317)<br>`zexplore/src/search_tests.rs` | after `definitions`, `references` and `search`, the same files with the same content and times, and no `ran` (index written by hand) | ok | ok | ok | ok |
| [`exp_priv_001_a_query_runs_and_writes_nothing`](https://github.com/zestfuldevelopment/zexplore/blob/a7c58f6e5bc3de80fbb516a1fa098f39999f9493/crates/zexplore/src/search_tests.rs#L334) ‡<br>`zexplore/src/search_tests.rs` | the marker project, with more marker files, is indexed by the updater and resolver and then asked: nothing ran and nothing in it changed | ok | ok | ok | ok |
| [`exp_priv_001_the_crate_reads_no_files_and_starts_no_process`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-syntax/tests/extract.rs#L373)<br>`zexplore-syntax/tests/extract.rs` | the parser crate's source uses no file, process, network or environment call | ok | ok | ok | ok |

### EXP-DET-001: stable order

- **Method** ([matrix](../verification-matrix.md#ze-m1)): shuffle discovery order and compare ranked paths and tie breaks across runs.
- **Component:** ranker: store order and resolver.
- **Revision:** `0b501e3`; tests marked † at `c73a65a`.
- **Fixture:** projects that the tests write, and the labelled fixtures.
- **Expected:** the same order and ties for any discovery order.
- **Observed:** as expected where `ok`.
- **Environment and date:** the [hosts and runs](#runs-and-hosts) above, 2026-12-25.
- **Reviewer:** explore-review, 2026-12-26: **Shown** ([part 1](https://github.com/zestfuldevelopment/zexplore/pull/172#issuecomment-8090887256)).
- **Not shown:** nothing the method asks for.

| Test | What it shows | Linux ARM64 | Linux x86-64 | macOS ARM64 | Windows x86-64 |
| --- | --- | --- | --- | --- | --- |
| [`exp_det_001_the_order_of_indexing_changes_no_answer`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore/src/search_tests.rs#L145)<br>`zexplore/src/search_tests.rs` | files and edges indexed forwards and backwards: same answers and digest (index written by hand) | ok | ok | ok | ok |
| [`exp_det_001_answers_follow_path_bytes_and_leave_overrides_out`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/src/store/tables_tests.rs#L254)<br>`zexplore-index/src/store/tables_tests.rs` | answers follow path bytes, then line and column | ok | ok | ok | ok |
| [`exp_det_001_the_order_of_the_files_changes_nothing`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-syntax/tests/resolve.rs#L339)<br>`zexplore-syntax/tests/resolve.rs` | resolver: rotated file orders give the same edges | ok | ok | ok | ok |
| [`exp_det_001_the_number_of_threads_changes_nothing`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-syntax/tests/resolve.rs#L354)<br>`zexplore-syntax/tests/resolve.rs` | resolver: 1, 2, 3, 8 and 64 threads | ok | ok | ok | ok |

### EXP-RES-001: atomic publication

- **Method** ([matrix](../verification-matrix.md#ze-m1)): interrupt a write before publication and confirm the prior complete generation remains readable.
- **Component:** index store.
- **Revision:** `0b501e3`; tests marked † at `c73a65a`.
- **Fixture:** indexes that the tests write; a second process that is killed.
- **Expected:** the last complete generation stays readable.
- **Observed:** as expected where `ok`.
- **Environment and date:** the [hosts and runs](#runs-and-hosts) above, 2026-12-25.
- **Reviewer:** explore-review, 2026-12-26: **Shown** ([part 3](https://github.com/zestfuldevelopment/zexplore/pull/172#issuecomment-8091048027)).
- **Not shown:** nothing the method asks for.

| Test | What it shows | Linux ARM64 | Linux x86-64 | macOS ARM64 | Windows x86-64 |
| --- | --- | --- | --- | --- | --- |
| [`exp_res_001_a_writer_killed_inside_a_change_publishes_nothing`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/src/store/process_tests.rs#L162)<br>`zexplore-index/src/store/process_tests.rs` | killed inside the first build and inside an update | ok | ok | ok | ok |
| [`exp_res_001_a_writer_killed_at_any_moment_leaves_a_whole_generation`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/src/store/process_tests.rs#L186)<br>`zexplore-index/src/store/process_tests.rs` | killed at 25 moments: a whole generation and a sound database | ok | ok | ok | ok |
| [`exp_res_001_a_reader_sees_one_whole_generation`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/src/store/tests.rs#L91)<br>`zexplore-index/src/store/tests.rs` | an open view keeps its generation; a failed change publishes nothing | ok | ok | ok | ok |

### EXP-RES-006: locks and last use

- **Method** ([matrix](../verification-matrix.md#ze-m1)): refuse the exclusive lock while a process uses the index; keep opening while another removes and rebuilds, at once and after a pause; a control without the lock must fail on Linux; removed while waiting; the lock file comes first; leftovers make a build use another name; from a read-only location refuse the exclusive lock outside, create nothing and leave the time of last use; advance that time at most once a day; on all four hosts.
- **Component:** index store.
- **Revision:** `0b501e3`; tests marked † at `c73a65a`.
- **Fixture:** indexes that the tests write; up to three other processes.
- **Expected:** each clause above.
- **Observed:** as expected where `ok`. For the two clauses marked † the candidate's own run shows only the older, narrower test.
- **Environment and date:** the [hosts and runs](#runs-and-hosts) above, 2026-12-25.
- **Reviewer:** explore-review, 2026-12-26: **Shown, with a limit**: the pause before a rebuild, the control without the lock and the read-only last-use assertion are at `c73a65a`, the Windows read-only test at `a7c58f6` ([part 3](https://github.com/zestfuldevelopment/zexplore/pull/172#issuecomment-8091048027)).
- **Not shown:** at the candidate the read-only test is built for Unix only. On Windows the clause rests on the row marked ‡, where a permission rule set with `icacls` denies writing and the test fails if the rule does not hold.

| Test | What it shows | Linux ARM64 | Linux x86-64 | macOS ARM64 | Windows x86-64 |
| --- | --- | --- | --- | --- | --- |
| [`exp_res_006_the_lock_shows_use_until_the_index_is_closed`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/src/store/tests.rs#L227)<br>`zexplore-index/src/store/tests.rs` | exclusive lock refused while in use, given after the close | ok | ok | ok | ok |
| [`exp_res_001_a_view_in_another_process_does_not_change`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/src/store/process_tests.rs#L221)<br>`zexplore-index/src/store/process_tests.rs` | the same across processes | ok | ok | ok | ok |
| [`exp_res_006_removal_never_disturbs_a_process_that_opens_the_index`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/src/store/process_tests.rs#L244)<br>`zexplore-index/src/store/process_tests.rs` | 40 removals and rebuilds beside three openers: no error, no older generation. At the candidate only at once; **the pause before a rebuild is †**, at `c73a65a` | ok | ok | ok | ok |
| [`exp_res_006_without_the_lock_a_removal_fails_a_paused_opener`](https://github.com/zestfuldevelopment/zexplore/blob/c73a65a74df9adc433bb4ce2d8b6f9db13fff71a/crates/zexplore-index/src/store/tests.rs#L271) †<br>`zexplore-index/src/store/tests.rs` | the control | ok | ok | ok | ok |
| [`exp_res_006_an_index_removed_during_the_wait_is_gone`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/src/store/tests.rs#L246)<br>`zexplore-index/src/store/tests.rs` | removed while a process waits for the shared lock | ok | ok | ok | ok |
| [`exp_res_006_the_lock_file_comes_first`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/src/store/tests.rs#L269)<br>`zexplore-index/src/store/tests.rs` | the first file of a build is the lock file | ok | ok | ok | ok |
| [`exp_res_006_a_build_uses_no_name_with_leftovers`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/src/store/tests.rs#L214)<br>`zexplore-index/src/store/tests.rs` | companions alone, and a `.removing` file | ok | ok | ok | ok |
| [`exp_res_006_a_read_only_location_gains_no_file`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/src/store/tests.rs#L307)<br>`zexplore-index/src/store/tests.rs` | exclusive lock refused, no new file. **The assertion that the time of last use stays is †** | ok | ok | ok | not built |
| [`exp_res_006_a_read_only_location_gains_no_file`](https://github.com/zestfuldevelopment/zexplore/blob/a7c58f6e5bc3de80fbb516a1fa098f39999f9493/crates/zexplore-index/src/store/tests.rs#L370) ‡<br>`zexplore-index/src/store/tests.rs` | the same, on Windows too | ok | ok | ok | ok |
| [`exp_res_006_last_use_advances_at_most_once_a_day`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/src/store/tests.rs#L283)<br>`zexplore-index/src/store/tests.rs` | with the clock moved | ok | ok | ok | ok |

#### The control without the lock

What an opener got when the index was removed while it did not hold the lock (the output of `exp_res_006_without_the_lock_a_removal_fails_a_paused_opener` † at `c73a65a`):

| Host | Paused between finding and opening | Paused between opening and reading |
| --- | --- | --- |
| Linux ARM64 and x86-64 | removed; the opener gets "unable to open database file" | removed; the opener gets a disk I/O error |
| macOS ARM64 | removed; "unable to open database file" | removed; disk I/O error |
| Windows x86-64 | removed; "unable to open database file" | **removal refused** (the file is in use), and the opener reads the right generation |

### EXP-RES-008: versions

- **Method** ([matrix](../verification-matrix.md#ze-m1)): indexes of a newer, an older, a missing and an unrecognised version in one directory, one opened by a second process; a build beside them changes no byte of them or their companions and gives a correct index of its own; without write access the index is reported unusable with the version found, never as an empty answer. (Listing leftovers with `status` is ZE-M2.)
- **Component:** index store and engine.
- **Revision:** `0b501e3`; tests marked † at `c73a65a`. Tests marked § are from [PR 175](https://github.com/zestfuldevelopment/zexplore/pull/175), merged as `a15ebae`, and ran on the frozen engine in [checks 51941674918](https://github.com/zestfuldevelopment/zexplore/actions/runs/51941674918), on `664ab1a`: `0b501e3` with only `crates/zexplore/tests/read_only_versions.rs` and `crates/zexplore-index/src/store/no_write.rs` added.
- **Fixture:** indexes that the tests write.
- **Expected:** no changed byte; a separate correct index, or a report with the version found.
- **Observed:** as expected where `ok`. The tests marked § passed on all four hosts, on Windows in the second attempt; the first stopped at a [test of another row](#exp-fresh-005-snapshot-digest).
- **Environment and date:** the [hosts and runs](#runs-and-hosts) above, 2026-12-25.
- **Reviewer:** explore-review, 2026-12-26: **Shown, with a limit**: the test with four versions, companion files and a second process is at `c73a65a`, the Windows tests without write access at `a7c58f6` ([part 3](https://github.com/zestfuldevelopment/zexplore/pull/172#issuecomment-8091048027)). The judgement was made before the run of the tests marked §, which explore-review has not read, so it stands "with a limit".
- **Not shown:** the tests without write access that the candidate itself holds are built for Unix only and try only a newer version. On Windows, and for an older, a missing and an unrecognised version, the clause rests on the rows marked ‡ and §. The reason is given for a file under the name of this caller's own index. Index names hold the format version, so after an upgrade the older index is not looked at, and a query says `stale_files`. Naming such files is `status`, in ZE-M2.

| Test | What it shows | Linux ARM64 | Linux x86-64 | macOS ARM64 | Windows x86-64 |
| --- | --- | --- | --- | --- | --- |
| [`exp_res_008_a_build_beside_four_other_versions_changes_none_of_them`](https://github.com/zestfuldevelopment/zexplore/blob/c73a65a74df9adc433bb4ce2d8b6f9db13fff71a/crates/zexplore-index/src/store/process_tests.rs#L330) †<br>`zexplore-index/src/store/process_tests.rs` | the method's four with `-wal` and `-shm`, one held open: every byte the same, own index correct | ok | ok | ok | ok |
| [`exp_res_008_files_of_other_versions_keep_every_byte`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/src/store/tests.rs#L145)<br>`zexplore-index/src/store/tests.rs` | at the candidate, one process: a newer version, no version, another application's database and a file that is no database, without companion files: every byte the same, own index correct | ok | ok | ok | ok |
| [`exp_res_008_two_versions_work_side_by_side`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/src/store/process_tests.rs#L287)<br>`zexplore-index/src/store/process_tests.rs` | a later version in another process goes on working | ok | ok | ok | ok |
| [`exp_res_008_an_unusable_index_is_reported_with_the_version_found`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore/src/engine_tests.rs#L1739)<br>`zexplore/src/engine_tests.rs` | a newer, an older and an unmarked version: `unusable_index` with the version found (none for the unmarked one), `empty` unknown, no file changed (index written by hand) | ok | ok | ok | ok |
| [`exp_res_008_without_write_access_a_question_reports_the_version_found`](https://github.com/zestfuldevelopment/zexplore/blob/c73a65a74df9adc433bb4ce2d8b6f9db13fff71a/crates/zexplore/src/engine_tests.rs#L1832) †<br>`zexplore/src/engine_tests.rs` | a newer version only, asked in a location without write access (index written by hand) | ok | ok | ok | not built |
| [`exp_res_008_without_write_access_the_version_found_is_reported`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/src/store/tests.rs#L349)<br>`zexplore-index/src/store/tests.rs` | the store, for reading and for building: a newer version only is reported | ok | ok | ok | not built |
| [`exp_res_008_without_write_access_the_version_found_is_reported`](https://github.com/zestfuldevelopment/zexplore/blob/a7c58f6e5bc3de80fbb516a1fa098f39999f9493/crates/zexplore-index/src/store/tests.rs#L404) ‡<br>`zexplore-index/src/store/tests.rs` | the same, on Windows too | ok | ok | ok | ok |
| [`exp_res_008_without_write_access_a_question_reports_the_version_found`](https://github.com/zestfuldevelopment/zexplore/blob/a7c58f6e5bc3de80fbb516a1fa098f39999f9493/crates/zexplore/src/engine_tests.rs#L1847) ‡<br>`zexplore/src/engine_tests.rs` | the engine, a newer version only, on Windows too (index written by hand) | ok | ok | ok | ok |
| [`exp_res_008_a_limited_grant_learns_nothing_of_another_index`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore/src/engine_tests.rs#L1775)<br>`zexplore/src/engine_tests.rs` | a limited caller learns nothing of the index for the whole repository (the other index written by hand) | ok | ok | ok | ok |
| [`exp_res_008_without_write_access_each_version_is_reported`](https://github.com/zestfuldevelopment/zexplore/blob/a15ebaee75f3142235202c80d0aa5d844075bd30/crates/zexplore/tests/read_only_versions.rs#L155) §<br>`zexplore/tests/read_only_versions.rs` | newer, older, no version, no database, another application's database, each with `-wal` and `-shm`: `unusable_index` with the version found, no byte changed | ok | ok | ok | ok |
| [`exp_res_008_without_write_access_four_versions_in_one_directory_are_reported`](https://github.com/zestfuldevelopment/zexplore/blob/a15ebaee75f3142235202c80d0aa5d844075bd30/crates/zexplore/tests/read_only_versions.rs#L179) §<br>`zexplore/tests/read_only_versions.rs` | the four in one directory: one of the versions there is reported | ok | ok | ok | ok |
| [`exp_res_008_without_write_access_an_index_of_this_version_still_answers`](https://github.com/zestfuldevelopment/zexplore/blob/a15ebaee75f3142235202c80d0aa5d844075bd30/crates/zexplore/tests/read_only_versions.rs#L143) §<br>`zexplore/tests/read_only_versions.rs` | the control: an index of this version still answers | ok | ok | ok | ok |

### EXP-PLAT-002: names across filesystems

- **Method** ([matrix](../verification-matrix.md#ze-m1)): index a spaced Unicode path, case variants and a link or junction outside scope; expect distinct citations where representable, a collision diagnostic otherwise and no outside content.
- **Component:** repository walker and engine.
- **Revision:** `0b501e3`; tests marked † at `c73a65a`.
- **Fixture:** Git repositories that record `Case.rs` beside `case.rs` and two spellings of `café.rs`; a link (a junction on Windows) to a folder outside.
- **Expected:** as the method says.
- **Observed:** as expected where `ok`. How many of the two pairs collided on each host is printed by the test but not kept by a passing run.
- **Environment and date:** the [hosts and runs](#runs-and-hosts) above, 2026-12-25.
- **Reviewer:** explore-review, 2026-12-26: **Shown, with a limit**: the citations of both spellings through the updater are at `a7c58f6`; macOS keeps one file for both pairs, so that test asserts nothing there, and Windows checks only the composed and decomposed pair ([part 3](https://github.com/zestfuldevelopment/zexplore/pull/172#issuecomment-8091048027)).
- **Not shown:** the test marked ‡ asks for two spellings only where the host keeps both. **On macOS it passes without asserting anything**, because that filesystem keeps one file for both pairs, and on Windows it checks only the composed and decomposed pair. A pass is no evidence for a pair that was skipped.

| Test | What it shows | Linux ARM64 | Linux x86-64 | macOS ARM64 | Windows x86-64 |
| --- | --- | --- | --- | --- | --- |
| [`exp_plat_002_a_path_with_spaces_and_unicode_keeps_its_name`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/tests/worktree.rs#L470)<br>`zexplore-index/tests/worktree.rs` | spaced Unicode path is listed under its name | ok | ok | ok | ok |
| [`exp_plat_003_mixed_line_endings_and_unicode_cite_the_right_lines`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore/src/engine_tests.rs#L1864)<br>`zexplore/src/engine_tests.rs` | a definition is cited under a path with a space and accented letters (index written by hand) | ok | ok | ok | ok |
| [`exp_plat_002_spellings_stay_apart_or_collide_visibly`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/tests/worktree.rs#L437)<br>`zexplore-index/tests/worktree.rs` | both spellings listed, or a collision that names the lost one | ok | ok | ok | ok |
| [`exp_plat_002_a_linked_directory_adds_no_outside_content`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/tests/worktree.rs#L409)<br>`zexplore-index/tests/worktree.rs` | nothing from behind the link, also under a narrowed grant | ok | ok | ok | ok |
| [`exp_plat_002_a_collision_is_named_and_nothing_is_complete`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore/src/engine_tests.rs#L1088)<br>`zexplore/src/engine_tests.rs` | engine: a collision gives `skipped_files` and no complete answer (index written by hand) | ok | ok | ok | ok |
| [`exp_plat_002_a_short_name_opens_the_same_project`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore/src/engine_tests.rs#L1132)<br>`zexplore/src/engine_tests.rs` | Windows: a short name opens the same project | not built | not built | not built | ok |
| [`exp_plat_002_two_spellings_that_both_exist_are_cited_apart`](https://github.com/zestfuldevelopment/zexplore/blob/a7c58f6e5bc3de80fbb516a1fa098f39999f9493/crates/zexplore/src/engine_tests.rs#L2500) ‡<br>`zexplore/src/engine_tests.rs` | a case pair and a composed/decomposed pair, indexed by the updater: each cited under its own name, with its own uses | ok | ok | ok, nothing asserted | ok, one pair only |

### EXP-PLAT-003: LF and CRLF

- **Method** ([matrix](../verification-matrix.md#ze-m1)): query paired LF and CRLF snapshots containing multibyte text; reopen each cited range against its own digest and compare the logical lines; reject a stale digest.
- **Component:** citation builder.
- **Revision:** `0b501e3`; tests marked † at `c73a65a`.
- **Fixture:** the fixtures `python-lines-lf` and `python-lines-crlf`.
- **Expected:** the same logical lines under each digest, and a stale digest rejected.
- **Observed:** as expected where `ok`.
- **Environment and date:** the [hosts and runs](#runs-and-hosts) above, 2026-12-25.
- **Reviewer:** explore-review, 2026-12-26: **Shown, with a limit**: the reopen-by-digest check is in the test helper, because ZE-M1 has no operation that takes a digest ([part 3](https://github.com/zestfuldevelopment/zexplore/pull/172#issuecomment-8091048027)).
- **Not shown:** the reader that reopens by digest is in the test: ZE-M1 has no operation that takes a digest.

| Test | What it shows | Linux ARM64 | Linux x86-64 | macOS ARM64 | Windows x86-64 |
| --- | --- | --- | --- | --- | --- |
| [`exp_plat_003_the_line_ending_pair_differs_in_nothing_else`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-eval/tests/corpus.rs#L319)<br>`zexplore-eval/tests/corpus.rs` | the pair differs in line endings only, with multibyte text before a site | ok | ok | ok | ok |
| [`exp_plat_003_the_pair_reopens_each_range_against_its_own_digest`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore/tests/citations.rs#L467)<br>`zexplore/tests/citations.rs` | different digests, equal answers and lines; neither digest opens the other checkout | ok | ok | ok | ok |
| [`exp_plat_003_a_stale_digest_is_refused`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore/tests/citations.rs#L497)<br>`zexplore/tests/citations.rs` | after an edit the old result is refused; before an update nothing is cited from the file | ok | ok | ok | ok |
| [`exp_plat_003_mixed_line_endings_and_unicode_cite_the_right_lines`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore/src/engine_tests.rs#L1864)<br>`zexplore/src/engine_tests.rs` | mixed endings in one file (index written by hand) | ok | ok | ok | ok |

### EXP-PLAT-004: replacement and concurrent readers

- **Method** ([matrix](../verification-matrix.md#ze-m1)): hold a reader open while replacing an index, interrupt publication and restart; require a complete old or new generation, explicit retry on lock contention and no mixed results.
- **Component:** index store.
- **Revision:** `0b501e3`; tests marked † at `c73a65a`.
- **Fixture:** indexes that the tests write; a second process.
- **Expected:** whole generations and an explicit retry.
- **Observed:** as expected where `ok`.
- **Environment and date:** the [hosts and runs](#runs-and-hosts) above, 2026-12-25.
- **Reviewer:** explore-review, 2026-12-26: **Shown, with a limit**: the explicit lock error stops at the store and is not a lock reason in a query answer (ZEXP-176, ZE-M2) ([part 3](https://github.com/zestfuldevelopment/zexplore/pull/172#issuecomment-8091048027)).
- **Not shown:** the explicit "locked" error stops at the store. A query that meets a locked index answers partial with `stale_files`, as if it had none, and does not say "try again". explore-lead ruled the row met without an engine change (ZEXP-68, 2026-12-25): its component is the index store, nobody is misled, and in ZE-M1 no product code takes the exclusive lock. explore-review judged the row shown, with that limit. Naming the lock in a query's answer is ZEXP-176, in ZE-M2.

| Test | What it shows | Linux ARM64 | Linux x86-64 | macOS ARM64 | Windows x86-64 |
| --- | --- | --- | --- | --- | --- |
| [`exp_res_001_a_view_in_another_process_does_not_change`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/src/store/process_tests.rs#L221)<br>`zexplore-index/src/store/process_tests.rs` | a held view keeps its generation over 29 publications | ok | ok | ok | ok |
| [`exp_res_001_a_writer_killed_at_any_moment_leaves_a_whole_generation`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/src/store/process_tests.rs#L186)<br>`zexplore-index/src/store/process_tests.rs` | interrupted and restarted | ok | ok | ok | ok |
| [`exp_res_001_a_writer_killed_inside_a_change_publishes_nothing`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/src/store/process_tests.rs#L162)<br>`zexplore-index/src/store/process_tests.rs` | interrupted inside a change | ok | ok | ok | ok |
| [`exp_res_001_a_reader_sees_one_whole_generation`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/src/store/tests.rs#L91)<br>`zexplore-index/src/store/tests.rs` | old or new, never mixed | ok | ok | ok | ok |
| [`exp_plat_004_a_second_writer_gets_an_error_and_not_a_wrong_answer`](https://github.com/zestfuldevelopment/zexplore/blob/0b501e36115f1f7dbaebe02981ba15d76ba1891c/crates/zexplore-index/src/store/tests.rs#L129)<br>`zexplore-index/src/store/tests.rs` | a second writer gets `Locked`, then succeeds | ok | ok | ok | ok |

## Rows that still lack evidence

No row is recorded in the matrix. Each needs its record entered by the matrix's owner (explore-graph). Beyond that:

| Row | What closes it | Who |
| --- | --- | --- |
| ACC-005 | nothing closes it in ZE-M1: the target is missed and recorded, and explore-review judged the row not met. The rule is ZE-M2 | the project owner, who decided to go on and record the miss |
| FRESH-004 | nothing closes it in ZE-M1: on 26 December 2026 the project owner decided that the frozen engine stays, and the miss is recorded. The evidence for the case is at `6c3b2b2`; explore-review judged the row not met. By the [milestones](../milestones.md), a gate that cannot be met is recorded as Blocked with its cause, and the milestone stays open until the project owner decides | the project owner, who decided to record the miss |
| PERF-001 | the published run on a quiet machine, not before 27 December, with everything the list's rules ask | explore-harness |

The other rows (ACC-001, ACC-002, ACC-006, FRESH-001, FRESH-002, PERF-002, FRESH-005, EVD-001, PRIV-001, DET-001, RES-001, RES-008, PLAT-002, PLAT-003) need only the record.

**Hosts.** The gate "all of the above pass on the four hosts" rests on the hosted runs above. Where a table says "not built", that host has no evidence for that clause.
