//! Names that stand for identities of the core while one session is open.
//!
//! The core keeps its 128-bit identities opaque: they can be compared and
//! nothing else. So the session hands out a short name for each identity that
//! it shows and keeps the pair until it closes. Every name begins with the
//! name of its session. A name that a closed session left behind therefore
//! never finds an entity of the next one.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;

use librecompose_project_core::{EventId, MeasureId, NoteId, PartId, StaffId, TransactionId};

use crate::protocol::Name;

/// The names of one kind of identity, such as notes.
#[derive(Debug)]
pub(crate) struct Table<I> {
    prefix: String,
    known: Vec<I>,
    places: HashMap<I, usize>,
}

impl<I: Copy + Eq + Hash> Table<I> {
    fn new(session: &str, kind: &str) -> Self {
        Self {
            prefix: format!("{session}{kind}"),
            known: Vec::new(),
            places: HashMap::new(),
        }
    }

    /// Returns the name of an identity and issues it at the first request.
    pub(crate) fn name(&mut self, identity: I) -> Name {
        let place = *self.places.entry(identity).or_insert_with(|| {
            self.known.push(identity);
            self.known.len()
        });
        format!("{}{place}", self.prefix)
    }

    /// Returns the identity behind a name that this table issued.
    pub(crate) fn find(&self, name: &str) -> Option<I> {
        let digits = name.strip_prefix(&self.prefix)?;
        let place: usize = digits.parse().ok()?;
        // Another spelling of the same number, such as `01`, is not the name.
        if place.to_string() != digits {
            return None;
        }
        self.known.get(place.checked_sub(1)?).copied()
    }
}

#[derive(Debug)]
pub(crate) struct NoteNames {
    table: Table<NoteId>,
    reference_only: HashSet<NoteId>,
}

pub(crate) struct TransitionDestination {
    pub(crate) note: NoteId,
    pub(crate) reference_only: bool,
}

impl NoteNames {
    fn new(session: &str) -> Self {
        Self {
            table: Table::new(session, "n"),
            reference_only: HashSet::new(),
        }
    }

    pub(crate) fn name(&mut self, note: NoteId) -> Name {
        self.reference_only.remove(&note);
        self.table.name(note)
    }

    /// Name a transition partner without issuing a new editable note name.
    /// The note keeps this name when a page or receipt names it directly.
    pub(crate) fn transition_reference(&mut self, note: NoteId) -> Name {
        if !self.table.places.contains_key(&note) {
            self.reference_only.insert(note);
        }
        self.table.name(note)
    }

    pub(crate) fn find(&self, name: &str) -> Option<NoteId> {
        self.table
            .find(name)
            .filter(|note| !self.reference_only.contains(note))
    }

    pub(crate) fn transition_destination(&self, name: &str) -> Option<TransitionDestination> {
        let note = self.table.find(name)?;
        Some(TransitionDestination {
            note,
            reference_only: self.reference_only.contains(&note),
        })
    }
}

/// Every name that one session issued.
#[derive(Debug)]
pub(crate) struct Names {
    pub(crate) session: Name,
    pub(crate) measures: Table<MeasureId>,
    /// Last projected written positions for caret repair after a bar disappears.
    pub(crate) measure_positions: HashMap<MeasureId, usize>,
    pub(crate) parts: Table<PartId>,
    pub(crate) staves: Table<StaffId>,
    pub(crate) events: Table<EventId>,
    pub(crate) notes: NoteNames,
    pub(crate) transactions: Table<TransactionId>,
}

impl Names {
    pub(crate) fn new(session: Name) -> Self {
        Self {
            measures: Table::new(&session, "m"),
            measure_positions: HashMap::new(),
            parts: Table::new(&session, "p"),
            staves: Table::new(&session, "f"),
            events: Table::new(&session, "e"),
            notes: NoteNames::new(&session),
            transactions: Table::new(&session, "t"),
            session,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neighbours_above_two_to_the_53_keep_their_own_names() {
        let mut names = Names::new("s1".into());
        let low = NoteId::new((1 << 53) + 1).unwrap();
        let high = NoteId::new((1 << 53) + 2).unwrap();
        let last = NoteId::new(u128::MAX).unwrap();
        let issued = [low, high, last].map(|id| names.notes.name(id));
        assert_eq!(issued, ["s1n1", "s1n2", "s1n3"]);
        assert_eq!(names.notes.name(high), "s1n2");
        assert_eq!(names.notes.find("s1n1"), Some(low));
        assert_eq!(names.notes.find("s1n2"), Some(high));
        assert_eq!(names.notes.find("s1n3"), Some(last));
    }

    #[test]
    fn a_name_finds_nothing_in_another_session_or_as_another_kind() {
        let mut first = Names::new("s1".into());
        let mut second = Names::new("s11".into());
        let note = NoteId::new(7).unwrap();
        assert_eq!(first.notes.name(note), "s1n1");
        assert_eq!(second.notes.name(note), "s11n1");
        assert_eq!(second.notes.find("s1n1"), None);
        assert_eq!(first.notes.find("s11n1"), None);
        assert_eq!(first.events.find("s1n1"), None);
        for wrong in ["", "s1n", "s1n0", "s1n2", "s1n01", "s1n+1", "S1N1"] {
            assert_eq!(first.notes.find(wrong), None, "{wrong:?}");
        }
    }
}
