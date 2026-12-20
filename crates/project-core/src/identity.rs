//! Typed opaque identities for project entities.
//!
//! Each kind of entity has its own identity type, so a note identity cannot be
//! passed where an event identity is expected. The value is an opaque 128-bit
//! number with no meaning beyond equality. In particular it has no order: a
//! vector index, renderer object or display order never identifies an edit
//! target. Fixtures supply deterministic values. The nil value 0 is reserved,
//! which also lets `Option<Id>` use the same 16 bytes as `Id`.

use std::num::NonZeroU128;

use crate::ValueError;

macro_rules! identity {
    ($(#[$attribute:meta])* $name:ident) => {
        $(#[$attribute])*
        #[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
        pub struct $name(NonZeroU128);

        impl $name {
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
    /// will keep one event identity for all of its notes.
    EventId
}

identity! {
    /// Identifies one musical note. It survives pitch and fingering edits.
    NoteId
}
