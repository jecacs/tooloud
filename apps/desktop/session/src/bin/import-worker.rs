//! Disposable parse and cleanup for a single source. The guardian supervises
//! its bounded parser and adopts its children on Linux.

use std::io::{self, Read, Write};
use std::process::ExitCode;

use librecompose_desktop_session::import::{SOURCE_LIMIT, gp::parse_gp, parse_xml_or_mxl};

#[cfg(target_os = "linux")]
#[path = "import-worker/reaper.rs"]
mod reaper;

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let Some(name) = args.next() else {
        return ExitCode::from(70);
    };
    #[cfg(target_os = "linux")]
    if name == "--supervise"
        && let Some(owner) = args.next()
    {
        if let Some(owner) = owner.to_str().and_then(|owner| owner.parse().ok())
            && let Some(source) = args.next()
        {
            return ExitCode::from(reaper::run(owner, &source));
        }
        return ExitCode::from(1);
    }
    match name
        .into_string()
        .map_err(|_| ())
        .and_then(|name| parse(&name))
    {
        Ok(()) => ExitCode::SUCCESS,
        Err(()) => ExitCode::from(70),
    }
}

fn parse(name: &str) -> Result<(), ()> {
    let mut bytes = Vec::new();
    io::stdin()
        .lock()
        .take(SOURCE_LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| ())?;
    if bytes.is_empty() || bytes.len() > SOURCE_LIMIT {
        return Err(());
    }
    let extension = name.rsplit_once('.').map(|(_, extension)| extension);
    let guitar_pro = extension.is_some_and(|candidate| {
        ["gp", "gp5", "gpx", "gp7", "gp8"]
            .iter()
            .any(|extension| candidate.eq_ignore_ascii_case(extension))
    });
    let result = if guitar_pro {
        parse_gp(name, &bytes)
    } else {
        parse_xml_or_mxl(name, &bytes)
    };
    let mut output = io::BufWriter::new(io::stdout().lock());
    serde_json::to_writer(&mut output, &result).map_err(|_| ())?;
    output.flush().map_err(|_| ())
}
