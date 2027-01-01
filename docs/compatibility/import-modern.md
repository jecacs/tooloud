# Editable Guitar Pro import

Import reviews the original source before offering to open a new tab. The [GP7 and GP8 track profile](gp-track-source.md) supports one to eight standard six-string guitars, each with zero capo, one staff and voice, treble clef with octave-down guitar transposition, and supported ordinary written rhythm. The [GP7 and GP8 paired acoustic profile](gp8-paired-voices.md) admits two complete voices on one guitar with an explicit version and scoped dynamics on both lanes. Several acoustic guitars can also [combine one or two original voices per track](gp-ensemble.md) under a common checked profile. GP5 and GP6 keep their original single-guitar rules. Each scored occurrence supplies its own note and event identities, including occurrences that reuse a source definition. A chord symbol requires a unique diagram reference and independent sounded notes on its beat.

GP7 and GP8 require a checked ZIP directory and the canonical `Content/score.gpif` member. The original source identity covers the complete archive. Its format and any version come from GPIF declarations. The outer `VERSION` member identifies the container. A Guitar Pro data descriptor may reverse its two size fields when both sizes, the member extent, the local header fields, the directory, and decompression and checksum checks agree. MusicXML archives use the strict standard descriptor order. GP6 uses a checked filesystem and legacy guitar transposition fields. Its version can be absent.

