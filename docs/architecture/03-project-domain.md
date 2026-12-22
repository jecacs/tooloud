# Project identity and immutable snapshots

[Architecture](README.md) · [Foundation contract](../adr/0003-foundations.md#first-change) · [Core plan](../plan/core.md#m01)

## Musical ownership and stable identities

**Implemented** for M0.1, M0.3, M0.5 and S1 · The [project core](../../crates/project-core/src/lib.rs) owns a timeline even without a score and keeps rhythmic event identity separate from note identity. M0.3 added rests and chords. M0.5 gave the timeline a form and a tempo map and the project its media. S1 generalized instruments into fretted, non-fretted pitched and unpitched percussion families, added multi-staff parts, meters and pickups, tuplets, separate grace events, staff markings (clefs, written key signatures, dynamics), explicit ties, ordinary repeat markers and authored bar-relative tempo marks. See the [M0.1](../compatibility/m0.1-project-model.md), [M0.3](../compatibility/m0.3-command-history.md), [M0.5](../compatibility/m0.5-time-and-placement.md) and [S1](../compatibility/s1-multi-instrument-score.md) evidence.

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
        optional TimeSignature
        MeasureKind kind
    }
    class Score {
        ties
    }
    class Part {
        PartId id
    }
    class InstrumentAssignment {
        Fretted or Pitched or Percussion
    }
    class Staff {
        StaffId id
        clefs, keyChanges, dynamics
    }
    class Voice {
        VoiceNumber number
        graceEvents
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
        NoteContent content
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

Project, measure, part, staff, event, grace-event, note, percussion-sound, source, track and clip IDs are typed opaque 128-bit values. `g1` names a fixture note ID. IDs survive edits and undo and are never reused for unrelated objects. Each snapshot records the next free identity value. The [command service](06-command-system.md) issues new part, staff, measure, event, grace-event, note and clip IDs from it and never issues a value twice, even after Undo, after a rejected batch or proposal or in a later session opened on the closed session's snapshot.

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

The two `g1` nodes depict versions of one note identity. Snapshot A retains E4 and fret 0 after B is built or rejected. M0.1 checks that held values survive both a valid and a failing candidate, and that an unchanged timeline is shared. M0.3 checks sharing during edits. A commit copies the edited voice's list of events and the short path of parts, staves and voices above it. The timeline, other parts, staves and voices, and the notes of untouched events stay shared. Undo republishes the stored branches. A [work version](06-command-system.md#bounded-work-on-isolated-versions) shares its music with the project the same way. Last-reference destruction belongs away from a realtime thread.
