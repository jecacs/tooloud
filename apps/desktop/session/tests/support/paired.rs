//! Shared builder for original checked two-voice GP8 fixtures.

use std::io::{Cursor, Read, Write};
use zip::write::SimpleFileOptions;

pub const EXERCISE: &[u8] =
    include_bytes!("../../../../../tests/fixtures/import/paired/two-voices.gp");
/// The exercise with a written rest in place of the dotted eighth of voice 2.
pub const WITH_REST: &[u8] =
    include_bytes!("../../../../../tests/fixtures/import/paired/with-rest.gp");
const GPIF: &str = "Content/score.gpif";

pub fn source() -> String {
    gpif(EXERCISE)
}

pub fn gpif(bytes: &[u8]) -> String {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut source = String::new();
    archive
        .by_name(GPIF)
        .unwrap()
        .read_to_string(&mut source)
        .unwrap();
    source
}

pub fn archive(xml: &str) -> Vec<u8> {
    let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in [("VERSION", "7.0"), (GPIF, xml)] {
        archive
            .start_file(name, SimpleFileOptions::default())
            .unwrap();
        archive.write_all(data.as_bytes()).unwrap();
    }
    archive.finish().unwrap().into_inner()
}

/// Writes other beats into the four voices of the exercise. Beat 5 is an
/// eighth rest and beat 6 a quarter rest.
pub fn with_beats(voices: [&str; 4]) -> String {
    let mut xml = source();
    for (id, beats) in voices.iter().enumerate() {
        let original = ["0 1 0 1 0 1 0 1", "2 3 4 4 4"][id % 2];
        let voice = |beats: &str| format!("<Voice id=\"{id}\"><Beats>{beats}</Beats>");
        assert!(xml.contains(&voice(original)));
        xml = xml.replace(&voice(original), &voice(beats));
    }
    // A definition that no voice uses would refuse the whole score.
    let mut rests = String::new();
    for (beat, rhythm) in [("5", 0), ("6", 3)] {
        if voices.iter().any(|beats| beats.contains(beat)) {
            rests += &format!(
                "<Beat id=\"{beat}\"><Rhythm ref=\"{rhythm}\"/><Dynamic>MF</Dynamic></Beat>"
            );
        }
    }
    xml.replace("</Beat></Beats>", &format!("</Beat>{rests}</Beats>"))
}

pub fn regular_source(
    measures: usize,
    numerator: usize,
    denominator: usize,
    count: usize,
    value: &str,
) -> String {
    let lanes = ["0", "1"].map(|beat| vec![beat; count].join(" "));
    lanes_source(
        numerator,
        denominator,
        &vec![lanes; measures],
        "<Beat id=\"0\"><Rhythm ref=\"0\"/><Notes>0</Notes><Dynamic>MF</Dynamic></Beat>
         <Beat id=\"1\"><Rhythm ref=\"0\"/><Notes>1</Notes><Dynamic>MF</Dynamic></Beat>",
        &format!("<Rhythm id=\"0\"><NoteValue>{value}</NoteValue></Rhythm>"),
    )
}

/// Fills bars of quarter notes with the given numbers of written events in
/// voices 1 and 2. Each lane opens with one tone of a 128th. Its other events
/// are rests of a 128th, then as many rests of a 64th as the bar has room for.
pub fn resting_source(quarters: usize, bars: &[[usize; 2]]) -> String {
    let lanes = bars
        .iter()
        .map(|events| {
            [("0", events[0]), ("1", events[1])].map(|(tone, events)| {
                let long = quarters * 32 - events;
                let mut beats = vec!["2"; events - long];
                beats[0] = tone;
                beats.extend(vec!["3"; long]);
                beats.join(" ")
            })
        })
        .collect::<Vec<_>>();
    lanes_source(
        quarters,
        4,
        &lanes,
        "<Beat id=\"0\"><Rhythm ref=\"0\"/><Notes>0</Notes><Dynamic>MF</Dynamic></Beat>
         <Beat id=\"1\"><Rhythm ref=\"0\"/><Notes>1</Notes><Dynamic>MF</Dynamic></Beat>
         <Beat id=\"2\"><Rhythm ref=\"0\"/><Dynamic>MF</Dynamic></Beat>
         <Beat id=\"3\"><Rhythm ref=\"1\"/><Dynamic>MF</Dynamic></Beat>",
        "<Rhythm id=\"0\"><NoteValue>128th</NoteValue></Rhythm>
         <Rhythm id=\"1\"><NoteValue>64th</NoteValue></Rhythm>",
    )
}

fn lanes_source(
    numerator: usize,
    denominator: usize,
    lanes: &[[String; 2]],
    beats: &str,
    rhythms: &str,
) -> String {
    use std::fmt::Write as _;

    let mut masters = String::new();
    let mut bars = String::new();
    let mut voices = String::new();
    for (measure, [first, second]) in lanes.iter().enumerate() {
        let _ = write!(
            masters,
            "<MasterBar><Key><AccidentalCount>0</AccidentalCount><Mode>Major</Mode></Key><Time>{numerator}/{denominator}</Time><Bars>{measure}</Bars></MasterBar>"
        );
        let _ = write!(
            bars,
            "<Bar id=\"{measure}\"><Clef>G2</Clef><Voices>{} {} -1 -1</Voices></Bar>",
            measure * 2,
            measure * 2 + 1
        );
        let _ = write!(
            voices,
            "<Voice id=\"{}\"><Beats>{first}</Beats></Voice><Voice id=\"{}\"><Beats>{second}</Beats></Voice>",
            measure * 2,
            measure * 2 + 1
        );
    }
    let xml = source();
    let (header, _) = xml.split_once("<MasterBars>").unwrap();
    let first = xml
        .split_once("<Note id=\"0\">")
        .unwrap()
        .1
        .split_once("</Note>")
        .unwrap()
        .0;
    let second = xml
        .split_once("<Note id=\"2\">")
        .unwrap()
        .1
        .split_once("</Note>")
        .unwrap()
        .0;
    format!(
        "{header}<MasterBars>{masters}</MasterBars><Bars>{bars}</Bars><Voices>{voices}</Voices>
         <Beats>{beats}</Beats>
         <Notes><Note id=\"0\">{first}</Note><Note id=\"1\">{second}</Note></Notes>
         <Rhythms>{rhythms}</Rhythms></GPIF>"
    )
}
