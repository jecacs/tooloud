//! Narrow source profiles for an omitted master rule or retained beat text.

use super::{
    Beat, BeatText, Gpif, Node, bends, complete_bar, optional, paired_beaming, plain_master_fields,
    track::STANDARD_TUNING, vibrato,
};
use crate::import::build::{BAR_LIMIT, EDITABLE_EVENTS_PER_BAR, IMPORTED_GUITAR_FRET_LIMIT};

use crate::import::gp::annotations::MAX_MARKED_OCCURRENCES;

pub(super) fn read_text(beat: &Node) -> Option<BeatText> {
    let value = optional(beat, "FreeText").ok()??.verbatim_scalar()?;
    BeatText::new(value).ok()
}

pub(super) fn padded_rule(master: &Node, meter: [u8; 2]) -> Option<(u8, Vec<u8>)> {
    if !plain_master_fields(master).ok()?
        || master.has_marked_text()
        || !master
            .children
            .iter()
            .all(|field| matches!(field.name.as_str(), "Key" | "Time" | "Bars" | "XProperties"))
    {
        return None;
    }
    let rule = paired_beaming(master, true).ok()??;
    let sum: u32 = rule.groups.iter().copied().map(u32::from).sum();
    (rule.padded && sum * u32::from(meter[1]) == u32::from(meter[0]) * u32::from(rule.base))
        .then_some((rule.base, rule.groups))
}

impl Gpif {
    pub(super) fn has_padded_grid(&self) -> bool {
        let Some(rule) = self.bars.first().and_then(|bar| bar.beaming.as_ref()) else {
            return false;
        };
        self.bars
            .iter()
            .all(|bar| bar.beaming.as_ref() == Some(rule))
    }

    pub(in crate::import::gp) fn padded_beaming_eligible(&self) -> bool {
        self.text_declarations == 0
            && !self.padded_beaming_loss_indices.is_empty()
            && self.has_padded_grid()
            && self.annotation_grid(true)
    }

    pub(in crate::import::gp) fn beat_text_eligible(&self) -> bool {
        self.exact_beat_text_declarations
            && !self.beat_text_loss_indices.is_empty()
            && self.bars.iter().all(|bar| bar.beaming.is_none())
            && self.annotation_grid(false)
            && (1..=MAX_MARKED_OCCURRENCES).contains(
                &self
                    .bars
                    .iter()
                    .flat_map(|bar| &bar.beats)
                    .filter(|beat| beat.beat_text.is_some())
                    .count(),
            )
    }

    fn annotation_grid(&self, allow_blank: bool) -> bool {
        self.ordinary_program
            && matches!(self.program, 24 | 25)
            && self.pick_midi_routing.is_some()
            && self.tuning == STANDARD_TUNING
            && self.capo == 0
            && !self.checked_electric
            && !self.pickup
            && self.annotation_fields
            && !self.has_diagram_catalog
            && !self.has_competing_pick_techniques
            && (1..=BAR_LIMIT).contains(&self.bars.len())
            && matches!(self.bars[0].meter, [2 | 4, 4])
            && self.bars.iter().all(|bar| {
                bar.meter == self.bars[0].meter
                    && !bar.minor
                    && !bar.repeat_start
                    && bar.repeat_count == 0
                    && bar.second_voice.is_empty()
                    && if bar.blank {
                        allow_blank && bar.beats.is_empty()
                    } else {
                        (1..=EDITABLE_EVENTS_PER_BAR).contains(&bar.beats.len())
                            && complete_bar(&bar.beats, bar.meter, false).is_ok()
                            && bar.beats.iter().all(ordinary_beat)
                    }
            })
    }
}

