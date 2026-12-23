//! One open score for one desktop window.
//!
//! The [`Host`] owns at most one session, and a session owns one
//! [`CommandService`] of the core. The window sends what the musician did and
//! receives names, exact times and a projection. The core decides everything
//! musical, issues every identity and keeps the one history.
//!
//! The crate knows no window system, so the same code serves the native
//! window, the browser preview and the tests.

mod names;
mod page;
mod protocol;
mod refusal;
mod scores;

use std::collections::HashMap;

use librecompose_project_core::{
    Action as CoreAction, Command, CommandError, CommandResult, CommandService, EditError, Event,
    EventId, EventRef, Fingering, Fret, KeySignature, LocalOffset, MeasureId, MeasurePosition,
    NoteInput, OperationId, Outcome, Playability, Project, Receipt, RegionSpan, Rejection, Request,
    Revision, SessionId, StaffId, StringNumber, VoiceNumber, VoiceSlot, WrittenValue,
};
use serde::{Deserialize, Serialize};

use names::Names;
use page::{Wish, unknown};
pub use protocol::*;
use refusal::{refusal, refuse, rejection};

/// Keeps the session of the window. Opening a score closes the one before.
#[derive(Debug, Default)]
pub struct Host {
    opened: u64,
    session: Option<Session>,
}

/// One call as a line of JSON.
#[derive(Debug, Deserialize)]
#[serde(tag = "call", rename_all = "camelCase")]
enum Call {
    Open(OpenCall),
    Read(ReadCall),
    Submit(SubmitCall),
    Close(CloseCall),
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
enum Answer<T> {
    Ok(T),
    Error(CallError),
}

impl Host {
    /// Opens a score in a new session.
    pub fn open(&mut self, call: OpenCall) -> Result<Page, CallError> {
        self.open_project(scores::project(call.score)?, &call.page)
    }

    fn open_project(&mut self, project: Project, page: &PageRequest) -> Result<Page, CallError> {
        let number = self.opened + 1;
        let mut session = Session::open(project, number)?;
        let wish = session.wish(page)?;
        let page = session.page(&wish);
        self.opened = number;
        self.session = Some(session);
        Ok(page)
    }

    /// Shows the score as it is now.
    pub fn read(&mut self, call: ReadCall) -> Result<Page, CallError> {
        let session = self.session(&call.session)?;
        let wish = session.wish(&call.page)?;
        Ok(session.page(&wish))
    }

    /// Hands one action to the core and shows the score as it is afterwards.
    pub fn submit(&mut self, call: SubmitCall) -> Result<Submitted, CallError> {
        let session = self.session(&call.intent.session)?;
        let mut wish = session.wish(&call.page)?;
        let (reply, restored) = session.submit(call.intent)?;
        if let Some(span) = restored {
            wish.follow(session.service.snapshot(), &span);
        }
        let page = session.page(&wish);
        Ok(Submitted { reply, page })
    }

    /// Closes the session. Its names mean nothing from now on.
    pub fn close(&mut self, call: CloseCall) -> Result<(), CallError> {
        self.session(&call.session)?;
        self.session = None;
        Ok(())
    }

    /// Serves one call as a line of JSON and returns one line of JSON.
    pub fn answer(&mut self, line: &str) -> String {
        match serde_json::from_str(line) {
            Ok(Call::Open(call)) => json(self.open(call)),
            Ok(Call::Read(call)) => json(self.read(call)),
            Ok(Call::Submit(call)) => json(self.submit(call)),
            Ok(Call::Close(call)) => json(self.close(call)),
            Err(error) => json::<()>(Err(CallError::new("badCall", error.to_string()))),
        }
    }

