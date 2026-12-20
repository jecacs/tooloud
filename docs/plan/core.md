# M0 · Edit a passage without a desktop

[Development plan](../development.md) · [Expected musical results](../development.md#shared-musical-example) · [Project model](../architecture/03-project-domain.md) · [Notation](../architecture/04-score-and-notation.md) · [Time](../architecture/05-time-and-transport.md) · [Commands](../architecture/06-command-system.md)

Use [ADR 0003](../adr/0003-foundations.md) for the value types and [the current checkpoint](../development.md#current-checkpoint) for status. Use the existing `crates/project-core` library. Its [time primitives](../../crates/project-core/src/lib.rs), the verified M0.1 project model and the verified M0.2 projections are the implemented starting point. Keep the tests offline and deterministic. Add modules as behavior arrives. No serialization format, network, renderer, plugin, C ABI or audio device is needed here.

## M0.1

**Represent one playable note.** Depends on the existing Rust baseline.

1. Write a failing example with a project-owned timeline and one 4/4 measure. Retain the grid when no score exists. Add one guitar part, a source staff and one voice. An empty voice has no events. Its first available onset is zero.
2. Use typed opaque 128-bit IDs for project, part, staff, measure, rhythmic event and note. Identify a voice slot by staff ID and stable voice number across measures. Start an immutable tree with shared branches. Keep event identity separate from note identity so a chord can grow later. Use explicit fixture IDs. A vector index or renderer object cannot identify an edit target.
3. Add a validated construction path for one quarter-note event at local zero in a specific measure. Pair the measure ID with a measure-relative offset. Use the checked rational and constrained offset and length types from [ADR 0003](../adr/0003-foundations.md#time). Keep the unsigned absolute conversion separate. Test two distinct measures at local zero as described in [ADR 0002](../adr/0002-architecture-check.md#score-and-time). Retain the written value and an exact positive effective length in quarter notes. The end may equal the actual measure length. Check range and arithmetic before accepting the event.
4. Store the spelled sounding target. Derive and preserve written spelling using the positioned transposition and an optional spelling override. Model the chosen stop separately. One initial instrument assignment covers this fixture. Do not keep a second editable MIDI pitch. Derive a read-only description of the result for tests.

### M0.1 acceptance

This first change belongs in `crates/project-core` with its tests. The rows below describe expected behavior. The [M0.1 evidence](../compatibility/m0.1-project-model.md#acceptance-tests) names the tests for each row. The [first-change contract](../adr/0003-foundations.md#first-change) and this checklist go together.

| Check | Expected result |
|---|---|
| Project with no score | A project owns an ordered 4/4 grid before the first part exists. Removing the optional score in a fixture retains measure IDs and lengths. |
| Empty and populated voice | A new voice contains no events. Adding the fixture creates one rhythmic event and one source note. The stable voice slot is the pair of staff ID and voice number. |
| One note | `g1` is a fixture label for a typed note ID. String 1, fret 0, capo 0 on standard guitar gives sounding E4, MIDI 64 and written E5. Local onset 0, length 1, exclusive end 1. No diagnostic. |
| Coordinates and identity | Two measures with local zero remain distinct. Construct fixtures with and without a preceding measure. Original note, event, voice slot and local offset stay stable. Local offsets have no direct absolute frame conversion. |
| Checked values | Equivalent fractions normalize. Reject zero denominators, negative local offsets, nonpositive ordinary lengths and unrepresentable arithmetic. Check signed limits without wrapping. |
| Boundaries | In 4/4 a quarter at 3 ends exactly at 4 and fits. A quarter at 7/2 overflows. For a pickup use its actual length. |
| Invalid structure | Reject duplicate IDs in their namespace, missing parent references and string 0. If construction prevents a state by type, document that guarantee. |
| Playability | A structurally valid but conflicting fingering survives with an explicit diagnostic for the affected note. Preserve its spelling and string. Do not equate every sounding pitch with its stopped pitch. |
| Snapshot isolation | Build both a valid replacement and a failing candidate. Neither changes the previously held snapshot. Editing-time branch sharing is checked in M0.3. |

**Code review for M0.1.** Follow the [quality guide](../code-quality.md). Show where the domain enforces each invariant and how the public API distinguishes measure offsets from durations and absolute positions. Keep the fixture expectations independent of the pitch and time conversions. Check that callers cannot bypass validation by directly updating fields. Keep native, storage and transport dependencies out of this change.

**Close M0.1** with `./scripts/check.sh`, `cargo test --workspace --locked --offline --release`, the new test names, preserved timing tests and independent review. Record outcomes in the [session handoff](../development.md#status-and-session-handoff). Stop at the in-memory model. M0.2 projections, M0.3 commands, tempo integration, file import, CI configuration, GUI, native hosting and MCP are separate changes.

## M0.2

**Project the same note into notation and TAB.** Depends on M0.1.

- Produce revision-independent musical values for both views from the source note. Use project string numbering, highest full-length string first. Keep display positions out of the model.
- Compute a proposed replacement from a fret edit. In the opposite direction keep the selected string when the new pitch is playable there. Return valid choices when that string becomes invalid. Require the caller to choose before mutating anything. Range and maximum fret belong to the instrument definition.
- Cover standard and alternate tuning, strings 1 and 6, open strings, a capo and octave transposition. Preserve spelling when reading written input. Define and test a deterministic spelling policy for an ambiguous new fret pitch.

**Pass** when fret 2 yields F♯5 and MIDI 66 for `g1` in the reference key, and the same sounding pitch at string 2 fret 7 keeps its alternative fingering. With capo 2, string 1 fret 0 sounds MIDI 66. Both views resolve to the original ID. Traversing the source yields one potential attack. Actual audio event counts are checked in [A1](audio.md#a1).

The [M0.2 evidence](../compatibility/m0.2-linked-projections.md#acceptance-tests) names the tests for each case and records the choices for the owner to confirm.

## M0.3

**Make manual edits atomic and reversible.** Depends on M0.2. Follow [ADR 0003](../adr/0003-foundations.md#commands-and-durable-identity) and the [D-07 session rules](../adr/0005-project-history.md#session-rules). The [development prompt](../../LIBRECOMPOSE_START_EN.md#next-development-session) gives the starting procedure.

1. Introduce a single command entry point with project identity and expected revision. Start with inserting a note or rest, adding a chord tone, changing fret, pitch or duration and deleting an event. Return the committed revision, transaction identity and affected musical region. Record operation identity and the exact command payload for live retry tests. Keep external request IDs separate from semantic identity.
2. Validate a whole batch before publishing a change. Different voices may overlap rhythmically. Validate conflicting assignments to the same physical string across voices on one instrument. Within one voice use explicit chords for simultaneous equal lengths. Leave gaps when shortening events. Reject dangling IDs and overflow. Preserve conflicting strings with diagnostics, including during import. Reject a command that explicitly requires a playable result if that condition fails. Describe the affected event and reason in errors.
3. Keep undo/redo history in the project service. Capture dependencies and resulting changes at commit. Test snapshot sharing and retention before choosing an index. Each success publishes one newer revision. Distinguish acceptance in a live process from a durable receipt once P1 exists. A fresh edit after undo clears the redo branch. Keep stable IDs through restoration. Never reuse discarded IDs for unrelated notes.

**Reference transaction.** Start with `g1` at fret 0 in the [shared example](../development.md#shared-musical-example). Submit the typed fret-2 intent with the concert key of G major. Recompute it on the authoritative snapshot using M0.2. A `NoteReplacement` alone cannot prove freshness. Expect the same note, event, onset and duration with sounding F♯4, written F♯5 and MIDI 66. Both views agree.

| Action | Required observation |
|---|---|
| Edit at revision R, then retry after a lost reply | One transaction and one undo step at R+1. Check project and live session before receipt lookup. Return the original result for the identical request before rejecting stale revisions. Changed arguments under the same ID conflict. |
| Undo the edit, retry the original request, then Redo | Undo restores fret 0 at R+2. The retry returns the prior receipt without changing R+2 or the stacks. Redo restores fret 2 at R+3. Use a fresh operation ID for each distinct action. Retrying Undo or Redo itself must never move history twice. |
| Undo, then issue a rejected batch or a genuine no-op | Preserve the redo branch. A successful new edit clears it. Test unchanged written overrides and intentional respelling with equal MIDI separately. |
| Insert a rest, form a chord and shorten an event | A rest creates no note or attack. A chord has one event and distinct note IDs. Shortening leaves a gap. Verify the untouched score branches are shared and the held snapshot is unchanged. |
| Open a fresh in-memory session on the resulting snapshot | Content and identities survive. The new session starts with empty Undo and Redo stacks. Persistent version comparisons and recovery are [later work](../adr/0005-project-history.md#implementation-and-evidence). |

**Pass** when a valid first command followed by an invalid second command leaves the prior document, revision and both history stacks unchanged. Compare full musical values before and after undo/redo. Test a stale revision, a wrong project, rapid edits against acknowledged revisions and an empty history. Keep selections and layout outside undo state.

The [M0.3 evidence](../compatibility/m0.3-command-history.md#acceptance-tests) names the tests for each case, the measured costs and the choices for the owner to confirm.

## M0.4

**Review two alternatives and commit exactly one.** Depends on M0.3.

Build an in-memory proposal service over the command entry point. Bind a proposal to project, base revision, exact operations and review identity. Return a diff and explicit diagnostics. Preview on an isolated candidate. Bind authorization to the reviewed candidate. Include sound and take revisions when those exist. A changed candidate needs fresh review. A source change inside a repeat affects every occurrence. Reject a narrower grant or an unsupported one-pass edit. See the [integration trace](../research/final-audit.md#end-to-end-acceptance-trace). The desktop commits directly on approval. The service records read and write dependencies and consumes the proposal once even when the caller uses a fresh operation ID.

| Sequence on identical starting projects | Required outcome |
|---|---|
| Manual fret 2 versus propose A and approve A | Equal musical content and fingering, one undo step each. |
| Preview A and B, discard both | No change to source, revision or history. |
| Apply A, lose reply, retry identical operation | Check authorization and the recorded operation before stale-base rejection. Return the original transaction without another edit. |
| Reuse the operation ID with another payload or replay a discarded proposal | Explicit conflict or rejection. No mutation. |
| Edit a dependency manually after preview, or accept A then attempt B | Require a refreshed candidate. Undo never makes the old revision valid again. |
| Request undo of A after an unrelated later edit | Report a conflict. Never silently undo the user's latest work. |

Prove that a changed guitar tuning or newly filled gap rejects the affected proposal. An unrelated piano annotation can pass when dependencies are demonstrably disjoint. A changed mix invalidates a reviewed audition independently of score validity. Use the conservative revision check when unsure. Cover duplicate delivery within the live project here. [P1](project-and-mcp.md#p1) defines durable replay boundaries and [B1](project-and-mcp.md#b1) tests real reconnects and revocation.

The [M0.4 evidence](../compatibility/m0.4-proposals.md#acceptance-tests) names the tests for each case, the measured costs and the choices for the owner to confirm.

**Next consumer.** Give [AI1](ai-studio.md#ai1) the same candidate builder, dependencies and trusted commit boundary. Keep an immutable base plus a distinct candidate identity. Test that changing only the candidate invalidates its old approval. Do not add a planner, a plugin, wire types or a second history to M0.

## M0.5

**Place notes and recorded sources on one timeline.** Start the time arithmetic (M0.5a) alongside M0.1 after the shared value contract is agreed. Integrate media anchors and tempo edits (M0.5b) after M0.3 and M0.5a. Close M0.5 after repeating the proposal tests with M0.4.

- Add an immutable, ordered step-tempo map with a defined origin. Preserve display beat unit, dots and marking separately from normalized quarter notes per minute. A dotted quarter at 60 gives 90 QPM. Define boundary ownership and reject ambiguous duplicate changes, invalid tempi and out-of-range results.
- Check signed pre-roll and rounding, the 61-step ritardando, 61→62 QPM, 113→131 QPM, the [176 QPM tie and wide products](../research/final-audit.md#time). Use an exact reference off-thread to qualify bounded arithmetic. Integrate elapsed time across segments before a single nearest-frame conversion, with half frames rounded up. The existing constant-tempo helper rounds its result and cannot be summed segment by segment. Reject unsupported precision or overflow explicitly.
- Represent an immutable source by identity, rate and frame extent. A clip references a bounded source region with a linear performance-beat or elapsed-time anchor. Keep written-location links explicit. Preserve continuous source offsets under a shared placement anchor when splitting a clip. Carry the [second-pass regression](../adr/0002-architecture-check.md#score-and-time) into S1, A1 and P1. Preserve original frames through sample-rate changes. Test an audio-only track and two clips referring to one source. No media file is necessary yet.

**Pass** the eight-bar frame expectations at 48 kHz, then repeat at 44.1 kHz. At 44.1 kHz bars 5 and 6 start at 352,800 and 463,050, with exclusive end 793,800. Add a fractional-frame tempo boundary that exposes per-segment rounding, an event exactly on a boundary and a source at a different rate. Changing the first tempo must separate the two anchors without stretching either clip. Re-run the proposal and history checks for a tempo edit.

The [M0.5 evidence](../compatibility/m0.5-time-and-placement.md#acceptance-tests) names the tests for each case, the measured costs and the choices for the owner to confirm.

**M0 exit.** Demonstrate the [shared example](../development.md#shared-musical-example) in one headless scenario using the public Rust operations. S1 supplies the multi-staff piano extension for M1. M0 can use a second pitched event for the answer. Preserve a deterministic expected event list and transaction outcomes for subsequent adapters.
