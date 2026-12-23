# S1 evidence · Corrections after the architecture review

21 December 2026 · [Checkpoint](../development.md#current-checkpoint) · [S1 evidence](s1-multi-instrument-score.md) · [Specification](../plan/editor.md#s1) · [Score fixtures](../../tests/fixtures/score/README.md) · [M0 review corrections](m0-review-corrections.md)

An external architecture review of S1 at `909004d` accepted the architecture in principle and asked for one bounded correction pass before publication. The review covered:

- memory bounds of `CopyMeasures`;
- the dependencies of large empty copies;
- ties copied across repeats and endings;
- the net effect of instrument changes in a batch;
- edits of existing grace notes;
- the order of tie continuations.

This pass makes those corrections and centralizes the one shared tie rule. It leaves out the code reorganization the review suggests as separate work. The instrument families, musical semantics, identity allocation, transactions, proposals, grants and history of S1 and M0 are unchanged.

## Revision and environment

| Field | Value |
|---|---|
| Base | `909004d`, S1 as reviewed, local and unpublished, on `7c25e35` |
| Work | The initial corrections and first independent review used Claude Opus 5.5 in Claude Code. The owner assigned completion after the interrupted recheck to `gpt-6.1-sol`. A Sol developer completed the remaining correction and evidence under the lead, and a separate Sol reviewer rechecked the result. CLion MCP was connected to this checkout. Local tools supplied reproducible builds and tests. |
| Platform and tools | CachyOS Linux 7.3.9, x86_64. Rust and Cargo 1.100.1, rustfmt 1.11.0, Clippy 0.1.100. No dependency added. |
| State | GitHub `main` received S1 (`909004d`), the initial corrections (`c0e152d`), the completed code and tests (`8fccad3`) and their verification record (`cbe6b89`) on 21 December 2026. |

## Reproduction

The review's runner, run from the application root against `909004d`, ended with exit status 1, as the review reported:

- 14 assertions failed in each profile:
  - six of the net effect of instrument changes;
  - three of copied ties;
  - four of grace-note edits;
  - one of tie order.
- Four release processes aborted under the runner's 256 MiB address-space cap:
  - 128 rests copied to 16,384 bars;
  - the same with grace events;
  - an empty copy of 128 voices over 16,384 bars;
  - a dense source of 8,192 events copied 512 times.
- An empty copy of 32 voices listed 131,076 reads.

The two edge observations printed the following:

- One grace chord with two frets of one string had no conflict.
- A pitch-preserving retune after an insertion returned a choice that named the inserted note's provisional identity. A corrected request could not use it.

The remaining probes passed: timing vectors, grant combinations, approval pairs and the pitch and form oracles.

## Corrections

**A. A copy counts before it allocates.**

- `CopyMeasures` now finds each voice's events per bar by binary search on the order the voices already keep. It does this for ordinary and grace events alike.
- For each voice it counts the events the copy keeps outside the target bars. It then adds each selected bar's events in order, repeated bars included.
- It refuses with `TooManyEvents` or `TooManyGraceEvents` as soon as the count passes `Voice::MAX_EVENTS` (65,536) or `Voice::MAX_GRACE_EVENTS` (16,384). Exactly at the limit the copy succeeds.
- Every voice is counted, and every selected event checked against its target bar, before any event is cloned. A refusal in the last of 48 voices now peaks at 8 MiB, where the reviewed commit peaked at 426 MiB, as measured by the independent review. Only an accepted copy clones, at most a voice's limit of events in each voice.
- The refusal is atomic, like every refusal: the snapshot, revision, receipts and both history stacks stay as they were, for edits and proposals.
- Overlapping source and target ranges still read the source before anything changes.

The work of a copy is bounded too. A copy visits every scoped voice once per selected bar, also when the voice is empty. Past `Command::MAX_COPY_CELLS`, 4,194,304 voice bars, it is refused before that visit with the new `Rejection::CopyTooLarge { cells, limit }`. That is 128 voices across 32,768 bars. At the budget an empty copy is proposed in 1.3 s with a peak of 37 MB, one sample in release on a busy machine. One bar more is refused in 8 ms.

**A, dependencies. A large footprint reads the whole document.**

- A batch records the voice bars it touches. A proposal reads each of them and the other voices of the same part in those bars.
- Past `Proposal::MAX_CELL_READS`, 65,536 cells, the draft stops recording cells and reads `Dependency::Document` instead. The cells it recorded before then are not listed as reads.
- The proposal's expansion to sibling voices checks the same budget before it builds the list. It counts the distinct cells it would read, each part and bar once, and expands each part and bar once. A copy across 128 voices and 128 bars still reads its 16,384 cells one by one. 512 notes in one voice of a 128-voice part read 65,536 cells, and a 513th note reads the document.
- A `Dependency` takes 80 bytes, so the reads stay within about 5 MB, and the recorded cells within a few more, by calculation.
- The empty 128 × 16,384 copy now lists one read and no write. Filling any of its empty source or target bars later makes it stale, through the whole document. A small copy keeps its exact cell reads and goes stale only on its own cells. (Note of 23 December 2026: since the [corrections of AI1](ai1-bounded-work.md#architecture-review-and-corrections) a copy is also stale on the grid, on the instrument of every part in its scope and, for all parts, on the parts of the score.)

What a batch writes is never estimated. The cells whose music changed come from comparing the draft with its base. That comparison does not rely on the recorded cells. Changed cells that no command recorded are appended to the region in score order and then grid order. A large copy therefore lists exactly the cells it fills or clears. Written ties are found by comparing the ties themselves, and the grant checks work from the same list as before. The suite tests 128 voices over 1,024 bars with two bars copied into one voice and one cleared in another.

The list of writes is now built with one set instead of a search of the list per fact. The same holds for the cells of deleted voices. Both searches made a large deletion quadratic. Deleting a one-voice part of 2,048, 4,096 and 8,192 filled bars took 6, 17 and 54 ms before and 6, 15 and 25 ms after. 65,536 bars take 0.28 s, and 16 voices of 16,384 bars 0.73 s. Each figure is one release sample. This search predates the review, which did not name it.

**B. Copied ties follow the destination form.**

The rule that decides whether two notes can be tied now lives in one place, `TieShape::of` in `score.rs`. It is used by:

- adding a tie;
- validating a whole score;
- copying ties;
- resolving ties on the form.

The rule allows two shapes:

- Within one bar, the first note ends where the second starts.
- Across a bar line, the first note reaches the end of its bar, the second starts its bar, and the form plays the second bar right after the first.

"Right after" comes from the timeline's adjacent form pairs, which validation also uses.

A copy keeps, for each copied note, its onset, its end and the selection indices it was copied to. For each tie whose two notes were both copied, each copy of the first note considers two kinds of candidate:

- the second note's copy in the same target bar;
- its copies in the target bars that the destination form plays right after that bar.

A candidate becomes a tie when the shared rule holds with the target bars' lengths. The candidates are taken in selection order, so a tie copied into two endings is always stored in the same order. A tie costs its copies times one bar's successors, not a scan of the selection. Copied ties join fresh notes, so they are appended without a search of the existing ties. A copy that reconnects 65,024 ties took 0.20 s, where the reviewed commit took 1.63 s, by the independent review's probe. This reconnects:

- forward, backward and intra-bar ties;
- ties back across a repeat and into both endings;
- each chord tone's own tie;
- ties of a source bar selected twice, only where the form continues.

Ties are still dropped in three cases:

- a tie that a longer target bar no longer reaches;
- a tie leaving the selection;
- a tie into an overwritten note.

The review's branching example now plays four attacks at 72,000, 264,000, 456,000 and 648,000 frames at 48 kHz, with four ties.

**The copied tie collection has its own capacity check.** The completion review found that a form with many successors could generate more than `Score::MAX_TIES` ties before the final count. The copy now counts ties that survive overwriting the destination first. Each unique valid copied tie is checked against the remaining capacity before either the ordered list or its membership set grows. Duplicate candidates consume no slot. Exactly 65,536 ties can replace the original ties. One surviving tie outside those destinations makes the same copy refuse atomically with `InvalidTie(TooManyTies)`. This bounds the tie collection separately from the copy-planning budget.

The reviewer's large branching fixture now refuses in about 30 ms under the 256 MiB address-space cap. The single-note and all-voice collection limits remain unchanged. Candidate target bars already come from the form's successors, so distinct-bar candidates do not search that successor list again. A same-bar candidate still checks whether the form has the required self-repeat.

**B, order. Tie continuations are listed in performance order.** `Project::tie_continuations` lists the continuations of each occurrence by the onset of the first note within its bar, then by score order, which also orders the tones of a chord. Ties inside a bar and ties across the bar line merge in that order. The per-occurrence meaning, the single-note queries, the preflight count and the suppression in playback are unchanged.

**C. Instrument changes count by their net effect.**

A batch may change a part's instrument with a percussion remap or a retune. When it does, the batch compares each note of that part twice:

- its stored content in the base and in the result;
- its facts on the base instrument and on the final one, such as the MIDI number or a string's pitch.

A note whose content is unchanged but whose facts changed counts as changed. Notes whose content or written duration changed were already found by comparing the music. The same comparison covers ordinary notes, grace notes and retunes. It visits only the notes of the parts whose instrument changed, once.

Which notes a command touched along the way no longer decides anything. A snare moved to the kick, then left without a mapping, then moved back is now refused under `Require`, as an edit and as a proposal. Under `Report` its finding is reported. The refusal locates it at bar 1, beat 2 with commands 0 and 2. Contributors (C16) are still recorded by command, separately. A kick mapped and unmapped again in the batch is no longer the batch's finding, although the project still carries it. The same holds for a string tuned up and back down.

A mapping-only change leaves the stored note as it was. The proposal's event and note changes compare stored music, so they are empty for it. A reviewer sees four things:

- the write of `Dependency::Instrument(part)`;
- the changed facts in the proposal's diagnostics;
- the note described in the base and in the candidate, for example MIDI 38 before and none after;
- the instrument assignment of the two projects.

A future review screen must show the instrument change itself, not only the music diff.

**D. Grace notes can be edited.** `ChangeFret`, `ChangeWrittenPitch`, `ChangeAccidental` and `ChangePercussionSound` now find a note in an ordinary event or in a grace event. They apply the same family rules and checks. A grace note keeps:

- its note and grace event identities;
- its written value, kind and sequence;
- its place and its zero metrical extent.

The edit marks its cell, so proposals diff the grace event, read and write its cell, go stale when the bar changes and approve as one transaction. A note created in the same batch is still named only through its command, so its raw identity is refused (C6). Performed grace timing stays in A1 (D2).

**Edge cases.**

- **One grace chord.** Its tones sound together, so two tones on one string conflict as in an ordinary chord. Separate grace events and ordinary notes still never conflict with grace notes. These conflicts count against the same project budget of string conflicts.
- **Retune after insertion.** A pitch-preserving retune that needs a string choice for a note created in the same batch now refuses with `Rejection::RetuneNeedsSeparateBatch { created_by }`. The field lists the indices of the commands that created those notes. The note has only a provisional identity that no request can name, so the batch has to be split. After the insertion is committed, the retune's `RetuneChoices` name committed notes and a corrected request succeeds. No retired provisional identity becomes usable.

**Evidence.**

- The shared S1 fixture keeps its one-quarter pickup, so bar 5 starts at quarter 17 and bar 6 at quarter 21. The end-to-end test asserts bar 6 at frame 504,000 on the linear map, a steady 120 at 48 kHz. Compiled onto the form, the written change to 96 at quarter 17 puts bar 6 at frame 528,000.
- The straight eight-bar M0 vectors are unchanged.
- The [fixture inventory](../../tests/fixtures/score/README.md) now separates the acceptance arrangement from the benchmark, which builds no media. It names `Timeline` as the owner of written-tempo compilation.

## Experiments evaluated

- **Copy bounds.** The review's `copy-bounds.diff` checks the remaining space before pushing each copied event and refuses in time. It still filters every event of a voice once per selected bar and keeps a redundant final check. It does not address the work and dependencies of an empty copy. This pass counts before cloning instead and removes the final check. Binary search replaces the per-bar scan. It was not applied.
- **Tie-free validation.** The review's optional `validation.diff` skips the per-note tie lookup when a score has no ties, and the review measured it faster. It is independent of these corrections and was not applied. A [later checkpoint](validation-tie-index.md) measured the idea and applied it to every note without a tie.

## Public API changes

| Item | Change |
|---|---|
| `Command::MAX_COPY_CELLS` | new constant, 4,194,304 |
| `Rejection::CopyTooLarge { cells, limit }` | new refusal of a copy past the budget |
| `Rejection::RetuneNeedsSeparateBatch { created_by }` | new refusal of a retune ambiguous for notes of this batch |
| `Proposal::MAX_CELL_READS` | new constant, 65,536, after which a batch reads `Dependency::Document` |
| `ChangeFret`, `ChangeWrittenPitch`, `ChangeAccidental`, `ChangePercussionSound` | also accept a grace note |
| `Project::tie_continuations` | documented and returned in performance order within each occurrence |
| `Diagnostic::StringConflict` | also between tones of one grace chord |

## Tests

The regressions are in [`s1_review_corrections.rs`](../../crates/project-core/tests/s1_review_corrections.rs) and use only the product's own fixtures.

| Requirement | Tests |
|---|---|
| 65,536 ordinary and 16,384 grace events exactly, one bar past each and exactly one event past each, a retained source bar, an overlapping copy, as edits and proposals with state, revision and history unchanged; a later voice past its limit after an earlier one fits | `copy_capacity::ordinary_events_fill_a_voice_exactly_and_one_more_bar_is_refused`, `grace_events_fill_a_voice_exactly_and_one_more_bar_is_refused`, `a_later_voice_past_its_limit_refuses_the_whole_copy` |
| A repeated selection of 16,384 bars and a dense source of 8,192 events copied 512 times refused before they are built; the copy budget exactly and one past | `copy_capacity::a_huge_repeated_selection_is_refused_before_it_is_built`, `a_copy_footprint_past_its_budget_is_refused` |
| An empty copy of 128 voices over 16,384 bars reads the document, writes nothing and goes stale when a source is filled; a small copy and a copy across 128 voices and 128 bars keep their cell reads; sibling reads exactly at the budget and one bar past it; a batch passing the cell budget after a copy reads the document and no cell; a large copy writes exactly its changed cells, a cleared one included, in score and grid order, and approves | `copy_dependencies::*` |
| Forward, backward, intra-bar, repeat-back and branching ties, chord tones, a repeated source, a longer target bar, ties leaving the selection or into overwritten notes, the four attack frames; a tie copied into both endings stored in the same order in 16 fresh services | `copy_ties::*` |
| A proposed copy equals the edit, a lost reply is answered from its receipt, Undo and Redo, the same attacks as manual entry, a delegate with two of three target bars refused | `copy_ties::a_proposed_copy_matches_the_edit_and_manual_entry_through_history`, `a_delegate_copies_only_with_every_target_bar_granted` |
| Continuations by occurrence, onset and score order, also with shuffled ties; ties within and across a bar merged by onset | `tie_order::*` |
| The moved-around snare refused under `Require` as edit and proposal, with location and contributors, and reported under `Report` like a direct remap; a restored kick left out under both policies, in receipts and proposal diagnostics; a retune round trip; what a mapping-only proposal shows | `net_effect::*` |
| Grace pitch, accidental, fret and sound edits with identities, frame, projections, diff, reads and writes, Undo, Redo and approval; staleness; wrong family; a provisional identity; a grace chord conflict under `Require` | `grace_edits::*` |
| One grace chord against separate grace events; grace chord conflicts at and past the project budget; the retune split and its two-batch resolution | `edges::*` |
| An oversized copy footprint compacts before recording cells; individual recording stops at its exact capacity; duplicate copied ties consume no capacity and the first excess does not grow either collection | `draft::budget_tests::*`. Since the [split of the draft](editing-core-split.md) the copied ties are `draft::copy::tests::*` |
| Fallback regions follow grid order across eight fresh services; two clip changes write their track once; cross-bar ties reject a nonzero destination onset; copied ties exactly fill the score capacity after overwrites and count surviving ties outside the destination | `copy_dependencies::fallback_cells_follow_grid_order_in_every_fresh_service`, `final_review_boundaries::*` |
| Bar 6 at 504,000 frames on the linear map and 528,000 with the written marks compiled | `s1_commands_and_history.rs`, `s1_end_to_end_arrangement` |

The completed suite contains **564 tests** in each profile, comprising 62 unit tests, 487 acceptance tests (399 from M0 and 88 from S1, including 40 correction regressions), 10 documentation examples and 5 compile-fail examples. The three completion unit tests check resource guards directly with small fixtures. The completion acceptance tests cover fallback order, deduplicated track writes, the cross-bar onset rule and exact copied-tie capacity with replacement and survivors.

The inherited mutation report listed 37 focused changes. It contained 32 changes detected by tests, four survivors and one compilation failure. Completion added the missing tests and independently reran all 37 from a passing 549-test unit/integration baseline. All were detected by tests, including a type-correct form of the earlier noncompiling write-deduplication change and the copied-tie condition adapted to its revised guard. Two additional mutations allowed one copied tie past the remaining capacity or ignored ties that survive outside the destination. Both were detected. The completed focused run therefore detected **39 of 39 mutations**, with the unmodified baseline passing before and after the run. This result is separate from historical mutation catalogues for M0 and S1.

## External checks

The external architecture-review files remain unchanged. The original runner checks 29 test functions in each profile, including the 17 timing vectors at three rates, 6,688 grant combinations, 5,184 proposal/intervening-edit pairs, the tie and pitch oracles, and the original failures. Run against the actual code/test commit `8fccad3`, it passed 28 of those functions in each profile and all formerly aborting memory cases. Its one failed function was an observation written to expect the old `RetuneChoices` response for an inserted note. The specified correction returns `RetuneNeedsSeparateBatch` instead.

Completion adapted only that observation file in a separate scratch copy. It asserts the new refusal with creator index 0, verifies that two frets of one string conflict inside one grace chord while separate grace events do not, and checks that splitting the retune yields E4 on string 2 at fret 5. This runner completed against `8fccad3` with exit 0, passing all 29 test functions in both profiles and all nine release resource subprocesses under 256 MiB. The product keeps equivalent self-contained regressions. Independent completion probes also exercised 12,000 batches and 1,800 retunes, 768 copied-score cases with 31,140 mapped ties, exact write/grant/history behavior after dependency compaction, and the large copied-tie refusal under 256 MiB.

The completed code was checked in a clean source export with an empty Cargo home and offline Cargo. Doctor found the required Rust tools. Formatting, all-target Clippy with warnings denied, the 564 debug and 564 release tests, and private rustdoc with warnings denied passed. The final diff passed the whitespace check, and 357 relative links and anchors in the 11 S1 documents resolved. Device, plugin, transport, storage and remote MCP behavior remain outside S1.

## Boundaries of support

- A copy past 4,194,304 voice bars is refused, even when it would change nothing. Copy fewer parts or bars at a time.
- The copy budget bounds the work of planning, not the size of the result. Within each voice's limits a copy may still grow a score large: every scoped voice may reach 65,536 events of up to 128 notes each. No limit applies across the whole score. Whether the project needs one is an owner decision.
- Past 65,536 touched cells a proposal depends on the whole document, so any later change makes it stale. Its writes, region, review and grant checks stay exact.
- A pitch-preserving retune that needs a string choice for a note created in the same batch needs two batches.
- Copied ties reconnect only between notes that are both in the selection. A tie into or out of the selection is not extended.
- Grace notes have no performed timing in S1. Playback realization belongs to A1.
- The draft module still combines mutation, indexing, relationship resolution, diffing and rebasing. Separating them is left to a dedicated refactoring, as the review recommends. The [split of the draft](editing-core-split.md) followed on 22 December 2026.

## Independent review

**Initial Opus review of the first correction commit — accept with fixes.** An independent reviewer read the assignment, the architecture review and the diff, and probed the public API in a separate export. It confirmed the following:

- the event counts and their limits, and the sorted order that the binary search relies on;
- the copy budget;
- the reconnection of copied ties, including that no spurious or ambiguous tie can result;
- the merge of tie continuations;
- the net effect for ordinary and grace notes and retunes;
- the separate contributors;
- writes and grant checks after the cell budget;
- the retune split;
- grace edits and grace chord conflicts;
- the bar-6 frames.

It reported two blocking and four non-blocking findings and one observation:

1. **Blocking.** A tie copied into two endings was stored in an order that came from hash-map iteration, so the same edit gave different snapshots. Its candidates are now taken in selection order.
2. **Blocking.** Each voice was counted and cloned in one loop. A refusal in a later voice cost the copies of all earlier voices, 426 MiB for 48 voices, and aborted under the 256 MiB cap. All voices are now counted and checked first.
3. Copied ties were appended after a redundant search of all ties, quadratic in the ties. The search is gone.
4. Two doc comments described the region in first-touch order only. They and the `RegionSpan` contract now describe cells changed after the budget.
5. After the draft passed the cell budget, its recorded cells were still listed as reads beside the document. They are no longer.
6. The documentation was not yet committed. It is now part of the commit.
7. **Observation.** The total size of a copy is an owner decision, recorded under the boundaries of support.

Each fix has a regression above. The order and the read regressions fail on the first commit. The reviewer's probes pass on the corrected code. A copy whose candidate ties have two endings gave one order in 63 runs. The refusal in the last voice finished under the cap.

The original Opus recheck was interrupted by a provider limit and supplied no completed verdict for `c0e152d`. The Sol completion independently checked the remaining evidence and implementation.

**Completion review by Sol.** A separate reviewer checked the completed code and independently exercised 768 copy cases with 31,140 mapped ties, large dependency compaction with exact writes and permissions, and history. Its large copied-tie stress case returned the typed refusal while preserving the original project and revision under 256 MiB. A separate musical probe checked 12,000 batches and 1,800 retunes, plus the grace-chord and provisional-retune edges. The precise final verification and mutation results are recorded above.