The [editable written rhythm profile](s3-import.md#editable-written-rhythm-on-linux) keeps exact written bases, dots and 3:2 triplets after GPIF validation. Rhythm definitions and references need complete, unambiguous fields. The GP5 and GPX source readers still have their own acceptance rules. The profile includes double-dotted 128ths in ordinary time and as 3:2 triplets. Other ratios stay review-only when the source reader can preserve them.

A [GP7 bend](gp-bends.md) can open with its original timing on a single stopped tone. The profile includes pre-bends and single-note releases.

The [ordinary tie profile](tie-import.md) keeps supported ties within and across written bars. The GPIF roles and physical stops must agree with the pinned reader and the reconstructed session score. GP5 and GPX retain their existing tie restrictions.

The review lists omitted source labels, chord diagrams, page and staff layout, tuning label and spelling preferences, scale and beaming, known inactive preferences, MIDI routing and static guitar preset settings. The editor keeps the independently encoded notes and rests. An explicit opening quarter-note rate from a qualified version 5, 6, 7 or 8 guitar score becomes the exact project playback rate. The printed metronome marking and any source tempo label or visibility preference are omitted. The ordinary single-voice profile keeps uniform explicit dynamics as staff marks. A [qualified GP7 guitar](gp7-dynamics.md) can also change the level between beats, including on written rests. The [paired acoustic profile](gp8-paired-voices.md) checks each voice separately at one shared level. The editor recreates [written signs](written-dynamics.md) on note attacks. Placement can differ and a rest or gap can retain a mark without a printed sign. Qualified GP5 can keep a final contiguous unfilled tail as a gap.

Changes in written tempo, dynamics beyond these profiles, tempo ramps, active playback preferences, unsupported guitar techniques and unrepresentable markings remain review-only or cause a structural refusal. Contradictions in source position, spelling, instrument or transposition may prevent projection. Chord diagrams cannot supply missing sounded notes. MusicXML and unidentified GP-family scores keep their existing marking policy. An unidentified GP-family score with a chord symbol remains available in review and cannot replace the current score. The [import worker limits](s3-import.md#resource-and-protocol-bounds), [preview scope](song-preview.md#scope-and-limits) and [storage contract](song-storage.md) apply.

An otherwise eligible ordinary GP5, GP6, GP7 or GP8 score can open with a checked, explicit minor key declaration. The key signature and written notes are preserved. The review identifies the first minor bar and explains that the mode label is omitted. The separate profiles for [changing dynamics](gp7-dynamics.md), [paired voices](gp8-paired-voices.md) and verified techniques keep their own key and routing requirements.

See [track qualification](gp-track-qualification.md) for the later multipart checks.

## Standard guitar with Overdrive

An explicitly declared GP8 score can contain a static electric guitar preset with MIDI program 29. The [preset reader](../../apps/desktop/session/src/import/gp/modern/sound.rs) checks the pitched electric instrument, one factory sound, its path, zero bank, pickup settings and an ordered three-effect chain together. The gain, amp and EQ values must be finite and in range. An opening sound selection must identify that same sound. A missing setting, contradictory instrument or later sound change cannot qualify through this profile.

The [score reader](../../apps/desktop/session/src/import/gp/modern.rs) accepts a plain zero in the inactive multivoice display field for an explicit GP8 score. It still checks how many voices each bar contains. An electric guitar with a second populated voice stays outside this profile even when the display flag is off. Only the [paired acoustic profile](gp8-paired-voices.md#qualified-source) can qualify two populated voices.

Review lists omitted presentation, sound and routing information. Acceptance preserves supported notation and fingering. The editor uses its own preview instrument. A score that parses successfully can still be review-only when the session cannot faithfully edit its rhythm, tuning or markings. The original source stays intact.

The [worker and project tests](../../apps/desktop/session/tests/import_modern.rs) exercise a standard open first string with three rests. The note sounds E4 and appears as E5 on the staff. Negative cases cover missing and conflicting settings, malformed or active flags and unsupported musical data.

## Electric guitars with six to nine strings

The Linux importer can also open a single six- through nine-string electric guitar with an alternate tuning. The score must explicitly declare GP8, the [checked electric instrument and static factory preset](#standard-guitar-with-overdrive), 24 frets, zero capo and zero partial capo, and one inactive partial-capo flag per string. The profile uses one treble staff written an octave above sound and one voice. All other musical checks still apply. The open pitches must lie between MIDI 0 and 91 so that fret 24 fits both views. The same setup also identifies an electric guitar in standard tuning. A preset name or MIDI program alone cannot do so.

The [source check](../../apps/desktop/session/src/import/gp/preflight/track.rs) and [second reader](../../apps/desktop/import/read-gp.mjs) verify ordered tuning and physical string references. On a nine-string guitar the lowest source index maps to string 9. The mapping follows position even when two strings have the same pitch or their pitches cross. The [projection](../../apps/desktop/session/src/import/gp/projection.rs) keeps the staff lines, chord tones, rests and independent attacks. Populated chord diagrams on extended necks remain outside this profile.

The worker includes optional electric setup evidence with its internal qualification record. The [session](../../apps/desktop/session/src/import/build.rs) checks the source identity, declared version, setup, tuning, staff and stops against the projected music before granting electric editing. A different tuning on an unused string is still a mismatch. The report retains sound and display omissions. Acceptance uses the existing electric instrument and [project history](electric-tuning.md#saved-projects). No saved-project format change is needed.

[Regression cases](../../apps/desktop/session/tests/import_modern.rs) include Drop D, seven, eight and nine strings, duplicate and crossed pitches, chord membership and both outside strings at fret 24. A partial capo, an out-of-range stop or contradictory setup cannot gain editing through this path. Multipart guitar setup still requires standard six-string tuning.

## Linux evidence

| Input | Score found | Import and edit checks |
|---|---|---|
| GP7 with staff-bar scale | Version 7, 4 bars, 16 note occurrences | Review, accept, edit, preview, Undo/Redo, save, reopen |
| GP7 with reversed ZIP descriptors | Version 7, 6 bars, 24 note occurrences | Review, accept, edit, preview, Undo/Redo, save, reopen |
| GP8 with chord diagrams | Version 8.1.0, 2 bars, 10 note occurrences | Review, accept, edit, preview, Undo/Redo, save, reopen |
| GP8 with chord diagrams and reversed ZIP descriptors | Version 8.1.4, 1 bar, 20 note occurrences | Review, accept, edit, preview, Undo/Redo, save, reopen |
| GP7 with a tempo label and forte | Version 7, 1 bar, 6 note occurrences | Review, accept, edit, preview, Undo/Redo, save, reopen |

These read-only technical cases were checked in place. The authored source counts, durations, written pitches and stops agreed with the accepted session. Each fret edit kept the other notes and their identities, updated the MIDI preview plan and survived two explicit saves and a checked reopen. An original non-120 quarter-note control confirms that the importer uses the authored value. The automated test fixtures use original notes and rests.

```sh
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --test import_modern --test import_gp --test import
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --release --test import_modern --test import_gp --test import
```

The [regression tests](../../apps/desktop/session/tests/import_modern.rs) exercise descriptor checks, strict MusicXML behavior, conflicting source facts, diagram resolution, supported and changing dynamics, authored and absent tempo, and edited wire records. The round trips use the supervised worker and Linux stdio session with a disposable project library. Native windows, physical audio and Apple Silicon require separate qualification.
