//! Restores one confirmed Save through the managed score's live writer.

use librecompose_project_core::{OperationId, Project};
use librecompose_project_io::{Effect, Error, Intent, Receipt, Request, VersionId};
use serde::{Deserialize, Deserializer, de::Error as _};

use super::{
    Managed, ProjectOperation, ProjectResult, conflicting_operation, history, parse_slot,
    recovery_pending, uncertain,
};
use crate::{
    CallError, Change, Host, Names, PageRequest, Reply, Session, Source, Wish, check_revision,
    documents::closed_session, import_session::import_page, operation, protocol, revision,
};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RestoreCall {
    #[serde(rename = "action", deserialize_with = "protocol::name_of")]
    _action: RestoreAction,
    session: String,
    id: String,
    revision: String,
    operation: String,
    source: String,
    head: String,
    #[serde(deserialize_with = "restore_page")]
    page: PageRequest,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
enum RestoreAction {
    RestoreVersion,
}

fn restore_page<'de, D: Deserializer<'de>>(input: D) -> Result<PageRequest, D::Error> {
    let page = protocol::submit_page(input)?;
    if !(1..=16).contains(&page.count) {
        return Err(D::Error::custom(
            "Restore page count must be between 1 and 16",
        ));
    }
    Ok(page)
}

#[derive(Debug)]
pub(crate) struct AcceptedRestore {
    request: Request,
    receipt: Receipt,
    head: VersionId,
    page: PageRequest,
    source: Source,
}

impl Host {
    pub(super) fn restore_version(
        &mut self,
        call: RestoreCall,
    ) -> Result<ProjectResult, CallError> {
        let session = self
            .sessions
            .get_mut(&call.session)
            .ok_or_else(closed_session)?;
        if parse_slot(&call.id).is_none() {
            return Err(CallError::new(
                "badProjectId",
                "Choose a project from the local library.",
            ));
        }
        let project = session
            .editor
            .managed()
            .filter(|project| project.id == call.id)
            .ok_or_else(|| {
                CallError::new(
                    "projectUnavailable",
                    "Restore requires the addressed project to be open in this document.",
                )
            })?;
        // A bare stdio host can reissue a name from a closed process.
        if self.preview_namespace.is_none() {
            return Err(CallError::new(
                "projectUnavailable",
                "Restore requires a unique host session. Open the project in the desktop app.",
            ));
        }
        if call.operation.len() != 32 {
            return Err(CallError::new(
                "badOperation",
                "Restore requires an operation number of 32 hexadecimal digits.",
            ));
        }
        let operation = operation(&call.operation)?;
        if call.revision.len() > 20 {
            return Err(history::bad_revision());
        }
        let expected = revision(&call.revision).map_err(|_| history::bad_revision())?;
        let source = history::version_id(Some(&call.source))?;
        let head = history::version_id(Some(&call.head))?;
        let mut request = project.writer.request(operation, Intent::Restore(source));
        request.expected = expected;

        if let Some(accepted) = session.project_operations.get(&operation) {
            let ProjectOperation::Restore(accepted) = accepted else {
                return Err(conflicting_operation());
            };
            if accepted.request != request || accepted.head != head || accepted.page != call.page {
                return Err(conflicting_operation());
            }
            session.editor.ensure_available()?;
            let project = session
                .editor
                .managed_mut()
                .expect("addressed managed document");
            project.confirm_restore_receipt(accepted)?;
            // An implicit request referred to this staff when accepted. Keep that
            // lane even when another staff has since moved to the first row.
            let page = PageRequest {
                staff: Some(session.names.staves.name(accepted.source.staff())),
                ..call.page.clone()
            };
            let mut wish = Wish::read_submit(
                session.snapshot(),
                &session.names,
                &page,
                Some(accepted.source),
            )?;
            wish.reclamp(session.snapshot());
            let receipt = accepted.receipt.clone();
            return Ok(call.result(session, &receipt, &wish));
        }

        if session.accepted_edit_operation(operation)
            || self.close_bindings.contains_key(&operation)
        {
            return Err(conflicting_operation());
        }
        session.editor.ensure_available()?;
        let project = session
            .editor
            .managed_mut()
            .expect("addressed managed document");
        match project.writer.lookup(&request) {
            Ok(None) => {}
            Ok(Some(_)) => return Err(conflicting_operation()),
            Err(error) => return Err(project.write_error(error)),
        }
        check_revision(expected, session.revision())?;
        if self
            .recovery
            .as_ref()
            .is_some_and(|pending| pending.session == call.session)
        {
            return Err(recovery_pending());
        }

        let media = session.snapshot().media();
        if !media.sources().is_empty() || !media.tracks().is_empty() {
            return Err(history::read_error(Error::Unsupported(
                "saved review media",
            )));
        }
        let mut wish = session.wish(&call.page)?;
        let project = session
            .editor
            .managed_mut()
            .expect("addressed managed document");
        {
            let (saved, _) = project
                .writer
                .review_pair(head, source, head, history::MAX_COMBINED_SNAPSHOT_BYTES)
                .map_err(|error| project.restore_read_error(error))?;
            prepare_restored_page(&saved.project, &call.session, &mut wish)?;
        }
        let receipt = project
            .writer
            .submit(&request)
            .map_err(|error| project.write_error(error))?;

        let advanced = receipt.revision != expected;
        if advanced {
            session.last_operation = Some(call.operation.clone());
        }
        session.project_operations.insert(
            operation,
            ProjectOperation::Restore(Box::new(AcceptedRestore {
                request,
                receipt: receipt.clone(),
                head,
                page: call.page.clone(),
                source: wish.source(),
            })),
        );
        let name = call.session.clone();
        let result = call.result(session, &receipt, &wish);
        if advanced {
            self.invalidate_choices(&name);
        }
        Ok(result)
    }
}

fn prepare_restored_page(
    project: &Project,
    session: &str,
    wish: &mut Wish,
) -> Result<(), CallError> {
    let score = project
        .score()
        .ok_or_else(|| CallError::new("noScore", "This project has no score."))?;
    if score.parts().is_empty()
        || score.parts().iter().any(|part| {
            part.staves().is_empty() || part.staves().iter().any(|staff| staff.voices().is_empty())
        })
    {
        return Err(CallError::new(
            "projectUnsupported",
            "The saved score has no editable lane for one or more parts.",
        ));
    }
    // A Restore may remove the current lane. Also make sure the saved score
    // supports the standard view when the musician reopens it after saving.
    Wish::read(project, &Names::new(session.to_owned()), &import_page())?;
    wish.reclamp(project);
    Ok(())
}

impl Managed {
    fn confirm_restore_receipt(&mut self, accepted: &AcceptedRestore) -> Result<(), CallError> {
        match self.writer.lookup(&accepted.request) {
            Ok(Some(receipt)) if receipt == accepted.receipt => Ok(()),
            _ => {
                self.uncertain = true;
                Err(uncertain())
            }
        }
    }

    fn restore_read_error(&mut self, error: Error) -> CallError {
        match error {
            Error::Drift
            | Error::Uncertain(_)
            | Error::Fenced
            | Error::Io(_)
            | Error::Invalid("project file must be a regular, singly linked, owned file") => {
                self.write_error(error)
            }
            _ => history::read_error(error),
        }
    }
}

impl Session {
    pub(super) fn has_restore_operation(&self, operation: OperationId) -> bool {
        matches!(
            self.project_operations.get(&operation),
            Some(ProjectOperation::Restore(_))
        )
    }
}

impl RestoreCall {
    fn result(self, session: &mut Session, receipt: &Receipt, wish: &Wish) -> ProjectResult {
        let change = match &receipt.effect {
            Effect::Unchanged => Change::Unchanged,
            Effect::Edited(transaction, _) => Change::Edited {
                transaction: session.names.transactions.name(transaction.id),
                notes: Vec::new(),
                events: Vec::new(),
            },
            _ => unreachable!("a Restore returns Unchanged or Edited"),
        };
        ProjectResult::Restored {
            session: self.session,
            id: self.id,
            source: self.source,
            head: self.head,
            reply: Reply::Done {
                operation: self.operation,
                revision: receipt.revision.get().to_string(),
                change,
            },
            page: Box::new(session.page(wish)),
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use serde_json::{Value as Json, json};
    use std::{fs, os::unix::fs::DirBuilderExt};

    use super::*;
    use crate::{ProjectCall, scores};

    #[test]
    fn a_missing_or_inconsistent_retained_receipt_fences_the_attached_project() {
        for missing in [true, false] {
            let path = std::env::temp_dir().join(format!(
                "tooloud-restore-receipt-{}-{missing}",
                std::process::id()
            ));
            fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
            let mut host = Host::preview("01234567-89ab-4def-8123-456789abcdef".into())
                .unwrap()
                .with_preview_library(path.clone());
            let request = import_page();
            let page = host
                .open_project(
                    scores::guitar(1, 0, false).unwrap_or_else(|_| panic!("synthetic score")),
                    &request,
                )
                .unwrap();
            let name = page.score.session;
            let make_call = |value| serde_json::from_value::<ProjectCall>(value).unwrap();
            let save = host
                .project(make_call(json!({
                    "action":"save","session":name,"revision":page.score.revision,
                    "operation":format!("{:032x}", 1)
                })))
                .unwrap();
            let ProjectResult::Saved { project, version } = save else {
                panic!("expected an explicit Save");
            };
            let original = json!({
                "action":"restoreVersion","session":name,"id":project.id,
                "revision":page.score.revision,"operation":format!("{:032x}", 2),
                "source":version,"head":version,
                "page":{"first":1,"count":16,"voice":1,"step":{"base":"quarter","dots":0}}
            });
            assert!(matches!(
                host.project(make_call(original.clone())).unwrap(),
                ProjectResult::Restored {
                    reply: Reply::Done {
                        change: Change::Unchanged,
                        ..
                    },
                    ..
                }
            ));

            // Keep the live acceptance but inject an absent or inconsistent
            // lookup result without modifying an on-disk database.
            let session = host.sessions.get_mut(&name).unwrap();
            let before = session.snapshot().clone();
            let generation = session.editor.managed().unwrap().writer.generation();
            let mut replay = original.clone();
            let original_id = OperationId::new(2).unwrap();
            let mut entry = session.project_operations.remove(&original_id).unwrap();
            let ProjectOperation::Restore(accepted) = &mut entry else {
                panic!("expected live Restore registration");
            };
            if missing {
                let absent = OperationId::new(3).unwrap();
                accepted.request.operation = absent;
                session.project_operations.insert(absent, entry);
                replay["operation"] = json!(format!("{:032x}", 3));
            } else {
                accepted.receipt.generation += 1;
                session.project_operations.insert(original_id, entry);
            }
            assert_eq!(
                host.project(make_call(replay.clone())).unwrap_err().reason,
                "projectUncertain"
            );
            let session = &host.sessions[&name];
            assert_eq!(session.snapshot(), &before);
            assert_eq!(session.editor.history(), (0, 0));
            assert_eq!(
                session.editor.managed().unwrap().writer.generation(),
                generation
            );
            assert_eq!(
                host.sessions[&name]
                    .editor
                    .ensure_available()
                    .unwrap_err()
                    .reason,
                "projectUncertain"
            );
            assert_eq!(
                host.project(make_call(replay)).unwrap_err().reason,
                "projectUncertain"
            );
            let mut new_request = original;
            new_request["operation"] = Json::String(format!("{:032x}", 4));
            assert_eq!(
                host.project(make_call(new_request)).unwrap_err().reason,
                "projectUncertain"
            );
            drop(host);
            fs::remove_dir_all(path).unwrap();
        }
    }
}
