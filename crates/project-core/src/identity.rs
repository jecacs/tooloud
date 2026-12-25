//! Typed opaque identities for project entities.
//!
//! Each kind of entity has its own identity type, so a note identity cannot be
//! passed where an event identity is expected. The value is an opaque 128-bit
//! number with no meaning beyond equality. In particular it has no order: a
//! vector index, renderer object or display order never identifies an edit
//! target. Fixtures supply deterministic values. The nil value 0 is reserved,
//! which also lets `Option<Id>` use the same 16 bytes as `Id`.
//!
//! The same opaque form identifies a command session, a requested operation
//! and an accepted transaction. Those identities name requests and changes
//! rather than musical entities.

use std::num::NonZeroU128;

use crate::ValueError;

/// Access to the value behind an identity, for this crate only.
///
/// The command service uses the value to issue fresh identities. Outside the
/// crate an identity stays opaque.
pub(crate) trait IdentityValue: Copy {
    /// Returns the 128-bit value.
    fn value(self) -> NonZeroU128;

    /// Wraps a value that the caller has checked is free for this kind.
    fn from_value(value: NonZeroU128) -> Self;
}

macro_rules! identity {
    ($(#[$attribute:meta])* $name:ident) => {
        $(#[$attribute])*
        #[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
        pub struct $name(NonZeroU128);

        impl $name {
            /// Returns opaque, fixed-width bytes in big-endian order for storage.
            pub const fn to_bytes(self) -> [u8; 16] {
                self.0.get().to_be_bytes()
            }

            /// Reads the bytes produced by [`Self::to_bytes`], rejecting zero.
            pub const fn from_bytes(bytes: [u8; 16]) -> Result<Self, ValueError> {
                Self::new(u128::from_be_bytes(bytes))
            }

            /// Creates an identity from its 128-bit value.
            ///
            /// Returns [`ValueError::NilIdentity`] for zero, which is reserved.
            pub const fn new(value: u128) -> Result<Self, ValueError> {
                match NonZeroU128::new(value) {
                    Some(value) => Ok(Self(value)),
                    None => Err(ValueError::NilIdentity),
                }
            }
        }

        impl IdentityValue for $name {
            fn value(self) -> NonZeroU128 {
                self.0
            }

            fn from_value(value: NonZeroU128) -> Self {
                Self(value)
            }
        }
    };
}

identity! {
    /// Identifies a project across all of its revisions.
    ProjectId
}

identity! {
    /// Identifies a measure of the project timeline, independently of its index
    /// in the grid. Inserting an earlier measure keeps this identity.
    MeasureId
}

identity! {
    /// Identifies a part, the music for one instrument or player.
    PartId
}

identity! {
    /// Identifies a source staff. Its notation and tablature views share it.
    StaffId
}

identity! {
    /// Identifies a rhythmic event: one onset and length in a voice. A chord
    /// keeps one event identity for all of its notes, and a rest is an event
    /// without notes.
    EventId
}

identity! {
    /// Identifies one musical note. It survives pitch and fingering edits.
    NoteId
}

identity! {
    /// Identifies one open session of a
    /// [`CommandService`](crate::CommandService): its revisions, its Undo and
    /// Redo history and its receipts.
    ///
    /// The caller chooses a value that no other session of the project has
    /// used, so a request or retry meant for an earlier session never matches
    /// this one.
    SessionId
}

identity! {
    /// Identifies one requested operation across retries.
    ///
    /// The client chooses a fresh value for each action it intends and sends
    /// the same value again when it retries after a lost reply. A transport
    /// request ID cannot stand in for it.
    OperationId
}

identity! {
    /// Identifies one accepted change: a committed edit, Undo or Redo.
    ///
    /// The command service issues it when it commits. It is unique within its
    /// session.
    TransactionId
}

identity! {
    /// Identifies a proposal: an isolated candidate that the
    /// [`CommandService`](crate::CommandService) built from a batch without
    /// publishing it.
    ///
    /// The service issues it, unique within its session. The identity alone
    /// grants nothing: only the trusted caller can approve a proposal, and
    /// only with a review of it.
    ProposalId
}

identity! {
    /// Identifies one review of a proposal, recorded by the trusted caller of
    /// a [`CommandService`](crate::CommandService) when the musician has
    /// inspected the candidate. An approval names it.
    ReviewId
}

identity! {
    /// Identifies a grant: the scope within which the trusted caller lets a
    /// [`Delegate`](crate::Delegate), such as an agent adapter, propose
    /// changes. The trusted caller can revoke it.
    ///
    /// The [`CommandService`](crate::CommandService) issues it, unique within
    /// its session. The numbers start again in every session, so a grant
    /// kept from an earlier session names another grant in a later one, or
    /// none. [`CommandService::work_delegate`](crate::CommandService::work_delegate)
    /// takes no session: a host binds the handles it gives out to the
    /// session they belong to.
    GrantId
}

identity! {
    /// Identifies a work version: an isolated alternative that grows in
    /// stages under a grant.
    ///
    /// It is unique within its session and names another version, or none,
    /// in a later one. [`CommandService::select`](crate::CommandService::select)
    /// takes no session, so a host keeps it together with the session.
    WorkVersionId
}

identity! {
    /// Identifies one change of a work version that the musician can choose
    /// on its own.
    ///
    /// The [`CommandService`](crate::CommandService) issues it when a stage is
    /// accepted. It stays the same whatever is staged or selected later in
    /// its session. Like the identity of its version, it means nothing in
    /// another session.
    ChangeId
}

identity! {
    /// Identifies an immutable media source, such as a recorded take.
    SourceId
}

identity! {
    /// Identifies an audio track, a lane of clips.
    TrackId
}

identity! {
    /// Identifies a clip: a range of one source placed on the timeline. Each
    /// piece of a split clip has its own identity.
    ClipId
}

identity! {
    /// Identifies one unpitched percussion sound (such as kick, snare or
    /// closed hi-hat) independently of its MIDI note mapping.
    PercussionSoundId
}

identity! {
    /// Identifies one grace event (acciaccatura or appoggiatura), separate
    /// from ordinary positive-duration [`EventId`]s.
    GraceEventId
}

/// The identity values a project can still give to new entities.
///
/// Every value below the next one is in use or retired, so issuing from the
/// sequence never repeats a value, not even one whose entity Undo removed.
/// One sequence serves every kind of entity, which keeps each kind unique.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct IdentitySequence {
    /// The next value to issue, or `None` once all 128-bit values are used.
    next: Option<NonZeroU128>,
}

impl IdentitySequence {
    /// Starts a sequence after the largest value in use.
    pub(crate) fn after(largest: u128) -> Self {
        Self {
            next: largest.checked_add(1).and_then(NonZeroU128::new),
        }
    }

    /// Returns the largest retired value, including the exhausted sequence.
    pub(crate) fn watermark(self) -> u128 {
        self.next.map_or(u128::MAX, |next| next.get() - 1)
    }

    /// Issues the next value. Returns `None` when no value is left.
    pub(crate) fn issue<I: IdentityValue>(&mut self) -> Option<I> {
        let issued = self.next?;
        self.next = issued.checked_add(1);
        Some(I::from_value(issued))
    }

    /// Returns the later of two sequences, so a value retired by either stays
    /// retired.
    pub(crate) fn max(self, other: Self) -> Self {
        let next = match (self.next, other.next) {
            (Some(own), Some(other)) => Some(own.max(other)),
            // An exhausted sequence has retired every value.
            _ => None,
        };
        Self { next }
    }
}
