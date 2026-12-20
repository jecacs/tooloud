# Command validation and history

[Architecture](README.md) · [M0 command plan](../plan/core.md#m03) · [AI studio decision](../adr/0004-ai-studio.md) · [AI studio plan](../plan/ai-studio.md)

## Atomic edits and reversible history

**Implemented** for M0.3 · The [`CommandService`](../../crates/project-core/src/service.rs) is the one in-memory command path, with immutable snapshots and session history. See the [M0.3 evidence](../compatibility/m0.3-command-history.md). M0.4 routes approved proposals through that same path. [ADR 0005](../adr/0005-project-history.md) defines how session history relates to saved versions and recovery.

```mermaid
flowchart TB
    manual[Manual edit] --> entry[Rust command service]
    approved[Desktop-approved proposal] --> entry
    entry --> scope{Project and session match?}
    scope -->|No| reject[Reject without mutation]
    scope -->|Yes| receipt{Known operation ID?}
    receipt -->|Identical request| prior[Return prior result without changes]
    receipt -->|Changed request| reject
    receipt -->|New| version{Expected revision matches?}
    version -->|No| reject
    version -->|Yes| kind{New edit or history?}
    kind -->|New edit| candidate[Apply commands to one candidate. Raw IDs reach only entities present at batch entry and still there]
    candidate --> validate[Validate the complete batch]
    validate --> valid{Required checks pass?}
    valid -->|No| reject
    valid -->|Yes| changed{Musical state changed?}
    changed -->|No| unchanged[Keep revision and both stacks]
    changed -->|Yes| commit[Serialized precondition recheck]
    kind -->|Undo or redo| head{Expected history head?}
    head -->|No| reject
    head -->|Yes| restore[Restore content with stable IDs]
    restore --> commit
    commit --> current{Preconditions still hold?}
    current -->|No| reject
    current -->|Yes| publish[Publish one newer revision]
    publish --> history[Update stacks and receipt in the same commit]
    history --> result[Transaction and affected region]
```

The serialized commit includes the revision, history and operation result. In M0.3 one `submit(&mut self, request)` call performs every check, builds and validates the candidate and then commits in a step that cannot fail, so the precondition check and the publication cannot be separated. An identical retry after Undo returns the original receipt without reapplying the edit. The expected revision is the expected history head for Undo and Redo. Repeated delivery of either action cannot move the stack twice. A new session starts with empty stacks. [Saved versions and recovery](13-storage-and-recovery.md) have separate lifetimes.

Structural errors reject the whole batch. Each command is checked as it applies to the evolving candidate, so a command that cannot apply is named by its index with the entities involved, and the whole candidate is validated before publication. A refusal that only the whole candidate shows, the conflict budget or a broken playability promise, names no single command. A raw identity reaches only an entity of the snapshot the batch started from. A new event is named by the command that inserted it. A valid but unplayable fingering, or two notes on one string at once, remains representable with diagnostics unless the batch promises a playable result. A refused promise returns the findings with every note they name, located in the rejected candidate with the commands that made it. An event holds at most 128 notes, and a project at most 4,096 pairs of notes sharing a string at once. Past either limit the batch is refused, never accepted on an incomplete check. Commit rechecks project identity, authorization and dependencies. M0.3 has no authorization and treats the whole document as the dependency of every request, so any newer revision makes a new request stale. Rejection preserves the document, revision and both history stacks. A fresh edit after undo clears redo. Selections and layout remain outside history, and discarded IDs are never reused for unrelated objects.

## Musical validity and audition freshness

**Accepted** · M0.4 tracks musical dependencies separately from the evidence used to approve a local audition.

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

Rust records the actual read and write sets. Client hints carry no authority. Musical dependencies include notes, empty ranges, measure order, repeats, tuning, ties and tempo. Audition evidence also binds the take, graph, mix, plugin-state and render revisions. An unrelated piano annotation can preserve a guitar proposal. A drum fader change can invalidate its full-mix audition. Undo advances versions even when it restores identical content.

## Bounded work on isolated versions

**Proposed** · AI1 lets an Engineer delegation derive immutable candidate versions through the same Rust service. Iteration never publishes to the main project or advances its history.

```mermaid
flowchart TB
    grant[Desktop-scoped Engineer delegation] --> freeze[Freeze base and source identities]
    freeze --> gate{Scope and budgets valid?}
    gate -->|No| halt[Stop job and retain completed evidence]
    gate -->|Yes| command[Validate candidate command in Rust]
    command --> next[Publish next immutable candidate version]
    next --> evaluate[Run allowed evaluation]
    evaluate --> again{Another iteration needed?}
    again -->|Yes| gate
    again -->|No| choose[Desktop selects a version]
    cancel[Cancel or revoke] --> halt
    choose --> subset{Keep a selected subset?}
    subset -->|Yes| rebuilt[Build a new candidate and dependencies]
    subset -->|No| review[Review exact candidate and evidence]
    rebuilt --> refresh[Validate and refresh affected auditions]
    refresh --> review
    review --> approve[Direct desktop approval]
    approve --> recheck{Current grant, base and dependencies valid?}
    recheck -->|No| refuse[Reject without main mutation]
    recheck -->|Yes| commit[One commit and undo step in main history]
```

The delegation names project lineage, base, allowed operations, ranges and resources. Bound elapsed time, iteration count, model usage or cost, render duration and retained output. Recheck authorization and remaining budgets at each step. An adapter cannot extend a grant. Cancellation stops only that job, releases its resources under bounded cleanup and cannot undo a completed main commit or implicitly stop capture.

Candidate versions retain command provenance, dependencies and acknowledged sound identities. They are isolated Rust project values with immutable source references, not a second editable native session. AI2 adds editable arrangement parts. AI3 applies only qualified plugin operations to a separate instance and records acknowledged state for the next version. The live instance and original media remain untouched.

Selecting a subset creates a new proposal identity and digest. Recompute dependencies, validate the complete result and refresh affected render evidence before review. No approval or audition transfers automatically from the larger version. Main-project edits can make a candidate stale. Use the existing serialized commit and single-use receipt rules rather than replaying a trial's internal steps into main history.

M0.4 and B1 keep desktop review as their boundary. AI1–AI4 extend the M1 target under [ADR 0004](../adr/0004-ai-studio.md), with the [local evaluation loop](07-ai-and-mcp.md) and its negative tests specified in the studio plan.