    fn session(&mut self, name: &str) -> Result<&mut Session, CallError> {
        self.session
            .as_mut()
            .filter(|session| session.names.session == name)
            .ok_or_else(|| {
                CallError::new("closedSession", format!("Session {name:?} is not open."))
            })
    }
}

fn json<T: Serialize>(result: Result<T, CallError>) -> String {
    let answer = match result {
        Ok(value) => Answer::Ok(value),
        Err(error) => Answer::Error(error),
    };
    serde_json::to_string(&answer).unwrap_or_else(|error| {
        format!(r#"{{"error":{{"reason":"badAnswer","message":"{error}"}}}}"#)
    })
}

#[derive(Debug)]
struct Session {
    service: CommandService,
    names: Names,
    /// Every accepted action with the request that the core compared. A retry
    /// must send the same request again, even if the music has changed since.
    accepted: HashMap<OperationId, (Intent, Request)>,
}

/// Why an action did not become a request to the core.
enum Refused {
    Call(CallError),
    Action(Refusal),
}

impl From<CallError> for Refused {
    fn from(error: CallError) -> Self {
        Self::Call(error)
    }
}

impl Session {
    fn open(project: Project, number: u64) -> Result<Self, CallError> {
        let session = SessionId::new(number.into())
            .map_err(|error| CallError::new("badSession", error.to_string()))?;
        Ok(Self {
            service: CommandService::open(project, session),
            names: Names::new(format!("s{number}")),
            accepted: HashMap::new(),
        })
    }

    fn wish(&self, request: &PageRequest) -> Result<Wish, CallError> {
        Wish::read(self.service.snapshot(), &self.names, request)
    }

    fn page(&mut self, wish: &Wish) -> Page {
        let can_undo = self.service.undo_stack().len() > 0;
        let can_redo = self.service.redo_stack().len() > 0;
        let project = self.service.snapshot();
        page::page(project, &mut self.names, wish, can_undo, can_redo)
    }

    /// Submits one action. After Undo and Redo it also returns where the music
    /// changed, because that may be far from the caret.
    fn submit(&mut self, intent: Intent) -> Result<(Reply, Option<RegionSpan>), CallError> {
        let operation = operation(&intent.operation)?;
        let expected = revision(&intent.expected)?;
        let current = self.service.revision();
        let request = match self.accepted.get(&operation) {
            Some((first, request)) if *first == intent => request.clone(),
            Some(_) => {
                let refusal = refusal(&CommandError::OperationConflict(operation));
                return Ok((Reply::Refused { refusal }, None));
            }
            // The core checks this too. It comes first here because the
            // names of an old revision may not fit the music any more.
            None if expected != current => {
                let current = current.get().to_string();
                return Ok((Reply::Stale { current }, None));
            }
            None => match self.request(&intent, operation, expected) {
                Ok(request) => request,
                Err(Refused::Call(error)) => return Err(error),
                Err(Refused::Action(refusal)) => return Ok((Reply::Refused { refusal }, None)),
            },
        };
        let mut restored = None;
        let reply = match self.service.submit(request.clone()) {
            Ok(receipt) => {
                let text = intent.operation.clone();
                self.accepted.insert(operation, (intent, request));
                if let Outcome::Undone { region, .. } | Outcome::Redone { region, .. } =
                    &receipt.outcome
                {
                    restored = region.first().copied();
                }
                Reply::Done {
                    operation: text,
                    revision: receipt.revision.get().to_string(),
                    change: self.change(&receipt),
                }
            }
            Err(CommandError::StaleRevision { current, .. }) => Reply::Stale {
                current: current.get().to_string(),
            },
            Err(error) => {
                let choices = self.free_strings(&intent.action, &error);
                Reply::Refused {
                    refusal: choices.unwrap_or_else(|| refusal(&error)),
                }
            }
        };
        Ok((reply, restored))
    }

    /// Offers the strings that can play a new note, when the action names none
    /// or one that cannot. The core offers them itself for a note that exists.
    fn free_strings(&self, action: &Action, error: &CommandError) -> Option<Refusal> {
        let CommandError::Rejected {
            command,
            reason:
                Rejection::Note(EditError::StringCannotPlay { .. } | EditError::WrongInstrumentKind),
        } = error
        else {
            return None;
        };
        let Action::Edit { edits } = action else {
            return None;
        };
        let (staff, pitch, chord) = match edits.get(*command)? {
            Edit::InsertWritten { at, pitch, .. } => {
                (self.names.staves.find(&at.staff)?, pitch, None)
            }
            Edit::AddWritten { event, pitch, .. } => {
                let (staff, event) = self.find(self.names.events.find(event)?)?;
                (staff, pitch, Some(event))
            }
            _ => return None,
        };
        let mut parts = self.service.snapshot().score()?.parts().iter();
        let part = parts.find(|part| part.staves().iter().any(|own| own.id() == staff))?;
        let instrument = part.instrument().fretted()?;
        let written = pitch.spelled()?;
        let sounding = instrument.transposition().sounding_from_written(written)?;
        let mut stops = instrument.fingerings_for(sounding.midi());
        // One string plays one note of a chord.
        for note in chord.map_or(&[][..], Event::notes) {
            stops.retain(|stop| Some(stop.string()) != note.fingering().map(Fingering::string));
        }
        Some(rejection(&if stops.is_empty() {
            Rejection::NoPlayableString
        } else {
            Rejection::ChooseString(stops)
        }))
    }

    fn request(
        &self,
        intent: &Intent,
        operation: OperationId,
        expected: Revision,
    ) -> Result<Request, Refused> {
        let action = match &intent.action {
            Action::Undo => CoreAction::Undo,
            Action::Redo => CoreAction::Redo,
            Action::Edit { edits } => CoreAction::Edit {
                commands: edits
                    .iter()
                    .map(|edit| self.command(edit))
                    .collect::<Result<_, _>>()?,
                playability: Playability::Report,
            },
        };
        Ok(Request {
            project: self.service.snapshot().id(),
            session: self.service.session(),
            expected,
            operation,
            action,
        })
    }

    fn command(&self, edit: &Edit) -> Result<Command, Refused> {
        Ok(match edit {
            Edit::InsertFret { at, value, stop } => {
                let (voice, position) = self.place(at)?;
                Command::InsertNote {
                    voice,
                    position,
                    value: written_value(*value)?,
                    input: NoteInput::Fret {
                        fingering: fingering(*stop)?,
                        key: self.key(Some((voice.staff(), position.measure()))),
                    },
                }
            }
            Edit::InsertWritten {
                at,
                value,
                pitch,
                string,
            } => {
                let (voice, position) = self.place(at)?;
                Command::InsertNote {
                    voice,
                    position,
                    value: written_value(*value)?,
                    input: written_input(*pitch, *string)?,
                }
            }
            Edit::InsertRest { at, value } => {
                let (voice, position) = self.place(at)?;
                Command::InsertRest {
                    voice,
                    position,
                    value: written_value(*value)?,
                }
            }
            Edit::AddFret { event, stop } => {
                let event = self.event(event)?;
                Command::AddChordTone {
                    event: EventRef::Existing(event),
                    input: NoteInput::Fret {
                        fingering: fingering(*stop)?,
                        key: self.key(
                            self.find(event)
                                .map(|(staff, event)| (staff, event.position().measure())),
                        ),
                    },
                }
            }
            Edit::AddWritten {
                event,
                pitch,
                string,
            } => Command::AddChordTone {
                event: EventRef::Existing(self.event(event)?),
                input: written_input(*pitch, *string)?,
            },
            Edit::ChangeFret { note, stop } => {
                let note = self.note(note)?;
                let description = self.service.snapshot().describe_note(note);
                Command::ChangeFret {
                    note,
                    fingering: fingering(*stop)?,
                    key: self
                        .key(description.map(|note| (note.voice.staff(), note.position.measure()))),
                }
            }
            Edit::ChangePitch {
                note,
                pitch,
                string,
            } => Command::ChangeWrittenPitch {
                note: self.note(note)?,
                written: spelled(*pitch)?,
                string: string.map(string_number).transpose()?,
            },
            Edit::ChangeDuration { event, value } => Command::ChangeDuration {
                event: EventRef::Existing(self.event(event)?),
                value: written_value(*value)?,
            },
            Edit::DeleteNote { note } => Command::DeleteNote {
                note: self.note(note)?,
            },
            Edit::DeleteEvent { event } => Command::DeleteEvent {
                event: EventRef::Existing(self.event(event)?),
            },
        })
    }

    fn place(&self, place: &Place) -> Result<(VoiceSlot, MeasurePosition), CallError> {
        let staff = self.names.staves.find(&place.staff);
        let staff = staff.ok_or_else(|| unknown(&place.staff))?;
        let measure = self.names.measures.find(&place.measure);
        let measure = measure.ok_or_else(|| unknown(&place.measure))?;
        let voice = VoiceNumber::new(place.voice)
            .map_err(|error| CallError::new("badVoice", error.to_string()))?;
        let onset = exact(&place.onset)
            .and_then(|onset| LocalOffset::new(onset).ok())
            .ok_or_else(|| CallError::new("badOnset", format!("{:?} is no onset.", place.onset)))?;
        Ok((
            VoiceSlot::new(staff, voice),
            MeasurePosition::new(measure, onset),
        ))
    }

    fn note(&self, name: &str) -> Result<librecompose_project_core::NoteId, CallError> {
        self.names.notes.find(name).ok_or_else(|| unknown(name))
    }

    fn event(&self, name: &str) -> Result<EventId, CallError> {
        self.names.events.find(name).ok_or_else(|| unknown(name))
    }

    /// Finds an event that is still in the score, and its staff.
    fn find(&self, event: EventId) -> Option<(StaffId, &Event)> {
        let staves = self
            .service
            .snapshot()
            .score()?
            .parts()
            .iter()
            .flat_map(|part| part.staves());
        staves
            .flat_map(|staff| staff.voices().iter().map(move |voice| (staff.id(), voice)))
            .flat_map(|(staff, voice)| voice.events().iter().map(move |event| (staff, event)))
            .find(|(_, candidate)| candidate.id() == event)
    }

    /// Returns the concert key that spells a pitch entered as a fret. Where
    /// the place is gone, the core refuses the command anyway.
    fn key(&self, place: Option<(StaffId, MeasureId)>) -> KeySignature {
        place
            .and_then(|(staff, measure)| self.service.snapshot().concert_key_at(staff, measure))
            .unwrap_or_else(scores::no_sharps_or_flats)
    }

    fn change(&mut self, receipt: &Receipt) -> Change {
        let mut notes = Vec::new();
        let mut events = Vec::new();
        if let Outcome::Edited { results, .. } = &receipt.outcome {
            for result in results {
                match result {
                    CommandResult::NoteInserted { event, note } => {
                        events.push(self.names.events.name(*event));
                        notes.push(self.names.notes.name(*note));
                    }
                    CommandResult::RestInserted { event } => {
                        events.push(self.names.events.name(*event));
                    }
                    CommandResult::ChordToneAdded { note, .. } => {
                        notes.push(self.names.notes.name(*note));
                    }
                    _ => {}
                }
            }
        }
        let Some(transaction) = receipt.transaction() else {
            return Change::Unchanged;
        };
        let transaction = self.names.transactions.name(transaction);
        match receipt.outcome {
            Outcome::Undone { .. } => Change::Undone {
                transaction,
                notes,
                events,
            },
            Outcome::Redone { .. } => Change::Redone {
                transaction,
                notes,
                events,
            },
            _ => Change::Edited {
                transaction,
                notes,
                events,
            },
        }
    }
}

/// Reads an operation number: exactly 32 lower-case hexadecimal digits.
fn operation(text: &str) -> Result<OperationId, CallError> {
    u128::from_str_radix(text, 16)
        .ok()
        .filter(|number| format!("{number:032x}") == text)
        .and_then(|number| OperationId::new(number).ok())
        .ok_or_else(|| {
            CallError::new(
                "badOperation",
                format!("{text:?} is no operation number of 32 hexadecimal digits."),
            )
        })
}

fn revision(text: &str) -> Result<Revision, CallError> {
    text.parse::<u64>()
        .ok()
        .filter(|number| number.to_string() == text)
        .map(Revision::new)
        .ok_or_else(|| CallError::new("badRevision", format!("{text:?} is no revision.")))
}

fn written_value(value: Value) -> Result<WrittenValue, Refused> {
    WrittenValue::try_from(value)
        .map_err(|_| Refused::Action(refuse("badValue", "No score can hold this note value.")))
}

fn string_number(string: u8) -> Result<StringNumber, Refused> {
    StringNumber::new(string)
        .map_err(|_| Refused::Action(refuse("stringNotOnInstrument", "Strings count from 1.")))
}

fn fingering(stop: Stop) -> Result<Fingering, Refused> {
    Ok(Fingering::new(
        string_number(stop.string)?,
        Fret::new(stop.fret),
    ))
}

fn spelled(pitch: Pitch) -> Result<librecompose_project_core::SpelledPitch, Refused> {
    pitch.spelled().ok_or_else(|| {
        Refused::Action(refuse(
            "pitchOutOfRange",
            "This pitch lies outside of what a score can hold.",
        ))
    })
}

fn written_input(pitch: Pitch, string: Option<u8>) -> Result<NoteInput, Refused> {
    let pitch = spelled(pitch)?;
    Ok(match string {
        Some(string) => NoteInput::Written {
            pitch,
            string: string_number(string)?,
        },
        None => NoteInput::Pitched { written: pitch },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two views show the note, but it sounds once. Its identities, place and
    /// length stay the same all the way.
    #[test]
    fn the_note_of_the_first_walkthrough_stays_one_attack() {
        let quarter = Value {
            base: Base::Quarter,
            dots: 0,
            tuplet: None,
        };
        let page = PageRequest {
            first: 1,
            count: 8,
            step: quarter,
            staff: None,
            voice: 1,
            caret: None,
        };
        let score = ScoreChoice::Guitar;
        let mut host = Host::default();
        let opened = host.open(OpenCall {
            score,
            page: page.clone(),
        });
        let mut shown = opened.unwrap();

        let at = Place {
            staff: shown.staff.clone(),
            voice: 1,
            measure: shown.stops[0].measure.clone(),
            onset: "0".into(),
        };
        let f_sharp = Pitch {
            step: StepName::F,
            alteration: 1,
            octave: 5,
        };
        let stop = |string, fret| Stop { string, fret };
        let note = || "s1n1".to_owned();
        let edits = [
            Edit::InsertFret {
                at,
                value: quarter,
                stop: stop(1, 0),
            },
            Edit::ChangeFret {
                note: note(),
                stop: stop(1, 2),
            },
            Edit::ChangePitch {
                note: note(),
                pitch: f_sharp,
                string: Some(2),
            },
        ];
        let edits = edits.map(|edit| Action::Edit { edits: vec![edit] });
        let actions = edits.into_iter().chain([Action::Undo, Action::Redo]);
        let mut source = None;
        for (number, (action, midi)) in (1..).zip(actions.zip([64, 66, 66, 66, 66])) {
            let intent = Intent {
                session: shown.score.session,
                expected: shown.score.revision,
                operation: format!("{number:032x}"),
                action,
            };
            let page = page.clone();
            shown = host.submit(SubmitCall { intent, page }).unwrap().page;

            assert_eq!(shown.score.revision, number.to_string());
            let project = host.session.as_ref().unwrap().service.snapshot();
            let attacks: Vec<_> = project.describe_notes().map(|note| note.attack()).collect();
            let [attack] = attacks[..] else {
                panic!("{attacks:?}");
            };
            assert_eq!(attack.midi(), Some(midi));
            assert_eq!(*source.get_or_insert(attack.source), attack.source);
        }
    }
}
