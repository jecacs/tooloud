# Guitar Pro import diagnostics

The import review identifies why an inspected score is unavailable for editing. A dynamic outside the supported per-part pattern points to the first incompatible source beat on that guitar. A sounding beat with no explicit level in an otherwise marked part still requires review. A change at a written rest can open in the [GP7 single-guitar profile](gp7-dynamics.md). Where uniform dynamics are required, the same change remains a reason for review. Unmarked rests and parts with no explicit dynamics are allowed. A uniform dynamic remains editable in an otherwise qualified file.

An additional tempo mark or a single tempo placed after the opening of the score identifies the affected conductor bar. The existing multipart tempo refusal is fatal. A recoverable single-guitar review keeps the authored tempo and dynamic facts. Independent source losses such as vibrato precede these qualification messages. An incompatible dynamic can be the primary cause even when the file contains a supported Let ring marking.

Missing first voices, additional voices and voice references reused across staff bars have distinct fatal messages. A missing voice requires an explicit source correction. Brush and pick stroke details identify the beat when the source includes a recognized direction. The review also reports unsupported GP5 note flags without interpreting their musical meaning.

The [editable import profile](import-modern.md) and [host reconstruction checks](gp-track-qualification.md) govern approval. The review keeps its existing bounds and omitted count.

## Linux checks

Run the [diagnostic cases](../../apps/desktop/session/tests/import_diagnostics.rs) from the repository root with the locked desktop dependencies. The fixtures vary original generated controls. They exercise the bounded worker, reconstruction and explicit acceptance in the headless session.

```sh
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline \
  --test import_diagnostics --test import_modern --test import_tracks
```