fn ordinary_beat(beat: &Beat) -> bool {
    if !beat.simple_rhythm
        || beat.rhythm.dots != 0
        || !matches!(beat.rhythm.base, 1 | 2 | 4 | 8 | 16)
        || !matches!(beat.vibrato, vibrato::Declaration::Absent)
        || beat.pick_stroke.is_some()
        || beat.beat_text.is_some() && beat.notes.len() != 1
    {
        return false;
    }
    let mut strings = [false; STANDARD_TUNING.len()];
    beat.notes.iter().all(|note| {
        note.physical_string(strings.len())
            .is_some_and(|string| !std::mem::replace(&mut strings[usize::from(string - 1)], true))
            && note.fret <= IMPORTED_GUITAR_FRET_LIMIT
            && !note.tie.is_present()
            && note.mark.is_none()
            && matches!(note.vibrato, vibrato::Declaration::Absent)
            && matches!(note.bend, bends::source::Declaration::Absent)
            && note.transition.is_some_and(|roles| roles.slots() == 0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::xml::read_tree;

    #[test]
    fn text_requires_one_verbatim_leaf() {
        for (body, expected) in [
            ("grad", "grad"),
            ("<![CDATA[Café & e\u{301}]]>", "Café & e\u{301}"),
        ] {
            let xml = format!("<Beat><FreeText>{body}</FreeText></Beat>");
            let root = read_tree(xml.as_bytes()).unwrap();
            assert_eq!(
                read_text(&root).as_ref().map(BeatText::as_str),
                Some(expected)
            );
            assert!(!format!("{:?}", root.children[0]).contains(expected));
        }
        for field in [
            "<FreeText/>",
            "<FreeText> Lightly</FreeText>",
            "<FreeText><![CDATA[Lightly ]]></FreeText>",
            "<FreeText> <![CDATA[Lightly]]></FreeText>",
            "<FreeText>Light<![CDATA[ly]]></FreeText>",
            "<FreeText><![CDATA[Light]]><![CDATA[ly]]></FreeText>",
            "<FreeText>Light<!-- break -->ly</FreeText>",
            "<FreeText>&#76;ightly</FreeText>",
            "<FreeText><Span>Lightly</Span></FreeText>",
            "<FreeText>Lightly</FreeText><FreeText>Again</FreeText>",
            "<FreeText style='plain'>Lightly</FreeText>",
            "<p:FreeText xmlns:p='urn:test'>Lightly</p:FreeText>",
        ] {
            let xml = format!("<Beat>{field}</Beat>");
            assert!(
                read_text(&read_tree(xml.as_bytes()).unwrap()).is_none(),
                "{field}"
            );
        }
    }

    #[test]
    fn hidden_text_cannot_lose_its_blocker_during_pick_qualification() {
        use crate::import::{
            Source, SourceFormat,
            archive::Archive,
            gp::{Review, SCORE_PATH, pick, preflight, vibrato::Container},
        };

        let bytes =
            include_bytes!("../../../../../../../tests/fixtures/import/pick-stroke/repeated.gp");
        let archive = Archive::read_gp(bytes).unwrap();
        let xml = std::str::from_utf8(archive.get(SCORE_PATH).unwrap()).unwrap();
        let check = |xml: &str| {
            let raw = read_tree(xml.as_bytes()).unwrap();
            let mut source = Source::new(SourceFormat::Gp7, "pick.gp", bytes);
            preflight::version(&raw, &mut source).unwrap();
            let tracks = preflight::check(&raw, source.format).unwrap();
            let pick_qualifies =
                pick::qualification(Container::Zip, &source, &tracks, &Review::default()).is_some();
            (pick_qualifies, tracks)
        };
        let (qualified, original) = check(xml);
        assert!(qualified);
        let source_directions: Vec<_> = original[0].bars[0]
            .beats
            .iter()
            .map(|beat| beat.pick_stroke)
            .collect();
        assert!(source_directions.iter().any(Option::is_some));
        for text in ["Instruction", "<![CDATA[Instruction]]>"] {
            let xml = xml.replacen(
                "</GPIF>",
                &format!("<GPRevision><FreeText>{text}</FreeText></GPRevision></GPIF>"),
                1,
            );
            assert_ne!(
                xml,
                std::str::from_utf8(archive.get(SCORE_PATH).unwrap()).unwrap()
            );
            let (qualified, tracks) = check(&xml);
            assert!(!qualified);
            assert!(!tracks[0].beat_text_eligible());
            assert!(!tracks[0].review.losses.is_empty());
            assert!(
                tracks[0].bars[0]
                    .beats
                    .iter()
                    .map(|beat| beat.pick_stroke)
                    .eq(source_directions.iter().copied())
            );
        }
    }

    #[test]
    fn padded_groups_require_one_canonical_rule_with_exact_meter_coverage() {
        let property =
            |id, size: &str| format!("<XProperty id='{id}'><Int>{size}</Int></XProperty>");
        let read = |meter: [u8; 2], groups: &[&str]| {
            let properties = property(1124139010, "4")
                + &groups
                    .iter()
                    .enumerate()
                    .map(|(index, &size)| property(1124139264 + index, size))
                    .collect::<String>();
            let xml = format!(
                "<MasterBar><Key><AccidentalCount>0</AccidentalCount><Mode>Major</Mode></Key><Time>{}/{}</Time><Bars>0</Bars><XProperties>{properties}</XProperties></MasterBar>",
                meter[0], meter[1]
            );
            padded_rule(&read_tree(xml.as_bytes()).unwrap(), meter)
        };
        assert_eq!(read([2, 4], &["1", "1", "0", "0"]), Some((4, vec![1, 1])));
        assert_eq!(
            read([4, 4], &["1", "1", "1", "1", "0"]),
            Some((4, vec![1, 1, 1, 1]))
        );
        assert!(read([2, 4], &["1", "1"]).is_none());
        assert!(read([2, 4], &["1", "0", "1", "0"]).is_none());
        assert!(read([2, 4], &["0", "0"]).is_none());
        assert!(read([2, 4], &["255", "3", "0"]).is_none());
        for spelling in [
            "+0",
            "00",
            " 0",
            "&#48;",
            "<![CDATA[0]]>",
            "<!-- padding -->0",
        ] {
            assert!(read([2, 4], &["1", "1", spelling]).is_none(), "{spelling}");
        }
    }
}
