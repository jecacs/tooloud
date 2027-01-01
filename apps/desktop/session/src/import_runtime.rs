//! Trusted runtime paths for the supervised import worker and GP reader.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const RUNTIME: &str = "import-runtime";
const WORKER: &str = "import-worker";
const READER: &str = "read-gp.mjs";
const CORE: &str = "alphaTab.core.mjs";

#[cfg(target_os = "linux")]
pub(crate) fn worker() -> io::Result<PathBuf> {
    let exe = std::env::current_exe()?.canonicalize()?;
    let parent = exe.parent().ok_or_else(missing)?;
    let runtime = parent.join(RUNTIME);
    match fs::symlink_metadata(&runtime) {
        Ok(metadata) if metadata.is_dir() => regular_file(runtime.join(WORKER)),
        Ok(_) => Err(missing()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let (session, profile) = development_profile(parent)?;
            regular_file(session.join("target").join(profile).join(WORKER))
        }
        Err(error) => Err(error),
    }
}

pub(crate) struct Reader {
    pub(crate) script: PathBuf,
    pub(crate) staged: bool,
}

pub(crate) fn reader() -> io::Result<Reader> {
    let exe = std::env::current_exe()?.canonicalize()?;
    let parent = exe.parent().ok_or_else(missing)?;
    if parent.file_name().is_some_and(|name| name == RUNTIME)
        && exe.file_name().is_some_and(|name| name == WORKER)
    {
        regular_file(parent.join(CORE))?;
        return Ok(Reader {
            script: regular_file(parent.join(READER))?,
            staged: true,
        });
    }

    let (session, _) = development_profile(parent)?;
    regular_file(
        session
            .join("../../../node_modules/@coderline/alphatab/dist")
            .join(CORE),
    )?;
    Ok(Reader {
        script: regular_file(session.join("../import").join(READER))?,
        staged: false,
    })
}

fn development_profile(parent: &Path) -> io::Result<(PathBuf, &'static str)> {
    // The source is needed only for a recognized Cargo development output.
    // Match exact real parents rather than searching from the working directory.
    let session = Path::new(env!("CARGO_MANIFEST_DIR")).canonicalize()?;
    let tauri = session.parent().ok_or_else(missing)?.join("src-tauri");
    for profile in ["debug", "release"] {
        let session_output = session.join("target").join(profile);
        if parent == session_output
            || parent == session_output.join("deps")
            || parent == session_output.join("examples")
            || session_test_output(parent, &session_output)
            || parent == tauri.join("target").join(profile)
        {
            return Ok((session, profile));
        }
    }
    Err(missing())
}

fn session_test_output(parent: &Path, profile: &Path) -> bool {
    // Cargo also runs harnesses from this package's hashed build output.
    let Ok(output) = parent.strip_prefix(profile.join("build").join(env!("CARGO_PKG_NAME"))) else {
        return false;
    };
    output.file_name().is_some_and(|name| name == "out")
        && output
            .parent()
            .and_then(Path::to_str)
            .is_some_and(|id| id.len() == 16 && id.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

fn regular_file(path: PathBuf) -> io::Result<PathBuf> {
    if fs::symlink_metadata(&path)?.is_file() {
        Ok(path)
    } else {
        Err(missing())
    }
}

fn missing() -> io::Error {
    io::ErrorKind::NotFound.into()
}
