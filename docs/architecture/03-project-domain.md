# Project identity and immutable snapshots

[Architecture](README.md) · [Foundation contract](../adr/0003-foundations.md#first-change) · [Core plan](../plan/core.md#m01)

## Musical ownership and stable identities

**Implemented** for M0.1 · The [project core](../../crates/project-core/src/lib.rs) owns a timeline even without a score and keeps rhythmic event identity separate from note identity. See the [M0.1 evidence](../compatibility/m0.1-project-model.md).

```mermaid
classDiagram
    direction TB
    class Project {
        ProjectId id
    }
    class Timeline
    class Measure {
        MeasureId id
        actualDuration
    }
    class Score
    class Part {
        PartId id
    }
    class InstrumentAssignment {
        Tuning tuning
        Fret highestFret
        Capo capo
    }
    class Staff {
        StaffId id
    }
    class Voice {
        VoiceNumber number
    }
    class VoiceSlot {
        StaffId staff
        VoiceNumber voice
    }
    class Event {
        EventId id
        MeasureId measure
        LocalOffset onset
        WrittenValue written
        OrdinaryLength length
    }
    class Note {
        NoteId id
        spelledSoundingPitch
        chosenFingering
        optional writtenOverride
    }
    Project *-- Timeline
    Timeline *-- "*" Measure : ordered grid
    Project *-- "0..1" Score
    Score *-- "*" Part
    Part *-- "1" InstrumentAssignment : one initial assignment
    Part *-- "*" Staff
    Staff *-- "*" Voice
    Voice ..> VoiceSlot : identified by
    Voice *-- "*" Event : time order
    Event --> "1" Measure : local position
    Event *-- "1" Note : one note until M0.3
```

Project, measure, part, staff, event and note IDs are typed opaque 128-bit values. `g1` names a fixture note ID. IDs survive edits and undo and are never reused for unrelated objects.

A staff owns its voices, and a voice owns its events in time order. A voice slot identifies a voice by `(StaffId, voice number)` across measures. It is an identity, not a container. An event holds exactly one note in M0.1. Chord tones that share one event arrive with M0.3. Two events at local zero in different measures have distinct locations. A renderer object or vector index never identifies an edit target. The diagram describes ownership. The storage schema remains open.

## A candidate preserves the held snapshot

**Implemented** for held snapshots · Immutable `Arc` branches allow a candidate to copy only the changed path while readers retain the prior values.

```mermaid
flowchart TB
    A["Held snapshot A"] --> GA["Original guitar path"]
    B["Candidate snapshot B"] --> GB["Changed guitar path"]
    GA --> NA["g1 · E4 · fret 0"]
    GB --> NB["g1 · F♯4 · fret 2"]
    A --> T["Shared timeline"]
    B --> T
```

The two `g1` nodes depict versions of one note identity. Snapshot A retains E4 and fret 0 after B is built or rejected. M0.1 checks that held values survive both a valid and a failing candidate, and that an unchanged timeline is shared. M0.3 will check sharing during edits. Last-reference destruction belongs away from a realtime thread.
