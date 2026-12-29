//! Checked local edits of the shared meter and a single staff's downbeat signs.

use std::collections::HashMap;

use librecompose_project_core::{
    Clef, Command, CommandError, InstrumentAssignment, KeySignature, LocalOffset, Measure,
    MeasureId, MeasureKind, MeasurePosition, Project, Rejection, Staff, StructureError, Timeline,
};

use crate::{
    BarInsertMeter, ClefName, Edit, MeterEdit, Refusal, measures, names::Names, page::Wish,
    refusal, refuse, scores,
};

pub(crate) fn meter_mode(timeline: &Timeline) -> MeterEdit {
    let (opening, later) = timeline
        .tempo()
        .changes()
        .split_first()
        .expect("opening tempo");
    if timeline.written_tempos().is_empty()
        && later
            .iter()
            .all(|point| point.mark().quarters_per_minute() == opening.mark().quarters_per_minute())
    {
        MeterEdit::Full
    } else {
        MeterEdit::EqualLength
    }
}

pub(crate) type MeasureOrder = HashMap<MeasureId, usize>;

pub(crate) fn measure_order(measures: &[Measure]) -> MeasureOrder {
    measures
        .iter()
        .enumerate()
        .map(|(index, bar)| (bar.id(), index))
        .collect()
}

/// The core stores both lists in written order. Use the same downbeat lookup
/// for the displayed context and the authority behind the editor's choices.
pub(crate) struct StaffContext<'a> {
    order: &'a MeasureOrder,
    staff: &'a Staff,
    default_clef: Clef,
    key_allowed: bool,
    clef_allowed: bool,
}

pub(crate) struct AtBar {
    pub(crate) key: Option<KeySignature>,
    pub(crate) clef: Clef,
    pub(crate) explicit_key: bool,
    pub(crate) explicit_clef: bool,
    pub(crate) key_edit: bool,
    pub(crate) clef_edit: bool,
    pub(crate) inherited_key: Option<i8>,
    pub(crate) inherited_clef: Option<Clef>,
}

impl<'a> StaffContext<'a> {
    pub(crate) fn new(
        order: &'a MeasureOrder,
        instrument: &InstrumentAssignment,
        staff: &'a Staff,
        eligible: bool,
    ) -> Self {
        let default_clef = match instrument {
            InstrumentAssignment::Fretted(_) if scores::is_standard_bass(instrument) => {
                Clef::BassOctaveDown
            }
            InstrumentAssignment::Fretted(_) => Clef::TrebleOctaveDown,
            InstrumentAssignment::Pitched(_) => Clef::Treble,
            InstrumentAssignment::Percussion(_) => Clef::Percussion,
        };
        let key_allowed = eligible && !default_clef.is_percussion() && !staff.voices().is_empty();
        let clef_allowed = key_allowed
            && staff
                .clefs()
                .iter()
                .all(|change| change.position().offset() == LocalOffset::ZERO);
        Self {
            order,
            staff,
            default_clef,
            key_allowed,
            clef_allowed,
        }
    }

    pub(crate) fn at(&self, measure: MeasureId, index: usize) -> AtBar {
        let keys = self.staff.key_changes();
        let clefs = self.staff.clefs();
        let keys_through = keys.partition_point(|key| self.order[&key.measure()] <= index);
        let clefs_through = clefs.partition_point(|clef| {
            let position = clef.position();
            (self.order[&position.measure()], position.offset()) <= (index, LocalOffset::ZERO)
        });
        let key = keys[..keys_through].last();
        let clef = clefs[..clefs_through].last();
        let explicit_key = key.is_some_and(|change| change.measure() == measure);
        let explicit_clef = clef.is_some_and(|change| {
            change.position() == MeasurePosition::new(measure, LocalOffset::ZERO)
        });
        AtBar {
            key: key.map(|change| change.written()),
            clef: clef.map_or(self.default_clef, |change| change.clef()),
            explicit_key,
            explicit_clef,
            key_edit: self.key_allowed && (explicit_key || keys.len() < Staff::MAX_KEY_CHANGES),
            clef_edit: self.clef_allowed && (explicit_clef || clefs.len() < Staff::MAX_CLEFS),
            inherited_key: (self.key_allowed && explicit_key && index > 0).then(|| {
                keys[..keys_through - 1]
                    .last()
                    .map_or(0, |change| change.written().fifths())
            }),
            inherited_clef: (self.clef_allowed && explicit_clef && index > 0).then(|| {
                clefs[..clefs_through - 1]
                    .last()
                    .map_or(self.default_clef, |change| change.clef())
            }),
        }
    }
}

