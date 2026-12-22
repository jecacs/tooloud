//! A mock of the sound outside the project.
//!
//! It stands in for plugin state until real plugins can be tuned, and makes no
//! sound: a part has up to one mock device of each kind, and a device has one
//! control. What a run depends on is real, though. Every state of the sound
//! has its own identity, and a change of a control needs the change that added
//! its device.
//!
//! Nothing publishes a mock sound that a run made. The musician can hear it in
//! an audition, no more.

use std::fmt;

use librecompose_project_core::PartId;

/// Identifies one state of the mock sound.
///
/// Setting the same devices again gives a new identity, because the same
/// settings do not prove that a real plugin sounds the same.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct SoundId(usize);

/// A kind of mock device.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum MockDevice {
    /// Stands in for a guitar amplifier.
    Drive,
    /// Stands in for a compressor.
    Compressor,
    /// Stands in for a reverb.
    Reverb,
}

/// The position of a control, from 0 to 100 percent.
#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub struct Percent(u8);

impl Percent {
    /// Creates a position, or returns `None` past 100.
    pub const fn new(value: u8) -> Option<Self> {
        if value <= 100 {
            Some(Self(value))
        } else {
            None
        }
    }

    /// Returns the number.
    pub const fn get(self) -> u8 {
        self.0
    }
}

/// One step that changes a mock sound.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MockCommand {
    /// Adds a device to a part, with its control at 0.
    Add {
        /// The part.
        part: PartId,
        /// The device.
        device: MockDevice,
    },
    /// Turns the control of a device that the part has.
    Set {
        /// The part.
        part: PartId,
        /// The device.
        device: MockDevice,
        /// The new position.
        amount: Percent,
    },
}

impl MockCommand {
    /// Returns the part whose sound it changes.
    pub fn part(&self) -> PartId {
        self.unit().0
    }

    fn unit(&self) -> (PartId, MockDevice) {
        match *self {
            Self::Add { part, device } | Self::Set { part, device, .. } => (part, device),
        }
    }
}

/// One device of a part with the position of its control.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MockUnit {
    /// The part.
    pub part: PartId,
    /// The device.
    pub device: MockDevice,
    /// Where its control stands.
    pub amount: Percent,
}

/// The devices of all parts, in the order they were added. It never changes:
/// a command makes a new rack.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct MockRack(Vec<MockUnit>);

impl MockRack {
    /// Returns the devices.
    pub fn units(&self) -> &[MockUnit] {
        &self.0
    }

    /// Returns the rack that the commands lead to.
    ///
    /// # Errors
    ///
    /// Returns [`MockError::HasDevice`] or [`MockError::NoDevice`] for the
    /// first command that does not fit what the ones before it left.
    pub fn with<'a>(
        &self,
        commands: impl IntoIterator<Item = &'a MockCommand>,
    ) -> Result<Self, MockError> {
        let mut units = self.0.clone();
        for command in commands {
            let (part, device) = command.unit();
            let held = units
                .iter_mut()
                .find(|unit| (unit.part, unit.device) == (part, device));
            match (command, held) {
                (MockCommand::Add { .. }, None) => units.push(MockUnit {
                    part,
                    device,
                    amount: Percent::default(),
                }),
                (MockCommand::Set { amount, .. }, Some(unit)) => unit.amount = *amount,
                (MockCommand::Add { .. }, Some(_)) => {
                    return Err(MockError::HasDevice { part, device });
                }
                (MockCommand::Set { .. }, None) => {
                    return Err(MockError::NoDevice { part, device });
                }
            }
        }
        Ok(Self(units))
    }
}

/// Identifies one mock change of a work version.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct MockChangeId(pub(crate) u64);

/// One change of the mock sound that the musician can choose on its own.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MockChange {
    /// Its stable identity.
    pub id: MockChangeId,
    /// What it does.
    pub command: MockCommand,
    /// The change just before it on the same device, which a selection must
    /// also hold.
    pub requires: Option<MockChangeId>,
}

