//! Binds passage transfers to the clipboard of this window.

use librecompose_project_core::{Project, VoiceSlot};

use crate::passage::{self, Capture, Passage, Plan};
use crate::{ClipboardStatus, ClipboardUpdate, Intent, Names, Refusal, SubmissionPlan, refuse};

#[derive(Debug)]
pub(crate) struct PassageClipboard {
    token: String,
    capture: Capture,
}

impl PassageClipboard {
    pub(crate) fn status(&self) -> ClipboardStatus {
        ClipboardStatus {
            token: self.token.clone(),
            count: self.capture.count(),
        }
    }
}

pub(super) fn plan(
    project: &Project,
    names: &Names,
    active: VoiceSlot,
    intent: &Intent,
    passage: &Passage,
    slot: Option<&PassageClipboard>,
) -> Result<SubmissionPlan, Refusal> {
    let current = slot.map(|clipboard| clipboard.token.as_str());
    if passage
        .transfer()
        .is_some_and(|previous| previous != current)
    {
        return Err(clipboard_changed());
    }
    let capture = match passage.paste_token() {
        Some(token) => Some(
            &slot
                .filter(|clipboard| clipboard.token == token)
                .ok_or_else(clipboard_changed)?
                .capture,
        ),
        None => None,
    };
    let publish = |capture| {
        ClipboardUpdate::Beats(PassageClipboard {
            token: format!("{}:{}", intent.session, intent.operation),
            capture,
        })
    };
    passage::plan(project, names, active, passage, capture).map(|plan| match plan {
        Plan::Copy(capture) => SubmissionPlan::Copy(publish(capture)),
        Plan::Change(action, capture) => SubmissionPlan::Change(action, capture.map(publish)),
    })
}

fn clipboard_changed() -> Refusal {
    refuse(
        "beatClipboardChanged",
        "The beat clipboard changed. Check the current selection and try again.",
    )
}
