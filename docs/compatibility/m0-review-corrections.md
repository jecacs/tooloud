# M0 evidence · Corrections after the architecture review

20 December 2026 · [Checkpoint](../development.md#current-checkpoint) · [M0.4 evidence](m0.4-proposals.md) · [M0.5 evidence](m0.5-time-and-placement.md) · [Command system](../architecture/06-command-system.md)

An external architecture review of M0 at `ba31406` kept the design and the delivered history and asked for one bounded correction pass. It covered three areas: what a delegate can read after its grant is revoked, how the occurrence targets of one grant combine, and the input bounds of the new media constructors and of the whole playback list. This pass makes those corrections and nothing else. The command authority, the exact-time model, the performance-quarter meaning of tempo changes and clips, and every verified musical behavior are unchanged.

## Revision and environment

| Field | Value |
|---|---|
| Base | `ba31406`, M0 as delivered |
| Work | One developer, on a branch of the main checkout. CLion MCP was connected; writes used local tools, as in M0.3 to M0.5. |
| Platform and tools | CachyOS Linux 7.3.9, x86_64. Rust and Cargo 1.100.1, rustfmt 1.11.0, Clippy 0.1.100. No dependency added. |

## Reproduction

The review's runner, run from the application root against `ba31406`, failed eight assertions in each profile, as the review reported:

- Two concerned delegate reads. A revoked grant still returned its proposal and candidate, and the debug form of a live delegate printed the trusted caller's operation, proposal and review.
- Three concerned occurrence grants. Two targets of one grant that split the passes of a bar were refused, in all 14 two-way splits of four passes.
- Three concerned media input. `Track::new` and both inputs of `Media::new` panicked on a valid element repeated `usize::MAX` times.

Its observations also showed that a revoked and an unknown grant both read the snapshot and revision of a later manual edit, and that a valid project of 128 six-note chords played 65,536 times implies 50,331,648 playback entries.

## Corrections

**A. Delegate reads follow the live grant.** `Delegate::snapshot`, `Delegate::revision` and `Delegate::proposal` now return a `Result`. Each checks the grant first through the service's one live-grant rule and returns `UnknownGrant` or `GrantRevoked`. A proposal of another caller returns `UnknownProposal`, as for a missing one. A live delegate reads the current snapshot and revision, which it needs to propose, and its own proposals. The rustdoc of `Delegate` states this as trust inside the process, not a disclosure policy: B1 adds purpose-specific reads and connection authorization, and an adapter never forwards a whole snapshot to a remote caller by default. Revocation cannot retract a value returned earlier. `Delegate` no longer derives `Debug`. Its debug form shows its grant alone, in normal and pretty formatting. The order of a request's checks is unchanged: project, session, live grant, permitted action, receipt, expected revision, execution. A retry of the trusted caller's completed approval is still answered from its receipt after the grant is revoked.

**B. The occurrence targets of one grant combine.** A grant is indexed once, when it is issued: measures and occurrences as sets keyed by part, plus its tempo, form and tracks. A written cell is covered by a measure target of its part, or when its measure sounds before or after the change and every one of those occurrences is in the grant for that part. So one target listing passes 1 and 2 and two targets listing 1 and 2 authorize the same proposals, reviews and one approval. Order, overlaps and repeats within a grant do not matter. A repeated pass 2 does not stand in for pass 1. Other parts, other grants and other callers never combine. An occurrence grant still never covers a bar the form does not play. The tempo, form and track checks are unchanged. Proposal and approval share the one check, and a refusal still changes nothing.

The review's optional experiment built a set of part and occurrence pairs inside each check and kept the per-target search for measures. It is correct and removes the quadratic search. This pass indexes the whole grant once instead, so a check costs only the occurrences of the written measures, and the measure and track lookups are constant too. The index costs its build when the grant is issued, 7 to 8 ms for 65,536 listed passes and about 20 ms for 65,536 one-pass targets, and memory for as long as the grant is kept. The experiment's set lived only during a check. Revoked grants stay in the session like the rest of its records (C11).

**C1. Media input is bounded.** `Track::new` and `Media::new` now return a `Result`. They refuse input whose size hint already exceeds the limit without reading it, read other input at most one element past the limit, and never truncate. The limits and their typed errors:

| Collection | Limit | Error | Reason |
|---|---:|---|---|
| Clips of a track | `Track::MAX_CLIPS` = 65,536 | `StructureError::TooManyClips(track)` | 160 bytes per clip, plus the exact time of an elapsed anchor: a full track measured 10 MB with beat anchors and 11 to 16 MB with elapsed ones, and an anchor near the precision bound could take about 1 KB. Every edit copies and compares its track once, 11 ms at 30,000 clips. A take every 3 seconds for over two days. |
| Sources of a project | `Media::MAX_SOURCES` = 65,536 | `StructureError::TooManySources` | 32 bytes each, 2 MB in all. An import every minute for over six weeks. |
| Audio tracks | `Media::MAX_TRACKS` = 4,096 | `StructureError::TooManyTracks` | Beyond the track counts of common studio software. |

`AddClip` and `SplitClip` refuse to grow a full track with `Rejection::TooManyClips(track)`, as edits and as proposals, before they issue an identity, so every accepted project stays constructible. Validation checks the clip bound too. Approvals transplant a validated candidate's track, and Undo and Redo restore validated projects, so neither can exceed it. The 30,000-clip workload of the M0.5 evidence still runs.

**C2. The playback list has a budget.** `Project::playback` now returns `Result<Playback, PlaybackError>`. Before expanding anything, `Project::playback_entries` counts the potential entries with checked arithmetic: each note once per occurrence of its measure, none for a measure the form never plays, and each clip once, also when it would end up unplaced. Past `Playback::MAX_ENTRIES`, 2^21 or 2,097,152 entries, the result is `PlaybackError::TooManyEntries` with the count, or `None` when it does not fit a `u64`. The budget is three hours at 190 attacks per second. At 96 bytes per event it takes about 200 MB, and the review measured about 300 MB at the peak, while the list is sorted, and 4.4 to 4.8 s at one tempo. Among the costliest tempo map of the M0.5 evidence, about 0.1 ms per conversion, a full list would take minutes, by calculation. The project stays valid and editable. Within the budget the list is unchanged: T16 diagnostics, stable order, exact frames, both anchors and split seams. A windowed list belongs to the transport (A1).

## Public API changes

| Item | Before | After |
|---|---|---|
| `Delegate::snapshot`, `revision` | `&Project`, `Revision` | `Result<&Project, CommandError>`, `Result<Revision, CommandError>` |
| `Delegate::proposal` | `Option<&Proposal>` | `Result<&Proposal, CommandError>` |
| `Delegate` | derived `Debug` | `Debug` showing the grant only |
| `Track::new`, `Media::new` | infallible | `Result<_, StructureError>` |
| `Track::MAX_CLIPS`, `Media::MAX_SOURCES`, `Media::MAX_TRACKS` | none | new constants |
| `StructureError` | | `TooManySources`, `TooManyTracks`, `TooManyClips(TrackId)` |
| `Rejection` | | `TooManyClips(TrackId)` |
| `Project::playback` | `Playback` | `Result<Playback, PlaybackError>` |
| `Project::playback_entries`, `Playback::MAX_ENTRIES`, `PlaybackError` | none | new |

## Tests

| Requirement | Tests |
|---|---|
| A revoked or unknown grant reads no snapshot, revision or proposal, also after a newer manual edit; a live one reads them; proposals of the trusted caller and of another grant look absent | `proposals.rs`, `delegates::a_delegate_reads_only_while_its_grant_is_live`, `a_delegate_withdraws_only_proposals_of_its_own_grant`, `a_delegate_never_reads_a_proposal_of_another_grant` |
| The debug form, normal and pretty, shows the grant and no marker of another caller | `delegates::the_debug_form_of_a_delegate_shows_its_grant_only` |
| All 14 two-way splits of four passes, reversed order, overlaps, repeats, partial coverage, a repeated pass, the wrong part, empty targets and unplayed bars | `time_and_placement.rs`, `repeats::targets_of_one_grant_combine_their_occurrences_of_a_part` |
| Separate grants never combine; adding or removing a pass in the same batch needs it covered; a measure target covers every measure it lists | `repeats::separate_grants_never_combine`, `a_split_grant_adds_or_removes_passes_like_one_target`, `proposals.rs`, `delegates::a_measure_grant_covers_every_bar_it_lists` |
| One target and its split give the same occurrences, reads, writes, review and one approval | `repeats::one_target_and_its_split_authorize_the_same_proposal_and_one_approval` |
| Stated lengths refused unread, also exactly one past, a generous upper bound not taken as a length, unknown lengths read one past, exactly at and one past each limit | `media::a_track_holds_at_most_max_clips_and_reads_no_further`, `media_hold_at_most_max_sources_and_tracks_and_read_no_further` |
| A full track refuses `AddClip` and `SplitClip`, as edits and proposals, without changing state, revision or history | `media::a_full_track_refuses_another_clip_or_a_split` |
| The budget exactly, with notes alone and with 32 clips of which one cannot be placed, one past with a 33rd clip, a bar that never plays, the 50,331,648-entry project refused and still editable, an in-budget list complete; the comparison at the budget | `playback::a_playback_list_larger_than_its_budget_is_refused_before_expansion`, unit test in `playback.rs` |

473 tests pass in each profile: 59 unit tests, 399 acceptance tests, 10 documentation examples and 5 compile-fail examples. Twenty-one new mutants of the corrections are all killed: each unchecked delegate read, a proposal of another grant, a debug form with the service, a grant keeping only its first occurrence target or measure, occurrences covering an unplayed bar or combining across parts or measures, each collection bound, its stated and upper size hints and its reads, both full-track checks, the budget and its boundary, and a count that ignores passes or clips or counts tracks instead. The whole catalogue of the M0 packages, now 199 mutants, is killed on the corrected code; six of its grant mutants were rewritten where the grant moved to an index.

## External checks

The review's probes were copied to a scratch directory and adapted to the new signatures without weakening an assertion. A foreign proposal that read as `None` now reads as `UnknownProposal`, and the oversized inputs return errors instead of panicking. The original review artifacts were left intact. On the corrected commit every probe passes in both profiles, including the eight that failed and the merge, media and arithmetic probes.

Proposal times of the review's one-note project, with a grant listing every pass against one naming the measure, on one machine under load, one sample each:

| Passes | Whole measure | Every pass, before | Every pass, after |
|---:|---:|---:|---:|
| 8,192 | 2.7 ms | 25.8 ms | 4.4 ms |
| 16,384 | 5.6 ms | 95.1 ms | 14.2 ms |
| 32,768 | 16.7 ms | 380.5 ms | 24.1 ms |
| 65,536 | 45.5 ms | 1,573.6 ms | 48.6 ms |

A grant that lists passes now costs about what one naming the measure does, plus the index it builds once when it is issued. The independent reviewer measured the same shape with medians of three to five runs: 1,524 ms before and 46 to 48 ms after for 65,536 passes, against 33 to 35 ms by measure. These timings are evidence, not pass criteria.

## Commands and outcomes

| Command | Result |
|---|---|
| `./scripts/doctor.sh` | Exit 0. The required Rust tools are present; optional findings do not block the Rust baseline. |
| `./scripts/check.sh` | Pass: formatting, Clippy with warnings denied and 473 tests: 59 unit tests, 399 acceptance tests (62 for M0.1, 72 for M0.2, 117 for M0.3, 51 for M0.4 and 97 for M0.5 with the exit and these corrections), 10 documentation examples and 5 compile-fail examples. |
| `cargo test --workspace --locked --offline --release` | 473 pass. |
| `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked --offline --document-private-items` | Pass. |
| `git diff --check ba31406` | Clean. |
| Relative links and anchors in the six changed documents | 313 links, none broken. |
| The review's probes, adapted, on the corrected commit | Every probe passes in both profiles: the 10 M0.3 cases, the 3 C16 and budget cases, the 17 timing vectors at three rates, the independent and authorization cases, 529 merge pairs with 313 merges, 16 no-ops and 200 stale proposals that stay stale through Undo and Redo, 100,800 clip entries and 30,132 mixed entries against an independent oracle, 1,800 seams after edits, and 14,193 exact-arithmetic comparisons with no mismatch. |
| Mutation catalogue of the M0 packages | 199 mutants, all killed, each by a named test, from a passing unmutated suite. A run stopped by low memory was resumed on a fresh copy. |

## Independent review

**Review: accept with fixes.** An independent Opus reviewer checked the corrections against the assignment and the architecture review, without modifying any checkout, and verified that the review's artifacts were intact. It found A, B, C1 and C2 met with no regression in M0 behaviour. Every path that can grow a track respects the bound, including batches, approval onto a newer snapshot, Undo and Redo. `playback_entries` equalled placed plus unplaced entries in five fixtures at three rates. The 50,331,648-entry project was refused in 41 µs under a 256 MiB memory limit, and a list at exactly the budget was complete. Its 20 mutants of the corrections left five that only its own tests caught: a proposal read across grants, a measure target indexed by its first measure, a count of one entry per track, a stated length of exactly one past the limit, and an upper size bound taken as a length. Tests now cover all five. It also corrected three figures: clip size, peak memory and time at the budget, and the cost and lifetime of the grant index. It raised wording nits and the three limitations below. All are resolved.

**Recheck: pass.** The reviewer confirmed every resolution at the rechecked commit, whose code differed from the reviewed one only in rustdoc, and found no regression. Its 12 adversarial tests pass, and 16 of its 20 mutants are killed by the project suite. The other four are equivalent: an unreachable validation check, an impossible overflow, an unknown staff that M0 cannot produce, and a coverage re-check at approval that a grant, being immutable, never changes. The over-budget refusal took 89 µs under the memory limit; the full list at the budget took 4.43 s and 296 MB at peak. Its optional remark that an elapsed anchor's exact time adds to a clip's size is now in the figure above.

## Limitations

- **In-process delegates only.** The checked reads protect the local API. Authorization of a connection and the shaping of returned data belong to B1. Grant identities start again in each session, so a grant of one session may name a grant of the next: B1 must bind each handle to its session and connection.
- **No overall media budget.** The bounds are per collection, so 4,096 tracks of 65,536 clips remain constructible, and every edit validates every clip. Persistence (P1) and imports need an overall budget.
- **Session retention.** Grants and their indexes, like receipts and proposals, live for the whole session (C11).
- **Whole lists within a budget.** Larger performances need a windowed list from the transport (A1). Score builders other than the new media constructors keep their earlier, unbounded collection until their planned work.
- **Unchanged decisions.** Tempo changes and beat-anchored clips keep their performance-quarter positions. Written tempo marks that follow the bars through repeats are left to S1.
