//! Bounded readback of the emitted document and its part and measure order.

use quick_xml::{Reader, events::Event};

use super::super::model::Issue;
use super::{DECLARATION, invalid_xml};

pub(super) fn structure(bytes: &[u8], parts: usize, measures: usize) -> Result<(), Issue> {
    std::str::from_utf8(bytes).map_err(|_| invalid_xml())?;
    if !bytes.starts_with(DECLARATION.as_bytes()) || parts == 0 || measures == 0 {
        return Err(invalid_xml());
    }
    let mut reader = Reader::from_reader(bytes);
    reader.config_mut().trim_text(true);
    let mut reader = OutputReader(reader);
    if !matches!(reader.next()?, Event::Decl(_)) {
        return Err(invalid_xml());
    }
    reader.start("score-partwise", Some(("version", "4.0")))?;
    reader.start("part-list", None)?;
    for part in 1..=parts {
        reader.start("score-part", Some(("id", &format!("P{part}"))))?;
        reader.start("part-name", None)?;
        if !matches!(reader.next()?, Event::Text(text) if !text.is_empty()) {
            return Err(invalid_xml());
        }
        reader.end("part-name")?;
        reader.end("score-part")?;
    }
    reader.end("part-list")?;
    for part in 1..=parts {
        reader.start("part", Some(("id", &format!("P{part}"))))?;
        for measure in 1..=measures {
            reader.start("measure", Some(("number", &measure.to_string())))?;
            reader.measure()?;
        }
        reader.end("part")?;
    }
    reader.end("score-partwise")?;
    if !matches!(reader.next()?, Event::Eof) {
        return Err(invalid_xml());
    }
    Ok(())
}

struct OutputReader<'a>(Reader<&'a [u8]>);

impl<'a> OutputReader<'a> {
    fn next(&mut self) -> Result<Event<'a>, Issue> {
        self.0.read_event().map_err(|_| invalid_xml())
    }

    fn start(&mut self, name: &str, attribute: Option<(&str, &str)>) -> Result<(), Issue> {
        let Event::Start(element) = self.next()? else {
            return Err(invalid_xml());
        };
        let mut attributes = element.attributes();
        let matches = match (attribute, attributes.next()) {
            (None, None) => true,
            (Some((key, value)), Some(Ok(found))) => {
                found.key.as_ref() == key
                    && found.value.as_ref() == value
                    && attributes.next().is_none()
            }
            _ => false,
        };
        if !matches || element.name().as_ref() != name {
            return Err(invalid_xml());
        }
        Ok(())
    }

    fn end(&mut self, name: &str) -> Result<(), Issue> {
        if !matches!(self.next()?, Event::End(element) if element.name().as_ref() == name) {
            return Err(invalid_xml());
        }
        Ok(())
    }

    fn measure(&mut self) -> Result<(), Issue> {
        // The serialized vocabulary has at most four nested elements inside
        // a measure. Do not retain or deserialize the generated score tree.
        let mut depth = 0;
        loop {
            match self.next()? {
                Event::Start(element) if depth < 4 => {
                    let name = element.name();
                    if (depth == 0
                        && !matches!(
                            name.as_ref(),
                            "attributes" | "direction" | "note" | "forward" | "backup" | "barline"
                        ))
                        || !element.attributes().all(|attribute| attribute.is_ok())
                    {
                        return Err(invalid_xml());
                    }
                    depth += 1;
                }
                Event::End(element) if depth == 0 && element.name().as_ref() == "measure" => {
                    return Ok(());
                }
                Event::End(_) if depth > 0 => depth -= 1,
                Event::Empty(element)
                    if depth > 0
                        && depth < 4
                        && element.attributes().all(|attribute| attribute.is_ok()) => {}
                Event::Text(_) if depth > 0 => {}
                _ => return Err(invalid_xml()),
            }
        }
    }
}
