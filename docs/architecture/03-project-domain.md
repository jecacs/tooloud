# Project identity and immutable snapshots

[Architecture](README.md) · [Foundation contract](../adr/0003-foundations.md#first-change) · [Core plan](../plan/core.md#m01)

## Musical ownership and stable identities

**Implemented** for M0.1, M0.3 and M0.5 · The [project core](../../crates/project-core/src/lib.rs) owns a timeline even without a score and keeps rhythmic event identity separate from note identity. M0.3 added rests and chords. M0.5 gave the timeline a form and a tempo map and the project its media. See the [M0.1](../compatibility/m0.1-project-model.md), [M0.3](../compatibility/m0.3-command-history.md) and [M0.5](../compatibility/m0.5-time-and-placement.md) evidence.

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
    class TempoMap {
        steps from the origin
    }
    class Occurrence {
        MeasureId measure
        pass
    }
    class Media
    class Source {
        SourceId id
        SampleRate rate
        frames
    }
    class Track {
        TrackId id
    }
    class Clip {
        ClipId id
        SourceRange range
        Anchor anchor
        optional OccurrenceLink link
    }
    Project *-- Timeline
    Timeline *-- "*" Measure : ordered grid
    Timeline *-- "1" TempoMap
    Timeline *-- "*" Occurrence : form in performance order
    Occurrence --> "1" Measure : plays
    Project *-- "1" Media
    Media *-- "*" Source
    Media *-- "*" Track
    Track *-- "*" Clip
    Clip --> "1" Source : plays a range of
    Project *-- "0..1" Score
    Score *-- "*" Part
    Part *-- "1" InstrumentAssignment : one initial assignment
    Part *-- "*" Staff
    Staff *-- "*" Voice
    Voice ..> VoiceSlot : identified by
    Voice *-- "*" Event : time order
    Event --> "1" Measure : local position
    Event *-- "0..*" Note : none for a rest, several for a chord
```

Project, measure, part, staff, event, note, source, track and clip IDs are typed opaque 128-bit values. `g1` names a fixture note ID. IDs survive edits and undo and are never reused for unrelated objects. Each snapshot records the next free identity value. The [command service](06-command-system.md) issues new event, note and clip IDs from it and never issues a value twice, even after Undo, after a rejected batch or proposal or in a later session opened on the closed session's snapshot.

A staff owns its voices, and a voice owns its events in time order. A voice slot identifies a voice by `(StaffId, voice number)` across measures. It is an identity, not a container. An ordinary event holds one note. A chord is one event with several notes, each with its own ID, and a rest is an event without notes that still occupies its time. Two events at local zero in different measures have distinct locations. A renderer object or vector index never identifies an edit target. The diagram describes ownership. The storage schema remains open.

## A candidate preserves the held snapshot

**Implemented** for held snapshots and edits · Immutable `Arc` branches allow a candidate to copy only the changed path while readers retain the prior values.

```mermaid
flowchart TB
    A["Held snapshot A"] --> GA["Original guitar path"]
    B["Candidate snapshot B"] --> GB["Changed guitar path"]
    GA --> NA["g1 · E4 · fret 0"]
    GB --> NB["g1 · F♯4 · fret 2"]
    A --> T["Shared timeline"]
    B --> T
```

The two `g1` nodes depict versions of one note identity. Snapshot A retains E4 and fret 0 after B is built or rejected. M0.1 checks that held values survive both a valid and a failing candidate, and that an unchanged timeline is shared. M0.3 checks sharing during edits. A commit copies the edited voice's list of events and the short path of parts, staves and voices above it. The timeline, other parts, staves and voices, and the notes of untouched events stay shared. Undo republishes the stored branches. Last-reference destruction belongs away from a realtime thread.
