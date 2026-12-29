# Guitar Pro track qualification

The desktop can open one to eight qualified GP7 or GP8 guitar tracks as one editable score after the musician accepts the import review. Multipart sources need a matching explicit GPIF version. In a multipart score each guitar has standard six-string tuning, zero capo, one octave-transposing treble staff and Voice 1. When any part also uses Voice 2, the entire score must satisfy the [paired track requirements](gp-ensemble.md#which-files-open). Every staff uses the shared measure grid and opening playback tempo. The track order comes from the source master track. The existing single-guitar profiles remain available.

For one explicitly identified GP8 track, the [electric setup checks](import-modern.md#electric-guitars-with-six-to-nine-strings) also allow a 24-fret neck with six to nine strings. The multipart rules below still apply when the score has several tracks.

## What the host checks

The bounded worker preflights the original bytes and checks the reader's projection against source facts. The supervisor independently binds the worker report to the uploaded bytes and file name. A matching content ID identifies the upload. Source claims about the format, version and supported musical features come from worker preflight. The host checks those claims against the returned envelope and reconstructs the projected score with the same project constructors used for other imports. [Worker supervision](../../apps/desktop/session/src/import_jobs.rs) · [GP adapter](../../apps/desktop/session/src/import/gp.rs)

For multipart editing the worker report must permit editing, the proof must name the same GP7 or GP8 format and the version must explicitly name that major. The one-voice track profile allows an omitted opening rate or empty dynamics entries. Scores combining multiple tracks and paired voices require one explicit opening rate and a checked uniform dynamics entry for every guitar in order. Reconstruction matches the shared opening quarter-note rate, each track's setup and notation, each note's part, staff, voice, measure and beat occurrence, and each staff's dynamics values, scope, count and positions. Every track must provide exactly one written key signature per measure, in measure order, and all tracks must agree at each measure. This allows shared key changes between measures. The whole score passes the existing exact timing, playability and resource checks with a single identity allocator. The GP5 final-measure exception applies only to its single-track profile. MusicXML and MXL multipart editing eligibility is unchanged. [Reconstruction](../../apps/desktop/session/src/import/build.rs)

A qualified opening rate plays from the project tempo map. In multipart scores each staff keeps its own uniform dynamics for playback. [Changing levels on one GP7 guitar](gp7-dynamics.md) require the host to match the exact staff marks against the worker’s ordered occurrence evidence, including marked rests. The editor prints [dynamic signs](written-dynamics.md) at matching note or chord attacks. The review identifies affected tracks and explains that the placement and appearance can differ from the source. It also reports the omitted source metronome marking when present. If qualification or later validation fails, the host keeps recoverable material available for review and disables editing. Refusing acceptance leaves the open project and its session history as they were. [Review and acceptance](../../apps/desktop/session/src/import_session.rs)

## Reproduce the checks

Run from the repository root using the [locked desktop setup](../../apps/desktop/README.md#set-up-once).

```sh
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline \
  --lib --test import --test import_gp --test import_legacy --test import_modern --test import_qualification
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --release \
  --lib --test import --test import_gp --test import_legacy --test import_modern --test import_qualification
```

The reconstruction tests check distinct dynamics on two original guitar parts, the shared tempo and key signatures, track and note associations, the permitted track count, and rejection of altered wire data. They include a shared key change and contradictory, missing, duplicate and reordered key signatures. The Linux worker test submits an original GP container through the real bounded worker before altering its projected envelope. These results cover score construction and review eligibility. Native window and hardware playback qualification require separate checks. [Qualification tests](../../apps/desktop/session/tests/import_qualification.rs) · [Original GP fixture](../../tests/fixtures/import/tracks/duo.gp)
