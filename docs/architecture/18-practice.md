# Practice and music lessons

[Architecture](README.md) · [Lesson contract](../adr/0004-ai-studio.md#music-lessons) · [Lesson tests](../plan/practice.md) · [Studio delivery](../development.md#ai-studio-delivery)

## Listen, explain and try again

**Proposed** · AI11 can teach from an existing take. AI12 adds hands-free practice without saving a recording. The target is a change the musician can hear and reproduce.

```mermaid
flowchart TB
    Goal[Student selects a skill and passage] --> Source{Which attempt?}
    Source -->|AI11| Take[Granted finalized take]
    Source -->|AI12| Live[Explicit temporary input session]
    Take --> Observe[Measure timing, notes or dynamics locally]
    Live --> Observe
    Observe --> Align[Check latency, alignment, gaps and confidence]
    Align --> Trust{Enough evidence?}
    Trust -->|No| Ask[Explain uncertainty and request a clearer phrase]
    Ask --> Source
    Trust -->|Yes| Feedback[Mark a bar or timestamp and give one cue]
    Feedback --> Exercise[Demonstrate a playable exercise at a chosen tempo]
    Exercise --> Retry[Student plays again]
    Retry --> Check[Measure again under comparable conditions]
    Check --> Result{Skill demonstrated?}
    Result -->|Yes| Progress[Show the difference and advance]
    Result -->|No or unclear| Adapt[Slow down, isolate a beat or change the explanation]
    Adapt --> Exercise
```

An expected event comes from the chosen occurrence or exercise. Without a score, the teacher can compare repeated rhythms or dynamics against a stated goal. Preserve uncertainty when the performance might be expressive or the input ambiguous. Hearing a pitch alone cannot prove which guitar string or finger produced it. The teacher can demonstrate a fingering and let the student confirm it.

## Live feedback without a saved take

**Proposed** · Live practice and capture are independent permissions. Both are off until requested. A recording takes priority over any practice observer.

```mermaid
flowchart TB
    Grant[Local practice grant] --> Input[Selected input and device epoch]
    Input --> Handoff[Bounded device handoff]
    Handoff -->|Only if separately recording| Writer[Dry recording path first]
    Handoff -->|When safe| Ring[Volatile practice queue]
    Ring --> Worker[Local analysis worker]
    Worker --> Display[Qualified visual cue or feedback between phrases]
    Ring -->|Overload| Gap[Drop practice frames and mark gap]
    Gap --> NoScore[Withhold affected feedback]
    Stop[Stop, expiry, revocation or loss of control] --> Clear[Close practice input and clear buffers]
```

Show the selected input and Stop control throughout. No model, network, file writer or unbounded queue belongs on this path. An attempt can end with no reliable finding. A dropped or delayed observation cannot become a wrong-note diagnosis. If concurrent work cannot preserve capture, decline live coaching. A separate [recording](10-recording-pipeline.md) keeps its own local bounds and take custody.

Keep exercises separate from project history unless explicitly accepted. A student can discard lesson results. Retaining local progress or sharing derived evidence with a planner requires its own choice. [Disclosure rules](16-security-boundaries.md) still apply.
