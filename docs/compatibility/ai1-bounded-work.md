# AI1 evidence · Bounded work, isolated versions and selective approval

22 December 2026, [corrected after the architecture review](#architecture-review-and-corrections), published on 23 December 2026 · [Checkpoint](../development.md#current-checkpoint) · [Specification](../plan/ai-studio.md#ai1) · [How it works](../architecture/06-command-system.md#bounded-work-on-isolated-versions) · [Studio decision](../adr/0004-ai-studio.md) · [M0.4 proposals](m0.4-proposals.md)

A musician asks: “Try two endings. I want to keep just the guitar change from A. While you work, I will edit the piano myself.” AI1 makes this possible through the Rust API. A scripted caller works on its own versions of the passage, within rights, limits and a deadline. The musician keeps editing, chooses single changes, hears or reads the exact result and approves it once. It stays one Undo step.

AI1 is one roadmap package. The [split of the edit draft](editing-core-split.md) and the [tie index](validation-tie-index.md) are two engineering checkpoints delivered before it in the same session.

## Revision and environment

| Field | Value |
|---|---|
| Base | `0cb6862` with the two checkpoints named above, 695 tests in each profile |
| Work | Claude Opus 5.6 in Claude Code as developer. The session ran on Claude Fable 5.2 from the fixes after the independent review on. Separate Opus agents wrote the acceptance tests and reviewed the result. CLion MCP was connected to this checkout. Local tools supplied reproducible builds and tests. |
| Platform and tools | CachyOS Linux 7.3.9, x86_64. Rust and Cargo 1.100.1, rustfmt 1.11.0, Clippy 0.1.100. No dependency added. |
| Not run | macOS on Apple Silicon. The code is portable Rust without platform calls. |

## What is real and what is a mock

| Real | Mock or stand-in |
|---|---|
| Work versions, changes, their prerequisites and their repetition on the current project | The caller is a script. No model and no adapter is connected. |
| Rights, limits, deadline, record of requests, run states | The clock is injected and moves when a test moves it. |
| Admission, stop and late results of render jobs | The worker renders nothing. It reports that it finished or failed. |
| Freshness of a sound review, bound to the exact proposal and sound | The sound is a list of devices with one control each. Nothing publishes a mock sound that a run made. |
| Proposal, review, approval, receipts, Undo and Redo of M0 | |

Nothing is stored. A session ends with its process.

## The musician's request, step by step

`cargo run --release --locked --offline --example two_endings` prints this trace. Every run prints the same. The fixture is the [shared eight-bar passage](../development.md#shared-musical-example): the open first guitar string in bar 1, C4 and E4 on the piano in bar 2, an empty bass.

| Step | Project | Guitar `g1` | Piano | Bass bar 3 | Undo / Redo |
|---|---|---|---|---|---|
| Open. Start a run for the guitar in bar 1 and the bass in bar 3 | r0 | fret 0, MIDI 64 | 60, 64 | empty | 0 / 0 |
| The caller stages A: fret 2 and C2 on the bass | r0 | fret 0 | 60, 64 | empty | 0 / 0 |
| The caller stages B: fret 3, and offers it as a proposal | r0 | fret 0 | 60, 64 | empty | 0 / 0 |
| The musician changes C4 to D4 | r1 | fret 0 | 62, 64 | empty | 1 / 0 |
| Selects the guitar change of A. The proposal shows fret 2 with D4 and no bass | r1 | fret 0 | 62, 64 | empty | 1 / 0 |
| Approves. The reply is lost, and the same request is sent again | r2 | fret 2, MIDI 66 | 62, 64 | empty | 2 / 0 |
| Approves the same proposal once more: `ProposalConsumed` | r2 | fret 2 | 62, 64 | empty | 2 / 0 |
| Approves B: `StaleProposal` | r2 | fret 2 | 62, 64 | empty | 2 / 0 |
| Undoes exactly that transaction | r3 | fret 0 | 62, 64 | empty | 1 / 1 |
| The first request arrives once more: the first receipt again | r3 | fret 0 | 62, 64 | empty | 1 / 1 |
| Redo, with the same identities | r4 | fret 2, MIDI 66 | 62, 64 | empty | 2 / 0 |

The example goes on to choose a mock control without its device, to cancel the run while a job renders, and to approve work at its deadline. All three are refused, and the project stays at r4. Each ending is printed with the identity of its work version and its work revision: A and B are two versions, each at work revision 1.

## Who owns which rule

The [project core](../architecture/02-module-dependencies.md) decides everything that needs the music. The new crate `librecompose-ai-studio` decides everything that needs a run. It uses the core's public API alone, and the core does not know it.

| Module | Responsibility |
|---|---|
| [`work.rs`](../../crates/project-core/src/work.rs) | Work versions, their changes and what a change builds on |
| [`service/work.rs`](../../crates/project-core/src/service/work.rs) | Opens, stages, splits, selects and discards on the one service, and the handle a delegate gets |
| [`scope.rs`](../../crates/project-core/src/scope.rs) | What a grant covers, moved out of `proposal.rs`, now with separate read targets |
| [`view.rs`](../../crates/project-core/src/view.rs) | What a delegate sees of a snapshot |
| [`draft/names.rs`](../../crates/project-core/src/draft/names.rs) | What a command names, asked before it runs |
| [`studio.rs`](../../crates/ai-studio/src/studio.rs) | The one service that the desktop and its adapters share: runs, endings, jobs, auditions |
| [`run.rs`](../../crates/ai-studio/src/run.rs) | Rights, limits, generation, state and the record of requests of one run |
| [`caller.rs`](../../crates/ai-studio/src/caller.rs) | The handle of an adapter: it reads and requests, and cannot approve |
| [`job.rs`](../../crates/ai-studio/src/job.rs), [`mock.rs`](../../crates/ai-studio/src/mock.rs) | Render jobs, and the mock of the sound |

There is still one project, one `CommandService`, one publication path, one history and one record of identities. A work version is a snapshot with its changes, not a second service.

**Alternatives.**

- **A second `CommandService` per version** would give Undo and staging for free. It would also be a second editable project with its own history and identities, which the foundation forbids.
- **A diff of two snapshots** as the unit to choose. A diff does not say which of its parts need each other. Recorded commands with checked prerequisites do.
- **Runs and limits inside the core.** The clock, jobs and sound have nothing to do with the music, and the safe core must not depend on a scheduler. The studio needs the core. The core does not need the studio.
- **One crate for everything.** The compiler now proves that the application layer uses only what the core publishes.

## Rights and lifecycle

| Right | Allows | Does not allow |
|---|---|---|
| Read | See the listed bars, markings, instruments or tracks of the base and of the run's own versions. A note in a listed bar comes as notation, tablature and playback show it: with its sounding pitch, its stop and the capo, also when the instrument of its part is not listed | Anything of the musician's later work, of another run or of an unlisted part |
| Edit | Stage commands that write only the listed targets. Together with the right to read them, the markings of one staff also tell the exact length of any bar and whether a voice number exists, because a refused marking names both | Reading them. Copying from a bar also needs the right to read it. A copy that names a part which has no voice before the stage needs the right to read the instrument of that part, unless the version added the part, or it is refused like a copy of a part that does not exist. A copy that reaches no voice at all is refused whatever the grant reads. A clip that is linked to a pass needs the right to read the form and the grid, because the link shows where the pass starts. Deleting a measure, a part or a staff needs the right to change all the music and markings it can hold, and a measure also its place in the form, so that the answer does not tell whether there are any. What the version added itself needs no right for this. A drum sound loses its MIDI number only under a grant that reads every bar of its kit, because a refusal would list its hits |
| Tune | Change the mock sound of the listed parts on its own versions | Changing the sound of the project |
| Propose | Offer changes as a proposal | Reviewing or approving it |
| Render | Start private jobs of its own versions, as many at a time as its limits allow. A run whose limits allow none has no right to render | Hearing or measuring the result |

**The service limits the detail in refusals.** See the [observable limits](#boundaries-of-support). A command on music outside the grant fails like one on nothing, and so does a copy of nothing, of no part or past the last measure. A reason that could name unreadable music is withheld: a note that cannot be played, a voice that is full, a tie, a written key. A caller whose work is out of date is told which facts have changed when it may read all of them, and never what they hold now. Otherwise this reason is withheld too, like the reason why a change no longer fits the current project. The rule lists every kind of refusal, so a new one is withheld or told by a decision and not by default. The debug forms of the two handles show the grant or the caller and nothing of the service behind them.

**A grant covers what it named when it was issued.** A pass that the granted snapshot plays still counts after a version has changed the form, and a measure that it never plays stays outside every target of passes. So no change of its own opens more music to a holder. A staff that a version adds to a part belongs to that part: music in it is covered by the measures of the part, at the stage, at the selection and at the approval.

**Every request of a caller** names project, session, run and generation. They are checked in this order: project, session, run and caller, run state, generation, right, then the record of requests, the state of the version, the limits, a free job. The first check that fails answers. A run of another caller looks like a missing one. A request past a limit is told so also while the only job is taken, because it can never pass. For the same reason a render in a run that may hold no job is denied at the right, and never called busy. A proposal lists at most 1,024 changes, as many as a version holds.

**Limits** add up over the whole run. Reading and asking for the status are free.

| Request | Iterations | Commands | Frames |
|---|---:|---:|---:|
| Open or stage a batch of *n* commands | 1 | *n* | 0 |
| Change the sound by *n* commands | 1 | *n* | 0 |
| Offer a proposal | 0 | 1 | 0 |
| Render *f* frames | 0 | 1 | *f* |

A request is charged completely before it runs, or refused completely. Failed, stopped and cancelled work stays charged, so a caller gains nothing by failing. An identical retry returns the first reply, also a failure, and costs nothing. A request that was refused before it was charged is not recorded and can be made again. A busy job is not queued.

**A run ends** when the musician cancels it or its deadline comes. The deadline itself is too late: a request at 29.999 s passes, one at 30.000 s does not. The studio reads its clock once at the start of every call that can change something, also when the musician sets a new sound, revokes the grants of expired runs and stops their jobs in the same call. The whole call is judged at that moment. An approval, whichever way it was prepared, then fails in the core with `GrantRevoked`. An approval that was completed earlier keeps its receipt, and a trusted retry still returns it. The versions stay to look at. The status of an ended run shows no time and no job left, since nothing of it can start, and the iterations, commands and frames that it did not use.

**Narrowing** a run takes rights away, raises its generation, revokes the reviews of its proposals and stops its jobs. Work within the narrower rights can be reviewed again. Selection and approval both check the rights required by the chosen commands. A later, wider request gives nothing back.

**A job** gets immutable copies of the music and the sound. Its result is accepted once, while the job runs and the run is active. A late result names a job that is over and cannot touch the job that runs now.

## Selection and approval

1. A stage is accepted as a whole or not at all, by the same rules as an edit.
2. The service cuts it into the shortest runs of commands that leave valid music. These are the changes to choose from. Each has a stable identity, its commands, what it did, its musical difference and its prerequisites.
3. A selection must hold every prerequisite. A chord tone without its new event, a tie without one of its new notes or a control without its device is refused with the missing changes named. A change of several commands requires every earlier change in the measures it touches. A copy fills the voices that it finds, so it requires the change that deleted a part or a staff before it.
4. The facts that the chosen changes read must be the ones of the base. A filled gap, a retuned guitar or a changed form stops the selection, also after Undo. So does a part, a staff or a voice that came or went where a copy reaches: a copy read the staves and voices of every part in its scope, and a copy of all parts which parts there are. Other work of the musician stays.
5. The changes run again on the current project with the same identities. Each has to give the results it gave in the version, and together they may write only facts that they wrote there. Otherwise the selection is refused as not repeatable, with the first change that strays. These two checks stand under the rules above, for a dependency that no rule records. The finished result is validated as a whole. The proposal shows exactly what an approval would publish, and its review covers nothing else.
6. An approval checks the grant, the review, the facts and the audition again in the one serialized `submit`. It publishes one transaction with one Undo step. It cannot happen twice.

A grant of one pass of a repeated bar cannot change the note both passes share. A grant that lists both passes can.

**A review by ear** needs a finished render of exactly this proposal with the current sound. Changed music or a changed sound makes it stale. A review of the score alone does not depend on the sound.

## Public API

New in `librecompose-project-core`:

| Item | Purpose |
|---|---|
| `CommandService::grant_work`, `narrow_grant`, `work_delegate`, `work`, `select`, `discard_work` | Work versions for the trusted side |
| `CommandService::audition` | The project that an approval of a proposal would publish now |
| `WorkDelegate` | `view`, `open`, `stage`, `select` and `discard` under one grant |
| `WorkScope`, `View`, `VoiceView`, `StaffView`, `PartView`, `GridView` | What a grant lets its holder read and change, and what it then sees |
| `WorkVersion`, `WorkVersionId`, `WorkRevision`, `Change`, `ChangeId`, `Selection`, `Effect` | A version, its changes and what they do |
| `WorkError` | Every reason for a refusal |
| `Proposal::selection` | The version and changes a proposal was selected from |

New crate `librecompose-ai-studio`: `Studio`, `Caller`, `Task`, `Permissions`, `Limits`, `RunKey`, `RunAction`, `Reply`, `Refusal`, `RunStatus`, `RenderTicket`, `Delivery` and the `Mock…` types.

Through a `WorkDelegate`, `WorkError::Withheld` stands in for `WorkError::NotRepeatable` and for a `WorkError::BaseChanged` with a fact that the grant does not show. The trusted caller gets both in full. Work staging gives a score-wide tie-capacity reason only when the grant covers the whole candidate's grid, structure and music. Selection checks the current project and withholds this reason under delegation.

For a trusted-local command kind, work staging returns `WorkError::UnsupportedCommand` with the command index before checking named targets. A supported command with an unavailable target still returns `WorkError::OutOfScope`. The studio charges an admitted request before project staging, including an unsupported request, and returns the recorded reply for an identical retry without a further charge.

Nothing existing was removed or changed its meaning. `Target` and the grant check moved to `scope.rs` and are exported as before.

The [corrections](#architecture-review-and-corrections) changed four things in this API. `Studio::new` takes the project and the session identity and opens the project service itself, where it took a service. `WorkError::NotRepeatable` is also the answer to a selection that would write a fact which none of its changes wrote in the version. A proposal or a change that holds a copy lists more facts in its reads: the instrument of every part in the scope of the copy, `ScoreStructure` for a copy of all parts, and `Grid` also for a copy that fills no voice. `AddPart` writes `PartStructure` of the new part after `ScoreStructure`.

## Tests

The table describes the published baseline through `d1503f0`. The [follow-up](#follow-up-on-narrowing-and-shutdown) adds eight acceptance tests.

| | Before AI1 | With AI1 | After the [corrections](#architecture-review-and-corrections) |
|---|---:|---:|---:|
| Tests in each profile | 695 | 871 | 916 |

The 916 are 72 unit tests, 822 acceptance tests, 13 documentation examples and 9 compile-fail examples. 200 of the acceptance tests belong to AI1.

| File | Tests | What they fix |
|---|---:|---|
| [`work_versions.rs`](../../crates/project-core/tests/work_versions.rs) | 116 | The walkthrough at the core. Stages, prerequisites, selections and their freshness, identities, the rights each command needs, narrowing, what a view or a refusal tells, and the parts and voices that a copy reaches |
| [`runs.rs`](../../crates/ai-studio/tests/runs.rs) | 53 | The walkthrough at the studio. Each right and each limit on its own, retries, endings, jobs and the mock sound |
| [`acceptance.rs`](../../crates/ai-studio/tests/acceptance.rs) | 31 | The acceptance cases, written by an independent agent from the specification and the public API. See [Independent review](#independent-review) |

The common work tests cover rights and replay for 40 command kinds. Separate tests cover the rights and replay of `MovePart`. Eleven further command kinds require trusted local editing and have explicit work-stage refusal tests.

One test rolls dice. `sums::a_selection_adds_exactly_its_changes_to_the_current_project` stages random batches, edits the project beside them, selects random changes and compares every fact of the result with the current project plus what the chosen changes did. A quarter of its batches move both ends of a tie with other commands between them, and another quarter a note beside a tie. Since the corrections its batches also delete parts and staves and copy the bars of named parts, and every fourth version first loses a part or a staff and copies bars at its end. The suite runs 160 seeds: 37 of the versions copy after such a deletion, and 90 selections hold such a copy. A longer run of 12,000 seeds on the corrected code staged 95,711 changes and made 54,683 selections, 51,663 of them of only a part of the work and 6,035 with a copy after a deletion, without a difference. Before the corrections a run of 11,840 seeds had staged 86,678 changes and made 54,126 selections without one, because it never deleted a part.

**Deliberate breaks.** 268 small breaks were planted in the new code, one at a time: in selections and prerequisites, grants, what a command names, what a refusal tells, views, rights, limits, endings, jobs and the mock sound. The three AI1 test files catch 267, and none of them only through the dice test. The one that is left changes which command a refusal blames while a stage is split into its changes. No batch reaches that refusal, because the whole batch was applied once before. Two arms of the rule for refusals are not reached by any test either: they withhold kinds of refusal that no stage and no selection ends in. For the corrections the catalogue ran again on the corrected code, with eight of its breaks rewritten for lines that had moved: the tests catch 267 of 268, and the one that is left is the same. 39 more breaks were planted in the corrected rules: in what a copy reads and when the document stands for it, in the place of the parts, in both checks of a selection and the change they name, in the rule for a part without a voice, in the fact of an added part and in the small corrections. All 39 are caught, those in the two checks by the tests inside the crate alone.

**Earlier behavior.** The harness described with the [split](editing-core-split.md#proof-that-nothing-changed) sent 15,848 sessions with 855,077 random requests to the core of `0cb6862` and to this one. They use only what both have. No reply, snapshot, proposal or diagnostic differed as far as the public API shows them. During the fixes after the review the harness caught one old answer that a fix had changed: the approval of a proposal whose staff was deleted meanwhile answered `StaleProposal` where it had answered `OutOfScope`. `grants::an_approval_still_asks_the_grant_first_about_a_staff_that_is_gone` pins the old answer. The corrections change earlier answers on purpose, in two rules. A copy lists more facts among its reads and `AddPart` one more among its writes, so proposals that hold them differ from `0cb6862` by intention. Against a build of `0cb6862` with only these two rules patched in, the harness found no difference in 13,490 random sessions with 728,144 requests and in its 21 fixed scenarios. Before that it had caught a difference that was not intended: in the first version of the correction a batch that passed the budget of cells after a smaller copy listed the instrument beside the document.

## Measurements

Release build, one pinned core, medians of 5 rounds with 7 samples each, in milliseconds, taken on the final code while other programs used the machine. The projects are those of the examples `command_history` and `s1_arrangement`. The grant covers the guitar, or the first of the voices.

| | 8 bars, 153 notes | 256 bars, 4,865 notes, 256 ties | 16,384 notes, 1 voice | 16,384 notes, 16 voices |
|---|---:|---:|---:|---:|
| One edit of the main project, to compare | 0.06 | 1.7 | 7.2 | 5.4 |
| Open a version under a new grant | 0.001 | 0.02 | 0.29 | 0.02 |
| View of one bar | 0.007 | 0.22 | 1.5 | 0.57 |
| View of the whole part | 0.012 | 0.40 | 3.8 | 0.71 |
| Stage of 1 command | 0.13 | 3.7 | 17 | 12 |
| Stage of 12 commands | 0.85 | 22 | 102 | 82 |
| Select 1 of 12 changes | 0.06 | 1.7 | 8.1 | 5.3 |
| Stage of 1,024 commands | 72 | 1,850 | 9,860 | 6,770 |

- **A stage costs two to three edits for its first command and about one for each further command**, because every change is validated as a whole candidate. The time grows linearly with the number of changes. The last row was measured again for the corrections, with three samples each: 1,024 single-note commands take 9.4 to 10.8 s on 16,384 notes in one voice and 6.5 to 7.7 s in sixteen voices, while other programs used the machine. The architecture review measured 7.8 s and 5.7 s on a quiet one. The same commands as one manual batch take 11 ms and 8 ms.
- **A version keeps what every change did.** After those 1,024 commands it holds 6 to 8 MiB more. Large copies cost far more. On 16,384 notes in two voices, a stage of 48 commands that each copy 1,024 bars onto the other 1,024 takes 2.9 s, where the same commands as one manual batch take 0.9 s, and the version then keeps 688 MiB, about 14 MiB for each copy. No limit of a run bounds this: see the [boundaries](#boundaries-of-support).
- **Commands that belong together cost about the same.** When the first command breaks a tie that only the last one repairs, all of them are one change. One draft goes on from command to command, so each is applied once: 1,024 light commands in one change take 0.09 s on 8 bars and 1.9 s on 256 bars. Heavy commands in one change cost more, because what the change did so far is copied for each of them: 1,022 copies of a bar of 64 notes between two tied notes take 3.8 s. Before the review they took 42 s.
- **Changing the same music again costs the same.** A version keeps only the last change of each stretch and place, since that change requires the earlier ones. 512 copies onto one bar of 64 notes take 0.2 s after 512 earlier ones. Before this rule they took 23.6 s.
- **A selection costs about one edit.**
- **A view reads the grid and the staves once**, also for one bar. It copies and describes only what it shows.

## Independent review

Two independent Opus agents checked AI1 on frozen copies: one wrote acceptance tests, the other reviewed. Neither saw the developer's notes. For the two rechecks the reviewer had the developer's lists of fixes.

**Acceptance tests.** One agent wrote [`acceptance.rs`](../../crates/ai-studio/tests/acceptance.rs) from the acceptance cases and the public API, with the expected music built note by note. It has 31 tests. Three of them failed on the first version and named real defects: a job that outlived its run, a handle that printed the project, and a stale offer that named hidden facts. The agent planted 111 breaks of its own, and its tests notice 110. The file is used as written, except for one place: a caller that changes the form in its own version to reach a bar was refused at the selection, and is now refused at the stage already.

**Review.** A second agent read all changed source and tests, ran the checks, wrote probes and random tests and planted 159 breaks. **Verdict: accept with fixes.** It found no way to publish without a live grant, a live review and fresh facts, and no way to pass or reset a limit. Its findings and their resolution:

| Finding | Resolution |
|---|---|
| **Blocker.** A selection could publish a change that was not chosen. In a change of several commands, a command that changed nothing lost its tie to the earlier change that had made the note so | A change of several commands requires every earlier change in the measures it touches. Three tests, and the dice test now builds such changes. The reviewer's random probe finds no wrong result in 200,000 versions, nor in 120,000 of the final code |
| **Blocker.** A refused remap of a drum sound listed hidden notes | A finding about notes that cannot be played is told only when the grant reads every one of them, and a sound loses its MIDI number only under a grant that reads every bar of its kit |
| A copy of no part, for a missing part or past the last measure told which bars and parts exist | Such a copy names nothing and gets the answer of a hidden bar |
| Clips linked to passes showed the form and the bar lengths to a holder of one track | A link needs the right to read the form and the grid |
| The two handles printed the whole service with `{:?}` | They print the grant or the caller |
| Stale work named facts that its caller may not read | It is explained only when the caller may read all of them |
| A render could start in a run that had just expired, and nothing stopped it | A call reads the clock once |
| Work in a staff that the version added could be staged and never selected | One rule for the stage, the selection and the approval |
| 512 copies onto one bar took 23.6 s, and a change of 1,024 heavy commands 42 s | 0.2 s and 3.8 s. A version keeps only the last change of each stretch and place, and one draft goes on through a change |
| No test ended a batch with a change of several commands, made a review, a narrowing, an audition or a sound the first call after the deadline, or checked every target bar of a copy | Tests added |
| A new form in a version opened a bar of one pass for reading | A grant counts the passes of its base as well |
| A busy job answered before the limits, against the documentation | The limits come first |
| A proposal could list one change two million times at the cost of one command | At most 1,024 |
| Three rules told or required by default what nobody had thought of | They list every command, result and refusal |
| Wording: what an edit target shows, what a caller can tell from numbers, what the limits bound, which calls read the clock | Corrected, or stated under [Boundaries](#boundaries-of-support) |

The author of the acceptance tests also saw that deleting a bar told a holder of the grid whether the bar holds hidden notes. Deleting a measure, a part or a staff now needs the right to change all it can hold.

**Recheck.** The reviewer checked the fixes twice on frozen copies. Both blockers and all other findings are resolved or stated as boundaries. The first recheck found one regression of a fix, a small rest of one finding and gaps in the tests: after an addition of its own a version could no longer delete, and a new form still opened a bar that the granted snapshot never plays. The second found that four commands answered differently for something hidden and something missing. All are fixed, with the reviewer's tests. An old answer that a fix had changed was restored. A change of 1,024 heavy commands, which took 42 s, takes 3.8 s since one draft goes on through a change. The reviewer built the old and the new way of splitting a stage side by side: 138,000 random sessions with 56,000 changes of several commands gave the same changes, identities and results.

On the final code the reviewer found no wrong selection in 120,000 random versions, no difference between the studio and a model written from this page in 120,000 sessions, and the answers of `0cb6862` in 24,859 runs of the harness. Of 264 breaks that the reviewer planted, the tests notice 258. The other six cannot change what is published. **Final verdict: accept with small fixes**, which are the last finding above, four tests and corrected sentences, all applied.

## Architecture review and corrections

The owner's architecture review of `10068d4` accepted the split of the edit draft and the change of tie validation and kept the design of AI1. It required one correction of selective approval and corrections of this documentation, and asked for eight small corrections in the same pass. They are the commits `a825d6a` for the selection, `16b3fb6` for an added part, `69b1b25` for the small corrections, `2e361a3` and `c867349` for the findings of the independent review and of its recheck, `a0c682e` for this documentation and `65fa00f` for the sentences that the final check corrected. The owner rechecked them on 22 December 2026. `9835f2d` holds what that recheck asked for in the code and the tests and is the last change of code. The commit after it corrects the documentation. All were published on 23 December 2026. Claude Fable 5.2 wrote the commits up to `65fa00f` and Claude Opus 5.6 the last two, in Claude Code with CLion MCP connected to this checkout. A separate Opus agent reviewed the commits up to `a0c682e`.

**The finding.** A selected copy could change music that no selected change touched. `CopyMeasures` fills the voices that the parts in its scope hold where it runs, and a selection repeats it on the current project. After a part or a staff had been deleted in the version, or a part had come back in the project, the copy reached voices that the version never showed it, and emptied their target bars. Nothing recorded that a copy depends on which parts and voices exist. So neither the prerequisites nor the facts stopped the selection, and the results of a copy list what it creates, not what it overwrites. In the three cases of the review the selection made a proposal that deleted C4, E4 and C3 of the piano in bar 2, and an approval would have published it.

**The correction.**

| Rule | Where |
|---|---|
| A copy reads the grid, the instrument of every part in its scope, also of a part without a voice, and for all parts the parts of the score. A new or deleted staff or voice advances the instrument of its part | [`draft/copy.rs`](../../crates/project-core/src/draft/copy.rs) |
| Like the cells, these facts give way to the whole document once a batch has passed the budget of cells. A copy past the budget still lists `Document` alone, also when a smaller copy came before it in the batch | [`draft.rs`](../../crates/project-core/src/draft.rs), [`draft/changes.rs`](../../crates/project-core/src/draft/changes.rs) |
| The changes of a version share a place for the parts of the score. A copy of all parts therefore requires the change that deleted a part or a staff before it, and a copy that names a part requires the change of its staves through the instrument of that part | [`work.rs`](../../crates/project-core/src/work.rs) |
| Under these rules a selection refuses to write a fact that none of its changes wrote in the version, as `NotRepeatable`. It names the first change, in staged order, after whose repetition any such fact is written. To find it the changes are repeated once more, which only a refusal pays for. A `WorkDelegate` is told `Withheld`, as for every change that cannot be repeated | [`service/work.rs`](../../crates/project-core/src/service/work.rs) |

The dependency belongs to the command, so an ordinary proposal of a copy carries it as well and **became stricter**. It goes stale when a part comes or goes under a copy of all parts, when a part in its scope that has no voice gets one, is retuned or is deleted, and when the grid changes under a copy that fills no voice. That path was not unsafe before: an approval applies the reviewed bars and repeats no command.

**Answers that changed.**

- `selections::a_copy_of_all_parts_is_not_repeated_on_a_project_with_one_part_more` expected `NotRepeatable`. The part was added after the base, so the copy is stale, and the test now expects `BaseChanged` with `ScoreStructure`.
- A `WorkDelegate` whose grant shows the parts of the score is told `BaseChanged` with `ScoreStructure` for such a copy, where it was told `Withheld`. This follows the existing rule for stale work and is intended. The holder learns that a part came or went since its base, which it may read, and not what the parts are now. After a new or deleted staff or voice the changed facts include the instrument of that part, so the holder is told only if its grant shows that instrument as well. A holder that does not read the parts of the score is told `Withheld`. At `10068d4` it got a proposal whenever the new part left the results of the copy as they were.
- A copy that names a hidden part without a voice is refused like one that names no existing part. Before, it was accepted and so told that the part exists. No bar stands for a part without a voice, so naming it needs the right to read its instrument, also when an earlier stage of the version emptied the part.
- `AddPart` writes `PartStructure` of the new part after `ScoreStructure`. Work for a part that Undo took away is stale, also after Redo brought it back, by a proposal and by a selection. Before, a selection for a part that was gone was refused as not repeatable. This half has existed since S1 at `0cb6862`. No wrong publication came of it: without the part an approval fails, and with the part back it publishes what was reviewed. A delegate without the right to change the structure is still told of the score.
- A `WorkDelegate` is told `UnknownWork` for a discarded version of another grant, as for a live one, where it was told `WorkDiscarded`.
- The status of an ended run shows no time and no job left, where a cancelled run showed a free job and a time that kept running down.
- A render in a run whose limits allow no job is `Denied`, where it was `Busy`, which promises a later success. The acceptance test of that limit expects the new answer.
- `Studio::new` takes the project and the session identity and opens the service itself. It took a service, which could already hold grants, proposals and reviews of no run.

Two more corrections change no answer. The function that names by identity what a batch named by an index lists every command, so a new one with such a reference does not compile until its case is decided. The test of a discarded version approves its published selection again and expects `ProposalConsumed` with the transaction.

**Tests of the selection.** Module `copies_and_the_parts_they_reach` of [`work_versions.rs`](../../crates/project-core/tests/work_versions.rs) holds the three cases of the review and the other routes. In every row a part, a staff, a voice or the grid changes where a copy reaches.

| Test | Route | At `10068d4` | Now |
|---|---|---|---|
| `a_copy_of_all_parts_requires_the_deletion_of_a_part_before_it` | The piano is deleted in the version, then all parts are copied | A proposal that empties bar 2 of the piano | `MissingPrerequisites` with the deletion |
| `a_copy_requires_the_deletion_of_the_staves_of_a_part_it_names` | Both staves of the piano are deleted, and the copy names the piano | The same proposal | `MissingPrerequisites` |
| `a_copy_of_all_parts_is_stale_once_a_part_came_back` | Deleted by hand before the grant, taken back after the copy | The same proposal | `BaseChanged` |
| `a_copy_requires_the_deletion_of_its_own_stage` | Deletion and copy are two changes of one stage | The same proposal | `MissingPrerequisites` |
| `a_copy_of_all_parts_requires_the_deletion_of_the_only_staff_of_a_part` | The guitar loses its only staff | A proposal that deletes the note of the guitar in bar 1 | `MissingPrerequisites` |
| `a_delegate_is_told_which_deletion_its_copy_lacks` | The same through `WorkDelegate::select` | A proposal | `MissingPrerequisites` |
| `a_copy_that_changes_nothing_requires_the_deletion_before_it` | The copy shows no difference at all in the version | A proposal that empties bar 2 of the piano | `MissingPrerequisites` |
| `a_copy_from_a_bar_with_music_of_the_deleted_part_names_the_deletion` | The source bar holds music of the deleted part | `NotRepeatable`, which names no deletion | `MissingPrerequisites` |
| `a_copy_of_all_parts_is_stale_once_redo_brought_a_part_back` | A part with a note went by Undo before the grant and comes back by Redo | A proposal that deletes that note | `BaseChanged` with `ScoreStructure` |
| `a_copy_of_all_parts_is_stale_when_any_part_gets_a_voice_or_a_staff` | By hand a part, a voice or a staff is added | A proposal after the new part. After the new voice and the new staff the copy was stale already, through the instrument of their part | `BaseChanged`, with `ScoreStructure` in all three cases |
| `a_copy_is_stale_once_a_part_it_names_got_its_first_staff` | A named part without a staff gets one, with a note | A proposal that deletes that note | `BaseChanged` with the instrument of the part |
| `a_copy_that_fills_no_voice_requires_the_new_bar_before_it` | A bar goes in where a copy for no voice would fill | `NotRepeatable` | `MissingPrerequisites` with the new bar |
| `a_proposed_copy_of_all_parts_is_stale_after_a_part_was_added` | An ordinary proposal, and a part added by hand | Reviewed and approved | `StaleProposal` with `ScoreStructure`. The copy of a named part is approved |
| `a_proposed_copy_is_stale_once_a_part_it_names_got_its_first_staff` | An ordinary proposal that names a part without a staff | Reviewed | `StaleProposal` with the instrument of the part |
| `a_proposed_copy_that_fills_no_voice_is_stale_once_the_grid_changed` | An ordinary proposal for a part without a voice | Fresh | Stale with `Grid` |

Three controls pass before and after: the copy of the guitar alone is selected without the deletion and leaves the piano as it is, the deletion and the copy together do what the version showed, and a copy of named parts stays fresh when another part gets a voice, a staff or a neighbor. Two tests of `disclosure` fix what a holder is told, and one of `selections` and one of the S1 history fix the added part. Five tests in `s1_review_corrections.rs` hold what a batch past the budget of cells reads: two older ones now expect `Document` alone where they only looked for it, two new ones reach the budget after a smaller copy and through the other voices of a part, and one keeps what other commands read beside the document.

**The two checks under the rules.** A selection compares the results of each change with those of the version, and what the changes write with what they wrote there. When the record of dependencies is complete, neither has anything to refuse. The independent review found one request that reached the first check, the copy that fills no voice above, and that route is closed by the read of the grid. No request is known to reach either check now: neither met one in the 12,000 seeds of the dice test, nor in the reviewer's random sessions. Nine tests inside the crate therefore make a change forget what it read and what it requires, as a command with an unrecorded dependency would leave it.

| Test | What it holds |
|---|---|
| `a_change_that_would_do_less_than_the_version_showed_is_not_repeated` | The comparison of results alone. Without it the answer is a proposal |
| `a_change_that_would_give_other_results_is_not_repeated` | The same comparison where the copy would do more. Without it the selection is refused as well, but later and without naming the change, because the extra event takes an identity that is in use |
| `a_selection_writes_only_what_its_changes_wrote_in_the_version` | The comparison of writes alone, since the copy gives the results it gave before |
| `a_selection_takes_no_markings_along_that_the_version_never_had` | Not only bars can stray: a deleted staff would take along a clef that was set by hand |
| `a_selection_does_not_write_what_its_changes_only_read` | What a chosen change only read counts as stray |
| `a_selection_that_strays_names_the_change_that_does` | The copy stands between two changes that only add a note to the guitar, and the copy is named |
| `of_two_changes_that_stray_the_first_one_staged_is_named` | A deletion and a copy both stray, and the deletion is named |
| `a_change_that_builds_on_another_is_not_named_for_the_one_that_strays` | The changes are repeated one after the other on one draft |
| `a_change_that_strays_is_named_before_the_result_is_checked` | The writes are compared before the result is validated |

Each test fails when its rule is broken.

**The dice test** met this class once it deleted parts and staves. On `10068d4` the extended test fails at seed 36. Counted instead of stopped, its 160 seeds give four selections refused as `NotRepeatable` and three proposals that delete an event which no selected change touched, at seeds 72 and 100. On the corrected code all selections are exact.

**Independent review of the corrections.** An Opus agent that had not written the corrections checked the three commits on a frozen clone. It had the owner's requirements for the corrections, and neither the developer's notes nor the material of the owner's reviewer. It read the changed source and tests, ran the checks, wrote its own reproducers and an extended random test and planted 19 breaks, all of which the tests notice. **Verdict: accept with fixes.** It found no selection and no proposal that changes music which no selected change touched: the 620,356 accepted selections of 150,000 random sessions were all exact, and the check of the writes never refused a selection that was right. The tests of the corrected behavior in the core fail on `10068d4` for the right reason, the controls pass there, and no assertion was weakened.

| Finding | Resolution |
|---|---|
| A copy that fills no voice did not record that it read the grid. After a new bar among those it would fill, a selection with every prerequisite it listed was refused as not repeatable. That request also reached the comparison of results from outside | A copy reads the grid in every case, with two tests. In the reviewer's directed random test the refusals fell from 466 to none |
| A batch that passed the budget of cells after a smaller copy listed the instrument beside the document | What a copy reached is kept apart from the other reads and gives way to the document, like the cells. The harness had found the same |
| A holder can no longer name a part that it emptied itself, unless it reads the instrument of that part | Kept, and stated under the [boundaries](#boundaries-of-support) |
| The place that an added part had among the changes of a version through its result was redundant, since the part now writes a fact of its own | Removed |

**Recheck.** The reviewer checked `2e361a3` and accepted the fixes and the corrections as a whole. The directed seeds and 80,000 fresh ones gave 397,975 exact selections and none refused as not repeatable. Of 23,306 random proposals none lost a fact or changed a write against `69b1b25`: 435 gained the grid, as intended, and 2,231 list the same facts in another order. The reviewer found one more route for the second finding, on which the budget is passed only when the reads are listed with the other voices of a part, and saw that no test held the reads of other commands beside the document. `c867349` closes the route with the reviewer's own change and adds a test for each. The reviewer ran on Linux x86_64 and did not have the external S1 suite.

**Final check.** The reviewer accepted `c867349`: the breaks it planted in the two budgets are noticed by the new tests. In the documentation of `a0c682e` it confirmed the statements it could test, among them the test table, the test counts and the dice test at `10068d4`, and found two false sentences and five imprecise ones: on the counters of identities, on the range of the gains under the default allocator, on one row and the heading of the test table, on the grid among the reads of a copy, and on how the review itself had worked. The commit after `a0c682e` corrects all seven. The reviewer did not repeat the timings, the harness, the developer's catalogue of breaks or the external S1 suite.

**Owner's recheck of `65fa00f`.** On 22 December 2026, on Linux x86_64, the owner rechecked the corrections. **Verdict: accepted with non-blocking remarks**, which this delivery resolves.

- Every one of the seven commits builds and passes on a clean export, with 892, 894, 896, 900, 902, 902 and 902 tests in release. The checks of the repository, the three examples and the inherited S1 suite pass on `65fa00f`. The public surface of both crates differs from `10068d4` in one signature, `Studio::new`.
- Of the 17 statements of required behavior in the first review that failed at `10068d4`, 16 hold. The seventeenth is the right to the form and a bar that never plays, which is left to the owner. The review's table of 10,412 cases of manual edits against pending work gives the same answers as before.
- A reference model that knows no dependency rule met 3,576,048 accepted selections in 1,150,000 random sessions, 318,961 of them with a copy after a structural change of the version or of the project. None differed from the model, no selection was refused against the documented rule, and neither of the two checks under the rules was reached. The same model finds 61 wrong selections in 20,000 sessions at `10068d4`.
- `10068d4` and `65fa00f` ran in one program: 150,000 sessions with 6,598,912 requests on each core. 32,117 answers differ, every one of them by one of the intended changes. 16,612 approved proposals of a copy published exactly the reviewed difference.
- 26,880 stages of copies in every shape answer alike for a hidden and for a missing part, unless the grant reads its instrument. The 537 rows of the first review that compare hidden with missing music are unchanged.
- The 172 breaks of the first review ran on the corrected code, five of them rewritten for lines that had moved. 171 are noticed, and the one that is left is the one that the first review found equivalent. Of 118 new breaks in the corrected rules 102 are noticed, four change nothing that a promise covers, and 12 passed every test although the product was right in each case. With a real record removed from the product, each of the two checks under the rules refuses on its own what the other lets through.
- Not run: macOS on Apple Silicon.
- Left to the owner: whether the right to the form needs more for a bar that never plays, and a bound on the work of one stage before the first real caller.

`9835f2d` resolves the remarks on the code. `NotRepeatable` named the change behind the first stray fact in the list of writes, and when two chosen changes stray that could be the later one. It now names the first in staged order, as documented. No public request reaches the check. Fourteen tests close the 12 gaps: six inside the crate, in the table above, and eight through the public API. Each of the 12 breaks, a thirteenth scenario of the recheck and the old way to name the change was planted once more in a private copy, and each fails its test.

| Public test | What it holds |
|---|---|
| `what_a_copy_lacks_is_named_before_what_changed_since_its_base` | Prerequisites are named before facts that changed |
| `a_proposed_copy_of_all_parts_without_a_voice_is_stale_after_a_part_was_added` | A copy of all parts reads the parts of the score also when it fills no voice |
| `a_batch_of_two_copies_depends_on_what_each_of_them_reached` | A later copy of a batch does not drop what an earlier one reached |
| `notes_proposed_for_two_new_parts_are_stale_once_the_parts_went_and_came_back` | Every part that a batch adds writes its structure |
| `a_copy_may_name_a_part_that_the_version_added_and_emptied` | A part of the version's own needs no right to its instrument |
| `a_copy_needs_the_bars_of_a_part_whose_first_staff_has_no_voice` | Every staff of a part is searched for a voice |
| `a_copy_of_all_parts_does_not_pass_a_hidden_part_over` | A copy of all parts needs the bars of a hidden part too |
| `the_split_of_a_new_clip_needs_the_change_that_added_it` | A clip is a place that changes share |

**Checks.** On the delivered tree, Linux x86_64, Rust 1.100.1:

| Command | Result |
|---|---|
| `./scripts/doctor.sh` | exit 0 |
| `./scripts/check.sh` | exit 0: formatting, Clippy without warnings, 916 tests |
| `cargo test --workspace --locked --offline --release` | 916 passed, 0 failed, 0 ignored |
| `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked --offline --document-private-items` | exit 0 |
| The examples `command_history`, `s1_arrangement` and `two_endings` in release | exit 0 each |
| `git diff --check 10068d4` | clean |
| Relative links and anchors of the documentation | 0 broken |
| The inherited S1 suite on the committed code of `9835f2d`, unchanged | exit 0, and its 121 files keep their checksums |

The 916 tests are 45 more than at `10068d4`. The corrections up to `65fa00f` added 31: 20 for copies and the parts they reach, 2 for an added part, 3 inside the crate for the two checks and 1 for the list of what copies reach, 2 for the studio and 3 for the budget of cells. `9835f2d` added the 14 that the owner's recheck asked for. Among the older tests, two of the budget now compare the whole list of reads, three were extended in place (a version of another grant after its discard, the published selection of a discarded version, the status of an ended run), the dice test deletes parts and staves, and two expectations changed as the review required: the stale copy of all parts and the render without a job. macOS on Apple Silicon was not run.

## Follow-up on narrowing and shutdown

At `d1503f0` a musician could allow copying guitar bar 1 into bar 2, then withdraw read access to bar 1 while leaving bar 2 editable. The service refused a new copy but allowed a selection of the staged copy. An existing proposal could also publish after a new score review. Selection, a new audition of an existing proposal and final approval now require the source right. A score-only review remains available for local inspection. A refusal leaves the main revision and history intact. Independent changes that still fit the grant remain available.

At staging the service records what each command names against the layout at the start of its batch. Commands share the staff and repeat context for that stage. For operations across many bars, the service stores the voice and measure lists separately. One pass count represents a complete run of passes for that bar, while permission lists retain individual occurrences. A clip can still use a source if another authorized track held that source. This avoids keeping every intermediate score alive. After narrowing, the service checks the chosen targets before replay and again at audition or publication. For a clip, admission now scans all tracks for alternative sources of the read right, even when the first track qualifies. The cost on large media sessions remains unmeasured. The resulting writes still have their own check.

A caller with no render right has zero available render slots. This does not change the musician's local audition rights. Dropping the studio signals outstanding render tickets to stop. Workers still have to observe that signal between blocks. Completed jobs keep their outcome.

The follow-up brings the Linux suite to 924 tests per profile. Four new cases in [work_versions.rs](../../crates/project-core/tests/work_versions.rs) cover staged references, unchanged commands, alternative tracks and repeated bars. Four in [runs.rs](../../crates/ai-studio/tests/runs.rs) cover the guitar copy through selection, audition and approval, studio shutdown and render availability. Apple Silicon remains unverified.

## Boundaries of support

The [work staging check](../../crates/project-core/src/draft/names.rs) reserves changes to song metadata, section markers and repeat sections for trusted local editing. It also reserves event placement, Let ring, Palm mute, articulation, note vibrato, bends, tremolo-bar vibrato and fretted transitions. An insertion that inherits the opening clef, key signature and dynamic also requires a trusted local edit. For an authorized request at command admission, delegated staging returns `UnsupportedCommand` for this insertion before resolving any target or checking whether the grant covers it. Ordinary measure insertion remains available through the checked edit path with the required grant.

- The work of an ended run cannot be approved. The musician starts a new run to continue it, or repeats the edit by hand.
- A dependent change cannot be approved after its prerequisite was approved alone. The published prerequisite changed the facts that both read. A new version on the current project is needed.
- The prerequisites are safe and not minimal. After a change of an instrument, the grid or the form, every later change that read it requires it. Unrelated commands between the two halves of a tied pair join the same change.
- A read target of one pass of a repeated bar shows nothing, because the written bar belongs to every pass.
- A version can add a part, a staff or a measure and take a staff or a measure away again. It can write music into a staff that it added to a covered part. The markings of that staff, music in a measure that it added and everything in a part that it added are outside every target, because no grant can name them beforehand. A part that it added cannot go again either. AI2 needs a rule for this.
- A caller learns that a batch failed even when the reason is withheld. It also learns that the musician changed facts it may read, when its own change read them. For a copy of all parts under a grant that shows the parts of the score, this includes that a part came or went since its base. That a staff or a voice did is told only when the grant shows the instrument of that part as well. Where the grant shows less, the selection is `Withheld`, and from that the holder learns that something it may not read changed since its base.
- Opening a version needs the right to edit, also without commands. A run that may only change the sound or render cannot start work of its own.
- A caller that edits the notes of a part learns the limits of its neck from refusals, such as the number of strings and the highest fret, without the right to read the instrument. In the same way it learns the length of a bar it writes into without the right to read the grid.
- A right to edit without the right to read does not hide the music. Whether a command succeeds, fails or changes nothing tells its holder what is there. The same holds for the right to place markings or clips: a position that exists accepts them. A readable track shows where the passes start that its clips are linked to.
- Identities come from counters that a caller shares with everyone else. The core has one for the entities of the music and one for grants, versions, changes, proposals and reviews. The studio has one for jobs and mock changes and one for sounds, which a caller sees in the state of its own versions. From the gaps between its own new notes a caller sees how much other music was made meanwhile, also by a batch of its own that failed. The gaps between its versions, changes and proposals tell of other grants, selections and reviews, and the gaps between its jobs and sounds of the musician's auditions and sounds.
- The prerequisites follow what makes the music valid, not what makes it playable. A change that is playable only because an earlier one freed a string does not require it. Selected alone, its proposal shows the conflict, or is refused where the version promised playable notes.
- A copy that names a part without a voice needs the right to read the instrument of that part, also when an earlier stage of the version took the staves of the part away. No bar stands for such a part, so the rule cannot tell an emptied part from a hidden one. A stage that takes the staves away and copies in one batch needs no such right: it is admitted against the candidate before its first command, where the part still has a voice and the holder has to hold its bars. A part that the version added and then emptied needs no right either. Under a grant a copy that reaches no voice at all is refused, whatever the grant reads.
- One fact stands for the instrument of a part and for its staves and voices. A copy is therefore stale after a retuning of a part it names, also of a part without a voice, which it would not have filled.
- Narrowing a run to edit targets that it never had leaves it without anything to edit. Its requests are then charged and refused by the core, not refused as lacking the right.
- The studio has no timer. A worker learns of an expired deadline at the next call to the studio. A host with real workers has to call it at the deadline.
- No limit bounds the time or the memory of one stage. A stage runs inside the one serialized service and delays the musician's next edit for its whole duration: [seconds](#measurements) for 1,024 commands on a large project. A version keeps what every change did, which is megabytes for a large copy. The limits of a run count commands, not their work. A bound by work is needed before a real caller is connected.
- Work versions, jobs and records stay in memory until the session closes. The limits of a run bound their number, not their size: a command with a list of millions of entries is refused by the core and still kept for a retry. An adapter has to bound the size of a request. The core can discard a version. The studio offers no such call yet.
- Some answers depend on music that the holder may not read, and all of these refusals are needed. A tie from a readable bar into a hidden one withholds the deletion and the refretting of its note, a copy over the bar of that note, a new form that parts the two bars, and a bar inserted into the form between them. Without the tie each of them is accepted. A clip on an unlisted track that is linked to a pass withholds a new form, and a measure inserted into the form, that moves the pass. The same check stands in a new measure length and in the deletion of a measure.
- The right to change the form reaches every measure of the grid. A version can bring a bar into the form that the granted snapshot never plays, or take a bar out of it, with the music that every part holds there, and no right to that music is asked. The proposal shows the new order to the musician. An occurrence target still opens no such bar. Whether a bar that never plays needs more than the right to the form is for the owner to decide.
- Mock changes of the sound are never published. AI3 replaces them with acknowledged plugin state.
