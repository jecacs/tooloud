//! Serves one session over standard input and output, one JSON call per line.
//!
//! The browser preview and the tests in JavaScript start this program to talk
//! to the same Rust session that the native window uses.

use std::io::{self, BufRead, Read, Write};

use serde::Deserialize;

const IMPORT_PREFIX: &[u8] = b"import ";
// 64 KiB of base64 plus JSON fields and the stdio prefix.
const IMPORT_LIMIT: usize = 96 * 1024;
const SESSION_LIMIT: usize = 8 * 1024 * 1024;
const BAD_FRAME: &str =
    r#"{"error":{"reason":"badCall","message":"The session request has invalid framing."}}"#;
const LARGE_FRAME: &str = r#"{"error":{"reason":"badCall","message":"The session request exceeds the transport limit."}}"#;

fn main() -> io::Result<()> {
    let mut host = librecompose_desktop_session::Host::default();
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let mut frame = Vec::new();
    while let Some(call) = read_call(&mut input, &mut frame)? {
        let answer = match call {
            Ok(line) => host.answer(line),
            Err(error) => error.to_owned(),
        };
        writeln!(output, "{answer}")?;
        output.flush()?;
    }
    Ok(())
}

#[derive(Deserialize)]
struct Route {
    call: CallName,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum CallName {
    Open,
    Read,
    Submit,
    ImportStart,
    ImportChunk,
    ImportFinish,
    ImportStatus,
    ImportCancel,
    ImportAccept,
}

impl CallName {
    fn is_import(&self) -> bool {
        !matches!(self, Self::Open | Self::Read | Self::Submit)
    }
}

fn read_call<'a>(
    input: &mut impl BufRead,
    frame: &'a mut Vec<u8>,
) -> io::Result<Option<Result<&'a str, &'static str>>> {
    frame.clear();
    if input
        .take(IMPORT_PREFIX.len() as u64)
        .read_until(b'\n', frame)?
        == 0
    {
        return Ok(None);
    }
    let import = frame.starts_with(IMPORT_PREFIX);
    let prefix = if import { IMPORT_PREFIX.len() } else { 0 };
    let limit = if import { IMPORT_LIMIT } else { SESSION_LIMIT } + prefix;
    if !frame.ends_with(b"\n") {
        input
            .take((limit + 1 - frame.len()) as u64)
            .read_until(b'\n', frame)?;
    }
    if frame.ends_with(b"\n") {
        frame.pop();
    } else if frame.len() > limit {
        input.skip_until(b'\n')?;
        return Ok(Some(Err(LARGE_FRAME)));
    }
    let line = &frame[prefix..];
    let valid_route =
        serde_json::from_slice::<Route>(line).is_ok_and(|route| route.call.is_import() == import);
    Ok(Some(match (valid_route, std::str::from_utf8(line)) {
        (true, Ok(line)) => Ok(line),
        _ => Err(BAD_FRAME),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_routes_have_separate_bounds_and_an_oversize_line_is_drained() {
        let call = r#"{"call":"importChunk","data":""}"#;
        let pad = " ".repeat(IMPORT_LIMIT - call.len());
        let input = format!(
            "import {pad}{call}\nimport {pad} {call}\n{call}\n{pad}{{\"call\":\"read\"}}\n"
        );
        let mut input = input.as_bytes();
        let mut frame = Vec::new();
        assert_eq!(
            read_call(&mut input, &mut frame)
                .unwrap()
                .unwrap()
                .unwrap()
                .trim(),
            call
        );
        assert_eq!(
            read_call(&mut input, &mut frame).unwrap(),
            Some(Err(LARGE_FRAME))
        );
        assert_eq!(
            read_call(&mut input, &mut frame).unwrap(),
            Some(Err(BAD_FRAME))
        );
        assert!(read_call(&mut input, &mut frame).unwrap().unwrap().is_ok());
        assert_eq!(read_call(&mut input, &mut frame).unwrap(), None);
    }
}