impl From<Clef> for ClefName {
    fn from(clef: Clef) -> Self {
        match clef {
            Clef::Treble => Self::Treble,
            Clef::Bass => Self::Bass,
            Clef::Alto => Self::Alto,
            Clef::Tenor => Self::Tenor,
            Clef::TrebleOctaveDown => Self::TrebleOctaveDown,
            Clef::BassOctaveDown => Self::BassOctaveDown,
            Clef::Percussion => Self::Percussion,
        }
    }
}

impl From<ClefName> for Clef {
    fn from(clef: ClefName) -> Self {
        match clef {
            ClefName::Treble => Self::Treble,
            ClefName::Bass => Self::Bass,
            ClefName::Alto => Self::Alto,
            ClefName::Tenor => Self::Tenor,
            ClefName::TrebleOctaveDown => Self::TrebleOctaveDown,
            ClefName::BassOctaveDown => Self::BassOctaveDown,
            ClefName::Percussion => Self::Percussion,
        }
    }
}

pub(crate) fn is_request(action: &crate::Action) -> bool {
    matches!(action, crate::Action::Edit { edits } if edits.iter().any(Edit::is_bar_context))
}

pub(crate) fn command(
    project: &Project,
    names: &Names,
    wish: &Wish,
    edit: &Edit,
) -> Result<Command, Refusal> {
    let (name, at) = match edit {
        Edit::SetMeter(edit) => (&edit.staff, &edit.at),
        Edit::SetWrittenKey(edit) => (&edit.staff, &edit.at),
        Edit::SetClef(edit) => (&edit.staff, &edit.at),
        Edit::RemoveWrittenKey(edit) | Edit::RemoveClef(edit) => (&edit.staff, &edit.at),
        _ => unreachable!("checked bar context edit"),
    };
    let timeline = project.timeline();
    let grid = timeline.measures();
    let index = measures::endpoint(grid, names, at)?;
    let target = &grid[index];
    let staff = wish.staff();
    if names.staves.find(name) != Some(staff) || !wish.authors_bar(grid, index) {
        return Err(refuse(
            "invalidBarContextTarget",
            "Place the caret in the named bar and select its staff on the current page.",
        ));
    }
    let score = measures::structural_score(project)?;
    if let Edit::SetMeter(edit) = edit {
        return meter_command(timeline, target, edit.meter);
    }

    let (instrument, source) = score
        .parts()
        .iter()
        .find_map(|part| {
            part.staves()
                .iter()
                .find(|source| source.id() == staff)
                .map(|source| (part.instrument(), source))
        })
        .expect("the active voice has a staff in this score");
    let measure = target.id();
    let position = MeasurePosition::new(measure, LocalOffset::ZERO);
    let order = measure_order(grid);
    let context = StaffContext::new(&order, instrument, source, true);
    let previous = context.at(measure, index);
    match edit {
        Edit::SetWrittenKey(edit) => {
            let key = i8::try_from(edit.fifths)
                .ok()
                .and_then(|fifths| KeySignature::new(fifths).ok())
                .ok_or_else(|| {
                    refuse(
                        "invalidWrittenKey",
                        "Choose between seven flats and seven sharps.",
                    )
                })?;
            if key.fifths() == previous.key.map_or(0, KeySignature::fifths) {
                return Err(unchanged());
            }
            // Core also checks concert-key representability and the staff quota.
            Ok(Command::SetWrittenKey {
                staff,
                measure,
                key,
            })
        }
        Edit::SetClef(edit) => {
            if !context.clef_allowed {
                return Err(clef_unavailable());
            }
            let clef = Clef::from(edit.clef);
            if clef.is_percussion() {
                return Err(refuse(
                    "invalidClef",
                    "Choose one of the six pitched clefs.",
                ));
            }
            if clef == previous.clef {
                return Err(unchanged());
            }
            Ok(Command::SetClef {
                staff,
                position,
                clef,
            })
        }
        Edit::RemoveWrittenKey(_) => {
            if previous.inherited_key.is_none() {
                return Err(no_removable_mark());
            }
            Ok(Command::RemoveWrittenKey { staff, measure })
        }
        Edit::RemoveClef(_) => {
            if !context.clef_allowed {
                return Err(clef_unavailable());
            }
            if previous.inherited_clef.is_none() {
                return Err(no_removable_mark());
            }
            Ok(Command::RemoveClef { staff, position })
        }
        _ => unreachable!("checked staff context edit"),
    }
}

