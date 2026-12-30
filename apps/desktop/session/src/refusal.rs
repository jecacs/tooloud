//! Says in plain words why the score did not accept an action.
//!
//! The core decides. This module gives each reason a stable word, which the
//! window can test, and a sentence, which the musician can read.

use librecompose_project_core::{CommandError, EditError, Rejection, StructureError};

use crate::protocol::{Refusal, Stop};

pub(crate) fn refuse(reason: &'static str, message: impl Into<String>) -> Refusal {
    Refusal {
        reason,
        message: message.into(),
        choices: Vec::new(),
        retune_choices: Vec::new(),
    }
}

pub(crate) fn refusal(error: &CommandError) -> Refusal {
    match error {
        CommandError::NothingToUndo => refuse("nothingToUndo", "There is nothing to undo."),
        CommandError::NothingToRedo => refuse("nothingToRedo", "There is nothing to redo."),
        CommandError::OperationConflict(_) => refuse(
            "operationConflict",
            "Another action already used this operation number.",
        ),
        CommandError::Rejected { reason, .. } => rejection(reason),
        CommandError::Invalid(StructureError::VibratoOnGrace(_)) => vibrato_on_grace(),
        CommandError::Invalid(StructureError::BendOnGrace(_)) => bend_on_grace(),
        CommandError::Invalid(StructureError::InvalidBendTarget(_)) => bend_target(),
        CommandError::Invalid(StructureError::BendPitchOutOfRange(_)) => bend_pitch(),
        CommandError::Invalid(StructureError::InvalidArticulationTarget(_)) => {
            articulation_target()
        }
        CommandError::Invalid(StructureError::HarmonicPitchOutOfRange(_)) => harmonic_pitch(),
        CommandError::Invalid(StructureError::TremoloPickingTooShort(_)) => {
            tremolo_picking_length()
        }
        CommandError::Invalid(StructureError::InvalidTremoloBarVibrato(_)) => {
            tremolo_bar_vibrato_target()
        }
        CommandError::Invalid(StructureError::InvalidPickStroke(_)) => pick_stroke_target(),
        CommandError::Invalid(StructureError::InvalidBeatText(_)) => beat_text_target(),
        CommandError::Invalid(StructureError::InvalidTransition) => refuse(
            "invalidTransition",
            "This edit would invalidate a written transition. Clear the transition first.",
        ),
        CommandError::Invalid(
            error @ (StructureError::TiePitchMismatch { .. }
            | StructureError::InvalidTieAdjacency { .. }
            | StructureError::DeadTie(_)
            | StructureError::ArticulationTie(_)
            | StructureError::VibratoTie(_)
            | StructureError::BendTie(_)
            | StructureError::TremoloBarVibratoTie(_)),
        ) => invalid_tie(error),
        _ => refuse("notAccepted", "The score did not accept this change."),
    }
}

pub(crate) fn rejection(reason: &Rejection) -> Refusal {
    match reason {
        Rejection::MeasureOverflow { .. } => refuse(
            "measureOverflow",
            "This does not fit: the bar ends before the note does.",
        ),
        Rejection::Overlap { .. } => refuse(
            "overlap",
            "This would overlap the next note or rest of the same voice.",
        ),
        Rejection::RestHasNoNotes(_) => refuse(
            "restHasNoNotes",
            "A rest cannot hold a note. Delete the rest first.",
        ),
        Rejection::ChooseString(stops) => Refusal {
            choices: stops
                .iter()
                .map(|stop| Stop {
                    string: stop.string().get(),
                    fret: stop.fret().get(),
                })
                .collect(),
            ..refuse(
                "chooseString",
                "This pitch needs another string. Choose where to play it.",
            )
        },
        Rejection::NoPlayableString => refuse(
            "noPlayableString",
            "No free string of this instrument can play that pitch.",
        ),
        Rejection::LetRingOnGrace(_) => refuse(
            "letRingOnGrace",
            "Let ring can only mark a fretted note with written duration.",
        ),
        Rejection::PalmMuteOnGrace(_) => refuse(
            "palmMuteOnGrace",
            "Palm mute can only mark a fretted note with written duration.",
        ),
        Rejection::ArticulationOnGrace(_) => refuse(
            "articulationOnGrace",
            "Choose a fretted note with written duration for this articulation.",
        ),
        Rejection::VibratoOnGrace(_) => vibrato_on_grace(),
        Rejection::BendOnGrace(_) => bend_on_grace(),
        Rejection::PlacedBendTarget => bend_target(),
        Rejection::PlacedBendPitchOutOfRange => bend_pitch(),
        Rejection::PlacedBendConflictingMarks => conflicting_fretted_marks(),
        Rejection::PlacedArticulationTarget => articulation_target(),
        Rejection::PlacedHarmonicPitchOutOfRange => harmonic_pitch(),
        Rejection::PlacedTremoloPickingTooShort => tremolo_picking_length(),
        Rejection::PlacedArticulationConflictingMarks => conflicting_fretted_marks(),
        Rejection::TremoloBarVibratoTarget => tremolo_bar_vibrato_target(),
        Rejection::PickStrokeTarget => pick_stroke_target(),
        Rejection::BeatTextTarget => beat_text_target(),
        Rejection::InvalidTie(error) => invalid_tie(error),
        Rejection::TransitionTarget => crate::transitions::target(),
        Rejection::UnknownNote(_) => refuse("unknownNote", "This note is no longer in the score."),
        Rejection::UnknownEvent(_) => refuse(
            "unknownEvent",
            "This note or rest is no longer in the score.",
        ),
        Rejection::UnknownMeasure(_) => {
            refuse("unknownMeasure", "Select a bar in the current score.")
        }
        Rejection::LastMeasure(_) => refuse("lastBar", "Leave at least one bar in the score."),
        Rejection::UnknownStaff(_) => {
            refuse("unknownStaff", "Select a staff in the current score.")
        }
        Rejection::MissingMarking => refuse(
            "missingMarking",
            "There is no written mark at this position.",
        ),
        Rejection::InvalidMarking(error)
            if matches!(error.as_ref(), StructureError::TooManyDynamics(_)) =>
        {
            refuse(
                "staffDynamicLimit",
                "This staff has reached its limit for written dynamics.",
            )
        }
        Rejection::InvalidMarking(_) => refuse(
            "invalidBarContext",
            "The resulting staff markings could not be preserved. Choose a different range.",
        ),
        Rejection::IdentitiesExhausted => refuse(
            "scoreIdentityLimit",
            "This score has no identities left for new material.",
        ),
        Rejection::Note(error) => edit(error),
        _ => refuse("notAccepted", "The score did not accept this change."),
    }
}

