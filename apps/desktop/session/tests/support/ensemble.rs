use std::fmt::Write as _;

pub const GP8: &[u8] = include_bytes!("../../../../../tests/fixtures/import/ensemble/mixed.gp");
pub const GP7: &[u8] = include_bytes!("../../../../../tests/fixtures/import/ensemble/mixed-gp7.gp");

pub fn replace(xml: &str, old: &str, new: &str) -> String {
    assert!(xml.contains(old), "missing fixture text {old}");
    xml.replacen(old, new, 1)
}

pub fn body(xml: &str, container: &str, contents: &str) -> String {
    let open = format!("<{container}>");
    let close = format!("</{container}>");
    let start = xml.rfind(&open).unwrap() + open.len();
    let end = xml[start..].find(&close).unwrap() + start;
    format!("{}{contents}{}", &xml[..start], &xml[end..])
}

pub fn append(xml: &str, collection: &str, definition: &str) -> String {
    let end = format!("</{collection}>");
    let index = xml.rfind(&end).unwrap();
    format!("{}{definition}{}", &xml[..index], &xml[index..])
}

pub fn last_second_lane(xml: &str, beats: &str) -> String {
    replace(
        xml,
        "<Voice id=\"7\"><Beats>2 3 4 4 4</Beats>",
        &format!("<Voice id=\"7\"><Beats>{beats}</Beats>"),
    )
}

pub fn wide_source(xml: &str, shape: &[usize]) -> String {
    let xml = grid(xml, shape, 2, |part, bar, lane| {
        let first = 3 * part;
        if lane == 1 {
            return format!("{0} {0} {0} {0}", first + 2);
        }
        // Both bars have the same rhythm. Their pitch order differs.
        let second = first + 1;
        if bar == 0 {
            format!("{first} {second} {first} {second}")
        } else {
            format!("{second} {first} {first} {second}")
        }
    });
    let mut notes = String::new();
    let mut beats = String::new();
    let levels = ["PPP", "PP", "P", "MP", "MF", "F", "FF", "FFF"];
    // Chromatic positions above open high E, with explicit GP pitch spelling.
    let pitches = [
        ("E", ""),
        ("F", ""),
        ("F", "#"),
        ("G", ""),
        ("G", "#"),
        ("A", ""),
        ("A", "#"),
        ("B", ""),
        ("C", ""),
        ("C", "#"),
        ("D", ""),
        ("D", "#"),
    ];
    for (part, &lanes) in shape.iter().enumerate() {
        for slot in 0..=lanes {
            let id = 3 * part + slot;
            let (string, fret, step, accidental, octave) = if slot == 2 {
                (4, 3, "D", "", 5)
            } else {
                let fret = part + 4 * slot;
                let (step, accidental) = pitches[fret];
                (5, fret, step, accidental, 5 + usize::from(fret >= 8))
            };
            let accidental = if accidental.is_empty() {
                String::new()
            } else {
                format!("<Accidental>{accidental}</Accidental>")
            };
            let pitch = |octave| {
                format!("<Pitch><Step>{step}</Step>{accidental}<Octave>{octave}</Octave></Pitch>")
            };
            write!(
                &mut notes,
                "<Note id=\"{id}\"><Properties><Property name=\"String\"><String>{string}</String></Property><Property name=\"Fret\"><Fret>{fret}</Fret></Property><Property name=\"ConcertPitch\">{}</Property><Property name=\"TransposedPitch\">{}</Property></Properties></Note>",
                pitch(octave), pitch(octave + 1)
            ).unwrap();
            write!(&mut beats, "<Beat id=\"{id}\"><Rhythm ref=\"0\"/><Notes>{id}</Notes><Dynamic>{}</Dynamic></Beat>", levels[part]).unwrap();
        }
    }
    let xml = body(&xml, "Notes", &notes);
    let xml = body(&xml, "Beats", &beats);
    body(
        &xml,
        "Rhythms",
        "<Rhythm id=\"0\"><NoteValue>Quarter</NoteValue></Rhythm>",
    )
}

