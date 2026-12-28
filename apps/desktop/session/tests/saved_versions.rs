#![cfg(unix)]

use librecompose_desktop_session::Host;
use librecompose_project_core::{
    Capo, InstrumentAssignment, Measure, MeasureId, Media, OperationId, Part, PartId, Project,
    ProjectId, SampleRate, Score, Source, SourceId, Staff, StaffId, TimeSignature, Timeline, Track,
    TrackId, Voice, VoiceNumber,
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

fn submit(host: &mut Host, page: &Json, id: u128, action: Json) -> Json {
    let result = ok(
        host,
        json!({
            "call":"submit",
            "intent":{"session":page["score"]["session"],"expected":page["score"]["revision"],
                      "operation":operation(id),"action":action},
            "page":page_request()
        }),
    );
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
    assert!(refused.get("error").is_some(), "{refused}");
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
    assert_eq!(read(host, &live), live);
}
