# Project persistence and take recovery

[Architecture](README.md) · [Storage plan](../plan/project-and-mcp.md#p1)

## Recoverable changes and explicit Save

**Proposed** · D-07 leaves the save model open. This explicit Save variant keeps P1’s accepted single-writer and atomic receipt requirements.

```mermaid
flowchart TB
    open[Acquire stable writer lock] --> load[Check generation]
    load --> recover[Restore changes and receipts]
    recover --> working[Recoverable working history]
    working --> change[Change and receipt]
    change --> atomic[One recoverable commit]
    atomic --> synced{Sync confirmed?}
    synced -->|Yes| ack[Durable transaction reply]
    ack --> working
    synced -->|No| stop[Stop writes and durable replies]
    working --> save[Explicit Save]
    save --> files[Flush files and metadata]
    files --> manifest[Atomically publish generation]
    manifest --> published{Published?}
    published -->|Yes| saved[Explicit save confirmed]
    saved --> working
    published -->|No| previous[Keep prior generation]
    previous --> stop
    stop --> destination[Offer Save As]
```

Recovery applies recorded resulting changes without rerunning historical command code. Reopening must recover the old or the complete new state across each publication boundary. Unsupported major formats and invalid references fail without overwriting the project. Finalized source media remains immutable and generated caches are disposable. P2 separately records plugin-state freshness.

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
