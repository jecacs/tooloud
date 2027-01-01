use super::*;
use crate::{Writer, fixture};

const LINEAGE: &str = "02020202020202020202020202020202";
const EVENT: &str = "00000000000000000000000000000008";
const NOTE: &str = "00000000000000000000000000000009";

fn request(intent: Intent) -> Request {
    Request {
        scope: Scope {
            project: ProjectId::new(1).unwrap(),
            lineage: LineageId([2; 16]),
        },
        session: SessionId::new(3).unwrap(),
        operation: OperationId::new(4).unwrap(),
        expected: Revision::INITIAL,
        intent,
    }
}

fn envelope(endpoint: &str) -> Vec<u8> {
    format!(
        r#"{{"project":"00000000000000000000000000000001","lineage":"{LINEAGE}","session":"00000000000000000000000000000003","operation":"00000000000000000000000000000004","expected":0,"endpoint":{endpoint}}}"#
    )
    .into_bytes()
}

fn record(envelope: Vec<u8>, result: &str) -> Recorded {
    let result = result.as_bytes().to_vec();
    let checksum = record_digest(&envelope, &result);
    Recorded {
        envelope,
        result,
        checksum,
    }
}

#[test]
fn legacy_edit_endpoints_keep_their_canonical_bytes() {
    let event = EventId::new(8).unwrap();
    let note = NoteId::new(9).unwrap();
    let staff = StaffId::new(5).unwrap();
    let measure = MeasureId::new(6).unwrap();
    let voice_number = VoiceNumber::new(1).unwrap();
    let voice = VoiceSlot::new(staff, voice_number);
    let at = MeasurePosition::new(measure, LocalOffset::ZERO);
    let value = WrittenValue::new(NoteValue::Quarter, 0).unwrap();
    let input = NoteInput::Fret {
        fingering: Fingering::new(StringNumber::new(1).unwrap(), Fret::new(3)),
        key: KeySignature::new(0).unwrap(),
    };
    let written = SpelledPitch::new(Step::G, Alteration::Natural, 5).unwrap();
    let part = PartId::new(7).unwrap();
    let later = NoteId::new(10).unwrap();
    let slot = r#"["00000000000000000000000000000005",1]"#;
    let position = r#"["00000000000000000000000000000006",[0,1]]"#;
    let duration = r#"["quarter",0,null]"#;
    let fret = r#"{"fret":[[1,3],0]}"#;
    let cases = [
        (
            Edit::InsertNote {
                voice,
                at,
                value,
                input,
            },
            format!(r#"{{"insert_note":[{slot},{position},{duration},{fret}]}}"#),
        ),
        (
            Edit::InsertRest { voice, at, value },
            format!(r#"{{"insert_rest":[{slot},{position},{duration}]}}"#),
        ),
        (
            Edit::AddChordTone { event, input },
            format!(r#"{{"add_chord_tone":["{EVENT}",{fret}]}}"#),
        ),
        (
            Edit::ChangeWrittenPitch {
                note,
                written,
                string: None,
            },
            format!(r#"{{"change_written_pitch":["{NOTE}",["g","natural",5],null]}}"#),
        ),
        (
            Edit::ChangeDuration { event, value },
            format!(r#"{{"change_duration":["{EVENT}",{duration}]}}"#),
        ),
        (
            Edit::DeleteEvent { event },
            format!(r#"{{"delete_event":"{EVENT}"}}"#),
        ),
        (
            Edit::DeleteMeasure { measure },
            r#"{"delete_measure":"00000000000000000000000000000006"}"#.into(),
        ),
        (
            Edit::DeletePart { part },
            r#"{"delete_part":"00000000000000000000000000000007"}"#.into(),
        ),
        (
            Edit::MovePart { part, before: None },
            r#"{"move_part":["00000000000000000000000000000007","append"]}"#.into(),
        ),
        (
            Edit::AddVoice {
                staff,
                voice: VoiceNumber::new(2).unwrap(),
            },
            r#"{"add_voice":["00000000000000000000000000000005",2]}"#.into(),
        ),
        (
            Edit::RemoveTie {
                from: note,
                to: later,
            },
            format!(r#"{{"remove_tie":["{NOTE}","0000000000000000000000000000000a"]}}"#),
        ),
    ];
    for (edit, literal) in cases {
        let expected = request(Intent::Edit(vec![edit]));
        let bytes = envelope(&format!(r#"{{"edit":[{literal}]}}"#));
        assert_eq!(Request::from_bytes(&bytes).unwrap(), expected, "{literal}");
        assert_eq!(expected.to_bytes().unwrap(), bytes, "{literal}");
    }
}

#[test]
fn legacy_history_and_save_effects_stay_canonical_and_check_their_endpoint() {
    let tx = |id| Transaction {
        session: SessionId::new(3).unwrap(),
        id: TransactionId::new(id).unwrap(),
    };
    let version = VersionId {
        lineage: LineageId([2; 16]),
        generation: 7,
    };
    let digest = "05".repeat(32);
    let transaction = "0000000000000000000000000000000b";
    let original = "0000000000000000000000000000000c";
    let cases = [
        (
            Intent::Undo,
            r#""undo""#.to_owned(),
            Effect::Undone(tx(11), tx(12)),
            format!(r#"{{"undone":["{transaction}","{original}"]}}"#),
            1,
        ),
        (
            Intent::Redo,
            r#""redo""#.to_owned(),
            Effect::Redone(tx(11), tx(12)),
            format!(r#"{{"redone":["{transaction}","{original}"]}}"#),
            1,
        ),
        (
            Intent::Restore(version),
            format!(r#"{{"restore":["{LINEAGE}",7]}}"#),
            Effect::Edited(tx(11), vec![]),
            format!(r#"{{"edited":["{transaction}",[]]}}"#),
            1,
        ),
        (
            Intent::Save([5; 32]),
            format!(r#"{{"save":"{digest}"}}"#),
            Effect::Saved(version),
            format!(r#"{{"saved":["{LINEAGE}",7]}}"#),
            0,
        ),
        (
            Intent::Discard([5; 32]),
            format!(r#"{{"discard":"{digest}"}}"#),
            Effect::Discarded,
            r#""discarded""#.into(),
            0,
        ),
    ];
    for (intent, endpoint, effect, result, revision) in cases {
        let request = request(intent);
        let bytes = envelope(&endpoint);
        let output = format!(r#"{{"revision":{revision},"generation":7,"effect":{result}}}"#);
        let receipt = Receipt::at(&request, 7, Revision::new(revision), effect);
        assert_eq!(request.to_bytes().unwrap(), bytes);
        assert_eq!(
            record(bytes.clone(), &output).validate().unwrap(),
            (request, receipt.clone())
        );
        assert_eq!(
            Recorded::new(bytes.clone(), &receipt).unwrap().result,
            output.as_bytes()
        );
        let wrong_effect = if matches!(receipt.effect, Effect::Discarded) {
            r#""unchanged""#
        } else {
            r#""discarded""#
        };
        let wrong_endpoint =
            format!(r#"{{"revision":{revision},"generation":7,"effect":{wrong_effect}}}"#);
        assert!(matches!(
            record(bytes, &wrong_endpoint).validate(),
            Err(Error::Invalid("receipt endpoint mismatch"))
        ));
    }

    let restore = envelope(&format!(r#"{{"restore":["{LINEAGE}",7]}}"#));
    let unchanged = r#"{"revision":0,"generation":7,"effect":"unchanged"}"#;
    let (unchanged_request, unchanged_receipt) =
        record(restore.clone(), unchanged).validate().unwrap();
    assert_eq!(unchanged_request, request(Intent::Restore(version)));
    assert_eq!(unchanged_receipt.effect, Effect::Unchanged);
    assert_eq!(
        Recorded::new(restore, &unchanged_receipt).unwrap().result,
        unchanged.as_bytes()
    );

    let save = envelope(&format!(r#"{{"save":"{digest}"}}"#));
    let zero = "0".repeat(32);
    let other = "01".repeat(16);
    for (lineage, generation, reason) in [
        (LINEAGE, 8, "Save receipt version"),
        (other.as_str(), 7, "Save receipt version"),
        (zero.as_str(), 7, "saved version identity"),
        (LINEAGE, 0, "saved version identity"),
    ] {
        let wrong = format!(
            r#"{{"revision":0,"generation":7,"effect":{{"saved":["{lineage}",{generation}]}}}}"#
        );
        assert!(
            matches!(record(save.clone(), &wrong).validate(), Err(Error::Invalid(actual)) if actual == reason)
        );
    }
    let valid = format!(r#"{{"revision":0,"generation":7,"effect":{{"saved":["{LINEAGE}",7]}}}}"#);
    let noncanonical = format!(" {valid}");
    assert!(matches!(
        record(save.clone(), &noncanonical).validate(),
        Err(Error::Invalid("noncanonical receipt"))
    ));
    let unscoped = String::from_utf8(save)
        .unwrap()
        .replace(LINEAGE, &zero)
        .into_bytes();
    assert!(matches!(
        record(unscoped, &valid).validate(),
        Err(Error::Invalid("operation lineage"))
    ));
}

#[test]
fn legacy_assignment_tags_confirm_only_the_requested_assignments() {
    let voice = VoiceSlot::new(StaffId::new(5).unwrap(), VoiceNumber::new(1).unwrap());
    let at = MeasurePosition::new(MeasureId::new(6).unwrap(), LocalOffset::ZERO);
    let value = fixture::quarter();
    let input = NoteInput::Fret {
        fingering: Fingering::new(StringNumber::new(1).unwrap(), Fret::new(3)),
        key: KeySignature::new(0).unwrap(),
    };
    let event = EventId::new(8).unwrap();
    let note = NoteId::new(9).unwrap();
    let tx = Transaction {
        session: SessionId::new(3).unwrap(),
        id: TransactionId::new(11).unwrap(),
    };
    let cases = [
        (
            Edit::InsertNote {
                voice,
                at,
                value,
                input,
            },
            Assigned::Note(event, note),
            format!(r#"{{"note":["{EVENT}","{NOTE}"]}}"#),
            format!(r#"{{"rest":"{EVENT}"}}"#),
        ),
        (
            Edit::InsertRest { voice, at, value },
            Assigned::Rest(event),
            format!(r#"{{"rest":"{EVENT}"}}"#),
            format!(r#"{{"note":["{EVENT}","{NOTE}"]}}"#),
        ),
        (
            Edit::AddChordTone { event, input },
            Assigned::ChordTone(event, note),
            format!(r#"{{"chord_tone":["{EVENT}","{NOTE}"]}}"#),
            format!(r#"{{"chord_tone":["00000000000000000000000000000007","{NOTE}"]}}"#),
        ),
        (
            Edit::InsertMeasure {
                before: None,
                meter: TimeSignature::COMMON_TIME,
            },
            Assigned::Measure(MeasureId::new(8).unwrap()),
            format!(r#"{{"measure":"{EVENT}"}}"#),
            format!(r#"{{"rest":"{EVENT}"}}"#),
        ),
    ];
    let result = |assignment: &str| {
        format!(
            r#"{{"revision":1,"generation":7,"effect":{{"edited":["0000000000000000000000000000000b",[{assignment}]]}}}}"#
        )
    };
    for (edit, assigned, literal, forged) in cases {
        let request = request(Intent::Edit(vec![edit]));
        let bytes = request.to_bytes().unwrap();
        let correct = result(&literal);
        let receipt = Receipt::at(
            &request,
            7,
            Revision::new(1),
            Effect::Edited(tx, vec![assigned]),
        );
        assert_eq!(
            record(bytes.clone(), &correct).validate().unwrap(),
            (request, receipt.clone())
        );
        assert_eq!(
            Recorded::new(bytes.clone(), &receipt).unwrap().result,
            correct.as_bytes()
        );
        for assignment in [&forged, ""] {
            assert!(matches!(
                record(bytes.clone(), &result(assignment)).validate(),
                Err(Error::Invalid("edit receipt assignments"))
            ));
        }
    }
    let add_part = request(Intent::Edit(vec![Edit::AddPart {
        instrument: FrettedInstrument::standard_guitar(Capo::NONE).unwrap(),
    }]));
    let bytes = add_part.to_bytes().unwrap();
    let literal = result(&format!(r#"{{"part":"{EVENT}"}},{{"staff":"{NOTE}"}}"#));
    let receipt = Receipt::at(
        &add_part,
        7,
        Revision::new(1),
        Effect::Edited(
            tx,
            vec![
                Assigned::Part(PartId::new(8).unwrap()),
                Assigned::Staff(StaffId::new(9).unwrap()),
            ],
        ),
    );
    assert_eq!(
        record(bytes.clone(), &literal).validate().unwrap(),
        (add_part, receipt.clone())
    );
    assert_eq!(
        Recorded::new(bytes, &receipt).unwrap().result,
        literal.as_bytes()
    );
}

#[test]
fn a_stored_rest_receipt_reopens_and_replays_its_original_assignment() {
    let directory = fixture::TempProject::new().unwrap();
    let fixture = fixture::Fixture::shared(120);
    let mut writer = Writer::create(
        directory.path(),
        fixture.project.clone(),
        &fixture.originals(),
    )
    .unwrap();
    let request = writer.request(
        fixture::op(1),
        Intent::Edit(vec![Edit::InsertRest {
            voice: fixture::voice(),
            at: fixture::at(3, 0),
            value: fixture::quarter(),
        }]),
    );
    let receipt = writer.submit(&request).unwrap();
    assert!(
        matches!(&receipt.effect, Effect::Edited(_, ids) if matches!(ids.as_slice(), [Assigned::Rest(_)]))
    );
    drop(writer);

    let mut reopened = Writer::open(directory.path()).unwrap();
    let generation = reopened.generation();
    assert!(reopened.recovery_offer().is_some());
    assert_eq!(reopened.submit(&request).unwrap(), receipt);
    assert_eq!(reopened.generation(), generation);
    assert_eq!(reopened.history(), (0, 0));
}
