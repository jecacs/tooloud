# Guitar Pro import diagnostics

The import review identifies why an inspected score is unavailable for editing. A dynamic outside the supported per-part pattern points to the first incompatible source beat on that guitar. A sounding beat with no explicit level in an otherwise marked part still requires review. A change at a written rest can open in the [GP7 single-guitar profile](gp7-dynamics.md). Where uniform dynamics are required, the same change remains a reason for review. Unmarked rests and parts with no explicit dynamics are allowed. A uniform dynamic remains editable in an otherwise qualified file.

An additional tempo mark or a single tempo placed after the opening of the score identifies the affected conductor bar. The existing multipart tempo refusal is fatal. A recoverable single-guitar review keeps the authored tempo and dynamic facts. Independent source losses such as vibrato precede these qualification messages. An incompatible dynamic can be the primary cause even when the file contains a supported Let ring marking.

Missing first voices, additional voices and voice references reused across staff bars have distinct fatal messages. A missing voice requires an explicit source correction. Brush and pick stroke details identify the beat when the source includes a recognized direction. The review also reports unsupported GP5 note flags without interpreting their musical meaning.

The [editable import profile](import-modern.md) and [host reconstruction checks](gp-track-qualification.md) govern approval. The review keeps its existing bounds and omitted count.

## Beaming and beat instructions

For a [supported GP7 grouping](gp-beaming.md), the review reports that the editor uses its own layout. A blank measure at the end keeps its place. An unsupported master field can still block that import. A [plain beat instruction](gp-beat-text.md) stays with its written attack. Text mixed with other unsupported fields cannot make the rest of the source editable.

## Pick direction

A [qualifying GP7 score](gp-pick-stroke.md) opens with the written direction on each marked attack. The review explains how preview handles the two directions. A brush stroke, an ambiguous direction or a mark on a rest cannot qualify. A pick mark beside an unsupported field still leaves that field subject to review.

## Slides and legato

For [eligible GP7 files](gp-transitions.md), the review allows opening the written connections, including an adjacent pair across a bar line. When a different note also carries supported vibrato, the review explains both preview effects. A mark on the linked note itself prevents opening the combination. Other slide types, missing Hammer-on or Pull-off endpoints, and ambiguous or conflicting declarations remain outside that profile. A reader can infer a destination even if a required declaration is absent. The import checks the original declarations as well.

## Vibrato

For a [qualifying GP7 or GPX score](gp-vibrato.md), the review explains that the editor keeps written vibrato and the [preview](vibrato-preview.md) moves the pitch of marked notes. Outside that profile, the review of a GP6 or GP7 file names the vibrato that each guitar declares. Note vibrato is marked on a note. Tremolo-bar vibrato is marked on a beat. The parentheses list the recognized strengths, `Slight` and `Wide`. A guitar with one mark of each kind can report:

> This track declares note vibrato (Slight) and tremolo-bar vibrato (Wide). These markings are outside the editable profile for this file. The location shows the first recognized vibrato declaration.

The message covers the whole track. When both strengths are listed, the track declares each of them at least once. The review does not choose between competing marks, count notes or claim that the gestures sound together. The location is the first recognized declaration in written order on that guitar.

A missing or unknown strength keeps its own profile message and never changes the vibrato message or its location. The identified format decides the wording, not the version number. A file that is identified as GP6 or GP7 names its vibrato even without a `GPVersion`. GP8 files and Guitar Pro files whose format cannot be identified keep the general vibrato message.

Files with vibrato outside the supported profile stay in review. If the score also has a blank ending or a tie, the vibrato message can become the reason for refusing the whole file. Note vibrato on a tied note is refused as a tie.

## Linux checks

Run the [diagnostic cases](../../apps/desktop/session/tests/import_diagnostics.rs) from the repository root with the locked desktop dependencies. The [GP6 cases](../../apps/desktop/session/tests/import_legacy.rs) check vibrato in uncompressed and compressed files. The fixtures vary original generated controls. They exercise the bounded worker, reconstruction and explicit acceptance in the headless session.

```sh
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline \
  --test import_diagnostics --test import_legacy --test import_modern --test import_tracks
```
