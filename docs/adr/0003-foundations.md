# 0003 — Project foundations for the first implementation

19 December 2026 · Engineering baseline for M0.1 · [Final audit](../research/final-audit.md) · [Plan](../development.md)

This record resolves F0 for the in-memory model. Where guidance conflicts, it supersedes the corresponding prototype choices in [0001](0001-project-and-engine.md) and [0002](0002-architecture-check.md). Keep their failure tests. The choices below establish interfaces and invariants. They do not select a shipping feature set, licence change, hardware budget or production engine.

[ADR 0004](0004-ai-studio.md) extends the candidate, authorization and audio access rules beyond the first implementation. M0.1 and the single project authority remain unchanged.

## First change

Use the existing safe Rust library. Build one project with a single 4/4 guitar measure. Time, IDs and pitch are values. An empty voice has no events. Keep a second empty measure available for a location test. No persistence, renderer, protocol, DSP or device dependency enters the core.

| Question | Decision for M0.1 | Test |
|---|---|---|
| Can an audio project exist without a score? | The project owns a timeline with an ordered bar grid. A score is optional. The timeline is the future home of the tempo map. Use one shared measure grid in the first version. | Remove the optional score in a fixture and retain the same bar identity and length. |
| What identifies a position? | An event has a stable measure ID and exact local offset in quarter notes. The staff and voice give its musical context. A local offset has no frame conversion. | Two local zeroes in different measures are distinct. Two fixture orderings preserve note identity. |
| What identifies a voice? | Use a stable slot key (staff ID, voice number) across measures. Keep it independent of display order. Allocate no new voice ID on each bar. Moving music to another slot is an edit. | Construct a second fixture with a preceding measure. The slot key and existing event IDs stay intact. |
| Which IDs survive edits? | Opaque typed 128-bit IDs for project, measure, part, staff, event and note. Supply deterministic values in fixtures. Never reuse IDs after undo. Express IDs as canonical strings at future JSON boundaries. | Keep event and note IDs distinct. At M0.3 test two chord tones with one event ID. Reject duplicate IDs in their namespace and missing parents. |
| How are snapshots made? | Share immutable subtrees with Rust `Arc`. Copy only the changed path. Start with a simple ordered container and bounded fixture lookups. Add an index after measuring actual edits. No last-reference destruction on a realtime thread. | An old snapshot retains its values after building a changed candidate. Check sharing of an untouched subtree when editing arrives. |

**Smallest fixture.** One ordinary quarter note `g1`, first string open, standard guitar, capo zero, sounding E4 (MIDI 64), written E5. Verify the event ends at local quarter 1. Reject a quarter starting at 7/2 in 4/4. An event ending exactly at the actual bar end is valid. Do not require a multi-track application to prove this.

## Time

Use a reduced signed rational with a positive nonzero denominator for musical values. Target `i64` over `NonZeroU64`, checked intermediates and explicit errors. Reject unrepresentable input. Check before narrowing or negating the minimum signed integer. Order by value, never by lexicographic numerator and denominator.