fn meter_command(
    timeline: &Timeline,
    target: &Measure,
    option: BarInsertMeter,
) -> Result<Command, Refusal> {
    let current = measures::complete_meter(target).ok_or_else(|| {
        refuse(
            "unsupportedBarMeter",
            "Choose a complete regular bar with a written time signature.",
        )
    })?;
    let meter = measures::supported_meter(option.beats, option.unit).ok_or_else(|| {
        refuse(
            "unsupportedBarMeter",
            "Choose a time signature of 2/4, 3/4, 4/4, 6/8, 9/8 or 12/8.",
        )
    })?;
    if meter == current {
        return Err(unchanged());
    }
    let length = meter.nominal_length();
    if length != target.actual_length() && meter_mode(timeline) == MeterEdit::EqualLength {
        return Err(refuse(
            "barTempoUnsupported",
            "Choose a time signature of the same length to preserve written or changing tempo.",
        ));
    }
    // Core verifies events and staff markings across the score and validates
    // the ties and transitions against the resulting timeline on commit.
    Ok(Command::SetMeasureLength {
        measure: target.id(),
        length,
        time_signature: Some(meter),
        kind: MeasureKind::Regular,
    })
}

pub(crate) fn core_refusal(error: &CommandError) -> Refusal {
    match error {
        CommandError::Rejected {
            reason: Rejection::MeasureOverflow { .. },
            ..
        } => refuse(
            "measureOverflow",
            "A note or rest would extend past the new end of this bar.",
        ),
        CommandError::Rejected {
            reason: Rejection::InvalidMarking(mark),
            ..
        } => match mark.as_ref() {
            StructureError::MarkingOutOfMeasure { .. } => refuse(
                "barContextMarkingOverflow",
                "A written mark would fall outside the resized bar.",
            ),
            StructureError::TooManyClefs(_) => refuse(
                "staffClefLimit",
                "This staff has reached its limit for written clefs.",
            ),
            StructureError::TooManyKeyChanges(_) => refuse(
                "staffWrittenKeyLimit",
                "This staff has reached its limit for written key changes.",
            ),
            StructureError::UnrepresentableConcertKey { .. } => refuse(
                "unrepresentableConcertKey",
                "This instrument cannot represent the concert key for that written signature.",
            ),
            _ => refusal(error),
        },
        _ => refusal(error),
    }
}

fn unchanged() -> Refusal {
    refuse("barContextUnchanged", "This bar already has that setting.")
}

fn clef_unavailable() -> Refusal {
    refuse(
        "barClefUnavailable",
        "Choose a pitched or fretted staff whose clefs all change at the start of a bar.",
    )
}

fn no_removable_mark() -> Refusal {
    refuse(
        "noRemovableBarMark",
        "Choose an explicit mark after the first bar to inherit the previous setting.",
    )
}