fn vibrato_on_grace() -> Refusal {
    refuse(
        "vibratoOnGrace",
        "Choose a fretted note with written duration for vibrato.",
    )
}

fn bend_on_grace() -> Refusal {
    refuse(
        "bendOnGrace",
        "Choose a fretted note with written duration for a bend.",
    )
}

fn bend_target() -> Refusal {
    refuse(
        "bendTarget",
        "A bend needs a playable fretted note on a stopped string.",
    )
}

fn bend_pitch() -> Refusal {
    refuse(
        "bendPitchOutOfRange",
        "The bent pitch exceeds MIDI 127. Lower the bend or the written pitch.",
    )
}

fn articulation_target() -> Refusal {
    refuse(
        "invalidArticulationTarget",
        "This technique needs a playable fretted note and, for a harmonic, a valid touch within the fretboard. Clear the mark before moving it to an unsupported stop.",
    )
}

fn harmonic_pitch() -> Refusal {
    refuse(
        "harmonicPitchOutOfRange",
        "The harmonic pitch exceeds MIDI 127. Use a lower pitch or clear the mark.",
    )
}

pub(crate) fn harmonic_key_changed() -> Refusal {
    refuse(
        "harmonicKeyChanged",
        "No compatible stop keeps both pitches for this choice. Clear the harmonic before changing its sounding pitch.",
    )
}

fn tremolo_picking_length() -> Refusal {
    refuse(
        "tremoloPickingTooShort",
        "Tremolo picking needs room for at least two attacks. Use a longer note or clear the mark.",
    )
}

fn conflicting_fretted_marks() -> Refusal {
    refuse(
        "conflictingFrettedMarks",
        "Clear the existing mark from this note before applying another.",
    )
}

fn tremolo_bar_vibrato_target() -> Refusal {
    refuse(
        "tremoloBarVibratoTarget",
        "Tremolo-bar vibrato needs a sounding fretted attack without bends. Clear the mark before bending a note, deleting the last sounding note, or making it Dead.",
    )
}

fn pick_stroke_target() -> Refusal {
    refuse(
        "pickStrokeTarget",
        "A pick stroke needs a written fretted note or chord.",
    )
}

fn beat_text_target() -> Refusal {
    refuse(
        "beatTextTarget",
        "Beat text needs a written fretted note or chord.",
    )
}

