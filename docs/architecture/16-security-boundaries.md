# Trust boundaries and authorized audio

[Architecture](README.md) · [Agent and audio boundaries](../plan/project-and-mcp.md#b2) · [AI studio decision](../adr/0004-ai-studio.md) · [AI studio plan](../plan/ai-studio.md)

## Authority across clients, imports and native code

**Proposed** · The accepted desktop authorization and Rust mutation boundary applies equally to external and in-app studio adapters. Content, models and native execution cannot approve edits or grant capabilities.

```mermaid
flowchart TB
    client[External GPT or MCP host] --> attachment[Paired bridge]
    inapp[In-app AI and optional voice] --> gate[Shared authorization and execution gates]
    musician[Musician] --> grants[Desktop grant controls]
    grants --> gate
    attachment --> gate
    content[Score file] --> importer[Import job]
    subgraph authority[Desktop authority]
        gate --> candidate[Isolated candidate versions]
        candidate --> approval[Review]
        musician --> approval
        approval --> commands[Rust commands]
        importer -->|Candidate| approval
    end
    commands --> plan[Plan]
    subgraph native[Native execution]
        plan --> host[JUCE host]
        host --> plugin[VST3 instance]
        plugin -->|Output| host
    end
```

Filenames, score text, model output, voice transcripts and imported metadata are data, never authorization. Permission labels do not imply access to unselected tracks, provider destinations or transport actions. Engineer grants permit isolated work within their budgets. AI1 [enforces](../compatibility/ai1-bounded-work.md) their rights, limits and expiry in memory for a scripted caller. The service withholds reasons that could name hidden music. Acceptance, refusal and changes in status can still reveal facts about unlisted material. See the [specific limits of AI1](../compatibility/ai1-bounded-work.md#boundaries-of-support) before extending this contract to a remote client. Session arm, record and stop require a separate time-limited capability. A recording capability includes a local bound and safe stop and finalization of its take on expiry or revocation. Analysis cancellation and MCP/model-client loss grant no implicit stop authority. No adapter can self-grant, widen scope or approve its own candidate.

The recorder retains custody of active capture files until it finalizes or relinquishes them. Process isolation limits faults but does not sandbox a native plugin running with the same user's permissions. Installing such a plugin still requires an explicit trust decision. Credentials, private paths, media and plugin blobs stay out of public logs and archives.

## Crop dry sources before any processing

**Accepted** · B2 releases only authorized finalized dry-source regions and channels, including every measurement, image and cached derivative.

```mermaid
flowchart TB
    request[Requested dry range and channels] --> grant{Access granted?}
    grant -->|No| deny[Deny delivery]
    grant -->|Yes| cache{Cache hit?}
    cache -->|No| crop[Crop to the granted region first]
    crop --> context{Needs context?}
    context -->|No| process[Process scoped buffer]
    context -->|Yes| padding{Padding works?}
    padding -->|No| deny
    padding -->|Yes| process
    process --> store[Cache with provenance]
    store --> delivery{Still granted?}
    cache -->|Yes| delivery
    delivery -->|No| deny
    delivery -->|Yes| output[Authorized result]
    wet[Wet audio and its derivatives] --> local[Local audition only]
```

Filtering, resampling, normalization, peak aggregation and image generation all consume the cropped buffer. Outside samples are padded locally or the job is refused. Cache identity includes snapshot, settings, initialization and authorized history. Recheck grants on cache hits and test private markers immediately outside both edges. Full mixes, processed stems and plugin-state derivatives never inherit a dry-source grant. Exclusive rendering during playback or capture returns busy and cannot silently stop a take.

## Explicit processed-result disclosure

**Proposed** · AI5 can release processed audio and its derivatives only through a separate scoped grant to an identified destination, after qualification. B2 remains limited to granted finalized dry sources.

```mermaid
flowchart TB
    request[Processed audio, metric, image or cached result] --> grant{Separate destination and data grant?}
    grant -->|No| deny[Withhold result and keep local]
    grant -->|Yes| identity[Bind project, candidate, render and destination]
    identity --> history{All contributing data and history verified?}
    history -->|No or unknown| deny
    history -->|Yes| routes{Effects, routes and state history within scope?}
    routes -->|No or unknown| deny
    routes -->|Yes| qualified{Exact adapter, host and model path qualified?}
    qualified -->|No| deny
    qualified -->|Yes| output[Build bounded disclosed result]
    output --> delivery{Grant and destination still valid?}
    delivery -->|No| deny
    delivery -->|Yes| release[Deliver only permitted artifact]
    blobs[Opaque plugin blobs and live input] --> deny
```

The grant binds project lineage, recipient adapter and host or provider/model, data category, source ranges and channels, permitted output, expiry and limits. It is separate from edit authority and local audition. A changed destination requires renewed authorization. Model access from an in-app assistant crosses this boundary too. Processed metrics and images are denied by default just like processed audio.

Provenance includes every contributing source, route, send, return, sidechain, bus and effect, with initialization, preroll, tails and relevant state history. Every contributing range and datum must be within the grant. Cropping a wet result cannot prove that material outside the selection is absent. If the history or effect state cannot be verified, fail closed. Opaque plugin state remains local even when its influence has been verified for an allowed render. Live input is never released.

Recheck grant scope and revocation when starting, reading cached evidence and delivering. Cache identities include the full sound snapshot, settings, initialization and authorized contributing history. Keep a safe status response when delivery is denied. Qualify actual GPT/MCP hosts and integrated adapters separately, recording exact versions and observed forwarding. Use synthetic hidden listening tests before claiming model hearing. Text interoperability, audio delivery, hearing and transcription remain distinct claims.
