//! Document identity and lifetime within one window.

use librecompose_project_core::{Project, Revision};

use crate::{
    CallError, Document, Host, OpenCall, Page, PageRequest, ReadCall, ScoreChoice, Session,
    operation, scores,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DocumentMode {
    Legacy,
    Tabs,
}

/// Keep just enough of an example open to detect conflicting retries.
#[derive(Debug)]
pub(crate) struct ExampleOpen {
    score: ScoreChoice,
    page: PageRequest,
    session: String,
}

#[derive(Debug)]
pub(crate) struct Tab {
    scratch: Option<Scratch>,
}

#[derive(Debug)]
struct Scratch {
    opening: Project,
    dirty: bool,
}

impl Tab {
    pub(crate) fn new(editor: &Document) -> Self {
        Self {
            scratch: editor.managed().is_none().then(|| Scratch {
                opening: editor.snapshot().clone(),
                dirty: false,
            }),
        }
    }

    pub(crate) fn scratch_dirty(&self) -> bool {
        self.scratch.as_ref().is_some_and(|scratch| scratch.dirty)
    }

    pub(crate) fn adopted(&mut self) {
        self.scratch = None;
    }
}

impl Session {
    pub(crate) fn update_scratch_dirty(&mut self, before: Revision) {
        if self.revision() != before
            && let Some(scratch) = self.tab.as_mut().and_then(|tab| tab.scratch.as_mut())
        {
            scratch.dirty = &scratch.opening != self.editor.snapshot();
        }
    }

    pub(crate) fn scratch_dirty(&self) -> bool {
        self.tab.as_ref().is_some_and(Tab::scratch_dirty)
    }
}

impl Host {
    /// Opens a score. The first successful open selects the lifetime contract
    /// for the window. A tabbed example open can be replayed by operation ID.
    pub fn open(&mut self, call: OpenCall) -> Result<Page, CallError> {
        let identity = call
            .document_operation
            .as_deref()
            .map(operation)
            .transpose()?;
        let mode = if identity.is_some() {
            DocumentMode::Tabs
        } else {
            DocumentMode::Legacy
        };
        if self.mode.is_some_and(|existing| existing != mode) {
            return Err(CallError::new(
                "documentMode",
                "Use the same document mode for every example in this window.",
            ));
        }
        if let Some(record) = identity.and_then(|id| self.example_opens.get(&id)) {
            if record.score != call.score || record.page != call.page {
                return Err(CallError::new(
                    "operationConflict",
                    "This open operation already belongs to a different request.",
                ));
            }
            let name = record.session.clone();
            return self.document_page(&name, &call.page);
        }

        let page = self.open_scratch(scores::project(call.score)?, &call.page, mode)?;
        self.mode = Some(mode);
        if let Some(identity) = identity {
            self.example_opens.insert(
                identity,
                ExampleOpen {
                    score: call.score,
                    page: call.page,
                    session: page.score.session.clone(),
                },
            );
        }
        Ok(page)
    }

    #[cfg(test)]
    pub(crate) fn open_project(
        &mut self,
        project: Project,
        request: &PageRequest,
    ) -> Result<Page, CallError> {
        self.open_scratch(project, request, self.document_mode())
    }

    pub(crate) fn open_scratch(
        &mut self,
        project: Project,
        request: &PageRequest,
        mode: DocumentMode,
    ) -> Result<Page, CallError> {
        self.can_replace()?;
        let (number, name) = self.next_session()?;
        let mut session = Session::open(project, number, name, mode)?;
        let wish = session.wish(request)?;
        let page = session.page(&wish);
        self.install_session(number, session);
        Ok(page)
    }

    pub(crate) fn next_session(&self) -> Result<(u64, String), CallError> {
        let number = self
            .opened
            .checked_add(1)
            .ok_or_else(|| CallError::new("badSession", "No more session identities remain."))?;
        let name = match &self.preview_namespace {
            Some(namespace) => format!("{namespace}-s{number}"),
            None => format!("s{number}"),
        };
        Ok((number, name))
    }

    pub(crate) fn install_session(&mut self, number: u64, session: Session) {
        if session.tab.is_none() {
            self.score_exports.retire_pending();
            self.sessions.clear();
            self.imports.invalidate();
            self.recovery = None;
        }
        self.opened = number;
        self.sessions.insert(session.names.session.clone(), session);
    }

    pub(crate) fn document_mode(&self) -> DocumentMode {
        self.mode.unwrap_or(DocumentMode::Legacy)
    }

    /// Whether a tabbed window has any live documents, including clean scratch.
    pub fn has_live_tabs(&self) -> bool {
        self.document_mode() == DocumentMode::Tabs && !self.sessions.is_empty()
    }

    pub(crate) fn legacy_session(&self) -> Option<&Session> {
        if self.document_mode() == DocumentMode::Legacy {
            self.sessions.values().next()
        } else {
            None
        }
    }

    pub(crate) fn retire(&mut self, name: &str) {
        self.invalidate_choices(name);
        self.sessions.remove(name);
    }

    pub(crate) fn session(&mut self, name: &str) -> Result<&mut Session, CallError> {
        self.sessions.get_mut(name).ok_or_else(closed_session)
    }

    pub(crate) fn document_page(
        &mut self,
        name: &str,
        request: &PageRequest,
    ) -> Result<Page, CallError> {
        let session = self.session(name)?;
        let wish = session.wish(request)?;
        Ok(session.page(&wish))
    }

    /// Shows the score as it is now.
    pub fn read(&mut self, call: ReadCall) -> Result<Page, CallError> {
        self.imports.expire_idle();
        self.document_page(&call.session, &call.page)
    }
}

pub(super) fn closed_session() -> CallError {
    CallError::new(
        "closedSession",
        "This score is no longer open. Open it again.",
    )
}