pub fn grid(
    xml: &str,
    shape: &[usize],
    measures: usize,
    mut lane: impl FnMut(usize, usize, usize) -> String,
) -> String {
    let track_ids = &["29", "3", "17", "2", "31", "5", "23", "11"][..shape.len()];
    let track = xml
        .split_once("<Track id=\"5\">")
        .unwrap()
        .1
        .split_once("</Track>")
        .unwrap()
        .0;
    let tracks: String = track_ids
        .iter()
        .rev()
        .map(|id| format!("<Track id=\"{id}\">{track}</Track>"))
        .collect();
    let mut masters = String::new();
    let mut bars = Vec::new();
    let mut voices = Vec::new();
    for measure in 0..measures {
        let mut refs = Vec::new();
        for (part, &count) in shape.iter().enumerate() {
            let bar_id = 100 + 12 * measure + part;
            refs.push(bar_id.to_string());
            let mut slots = [
                String::from("-1"),
                String::from("-1"),
                String::from("-1"),
                String::from("-1"),
            ];
            for (voice, slot) in slots.iter_mut().enumerate().take(count) {
                let id = 2 * bar_id + voice;
                *slot = id.to_string();
                let beats = lane(part, measure, voice);
                voices.push(format!("<Voice id=\"{id}\"><Beats>{beats}</Beats></Voice>"));
            }
            bars.push(format!(
                "<Bar id=\"{bar_id}\"><Clef>G2</Clef><Voices>{}</Voices></Bar>",
                slots.join(" ")
            ));
        }
        write!(&mut masters, "<MasterBar><Key><AccidentalCount>0</AccidentalCount><Mode>Major</Mode></Key><Time>4/4</Time><Bars>{}</Bars></MasterBar>", refs.join(" ")).unwrap();
    }
    bars.reverse();
    voices.reverse();
    let xml = replace(
        xml,
        "<Tracks>5 2</Tracks>",
        &format!("<Tracks>{}</Tracks>", track_ids.join(" ")),
    );
    let xml = body(&xml, "Tracks", &tracks);
    let xml = body(&xml, "MasterBars", &masters);
    let xml = body(&xml, "Bars", &bars.concat());
    body(&xml, "Voices", &voices.concat())
}

pub fn beaming(groups: [u8; 4]) -> String {
    let mut xml =
        String::from("<XProperties><XProperty id=\"1124139010\"><Int>8</Int></XProperty>");
    for (index, group) in groups.into_iter().enumerate() {
        write!(
            &mut xml,
            "<XProperty id=\"{}\"><Int>{group}</Int></XProperty>",
            1124139264 + index
        )
        .unwrap();
    }
    xml.push_str("</XProperties>");
    xml
}

pub fn with_beaming(xml: &str, rules: [&str; 2]) -> String {
    let mut xml = xml.split("</MasterBar>");
    format!(
        "{}{}</MasterBar>{}{}</MasterBar>{}",
        xml.next().unwrap(),
        rules[0],
        xml.next().unwrap(),
        rules[1],
        xml.next().unwrap()
    )
}

/// Large, highly reused written grids stay small on the wire into the worker.
pub fn dense_source(
    xml: &str,
    shape: &[usize],
    measures: usize,
    all_sound: bool,
    density: impl Fn(usize, usize, usize) -> usize,
) -> String {
    let mut beats = String::new();
    for (note, length, id) in [
        (Some(0), 0, 0),
        (Some(1), 0, 1),
        (None, 0, 2),
        (None, 1, 3),
        (Some(0), 1, 4),
        (Some(1), 1, 5),
        (Some(0), 2, 6),
        (Some(1), 2, 7),
    ] {
        let note = note.map_or(String::new(), |n| format!("<Notes>{n}</Notes>"));
        write!(
            &mut beats,
            "<Beat id=\"{id}\"><Rhythm ref=\"{length}\"/>{note}<Dynamic>MF</Dynamic></Beat>"
        )
        .unwrap();
    }
    let note_one = xml
        .split_once("<Note id=\"0\">")
        .unwrap()
        .1
        .split_once("</Note>")
        .unwrap()
        .0;
    let note_two = xml
        .split_once("<Note id=\"2\">")
        .unwrap()
        .1
        .split_once("</Note>")
        .unwrap()
        .0;
    let mut used = [false; 8];
    let xml = grid(xml, shape, measures, |part, measure, voice| {
        let events = density(part, measure, voice);
        let mut ids = if events == 1 {
            vec![6 + voice]
        } else {
            let long = 128 - events;
            let mut ids = vec![2; events - long];
            // The first event always sounds. Between 65 and 128 of these
            // values fill exactly one 4/4 bar.
            ids[0] = voice;
            ids.extend(vec![3; long]);
            ids
        };
        if all_sound {
            for id in &mut ids {
                *id = match *id {
                    2 => voice,
                    3 => 4 + voice,
                    tone => tone,
                };
            }
        }
        for &id in &ids {
            used[id] = true;
        }
        ids.iter()
            .map(usize::to_string)
            .collect::<Vec<_>>()
            .join(" ")
    });
    let used_beats: String = beats
        .split_inclusive("</Beat>")
        .zip(used)
        .filter_map(|(beat, used)| used.then_some(beat))
        .collect();
    let xml = body(&xml, "Beats", &used_beats);
    let xml = body(
        &xml,
        "Notes",
        &format!("<Note id=\"0\">{note_one}</Note><Note id=\"1\">{note_two}</Note>"),
    );
    let rhythms: String = ["128th", "64th", "Whole"]
        .into_iter()
        .enumerate()
        .filter(|(index, _)| match index {
            0 => used[..3].iter().any(|&v| v),
            1 => used[3..6].iter().any(|&v| v),
            _ => used[6..].iter().any(|&v| v),
        })
        .map(|(index, value)| {
            format!("<Rhythm id=\"{index}\"><NoteValue>{value}</NoteValue></Rhythm>")
        })
        .collect();
    body(&xml, "Rhythms", &rhythms)
}
