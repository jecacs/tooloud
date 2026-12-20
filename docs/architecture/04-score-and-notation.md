# One score source for notation, TAB and playback

[Architecture](README.md) · [Pitch and validity](../adr/0003-foundations.md#pitch-and-validity) · [Projection plan](../plan/core.md#m02)

## One note feeds every projection

**Implemented** for M0.2 · Notation, TAB and playback derive from the same source note and never create independent editable copies. See the [M0.2 evidence](../compatibility/m0.2-linked-projections.md).

```mermaid
flowchart TB
    G["Source note g1"] --> V["Read-only musical projections"]
    V --> N["Notation E5"]
    V --> T["TAB string 1, fret 0"]
    V --> P["Playback MIDI 64"]
    N --> H["View selection resolves to g1"]
    T --> H
    H --> C["Shared Rust command path"]
```

On standard guitar with capo 0, `g1` stores spelled sounding E4 and the chosen string 1 fret 0. Positioned transposition gives written E5. MIDI 64 is derived. One traversal yields one potential attack before repeat expansion.

A fret-2 edit keeps `g1` and string 1, giving sounding F♯4, written F♯5 and MIDI 66. M0.2 computes that replacement without publishing it. M0.3 publishes it through the command path. Both views refresh from the acknowledged snapshot. Their hit-test geometry also carries document revision and layout generation, so a resize cannot change musical identity or make an obsolete rectangle current. See [S2](../plan/editor.md#s2).

## Invalid structure and conflicting fingering differ

**Implemented** for M0.1 validation and M0.2 edit proposals · Validate the whole candidate, reject invalid structure and preserve valid musical data with explicit playability diagnostics. Publishing a command that promises playability belongs to M0.3.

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
