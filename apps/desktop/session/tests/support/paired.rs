//! Shared builder for original checked two-voice GP8 fixtures.

use std::io::{Cursor, Read, Write};
use zip::write::SimpleFileOptions;

pub const EXERCISE: &[u8] =
    include_bytes!("../../../../../tests/fixtures/import/paired/two-voices.gp");
const GPIF: &str = "Content/score.gpif";

pub fn source() -> String {
    let mut archive = zip::ZipArchive::new(Cursor::new(EXERCISE)).unwrap();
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

pub fn regular_source(
    measures: usize,
    numerator: usize,
    denominator: usize,
    count: usize,
    value: &str,
) -> String {
    use std::fmt::Write as _;

    let mut masters = String::new();
    let mut bars = String::new();
    let mut voices = String::new();
    let first = vec!["0"; count].join(" ");
    let second = vec!["1"; count].join(" ");
    for measure in 0..measures {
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
         <Beats><Beat id=\"0\"><Rhythm ref=\"0\"/><Notes>0</Notes><Dynamic>MF</Dynamic></Beat>
         <Beat id=\"1\"><Rhythm ref=\"0\"/><Notes>1</Notes><Dynamic>MF</Dynamic></Beat></Beats>
         <Notes><Note id=\"0\">{first}</Note><Note id=\"1\">{second}</Note></Notes>
         <Rhythms><Rhythm id=\"0\"><NoteValue>{value}</NoteValue></Rhythm></Rhythms></GPIF>"
    )
}
