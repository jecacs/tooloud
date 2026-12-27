# Editable imported guitar ties on Linux

MusicXML, MXL and explicitly versioned GP7 or GP8 scores can open with ordinary ties in the supported guitar profile. Review the file and choose **Open imported score**. On a tied chord, select its linked staff head or TAB fret. The editor keeps the tie on that string through the bar line and preserves separate attacks on the other strings. Edit a neighboring fret, undo, redo, save and reopen the same project. To change one edge, select its first tone and [toggle Tie](../../apps/desktop/README.md#tie-two-notes). An edit that leaves either end incompatible is refused atomically.

## Supported sources

- MusicXML and MXL use their checked sound and notation markers. When both forms are present their roles must agree. Each edge must connect ordinary notes at contiguous written times in the same lane, with the same exact sounding spelling and an explicit, matching string and fret. Ties in unsupported structures such as repeats stay in the review projection when the core can preserve them safely.
- GP7 and GP8 use one empty direct `Tie` element on each source note with exactly `origin` and `destination`. The values are lowercase `true` or `false`. A head has origin only, a middle has both roles and a tail has destination only. At least one role must be true. Consecutive checked occurrences must agree on their physical string, fret, concert and written spelling. The same definition may supply two complete chains at different written positions. Each occurrence receives its own identity.
- GP ties require one staff and voice per guitar, supported linear form, complete written bars around the chain, and ordinary unmarked endpoints. Orphans, gaps, intervening rests, repeats, pickups, duplicated strings, malformed markers and contradictory pitch or fingering prevent editable admission. Qualified marks on unrelated notes keep their separate behavior. [Checked GP8 electric setups](import-modern.md#electric-guitars-with-six-to-nine-strings) include ties on physical strings seven through nine. GP5 and GP6 keep their existing tie refusals.

The GP worker compares the original source occurrences with the pinned reader's actual reciprocal note links before projecting ties. It checks physical strings even when chord tones arrive in a different order. The session then checks the worker's bounded optional evidence against the reconstructed score, including the source format, explicit version, complete file identity, endpoint roles, written positions and stops. It can check internal agreement within the worker response. The common project validates exact contiguity and tie identity.

## Session compatibility

Build and distribute the session, import worker and GP adapter from the same revision. The temporary candidate stays on schema 5. A worker report uses the private `gpTieOccurrences` capability to declare its checked GP tie evidence. Untied candidates and sidecar responses omit tie evidence. A strict older reader can refuse the new optional evidence on a tied candidate. Saved projects contain ordinary core ties and require no storage migration. Rolling back import support does not remove ties already saved in a project.

## Linux checks

The [synthetic worker tests](../../apps/desktop/session/tests/import_ties.rs) exercise reordered chords, GP7 and GP8, malformed and tampered wire cases, the existing GPX refusal, a second qualified track, and physical strings seven through nine. The [mounted window checks](../../apps/desktop/test/import-ties.chrome.ts) select staff and TAB heads and frets, including tied triplets across bars 16–17 and a distinct unison on another string. They exercise explicit approval, neighboring edits, toggle, history and reopening.

```sh
m=apps/desktop/session/Cargo.toml
cargo test --manifest-path "$m" --locked --offline --test import_ties --test import_modern --test import_rhythm
cargo build --manifest-path "$m" --locked --offline --bins
npm run test:chrome -- apps/desktop/test/import-ties.chrome.ts apps/desktop/test/ties.chrome.ts
```
