# Project persistence and take recovery

[Architecture](README.md) · [Storage plan](../plan/project-and-mcp.md#p1) · [History decision](../adr/0005-project-history.md)

## Session history and saved versions

**Accepted** · [D-07](../adr/0005-project-history.md) separates session Undo/Redo, permanent saved versions and crash recovery. The diagrams describe the planned contract, not verified persistence.

```mermaid
flowchart TB
    open[Open saved version or recovered work] --> session[Empty Undo and Redo]
    session --> working[Working revision]
    working --> change[Edit, Undo or Redo]
    change --> newer[Publish newer working revision]
    newer --> working
    working --> save[Explicit Save]
    save --> files[Flush files and metadata]
    files --> manifest[Atomically publish saved version]
    manifest --> published{Published?}
    published -->|Yes| saved[Retain immutable saved version]
    saved --> keep[Keep Undo and Redo]
    keep --> working
    saved --> compare[Read a bounded score diff through the attached writer]
    saved -.-> audition[Planned A6 audition]
    saved -.-> restore[Planned desktop restore as one undoable change]
    restore --> newer
    published -->|No| previous[Keep prior generation]
    previous --> stop[Stop writes and durable replies]
    stop --> destination[Offer Save As]
```

Undo and Redo belong to the current session in the one Rust command service. Save clears neither stack, including Save after Undo. Normal reopen and recovery each start with both stacks empty. M0.3 established the in-memory service. The [P1a writer](../compatibility/p1-saved-score.md) uses provisional SQLite storage for supported scores. P1 still owns the durable format and keeps the executable Undo/Redo stack in memory.

Every confirmed explicit Save retains a permanent immutable version of the snapshot that finished saving. Newer edits remain unsaved. Restoring a version is one undoable change through the common command service at a newer working revision and preserves all saved versions. A later explicit Save retains the restored work as another saved version. [Desktop review](../compatibility/saved-version-review.md) compares bounded score-only pairs. Restoring from the desktop remains planned. Comparable sound audition depends on P2's qualified document, media, mix and plugin-state evidence and [A6](../plan/audio.md#a6) rendering. Missing or stale sound evidence remains visible and cannot establish equivalent sound.

## Recoverable changes and close

**Accepted** · One writer commits each resulting change with its durable receipt. Recovery preserves durably acknowledged work separately from explicit saved versions.

```mermaid
flowchart TB
    open[Acquire stable writer lock] --> load[Check generation and dispositions]
    load --> working[Working revision]
    working --> change[Change and receipt]
    change --> atomic[One recoverable commit]
    atomic --> synced{Sync confirmed?}
    synced -->|Yes| ack[Durable transaction reply]
    ack --> working
    synced -->|No| stop[Stop writes and durable replies]
    stop --> destination[Offer Save As]
    ack --> crash[Interruption before explicit Save]
    crash --> offer[Offer separate recovery]
    offer --> recovered[Recovered work with empty Undo and Redo]
    working --> close{Close choice}
    close -->|Save| save[Close after confirmed explicit Save]
    close -->|Discard| discard[Record discard before closing]
    close -->|Cancel| working
```

Recovery applies recorded resulting changes without rerunning historical command code. It never silently creates a saved version or overwrites the original project. Record an explicit Discard disposition before closing so discarded recovery work is not offered again. Preserve durable receipts and original media. Cancel keeps the working revision, session and both stacks unchanged. An unsaved project's interrupted work is also recoverable until explicitly discarded.

Reopening must recover the old or the complete new state across each publication boundary. Unsupported major formats and invalid references fail without overwriting the project. Finalized source media remains immutable and generated caches are disposable. Recovery produces a separate file and never deletes originals. P2 separately records plugin-state freshness. These paths share one writer and one command service.

The storage backend remains **Open** pending the comparison of local SQLite WAL/FULL with a compact change journal. The diagram describes intended behavior. Power-loss protection remains unproven. Filesystem-specific results and the G3 qualification gate remain required.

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
