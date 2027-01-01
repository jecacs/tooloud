#![cfg(unix)]

use librecompose_desktop_session::Host;
use librecompose_project_core::{
    BeatText, Capo, InstrumentAssignment, Measure, MeasureId, Media, OperationId, Part, PartId,
    Project, ProjectId, SampleRate, Score, Source, SourceId, Staff, StaffId, TimeSignature,
    Timeline, Track, TrackId, Voice, VoiceNumber,
};
use librecompose_project_io::{Effect, Original, SaveStart, Writer};
use serde_json::{Value as Json, json};
use std::{
    fs::{self, DirBuilder},
    os::unix::fs::DirBuilderExt,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT_LIBRARY: AtomicU64 = AtomicU64::new(1);

struct Library(PathBuf);

impl Library {
    fn new() -> Self {
        loop {
            let serial = NEXT_LIBRARY.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "tooloud-saved-versions-{}-{serial}",
                std::process::id()
            ));
            match DirBuilder::new().mode(0o700).create(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => (),
                Err(error) => panic!("create private test library: {error}"),
            }
        }
    }

    fn slot(&self, id: &str) -> PathBuf {
        let path = self.0.join(id);
        DirBuilder::new().mode(0o700).create(&path).unwrap();
        path
    }

    fn host(&self) -> Host {
        Host::preview("01234567-89ab-4def-8123-456789abcdef".to_owned())
            .unwrap()
            .with_preview_library(self.0.clone())
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn call(host: &mut Host, request: Json) -> Json {
    serde_json::from_str(&host.answer(&request.to_string())).unwrap()
}

fn ok(host: &mut Host, request: Json) -> Json {
    let result = call(host, request);
    assert!(result.get("ok").is_some(), "{result}");
    result["ok"].clone()
}

fn error(host: &mut Host, request: Json, reason: &str) {
    let result = call(host, request);
    assert_eq!(result["error"]["reason"], reason, "{result}");
}

fn operation(id: u128) -> String {
    format!("{id:032x}")
}

fn page_request() -> Json {
    json!({"first":1,"count":8,"voice":1,"step":{"base":"quarter","dots":0}})
}

fn example(host: &mut Host, id: u128) -> Json {
    ok(
        host,
        json!({
            "call":"open","score":"guitar","page":page_request(),"documentOperation":operation(id)
        }),
    )
}

fn read(host: &mut Host, page: &Json) -> Json {
    ok(
        host,
        json!({"call":"read","session":page["score"]["session"],"page":page_request()}),
    )
}

fn project(page: &Json, mut action: Json) -> Json {
    action["call"] = json!("project");
    action["session"] = page["score"]["session"].clone();
    action["revision"] = page["score"]["revision"].clone();
    action
}

fn submit_request(page: &Json, id: u128, action: Json) -> Json {
    json!({
        "call":"submit",
        "intent":{"session":page["score"]["session"],"expected":page["score"]["revision"],
                  "operation":operation(id),"action":action},
        "page":page_request()
    })
}

fn submit(host: &mut Host, page: &Json, id: u128, action: Json) -> Json {
    let result = ok(host, submit_request(page, id, action));
    assert_eq!(result["reply"]["result"], "done", "{result}");
    result["page"].clone()
}

fn edit(host: &mut Host, page: &Json, id: u128, edit: Json) -> Json {
    submit(host, page, id, json!({"do":"edit","edits":[edit]}))
}

fn put(host: &mut Host, page: &Json, id: u128) -> Json {
    edit(
        host,
        page,
        id,
        json!({
            "do":"insertFret",
            "at":{"staff":page["staff"],"voice":1,"measure":page["score"]["measures"][0]["measure"],"onset":"0"},
            "value":{"base":"quarter","dots":0},"stop":{"string":1,"fret":0}
        }),
    )
}

fn refret(host: &mut Host, page: &Json, id: u128, fret: u8) -> Json {
    edit(
        host,
        page,
        id,
        json!({
            "do":"changeFret",
            "note":page["score"]["parts"][0]["staves"][0]["bars"][0]["voices"][0]["cells"][0]["notes"][0]["note"],
            "stop":{"string":1,"fret":fret}
        }),
    )
}

fn save_request(page: &Json, id: u128) -> Json {
    project(page, json!({"action":"save","operation":operation(id)}))
}

fn save(host: &mut Host, page: &Json, id: u128) -> Json {
    ok(host, save_request(page, id))
}

fn list(page: &Json) -> Json {
    project(page, json!({"action":"listVersions"}))
}

fn next(page: &Json, head: &Json, cursor: &Json) -> Json {
    project(
        page,
        json!({"action":"listVersions","head":head,"cursor":cursor}),
    )
}

fn open_slot(host: &mut Host, page: &Json, slot: &str) -> Json {
    ok(host, project(page, json!({"action":"open","id":slot})))
}

fn compare(page: &Json, head: &Json, before: &Json, after: &Json) -> Json {
    project(
        page,
        json!({"action":"compareVersions","head":head,"before":before,"after":after}),
    )
}

#[test]
fn explicit_saves_reopen_and_compare_one_changed_note() {
    let library = Library::new();
    let host = &mut library.host();
    let blank = example(host, 1);
    let at_zero = put(host, &blank, 100);
    let first = save(host, &at_zero, 101);
    let at_two = refret(host, &at_zero, 102, 2);
    let second = save(host, &at_two, 103);
    ok(
        host,
        project(
            &at_two,
            json!({
                "action":"closeProject","operation":operation(104),"discard":false
            }),
        ),
    );
    let launcher = example(host, 2);
    let reopened = ok(
        host,
        project(
            &launcher,
            json!({"action":"open","id":first["project"]["id"]}),
        ),
    );
    assert_eq!(reopened["kind"], "opened");
    let page = reopened["page"].clone();
    let before = &first["version"];
    let after = &second["version"];
    let listing = ok(host, list(&page));
    assert_eq!(
        listing,
        json!({
            "kind":"versions","session":page["score"]["session"],"revision":page["score"]["revision"],
            "head":after,"cursor":null,"versions":[before,after],"nextCursor":null
        })
    );
    let comparison = ok(host, compare(&page, after, before, after));
    let notes = &comparison["notes"];
    assert_eq!(notes["changed"], 1);
    assert_eq!(notes["added"], 0);
    assert_eq!(notes["removed"], 0);
    let change = &notes["sample"][0];
    assert_eq!(change["before"]["stop"], json!({"string":1,"fret":0}));
    assert_eq!(change["after"]["stop"], json!({"string":1,"fret":2}));
    assert_eq!(
        change["before"]["written"],
        json!({"step":"E","alteration":0,"octave":5})
    );
    assert_eq!(
        change["after"]["written"],
        json!({"step":"F","alteration":1,"octave":5})
    );
    assert_eq!(change["before"]["midi"], 64);
    assert_eq!(change["after"]["midi"], 66);
    assert_eq!(comparison["session"], page["score"]["session"]);
    assert_eq!(comparison["revision"], page["score"]["revision"]);
    assert_eq!(comparison["head"], *after);
    assert_eq!(comparison["before"], *before);
    assert_eq!(comparison["after"], *after);
    assert_eq!(change["before"]["bar"], 1);
    assert_eq!(change["before"]["voice"], 1);
    assert_eq!(change["before"]["onset"], "0");
    assert_eq!(comparison["scoreChanged"], true);
    assert_eq!(comparison["timelineChanged"], false);
    assert_eq!(comparison["mediaChanged"], false);
    assert_eq!(comparison["songMetadataChanged"], false);
    assert_eq!(comparison["unchanged"], false);
    let reversed = ok(host, compare(&page, after, after, before));
    assert_eq!(reversed["notes"]["sample"][0]["id"], change["id"]);
    assert_eq!(reversed["notes"]["sample"][0]["before"], change["after"]);
    assert_eq!(reversed["notes"]["sample"][0]["after"], change["before"]);
    assert_eq!(read(host, &page), page);
    error(host, list(&at_two), "closedSession");

    let edit_one = refret(host, &page, 105, 3);
    let edit_two = refret(host, &edit_one, 106, 5);
    let dirty = submit(host, &edit_two, 107, json!({"do":"undo"}));
    assert_eq!(dirty["project"]["dirty"], true);
    assert_eq!(dirty["canUndo"], true);
    assert_eq!(dirty["canRedo"], true);
    let mut dirty_comparison = comparison;
    dirty_comparison["revision"] = dirty["score"]["revision"].clone();
    assert_eq!(
        ok(host, compare(&dirty, after, before, after)),
        dirty_comparison
    );
    assert_eq!(ok(host, list(&dirty))["head"], *after);
    assert_eq!(read(host, &dirty), dirty);
    assert_eq!(read(host, &launcher), launcher);
}

#[test]
fn pagination_rejects_stale_heads_after_another_save_at_the_same_revision() {
    let library = Library::new();
    let host = &mut library.host();
    let blank = example(host, 1);
    let first_save = save_request(&blank, 100);
    let first = ok(host, first_save.clone());
    let one = ok(host, list(&blank));
    assert_eq!(one["head"], first["version"]);
    assert_eq!(one["versions"], json!([first["version"]]));
    assert_eq!(one["nextCursor"], Json::Null);

    let mut saves = vec![first["version"].clone()];
    for id in 101..=124 {
        saves.push(save(host, &blank, id)["version"].clone());
    }
    assert!(
        saves
            .windows(2)
            .all(|pair| pair[0].as_str() < pair[1].as_str())
    );
    let old = saves.last().unwrap().clone();
    let page = ok(host, list(&blank));
    assert_eq!(page["head"], old);
    assert_eq!(page["versions"], json!(saves[..20]));
    assert_eq!(page["nextCursor"], saves[19]);
    let continuation = next(&blank, &old, &page["nextCursor"]);
    let second = ok(host, continuation.clone());
    assert_eq!(second["head"], old);
    assert_eq!(second["cursor"], saves[19]);
    assert_eq!(second["versions"], json!(saves[20..]));
    assert_eq!(second["nextCursor"], Json::Null);
    let end = ok(host, next(&blank, &old, &old));
    assert_eq!(end["versions"], json!([]));
    assert_eq!(end["nextCursor"], Json::Null);
    let comparison = compare(&blank, &old, &saves[0], &saves[20]);
    assert_eq!(ok(host, comparison.clone())["unchanged"], true);

    let latest = save(host, &blank, 125);
    let new_head = &latest["version"];
    assert_eq!(
        read(host, &blank)["score"]["revision"],
        blank["score"]["revision"]
    );
    error(host, continuation, "staleSavedHead");
    error(host, comparison, "staleSavedHead");
    let new_listing = ok(host, list(&blank));
    assert_eq!(new_listing["head"], *new_head);
    assert_eq!(new_listing["versions"], page["versions"]);
    assert_eq!(
        ok(host, next(&blank, new_head, &new_listing["nextCursor"]))["versions"],
        json!([
            saves[20], saves[21], saves[22], saves[23], saves[24], new_head
        ])
    );
    for after in [&saves[20], &saves[0], new_head] {
        assert_eq!(
            ok(host, compare(&blank, new_head, &saves[0], after))["unchanged"],
            true
        );
    }
    assert_eq!(ok(host, first_save), first);
    assert_eq!(ok(host, list(&blank)), new_listing);
}

#[test]
fn requests_stay_on_the_addressed_tab_and_reject_bad_selections() {
    let library = Library::new();
    let host = &mut library.host();
    let a = example(host, 1);
    let b = example(host, 2);
    let scratch = example(host, 3);
    error(host, list(&scratch), "savedHistoryUnavailable");
    let a_v1 = save(host, &a, 100)["version"].clone();
    let a_dirty = put(host, &a, 101);
    let a_v2 = save(host, &a_dirty, 102)["version"].clone();
    let b_v1 = save(host, &b, 103)["version"].clone();

    error(host, list(&a), "staleRevision");
    let mut review = list(&a_dirty);
    review["revision"] = json!("secret".repeat(4096));
    let refused = host.answer(&review.to_string());
    assert!(refused.len() < 140, "{refused}");
    error(host, review, "badRevision");
    error(
        host,
        compare(&a_dirty, &a_v2, &b_v1, &a_v2),
        "unknownSavedVersion",
    );
    error(
        host,
        compare(&b, &a_v2, &b_v1, &b_v1),
        "unknownSavedVersion",
    );
    error(host, next(&a_dirty, &a_v2, &b_v1), "unknownSavedVersion");

    let id = a_v1.as_str().unwrap();
    let generation = u64::from_str_radix(&id[32..], 16).unwrap();
    let unsaved = json!(format!("{}{:016x}", &id[..32], generation + 1));
    error(host, next(&a_dirty, &a_v2, &unsaved), "unknownSavedVersion");
    error(
        host,
        compare(&a_dirty, &a_v2, &unsaved, &a_v2),
        "unknownSavedVersion",
    );
    for invalid in [
        json!("x".repeat(48)),
        json!(format!("{}G", &id[..47])),
        json!("x"),
        Json::Null,
    ] {
        error(
            host,
            compare(&a_dirty, &a_v2, &invalid, &a_v2),
            "badSavedVersion",
        );
    }
    error(
        host,
        project(&a_dirty, json!({"action":"listVersions","cursor":a_v1})),
        "badSavedVersion",
    );
    error(
        host,
        project(&a_dirty, json!({"action":"listVersions","head":a_v2})),
        "badSavedVersion",
    );
    assert_eq!(ok(host, list(&a_dirty))["versions"], json!([a_v1, a_v2]));
    assert_eq!(ok(host, list(&b))["versions"], json!([b_v1]));
    assert_eq!(read(host, &scratch), scratch);
}

#[test]
fn counts_and_samples_are_bounded_ordered_and_directional() {
    let library = Library::new();
    let host = &mut library.host();
    let blank = example(host, 1);
    let first = save(host, &blank, 100)["version"].clone();
    let edits = (0..40).map(|index| json!({
        "do":"insertFret",
        "at":{"staff":blank["staff"],"voice":1,
              "measure":blank["score"]["measures"][index / 8]["measure"],
              "onset":if index % 2 == 0 {format!("{}", index % 8 / 2)} else {format!("{}/2", index % 8)}},
        "value":{"base":"eighth","dots":0},"stop":{"string":1,"fret":0}
    })).collect::<Vec<_>>();
    let dense = submit(host, &blank, 101, json!({"do":"edit","edits":edits}));
    let second = save(host, &dense, 102)["version"].clone();
    let request = compare(&dense, &second, &first, &second).to_string();
    let response = host.answer(&request);
    assert!(response.len() <= 64 * 1024, "{}", response.len());
    assert_eq!(host.answer(&request), response);
    let result: Json = serde_json::from_str(&response).unwrap();
    let reversed = ok(host, compare(&dense, &second, &second, &first));
    for set in ["notes", "events"] {
        let changes = &result["ok"][set];
        let sample = changes["sample"].as_array().unwrap();
        assert_eq!(changes["added"], 40);
        assert_eq!(changes["removed"], 0);
        assert_eq!(changes["changed"], 0);
        assert_eq!(changes["omitted"], 8);
        assert_eq!(sample.len(), 32);
        assert!(
            sample
                .windows(2)
                .all(|pair| pair[0]["id"].as_str() < pair[1]["id"].as_str())
        );
        assert!(
            sample
                .iter()
                .all(|row| row["before"].is_null() && row["after"].is_object())
        );
        assert_eq!(reversed[set]["removed"], 40);
        assert_eq!(reversed[set]["omitted"], 8);
        assert_eq!(reversed[set]["sample"][0]["id"], sample[0]["id"]);
        assert_eq!(reversed[set]["sample"][0]["before"], sample[0]["after"]);
    }

    let marked = edit(
        host,
        &dense,
        103,
        json!({
            "do":"setDynamic","staff":dense["staff"],"measure":dense["score"]["measures"][0]["measure"],
            "onset":"0","level":"f"
        }),
    );
    let third = save(host, &marked, 104)["version"].clone();
    let structural = ok(host, compare(&marked, &third, &second, &third));
    assert_eq!(
        structural["notes"],
        json!({"added":0,"removed":0,"changed":0,"omitted":0,"sample":[]})
    );
    assert_eq!(structural["events"], structural["notes"]);
    assert_eq!(structural["scoreChanged"], true);
    assert_eq!(structural["timelineChanged"], false);
    assert_eq!(structural["mediaChanged"], false);
    assert_eq!(structural["songMetadataChanged"], false);
    assert_eq!(structural["unchanged"], false);
}

fn synthetic_project(media: Media) -> Project {
    let measures = [Measure::with_time_signature(
        MeasureId::new(1).unwrap(),
        TimeSignature::COMMON_TIME,
    )];
    let staff = Staff::new(
        StaffId::new(2).unwrap(),
        [Voice::new(VoiceNumber::new(1).unwrap(), []).unwrap()],
    )
    .unwrap();
    let part = Part::new(
        PartId::new(3).unwrap(),
        InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
        [staff],
    )
    .unwrap();
    Project::with_media(
        ProjectId::new(10).unwrap(),
        Timeline::new(measures).unwrap(),
        Some(Score::new([part]).unwrap()),
        media,
    )
    .unwrap()
}

fn direct_save(writer: &mut Writer, number: u128) -> Json {
    let request = writer
        .save_request(OperationId::new(number).unwrap())
        .unwrap();
    let SaveStart::Captured(ticket) = writer.begin_save(&request).unwrap() else {
        panic!("new Save expected");
    };
    let Effect::Saved(id) = writer.finish_save(&ticket).unwrap().effect else {
        panic!("Save receipt expected");
    };
    json!(
        id.to_bytes()
            .into_iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    )
}

fn pick_exercise(library: &Library, slot: &str, marked: bool) -> Json {
    save_attack_exercise(library, slot, marked, [None, None])
}

fn save_attack_exercise(
    library: &Library,
    slot: &str,
    picking: bool,
    [first_text, second_text]: [Option<BeatText>; 2],
) -> Json {
    use librecompose_project_core::{
        Alteration, Event, EventId, Fingering, Fret, LocalOffset, MeasurePosition, Note, NoteId,
        NoteValue, PickStroke, Rational, SpelledPitch, Step, StringNumber, WrittenValue,
    };

    let bar = MeasureId::new(1).unwrap();
    let at = |beat| {
        MeasurePosition::new(
            bar,
            LocalOffset::new(Rational::new(beat, 1).unwrap()).unwrap(),
        )
    };
    let quarter = WrittenValue::new(NoteValue::Quarter, 0).unwrap();
    let tone = |id, string, step, octave| {
        Note::fretted(
            NoteId::new(id).unwrap(),
            SpelledPitch::new(step, Alteration::Natural, octave).unwrap(),
            Fingering::new(StringNumber::new(string).unwrap(), Fret::new(0)),
        )
    };
    let events = [
        Event::chord(
            EventId::new(1).unwrap(),
            at(0),
            quarter,
            [tone(1, 1, Step::E, 4), tone(2, 2, Step::B, 3)],
        )
        .unwrap()
        .with_pick_stroke(picking.then_some(PickStroke::Down))
        .with_beat_text(first_text),
        Event::new(
            EventId::new(2).unwrap(),
            at(1),
            quarter,
            tone(3, 1, Step::E, 4),
        )
        .unwrap()
        .with_pick_stroke(picking.then_some(PickStroke::Up))
        .with_beat_text(second_text),
        Event::new(
            EventId::new(3).unwrap(),
            at(2),
            quarter,
            tone(4, 3, Step::G, 3),
        )
        .unwrap(),
        Event::rest(EventId::new(4).unwrap(), at(3), quarter).unwrap(),
    ];
    let voice = Voice::new(VoiceNumber::new(1).unwrap(), events).unwrap();
    let staff = Staff::new(StaffId::new(2).unwrap(), [voice]).unwrap();
    let part = Part::new(
        PartId::new(3).unwrap(),
        InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
        [staff],
    )
    .unwrap();
    let timeline = Timeline::new([Measure::with_time_signature(
        bar,
        TimeSignature::COMMON_TIME,
    )])
    .unwrap();
    let score = Project::new(
        ProjectId::new(10).unwrap(),
        timeline,
        Some(Score::new([part]).unwrap()),
    )
    .unwrap();
    let mut writer = Writer::create(library.slot(slot), score, &[]).unwrap();
    let version = direct_save(&mut writer, 400);
    writer.close_clean().unwrap();
    version
}

fn attack_cells(page: &Json, bar: usize) -> &[Json] {
    page["score"]["parts"][0]["staves"][0]["bars"][bar]["voices"][0]["cells"]
        .as_array()
        .unwrap()
}

fn assert_pick_cells(cells: &[Json]) {
    assert_eq!(cells.len(), 4);
    assert_eq!(cells[0]["pickStroke"], "down");
    assert_eq!(cells[1]["pickStroke"], "up");
    assert!(cells[2].get("pickStroke").is_none());
    assert_eq!(cells[3]["kind"], "rest");
    assert!(cells[3].get("pickStroke").is_none());
    let chord = cells[0]["notes"].as_array().unwrap();
    assert_eq!(chord.len(), 2);
    assert_eq!(chord[0]["stop"], json!({"string":1,"fret":0}));
    assert_eq!(chord[1]["stop"], json!({"string":2,"fret":0}));
    for note in chord {
        assert!(note.get("pickStroke").is_none());
    }
}

#[test]
fn pick_strokes_keep_their_owning_attack_in_the_session_page() {
    let library = Library::new();
    let before = pick_exercise(&library, "1", true);
    let mut host = library.host();
    let launcher = example(&mut host, 1);
    let opened = open_slot(&mut host, &launcher, "1")["page"].clone();
    assert_pick_cells(attack_cells(&opened, 0));
    assert_eq!(
        opened["stops"][0]["event"],
        attack_cells(&opened, 0)[0]["event"]
    );

    let duplicated = submit(&mut host, &opened, 100, bar_action("duplicate", &opened));
    let source = attack_cells(&duplicated, 0);
    let copy = attack_cells(&duplicated, 1);
    assert_pick_cells(copy);
    assert_eq!(source, attack_cells(&opened, 0));
    for (old, new) in source.iter().zip(copy) {
        assert_ne!(old["event"], new["event"]);
    }
    for (old, new) in source[0]["notes"]
        .as_array()
        .unwrap()
        .iter()
        .zip(copy[0]["notes"].as_array().unwrap())
    {
        assert_ne!(old["note"], new["note"]);
    }
    let edited = edit(
        &mut host,
        &duplicated,
        101,
        json!({"do":"setTremoloBarVibrato","event":source[0]["event"],"vibrato":"wide"}),
    );
    assert_eq!(attack_cells(&edited, 0)[0]["pickStroke"], "down");
    assert_eq!(attack_cells(&edited, 0)[0]["tremoloBarVibrato"], "wide");
    assert_eq!(attack_cells(&edited, 1), copy);
    let head = save(&mut host, &edited, 102)["version"].clone();
    ok(&mut host, close_request(&edited, 103, false));
    drop(host);

    let mut host = library.host();
    let launcher = example(&mut host, 2);
    let page = open_slot(&mut host, &launcher, "1")["page"].clone();
    assert_eq!(page["canUndo"], false);
    assert_pick_cells(attack_cells(&page, 0));
    assert_pick_cells(attack_cells(&page, 1));
    let comparison = ok(&mut host, compare(&page, &head, &before, &head));
    assert_eq!(comparison["events"]["added"], 4);
    assert_eq!(comparison["events"]["changed"], 1);
    assert_eq!(comparison["notes"]["changed"], 0);
    let events = comparison["events"]["sample"].as_array().unwrap();
    let changed = events.iter().find(|row| !row["before"].is_null()).unwrap();
    assert_eq!(changed["before"]["pickStroke"], "down");
    assert_eq!(changed["after"]["pickStroke"], "down");
    assert!(changed["before"].get("tremoloBarVibrato").is_none());
    assert_eq!(changed["after"]["tremoloBarVibrato"], "wide");
    for (onset, direction) in [
        ("0", Some("down")),
        ("1", Some("up")),
        ("2", None),
        ("3", None),
    ] {
        let facts = &events
            .iter()
            .find(|row| row["after"]["bar"] == 2 && row["after"]["onset"] == onset)
            .unwrap()["after"];
        assert_eq!(facts.get("pickStroke"), direction.map(Json::from).as_ref());
    }

    let restored = ok(&mut host, restore_request(&page, "1", 104, &before, &head))["page"].clone();
    assert_eq!(restored["score"]["measureCount"], 1);
    assert_pick_cells(attack_cells(&restored, 0));
    let undone = submit(&mut host, &restored, 105, json!({"do":"undo"}));
    assert_pick_cells(attack_cells(&undone, 1));
    let redone = submit(&mut host, &undone, 106, json!({"do":"redo"}));
    assert_eq!(redone["score"]["measureCount"], 1);
    drop(host);

    let mut host = library.host();
    let launcher = example(&mut host, 3);
    let offer = open_slot(&mut host, &launcher, "1");
    assert_eq!(offer["kind"], "recovery");
    let recovered = ok(
        &mut host,
        project(
            &launcher,
            json!({"action":"recover","id":"1","token":offer["token"]}),
        ),
    )["page"]
        .clone();
    assert_eq!(recovered["score"]["measureCount"], 1);
    assert_eq!(recovered["canUndo"], false);
    assert_pick_cells(attack_cells(&recovered, 0));
    assert_eq!(ok(&mut host, list(&recovered))["head"], head);
}

#[test]
fn copied_pick_strokes_survive_source_close_and_durable_paste_history() {
    let library = Library::new();
    pick_exercise(&library, "1", true);
    let host = &mut library.host();
    let target = example(host, 1);
    save(host, &target, 100);
    let target = read(host, &target);
    let launcher = example(host, 2);
    let source = open_slot(host, &launcher, "1")["page"].clone();
    let source_bar = json!({"measure":source["score"]["measures"][0]["measure"],"number":1});
    let range = |index: usize| json!({"bar":source_bar, "onset":index.to_string(), "event":attack_cells(&source, 0)[index]["event"]});
    let copied = submit(
        host,
        &source,
        101,
        json!({"do":"beats","passage":{"command":"copy","previous":null,"range":{
            "part":source["score"]["parts"][0]["part"],"staff":source["staff"],"voice":1,
            "from":range(0),"to":range(3)
        }}}),
    );
    assert_pick_cells(attack_cells(&copied, 0));
    ok(host, close_request(&source, 102, false));
    let token = format!(
        "{}:{}",
        source["score"]["session"].as_str().unwrap(),
        operation(101)
    );
    let paste = json!({
        "call":"submit","page":page_request(),"intent":{
            "session":target["score"]["session"],"expected":target["score"]["revision"],
            "operation":operation(103),"action":{"do":"beats","passage":{
                "command":"paste","clipboard":token,"replace":false,"at":{
                    "part":target["score"]["parts"][0]["part"],"staff":target["staff"],"voice":1,
                    "bar":{"measure":target["score"]["measures"][0]["measure"],"number":1},
                    "onset":"0"
                }
            }}
        }
    });
    let placed = ok(host, paste.clone());
    assert_eq!(placed["reply"]["result"], "done", "{placed}");
    let copied = attack_cells(&placed["page"], 0);
    assert_pick_cells(copied);
    assert_ne!(copied[0]["event"], attack_cells(&source, 0)[0]["event"]);
    let undone = submit(host, &placed["page"], 104, json!({"do":"undo"}));
    assert_eq!(attack_cells(&undone, 0), attack_cells(&target, 0));
    let retry = ok(host, paste);
    assert_eq!(retry["reply"], placed["reply"]);
    assert_eq!(retry["page"]["score"], undone["score"]);
    assert_eq!(retry["page"]["canRedo"], true);
    let redone = submit(host, &undone, 105, json!({"do":"redo"}));
    assert_eq!(attack_cells(&redone, 0), copied);
}

#[test]
fn both_exports_block_pick_strokes_once_per_event_and_keep_the_plain_control() {
    let library = Library::new();
    pick_exercise(&library, "1", true);
    pick_exercise(&library, "2", false);
    assert_blocked_exports(&library, "pickStroke", &[]);
}

const FIRST_TEXT: &str = "Près & \"doux\"  (e\u{301})";
const SECOND_TEXT: &str = "grad.";

fn text_exercise(library: &Library, slot: &str, picking: bool) -> Json {
    save_attack_exercise(
        library,
        slot,
        picking,
        [FIRST_TEXT, SECOND_TEXT].map(|text| Some(BeatText::new(text).unwrap())),
    )
}

fn assert_text_cells(cells: &[Json]) {
    assert_eq!(cells.len(), 4);
    assert_eq!(cells[0]["beatText"], FIRST_TEXT);
    assert_eq!(cells[1]["beatText"], SECOND_TEXT);
    assert!(cells[2].get("beatText").is_none());
    assert_eq!(cells[3]["kind"], "rest");
    assert!(cells[3].get("beatText").is_none());
    let chord = cells[0]["notes"].as_array().unwrap();
    assert_eq!(chord.len(), 2);
    assert!(chord.iter().all(|note| note.get("beatText").is_none()));
}

#[test]
fn beat_text_survives_bar_duplication_fret_edit_saves_restore_and_recovery() {
    let library = Library::new();
    let before = text_exercise(&library, "1", true);
    let mut host = library.host();
    let launcher = example(&mut host, 1);
    let opened = open_slot(&mut host, &launcher, "1")["page"].clone();
    let original = attack_cells(&opened, 0);
    assert_text_cells(original);
    assert_pick_cells(original);

    let duplicated = submit(&mut host, &opened, 100, bar_action("duplicate", &opened));
    let copied = attack_cells(&duplicated, 1);
    assert_eq!(attack_cells(&duplicated, 0), original);
    assert_text_cells(copied);
    assert_pick_cells(copied);
    for (old, new) in original.iter().zip(copied) {
        assert_ne!(old["event"], new["event"]);
        if let Some(notes) = old["notes"].as_array() {
            for (note, copy) in notes.iter().zip(new["notes"].as_array().unwrap()) {
                assert_ne!(note["note"], copy["note"]);
            }
        }
    }

    let edited = refret(&mut host, &duplicated, 101, 2);
    let first = &attack_cells(&edited, 0)[0];
    assert_eq!(first["event"], original[0]["event"]);
    assert_eq!(first["beatText"], FIRST_TEXT);
    assert_eq!(first["notes"][0]["note"], original[0]["notes"][0]["note"]);
    assert_eq!(first["notes"][0]["stop"]["fret"], 2);
    assert_eq!(attack_cells(&edited, 1), copied);
    let undone = submit(&mut host, &edited, 102, json!({"do":"undo"}));
    assert_eq!(attack_cells(&undone, 0), original);
    let refused = ok(
        &mut host,
        submit_request(
            &undone,
            110,
            json!({"do":"edit","edits":[
                {"do":"changeFret","note":first["notes"][0]["note"],"stop":{"string":1,"fret":3}},
                {"do":"insertRest","at":{"staff":undone["staff"],"voice":1,
                    "measure":undone["score"]["measures"][0]["measure"],"onset":"1/2"},
                    "value":{"base":"quarter","dots":0}}
            ]}),
        ),
    );
    assert_eq!(refused["reply"]["refusal"]["reason"], "overlap");
    assert_eq!(refused["page"], undone);
    let redone = submit(&mut host, &undone, 103, json!({"do":"redo"}));
    assert_eq!(attack_cells(&redone, 0), attack_cells(&edited, 0));
    let with_vibrato = edit(
        &mut host,
        &redone,
        104,
        json!({"do":"setTremoloBarVibrato","event":first["event"],"vibrato":"wide"}),
    );
    let after = &attack_cells(&with_vibrato, 0)[0];
    assert_eq!(after["beatText"], FIRST_TEXT);
    assert_eq!(after["pickStroke"], "down");
    assert_eq!(after["tremoloBarVibrato"], "wide");
    let head = save(&mut host, &with_vibrato, 105)["version"].clone();
    ok(&mut host, close_request(&with_vibrato, 106, false));
    drop(host);

    let mut host = library.host();
    let launcher = example(&mut host, 2);
    let reopened = open_slot(&mut host, &launcher, "1")["page"].clone();
    assert_eq!(reopened["canUndo"], false);
    assert_text_cells(attack_cells(&reopened, 0));
    assert_text_cells(attack_cells(&reopened, 1));
    assert_eq!(attack_cells(&reopened, 0)[0]["notes"][0]["stop"]["fret"], 2);
    let diff = ok(&mut host, compare(&reopened, &head, &before, &head));
    assert_eq!(diff["notes"]["changed"], 1);
    assert_eq!(diff["events"]["added"], 4);
    assert_eq!(diff["events"]["changed"], 1);
    let events = diff["events"]["sample"].as_array().unwrap();
    let changed = events.iter().find(|row| row["after"]["bar"] == 1).unwrap();
    assert_eq!(changed["before"]["beatText"], FIRST_TEXT);
    assert_eq!(changed["after"]["beatText"], FIRST_TEXT);
    assert_eq!(changed["after"]["tremoloBarVibrato"], "wide");
    for (onset, text) in [
        ("0", Some(FIRST_TEXT)),
        ("1", Some(SECOND_TEXT)),
        ("2", None),
        ("3", None),
    ] {
        let row = events
            .iter()
            .find(|row| row["after"]["bar"] == 2 && row["after"]["onset"] == onset)
            .unwrap();
        assert_eq!(row["after"].get("beatText"), text.map(Json::from).as_ref());
    }
    let restored = ok(
        &mut host,
        restore_request(&reopened, "1", 107, &before, &head),
    )["page"]
        .clone();
    assert_eq!(restored["score"]["measureCount"], 1);
    assert_text_cells(attack_cells(&restored, 0));
    assert_eq!(attack_cells(&restored, 0)[0]["notes"][0]["stop"]["fret"], 0);
    drop(host);

    let mut host = library.host();
    let launcher = example(&mut host, 3);
    let offer = open_slot(&mut host, &launcher, "1");
    assert_eq!(offer["kind"], "recovery");
    let recovered = ok(
        &mut host,
        project(
            &launcher,
            json!({"action":"recover","id":"1","token":offer["token"]}),
        ),
    )["page"]
        .clone();
    assert_eq!(recovered["score"]["measureCount"], 1);
    assert_eq!(recovered["canUndo"], false);
    assert_text_cells(attack_cells(&recovered, 0));
    assert_eq!(ok(&mut host, list(&recovered))["head"], head);
}

#[test]
fn beat_text_survives_a_confirmed_passage_paste_after_source_close() {
    let library = Library::new();
    text_exercise(&library, "1", false);
    let host = &mut library.host();
    let blank = example(host, 1);
    let target = put(host, &blank, 100);
    assert!(
        attack_cells(&target, 0)
            .iter()
            .all(|cell| cell.get("beatText").is_none())
    );
    let first_save = save(host, &target, 101);
    let target = read(host, &target);
    let launcher = example(host, 2);
    let source = open_slot(host, &launcher, "1")["page"].clone();
    let source_bar = json!({"measure":source["score"]["measures"][0]["measure"],"number":1});
    let endpoint = |i: usize| json!({"bar":source_bar,"onset":i.to_string(),"event":attack_cells(&source, 0)[i]["event"]});
    submit(
        host,
        &source,
        102,
        json!({"do":"beats","passage":{
            "command":"copy","previous":null,"range":{
                "part":source["score"]["parts"][0]["part"],"staff":source["staff"],"voice":1,
                "from":endpoint(0),"to":endpoint(3)
            }
        }}),
    );
    ok(host, close_request(&source, 103, false));
    let clipboard = format!(
        "{}:{}",
        source["score"]["session"].as_str().unwrap(),
        operation(102)
    );
    let mut paste = submit_request(
        &target,
        104,
        json!({"do":"beats","passage":{
            "command":"paste","clipboard":clipboard,"replace":false,"at":{
                "part":target["score"]["parts"][0]["part"],"staff":target["staff"],"voice":1,
                "bar":{"measure":target["score"]["measures"][0]["measure"],"number":1},
                "onset":"0"
            }
        }}),
    );
    let blocked = ok(host, paste.clone());
    assert_eq!(blocked["reply"]["result"], "refused");
    assert_eq!(
        blocked["reply"]["refusal"]["reason"],
        "beatReplacementRequired"
    );
    assert_eq!(blocked["page"], target);
    paste["intent"]["action"]["passage"]["replace"] = json!(true);
    let mut stale = paste.clone();
    stale["intent"]["expected"] = blank["score"]["revision"].clone();
    let stale = ok(host, stale);
    assert_eq!(stale["reply"]["result"], "stale");
    assert_eq!(stale["page"], target);

    let placed = ok(host, paste.clone());
    assert_eq!(placed["reply"]["result"], "done");
    let copied = attack_cells(&placed["page"], 0);
    assert_text_cells(copied);
    assert_ne!(copied[0]["event"], attack_cells(&source, 0)[0]["event"]);
    assert_ne!(copied[0]["event"], attack_cells(&target, 0)[0]["event"]);
    let undone = submit(host, &placed["page"], 105, json!({"do":"undo"}));
    assert_eq!(attack_cells(&undone, 0), attack_cells(&target, 0));
    let retry = ok(host, paste);
    assert_eq!(retry["reply"], placed["reply"]);
    assert_eq!(retry["page"]["score"], undone["score"]);
    assert_eq!(retry["page"]["canRedo"], true);
    let redone = submit(host, &undone, 106, json!({"do":"redo"}));
    assert_eq!(attack_cells(&redone, 0), copied);
    save(host, &redone, 107);
    ok(host, close_request(&redone, 108, false));

    let launcher = example(host, 3);
    let reopened = open_slot(
        host,
        &launcher,
        first_save["project"]["id"].as_str().unwrap(),
    );
    assert_eq!(reopened["kind"], "opened");
    assert_text_cells(attack_cells(&reopened["page"], 0));
}

#[test]
fn both_exports_block_beat_text_once_per_event_without_exposing_the_text() {
    let library = Library::new();
    text_exercise(&library, "1", false);
    pick_exercise(&library, "2", false);
    assert_blocked_exports(&library, "beatText", &[FIRST_TEXT, SECOND_TEXT]);
}

fn assert_blocked_exports(library: &Library, code: &str, redacted_text: &[&str]) {
    let exports = Library::new();
    let host = &mut library.host().with_preview_exports(exports.0.clone());
    let launcher = example(host, 1);
    let marked = open_slot(host, &launcher, "1")["page"].clone();
    let launcher = example(host, 2);
    let plain = open_slot(host, &launcher, "2")["page"].clone();
    let request = |page: &Json, id, format| {
        json!({
            "call":"scoreExport","session":page["score"]["session"],"revision":page["score"]["revision"],
            "operation":operation(id),"format":format,"stem":"Exercise","action":{"do":"review"}
        })
    };
    for (id, format) in [(200, "midi"), (300, "musicXml")] {
        let mut call = request(&marked, id, format);
        let blocked = ok(host, call.clone());
        assert_eq!(blocked["kind"], "blocked", "{blocked}");
        assert!(blocked.get("review").is_none());
        let issues = blocked["issues"].as_array().unwrap();
        assert_eq!(issues.len(), 1);
        let issue = &issues[0];
        assert_eq!(issue["code"], code);
        assert_eq!(issue["count"], 2);
        assert_eq!(issue["part"], 1);
        assert_eq!(issue["bar"], 1);
        assert_eq!(issue["voice"], 1);
        let message = issue["message"].as_str().unwrap();
        assert!(redacted_text.iter().all(|text| !message.contains(text)));
        assert_eq!(ok(host, call.clone()), blocked);
        call["action"] = json!({"do":"check"});
        assert_eq!(ok(host, call), blocked);
        let control = ok(host, request(&plain, id + 1, format));
        assert_eq!(control["kind"], "ready", "{control}");
        assert_eq!(control["review"]["issues"], json!([]));
    }
    assert_eq!(fs::read_dir(&exports.0).unwrap().count(), 0);
    assert_eq!(read(host, &marked), marked);
    assert_eq!(read(host, &plain), plain);
}

#[test]
fn review_leaves_other_recovery_offers_and_preserves_a_recovered_empty_history() {
    let library = Library::new();
    let slot = library.slot("1");
    drop(Writer::create(&slot, synthetic_project(Media::default()), &[]).unwrap());

    let host = &mut library.host();
    let launcher = example(host, 1);
    let managed = save(host, &launcher, 100);
    let live_slot = managed["project"]["id"].as_str().unwrap();
    let recovery = open_slot(host, &launcher, "1");
    assert_eq!(recovery["kind"], "recovery");
    assert_eq!(recovery["hasSaved"], false);
    assert_ne!(live_slot, "1");
    assert_eq!(ok(host, list(&launcher))["head"], managed["version"]);
    assert_eq!(
        ok(
            host,
            compare(
                &launcher,
                &managed["version"],
                &managed["version"],
                &managed["version"]
            )
        )["unchanged"],
        true
    );

    let other = example(host, 2);
    error(host, list(&other), "savedHistoryUnavailable");
    assert_eq!(open_slot(host, &launcher, "1"), recovery);
    let recovered = ok(
        host,
        project(
            &launcher,
            json!({
                "action":"recover","id":"1","token":recovery["token"]
            }),
        ),
    )["page"]
        .clone();
    assert_eq!(recovered["project"]["dirty"], true);
    let empty = ok(host, list(&recovered));
    assert_eq!(empty["head"], Json::Null);
    assert_eq!(empty["versions"], json!([]));
    assert_eq!(empty["nextCursor"], Json::Null);
    assert_eq!(read(host, &other), other);
    let first = save(host, &recovered, 101);
    assert_eq!(
        ok(host, list(&recovered))["versions"],
        json!([first["version"]])
    );

    let slot = library.slot("9");
    drop(Writer::create(&slot, synthetic_project(Media::default()), &[]).unwrap());
    let pending = open_slot(host, &other, "9");
    assert_eq!(pending["kind"], "recovery");
    error(host, list(&other), "savedHistoryRecoveryPending");
    error(
        host,
        compare(
            &other,
            &first["version"],
            &first["version"],
            &first["version"],
        ),
        "savedHistoryRecoveryPending",
    );
    assert_eq!(open_slot(host, &other, "9"), pending);
    assert_eq!(
        ok(
            host,
            project(
                &other,
                json!({
                    "action":"dismiss","id":"9","token":pending["token"]
                })
            )
        )["kind"],
        "cancelled"
    );
    error(host, list(&other), "savedHistoryUnavailable");
}

#[test]
fn a_failed_storage_read_does_not_change_custody_or_create_a_generation() {
    let library = Library::new();
    let slot = library.slot("1");
    let mut writer = Writer::create(&slot, synthetic_project(Media::default()), &[]).unwrap();
    let saved = direct_save(&mut writer, 1);
    let before_open = writer.generation();
    writer.close_clean().unwrap();

    let host = &mut library.host();
    let launcher = example(host, 1);
    let attached = open_slot(host, &launcher, "1")["page"].clone();
    let moved = library.0.join("moved");
    fs::rename(&slot, &moved).unwrap();
    let refused = call(host, list(&attached));
    assert_eq!(
        refused["error"]["reason"], "savedHistoryReadFailed",
        "{refused}"
    );
    assert!(!refused.to_string().contains(moved.to_str().unwrap()));
    fs::rename(moved, &slot).unwrap();
    assert_eq!(ok(host, list(&attached))["head"], saved);
    assert_eq!(
        ok(host, compare(&attached, &saved, &saved, &saved))["unchanged"],
        true
    );
    assert_eq!(read(host, &attached), attached);
    ok(
        host,
        project(
            &attached,
            json!({
                "action":"closeProject","operation":operation(100),"discard":false
            }),
        ),
    );
    let writer = Writer::open(&slot).unwrap();
    assert_eq!(writer.generation(), before_open + 2);
    assert_eq!(writer.history(), (0, 0));
    assert_eq!(writer.versions(None, 20).unwrap().len(), 1);
}

#[test]
fn managed_reopen_rejects_registered_originals_before_checking_their_files() {
    let library = Library::new();
    let slot = library.slot("1");
    let source = SourceId::new(100).unwrap();
    let original = Original {
        source,
        name: "media-synthetic.bin",
        channels: &[1],
        bytes: &[4, 8, 15, 16],
    };
    let media = Media::new(
        [Source::new(source, SampleRate::new(48_000).unwrap(), 4).unwrap()],
        [],
    )
    .unwrap();
    let mut writer = Writer::create(&slot, synthetic_project(media), &[original]).unwrap();
    let saved = direct_save(&mut writer, 1);
    writer.close_clean().unwrap();
    let host = &mut library.host();
    let launcher = example(host, 1);
    let live = open_slot(host, &launcher, "1")["page"].clone();
    let original = slot.join("media-synthetic.bin");
    fs::remove_file(&original).unwrap();
    error(host, list(&live), "savedHistoryMediaUnsupported");
    error(
        host,
        compare(&live, &saved, &saved, &saved),
        "savedHistoryMediaUnsupported",
    );
    error(
        host,
        restore_request(&live, "1", 99, &saved, &saved),
        "savedHistoryMediaUnsupported",
    );
    assert!(!original.exists());
    assert_eq!(read(host, &live), live);
    ok(
        host,
        project(
            &live,
            json!({
                "action":"closeProject","operation":operation(100),"discard":false
            }),
        ),
    );
    assert!(matches!(
        Writer::open(&slot),
        Err(librecompose_project_io::Error::MissingOriginal(_))
    ));
}

#[test]
fn historical_empty_audio_tracks_are_refused_without_loading_originals() {
    let library = Library::new();
    let slot = library.slot("1");
    let track = Track::new(TrackId::new(100).unwrap(), []).unwrap();
    let media = Media::new([], [track]).unwrap();
    let mut writer = Writer::create(&slot, synthetic_project(media), &[]).unwrap();
    let before = direct_save(&mut writer, 1);
    let after = direct_save(&mut writer, 2);
    writer.close_clean().unwrap();
    let host = &mut library.host();
    let launcher = example(host, 1);
    let live = open_slot(host, &launcher, "1")["page"].clone();
    assert_eq!(ok(host, list(&live))["versions"], json!([before, after]));
    error(
        host,
        compare(&live, &after, &before, &after),
        "savedHistoryMediaUnsupported",
    );
    error(
        host,
        restore_request(&live, "1", 99, &before, &after),
        "savedHistoryMediaUnsupported",
    );
    assert_eq!(read(host, &live), live);
}

#[test]
fn restores_a_save_as_one_working_edit_and_replays_its_receipt_after_undo() {
    let library = Library::new();
    let host = &mut library.host();
    let launcher = example(host, 1);
    let at_zero = put(host, &launcher, 100);
    let first = save(host, &at_zero, 101);
    let slot = first["project"]["id"].as_str().unwrap();
    let at_two = refret(host, &at_zero, 102, 2);
    let second = save(host, &at_two, 103);
    ok(
        host,
        project(
            &at_two,
            json!({"action":"closeProject","operation":operation(104),"discard":false}),
        ),
    );
    let launcher = example(host, 2);
    let opened = open_slot(host, &launcher, slot)["page"].clone();
    assert_eq!(opened["canUndo"], false);
    assert_eq!(opened["canRedo"], false);
    let at_five = refret(host, &opened, 105, 5);
    let request = project(
        &at_five,
        json!({
            "action":"restoreVersion","id":slot,"operation":operation(106),
            "source":first["version"],"head":second["version"],"page":page_request()
        }),
    );
    let restored = ok(host, request.clone());
    assert_eq!(restored["kind"], "restored");
    assert_eq!(restored["session"], at_five["score"]["session"]);
    assert_eq!(restored["id"], slot);
    assert_eq!(restored["source"], first["version"]);
    assert_eq!(restored["head"], second["version"]);
    assert_eq!(restored["reply"]["result"], "done");
    assert_eq!(restored["reply"]["operation"], operation(106));
    let before = at_five["score"]["revision"]
        .as_str()
        .unwrap()
        .parse::<u64>()
        .unwrap();
    assert_eq!(restored["reply"]["revision"], (before + 1).to_string());
    assert_eq!(restored["reply"]["change"]["kind"], "edited");
    assert!(restored["reply"]["change"]["transaction"].is_string());
    let page = &restored["page"];
    let path = "/score/parts/0/staves/0/bars/0/voices/0/cells/0/notes/0";
    let note = page.pointer(path).unwrap();
    assert_eq!(note["note"], at_five.pointer(path).unwrap()["note"]);
    assert_eq!(
        note["written"],
        json!({"step":"E","alteration":0,"octave":5})
    );
    assert_eq!(note["midi"], 64);
    assert_eq!(note["stop"], json!({"string":1,"fret":0}));
    assert_eq!(page["lastOperation"], operation(106));
    assert_eq!(page["project"]["dirty"], true);
    assert_eq!(ok(host, list(page))["head"], second["version"]);
    assert_eq!(ok(host, request.clone()), restored);

    let undone = submit(host, page, 107, json!({"do":"undo"}));
    assert_eq!(undone.pointer(path).unwrap()["stop"]["fret"], 5);
    assert_eq!(undone["canRedo"], true);
    let replayed = ok(host, request.clone());
    assert_eq!(replayed["reply"], restored["reply"]);
    assert_eq!(replayed["page"], undone);
    let redone = submit(host, &undone, 108, json!({"do":"redo"}));
    assert_eq!(redone.pointer(path).unwrap()["stop"]["fret"], 0);
    assert_eq!(ok(host, list(&redone))["head"], second["version"]);
    let third = save(host, &redone, 109);
    let versions = ok(host, list(&redone));
    assert_eq!(
        versions["versions"],
        json!([first["version"], second["version"], third["version"]])
    );
    assert_eq!(ok(host, request)["reply"], restored["reply"]);
}

fn restore_request(page: &Json, id: &str, operation_id: u128, source: &Json, head: &Json) -> Json {
    project(
        page,
        json!({
            "action":"restoreVersion","id":id,"operation":operation(operation_id),
            "source":source,"head":head,"page":page_request()
        }),
    )
}

fn close_request(page: &Json, id: u128, quit: bool) -> Json {
    project(
        page,
        json!({"action":"closeProject","operation":operation(id),"discard":false,"quit":quit}),
    )
}

fn bar_action(command: &str, page: &Json) -> Json {
    let bar = json!({"measure":page["score"]["measures"][0]["measure"],"number":1});
    json!({"do":"bars","command":command,"from":bar,"to":bar})
}

fn upload(host: &mut Host, page: &Json, generation: &str) -> Json {
    let start = ok(
        host,
        json!({
            "call":"importStart","session":page["score"]["session"],"revision":page["score"]["revision"],
            "generation":generation,"name":"guitar.musicxml","size":1
        }),
    );
    json!({"call":"importStatus","token":start["token"]})
}

#[test]
fn unchanged_restore_keeps_both_stacks_and_an_upload_until_a_working_edit() {
    let library = Library::new();
    let host = &mut library.host();
    let blank = example(host, 1);
    let at_zero = put(host, &blank, 100);
    let first = save(host, &at_zero, 101);
    let slot = first["project"]["id"].as_str().unwrap();
    let at_two = refret(host, &at_zero, 102, 2);
    let second = save(host, &at_two, 103);
    let at_five = refret(host, &at_two, 104, 5);
    let current = submit(host, &at_five, 105, json!({"do":"undo"}));
    assert_eq!(current["canUndo"], true);
    assert_eq!(current["canRedo"], true);
    assert_eq!(current["project"]["dirty"], false);

    let status = upload(host, &current, "1");
    let unchanged = restore_request(&current, slot, 106, &second["version"], &second["version"]);
    let accepted = ok(host, unchanged.clone());
    assert_eq!(
        accepted["reply"],
        json!({
            "result":"done","operation":operation(106),"revision":current["score"]["revision"],
            "change":{"kind":"unchanged"}
        })
    );
    assert_eq!(accepted["page"], current);
    assert_eq!(ok(host, status.clone())["state"], "uploading");

    let new_save = save(host, &current, 107);
    let mut stale = restore_request(&current, slot, 108, &first["version"], &second["version"]);
    assert_eq!(read(host, &current), current);
    assert_eq!(ok(host, unchanged), accepted);
    error(host, stale.clone(), "staleSavedHead");
    stale["head"] = new_save["version"].clone();
    assert_eq!(ok(host, stale)["reply"]["change"]["kind"], "edited");
    error(host, status, "staleImport");
}

#[test]
fn restore_checks_slot_page_and_operation_ownership_before_changing_work() {
    let library = Library::new();
    let host = &mut library.host();
    let blank = example(host, 1);
    let scratch = example(host, 2);
    let at_zero = put(host, &blank, 100);
    let copied = submit(host, &at_zero, 101, bar_action("copy", &at_zero));
    let first = save(host, &copied, 102);
    let slot = first["project"]["id"].as_str().unwrap();
    let at_five = refret(host, &copied, 103, 5);
    let version = &first["version"];
    let valid = restore_request(&at_five, slot, 104, version, version);
    let unknown = format!("{}000000000000ffff", &version.as_str().unwrap()[..32]);

    for (key, value, reason) in [
        ("id", json!("01"), "badProjectId"),
        ("id", json!("2"), "projectUnavailable"),
        ("operation", json!(operation(100)), "operationConflict"),
        ("operation", json!(operation(101)), "operationConflict"),
        ("operation", json!(operation(102)), "operationConflict"),
        ("operation", json!(operation(103)), "operationConflict"),
        ("operation", json!(operation(0)), "badOperation"),
        ("operation", json!("A".repeat(32)), "badOperation"),
        ("source", json!("A".repeat(48)), "badSavedVersion"),
        ("source", json!(unknown), "unknownSavedVersion"),
        ("revision", json!("01"), "badRevision"),
        (
            "revision",
            copied["score"]["revision"].clone(),
            "staleRevision",
        ),
        (
            "session",
            scratch["score"]["session"].clone(),
            "projectUnavailable",
        ),
    ] {
        let mut bad = valid.clone();
        bad[key] = value;
        error(host, bad, reason);
    }
    let mut bad_page = valid.clone();
    bad_page["page"]["staff"] = scratch["staff"].clone();
    error(host, bad_page, "unknownName");
    let mut bad_page = valid.clone();
    bad_page["page"]["voice"] = json!(2);
    error(host, bad_page, "unknownVoice");
    let mut bad_page = valid.clone();
    bad_page["page"]["step"]["dots"] = json!(7);
    error(host, bad_page, "badValue");
    let mut bad_page = valid.clone();
    bad_page["page"]["caret"] =
        json!({"measure":scratch["score"]["measures"][0]["measure"],"onset":"0"});
    error(host, bad_page, "unknownName");
    assert_eq!(read(host, &at_five), at_five);

    let accepted = ok(host, valid.clone());
    let live = &accepted["page"];
    assert_eq!(live["clipboard"], copied["clipboard"]);
    let edit_conflict = call(
        host,
        json!({
            "call":"submit",
            "intent":{"session":live["score"]["session"],"expected":live["score"]["revision"],
                      "operation":operation(104),"action":{"do":"undo"}},
            "page":page_request()
        }),
    );
    assert_eq!(
        edit_conflict["ok"]["reply"]["refusal"]["reason"],
        "operationConflict"
    );
    error(host, save_request(live, 104), "operationConflict");
    for (key, value) in [
        ("revision", live["score"]["revision"].clone()),
        ("head", json!(unknown)),
        ("source", json!(unknown)),
        (
            "page",
            json!({"first":2,"count":7,"voice":1,"step":{"base":"quarter","dots":0}}),
        ),
    ] {
        let mut changed = valid.clone();
        changed[key] = value;
        error(host, changed.clone(), "operationConflict");
        changed.as_object_mut().unwrap().remove("call");
        let native = serde_json::from_value(changed).unwrap();
        assert_eq!(
            host.project(native).unwrap_err().reason,
            "operationConflict"
        );
    }
    assert_eq!(ok(host, valid.clone()), accepted);
    assert_eq!(read(host, &scratch), scratch);
    ok(host, close_request(live, 105, false));
    error(host, valid, "closedSession");
}

#[test]
fn accepted_restore_replays_through_a_later_recovery_offer_and_failed_close() {
    let library = Library::new();
    let unfinished = library.slot("9");
    drop(Writer::create(&unfinished, synthetic_project(Media::default()), &[]).unwrap());
    let host = &mut library.host();
    let a = example(host, 1);
    let b = example(host, 2);
    let av1 = save(host, &a, 100);
    let bv1 = save(host, &b, 101);
    let a = put(host, &a, 102);
    let b = put(host, &b, 103);
    let a_id = av1["project"]["id"].as_str().unwrap();
    let b_id = bv1["project"]["id"].as_str().unwrap();
    let a_version = &av1["version"];
    let b_version = &bv1["version"];

    error(
        host,
        restore_request(&a, a_id, 104, b_version, a_version),
        "unknownSavedVersion",
    );
    error(
        host,
        restore_request(&a, a_id, 104, a_version, b_version),
        "unknownSavedVersion",
    );
    let failed_quit = close_request(&b, 104, true);
    error(host, failed_quit.clone(), "documentsOpen");
    error(
        host,
        restore_request(&a, a_id, 104, a_version, a_version),
        "operationConflict",
    );

    let request = restore_request(&a, a_id, 105, a_version, a_version);
    let original = ok(host, request.clone());
    let a = &original["page"];
    let pending = open_slot(host, a, "9");
    assert_eq!(pending["kind"], "recovery");
    let failed_close = close_request(&b, 105, false);
    error(host, failed_close.clone(), "operationConflict");
    assert_eq!(ok(host, request.clone()), original);

    let fresh_a = restore_request(a, a_id, 106, a_version, a_version);
    error(host, fresh_a.clone(), "recoveryPending");
    // A Restore in another managed tab leaves these choices addressable.
    let upload_status = upload(host, a, "1");
    assert_eq!(
        ok(host, restore_request(&b, b_id, 107, b_version, b_version))["reply"]["change"]["kind"],
        "edited"
    );
    assert_eq!(ok(host, upload_status)["state"], "uploading");
    assert_eq!(open_slot(host, a, "9"), pending);
    error(host, failed_quit, "documentsOpen");
    error(host, failed_close, "operationConflict");
    let mut discard = project(
        a,
        json!({
            "action":"discardRecovery","id":"9","token":pending["token"],"operation":operation(105)
        }),
    );
    error(host, discard.clone(), "operationConflict");
    discard["operation"] = json!(operation(108));
    assert_eq!(ok(host, discard)["kind"], "cancelled");
    error(
        host,
        restore_request(a, a_id, 108, a_version, a_version),
        "operationConflict",
    );
    assert_eq!(ok(host, request), original);
    assert_eq!(ok(host, fresh_a)["reply"]["change"]["kind"], "unchanged");
}

#[test]
fn restore_repairs_a_removed_voice_staff_and_bar_and_replays_its_original_page() {
    let library = Library::new();
    let host = &mut library.host();
    let a = example(host, 1);
    let at_zero = put(host, &a, 100);
    let v1 = save(host, &at_zero, 101);
    let first_staff = at_zero["staff"].clone();
    let slot = v1["project"]["id"].as_str().unwrap();
    let added = submit(
        host,
        &at_zero,
        102,
        json!({"do":"addGuitar","part":at_zero["score"]["parts"][0]["part"],"preset":"guitar"}),
    );
    let extra_staff = added["score"]["parts"][1]["staves"][0]["staff"].clone();
    let mut lane = page_request();
    lane["staff"] = extra_staff.clone();
    let voice = ok(
        host,
        json!({
            "call":"submit",
            "intent":{"session":added["score"]["session"],"expected":added["score"]["revision"],
                      "operation":operation(103),"action":{"do":"addVoice","staff":extra_staff,"voice":2}},
            "page":lane
        }),
    );
    assert_eq!(voice["reply"]["result"], "done");
    let voice = &voice["page"];
    let added_bar = submit(host, voice, 104, bar_action("insertBefore", voice));
    let extra_bar = added_bar["score"]["measures"][0]["measure"].clone();
    assert_ne!(extra_bar, at_zero["score"]["measures"][0]["measure"]);
    let v2 = save(host, &added_bar, 105);
    let mut request = restore_request(&added_bar, slot, 106, &v1["version"], &v2["version"]);
    request["page"]["staff"] = extra_staff.clone();
    request["page"]["voice"] = json!(2);
    request["page"]["caret"] = json!({"measure":extra_bar,"onset":"0"});
    let restored = ok(host, request.clone());
    let repaired = &restored["page"];
    assert_eq!(repaired["staff"], first_staff);
    assert_eq!(repaired["voice"], 1);
    assert_eq!(repaired["score"]["parts"].as_array().unwrap().len(), 1);
    assert_eq!(
        repaired["score"]["measures"][0]["measure"],
        at_zero["score"]["measures"][0]["measure"]
    );
    assert_eq!(ok(host, request.clone()), restored);

    let undone = submit(host, repaired, 107, json!({"do":"undo"}));
    assert_eq!(undone["project"]["dirty"], false);
    let replayed = ok(host, request);
    assert_eq!(replayed["reply"], restored["reply"]);
    assert_eq!(replayed["page"]["staff"], extra_staff);
    assert_eq!(replayed["page"]["voice"], 2);
    assert_eq!(
        replayed["page"]["score"]["measures"][0]["measure"],
        extra_bar
    );
    assert_eq!(replayed["page"]["canRedo"], true);

    let implicit = restore_request(&undone, slot, 108, &v2["version"], &v2["version"]);
    let accepted = ok(host, implicit.clone());
    assert_eq!(accepted["reply"]["change"]["kind"], "unchanged");
    let reordered = submit(
        host,
        &undone,
        109,
        json!({"do":"movePart","part":undone["score"]["parts"][0]["part"],"direction":"down"}),
    );
    let current = read(host, &reordered);
    assert_eq!(current["staff"], extra_staff);
    let replayed = ok(host, implicit);
    assert_eq!(replayed["reply"], accepted["reply"]);
    assert_eq!(replayed["page"]["staff"], first_staff);
    assert_eq!(
        replayed["page"]["score"]["revision"],
        current["score"]["revision"]
    );
}

#[test]
fn interrupted_restore_recovers_work_separately_and_preserves_exact_saves() {
    use librecompose_project_io::VersionId;

    let library = Library::new();
    let mut host = library.host();
    let launcher = example(&mut host, 1);
    let v1_page = put(&mut host, &launcher, 100);
    let first = save(&mut host, &v1_page, 101);
    let v2_page = refret(&mut host, &v1_page, 102, 2);
    let second = save(&mut host, &v2_page, 103);
    ok(&mut host, close_request(&v2_page, 104, false));
    let slot_id = first["project"]["id"].as_str().unwrap();
    let slot = library.0.join(slot_id);
    let mut writer = Writer::open(&slot).unwrap();
    let ids = writer.versions(None, 20).unwrap();
    assert_eq!(ids.len(), 2);
    let stored = |writer: &Writer, id: VersionId| {
        let version = writer.version(id).unwrap();
        (version.digest, version.project)
    };
    let originals = [stored(&writer, ids[0]), stored(&writer, ids[1])];
    writer.close_clean().unwrap();
    drop(writer);

    let launcher = example(&mut host, 2);
    let attached = open_slot(&mut host, &launcher, slot_id)["page"].clone();
    let request = restore_request(
        &attached,
        slot_id,
        105,
        &first["version"],
        &second["version"],
    );
    let restored = ok(&mut host, request);
    assert_eq!(restored["page"]["project"]["dirty"], true);
    assert_eq!(restored["page"]["canUndo"], true);
    drop(host); // Simulate exit without clean Close, Save or Discard.

    let ready = &mut Host::preview("01234567-89ab-4def-8123-456789abcdee".to_owned())
        .unwrap()
        .with_preview_library(library.0.clone());
    let launcher = example(ready, 1);
    let offer = open_slot(ready, &launcher, slot_id);
    assert_eq!(offer["kind"], "recovery");
    assert_eq!(offer["hasSaved"], true);
    let recovered = ok(
        ready,
        project(
            &launcher,
            json!({
                "action":"recover","id":slot_id,"token":offer["token"]
            }),
        ),
    )["page"]
        .clone();
    assert_eq!(recovered["project"]["dirty"], true);
    assert_eq!(recovered["canUndo"], false);
    assert_eq!(recovered["canRedo"], false);
    assert_eq!(recovered["lastOperation"], Json::Null);
    let path = "/score/parts/0/staves/0/bars/0/voices/0/cells/0/notes/0/stop/fret";
    assert_eq!(recovered.pointer(path).unwrap(), 0);
    assert_eq!(ok(ready, list(&recovered))["head"], second["version"]);
    let discarded = project(
        &recovered,
        json!({
            "action":"closeProject","operation":operation(106),"discard":true
        }),
    );
    ok(ready, discarded);
    let writer = Writer::open(&slot).unwrap();
    assert_eq!(writer.current_version(), Some(ids[1]));
    assert_eq!(writer.versions(None, 20).unwrap(), ids);
    assert_eq!(
        [stored(&writer, ids[0]), stored(&writer, ids[1])],
        originals
    );
    assert_eq!(writer.history(), (0, 0));
}

#[test]
fn restore_fences_writer_drift_and_preserves_the_attached_score() {
    let library = Library::new();
    let host = &mut library.host();
    let a = example(host, 1);
    let saved = save(host, &a, 100);
    let dirty = put(host, &a, 101);
    let ident = saved["project"]["id"].as_str().unwrap();
    let version = &saved["version"];
    let slot = library.0.join(ident);
    let moved = library.0.join("moved");
    fs::rename(&slot, &moved).unwrap();
    let request = restore_request(&dirty, ident, 102, version, version);
    error(host, request.clone(), "projectUncertain");
    fs::rename(&moved, &slot).unwrap();
    error(host, request, "projectUncertain");
    assert_eq!(read(host, &dirty), dirty);
    assert_eq!(
        ok(
            host,
            project(
                &dirty,
                json!({"action":"leaveUncertain","operation":operation(103)})
            )
        )["kind"],
        "closed"
    );
}

fn guitar_song(guitars: usize) -> Project {
    use librecompose_project_core::{
        Alteration, Event, EventId, Fingering, Fret, LocalOffset, MeasurePosition, Note, NoteId,
        NoteValue, Rational, SpelledPitch, Step, StringNumber, WrittenValue,
    };

    let measure = |bar: u128| MeasureId::new(10_000 + bar).unwrap();
    let mut counter = 1_000_000;
    let mut next = || {
        counter += 1;
        counter
    };
    let note = |id, string, fret, step, octave| {
        Note::fretted(
            NoteId::new(id).unwrap(),
            SpelledPitch::new(step, Alteration::Natural, octave).unwrap(),
            Fingering::new(StringNumber::new(string).unwrap(), Fret::new(fret)),
        )
    };
    let parts = (0..guitars).map(|part| {
        let mut events = Vec::new();
        for bar in 0..100 {
            for attack in 0..8 {
                let position = MeasurePosition::new(
                    measure(bar),
                    LocalOffset::new(Rational::new(attack, 2).unwrap()).unwrap(),
                );
                let id = EventId::new(next()).unwrap();
                let notes = if part == 0 {
                    vec![note(next(), 1, 3, Step::G, 4)]
                } else {
                    vec![
                        note(next(), 5, 2, Step::B, 2),
                        note(next(), 6, 0, Step::E, 2),
                    ]
                };
                events.push(
                    Event::chord(
                        id,
                        position,
                        WrittenValue::new(NoteValue::Eighth, 0).unwrap(),
                        notes,
                    )
                    .unwrap(),
                );
            }
        }
        let voice = Voice::new(VoiceNumber::new(1).unwrap(), events).unwrap();
        let staff = Staff::new(StaffId::new(100 + part as u128).unwrap(), [voice]).unwrap();
        Part::new(
            PartId::new(1 + part as u128).unwrap(),
            InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
            [staff],
        )
        .unwrap()
    });
    let timeline = Timeline::new(
        (0..100).map(|bar| Measure::with_time_signature(measure(bar), TimeSignature::COMMON_TIME)),
    )
    .unwrap();
    Project::new(
        ProjectId::new(9).unwrap(),
        timeline,
        Some(Score::new(parts).unwrap()),
    )
    .unwrap()
}

#[test]
fn ordinary_guitar_saves_can_be_compared_and_restored() {
    for (guitars, pair_bytes) in [(2, 907_752), (3, 1_428_460)] {
        let library = Library::new();
        let slot = library.slot("1");
        drop(Writer::create(&slot, guitar_song(guitars), &[]).unwrap());

        let mut host = library.host();
        let launcher = example(&mut host, 1);
        let offer = open_slot(&mut host, &launcher, "1");
        assert_eq!(offer["kind"], "recovery");
        assert_eq!(offer["hasSaved"], false);
        let start = ok(
            &mut host,
            project(
                &launcher,
                json!({"action":"recover","id":"1","token":offer["token"]}),
            ),
        )["page"]
            .clone();
        let first = save(&mut host, &start, 10);
        let at_five = refret(&mut host, &start, 11, 5);
        let second = save(&mut host, &at_five, 12);
        ok(&mut host, close_request(&at_five, 13, false));
        drop(host);

        let writer = Writer::open(&slot).unwrap();
        let versions = writer.versions(None, 20).unwrap();
        let [before, after] = versions.as_slice() else {
            panic!("two Saves expected")
        };
        let digests = versions
            .iter()
            .map(|version| writer.version(*version).unwrap().digest)
            .collect::<Vec<_>>();
        assert!(
            writer
                .review_pair(*after, *before, *after, pair_bytes)
                .is_ok()
        );
        assert!(matches!(
            writer.review_pair(*after, *before, *after, pair_bytes - 1),
            Err(librecompose_project_io::Error::Limit(
                "saved comparison payload bytes"
            ))
        ));
        drop(writer);

        let mut host = Host::preview("01234567-89ab-4def-8123-456789abcdee".into())
            .unwrap()
            .with_preview_library(library.0.clone());
        let launcher = example(&mut host, 1);
        let opened = open_slot(&mut host, &launcher, "1");
        assert_eq!(opened["kind"], "opened");
        let page = read(&mut host, &opened["page"]);
        let first = &first["version"];
        let second = &second["version"];
        let listing = ok(&mut host, list(&page));
        let path = "/score/parts/0/staves/0/bars/0/voices/0/cells/0/notes/0";
        let note = page.pointer(path).unwrap()["note"].clone();
        assert_eq!(page.pointer(path).unwrap()["stop"]["fret"], 5);
        assert_eq!(page["canUndo"], false);
        assert_eq!(page["canRedo"], false);
        assert_eq!(listing["head"], *second);
        assert_eq!(listing["versions"], json!([first, second]));
        for (before, after, before_fret, after_fret) in
            [(first, second, 3, 5), (second, first, 5, 3)]
        {
            let comparison = ok(&mut host, compare(&page, second, before, after));
            assert_eq!(comparison["notes"]["changed"], 1);
            assert_eq!(comparison["notes"]["added"], 0);
            assert_eq!(comparison["notes"]["removed"], 0);
            let changed = &comparison["notes"]["sample"][0];
            // The seeded first attack is event 1,000,001 and its original note is next.
            assert_eq!(changed["id"], format!("{:032x}", 1_000_002_u128));
            assert_eq!(changed["before"]["stop"]["fret"], before_fret);
            assert_eq!(changed["after"]["stop"]["fret"], after_fret);
        }
        assert_eq!(read(&mut host, &page), page);

        let identity = ok(&mut host, restore_request(&page, "1", 19, second, second));
        assert_eq!(identity["reply"]["change"]["kind"], "unchanged");
        assert_eq!(identity["page"], page);
        let dirty = refret(&mut host, &page, 20, 7);
        let request = restore_request(&dirty, "1", 21, first, second);
        let restore = ok(&mut host, request.clone());
        let restored = &restore["page"];
        let prior_revision: u64 = dirty["score"]["revision"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap();
        assert_eq!(
            restore["reply"]["revision"],
            (prior_revision + 1).to_string()
        );
        assert_eq!(restore["reply"]["change"]["kind"], "edited");
        assert_eq!(restored.pointer(path).unwrap()["note"], note);
        assert_eq!(restored.pointer(path).unwrap()["stop"]["fret"], 3);
        let undone = submit(&mut host, restored, 22, json!({"do":"undo"}));
        assert_eq!(undone.pointer(path).unwrap()["note"], note);
        assert_eq!(undone.pointer(path).unwrap()["stop"]["fret"], 7);
        assert_eq!(undone["project"]["dirty"], true);
        let replay = ok(&mut host, request);
        assert_eq!(replay["reply"], restore["reply"]);
        assert_eq!(replay["page"], undone);
        let redone = submit(&mut host, &undone, 23, json!({"do":"redo"}));
        assert_eq!(redone.pointer(path).unwrap()["stop"]["fret"], 3);
        assert_eq!(
            ok(&mut host, list(&redone))["versions"],
            json!([first, second])
        );
        ok(
            &mut host,
            project(
                &redone,
                json!({"action":"closeProject","operation":operation(24),"discard":true}),
            ),
        );
        drop(host);

        let writer = Writer::open(&slot).unwrap();
        assert!(writer.recovery_offer().is_none());
        assert_eq!(writer.current_version(), Some(versions[1]));
        assert_eq!(writer.versions(None, 20).unwrap(), versions);
        assert_eq!(
            versions
                .iter()
                .map(|version| writer.version(*version).unwrap().digest)
                .collect::<Vec<_>>(),
            digests
        );
    }
}

#[test]
fn large_save_can_be_restored_even_when_compare_refuses_it() {
    use librecompose_project_core::SongMetadata;
    use librecompose_project_io::Error;

    // Canonical records for these metered measures and explicit play order
    // have a 121-byte stride. The ASCII title makes both stored fixtures
    // land exactly on the respective comparison admission boundary.
    for (bars, letters, budget) in [(4_327, 45, 1_048_576), (8_660, 40, 2_097_152)] {
        let library = Library::new();
        let slot = library.slot("1");
        let seed = synthetic_project(Media::default());
        let measures = (100..100 + bars).map(|id| {
            Measure::with_time_signature(MeasureId::new(id).unwrap(), TimeSignature::COMMON_TIME)
        });
        let title = "A".repeat(letters);
        let large = Project::with_media(
            seed.id(),
            Timeline::new(measures).unwrap(),
            seed.score().cloned(),
            Media::default(),
        )
        .unwrap()
        .with_song_metadata(SongMetadata::new(&title, "", "").unwrap());
        let mut writer = Writer::create(&slot, large, &[]).unwrap();
        let version = direct_save(&mut writer, 1);
        let id = writer.current_version().unwrap();
        assert!(
            writer.review_pair(id, id, id, budget).is_ok(),
            "{bars} bars"
        );
        assert!(matches!(
            writer.review_pair(id, id, id, budget - 1),
            Err(Error::Limit("saved comparison payload bytes"))
        ));
        writer.close_clean().unwrap();

        let host = &mut library.host();
        let launcher = example(host, 1);
        let opened = open_slot(host, &launcher, "1");
        let attached = read(host, &opened["page"]);
        assert_eq!(
            ok(host, compare(&attached, &version, &version, &version))["unchanged"],
            true
        );
        let longer = title.clone() + "A";
        let changed = edit(
            host,
            &attached,
            100,
            json!({
                "do":"setSongMetadata","title":longer,"artist":"","author":""
            }),
        );
        let newer = save(host, &changed, 101)["version"].clone();
        let page = read(host, &changed);
        let pair = compare(&page, &newer, &version, &newer);
        if budget == 1_048_576 {
            assert_eq!(ok(host, pair)["songMetadataChanged"], true);
        } else {
            let refused = call(host, pair);
            assert_eq!(
                refused["error"]["reason"], "savedComparisonTooLarge",
                "{refused}"
            );
            assert!(
                refused["error"]["message"]
                    .as_str()
                    .unwrap()
                    .contains("2 MiB")
            );
        }
        assert_eq!(read(host, &page), page);
        let restored = ok(host, restore_request(&page, "1", 102, &newer, &newer));
        assert_eq!(restored["reply"]["change"]["kind"], "unchanged");
        assert_eq!(restored["page"], page);
        let restored = ok(host, restore_request(&page, "1", 103, &version, &newer));
        assert_eq!(restored["reply"]["change"]["kind"], "edited");
        assert_eq!(restored["page"]["songMetadata"]["title"], title);
        assert_eq!(
            ok(host, list(&restored["page"]))["versions"],
            json!([version, newer])
        );
    }
}

#[test]
fn an_ordinary_restored_page_can_exceed_the_comparison_reply_limit() {
    let library = Library::new();
    let host = &mut library.host();
    let blank = example(host, 1);
    let at_zero = put(host, &blank, 100);
    let first_part = &at_zero["score"]["parts"][0]["part"];
    let mut expanded = at_zero.clone();
    for id in 101..=105 {
        expanded = submit(
            host,
            &expanded,
            id,
            json!({"do":"addGuitar","part":first_part,"preset":"guitar"}),
        );
    }
    let saved = save(host, &expanded, 106);
    let at_five = refret(host, &expanded, 107, 5);
    let slot = saved["project"]["id"].as_str().unwrap();
    let version = &saved["version"];
    let request = restore_request(&at_five, slot, 108, version, version);
    let response = host.answer(&request.to_string());
    assert!(response.len() > 64 * 1024, "{}", response.len());
    let reply: Json = serde_json::from_str(&response).unwrap();
    assert_eq!(reply["ok"]["reply"]["change"]["kind"], "edited");
    assert_eq!(reply["ok"]["page"]["project"]["dirty"], false);
    assert_eq!(host.answer(&request.to_string()), response);
}

fn prior_two_staff_restore(voice_one_on_b: bool, undo_from_b: bool) {
    use librecompose_project_io::{Edit, Intent};

    let library = Library::new();
    let slot = library.slot("1");
    let seed = synthetic_project(Media::default());
    let part = &seed.score().unwrap().parts()[0];
    let b_id = StaffId::new(4).unwrap();
    let voices_b = voice_one_on_b.then(|| Voice::new(VoiceNumber::new(1).unwrap(), []).unwrap());
    let staff_b = Staff::new(b_id, voices_b).unwrap();
    let part = Part::new(
        part.id(),
        part.instrument().clone(),
        [part.staves()[0].clone(), staff_b],
    )
    .unwrap();
    let original = Project::new(
        seed.id(),
        seed.timeline().clone(),
        Some(Score::new([part]).unwrap()),
    )
    .unwrap();
    let mut writer = Writer::create(&slot, original, &[]).unwrap();
    let first = direct_save(&mut writer, 1);
    let add = writer.request(
        OperationId::new(2).unwrap(),
        Intent::Edit(vec![Edit::AddVoice {
            staff: b_id,
            voice: VoiceNumber::new(2).unwrap(),
        }]),
    );
    assert!(matches!(
        writer.submit(&add).unwrap().effect,
        Effect::Edited(..)
    ));
    let second = direct_save(&mut writer, 3);
    let undo = writer.request(OperationId::new(4).unwrap(), Intent::Undo);
    assert!(matches!(
        writer.submit(&undo).unwrap().effect,
        Effect::Undone(..)
    ));
    let saved_ids = writer.versions(None, 8).unwrap();
    assert_eq!(saved_ids.len(), 2);
    assert_eq!(writer.current_version(), Some(saved_ids[1]));
    assert!(writer.is_dirty());
    let digest = |writer: &Writer, id| writer.version(id).unwrap().digest;
    let originals = [digest(&writer, saved_ids[0]), digest(&writer, saved_ids[1])];
    drop(writer);

    let mut host = library.host();
    let launcher = example(&mut host, 1);
    let offer = open_slot(&mut host, &launcher, "1");
    assert_eq!(offer["kind"], "recovery");
    let recovered = ok(
        &mut host,
        project(
            &launcher,
            json!({"action":"recover","id":"1","token":offer["token"]}),
        ),
    );
    let recovered = &recovered["page"];
    let staff_a = &recovered["staff"];
    let staff_b = &recovered["score"]["parts"][0]["staves"][1]["staff"];
    let b_voices = "/score/parts/0/staves/1/bars/0/voices";
    let voices_before = recovered.pointer(b_voices).unwrap();
    assert_eq!(
        voices_before.as_array().unwrap().len(),
        usize::from(voice_one_on_b)
    );
    assert_eq!(recovered["project"]["dirty"], true);
    assert_eq!(recovered["canUndo"], false);
    assert_eq!(recovered["canRedo"], false);

    let from_a = restore_request(recovered, "1", 100, &second, &second);
    let edited = ok(&mut host, from_a.clone());
    let current = &edited["page"];
    assert_eq!(edited["reply"]["change"]["kind"], "edited");
    assert_eq!(current["project"]["dirty"], false);
    assert_eq!(current["canUndo"], true);
    if !voice_one_on_b {
        error(
            &mut host,
            restore_request(current, "1", 103, &first, &second),
            "projectUnsupported",
        );
    }

    let read_lane = |host: &mut Host, staff: &Json, voice| {
        let mut lane = page_request();
        lane["staff"] = staff.clone();
        lane["voice"] = json!(voice);
        ok(
            host,
            json!({"call":"read","session":current["score"]["session"],"page":lane}),
        )
    };
    let mut from_b = restore_request(current, "1", 101, &second, &second);
    from_b["page"]["staff"] = staff_b.clone();
    from_b["page"]["voice"] = json!(2);
    let b2 = read_lane(&mut host, staff_b, 2);
    let unchanged = ok(&mut host, from_b.clone());
    assert_eq!(unchanged["reply"]["change"]["kind"], "unchanged");
    assert_eq!(unchanged["reply"]["revision"], current["score"]["revision"]);
    assert_eq!(unchanged["page"], b2);
    assert_eq!(ok(&mut host, from_b.clone()), unchanged);

    let saved_lane = if voice_one_on_b { staff_b } else { staff_a };
    let undo_page = if undo_from_b {
        from_b["page"].clone()
    } else {
        page_request()
    };
    let undone = ok(
        &mut host,
        json!({
            "call":"submit",
            "intent":{"session":current["score"]["session"],"expected":current["score"]["revision"],
                      "operation":operation(102),"action":{"do":"undo"}},
            "page":undo_page
        }),
    );
    assert_eq!(undone["reply"]["change"]["kind"], "undone");
    let undone = &undone["page"];
    assert_eq!(
        &undone["staff"],
        if undo_from_b { saved_lane } else { staff_a }
    );
    assert_eq!(undone["voice"], 1);
    assert_eq!(undone["project"]["dirty"], true);
    assert_eq!(undone["canUndo"], false);
    assert_eq!(undone["canRedo"], true);
    assert_eq!(undone.pointer(b_voices).unwrap(), voices_before);
    assert_ne!(undone["score"]["revision"], unchanged["reply"]["revision"]);

    let replay_a = ok(&mut host, from_a);
    assert_eq!(replay_a["reply"], edited["reply"]);
    assert_eq!(replay_a["page"], read_lane(&mut host, staff_a, 1));
    let replay_b = ok(&mut host, from_b);
    assert_eq!(replay_b["reply"], unchanged["reply"]);
    assert_eq!(replay_b["page"], read_lane(&mut host, saved_lane, 1));
    assert_eq!(
        replay_b["page"]["score"]["revision"],
        undone["score"]["revision"]
    );
    assert_eq!(replay_b["page"]["lastOperation"], operation(102));
    assert_eq!(replay_b["page"]["canRedo"], true);
    assert_eq!(replay_b["page"]["project"]["dirty"], true);
    let list = ok(&mut host, list(undone));
    assert_eq!(list["head"], second);
    assert_eq!(list["versions"], json!([first, second]));
    drop(host);

    let writer = Writer::open(slot).unwrap();
    assert_eq!(writer.current_version(), Some(saved_ids[1]));
    assert_eq!(
        [digest(&writer, saved_ids[0]), digest(&writer, saved_ids[1])],
        originals
    );
}

#[test]
fn prior_two_staff_restore_replay_repairs_an_empty_staff_after_undo_from_a() {
    prior_two_staff_restore(false, false);
}

#[test]
fn prior_two_staff_restore_undo_repairs_the_empty_staff_when_initiated_from_b2() {
    prior_two_staff_restore(false, true);
}

#[test]
fn prior_two_staff_restore_keeps_b_when_voice_one_survives() {
    prior_two_staff_restore(true, true);
}

#[test]
fn bend_comparison_caps_the_sample_and_restore_keeps_exact_interior_points() {
    // All four heights take two digits and both interior times take two digits.
    let earlier = json!([[0, 10], [31, 12], [81, 11], [100, 10]]);
    let later = json!([[0, 10], [97, 12], [99, 11], [100, 10]]);
    let library = Library::new();
    let mut host = library.host();
    let blank = example(&mut host, 1);
    let attacks = (0..40).map(|index| json!({
        "do":"insertFret",
        "at":{"staff":blank["staff"],"voice":1,
              "measure":blank["score"]["measures"][index / 8]["measure"],
              "onset":if index % 2 == 0 {format!("{}", index % 8 / 2)} else {format!("{}/2", index % 8)}},
        "value":{"base":"eighth","dots":0},"stop":{"string":1,"fret":3}
    })).collect::<Vec<_>>();
    let plain = submit(&mut host, &blank, 100, json!({"do":"edit","edits":attacks}));
    let plain_save = save(&mut host, &plain, 101);
    let slot = plain_save["project"]["id"].as_str().unwrap();
    let mark_all = |page: &Json, shape: &Json| {
        let edits = page["score"]["parts"][0]["staves"][0]["bars"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|bar| bar["voices"][0]["cells"].as_array().unwrap())
            .filter(|cell| cell["kind"] == "notes")
            .map(|cell| json!({"do":"setBend","note":cell["notes"][0]["note"],"bend":shape}))
            .collect::<Vec<_>>();
        assert_eq!(edits.len(), 40);
        json!({"do":"edit","edits":edits})
    };
    let first = submit(&mut host, &plain, 102, mark_all(&plain, &earlier));
    let before = save(&mut host, &first, 103)["version"].clone();
    let second = submit(&mut host, &first, 104, mark_all(&first, &later));
    let head = save(&mut host, &second, 105)["version"].clone();
    let first_note = "/score/parts/0/staves/0/bars/0/voices/0/cells/0/notes/0";
    let mut unmarked = plain.pointer(first_note).unwrap().clone();
    unmarked.as_object_mut().unwrap().remove("tieCandidate");
    let marked = second.pointer(first_note).unwrap();
    assert_eq!(marked.to_string().len() - unmarked.to_string().len(), 41);
    ok(
        &mut host,
        project(
            &second,
            json!({
                "action":"closeProject","operation":operation(106),"discard":false
            }),
        ),
    );
    drop(host);

    let mut reopened = library.host();
    let launcher = example(&mut reopened, 2);
    let page = open_slot(&mut reopened, &launcher, slot)["page"].clone();
    let first_bend = "/score/parts/0/staves/0/bars/0/voices/0/cells/0/notes/0/bend";
    assert_eq!(page.pointer(first_bend), Some(&later));
    let request = compare(&page, &head, &before, &head).to_string();
    let response = reopened.answer(&request);
    assert!(response.len() <= 64 * 1024, "{}", response.len());
    assert_eq!(reopened.answer(&request), response);
    let result: Json = serde_json::from_str(&response).unwrap();
    let notes = &result["ok"]["notes"];
    assert_eq!(result["ok"]["unchanged"], false);
    assert_eq!(notes["changed"], 40);
    assert_eq!(notes["omitted"], 8);
    let sample = notes["sample"].as_array().unwrap();
    assert_eq!(sample.len(), 32);
    for row in sample {
        let mut a = row["before"].clone();
        let mut b = row["after"].clone();
        assert_eq!(
            a.as_object_mut().unwrap().remove("bend"),
            Some(earlier.clone())
        );
        assert_eq!(
            b.as_object_mut().unwrap().remove("bend"),
            Some(later.clone())
        );
        assert_eq!(row["before"].to_string().len() - a.to_string().len(), 41);
        assert_eq!(row["after"].to_string().len() - b.to_string().len(), 41);
        assert_eq!(a["midi"], 67);
        assert_eq!(a, b);
    }
    let plain_comparison = ok(
        &mut reopened,
        compare(&page, &head, &plain_save["version"], &head),
    );
    assert!(
        plain_comparison["notes"]["sample"][0]["before"]
            .get("bend")
            .is_none()
    );
    assert_eq!(read(&mut reopened, &page), page);
    let restore = restore_request(&page, slot, 107, &before, &head);
    let restored = ok(&mut reopened, restore.clone());
    assert_eq!(restored["page"].pointer(first_bend), Some(&earlier));
    assert_eq!(restored["reply"]["change"]["kind"], "edited");
    let undone = submit(&mut reopened, &restored["page"], 108, json!({"do":"undo"}));
    assert_eq!(undone.pointer(first_bend), Some(&later));
    let replayed = ok(&mut reopened, restore);
    assert_eq!(replayed["reply"], restored["reply"]);
    assert_eq!(replayed["page"], undone);
    let redone = submit(&mut reopened, &undone, 109, json!({"do":"redo"}));
    assert_eq!(redone.pointer(first_bend), Some(&earlier));
    assert_eq!(ok(&mut reopened, list(&redone))["head"], head);
}

#[test]
fn a_reopened_bend_operation_conflict_refuses_without_changing_the_receipt_or_score() {
    use librecompose_project_core::{
        Fingering, Fret, FrettedBend, KeySignature, LocalOffset, MeasurePosition, NoteInput,
        NoteValue, StringNumber, VoiceSlot, WrittenValue,
    };
    use librecompose_project_io::{Edit, Intent};

    let library = Library::new();
    let slot = library.slot("1");
    let seed = synthetic_project(Media::default());
    let measure = seed.timeline().measures()[0].id();
    let mut previous = Writer::create(&slot, seed, &[]).unwrap();
    let insert = previous.request(
        OperationId::new(1).unwrap(),
        Intent::Edit(vec![Edit::InsertNote {
            voice: VoiceSlot::new(StaffId::new(2).unwrap(), VoiceNumber::new(1).unwrap()),
            at: MeasurePosition::new(measure, LocalOffset::ZERO),
            value: WrittenValue::new(NoteValue::Quarter, 0).unwrap(),
            input: NoteInput::Fret {
                fingering: Fingering::new(StringNumber::new(1).unwrap(), Fret::new(3)),
                key: KeySignature::new(0).unwrap(),
            },
        }]),
    );
    previous.submit(&insert).unwrap();
    let note = previous
        .current()
        .unwrap()
        .describe_notes()
        .next()
        .unwrap()
        .note;
    let rise = [[0, 0], [50, 4], [100, 4]];
    let old_bend = previous.request(
        OperationId::new(2).unwrap(),
        Intent::Edit(vec![Edit::SetBend {
            note,
            bend: Some(FrettedBend::new(&rise).unwrap()),
        }]),
    );
    let original_receipt = previous.submit(&old_bend).unwrap();
    let saved = direct_save(&mut previous, 3);
    previous.close_clean().unwrap();
    drop(previous);

    let mut host = library.host();
    let launcher = example(&mut host, 1);
    let page = open_slot(&mut host, &launcher, "1")["page"].clone();
    let path = "/score/parts/0/staves/0/bars/0/voices/0/cells/0/notes/0";
    let original = page.pointer(path).unwrap();
    assert_eq!(original["bend"], json!(rise));
    assert_eq!(page["canUndo"], false);
    assert_eq!(page["canRedo"], false);
    let history = ok(&mut host, list(&page));
    assert_eq!(history["versions"], json!([saved]));
    let release = json!([[0, 4], [100, 0]]);
    let bend = json!({"do":"setBend","note":original["note"],"bend":release});
    let refret = json!({"do":"changeFret","note":original["note"],"stop":{"string":1,"fret":4}});
    let collision = |edits| {
        json!({
            "call":"submit",
            "intent":{"session":page["score"]["session"],"expected":page["score"]["revision"],
                      "operation":operation(2),"action":{"do":"edit","edits":edits}},
            "page":page_request()
        })
    };
    let single = collision(vec![bend.clone()]);
    let mut stale = single.clone();
    stale["intent"]["expected"] = json!(old_bend.expected.get().to_string());
    let current = ok(&mut host, stale);
    assert_eq!(current["reply"]["result"], "stale");
    assert_eq!(current["page"], page);

    for request in [single, collision(vec![refret.clone(), bend.clone()])] {
        let reply = ok(&mut host, request);
        assert_eq!(reply["reply"]["result"], "refused");
        assert_eq!(reply["reply"]["refusal"]["reason"], "operationConflict");
        assert_eq!(reply["page"], page);
    }
    error(&mut host, collision(vec![refret]), "operationConflict");
    assert_eq!(read(&mut host, &page), page);
    assert_eq!(ok(&mut host, list(&page)), history);

    let fresh = edit(&mut host, &page, 4, bend);
    assert_eq!(fresh.pointer(path).unwrap()["bend"], release);
    assert_eq!(fresh["canUndo"], true);
    let undone = submit(&mut host, &fresh, 5, json!({"do":"undo"}));
    assert_eq!(undone.pointer(path), Some(original));
    assert_eq!(undone["canUndo"], false);
    assert_eq!(undone["canRedo"], true);
    assert_eq!(ok(&mut host, list(&undone))["head"], saved);
    ok(&mut host, close_request(&undone, 6, false));
    let writer = Writer::open(&slot).unwrap();
    assert_eq!(writer.lookup(&old_bend).unwrap(), Some(original_receipt));
}

#[test]
fn title_only_compare_and_restore_preserve_the_entire_score() {
    let library = Library::new();
    let mut host = library.host();
    let blank = example(&mut host, 1);
    let note = put(&mut host, &blank, 100);
    let credits = |title| json!({"do":"setSongMetadata","title":title,"artist":"","author":""});
    let first = edit(&mut host, &note, 101, credits("First title"));
    let v1 = save(&mut host, &first, 102)["version"].clone();
    let second = edit(&mut host, &first, 103, credits("Second title"));
    let v2 = save(&mut host, &second, 104)["version"].clone();
    let page = read(&mut host, &second);
    let diff = ok(&mut host, compare(&page, &v2, &v1, &v2));
    assert_eq!(diff["songMetadataChanged"], true);
    for flag in [
        "unchanged",
        "scoreChanged",
        "timelineChanged",
        "mediaChanged",
    ] {
        assert_eq!(diff[flag], false, "{flag}");
    }
    let empty = json!({"added":0,"removed":0,"changed":0,"omitted":0,"sample":[]});
    assert_eq!(diff["notes"], empty);
    assert_eq!(diff["events"], empty);
    assert!(diff.get("transitions").is_none());
    assert_eq!(
        ok(&mut host, compare(&page, &v2, &v2, &v2))["unchanged"],
        true
    );
    assert_eq!(read(&mut host, &page), page);

    let restored = ok(&mut host, restore_request(&page, "1", 105, &v1, &v2));
    assert_eq!(restored["reply"]["change"]["kind"], "edited");
    let restored = &restored["page"];
    assert_eq!(restored["songMetadata"]["title"], "First title");
    assert_eq!(restored["project"]["dirty"], true);
    assert_eq!(restored["score"]["parts"], page["score"]["parts"]);
    let undone = submit(&mut host, restored, 106, json!({"do":"undo"}));
    assert_eq!(undone["songMetadata"]["title"], "Second title");
    assert_eq!(undone["project"]["dirty"], false);
    assert_eq!(undone["score"]["parts"], page["score"]["parts"]);
    assert_eq!(ok(&mut host, list(&undone))["versions"], json!([v1, v2]));
    drop(host);

    let writer = Writer::open(library.0.join("1")).unwrap();
    let versions = writer.versions(None, 20).unwrap();
    assert_eq!(versions.len(), 2);
    let first = writer.version(versions[0]).unwrap().project;
    let second = writer.version(versions[1]).unwrap().project;
    assert_eq!(first.song_metadata().title(), "First title");
    assert_eq!(second.song_metadata().title(), "Second title");
    assert_eq!(first.score(), second.score());
    assert_eq!(first.timeline(), second.timeline());
}
