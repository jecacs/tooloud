# Project persistence and take recovery

[Architecture](README.md) · [Storage plan](../plan/project-and-mcp.md#p1) · [History decision](../adr/0005-project-history.md)

## Session history and saved versions

**Implemented for supported managed scores** · [D-07](../adr/0005-project-history.md) separates session Undo/Redo, permanent saved versions and crash recovery. The desktop uses one attached writer for the working score and its saved versions.

```mermaid
flowchart TB
    open[Open saved version or recovered work] --> session[Empty Undo and Redo]
    session --> working[Working revision]
    working --> change[Edit, Undo or Redo]
    change --> newer[Publish newer working revision]
    newer --> working
    working --> save[Explicit Save]
    save --> commit[Commit the snapshot and saved version]
    commit --> published{Confirmed?}
    published -->|Yes| saved[Retain immutable saved version]
    saved --> keep[Keep Undo and Redo]
    keep --> working
    saved --> compare[Read a bounded score diff through the attached writer]
    saved -.-> audition[Planned A6 audition]
    saved --> review[Review one Save for Restore]
    review -->|Cancel| working
    review -->|Confirm| same{Same working content?}
    same -->|Yes| working
    same -->|No| step[Apply Restore as one Undo step]
    step --> newer
    published -->|Definite refusal| working
    published -->|Uncertain| fence[Keep last confirmed state visible and fence writes]
```

Undo and Redo belong to the current session in the one Rust command service. Save clears neither stack, including Save after Undo. Normal reopen and recovery each start with both stacks empty. M0.3 established the in-memory service. The [P1a writer](../compatibility/p1-saved-score.md) uses provisional SQLite storage for supported scores. P1 still owns the durable format and keeps the executable Undo/Redo stack in memory.

Every confirmed explicit Save retains a permanent immutable version of the snapshot that finished saving. Newer edits remain unsaved. The desktop reads bounded score-only pairs through the [attached writer](../compatibility/saved-version-review.md) for Compare. [Restore](../compatibility/restore-save.md) reviews one selected Save and requires confirmation before applying it. If the restored score differs from the working score, the common command service publishes one Undo step at a newer revision. Identical content preserves revision and history. Cancel before applying to keep the current working score. Restore preserves every existing saved version. A later explicit Save keeps the restored work as another saved version. Comparable sound audition depends on P2's qualified document, media, mix and plugin-state evidence and [A6](../plan/audio.md#a6) rendering. Missing or stale sound evidence cannot establish equivalent sound.

## Recoverable changes and close

**Implemented for supported managed scores** · One writer commits each resulting change with its durable receipt. Recovery preserves verified working state separately from explicit saved versions.

```mermaid
flowchart TB
    open[Acquire stable writer lock] --> load[Check generation and dispositions]
    load --> working[Working revision]
    working --> change[Change and receipt]
    change --> atomic[One recoverable commit]
    atomic --> synced{Sync confirmed?}
    synced -->|Yes| ack[Durable transaction reply]
    ack --> working
    synced -->|Uncertain| stop[Keep last confirmed state visible and fence writes]
    synced -->|Definite refusal| working
    stop --> leave[Leave for recovery]
    ack --> crash[Interruption before explicit Save]
    leave --> reopen[Reopen and verify custody and available state]
    crash --> reopen
    reopen -->|Verified working state| offer[Offer separate recovery]
    offer --> recovered[Recovered work with empty Undo and Redo]
    working --> close{Close choice}
    close -->|Save| save[Close after confirmed explicit Save]
    close -->|Discard| discard[Record discard before closing]
    close -->|Cancel| working
```

The attached writer checks the available state again on reopen. A last confirmed view can remain visible after an uncertain result even when the working state cannot be recovered. An explicit Discard records a disposition before closing so the discarded changes stay out of subsequent recovery offers. Cancel keeps the working revision, session and both stacks. Scratch work that has never been adopted has no durable recovery.

The [supported writer](../compatibility/p1-saved-score.md) uses SQLite WAL with `synchronous=FULL` for the working score, receipts and saved versions. Recovery reads committed resulting state without rerunning historical command code or creating an explicit Save. Unsupported formats and invalid references fail without replacing the available state. The separate [take fixture](#a5a-test-store) handles recovered WAV files and original media. P2 owns plugin-state freshness. Broader backend comparisons, physical power-loss protection, filesystem qualification and G3 remain open.

## Closed takes, attachment receipts and undo

**Accepted** · Recovery reconciles every durable take registration, including closed but unattached takes and captures from unsaved projects.

```mermaid
flowchart TB
    scan[Scan all registrations] --> owner{Writer active?}
    owner -->|Yes| wait[Wait for release]
    owner -->|No| identity{Identity valid?}
    identity -->|No| quarantine[Quarantine mismatch]
    identity -->|Yes| validate[Validate media or journal]
    validate --> frames{Frames verified?}
    frames -->|No| report[Report damage]
    frames -->|Yes| media[Keep verified audio]
    media --> disposition{Decision exists?}
    disposition -->|Yes| honor[Keep prior decision]
    disposition -->|No| offer[Offer pending take]
    offer --> choice{Musician chooses}
    choice -->|Attach| attach[Atomic attachment and receipt]
    choice -->|Leave unplaced| unplaced[Mark unplaced]
    attach -->|If undone| undo[Undo attachment]
    undo --> unplaced
    attach --> retained[Retain source and receipt]
    unplaced --> retained
    honor --> retained
```

Registration is durable before input is admitted. Take ID, project lineage and source identity connect capture to project dispositions. A crash after closure but before attachment leaves an offer to reconcile. A crash after the attachment commit returns its existing receipt. Undo preserves an unplaced disposition so reopening cannot silently reinsert the clip. Recovery never repairs an actively owned take or deletes original media.

### A5a test store

The [standalone capture crate and commands](../../crates/capture/README.md) exercise the [writer](10-recording-pipeline.md#a5a-writer) and this reconciliation boundary on generated data. The [evidence](../compatibility/a5a-checked-writer.md) covers process exit and injected I/O failures. P1 still owns project storage. The fixture confirms a canonical registration and a separate source reservation before admitting input. An independently verified reservation can keep source IDs unique when a peer's registration is damaged. An indeterminate peer source prevents a new registration, while the scanner continues to return individual take results.

Under the same exclusive lock, scan every registration regardless of closure. Validate identity, ordered ranges and file contents, then re-establish synchronization of surviving publications before confirming them. A staged record alone cannot advance the generation. A visible record whose publication was never acknowledged needs this reconciliation too. Progress after a verified terminal record is damage, and the terminal remains part of the verified prefix. With no verified frames the scanner reports that outcome explicitly.

The scanner preserves originals and can publish a distinct recovered WAV for individually verified Audio ranges. A positively missing or damaged payload becomes an explicit gap only when its record and extent are structurally verified. The missing Audio ordinals remain attributable separately from device gaps. A previously derived full file must independently verify against the complete closed journal before it can restore a recorded range. Record and identity failures still keep recovery within the verified structural prefix. Legacy placement receipts retain their prefix-based verification. First publication requires room for the staging directory and the linked WAV to coexist after an interruption. If two links survive, the other link must be the same take's staged WAV. A scan can reuse existing verified media at the directory limit. For an undecided take with verified originals and a damaged derived WAV, the scanner can publish or reuse a verified alternate sibling while preserving the damaged file. A decision pins the exact name and selected ranges it accepted. Extended selection and the complete decision observation must fit the existing record limit before a pending offer or a new derived file can be published. Pending and extended recovery require an original segment to have a single link, and range reads recheck the original file identity and link count. The checked staging link of a derived WAV is governed by its own publication rule.

An offer names this generation, source and recovered file. Recheck it under custody at decision time. One record commits attachment, explicit unplacement or discard together with its receipt. Undo adds a newer unplaced disposition. Each generation has reserved room for its record and staging names. A new operation needs a readable decision namespace across the lineage. Returning the previous receipt on an exact retry leaves the newer state intact. This fixture has no session history or saved-version writer.