- Implement only the local offset and ordinary length wrappers needed now. Offset is nonnegative. Ordinary length is positive. Validate against actual bar duration including pickups. Keep grace events separate when S1 needs them.
- Reserve distinct domains for written position, expanded performance beat, signed elapsed time including pre-roll, monotonic device frames within one device epoch and immutable source frames at their source rate. Keep the existing unsigned [constant-tempo helper](../../crates/project-core/src/lib.rs) as a tested subset. Do not put its type directly into a location or the disk format.
- M0.5 compiles step tempos outside realtime. Preserve exact tempo markings. Reference rounding is floor(x + 1/2), including negatives. Round each absolute event before testing membership in a half-open frame block. Never add rounded frame lengths. Check for overflow before arithmetic. Avoid materializing `2*n+d` near integer limits.
- A fine integer grid is a candidate cache. Require deterministic output across live, export and audition. Include the [176 QPM counterexample](../research/final-audit.md#time) and the existing 113/131 and 61/62 cases. Resolve ambiguous half-frame cases against a bounded high-precision reference off the audio thread, or surface an explicit unsupported range. A numerical tolerance cannot silently change the declared tie rule.
- Keep beat-anchored and elapsed-time clips distinct. Store an elapsed origin as frames plus rate or an equivalent lossless time value. Adjacent pieces of one source share an anchor and continuous source offsets. A link to a repeat occurrence is separate and revision-bound. When a repeat is removed, invalidate its link and preview, never silently move a recording.

## Pitch and validity

For pitched notes the musical target is a **spelled sounding pitch**. Preserve written spelling through a positioned transposition with diatonic and chromatic information including octaves, and a written override where needed. A semitone count alone loses enharmonic spelling. MIDI is derived. Keep unpitched percussion, silence and indeterminate pitch distinct when introduced.

Look up tuning, capo, instrument and transposition at a musical position. One initial entry suffices. Store chosen string, fret and technique separately. For ordinary fretted input derive the target at entry and commit pitch and fingering together. For later harmonics, bends or dead notes, the stop or touch point alone cannot define the sounding result. A retune must say whether to preserve frets or pitches. Require an explicit selection when an operation cannot determine the desired fingering.

| Situation | Handling |
|---|---|
| Invalid parent, duplicate identity, malformed coordinate, string zero, impossible duration or ordinary event outside the bar | Reject the candidate without mutation. Preserve unsupported external data separately with source location if importing. |
| Valid note with an inconsistent imported fingering, two voices on one string or a physically unplayable chord | Preserve the musical data and return a diagnostic with affected IDs. Do not silently refinger or prevent unrelated edits. |
| A command promises a playable result but cannot satisfy its explicit constraints | Return the unresolved choice or a failed precondition. Do not publish a partial batch. |
| Unsupported technique or uncertain import | Report the loss or retain the unknown technique. Never substitute an ordinary fretted performance silently. |

This narrows the hard string-conflict rule in 0002. An authoring command may require a playable result. The document must still represent imperfect input. See [domain cases](../research/audit-index.md#first-review) and the [MusicXML harmonic model](https://www.w3.org/2021/06/musicxml40/musicxml-reference/elements/harmonic/).

## Commands and durable identity

M0.3 assigns the transaction ID, created entity IDs and a newer revision once in the Rust authority. Immutable proposal candidates can use reserved identities that are never reused for a different object. Keep document revision for ordering. Start conservatively with global rejection if dependencies are unknown. Record the actual read and write sets in the service, including absent cells, measure order, repeats, relevant instrument attributes, ties and tempo. Use monotonic versions per affected staff/measure and dependency. Do not trust a client-supplied list. Validate again inside the same serialized commit as publication.

M0.4 binds a proposal to project lineage, immutable content, dependencies and authorization. A local review of sound also binds the take, graph, mix, plugin-state and render revisions. A distant score edit may preserve the proposal yet invalidate its full-mix audition. Refresh that audition before accepting it as heard. If a valid sound snapshot cannot be established, offer a clearly labelled score-only review. The desktop commits on approval. The proposal ID is single-use across retries, even with a new transport request ID. Cancellation after commit changes neither the result nor history.

P1 adds persistent evidence. Keep live acceptance, recoverable transaction, explicit user save and fresh sound capture separately visible. A durable reply needs the resulting change and receipt in one recoverable commit. Duplicate calls recheck scope before returning a prior receipt. Undo never erases a receipt or authorizes reapplication. A restored backup or unrelated copy must never accept an old attachment. An ambiguous retry on another lineage returns unknown. No project storage API is needed in M0.1.

## Native boundary

Rust owns the only editable project, time model and prepared plan. Native code owns devices and executes prepared work. Exclude a derived Tracktion `Edit` as a second session. Keep JUCE hosting and device adapters. Begin with a bounded linear executor and one owner for plugin delay compensation. Preserve a scheduler-neutral plan. No production claim for the stock graph or an untested alternative.

The device callback copies numbered dry input before DSP into bounded prepared storage. It never runs plugin code, waits indefinitely or performs file operations. A separate DSP thread can test the protocol. Crash-continuous recording requires a separate failure domain and a measured test. Do not start a background microphone service. Finalize on lost desktop control under a bounded documented policy. The [native and storage gates](../research/final-audit.md#qualification) remain open.

## Exit

The foundation decisions above are sufficient for the first Rust change. They do not require implementing all future types or settling M1 now. [M0.1](../plan/core.md#m01) is done only when the named positive and negative tests exist, the common and release checks pass and the change is independently reviewed.
