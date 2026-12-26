# Written dynamics

[Write a dynamic](../../apps/desktop/README.md#write-a-dynamic) to set, replace or remove a mark at one exact staff position. The editor requires a selected note or chord on a single-voice staff to set a mark. It preserves note identity, fingering and articulations. A command uses the live session, expected revision, staff and measure names and the canonical local offset in quarter notes. The two edit variants are `setDynamic` with a required lowercase level and `removeDynamic` with no level.

The [session](../../apps/desktop/session/src/page.rs) projects the explicit marks on each bar. The [notation adapter](../../packages/notation-adapter/src/model.ts) prints an explicit sign at a matching attack, including the first written **mf** and consecutive identical marks. It does not invent a sign at a page break. A mark attached to a gap or rest still affects later music. The palette lists its exact position. Removal requires a single-voice staff and no voice-specific mark at that position. A voice-specific mark takes precedence for its voice and remains read-only.

## Playback

The most recent applicable mark supplies the base velocity for each attack. The absence of a mark defaults to 80. The [shared planner](../../crates/playback-plan/src/compile.rs) also applies articulation adjustments with a ceiling of 127. The [track mix](score-workspace.md#track-preview-mix) then balances the output without changing these values.

| Mark | ppp | pp | p | mp | mf | f | ff | fff |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Base velocity | 16 | 32 | 48 | 64 | 80 | 96 | 112 | 127 |

The score allows up to 16,384 marks per staff. Preview has its own aggregate limit of 65,536 marks across sounding parts. An edit that still fits the project can exceed this playback limit. Undo the last change or remove marks to return within it.

## Storage and older readers

The existing format 1 snapshot stores staff and voice markings. The [durable command record](../../crates/project-io/src/operation.rs) adds `remove_dynamic` alongside `set_dynamic`. A removal carries the staff, written position and optional voice scope. Older readers cannot decode the new operation. They can reject an open when the latest operation is a removal, even though the score snapshot is compatible. A later Save can make the current head readable again. Looking up the earlier removal still requires a compatible reader. Keep the session, renderer, window and writer from the same build.

The [bar clipboard](measure-session.md#grid-and-context) copies events and keeps the markings of the destination. Clearing a bar or deleting the last tone does not erase its staff marks. Deleting a measure preserves the existing rules for inherited marks at the next measure. The import profile remains unchanged. This delivery does not add custom source engraving or hairpins.

## Checks

The [writer](../../crates/project-io/tests/dynamic_edits.rs) and [session](../../apps/desktop/session/tests/dynamics.rs) tests cover canonical storage, recovery, velocity, replay and staff identity. The [adapter](../../packages/notation-adapter/test/dynamics.test.ts), [editor](../../apps/desktop/test/dynamics.test.ts) and [window](../../apps/desktop/test/dynamics.chrome.ts) tests cover explicit signs, targeting, Undo, replacement, stale input and reopening. Run the [desktop checks](../../apps/desktop/README.md#check-it) and the project writer suite with `cargo test --manifest-path crates/project-io/Cargo.toml --locked --offline`.