/// Why a mock sound cannot be made.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MockError {
    /// The part already has the device.
    HasDevice {
        /// The part.
        part: PartId,
        /// The device.
        device: MockDevice,
    },
    /// The part does not have the device.
    NoDevice {
        /// The part.
        part: PartId,
        /// The device.
        device: MockDevice,
    },
    /// The work version has no mock change with this identity.
    UnknownChange(MockChangeId),
    /// A selected change builds on one that is not selected.
    MissingPrerequisite {
        /// The first such change, in the order they were made.
        change: MockChangeId,
        /// What it needs.
        missing: MockChangeId,
    },
    /// The sound of the project changed since the run started, so the changes
    /// no longer apply to what they were made for.
    SoundChanged,
    /// The session has no such sound.
    UnknownSound(SoundId),
}

impl fmt::Display for MockError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::HasDevice { part, device } => {
                write!(formatter, "part {part:?} already has a mock {device:?}")
            }
            Self::NoDevice { part, device } => {
                write!(formatter, "part {part:?} has no mock {device:?}")
            }
            Self::UnknownChange(change) => {
                write!(formatter, "the work version has no change {change:?}")
            }
            Self::MissingPrerequisite { change, missing } => write!(
                formatter,
                "{change:?} needs {missing:?}, which is not selected"
            ),
            Self::SoundChanged => {
                formatter.write_str("the sound of the project changed since the run started")
            }
            Self::UnknownSound(sound) => write!(formatter, "the session has no {sound:?}"),
        }
    }
}

impl std::error::Error for MockError {}

/// Every state of the mock sound in a session.
#[derive(Debug)]
pub(crate) struct Sounds {
    /// An identity is the index of its rack, so it never comes back.
    racks: Vec<MockRack>,
    /// The sound of the project.
    current: SoundId,
}

impl Sounds {
    pub(crate) fn new() -> Self {
        Self {
            racks: vec![MockRack::default()],
            current: SoundId(0),
        }
    }

    pub(crate) fn current(&self) -> SoundId {
        self.current
    }

    pub(crate) fn set_current(&mut self, rack: MockRack) -> SoundId {
        self.current = self.add(rack);
        self.current
    }

    pub(crate) fn add(&mut self, rack: MockRack) -> SoundId {
        self.racks.push(rack);
        SoundId(self.racks.len() - 1)
    }

    pub(crate) fn rack(&self, sound: SoundId) -> Result<&MockRack, MockError> {
        self.racks
            .get(sound.0)
            .ok_or(MockError::UnknownSound(sound))
    }
}

/// The mock sound of one work version: changes on the sound its run started
/// with.
#[derive(Debug)]
pub(crate) struct Trial {
    pub(crate) changes: Vec<MockChange>,
    /// The sound with all of them.
    pub(crate) sound: SoundId,
}

impl Trial {
    /// Adds commands with the identities to give them. A change builds on the
    /// last one of the same device.
    pub(crate) fn accept(
        &mut self,
        commands: &[MockCommand],
        mut issue: impl FnMut() -> MockChangeId,
        sound: SoundId,
    ) {
        for &command in commands {
            let mut earlier = self.changes.iter().rev();
            let requires = earlier
                .find(|change| change.command.unit() == command.unit())
                .map(|change| change.id);
            self.changes.push(MockChange {
                id: issue(),
                command,
                requires,
            });
        }
        self.sound = sound;
    }

    /// Returns the commands of the chosen changes in the order they were made,
    /// when they bring what they build on.
    pub(crate) fn chosen(&self, chosen: &[MockChangeId]) -> Result<Vec<MockCommand>, MockError> {
        let known = |id: &MockChangeId| self.changes.iter().any(|change| change.id == *id);
        if let Some(&unknown) = chosen.iter().find(|id| !known(id)) {
            return Err(MockError::UnknownChange(unknown));
        }
        let mut commands = Vec::new();
        for change in &self.changes {
            if !chosen.contains(&change.id) {
                continue;
            }
            match change.requires {
                Some(missing) if !chosen.contains(&missing) => {
                    return Err(MockError::MissingPrerequisite {
                        change: change.id,
                        missing,
                    });
                }
                _ => commands.push(change.command),
            }
        }
        Ok(commands)
    }
}
