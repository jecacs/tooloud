//! Save, edit, save and verify the original example from a fresh process.

#[path = "../fixtures/saved_score.rs"]
#[allow(dead_code)]
mod fixture;

use std::{path::Path, process::Command};

use librecompose_project_core::SessionId;
use librecompose_project_io::VersionId;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if let [path, before, after, session] = args.as_slice() {
        fixture::inspect_versions(
            Path::new(path),
            VersionId::from_bytes(fixture::unhex(before.to_str().unwrap()))?,
            VersionId::from_bytes(fixture::unhex(after.to_str().unwrap()))?,
            SessionId::from_bytes(fixture::unhex(session.to_str().unwrap()))?,
        );
        return Ok(());
    }
    if !args.is_empty() {
        return Err("run the example without arguments".into());
    }
    let project = fixture::TempProject::new()?;
    let (before, after, session) = fixture::create_versions(project.path());
    let status = Command::new(std::env::current_exe()?)
        .arg(project.path())
        .arg(fixture::hex(&before.to_bytes()))
        .arg(fixture::hex(&after.to_bytes()))
        .arg(fixture::hex(&session.to_bytes()))
        .status()?;
    if !status.success() {
        return Err(format!("fresh process failed: {status}").into());
    }
    Ok(())
}
