# AI studio operator and desktop approval

[Architecture](README.md) · [MCP delivery plan](../plan/project-and-mcp.md#b1) · [AI studio decision](../adr/0004-ai-studio.md) · [AI studio plan](../plan/ai-studio.md)

## Local score review

**Implemented** for [one refret on a scratch tab](../compatibility/b1-local-refret.md). The session lends a caller access to one note from a fixed revision. Only the trusted Rust `Host` can approve a reviewed work selection. The caller releases its borrow between operations so manual edits can proceed. Both paths use the same Rust command service.

```mermaid
sequenceDiagram
    participant C as Scripted caller
    participant H as Desktop session
    participant S as Scratch command service
    H->>S: Grant one played occurrence
    C->>H: Offer a new fret for the authorized note
    H->>S: Stage and select one change
    S-->>H: Immutable proposal
    H-->>C: Opaque choice
    H->>S: Review the score change
    S-->>H: Review identity
    H->>S: Explicit approval at the current revision
    S-->>H: One transaction or a refusal
    C->>H: Request status under the same live grant
    H-->>C: Open, discarded or approved
```

The [session tests](../../apps/desktop/session/tests/local_proposals.rs) exercise this path directly. The external adapters, user-facing permission controls and reconnect flows below still require implementation and qualification.

## Two interaction paths, one authority

The proposed studio operator accepts typed requests through an external GPT/MCP host or the in-app assistant. Optional voice produces intent through the same command path. Both adapters share Rust authorization, validation, execution gates and history. Neither adapter can grant itself access, approve a candidate or bypass a busy native worker. Offline manual work remains available.

The permission labels below are proposed user controls. Each grant still names its project, data, operations, ranges, destination where relevant and expiry. Session is separately delegated and never follows automatically from Engineer.

| Label | Allowed work after an explicit scoped grant |
|---|---|
| Assistant | Read the authorized context. Audio and processed measurements need their own data grants. |
| Copilot | Read and propose reviewable edits. The desktop commits the chosen candidate. |
| Engineer | Run bounded iterations on isolated candidate versions using allowed edits, qualified plugin operations and local jobs. Main-project acceptance stays in the desktop. |
| Session | Perform only the explicitly delegated transport and capture actions within a time-limited capability. Name arm, record and stop actions and the safe expiry policy. |

M0.4 and B1 establish review and commit. B2 adds explicitly granted finalized dry-source access. The M1 extension starts with AI1, isolated versions, limits and selective approval. It is [implemented in memory](../compatibility/ai1-bounded-work.md) for a scripted caller, without an adapter. AI2 editable arrangement, AI3 qualified VST3 edits on separate instances and AI4 local render and revision are proposed. AI5 qualifies actual GPT/MCP hosts and integrated adapters, with separate audio-model evidence. AI6 adds Session control. AI7–AI10 extend production edits, mix, master, export, voice and longer jobs. [AI11–AI12](18-practice.md) add teaching from takes and a separate temporary practice grant. [AI13](../plan/tone.md) adds reference sounds on existing guitar and keyboard plugins. See the [delivery order](../development.md#ai-studio-delivery) and [studio tests](../plan/ai-studio.md). No current vendor host or model capability is assumed.

## Scoped access to one project

**Accepted** · B1 and B2 bind each bridge attachment to one desktop and project lineage, with separate grants for score reads, proposals and selected dry-source access.

```mermaid
flowchart TB
    agent[External MCP client] --> bridge[Stdio bridge]
    bridge --> paired[Authenticated local attachment]
    paired --> gate{Authorized?}
    desktop[Desktop grant controls] --> gate
    gate -->|No| deny[Deny access]
    gate -->|Yes| capability{Capability?}
    capability -->|Score read| score[Bounded score view]
    capability -->|Proposal| proposal[Candidate and diff]
    capability -->|Dry-source access| dry[Final dry selection]
    dry --> evidence[Analysis or dry audio]
    score --> delivery{Still authorized?}
    proposal --> delivery
    evidence --> delivery
    delivery -->|Yes| output[Reply to client]
    delivery -->|No| refuse[Withhold result]
```

Within B1 and B2, full mixes, processed stems, plugin state and their derivatives stay local. Text is separately opt-in. Closing the project never selects another project for the client. A client has no self-approval tool. AI1's [delegation](06-command-system.md#bounded-work-on-isolated-versions) permits isolated iterations only, and its caller handle has no call that approves. AI5's separate [disclosure contract](16-security-boundaries.md) is required before processed audio or metrics can reach a model destination.

## Listen, measure and improve locally

**Proposed** · AI4 runs bounded local evaluation over an AI1 candidate and AI3 sound state. The musician hears level-matched A/B auditions in the desktop. Processed evidence stays inside local jobs and desktop review unless a separate AI5 delivery is granted.

```mermaid
flowchart TB
    version[Immutable candidate and acknowledged sound identity] --> gate{Stopped and exclusive render available?}
    gate -->|No| busy[Return busy without transport change]
    gate -->|Yes| render[Render locally on separate trial instance]
    render --> evidence[Measure with declared units and windows]
    evidence --> compare[Compare against bounded local objectives]
    compare --> result{Objectives met or budget exhausted?}
    result -->|No| revise[Allowed edit through Rust service]
    revise --> version
    result -->|Yes| audition[Prepare level-matched A/B against base]
    audition --> review[Musician listens and reviews the diff]
    review --> choose[Select whole version or subset]
    choose --> subset{Changed selection?}
    subset -->|Yes| fresh[Validate new diff and refresh audition]
    fresh --> commit[Review exact selection and commit once]
    subset -->|No| commit
    cancel[Job cancellation or grant revocation] --> cleanup[Release trial resources and preserve main]
```

Measurements identify algorithm, version, units, channels, windows and tolerances. The local evaluator uses measured results to choose its next allowed revision against authorized objectives without disclosing them to a model adapter. External revision requests use only granted context. Missing plugins, failed measurements and nondeterministic output remain visible. A sound change invalidates earlier comparison evidence. Rendering during playback or capture returns busy. No iteration silently stops a take.

B2 can test dry excerpts early. AI5 requires actual model listening and revision. A qualified delivery path must demonstrate what the exact host and model received using synthetic hidden listening cases. Audio forwarding, model hearing and transcription need separate evidence. Unsupported audio leaves scoped score and measurement capabilities available only under their own grants. The [security map](16-security-boundaries.md) defines processed-result provenance and delivery checks for both adapters.

## Compare A and B, approve once, recover a lost reply

**Accepted** · The desktop approves the reviewed candidate directly, while retries return the original result without another edit.

```mermaid
sequenceDiagram
    participant A as Agent
    participant B as Bridge
    participant D as Desktop
    participant R as Rust service
    A->>B: Propose A and B at one base
    B->>R: Check scope and build candidates
    R-->>D: Diffs and recorded dependencies
    D->>D: Compare local A and B auditions
    D->>R: Approve A with reviewed identity
    R->>R: Revalidate scope and dependencies
    R->>R: Commit A once with one undo step
    A->>B: Request proposal status
    B->>R: Query A
    R--xB: Committed status reply lost
    A->>B: Reconnect to the same lineage
    B->>R: Recheck authorization and prior result
    R-->>B: Original transaction and receipt
    B-->>A: Same committed result
    D->>R: Attempt to approve B at the old base
    R-->>D: Reject stale B and require refresh
    opt Undo A while its history head matches
        D->>R: Undo A
        R-->>D: Restored content at a newer revision
    end
```

The proposal is single-use even with a new transport request ID. Duplicate detection precedes stale-base rejection after authorization is checked. Changed arguments under an existing operation ID fail. P1 persists the change and receipt together. A lost process epoch or unrelated lineage without a valid receipt returns an unknown outcome and never triggers automatic replay. Undo retains the receipt. An edit to one repeated source note affects all occurrences and cannot widen a one-pass grant.

AI6 authorizes arm, record or stop only through a separate time-limited Session capability naming the inputs, tracks, actions and local recording bound. A recording capability explicitly includes safe stop and finalization of that take on expiry or revocation. Analysis or other job cancellation and MCP/model-client loss do not implicitly stop capture. The local recording bound still applies. The desktop retains visible controls and can stop the take or revoke the delegation. Lost desktop control follows the recorder's separately tested bounded finalization policy.
