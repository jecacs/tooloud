# AI1 evidence · Bounded work, isolated versions and selective approval

22 December 2026 · [Checkpoint](../development.md#current-checkpoint) · [Specification](../plan/ai-studio.md#ai1) · [How it works](../architecture/06-command-system.md#bounded-work-on-isolated-versions) · [Studio decision](../adr/0004-ai-studio.md) · [M0.4 proposals](m0.4-proposals.md)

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

The example goes on to choose a mock control without its device, to cancel the run while a job renders, and to approve work at its deadline. All three are refused, and the project stays at r4.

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
| Read | See the listed bars, markings, instruments or tracks of the base and of the run's own versions | Anything of the musician's later work, of another run or of an unlisted part |
| Edit | Stage commands that write only the listed targets | Reading them. Copying from a bar also needs the right to read it. A clip that is linked to a pass needs the right to read the form and the grid, because the link shows where the pass starts. Deleting a measure, a part or a staff needs the right to change all the music and markings it can hold, and a measure also its place in the form, so that the answer does not tell whether there are any. What the version added itself needs no right for this. A drum sound loses its MIDI number only under a grant that reads every bar of its kit, because a refusal would list its hits |
| Tune | Change the mock sound of the listed parts on its own versions | Changing the sound of the project |
| Propose | Offer changes as a proposal | Reviewing or approving it |
| Render | Start private jobs of its own versions | Hearing or measuring the result |

**A refusal tells a caller only what it may read.** A command on music outside the grant fails like one on nothing, and so does a copy of nothing, of no part or past the last measure. A reason that could name unreadable music is withheld: a note that cannot be played, a voice that is full, a tie, a written key. A caller whose work is out of date is told which facts have changed when it may read all of them, and never what they hold now. Otherwise this reason is withheld too, like the reason why a change no longer fits the current project. The rule lists every kind of refusal, so a new one is withheld or told by a decision and not by default. The debug forms of the two handles show the grant or the caller and nothing of the service behind them.

**A grant covers what it named when it was issued.** A pass that the granted snapshot plays still counts after a version has changed the form, and a measure that it never plays stays outside every target of passes. So no change of its own opens more music to a holder. A staff that a version adds to a part belongs to that part: music in it is covered by the measures of the part, at the stage, at the selection and at the approval.

**Every request of a caller** names project, session, run and generation. They are checked in this order: project, session, run and caller, run state, generation, right, then the record of requests, the state of the version, the limits, a free job. The first check that fails answers. A run of another caller looks like a missing one. A request past a limit is told so also while the only job is taken, because it can never pass. A proposal lists at most 1,024 changes, as many as a version holds.

**Limits** add up over the whole run. Reading and asking for the status are free.

| Request | Iterations | Commands | Frames |
|---|---:|---:|---:|
| Open or stage a batch of *n* commands | 1 | *n* | 0 |
| Change the sound by *n* commands | 1 | *n* | 0 |
| Offer a proposal | 0 | 1 | 0 |
| Render *f* frames | 0 | 1 | *f* |

A request is charged completely before it runs, or refused completely. Failed, stopped and cancelled work stays charged, so a caller gains nothing by failing. An identical retry returns the first reply, also a failure, and costs nothing. A request that was refused before it was charged is not recorded and can be made again. A busy job is not queued.

**A run ends** when the musician cancels it or its deadline comes. The deadline itself is too late: a request at 29.999 s passes, one at 30.000 s does not. The studio reads its clock once at the start of every call that can change something, also when the musician sets a new sound, revokes the grants of expired runs and stops their jobs in the same call. The whole call is judged at that moment. An approval, whichever way it was prepared, then fails in the core with `GrantRevoked`. An approval that was completed earlier keeps its receipt, and a trusted retry still returns it. The versions and the remaining limits stay to look at.

**Narrowing** a run takes rights away, raises its generation, revokes the reviews of its proposals and stops its jobs. Work within the narrower rights can be reviewed again. A later, wider request gives nothing back.

**A job** gets immutable copies of the music and the sound. Its result is accepted once, while the job runs and the run is active. A late result names a job that is over and cannot touch the job that runs now.

## Selection and approval

1. A stage is accepted as a whole or not at all, by the same rules as an edit.
2. The service cuts it into the shortest runs of commands that leave valid music. These are the changes to choose from. Each has a stable identity, its commands, what it did, its musical difference and its prerequisites.
3. A selection must hold every prerequisite. A chord tone without its new event, a tie without one of its new notes or a control without its device is refused with the missing changes named. A change of several commands requires every earlier change in the measures it touches.
4. The facts that the chosen changes read must be the ones of the base. A filled gap, a retuned guitar or a changed form stops the selection, also after Undo. Other work of the musician stays.
5. The changes run again on the current project with the same identities, and the finished result is validated as a whole. The proposal shows exactly what an approval would publish, and its review covers nothing else.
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

Through a `WorkDelegate`, `WorkError::Withheld` stands in for `WorkError::NotRepeatable` and for a `WorkError::BaseChanged` with a fact that the grant does not show. The trusted caller gets both in full.

Nothing existing was removed or changed its meaning. `Target` and the grant check moved to `scope.rs` and are exported as before.

## Tests

| | Before AI1 | With AI1 |
|---|---:|---:|
| Tests in each profile | 695 | 871 |

The 871 are 62 unit tests, 787 acceptance tests, 13 documentation examples and 9 compile-fail examples. 169 of the acceptance tests are new with AI1.

| File | Tests | What they fix |
|---|---:|---|
| [`work_versions.rs`](../../crates/project-core/tests/work_versions.rs) | 87 | The walkthrough at the core. Stages, prerequisites, selections and their freshness, identities, the rights each command needs, narrowing, and what a view or a refusal tells |
| [`runs.rs`](../../crates/ai-studio/tests/runs.rs) | 51 | The walkthrough at the studio. Each right and each limit on its own, retries, endings, jobs and the mock sound |
| [`acceptance.rs`](../../crates/ai-studio/tests/acceptance.rs) | 31 | The acceptance cases, written by an independent agent from the specification and the public API. See [Independent review](#independent-review) |

Expected values are literals worked out by hand. Two tests go through all 40 commands: each needs exactly the listed rights, and no published change can be selected again.

One test rolls dice. `sums::a_selection_adds_exactly_its_changes_to_the_current_project` stages random batches, edits the project beside them, selects random changes and compares every fact of the result with the current project plus what the chosen changes did. A quarter of its batches move both ends of a tie with other commands between them, and another quarter a note beside a tie. The suite runs 160 seeds. A longer run of 11,840 seeds on the final code staged 86,678 changes, 6,182 of them of three or more commands, and made 54,126 selections, 51,237 of them of only a part of the work, without a difference.

**Deliberate breaks.** 268 small breaks were planted in the new code, one at a time: in selections and prerequisites, grants, what a command names, what a refusal tells, views, rights, limits, endings, jobs and the mock sound. The three AI1 test files catch 267, and none of them only through the dice test. The one that is left changes which command a refusal blames while a stage is split into its changes. No batch reaches that refusal, because the whole batch was applied once before. Two arms of the rule for refusals are not reached by any test either: they withhold kinds of refusal that no stage and no selection ends in.

**Earlier behavior.** The harness described with the [split](editing-core-split.md#proof-that-nothing-changed) sent 15,848 sessions with 855,077 random requests to the core of `0cb6862` and to this one. They use only what both have. No reply, snapshot, proposal or diagnostic differed as far as the public API shows them. During the fixes after the review the harness caught one old answer that a fix had changed: the approval of a proposal whose staff was deleted meanwhile answered `StaleProposal` where it had answered `OutOfScope`. `grants::an_approval_still_asks_the_grant_first_about_a_staff_that_is_gone` pins the old answer.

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
| Stage of 1,024 commands | 71 | 1,810 | not measured | not measured |

- **A stage costs two to three edits for its first command and about one for each further command**, because every change is validated as a whole candidate. The time grows linearly with the number of changes.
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

On the final code the reviewer found no wrong selection in 120,000 random versions, no difference between the studio and a model written from this page in 120,000 sessions, and the answers of `0cb6862` in 24,859 runs of the harness. No answer depends on hidden notes any more. Of 264 breaks that the reviewer planted, the tests notice 258. The other six cannot change what is published. **Final verdict: accept with small fixes**, which are the last finding above, four tests and corrected sentences, all applied.

## Boundaries of support

- The work of an ended run cannot be approved. The musician starts a new run to continue it, or repeats the edit by hand.
- A dependent change cannot be approved after its prerequisite was approved alone. The published prerequisite changed the facts that both read. A new version on the current project is needed.
- The prerequisites are safe and not minimal. After a change of an instrument, the grid or the form, every later change that read it requires it. Unrelated commands between the two halves of a tied pair join the same change.
- A read target of one pass of a repeated bar shows nothing, because the written bar belongs to every pass.
- A version can add a part, a staff or a measure and take a staff or a measure away again. It can write music into a staff that it added to a covered part. The markings of that staff, music in a measure that it added and everything in a part that it added are outside every target, because no grant can name them beforehand. A part that it added cannot go again either. AI2 needs a rule for this.
- A caller learns that a batch failed even when the reason is withheld. It also learns that the musician changed facts it may read, when its own change read them.
- Opening a version needs the right to edit, also without commands. A run that may only change the sound or render cannot start work of its own.
- A caller that edits the notes of a part learns the limits of its neck from refusals, such as the number of strings and the highest fret, without the right to read the instrument. In the same way it learns the length of a bar it writes into without the right to read the grid.
- A right to edit without the right to read does not hide the music. Whether a command succeeds, fails or changes nothing tells its holder what is there. The same holds for the right to place markings or clips: a position that exists accepts them. A readable track shows where the passes start that its clips are linked to.
- Identities come from one counter in the core and one in the studio. A caller sees from the gaps between its own new notes, proposals and jobs how many others were issued meanwhile: to the musician's edits, reviews and auditions, and to a batch of its own that failed.
- The prerequisites follow what makes the music valid, not what makes it playable. A change that is playable only because an earlier one freed a string does not require it. Selected alone, its proposal shows the conflict, or is refused where the version promised playable notes.
- When the part or voice of a change is gone from the project, for example after Undo of the edit that added it, the selection is refused as not repeatable and not as stale.
- A change keeps what it did to every event. A large copy therefore costs as much memory as the music it replaces and writes, and a command counts as one whatever its size.
- Narrowing a run to edit targets that it never had leaves it without anything to edit. Its requests are then charged and refused by the core, not refused as lacking the right.
- The studio has no timer. A worker learns of an expired deadline at the next call to the studio. A host with real workers has to call it at the deadline.
- A stage runs inside the one serialized service. A large one delays the musician's next edit by the time measured above.
- Work versions, jobs and records stay in memory until the session closes. The limits of a run bound their number, not their size: a command with a list of millions of entries is refused by the core and still kept for a retry. An adapter has to bound the size of a request. The core can discard a version. The studio offers no such call yet.
- Mock changes of the sound are never published. AI3 replaces them with acknowledged plugin state.
