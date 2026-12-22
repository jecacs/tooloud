# Core evidence · Validation keeps tie facts only for tied notes

22 December 2026 · [Checkpoint](../development.md#current-checkpoint) · [Command system](../architecture/06-command-system.md) · [M0.3 costs](m0.3-command-history.md#costs-of-edits-and-history) · [Split of the edit draft](editing-core-split.md)

Every edit validates the whole candidate. For each ordinary note, validation stored the voice, bar, onset, end and pitch in a map, so that it could check the ties afterwards. Most scores have few ties and many have none. For them the map was built and thrown away. This checkpoint keeps those facts only for the notes that a tie names.

## Revision and environment

| Field | Value |
|---|---|
| Base | `7065e68`, the [split of the edit draft](editing-core-split.md) on `0cb6862` |
| Work | Claude Opus 5.6 in Claude Code as developer. A separate Opus agent reviewed the result. |
| Platform and tools | CachyOS Linux 7.3.9, x86_64, AMD Ryzen 9 5950X with the `powersave` governor, glibc 2.44. Rust and Cargo 1.100.1 with the release profile of the workspace. No dependency added. |
| Not run | macOS on Apple Silicon. Its timings will differ. The saved work is the same. |

## The change

`Validator` in [`validation.rs`](../../crates/project-core/src/validation.rs) lists the notes that ties name before it walks the score. The walk fills in what it finds for those notes. The tie rules then read the same facts as before.

- A score without ties makes no entry and never computes a hash for this map.
- A score with ties makes one entry for each tied note.
- A note that no ordinary event holds stays empty and is refused as `UnknownTieNote`, also when it is a grace note.
- The order of the checks is unchanged: a problem in the music is reported before a bad tie.

Every structural, identity, rhythm, instrument, grace, string-conflict and playability check runs as before.

**Alternatives.**

- Skipping the map only when there are no ties at all is the smallest change. One tie in a large score would bring back the whole cost. Listing the tied notes takes five more lines, and its step is smaller: the first tie costs one look-up for each note, about 0.8 of the 1.5 ms saved.
- Looking tied notes up in the score afterwards would need a second walk, or an index that validation does not have.
- A cache across edits would have to be kept correct by every command. The assignment excludes it, and the measurements do not ask for it.

## Measurements

Three release builds of one timing program differ only in the core they link: `0cb6862`, the split, and this change. Every round runs each build once, in rotating order, pinned to one core. A process takes 15 samples of each operation, and its median counts as one observation. A cell shows the median of 21 observations. The change is the median of the 21 ratios within a round. The batches took 31 rounds of their own. The projects are those of the `command_history` and `s1_arrangement` examples, plus the first one with a single tie and with every note tied to the next.

The allocator decides how much the saved memory is worth. glibc either keeps a large freed block for the next validation or returns it to the system, and by default it adapts while a program runs. Both behaviors were therefore measured alone: *kept* with `MALLOC_MMAP_THRESHOLD_=1073741824 MALLOC_TRIM_THRESHOLD_=4294967296`, *returned* with `MALLOC_MMAP_THRESHOLD_=131072`. A series under the adaptive default is not shown. It depends on what the process allocated before: two programs gave −31 % and −57 % for the same score without ties, and identical code differed by up to 20 %.

The left number of each pair is the time of `0cb6862`. The split takes the same time within the noise named below.

| Project | Operation | Kept (µs) | Change | Returned (µs) | Change |
|---|---|---:|---:|---:|---:|
| 16,384 notes, 1 voice, no tie | Validate | 5,172 → 3,666 | −29.1 % | 9,575 → 5,041 | −47.0 % |
| | Edit one note | 8,694 → 7,310 | −16.2 % | 15,889 → 11,068 | −30.2 % |
| | 64 commands in one batch | 9,129 → 7,313 | −17.7 % | 16,196 → 11,331 | −30.6 % |
| 16,384 notes, 16 voices, no tie | Validate | 5,125 → 3,505 | −31.3 % | 8,636 → 4,280 | −50.5 % |
| | Edit one note | 6,748 → 5,639 | −18.1 % | 12,559 → 7,908 | −36.8 % |
| | 64 commands in one batch | 7,128 → 5,933 | −18.9 % | 12,772 → 8,062 | −35.6 % |
| 256 bars, 4,865 notes, 256 ties | Validate | 1,356 → 1,129 | −16.5 % | 2,264 → 1,419 | −37.5 % |
| | Edit one note | 1,846 → 1,623 | −12.5 % | 3,374 → 2,417 | −28.4 % |
| | Retune the guitar | 2,130 → 1,897 | −11.5 % | 3,371 → 2,426 | −28.0 % |
| | Copy 4 bars | 3,015 → 2,757 | −8.3 % | 5,130 → 4,133 | −19.0 % |
| 16,384 notes, 1 voice, one tie | Validate | 5,573 → 4,472 | −19.5 % | 10,042 → 6,097 | −39.0 % |
| | Edit one note | 8,270 → 7,477 | −8.5 % | 16,043 → 12,284 | −23.3 % |
| 16,384 notes, 1 voice, every note tied | Validate | 10,251 → 11,265 | **+10.1 %** | 15,820 → 15,805 | −1.1 % |

The split, whose compiled code is the same as the baseline, differs from it by at most 1.1 % in the *kept* column and 3.7 % in the *returned* column. That is the noise of these figures. In the rows of the batches it differs by at most 1.8 %. Single rounds scatter more, because the machine was in everyday use. The batch and copy columns that the examples print are single samples: the batch ranged from 7 to 29 ms before the change and from 7 to 35 ms after it, so the paired series counts here.

Five alternating runs of `command_history` agree. For 16,384 notes in 1 and 16 voices the median validation went from 7.1 and 6.8 ms to 4.4 and 4.3 ms, and the median edit from 12.8 and 10.4 ms to 10.1 and 7.6 ms.

How much is saved depends on the share of tied notes. Validation of 16,384 notes in one voice, 15 rounds:

| Tied notes | None | One pair | 1 % | 5 % | 10 % | 25 % | 50 % | 75 % | All |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Kept | −27.9 % | −18.1 % | −18.2 % | −14.8 % | −13.3 % | −7.8 % | −0.8 % | +1.8 % | +12.1 % |
| Returned | −46.5 % | −38.5 % | −38.0 % | −37.9 % | −34.4 % | −26.2 % | −15.7 % | −11.1 % | +3.7 % |

Allocated memory is exact and the same in every run.

| Project | Operation | Allocated (MB) | Peak (MB) |
|---|---|---:|---:|
| 16,384 notes, 1 voice, no tie | Validate | 14.10 → 5.64 | 8.77 → 3.48 |
| | Edit one note | 22.96 → 14.51 | 10.87 → 8.86 |
| 16,384 notes, 16 voices, no tie | Validate | 13.84 → 5.39 | 7.47 → 1.41 |
| | Edit one note | 18.41 → 9.96 | 7.61 → 4.56 |
| 256 bars, 4,865 notes, 256 ties | Validate | 3.54 → 1.63 | 1.91 → 0.61 |
| | Edit one note | 5.03 → 3.11 | 2.08 → 1.46 |
| 16,384 notes, 1 voice, every note tied | Validate | 18.18 → 13.95 | 8.77 → 8.33 |

**The change is kept.** It takes about 30 % off the validation of a score without ties and about 17 % in the tied control, and more where memory goes back to the system. An edit gains less, because it also indexes the score, copies the edited voice and compares the result.

**One case is slower.** The gain fades as more notes are tied and is gone at about half of them. With every note tied in one chain the loss grows with the score: about 1 ms at 16,384 notes and, as the reviewer measured with memory kept, 10 ms or 18 to 20 % at 65,536, the most ties a score may hold. A few notes with very many ties, as after a copy into many endings, lose about as much and need more memory, because the list reserves a place for every tie: with 65,536 ties on 1,024 notes the reviewer counted a peak of 35.3 instead of 18.7 MB. Only the two tests of that limit come near these cases, and a second strategy for them would cost more code than they are worth.

**A refused score pays for its ties first.** The tied notes are listed before the walk, so a score that is refused early no longer stops before that work. The reviewer built the worst case, 65,536 ties that name missing notes: 3 µs and 4.3 MB before, 14 to 26 ms and 50.7 MB now. The limit on ties bounds it. Commands refuse such ties before validation, so only a direct `Project::new` can meet the worst case. A command that validation refuses pays for the valid ties of its score: the reviewer's refused retune took 3.3 instead of 2.1 ms with 16,384 tied notes.

## Tests

[`tests/tie_validation.rs`](../../crates/project-core/tests/tie_validation.rs) holds seven tests. They pass on the code before the change and after it. The last three close gaps that are older than the change and that the review found.

| Test | What it fixes |
|---|---|
| `a_first_tie_is_checked_until_it_is_removed_and_again_when_history_brings_it_back` | From no tie to one and back by removal, Undo and Redo. The pitch rule holds exactly while the tie exists |
| `both_ends_of_a_lone_tie_must_be_ordinary_notes_of_the_score` | An unknown note or a grace note at either end |
| `a_tie_finds_its_notes_in_any_part_among_notes_that_no_tie_names` | Ties in several parts, across voices and past a gap |
| `a_problem_in_the_music_is_reported_before_a_bad_tie` | The order of refusals |
| `a_tie_crosses_a_bar_line_only_from_a_note_that_reaches_it` | A note that ends before the bar line cannot be tied into the next bar |
| `a_tie_joins_notes_of_one_octave` | E4 and E5 are different pitches for a tie |
| `a_missing_note_tied_to_itself_is_a_self_tie` | A tie from a note to itself is refused as that, also when the note is missing |

Twelve breaks were planted one at a time. Eleven each fail at least one of the seven tests: only the start, only the end or only the first of the ties is listed, none is listed, a lone tie is not checked, no tie is checked, ties are checked before the parts, the end of a tie is looked up first, a note that ends early is tied over the bar line, the octave is ignored, and a missing note tied to itself counts as unknown. The twelfth, a found note keeps the place of the first one, has no effect: a second note with the same identity is refused before.

**Differential run.** The harness described with the [split](editing-core-split.md#proof-that-nothing-changed) compared this core with `0cb6862` over 15,463 sessions and 833,389 random requests. No reply, snapshot, proposal, projection or diagnostic differed. Every refusal of a tie occurred at least 1,500 times, except for the limit on their number, which a fixed session reaches.

**695 tests pass in each profile**: 62 unit tests, 618 acceptance tests, 10 documentation examples and 5 compile-fail examples.

## Independent review

An independent Opus reviewer compared `0cb6862` with this change on a frozen copy. **Verdict: accept with fixes. The code stays as it is, and the fixes are text on this page.**

- Validation answers the same for every score the reviewer could build, valid or not: 7.2 million random scores, 113 fixed cases and 13,460 sessions of the harness with 726,943 requests.
- The reviewer's own builds on another core repeat the *kept* and *returned* columns within 4 percentage points, and every number of the memory table.
- The reviewer tried two other forms. Collecting the list in one call is 25 % slower than the old code when every note is tied. A sorted list is faster only while identities rise with the score. The map stays.

| Finding | Resolution |
|---|---|
| The column for the allocator's default was not a stable result | Removed, with the reason |
| "No more code and no such step" was false for the alternative | Corrected under [The change](#the-change) |
| The slow case is larger at 65,536 notes, and one test reaches it | Stated under [Measurements](#measurements) |
| The numbers left of the arrows are those of `0cb6862` | Said above the table |
| A refused score pays for its ties first | Stated under [Measurements](#measurements) |
| Three wrong answers about ties would have passed all tests. The gaps are older than the change | Three tests, each noticed by its break |
| The script plants a ninth break without effect, the range of the batch, "thousands of times" | Corrected |

**Recheck.** The same reviewer checked the corrected pages and tests: accept, no code has to change. Seven more sentences were inexact and are corrected here and on the page of the split. Among them is one unfavorable result that the first review had missed: a few notes with very many ties need more memory than before.

## Boundaries of support

- Validation still walks the whole score for every edit. The time grows with the number of notes, as [measured in M0.3](m0.3-command-history.md#costs-of-edits-and-history).
- The numbers come from one machine. They support the direction and the size of the change, not a limit for a product.
