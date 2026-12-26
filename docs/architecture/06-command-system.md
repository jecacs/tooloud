# Command validation and history

[Architecture](README.md) · [M0 command plan](../plan/core.md#m03) · [AI studio decision](../adr/0004-ai-studio.md) · [AI studio plan](../plan/ai-studio.md)

## Atomic edits and reversible history

**Implemented** for M0.3, M0.4, M0.5, S1 and AI1 · The [`CommandService`](../../crates/project-core/src/service.rs) is the one in-memory command path, with immutable snapshots and session history. See the [M0.3](../compatibility/m0.3-command-history.md), [M0.4](../compatibility/m0.4-proposals.md), [M0.5](../compatibility/m0.5-time-and-placement.md), [S1](../compatibility/s1-multi-instrument-score.md) and [AI1](../compatibility/ai1-bounded-work.md) evidence. [ADR 0005](../adr/0005-project-history.md) defines how session history relates to saved versions and recovery.

```mermaid
flowchart TB
    desktop["Desktop: manual edit, proposal, approval, Undo"] --> entry[Rust command service]
    agent[Delegate of an adapter under a grant] --> entry
    entry --> scope{Project and session match?}
    scope -->|No| reject[Reject without mutation]
    scope -->|Yes| caller{From a delegate?}
    caller -->|Yes| allowed{Grant live and the action a proposal or discard?}
    allowed -->|No| reject
    allowed -->|Yes| receipt
    caller -->|No| receipt{Known operation of this caller?}
    receipt -->|Identical request| prior[Return prior result without changes]
    receipt -->|Changed request| reject
    receipt -->|New| version{Expected revision matches?}
    version -->|No| reject
    version -->|Yes| kind{Edit, proposal, approval, discard or history?}
    kind -->|Edit or proposal| candidate[Apply commands to one candidate. Raw IDs reach only entities present at batch entry and still there]
    candidate --> validate[Validate the complete batch]
    validate --> valid{Required checks pass?}
    valid -->|No| reject
    valid -->|Proposal| keep[Keep the proposal with the facts it read and their versions]
    valid -->|Edit| changed{Musical state changed?}
    changed -->|No| unchanged[Keep revision and both stacks]
    changed -->|Yes| commit[Serialized precondition recheck]
    kind -->|Approval| reviewed{Proposal open, review live, grant covers it, facts fresh, audition current?}
    reviewed -->|No| reject
    reviewed -->|Yes| delta[Apply only the reviewed changes to the current snapshot and validate]
    delta --> commit
    kind -->|Discard| withdraw[Withdraw an open proposal. Its identities stay retired]
    kind -->|Undo or redo| head{Expected history head?}
    head -->|No| reject
    head -->|Yes| restore[Restore content with stable IDs]
    restore --> commit
    commit --> current{Preconditions still hold?}
    current -->|No| reject
    current -->|Yes| publish[Publish one newer revision]
    publish --> history[Update stacks, versions, proposals and receipt in the same commit]
    history --> result[Transaction and affected region]
```

The serialized commit includes the revision, history and operation result. In M0.3 one `submit(&mut self, request)` call performs every check, builds and validates the candidate and then commits in a step that cannot fail, so the precondition check and the publication cannot be separated. An identical retry after Undo returns the original receipt without reapplying the edit. The expected revision is the expected history head for Undo and Redo. Repeated delivery of either action cannot move the stack twice. A new session starts with empty stacks. [Saved versions and recovery](13-storage-and-recovery.md) have separate lifetimes.

The [desktop session](../../apps/desktop/session/src/lib.rs) of [S2](../compatibility/s2-desktop-editor.md) is the first caller with a window. It sends manual edits, Undo and Redo through this path and asks for playability findings instead of refusals. A lost answer makes the window repeat the same operation, which the service answers with the first receipt.

Structural errors reject the whole batch. Each command is checked as it applies to the evolving candidate, so a command that cannot apply is named by its index with the entities involved, and the whole candidate is validated before publication. A refusal that only the whole candidate shows names no single command. Examples are the conflict budget, a broken playability promise, a tie whose ends no longer match and a written key that does not fit a new transposition. A later command of the batch could still have put the last two right. A raw identity reaches only an entity of the snapshot the batch started from. A new event is named by the command that inserted it. A valid but unplayable fingering, or two notes on one string at once, remains representable with diagnostics unless the batch promises a playable result. A refused promise returns the findings with every note they name, located in the rejected candidate with the commands that made it. An event holds at most 128 notes, and a project at most 4,096 pairs of notes sharing a string at once. Past either limit the batch is refused, never accepted on an incomplete check. Commit rechecks project identity, authorization and dependencies. A new manual request still treats the whole document as its dependency, so any newer revision makes it stale. An approval checks the facts its proposal read instead, so it can pass after demonstrably disjoint work. Rejection preserves the document, revision and both history stacks. A fresh edit after undo clears redo. Selections and layout remain outside history, and discarded IDs are never reused for unrelated objects.

## Musical validity and audition freshness

**Implemented** for M0.4, M0.5 and S1 facts · Score cells (ordinary and grace events), staff markings (clefs, written keys, dynamics), ties, instruments, grid, form, score structure, tempo and audio tracks are all tracked by `CommandService`. The sound outside the project is a recorded change until mixer and plugin state exist.

```mermaid
flowchart TB
    change[Recheck a proposal] --> music{Music changed?}
    music -->|Yes| proposal[Refresh candidate]
    music -->|Unknown| conservative{Same revision?}
    conservative -->|No| proposal
    conservative -->|Yes| sound
    music -->|No| sound{Audition changed?}
    sound -->|Yes| refresh[Refresh local audition]
    refresh --> heard{Sound snapshot valid?}
    heard -->|Yes| review[Fresh desktop review]
    heard -->|No| score[Score-only option]
    sound -->|No| keep[Keep bound review]
    proposal --> review
    score --> review
    review --> approval[Direct desktop approval]
    keep --> approval
    approval --> gate{All commit checks pass?}
    gate -->|Yes| publish[Publish atomically]
    gate -->|No| reject[Reject without mutation]
```

Rust records the actual read and write sets. Client hints carry no authority. Musical dependencies include notes, grace events, empty ranges, staff markings (clefs, written keys, dynamics), ties, measure order and lengths, repeats, instrument tuning/kits, score structure and tempo. In S1 a cell edit reads its cell, sibling voices of the same part in that measure, `StaffMarkings(staff)`, `Instrument(part)`, `Grid` and `Form`. A copy of measures fills the voices that the parts in its scope hold when it runs, so it reads `Grid`, also when it fills no voice, `Instrument(part)` of every part in its scope, also of a part without a voice, and `ScoreStructure` when it copies all parts. Past the budget below, `Document` stands for these facts as for the cells. Past `Proposal::MAX_CELL_READS` touched cells a batch reads `Document` instead of listing each cell, while its writes stay exact; writing a `Tie` also advances both endpoint cells and writing `PartStructure(part)` (`AddStaff`, `DeleteStaff`, `AddVoice`, and `AddPart` for the part it adds) advances `Instrument(part)` so open dependent proposals go stale even after Undo while disjoint parts stay fresh. Structural writes (`Form`, `Grid`, `Instrument`, `PartStructure`, `ScoreStructure`, `Document`) read `Document` and refuse rebase so no structural delta is silently dropped; disjoint `Cell`, `StaffMarkings`, `Tie`, `Tempo` and `Track` proposals rebase cleanly. A delegate reads the snapshot, the revision and its own proposals only while its grant is live, with strict per-target scope boundaries (`Measures`, `Occurrences`, `Instrument`, `StaffMarkings`, `Grid`, `ScoreStructure`, `Tempo`, `Form`, `Track`) and zero silent permission inheritance. The holder of a grant of [work versions](#bounded-work-on-isolated-versions) reads no snapshot, only what its read targets show. Audition evidence also binds the take, graph, mix, plugin-state and render revisions. An unrelated edit elsewhere can preserve a guitar proposal. A drum fader change can invalidate its full-mix audition. Undo advances versions even when it restores identical content, and a targeted Undo names the transaction it means.

## Bounded work on isolated versions

**Implemented** for AI1 in memory, with a mock of the sound and of the render worker · A caller works in steps on its own versions of a passage. The musician edits the main project meanwhile, chooses single changes and approves them. Two parts share the work:

- The [project core](../../crates/project-core/src/work.rs) knows the music. It keeps the versions, splits a stage into changes, finds what a change builds on, repeats a selection and publishes through the one `submit`.
- The [studio](../../crates/ai-studio/src/studio.rs), an application service around it, knows the run. It holds the rights, limits, deadline, jobs and the record of requests.

See the [AI1 evidence](../compatibility/ai1-bounded-work.md) for the tests, the measurements and the limits.

```mermaid
flowchart TB
    start[Musician starts a run with rights, limits and a deadline] --> base[The grant keeps the current snapshot as the base]
    base --> ask[Caller asks with the key of its run]
    ask --> active{Run active, key current, right held?}
    active -->|No| refuse[Refuse and charge nothing]
    active -->|Yes| known{Known operation of this run?}
    known -->|Identical| prior[Return the first reply]
    known -->|Changed| refuse
    known -->|New| covered{Version in the named state, limits cover all of it?}
    covered -->|No| refuse
    covered -->|Yes| stage[Charge it, then stage the batch on the version]
    stage --> split[Split it into changes with their prerequisites]
    split -->|Another iteration| ask
    split --> choose[Musician or caller selects changes]
    choose --> fresh{Prerequisites chosen, facts unchanged since the base?}
    fresh -->|No| stays[Refuse. The version stays to look at]
    fresh -->|Yes| proposal[Repeat exactly these on the current project as a proposal]
    proposal --> review[Musician reviews the exact result]
    review --> approve[Musician approves]
    approve --> recheck{Required rights still held, review valid, facts fresh, audition current?}
    recheck -->|No| unchanged[Reject without mutation]
    recheck -->|Yes| commit[One transaction and one Undo step]
    ending[Cancel or deadline] --> closed[Revoke the grant and stop its jobs]
    closed --> unchanged
```

**Isolation.** A work version starts from the snapshot its grant was issued on. It shares every unchanged part of it. A stage goes through the same draft, rules and validation as an edit, and takes new identities from the same record. It changes neither the project nor its revision or history. Two versions and a manual edit never share an identity.

**Changes.** The service cuts a stage into the shortest runs of commands that leave valid music. Usually that is one command. Moving both ends of a tie is one change, because either half alone would break the tie. A change names every entity by its identity, also where the stage used the index of an earlier command. Leaving a change out therefore never points another at the wrong note. Each change lists the earlier changes it builds on: those that altered the same span of a voice, or an instrument, grid, form, marking, tempo or clip that it used, or the parts of the score with their staves and voices. A copy fills the voices it finds, so it builds on the change that deleted a part or a staff before it. A change of several commands builds on every earlier change in the measures it touches, because one of its commands can leave a note as an earlier change made it.

**Selection.** A selection brings every prerequisite or is refused with the missing ones named. Nothing is added silently. It is compared with the facts its changes read, at the base and not at the moment of the selection. A gap the musician filled stays filled for this comparison after Undo. If the facts hold, the changes run again on the current project with the identities the version showed. Two checks stand under these rules, for a dependency that no rule records: each change has to give the results it gave in the version, and together they may write only facts that they wrote there. The result is an ordinary proposal. No review or audition of a larger version carries over.

**Rights and disclosure.** Reading, editing, changing the sound, proposing and rendering are separate rights. Before any command of a stage runs, everything the commands name is compared with the grant. A command naming a hidden note gets the same refusal as one naming a missing note. A refusal can still reveal that some condition changed. See the [limits of disclosure](../compatibility/ai1-bounded-work.md#boundaries-of-support). A failure that could name hidden music is answered with `Withheld`. Stale work is explained to its holder only by changed facts that the grant shows. A grant covers what its targets named when it was issued: a pass that the granted snapshot plays still counts after a version has changed the form. Narrowing a grant revokes its reviews. Selection, audition and approval require the rights for the chosen commands, including permission to read the source of a copy. A fresh review cannot restore a withdrawn right.

**Limits.** A request is charged in full before it runs. A failed, stopped or cancelled request stays charged. An identical retry returns the first reply and costs nothing. The record of a run thereby differs from the receipts of the project: a request that the project rejects binds nothing and can be corrected under the same operation identity, while a run keeps a charged failure and returns it again, so a corrected request of a run needs a new operation identity. No request has a field for a right, a limit or a deadline.

**Endings.** Every call that can change something reads the clock first. At the deadline, or when the musician cancels, the run's grant is revoked and its jobs are stopped in the same call. After that, no request, delivery or approval of its work succeeds on any path. What was published keeps its receipt and its Undo step. The versions stay available for inspection until the session closes. Dropping the studio signals any remaining render workers to stop.

AI2 adds editable arrangement parts. AI3 replaces the mock sound with qualified plugin operations on a separate instance. M0.4 and B1 keep desktop review as their boundary. AI1–AI4 extend the M1 target under [ADR 0004](../adr/0004-ai-studio.md), with the [local evaluation loop](07-ai-and-mcp.md) and its negative tests specified in the studio plan.
