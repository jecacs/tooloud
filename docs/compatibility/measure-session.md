# Whole-bar editing in the desktop session

Copy, Cut, Clear, Paste, Paste before, Duplicate, Insert Before, Insert After and Delete use the existing desktop score submit call. A range names both ends with their absolute one-based written positions. The session checks both issued names against the exact revision and current grid. The ends may come from separate windows of the same session. Each musical action reaches the existing command service as one edit batch with playability diagnostics. Undo and Redo use the same history as individual note edits.

For an existing bar, use [Time signature, Key signature or Clef](bar-context.md).

## Insert several blank bars

Select the bar that should precede the new music. Choose **Bar** → **Insert bars…**, set placement to After, enter 2 and choose 9/8. Apply once. The chooser starts with the adjacent selected bar's time signature when the editor has that bar in view and supports its meter in the chooser. Choose a time signature explicitly if that edge is outside the displayed page or its meter is unavailable. Both new measures are empty on every track. The original next bar keeps its music and shifts by two positions. At 120 quarter notes per minute, this moves the next attack by 4.5 seconds. Undo and Redo move the whole group.

The chooser supports 1–64 full measures in 2/4, 3/4, 4/4, 6/8, 9/8 or 12/8. Before uses the beginning of a selected range. After uses its end. Check the displayed meter before applying. Cancel leaves the score as it was when the chooser opened. The original one-bar actions still inherit the adjacent meter. A tie or [written transition](fretted-transitions.md) across the insertion point protects that boundary on all tracks.

The existing bars action accepts an optional `insert` object on `insertBefore` and `insertAfter`. The two-bar example sends `{"count":2,"meter":{"beats":9,"unit":8}}` in that field. Omitting it keeps the single-bar behavior. The request names the same checked endpoints, revision and operation used by other whole-bar edits. An exact retry cannot insert a second group. Changing a choice requires a new operation.

If a lost reply leaves the result uncertain, follow the bar action prompt. Once the editor confirms that the bars were inserted, a separate prompt can offer to locate the first new bar. Enter checks its position again. Escape keeps the current caret and the inserted bars. Neither choice sends another insertion.

## Clipboard and identity

[Ties](tie-editing.md) travel with a copied range when both tones are inside it. Paste recreates each internal link with fresh tone identities in the same transaction.

Copy stores exact written rhythms, offsets, rests, ordered note contents and time signatures from every eligible part and voice on the shared grid. Paste uses those captured values after the source has changed and the command service assigns fresh measure, event and note IDs where needed. A same-length Paste uses the existing destination measures and requires matching meters. One destination for a longer capture inserts before that measure. Paste before always inserts before the range. Duplicate captures the current selection and inserts the copy after it. Notes and rests make a destination occupied. Replacement requires explicit approval at the current revision, range and token. Cut captures before clearing and publishes its buffer only after the edit succeeds. Clear keeps the current buffer.

Whole-bar copies belong to the same part and staff IDs, numbered voices and instrument setups. Even an empty voice is part of the capture. Reordering tracks or changing the source music preserves a copy. Both paste modes check destination eligibility first, followed by membership and setup, before asking about replacement or editing the score. For an eligible destination, added, removed or reassigned tracks, staves or voices return `clipboardStructureChanged`. With matching membership, a change to the instrument family, tuning, neck, capo or transposition returns `clipboardTuningChanged`. Undoing such a change can restore compatibility with the same clipboard token. The [written-beat clipboard](../../apps/desktop/README.md#edit-a-passage) has its own transfer rules.

A successful Copy returns its original revision with an unchanged outcome. It preserves edit history and the current `lastOperation`. The clipboard token is the accepted Copy or Cut operation ID, and the page exposes only that token and its bar count. Retries return the original historical reply alongside a fresh page with the current clipboard. They preserve any newer capture. Operation IDs are reserved across Copy, musical edits, Save and Discard within the session. A managed Copy also checks the existing durable operation ledger. The clipboard stays in memory across Save, Undo and Redo. Changing session, closing the project or losing the session owner expires it.

## Grid and context

Copy can keep the requested named caret and exact onset. A musical bar edit resolves its first affected or newly inserted bar on the current grid. Delete follows the successor or the final surviving bar. Undo and Redo follow the affected notes, tie ends and written marks while their receipt describes the current revision. An affected active voice takes precedence over another voice or staff. A tie with a visible endpoint in the active voice can keep the requested view. After a submit, the session resolves the original window origin, count and caret request on the current grid. A restored bar uses its requested onset or numbered edge. A named bar that is still absent uses its last known position at the start of the corresponding surviving bar. An edit still needs valid current targets, or an exact receipt retry.

Paste and clearing leave the destination's staff markings in place. An insertion before bar 1 gives the new opening bar the destination’s key and clef and its staff-wide and voice-scoped dynamics in force at the opening. This also applies when Paste inserts new bars before bar 1. The original marks stay attached to their measures. The remaining inserted bars inherit context from the new opening. Managed projects record the opening insertion with a dedicated operation kind. The snapshot format and existing operation encodings stay compatible. An earlier reader may refuse a project that contains the new operation. Deletion restores inherited clefs, written keys and effective staff or voice dynamics at the surviving successor in the same edit. Explicit successor marks take precedence. A constant performance tempo stays with the project. Grid operations that would discard a written tempo or shift position-dependent performance tempo are refused.

## Supported profile and limits

The host supports one pitched or fretted part or [two to eight eligible guitar and bass tracks](track-session.md#whole-bars), ordinary written events and complete metered bars in linear performance order. The gesture and its resource limits apply to all parts together. Scores with audio media, repeat marks, reordered form, grace events or unpitched percussion receive a specific refusal for whole-bar editing. The same applies to selected pickups, incompatible replacement meters and deletion of the last measure. One gesture is limited to 64 bars, 256 commands, 1,024 new measure, event or note IDs and 16 tones per copied chord. The writer also checks the managed envelope, result and snapshot limits. First Save checks the canonical snapshot of a scratch score before adopting it.

An occupied compatible Paste returns `replaceRequired`. Other valid-but-disallowed requests return a stable refusal with a corrective message. Broken envelopes use the existing call error path and a wrong expected revision uses the stale reply. A refusal preserves the current music, history, caret and clipboard. Storage uncertainty stays on the writer's existing fenced path.

## Linux checks

Run from the application root.

```sh
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --test measures
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --release --test measures
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --test song
```

The measure suite uses the original guitar MusicXML fixture and disposable projects. It checks literal pitches and fret positions, the MIDI plan, identity independence, transaction and retry behavior, clean reopen in a fresh process, bounds, stale names, mixed meters and surviving staff context. Browser and native window interaction have separate qualification gates.
