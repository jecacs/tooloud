# One score source for notation, TAB and playback

[Architecture](README.md) · [Pitch and validity](../adr/0003-foundations.md#pitch-and-validity) · [Projection plan](../plan/core.md#m02)

## One note feeds every projection

**Implemented** for M0.2 projections, edit proposals and S1 multi-instrument arrangements · Notation, optional TAB (`Option<TabNote>`, present only for fretted instruments) and playback derive from the same source note and never create independent editable copies. Each view names its source note, so a selection in either view resolves to `g1`. One `InstrumentAssignment` (`Fretted`, `Pitched` or `Percussion`) covers each part, so its transposition or percussion kit mapping applies throughout the part. See the [M0.2](../compatibility/m0.2-linked-projections.md) and [S1](../compatibility/s1-multi-instrument-score.md) evidence. [S2](../compatibility/s2-desktop-editor.md) draws both views and finds the source note under the pointer. **Accepted** for later packages · Mid-part instrument changes.

```mermaid
flowchart TB
    G["Source note g1"] --> V["Read-only musical projections"]
    G --> A["Optional technique on this string"]
    A --> V
    A --> BEND["Bend points on one stopped tone"]
    BEND --> V1
    GPB["Checked GP7 occurrence and original curve"] --> BEND
    G --> R["Written transition to the next tone on this string"]
    G2["Destination note g2"] --> R
    R --> N
    R --> T
    R --> V1
    A --> D["Attack, release and pitched or unpitched output"]
    A --> HARM["Harmonic touch and performed key"]
    A --> GHOST["Quiet pitched attack"]
    HARM --> D
    GHOST --> D
    A --> PICK["Picking interval on one note"]
    PICK --> V1
    D --> V1["Desktop preview groups only overlapping plain pitches"]
    E["Ordinary attack"] --> G
    E --> W["Shared tremolo-bar width"]
    W --> V1
    G --> V2["Individual note width"]
    V2 --> V1
    V1 --> V3["Separate pitch control per marked voice"]
    V --> N["Notation E5"]
    V --> T["TAB string 1, fret 0"]
    V --> P["Playback MIDI 64"]
    N --> H["View selection resolves to g1"]
    T --> H
    H --> C["Shared Rust command path"]
```

On standard guitar with capo 0, `g1` stores spelled sounding E4 and the chosen string 1 fret 0. Positioned transposition gives written E5. MIDI 64 is derived. One traversal yields one potential attack before repeat expansion.

A fret-2 edit keeps `g1` and string 1, giving sounding F♯4, written F♯5 and MIDI 66. M0.2 computes that replacement as a preview without publishing it. In M0.3 a command carries the edit as typed intent with the project identity, expected revision and key, and the command path recomputes the replacement on the authoritative snapshot. A preview alone establishes neither authority nor freshness. Both views refresh from the acknowledged snapshot. Their hit-test geometry belongs to one drawing of one revision, so a resize cannot change musical identity or make an obsolete rectangle current. See [the desktop page](15-desktop-ui.md#which-note-did-the-musician-click).

A fretted tone can carry one mark from [Palm mute](../compatibility/palm-mute-core.md), [Let ring](../compatibility/let-ring-core.md), [a fretted articulation](../compatibility/fretted-articulation-core.md), [written vibrato](../compatibility/note-vibrato.md) and a [bend curve](../compatibility/bend.md). Each string in a chord has its own choice. The ordinary event separately owns any [tremolo-bar vibrato](../compatibility/tremolo-bar-vibrato.md) shared by the attack. The [plan compiler](../compatibility/articulation-playback.md) determines emphasis and release per tone. It keeps Dead strokes separate from overlapping pitched holds. The written duration and fingering stay on the original tone.

[Ghost notes, harmonics and tremolo picking](../compatibility/fretted-techniques.md) all belong to individual fretted tones. A marked tone keeps its original pitch and fingering for editing. A harmonic contributes a separate performed key. A ghost note contributes a lower attack velocity. For tremolo picking the desktop derives repeated strokes from the exact interval on each visit before assigning the final playback indices and loop phases. The notation, selection and cursor continue to use the written event.

A [written fretted transition](../compatibility/fretted-transitions.md) connects two existing note identities in one voice, inside a bar or across an exact adjacent boundary. The score owns the directed pair and its kind. The two drawings share the checked endpoints. The desktop session keeps each endpoint independent when grouping equal pitches, then links the two performed holds by index. The player joins retained endpoints into [sounding phrases](../compatibility/fretted-transitions.md#desktop-timing) for each pass. A Shift slide begins a new attack at the destination. Copying a complete pair connects the fresh identities created by the copy. A [qualified vibrato import](../compatibility/gp-vibrato.md) assigns each mark to its written occurrence before the project opens.

The [desktop preview](../compatibility/vibrato-preview.md) resolves performed note curves and vibrato widths before it groups equal pitches. A bend belongs to a single stopped tone. The [GP7 importer](../compatibility/gp-bends.md) attaches the checked source points to each written occurrence before the project opens. The desktop uses the original performed span to project its time percentages. The linked drawings and the local playback voice use the same checked points. It uses the same projected order for sounding voices and recurring loop edges. The native plan still exposes its original hold sequence. During a cross-bar edit both endpoint cells contribute freshness. A surviving partner read does not replace that partner’s cell when independent work is applied. [Blank-bar insertion](../compatibility/measure-session.md#insert-several-blank-bars) checks the boundary across the shared grid.

## Invalid structure and conflicting fingering differ

**Implemented** for M0.1 validation, M0.2 fretboard diagnostics, M0.3 string conflicts and S1 multi-instrument validation, retuning, unmapped percussion and completeness diagnostics · Validate the whole candidate, reject invalid structure and preserve valid musical data with explicit playability, mapping and completeness diagnostics. `Command::RetunePart` requires an explicit fret-preserving or pitch-preserving policy. The [fretted-technique workflow](../compatibility/fretted-techniques.md) projects supported harmonics with a written stop and a separate sounding attack. Broader technique reporting and mid-part instrument changes remain part of later work.

```mermaid
flowchart TB
    C["Candidate note"] --> P["Spelled sounding target"]
    C --> F["String, fret, technique"]
    P --> V["Validate whole candidate"]
    F --> V
    I["Instrument at onset"] --> V
    V --> S{"Structure valid"}
    S -->|No| R["Reject without mutation"]
    S -->|Yes| K{"Playable?"}
    K -->|Yes| A["Candidate ready"]
    K -->|No| Q{"Required by edit?"}
    Q -->|No| D["Keep with diagnostic"]
    Q -->|Yes| E["Ask or reject"]
```

The instrument context supplies tuning, capo and transposition at the note's position. Ordinary fret entry derives the sounding target and commits pitch and fingering together. Written spelling uses diatonic and chromatic transposition, with an explicit override when needed. A semitone count alone cannot preserve enharmonic spelling.

String 0 or a quarter note starting at 7/2 in 4/4 rejects the candidate. A valid imported pitch with inconsistent fingering or two voices using the same string remains representable with diagnostics. A command that promises playability publishes no partial batch when that promise fails.

Harmonics can sound above the stopped pitch. A retune must choose whether to preserve frets or pitches. If a new written pitch cannot keep the selected string, return valid choices before changing anything. Report unsupported techniques explicitly.
