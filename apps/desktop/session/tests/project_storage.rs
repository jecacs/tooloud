#![cfg(unix)]

use librecompose_desktop_session::Host;
use librecompose_project_core::{
    Alteration, Capo, Event, EventId, Fingering, Fret, InstrumentAssignment, LocalOffset, Measure,
    MeasureId, MeasurePosition, Note, NoteId, NoteValue, OperationId, OrdinaryLength, Part, PartId,
    Project, ProjectId, Rational, Score, SongMetadata, SpelledPitch, Staff, StaffId, Step,
    StringNumber, TimeSignature, Timeline, Voice, VoiceNumber, WrittenValue,
};
use librecompose_project_io::{Effect, Intent, SaveStart, Writer};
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
        let path = std::env::temp_dir().join(format!(
            "too-loud-storage-{}-{}",
            std::process::id(),
            NEXT_LIBRARY.fetch_add(1, Ordering::Relaxed)
        ));
        private_directory(&path);
        Self(path)
    }

    fn host(&self) -> Host {
        Host::preview("01234567-89ab-4def-8123-456789abcdef".into())
            .unwrap()
            .with_preview_library(self.0.clone())
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn private_directory(path: &std::path::Path) {
    DirBuilder::new().mode(0o700).create(path).unwrap();
}

fn call(host: &mut Host, request: Json) -> Json {
    serde_json::from_str(&host.answer(&request.to_string())).unwrap()
}

fn ok(host: &mut Host, request: Json) -> Json {
    let answer = call(host, request);
    assert!(answer.get("ok").is_some(), "{answer}");
    answer["ok"].clone()
}

fn page_query() -> Json {
    json!({"first":1,"count":8,"voice":1,"step":{"base":"quarter","dots":0}})
}

fn launcher(host: &mut Host) -> Json {
    ok(
        host,
        json!({"call":"open","score":"guitar","page":page_query(),"documentOperation":operation(1)}),
    )
}

fn operation(id: u128) -> String {
    format!("{id:032x}")
}

fn project(page: &Json, mut action: Json) -> Json {
    action["call"] = json!("project");
    action["session"] = page["score"]["session"].clone();
    action["revision"] = page["score"]["revision"].clone();
    action
}

fn read(host: &mut Host, page: &Json) -> Json {
    ok(
        host,
        json!({"call":"read","session":page["score"]["session"],"page":page_query()}),
    )
}

fn submit(page: &Json, id: u128, action: Json) -> Json {
    let mut request = page_query();
    request["staff"] = page["staff"].clone();
    request["caret"] = json!({"measure":page["score"]["measures"][0]["measure"],"onset":"0"});
    json!({
        "call":"submit",
        "intent":{"session":page["score"]["session"],"expected":page["score"]["revision"],
                  "operation":operation(id),"action":action},
        "page":request
    })
}

fn edit(command: Json) -> Json {
    json!({"do":"edit","edits":[command]})
}

fn padded_guitar(rests: u128, title: &str) -> Project {
    let long = MeasureId::new(17).unwrap();
    let length = OrdinaryLength::new(Rational::new(70_000, 1).unwrap()).unwrap();
    let bars = (1..=16).map(|id| {
        Measure::with_time_signature(MeasureId::new(id).unwrap(), TimeSignature::COMMON_TIME)
    });
    let timeline = Timeline::new(bars.chain([Measure::new(long, length)])).unwrap();
    let quarter = WrittenValue::new(NoteValue::Quarter, 0).unwrap();
    let at = |measure, beat| {
        MeasurePosition::new(
            measure,
            LocalOffset::new(Rational::new(beat, 1).unwrap()).unwrap(),
        )
    };
    let padding = (0..rests).map(|beat| {
        Event::rest(
            EventId::new(100 + beat).unwrap(),
            at(long, i64::try_from(beat).unwrap()),
            quarter,
        )
        .unwrap()
    });
    let note = Note::fretted(
        NoteId::new(99).unwrap(),
        SpelledPitch::new(Step::G, Alteration::Natural, 4).unwrap(),
        Fingering::new(StringNumber::new(1).unwrap(), Fret::new(3)),
    );
    let first = Event::chord(
        EventId::new(98).unwrap(),
        at(MeasureId::new(1).unwrap(), 0),
        quarter,
        vec![note],
    )
    .unwrap();
    let voice = Voice::new(
        VoiceNumber::new(1).unwrap(),
        std::iter::once(first).chain(padding),
    )
    .unwrap();
    let staff = Staff::new(StaffId::new(20).unwrap(), [voice]).unwrap();
    let part = Part::new(
        PartId::new(21).unwrap(),
        InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
        [staff],
    )
    .unwrap();
    Project::new(
        ProjectId::new(22).unwrap(),
        timeline,
        Some(Score::new([part]).unwrap()),
    )
    .unwrap()
    .with_song_metadata(SongMetadata::new(title, "", "").unwrap())
}

fn managed(library: &Library, score: Project) -> (Host, Json, librecompose_project_io::VersionId) {
    let slot = library.0.join("1");
    private_directory(&slot);
    let mut writer = Writer::create(slot, score, &[]).unwrap();
    let save = writer.save_request(OperationId::new(1).unwrap()).unwrap();
    let SaveStart::Captured(ticket) = writer.begin_save(&save).unwrap() else {
        panic!("first Save")
    };
    let Effect::Saved(version) = writer.finish_save_and_close(&ticket).unwrap().0.effect else {
        panic!("Save receipt")
    };
    let mut host = library.host();
    let home = launcher(&mut host);
    let opened = ok(&mut host, project(&home, json!({"action":"open","id":"1"})));
    assert_eq!(opened["kind"], "opened");
    let page = read(&mut host, &opened["page"]);
    (host, page, version)
}

fn size_cases(page: &Json) -> [(Json, &'static str); 10] {
    let part = &page["score"]["parts"][0];
    let bar = &page["score"]["measures"][0]["measure"];
    let numbered = json!({"measure":bar,"number":1});
    let note = &part["staves"][0]["bars"][0]["voices"][0]["cells"][0]["notes"][0]["note"];
    let at = json!({"staff":page["staff"],"voice":1,"measure":bar,"onset":"1"});
    let value = json!({"base":"quarter","dots":0});
    [
        (
            edit(json!({"do":"insertFret","at":at,"value":value,"stop":{"string":1,"fret":5}})),
            "scoreStorageLimit",
        ),
        (
            edit(json!({"do":"insertRest","at":at,"value":value})),
            "scoreStorageLimit",
        ),
        (
            edit(
                json!({"do":"setCapo","part":part["part"],"capo":12,"preserve":"frets","choices":[]}),
            ),
            "retuneStorageLimit",
        ),
        (
            edit(json!({"do":"setSection","at":numbered,"label":"Verse"})),
            "sectionStorageLimit",
        ),
        (
            edit(
                json!({"do":"setDynamic","staff":page["staff"],"measure":bar,"onset":"0","level":"ff"}),
            ),
            "dynamicStorageLimit",
        ),
        (
            edit(json!({"do":"setBend","note":note,"bend":[[0,0],[100,4]]})),
            "bendStorageLimit",
        ),
        (
            edit(json!({"do":"setArticulation","note":note,"articulation":"ghost","enabled":true})),
            "articulationStorageLimit",
        ),
        (
            edit(json!({"do":"setWrittenKey","staff":page["staff"],"at":numbered,"fifths":-3})),
            "barContextStorageLimit",
        ),
        (
            json!({"do":"bars","command":"duplicate","from":numbered,"to":numbered}),
            "barStorageLimit",
        ),
        (
            json!({"do":"addGuitar","part":part["part"],"preset":"guitar"}),
            "guitarStructureStorageLimit",
        ),
    ]
}

#[test]
fn managed_snapshot_limit_is_definite_for_each_edit_family() {
    // All requests below use a legal target and have a working acceptance twin.
    let roomy = Library::new();
    let (mut host, mut page, _) = managed(&roomy, padded_guitar(0, "Room"));
    for (index, (_, reason)) in size_cases(&page).iter().enumerate() {
        let id = 100 + 2 * index as u128;
        let action = size_cases(&page)[index].0.clone();
        let reply = ok(&mut host, submit(&page, id, action));
        assert_eq!(
            reply["reply"]["result"], "done",
            "{reason}: {}",
            reply["reply"]
        );
        assert_eq!(reply["reply"]["change"]["kind"], "edited", "{reason}");
        let undone = ok(
            &mut host,
            submit(&reply["page"], id + 1, json!({"do":"undo"})),
        );
        assert_eq!(undone["reply"]["change"]["kind"], "undone", "{reason}");
        page = read(&mut host, &undone["page"]);
        assert_eq!(page["project"]["dirty"], false, "{reason}");
    }
    drop(host);

    let tight = Library::new();
    // With the fixed padding, five ASCII title bytes leave 328 bytes free.
    // 83 four-byte scalars and one ASCII byte fill the remaining record exactly.
    let title = "🎸".repeat(83) + "a";
    let (mut host, page, version) = managed(&tight, padded_guitar(63_131, &title));
    let listing = ok(&mut host, project(&page, json!({"action":"listVersions"})));
    for (index, (action, reason)) in size_cases(&page).into_iter().enumerate() {
        let request = submit(&page, 100 + index as u128, action);
        let reply = ok(&mut host, request);
        assert_eq!(
            reply["reply"]["result"], "refused",
            "{reason}: {}",
            reply["reply"]
        );
        assert_eq!(reply["reply"]["refusal"]["reason"], reason);
        assert_eq!(reply["page"], page, "{reason}");
    }
    assert_eq!(read(&mut host, &page), page);
    assert_eq!(
        ok(&mut host, project(&page, json!({"action":"listVersions"}))),
        listing
    );
    let first = &size_cases(&page)[0].0;
    let repeated = ok(&mut host, submit(&page, 100, first.clone()));
    assert_eq!(repeated["reply"]["refusal"]["reason"], "scoreStorageLimit");
    assert_eq!(repeated["page"], page);
    // The failed edit did not bind 100. A smaller request can reuse it at the
    // same revision. Then restoring the full Save publishes a supported 8 MiB snapshot.
    let shorten = edit(json!({"do":"setSongMetadata","title":"Short","artist":"","author":""}));
    let shortened = ok(&mut host, submit(&page, 100, shorten));
    assert_eq!(shortened["reply"]["change"]["kind"], "edited");
    let shortened = &shortened["page"];
    let head = &listing["head"];
    let full = ok(
        &mut host,
        project(
            shortened,
            json!({
                "action":"restoreVersion","id":"1","operation":operation(110),
                "source":head,"head":head,"page":page_query()
            }),
        ),
    );
    assert_eq!(full["reply"]["change"]["kind"], "edited");
    let full = &full["page"];
    assert_eq!(full["songMetadata"]["title"], title);
    assert_eq!(full["project"]["dirty"], false);
    let restored_music = &full["score"]["parts"];
    assert_eq!(restored_music, &page["score"]["parts"]);
    let undone = ok(&mut host, submit(full, 111, json!({"do":"undo"})));
    assert_eq!(undone["page"]["songMetadata"]["title"], "Short");
    assert_eq!(undone["page"]["project"]["dirty"], true);
    let redone = ok(
        &mut host,
        submit(&undone["page"], 112, json!({"do":"redo"})),
    );
    assert_eq!(redone["page"]["songMetadata"]["title"], title);
    assert_eq!(redone["page"]["project"]["dirty"], false);
    drop(host);

    let writer = Writer::open(tight.0.join("1")).unwrap();
    assert_eq!(writer.current_version(), Some(version));
    assert!(writer.recovery_offer().is_none());
    assert!(matches!(
        writer.review_pair(version, version, version, 2 * 8_388_608 - 1),
        Err(librecompose_project_io::Error::Limit(
            "saved comparison payload bytes"
        ))
    ));
    assert!(
        writer
            .review_pair(version, version, version, 2 * 8_388_608)
            .is_ok()
    );
    for id in 101..110 {
        let probe = writer.request(OperationId::new(id).unwrap(), Intent::Undo);
        assert_eq!(writer.lookup(&probe).unwrap(), None);
    }
}

fn open(host: &mut Host, page: &Json, id: &str) -> Json {
    call(host, project(page, json!({"action":"open","id":id})))
}

#[test]
fn incomplete_first_save_is_explained_without_changing_the_slot() {
    let library = Library::new();
    let slot = library.0.join("1");
    private_directory(&slot);
    let lock = slot.join(".project.lock");
    let database = slot.join("project.sqlite3");
    let mut host = library.host();
    let home = launcher(&mut host);
    let incomplete = |answer: Json| {
        assert_eq!(answer["error"]["reason"], "projectStorageFailed");
        assert!(
            answer["error"]["message"]
                .as_str()
                .unwrap()
                .contains("Its files have been kept"),
            "{answer}",
        );
        assert!(!answer.to_string().contains(slot.to_str().unwrap()));
    };

    incomplete(open(&mut host, &home, "1"));
    assert_eq!(fs::read_dir(&slot).unwrap().count(), 0);
    let lock_file = fs::File::create(&lock).unwrap();
    lock_file.try_lock().unwrap();
    assert_eq!(
        open(&mut host, &home, "1")["error"]["reason"],
        "projectBusy"
    );
    assert!(!database.exists());
    fs::write(&database, []).unwrap();
    assert_eq!(
        open(&mut host, &home, "1")["error"]["reason"],
        "projectBusy"
    );
    lock_file.unlock().unwrap();
    fs::remove_file(&database).unwrap();

    incomplete(open(&mut host, &home, "1"));
    assert_eq!(fs::read_dir(&slot).unwrap().count(), 1);
    fs::write(&database, []).unwrap();
    for _ in 0..2 {
        incomplete(open(&mut host, &home, "1"));
        assert_eq!(fs::read_dir(&slot).unwrap().count(), 2);
        assert!(fs::read(&lock).unwrap().is_empty());
        assert!(fs::read(&database).unwrap().is_empty());
        assert_eq!(read(&mut host, &home), home);
    }

    let saved = ok(
        &mut host,
        project(&home, json!({"action":"save","operation":operation(10)})),
    );
    assert_eq!(saved["project"]["id"], "2");
    assert_eq!(
        ok(&mut host, project(&home, json!({"action":"list"})))["ids"],
        json!(["2", "1"])
    );
    drop(host);
    let mut restarted = library.host();
    let home = launcher(&mut restarted);
    let opened = open(&mut restarted, &home, "2");
    assert_eq!(opened["ok"]["kind"], "opened");
    assert_eq!(opened["ok"]["page"]["project"]["dirty"], false);
    incomplete(open(&mut restarted, &home, "1"));
    assert_eq!(fs::read_dir(&slot).unwrap().count(), 2);
}

#[test]
fn other_footprints_keep_their_own_open_outcome() {
    use std::os::unix::fs::symlink;

    let library = Library::new();
    let mut host = library.host();
    let home = launcher(&mut host);
    let slot = library.0.join("1");
    private_directory(&slot);
    symlink(&slot, library.0.join("2")).unwrap();
    assert_eq!(
        open(&mut host, &home, "2")["error"]["reason"],
        "projectUnavailable"
    );

    let lock = slot.join(".project.lock");
    let database = slot.join("project.sqlite3");
    fs::write(&lock, []).unwrap();
    fs::write(&database, []).unwrap();
    fs::write(slot.join("unrelated"), b"keep this").unwrap();
    let unexpected = open(&mut host, &home, "1");
    assert_eq!(unexpected["error"]["reason"], "projectStorageFailed");
    assert!(!unexpected.to_string().contains("Its files have been kept"));
    assert_eq!(fs::read(slot.join("unrelated")).unwrap(), b"keep this");
    fs::remove_file(slot.join("unrelated")).unwrap();

    let outside = library.0.join("unrelated");
    fs::write(&outside, []).unwrap();
    fs::remove_file(&database).unwrap();
    fs::hard_link(&outside, &database).unwrap();
    let linked = open(&mut host, &home, "1");
    assert_eq!(linked["error"]["reason"], "projectStorageFailed");
    assert!(linked.to_string().contains("singly linked"));
    fs::remove_file(&database).unwrap();
    fs::write(&database, b"unrecognized database").unwrap();
    let unknown = open(&mut host, &home, "1");
    assert_eq!(unknown["error"]["reason"], "projectStorageFailed");
    assert!(!unknown.to_string().contains("Its files have been kept"));
    assert_eq!(fs::read(&database).unwrap(), b"unrecognized database");

    let recovery_slot = library.0.join("3");
    private_directory(&recovery_slot);
    drop(Writer::create(&recovery_slot, padded_guitar(0, "Work"), &[]).unwrap());
    let recovery = open(&mut host, &home, "3");
    assert_eq!(recovery["ok"]["kind"], "recovery");
    assert_eq!(recovery["ok"]["hasSaved"], false);
}

#[test]
fn an_exact_cached_save_or_edit_checks_custody_before_confirming() {
    for saving in [false, true] {
        let library = Library::new();
        let slot = library.0.join("1");
        let (mut host, page, _) = managed(&library, padded_guitar(0, "Work"));
        let request = if saving {
            project(&page, json!({"action":"save","operation":operation(100)}))
        } else {
            let at = json!({
                "staff":page["staff"],"voice":1,
                "measure":page["score"]["measures"][0]["measure"],"onset":"1"
            });
            submit(
                &page,
                100,
                edit(json!({
                    "do":"insertRest","at":at,"value":{"base":"quarter","dots":0}
                })),
            )
        };
        let accepted = ok(&mut host, request.clone());
        let attached = if saving { &page } else { &accepted["page"] };
        let confirmed = read(&mut host, attached);
        let replay = ok(&mut host, request.clone());
        if saving {
            assert_eq!(accepted, replay);
        } else {
            assert_eq!(accepted["reply"], replay["reply"]);
            assert_eq!(replay["page"], confirmed);
        }

        let moved = library.0.join("moved");
        fs::rename(&slot, &moved).unwrap();
        let reply = call(&mut host, request.clone());
        fs::rename(moved, &slot).unwrap();
        assert_eq!(
            reply["error"]["reason"], "projectUncertain",
            "saving={saving}"
        );
        assert_eq!(
            call(&mut host, request)["error"]["reason"],
            "projectUncertain"
        );
        assert_eq!(read(&mut host, &confirmed), confirmed);
        let leave = project(
            &confirmed,
            json!({"action":"leaveUncertain","operation":operation(101)}),
        );
        assert_eq!(ok(&mut host, leave)["kind"], "closed");
    }
}
