# Core evidence · The edit draft in cohesive modules

22 December 2026 · [Checkpoint](../development.md#current-checkpoint) · [Command system](../architecture/06-command-system.md) · [Module dependencies](../architecture/02-module-dependencies.md) · [S1 review corrections](s1-review-corrections.md)

S1 left one file, `draft.rs`, with 3,958 lines. It held the draft that a batch evolves, the 40 commands, the comparison with the base and the rebase of a reviewed change. The [S1 review](s1-review-corrections.md#boundaries-of-support) asked for a separate refactoring. This checkpoint makes it: the same code in private modules, one per command family, with tests that describe today's behavior first. It changes no behavior and no public item. The roadmap packages are unaffected.

## Revision and environment

| Field | Value |
|---|---|
| Base | `0cb6862`, `main` with M0 and S1 as delivered, 564 tests in each profile |
| Work | Claude Opus 5.6 in Claude Code as developer. Separate Opus agents wrote the characterization tests, built the differential harness and reviewed the result. CLion MCP was connected to this checkout. Local tools supplied reproducible builds and tests. |
| Platform and tools | CachyOS Linux 7.3.9, x86_64. Rust and Cargo 1.100.1, rustfmt 1.11.0, Clippy 0.1.100. No dependency added. |
| Not run | macOS on Apple Silicon. The change is portable Rust without platform code. |

## Responsibilities

The split follows who calls whom. **A helper that one command family uses lives with that family. A helper that several use, or that guards shared state, stays in `draft.rs`. No family calls another.**

| Module | Lines | Responsibility |
|---|---:|---|
| [`draft.rs`](../../crates/project-core/src/draft.rs) | 597 | The one evolving `Draft`, its index of the batch, the identities it issues, the one dispatch from a command to its handler, and the lookups and bookkeeping that several families share |
| [`draft/notes.rs`](../../crates/project-core/src/draft/notes.rs) | 725 | Notes, rests, grace notes and ties |
| [`draft/markings.rs`](../../crates/project-core/src/draft/markings.rs) | 375 | Clefs, written keys, dynamics, written tempos and repeat markers |
| [`draft/structure.rs`](../../crates/project-core/src/draft/structure.rs) | 538 | Parts, staves, voices and measures |
| [`draft/copy.rs`](../../crates/project-core/src/draft/copy.rs) | 449 | Copies of measures, with their counts before allocation and their ties |
| [`draft/instruments.rs`](../../crates/project-core/src/draft/instruments.rs) | 367 | Retuning and percussion remaps |
| [`draft/placement.rs`](../../crates/project-core/src/draft/placement.rs) | 197 | The tempo map, the form and audio clips |
| [`draft/changes.rs`](../../crates/project-core/src/draft/changes.rs) | 817 | The one `finish`: what a batch read, wrote and touched compared with its base, and the rebuild of a reviewed change on a newer project |

The table shows the draft as the split left it, with the line counts of `d76fcae`. AI1 added a ninth module to it, [`draft/names.rs`](../../crates/project-core/src/draft/names.rs), which reads off what a command names before it runs. `draft.rs`, `draft/notes.rs`, `draft/copy.rs` and `draft/changes.rs` have grown since. The other four still have the line counts of the table.

There is still one draft per batch, one dispatch and one finalization. The handlers are `pub(super)`, so nothing outside the draft reaches them. Only the dispatch and their own family call them. `service.rs` keeps the serialized publication path and was not divided: its parts share one state and one order of checks.

**Alternatives.**

- A trait per command, or a handler object, would add a second dispatch and dynamic calls for a closed set of 40 commands. The compiler already checks that the one `match` is complete.
- A module per command would scatter helpers that a family shares.
- Splitting `service.rs` by action would need the publication state in several files, with nothing gained in isolation.

## Proof that nothing changed

- **Text.** A script compared all 96 functions of the old file with the new modules. No body, signature, attribute or doc comment differs. Only visibility keywords, imports and section headings changed.
- **Behavior before the change.** 117 [characterization tests](../../crates/project-core/tests/editing_core/main.rs) came first, and seven followed the review. All 124 pass on the unchanged source of `0cb6862` and on the split. The [tests](#tests) section says what they found.
- **Compiled code.** The compiler's intermediate code (MIR) of the whole library was compared by the reviewer and again on the final tree. All 3,880 pieces of the debug profile and all 4,150 of the release profile are identical, apart from module paths, line numbers and the numbers of constant allocations. 2,209 of the pieces are functions and closures, the rest constants.
- **Differential run.** A harness outside the repository links the old and the new core into one program and sends both the same requests: edits, proposals, reviews, approvals, retries, Undo and Redo, from the trusted caller and from delegates. After every request it compares the reply, the snapshot with its private fields, the stacks, the proposals, the projections and what the snapshots share in memory. **14,513 sessions with 783,716 requests showed no difference.** Each of the 40 commands was accepted at least 3,080 times, and every reason to reject a batch occurred. The harness finds all 54 breaks planted by name.
- **Memory.** One validation on five projects and one edit on four of them allocate exactly as often and as much as before, counted by an instrumented allocator. The edit is not measured where every note is tied. For 16,384 notes in one voice an edit makes 103 allocations and 22,959,620 bytes in both.

## Corrected wording

The new tests and the review showed that three statements about today's behavior were wrong. The behavior is unchanged. The text now matches it.

- `CommandError::Invalid` was documented as reporting only the limit of string conflicts. It also reports a tie whose ends no longer match or meet, and a written key that does not fit a new transposition, when no later command of the batch puts them right. The [command system](../architecture/06-command-system.md) page said the same.
- `CommandResult::MeasuresCopied` lists its events and notes voice by voice, not all ordinary notes before all grace notes.
- `RegionSpan` promised the order in which a batch first touched its cells. The measures of a deleted part or staff are not recorded when the command runs and follow the recorded ones.

## Tests

An independent agent wrote the characterization tests from the documented rules, without the plan of the split. Expected values are written by hand. Only the tests of limits and one bass line of four notes build their music in loops.

| | Baseline `0cb6862` | With the new tests |
|---|---:|---:|
| Tests in each profile | 564 | 688 |
| Lines of the draft that no test executes, of about 2,960 | 266 | 24 |

The 24 lines are closing braces and guards for states that an earlier check excludes.

Deliberate breaks show what the tests notice:

| Breaks | Result |
|---|---|
| 154 chosen by hand by the author of the tests | The new tests notice 149, the older ones 42. The other five change nothing that a caller can see. |
| 160 chosen by the reviewer | The first version of the tests and the older ones noticed 136. Fifteen of the others showed real gaps, closed as described [below](#independent-review). Seven change nothing that a caller can see. One changes only which error a request with a second fault reports. One could only change the order of a list. |
| 61 at the closed gaps: every limit one too early and one too late, every extra read dropped or moved | 60 noticed. Letting in one bar too many only changes which error a request with a second fault reports, because the timeline repeats that check later. The harness finds that. |

The 688 tests are 62 unit tests, 611 acceptance tests, 10 documentation examples and 5 compile-fail examples. They pass in both profiles, as do formatting, Clippy with warnings denied, private rustdoc with warnings denied and the two examples.

## Independent review

An independent Opus reviewer compared both trees, ran the checks and planted 160 breaks. **Verdict: accept, no blocker.** The findings and their resolution:

| Finding | Resolution |
|---|---|
| The new text on `CommandError::Invalid` missed the written key that a new transposition cannot show | Named in the text. `instruments::a_written_key_has_to_fit_the_new_transposition_by_the_end_of_the_batch` pins it |
| The M0.3 page still said that no other error ends there | Dated there, with a pointer to the current rule |
| Five moved checks had no test: a bar added at the end of the form, and the last tie, event, grace note and dynamic | `structure::a_new_bar_is_written_and_played_where_it_was_asked_for` and one test for each limit. The number of bars and the three limits of a rebased approval had no test either and have one now |
| The narrower facts that a structural command reads beside the whole document were not pinned | `structural_proposals::a_structural_proposal_holds_only_until_the_next_edit` lists them in order |
| Two tests compared ties in an order without meaning | They compare sets |
| A helper with one user was in the shared module | Moved to `notes.rs` |
| Two sentences of the S1 page described the old module | They point here |

**Recheck.** The same reviewer checked the corrected tree `7065e68`: accept, all seven findings resolved. All 15 breaks that had shown real gaps are now noticed, and 26 of 28 new breaks at the changed places. The other two only change which error a request with a second fault reports. The reviewer repeated the comparison of the compiled code and 6,375 random sessions with 344,451 requests without a difference. Nine sentences of this page were inexact and are corrected: who can call a handler, what the compiled pieces are, where the edit was measured, how the tests build their music, how many tests came before the review, which module reads the score index, the one bar too many, a break that was said to change nothing, and the rule for shared helpers. The recheck also found that region spans of a deleted part or staff come after the recorded ones, as at `0cb6862`. The documentation of `RegionSpan` now says so, and the two other comments on that order point to it.

## Boundaries of support

- `draft.rs` still holds the score index and the lookups that several families share. Only `notes.rs` reads the index. A further division would need a real second consumer.
- `DeleteStaff` can remove the last staff of a part, although `AddPart` refuses a part without staves. This is the behavior of S1. Whether an empty part is useful is a product decision.
- A rebased approval can list ties in another order than the same commands run on the newer project. The order carries no meaning, but `Project` equality compares it.
- The harness and the scripts for deliberate breaks are not part of the repository.