fn invalid_tie(error: &StructureError) -> Refusal {
    match error {
        StructureError::DeadTie(_) => refuse(
            "deadTie",
            "A Dead note cannot be tied. Remove the tie before applying Dead.",
        ),
        StructureError::ArticulationTie(_) => refuse(
            "techniqueTieEndpoint",
            "Clear the technique before tying this note. Remove the tie before applying the technique.",
        ),
        StructureError::VibratoTie(_) => refuse(
            "vibratoTie",
            "Clear vibrato before tying this note. Remove the tie before applying vibrato.",
        ),
        StructureError::BendTie(_) => refuse(
            "bendTie",
            "Clear the bend before tying this note. Remove the tie before applying a bend.",
        ),
        StructureError::TremoloBarVibratoTie(_) => refuse(
            "tremoloBarVibratoTie",
            "Clear tremolo-bar vibrato before tying a note in this attack. Remove its ties before applying tremolo-bar vibrato.",
        ),
        StructureError::TiePitchMismatch { .. } => refuse(
            "tiePitchMismatch",
            "A tie needs the same sounding pitch at both ends. Remove the tie before changing this pitch.",
        ),
        StructureError::InvalidTieAdjacency { .. } => refuse(
            "invalidTieAdjacency",
            "Tied notes must meet without a gap. Remove the tie before changing their timing.",
        ),
        _ => refuse("invalidTie", "The resulting tie is invalid in this score."),
    }
}

fn edit(error: &EditError) -> Refusal {
    match error {
        EditError::FretOutOfRange {
            fingering,
            capo,
            highest_fret,
        } => {
            let fret = fingering.fret().get();
            let highest = highest_fret.get();
            refuse(
                "fretOutOfRange",
                match capo.fret() {
                    0 => format!("There is no fret {fret}. The highest fret is {highest}."),
                    capo => format!(
                        "There is no fret {fret} above the capo at fret {capo}. The highest fret is {highest}."
                    ),
                },
            )
        }
        EditError::StringNotOnInstrument {
            string,
            string_count,
        } => refuse(
            "stringNotOnInstrument",
            format!(
                "There is no string {}. This instrument has {string_count}.",
                string.get()
            ),
        ),
        EditError::StringCannotPlay { string } => refuse(
            "stringCannotPlay",
            format!("String {} cannot play this pitch.", string.get()),
        ),
        EditError::WrongInstrumentKind => refuse(
            "wrongInstrument",
            "This instrument has no strings and frets, or no pitches.",
        ),
        EditError::ConflictingFrettedMarks(_) => conflicting_fretted_marks(),
        EditError::InvalidBendTarget(_) => bend_target(),
        EditError::BendPitchOutOfRange(_) => bend_pitch(),
        EditError::InvalidArticulationTarget(_) => articulation_target(),
        EditError::HarmonicPitchOutOfRange(_) => harmonic_pitch(),
        EditError::HarmonicKeyChanged(_) => harmonic_key_changed(),
        EditError::TremoloPickingTooShort(_) => tremolo_picking_length(),
        EditError::UnrepresentableSoundingPitch | EditError::UnrepresentableWrittenPitch => refuse(
            "pitchOutOfRange",
            "This pitch lies outside of what a score can hold.",
        ),
        EditError::UnknownNote(_) => refuse("unknownNote", "This note is no longer in the score."),
        _ => refuse("notAccepted", "The score did not accept this change."),
    }
}

#[cfg(test)]
mod tests {
    use librecompose_project_core::NoteId;

    use super::*;

    #[test]
    fn articulation_refusals_describe_an_ineligible_grace_or_tie() {
        let note = NoteId::new(1).unwrap();
        let grace = rejection(&Rejection::ArticulationOnGrace(note));
        assert_eq!(grace.reason, "articulationOnGrace");
        assert!(grace.message.contains("written duration"));

        let tied = rejection(&Rejection::InvalidTie(Box::new(StructureError::DeadTie(
            note,
        ))));
        assert_eq!(tied.reason, "deadTie");
        assert!(tied.message.contains("Remove the tie"));
    }

    #[test]
    fn vibrato_refusals_describe_the_note_and_tie_requirements() {
        let note = NoteId::new(1).unwrap();
        let grace = rejection(&Rejection::VibratoOnGrace(note));
        assert_eq!(grace.reason, "vibratoOnGrace");
        assert!(grace.message.contains("written duration"));

        let tied = refusal(&CommandError::Invalid(StructureError::VibratoTie(note)));
        assert_eq!(tied.reason, "vibratoTie");
        assert!(tied.message.contains("Clear vibrato"));
        assert!(tied.message.contains("Remove the tie"));
    }

    #[test]
    fn unnamed_placed_bend_failures_have_the_same_refusals_as_named_note_edits() {
        let note = NoteId::new(1).unwrap();
        for (placed, named, reason) in [
            (
                Rejection::PlacedBendTarget,
                EditError::InvalidBendTarget(note),
                "bendTarget",
            ),
            (
                Rejection::PlacedBendPitchOutOfRange,
                EditError::BendPitchOutOfRange(note),
                "bendPitchOutOfRange",
            ),
            (
                Rejection::PlacedBendConflictingMarks,
                EditError::ConflictingFrettedMarks(note),
                "conflictingFrettedMarks",
            ),
        ] {
            let refusal = rejection(&placed);
            assert_eq!(refusal.reason, reason);
            assert_eq!(refusal, rejection(&Rejection::Note(named)));
            assert!(refusal.choices.is_empty());
        }
    }
}
