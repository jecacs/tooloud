use super::{Error, Snapshot, digest};
use librecompose_project_core::{
    FrettedArticulation::{
        ArtificialHarmonic, Ghost, NaturalHarmonic, TremoloEighth, TremoloSixteenth,
        TremoloThirtySecond,
    },
    StructureError,
};

// Canonical format-1 payload written by the previous application from an
// original quarter note on the first guitar string at fret seven.
const ORDINARY: &str = include_str!("../../tests/fixtures/ordinary-guitar-v1.json");
const LAST_FIELD: &str = r#""stop":[1,7],"written":null"#;

fn load(wire: &str) -> Result<Snapshot, Error> {
    Snapshot::load(wire.as_bytes().to_vec(), digest(wire.as_bytes()))
}

fn marked(fields: &str) -> String {
    ORDINARY.replacen(LAST_FIELD, &format!("{LAST_FIELD},{fields}"), 1)
}

#[test]
fn previous_ordinary_snapshot_and_fretted_marks_use_the_same_note_record() {
    let source = load(ORDINARY).unwrap();
    assert_eq!(source.payload.as_ref(), ORDINARY.as_bytes());
    let ordinary = source.project.describe_notes().next().unwrap();
    assert_eq!(ordinary.midi(), Some(71));
    assert_eq!(ordinary.fingering().unwrap().fret().get(), 7);
    assert_eq!(ordinary.articulation(), None);

    for (name, expected) in [
        ("ghost", Ghost),
        ("natural_harmonic", NaturalHarmonic),
        ("artificial_harmonic", ArtificialHarmonic),
        ("tremolo_eighth", TremoloEighth),
        ("tremolo_sixteenth", TremoloSixteenth),
        ("tremolo_thirty_second", TremoloThirtySecond),
    ] {
        let wire = marked(&format!(r#""articulation":"{name}""#));
        let saved = load(&wire).unwrap();
        assert_eq!(saved.payload.as_ref(), wire.as_bytes());
        let note = saved.project.describe_notes().next().unwrap();
        assert_eq!(note.articulation(), Some(expected));
        assert_eq!(note.event, ordinary.event);
        assert_eq!(note.fingering(), ordinary.fingering());
        assert_eq!(note.sounding(), ordinary.sounding());
        assert_eq!(note.written(), ordinary.written());
    }
}

#[test]
fn snapshots_refuse_malformed_and_musically_invalid_marked_records() {
    for fields in [
        r#""articulation":null"#,
        r#""articulation":{"ghost":null}"#,
        r#""articulation":["ghost"]"#,
        r#""articulation":"naturalHarmonic""#,
        r#""articulation":"tremolo_quarter""#,
        r#""articulation":"ghost","articulation":"natural_harmonic""#,
        r#""articulation":"ghost","harmonic":{"key":83,"touch":7}"#,
        r#""articulation":"gh\u006fst""#,
    ] {
        let wire = marked(fields);
        assert!(load(&wire).is_err(), "{fields}");
    }

    for fields in [
        r#""let_ring":true,"articulation":"ghost""#,
        r#""palm_mute":true,"articulation":"ghost""#,
        r#""articulation":"ghost","vibrato":"slight""#,
        r#""articulation":"ghost","bend":[[0,0],[100,4]]"#,
    ] {
        assert!(
            matches!(
                load(&marked(fields)),
                Err(Error::Invalid("conflicting note marks"))
            ),
            "{fields}"
        );
    }

    // D sharp at fret 11 is an ordinary valid stop on this 22-fret neck.
    // The artificial touch at 23 cannot be played.
    let past_neck = marked(r#""articulation":"artificial_harmonic""#).replacen(
        r#""sounding":["b","natural",4],"stop":[1,7]"#,
        r#""sounding":["d","sharp",5],"stop":[1,11]"#,
        1,
    );
    assert!(matches!(
        load(&past_neck),
        Err(Error::Structure(StructureError::InvalidArticulationTarget(
            _
        )))
    ));

    let too_short = marked(r#""articulation":"tremolo_eighth""#).replacen(
        r#""rhythm":["quarter",0,null]"#,
        r#""rhythm":["eighth",0,null]"#,
        1,
    );
    assert!(matches!(
        load(&too_short),
        Err(Error::Structure(StructureError::TremoloPickingTooShort(_)))
    ));

    let shared = marked(r#""articulation":"natural_harmonic""#).replacen(
        r#""articulation":"natural_harmonic"}]}"#,
        r#""articulation":"natural_harmonic"}],"tremolo_bar_vibrato":"slight"}"#,
        1,
    );
    assert!(matches!(load(&shared), Err(Error::Structure(_))));
}
