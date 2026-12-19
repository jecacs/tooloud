# Reference sounds for guitar and keys

[Studio delivery](../development.md#ai-studio-delivery) · [Studio decision](../adr/0004-ai-studio.md#reference-sounds) · [Plugin host](../architecture/11-plugin-hosting.md) · [Listening tests](ai-studio.md#ai5)

## AI13

**Guitar request.** “I want a rhythm sound in the direction of Pantera's *Cowboys From Hell*. I have Neural DSP plugins. Find what will work, dial it in on my guitar and let me compare.”

**Keys request.** “Use my installed instruments to get close to this electric piano. Keep the attack clear under the guitar and make the tail shorter. Leave my notes and playing alone.”

Deliver a reusable, editable signal chain on the musician's existing track. A title names a direction. It does not supply audio, identify an exact rig or guarantee a match. Plugin names in these requests are examples. No specific plugin, product line, preset or operating system has qualified yet.

**Dependencies.** Begin discovery and controlled trials with [AI3](ai-studio.md#ai3) and [AI4](ai-studio.md#ai4). Close after AI5 with real adapters, an installed guitar chain and a keyboard instrument. Use the existing linear chain for the first examples. Shared returns, sidechains and automation require [AI8](ai-studio.md#ai8) where used. No new renderer, marketplace or dedicated training service is needed.

### Build a feasible plan

1. **Identify the target.** Resolve the instrument, role, section and constraints. For a title alone, propose a small set of audible traits as hypotheses and let the musician correct them. For the guitar example try a tight low end, an audible pick transient and a controlled noisy tail. Record the requested tone separately from any claim about the original record.
2. **Check actual tools.** Read the authorized catalog of installed and usable instruments, inserts, presets and parameter descriptors. Reconcile a user-supplied list with exact class, build, format, host, channel layout and state restoration. A vendor name alone cannot identify a control. Report the usable chain, uncertain controls and missing elements before trying a setting. A missing plugin can yield a proposed alternative using available tools. Substitution requires consent.
3. **Choose evidence.** With description alone offer a stylistic approximation. With an authorized local excerpt, select the reference instrument or passage and disclose whether it is isolated or part of a mastered mix. Treat bass, drums, doubled guitars, room and master processing as confounders. Keep the reference outside the bounce. Do not fetch a recording from its title. Apply [disclosure checks](../adr/0004-ai-studio.md#disclosure) to reference data and derivatives independently of project audio.
4. **Freeze the player's input.** For guitar, use the same selected clean direct input (DI) on each pass. Check input level and clipping first. With only a processed take, limit the task to feasible downstream changes or offer a new DI recording through the separate Session flow. For keys, replay identical notes, timing, velocities, sustain, expression and articulation. With only a printed audio track, explain why changing the original synth patch is unavailable.

### Tune, compare and keep

| Stage | Guitar | Keys |
|---|---|---|
| Establish baseline | Replay muted attacks, sustained notes and a rest through the current chain. | Replay a soft chord, a louder accent, a pedal change and a clean release. |
| Explore supported controls | Try bounded input trim, gate, drive, amp EQ, cabinet choice and post-EQ only where exposed. Check that the gate preserves intended tails. | Try verified patches, layer levels, velocity response, filter, envelope, modulation and effects where available. Preserve the performance. |
| Evaluate | Compare attack, band balance, noise in the rest, decay and peak limits. Check a held-out riff. | Compare attack, brightness across velocities, decay after release and space in the mix. Check a held-out voicing. |
| Review | Compare original, tighter and less gated versions on the same DI alone and in context. | Compare original and two revised patches with identical MIDI alone and in context. |

Use the [AI4 loop](ai-studio.md#ai4) and the [AI5 evidence rules](ai-studio.md#ai5). Keep objective measurements separate from the musician's preference. Normalize only the audition path. Record which evidence changed the next setting, what remains different and why. Stop within the granted budget. Show the previous and effective new parameter values, plugin identities, signal order, comparisons and limitations. Let the musician keep the selected result in one undoable change or discard it. Save acknowledged state with the project. Require a separate action to save a reusable local preset. Never overwrite a factory or user preset.

### Acceptance

- **Controlled reference.** Build original DI and MIDI fixtures, a known processor and synth with independent expected outputs. Hide the target settings from the planner. For a gain control, start 6 dB below the target, require a measured difference within 0.5 dB after correction, and reject clipping. For a fixed release envelope, measure from key-up to a 20 dB drop with sustain off. Change a 600 ms decay to match a 300 ms reference within 30 ms. Confirm the held-out input still meets the declared bounds. These are fixture tolerances.
- **Real sound.** Repeat with a named installed amp/effect and a keyboard VST3. Compare level-matched variants in randomized order and allow “neither”. Require an actual parameter change, readback, an audible render, another change based on the result, successful restore and unmodified source digests. Check that the selected version survives reopen and one undo returns the original chain. A reported preference is evidence for that session only.
- **Honesty and safety.** Test title only, mixed reference, incorrect catalog, missing preset, unexposed cabinet control, failed restore, excessive gain, unsafe feedback, muted output, concurrent native preset edit, model without audio and revoked reference access. Never describe a suggestion as an applied setting, a description as a heard recording, or a full mix as an isolated instrument.
- **Handoff.** Keep sanitized capability records, test inputs with rights and provenance, versioned parameter maps, independent expected results, run bounds, A/B outcomes and explicit unsupported combinations. Keep commercial presets, plugin blobs, personal recordings and reference songs out of the repository.
