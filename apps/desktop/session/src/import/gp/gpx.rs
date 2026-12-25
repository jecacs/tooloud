//! Check the legacy GP6 sector filesystem before handing one GPIF to the reader.

use std::collections::BTreeSet;

use super::super::{Issue, xml};
use super::{Review, problem};

const SECTOR_SIZE: usize = 0x1000;
const FILE_SIZE: usize = 0x8c;
const SECTOR_LIST: usize = 0x94;
// The entire BCFS stream, including its header and all metadata sectors, must
// fit the existing Node adapter input limit.
const READER_LIMIT: usize = 16 * 1024 * 1024 + 1024;
const SCORE_NAME: &str = "score.gpif";

pub(super) fn unpack(bytes: &[u8]) -> Result<(Vec<u8>, Vec<u8>, Review), Issue> {
    let expanded;
    let fs = match bytes.get(..4) {
        Some(b"BCFS") => bytes,
        Some(b"BCFZ") => {
            expanded = decompress(bytes)?;
            &expanded
        }
        _ => return Err(invalid("Expected a BCFS or BCFZ header.")),
    };
    let (gpif, review) = extract(fs)?;
    let canonical = canonical(&gpif)?;
    Ok((gpif, canonical, review))
}

fn extract(fs: &[u8]) -> Result<(Vec<u8>, Review), Issue> {
    if fs.len() > READER_LIMIT
        || !fs.starts_with(b"BCFS")
        || fs.len() < 4 + 5 * SECTOR_SIZE
        || !(fs.len() - 4).is_multiple_of(SECTOR_SIZE)
    {
        return Err(invalid("Invalid BCFS header or sector extent."));
    }
    let sectors = &fs[4..];
    let count = sectors.len() / SECTOR_SIZE;
    if !sectors[..SECTOR_SIZE]
        .iter()
        .enumerate()
        .all(|(index, &byte)| byte == allocation_byte(index, count))
    {
        return Err(invalid(
            "The BCFS allocation bitmap disagrees with its extent.",
        ));
    }
    let mut owned = vec![false; count];
    owned[0] = true; // Allocation bitmap.
    owned[1] = true; // Root directory descriptor.
    let root = sector(sectors, 1);
    if word(root, 0) != 1 || name(root)? != "/" {
        return Err(invalid("The BCFS root directory is missing."));
    }
    let directory = extent(root, &mut owned)?;
    if directory.size == 0 || !directory.size.is_multiple_of(4) || directory.size / 4 >= count {
        return Err(invalid("The BCFS directory has an invalid entry count."));
    }
    let catalog = directory.read(sectors);
    let (entries, _) = catalog.as_chunks::<4>();
    let entries = entries
        .iter()
        .map(|&entry| u32::from_le_bytes(entry) as usize)
        .collect::<Vec<_>>();
    // Claim all descriptors before validating any payload chain. A payload
    // block can contain the same bytes as a descriptor without owning that role.
    for &entry in &entries {
        claim(&mut owned, entry)?;
    }

    let mut names = BTreeSet::new();
    let mut gpif = None;
    let mut review = Review::default();
    let mut presentation = false;
    for entry in entries {
        let descriptor = sector(sectors, entry);
        if word(descriptor, 0) != 2 {
            return Err(invalid("A BCFS directory member is not a file descriptor."));
        }
        let filename = name(descriptor)?;
        if !filename
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
            || matches!(filename, "" | "." | "..")
        {
            return Err(invalid("A BCFS directory member has an invalid file name."));
        }
        let identity = filename.to_ascii_lowercase();
        if !names.insert(identity.clone()) {
            return Err(conflicting());
        }
        let data = extent(descriptor, &mut owned)?;
        match filename {
            SCORE_NAME if data.size > 0 => gpif = Some(data.read(sectors)),
            SCORE_NAME => return Err(invalid("The BCFS score is empty.")),
            "misc.xml" => {
                if data.size > SECTOR_SIZE || !misc_is_presentation(&data.read(sectors)) {
                    return Err(conflicting());
                }
                presentation = true;
            }
            "BinaryStylesheet" | "PartConfiguration" | "LayoutConfiguration" => {
                presentation = true;
            }
            _ if identity.ends_with(".gpif")
                || matches!(
                    identity.as_str(),
                    "binarystylesheet"
                        | "partconfiguration"
                        | "layoutconfiguration"
                        | "misc.xml"
                        | "version"
                ) =>
            {
                return Err(conflicting());
            }
            _ => review.losses.push(problem(
                "gpProfile",
                "A GP6 filesystem member is outside the editable score and presentation profile.",
            )),
        }
    }
    if owned.contains(&false) {
        return Err(invalid(
            "A BCFS sector is outside the directory's ownership.",
        ));
    }
    if presentation {
        review.warnings.push(problem(
            "gpPresentation",
            "The original GP6 stylesheet, part configuration or view layout is omitted.",
        ));
    }
    let gpif = gpif.ok_or_else(|| invalid("The BCFS directory needs one score.gpif member."))?;
    Ok((gpif, review))
}

fn misc_is_presentation(bytes: &[u8]) -> bool {
    let Ok(node) = xml::read_tree(bytes) else {
        return false;
    };
    let [view] = node.children.as_slice() else {
        return false;
    };
    let [preferred] = view.children.as_slice() else {
        return false;
    };
    node.name == "MISC"
        && view.name == "TracksView"
        && preferred.name == "PreferredTrackCount"
        && node.text().is_empty()
        && view.text().is_empty()
        && [&node, view, preferred]
            .iter()
            .all(|node| !node.has_attributes())
        && preferred.children.is_empty()
        && preferred.text().parse::<u32>().is_ok()
}

struct Extent {
    size: usize,
    blocks: Vec<usize>,
}

impl Extent {
    fn read(&self, sectors: &[u8]) -> Vec<u8> {
        let mut data = Vec::with_capacity(self.size);
        let mut remaining = self.size;
        for &block in &self.blocks {
            let length = remaining.min(SECTOR_SIZE);
            data.extend_from_slice(&sector(sectors, block)[..length]);
            remaining -= length;
        }
        data
    }
}

fn extent(descriptor: &[u8], owned: &mut [bool]) -> Result<Extent, Issue> {
    let size = word(descriptor, FILE_SIZE);
    let blocks = size.div_ceil(SECTOR_SIZE);
    let list = &descriptor[SECTOR_LIST..];
    if blocks >= list.len() / 4 || blocks >= owned.len() {
        return Err(invalid(
            "A BCFS extent exceeds its sector list or container.",
        ));
    }
    let (indices, padding) = list.split_at(blocks * 4);
    if padding.iter().any(|&byte| byte != 0) {
        return Err(invalid(
            "A BCFS sector list does not match its declared size.",
        ));
    }
    let mut pointers = Vec::with_capacity(blocks);
    let (indices, _) = indices.as_chunks::<4>();
    for &index in indices {
        let block = u32::from_le_bytes(index) as usize;
        claim(owned, block)?;
        pointers.push(block);
    }
    Ok(Extent {
        size,
        blocks: pointers,
    })
}

fn claim(owned: &mut [bool], index: usize) -> Result<(), Issue> {
    let flag = owned
        .get_mut(index)
        .ok_or_else(|| invalid("A BCFS sector pointer is out of bounds."))?;
    if std::mem::replace(flag, true) {
        return Err(invalid("BCFS sectors have conflicting owners."));
    }
    Ok(())
}

fn sector(sectors: &[u8], index: usize) -> &[u8] {
    &sectors[index * SECTOR_SIZE..][..SECTOR_SIZE]
}

fn name(descriptor: &[u8]) -> Result<&str, Issue> {
    let field = &descriptor[4..0x83];
    let end = field
        .iter()
        .position(|&byte| byte == 0)
        .ok_or_else(|| invalid("A BCFS file name is not terminated."))?;
    if field[end..].iter().any(|&byte| byte != 0) {
        return Err(invalid("A BCFS file name has conflicting padding."));
    }
    std::str::from_utf8(&field[..end])
        .map_err(|_| invalid("A BCFS file name has invalid encoding."))
}

fn allocation_byte(index: usize, count: usize) -> u8 {
    // The bitmap excludes itself, with a cleared bit for each allocated sector.
    let allocated = (count - 1).saturating_sub(index * 8).min(8);
    (0xff_u16 << allocated) as u8
}

fn canonical(gpif: &[u8]) -> Result<Vec<u8>, Issue> {
    let blocks = gpif.len().div_ceil(SECTOR_SIZE);
    let count = 4 + blocks;
    let size = 4 + count * SECTOR_SIZE;
    if size > READER_LIMIT {
        return Err(invalid(
            "The canonical BCFS stream exceeds the reader limit.",
        ));
    }
    let mut bytes = vec![0; size];
    bytes[..4].copy_from_slice(b"BCFS");
    let fs = &mut bytes[4..];
    for (index, byte) in fs[..SECTOR_SIZE].iter_mut().enumerate() {
        *byte = allocation_byte(index, count);
    }
    descriptor(&mut fs[SECTOR_SIZE..][..SECTOR_SIZE], 1, "/", 4, 3..4);
    descriptor(
        &mut fs[2 * SECTOR_SIZE..][..SECTOR_SIZE],
        2,
        SCORE_NAME,
        gpif.len(),
        4..count,
    );
    put_word(fs, 3 * SECTOR_SIZE, 2);
    fs[4 * SECTOR_SIZE..][..gpif.len()].copy_from_slice(gpif);
    Ok(bytes)
}

fn descriptor(
    sector: &mut [u8],
    kind: usize,
    name: &str,
    size: usize,
    blocks: impl Iterator<Item = usize>,
) {
    put_word(sector, 0, kind);
    sector[4..][..name.len()].copy_from_slice(name.as_bytes());
    put_word(sector, 0x88, 1);
    put_word(sector, FILE_SIZE, size);
    for (index, block) in blocks.enumerate() {
        put_word(sector, SECTOR_LIST + 4 * index, block);
    }
}

fn word(bytes: &[u8], index: usize) -> usize {
    u32::from_le_bytes([
        bytes[index],
        bytes[index + 1],
        bytes[index + 2],
        bytes[index + 3],
    ]) as usize
}

fn put_word(bytes: &mut [u8], index: usize, value: usize) {
    bytes[index..][..4].copy_from_slice(&(value as u32).to_le_bytes());
}

struct Bits<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl Bits<'_> {
    fn bit(&mut self) -> Result<usize, Issue> {
        let byte = self
            .bytes
            .get(self.offset / 8)
            .ok_or_else(|| invalid("The BCFZ stream ends inside a compression token."))?;
        let bit = usize::from((byte >> (7 - self.offset % 8)) & 1);
        self.offset += 1;
        Ok(bit)
    }

    fn forward(&mut self, width: usize) -> Result<usize, Issue> {
        (0..width).try_fold(0, |value, _| Ok((value << 1) | self.bit()?))
    }

    fn reverse(&mut self, width: usize) -> Result<usize, Issue> {
        (0..width).try_fold(0, |value, shift| Ok(value | (self.bit()? << shift)))
    }
}

fn decompress(bytes: &[u8]) -> Result<Vec<u8>, Issue> {
    let mut bits = Bits {
        bytes: bytes
            .get(8..)
            .ok_or_else(|| invalid("The BCFZ size is missing."))?,
        offset: 0,
    };
    let size = word(bytes, 4);
    if !(4 + 5 * SECTOR_SIZE..=READER_LIMIT).contains(&size)
        || !(size - 4).is_multiple_of(SECTOR_SIZE)
    {
        return Err(invalid(
            "The BCFZ decoded size is outside the reader budget or sector extent.",
        ));
    }
    let mut output = Vec::with_capacity(size);
    while output.len() < size {
        let remaining = size - output.len();
        if bits.bit()? == 1 {
            let width = bits.forward(4)?;
            let distance = bits.reverse(width)?;
            let length = distance.min(bits.reverse(width)?);
            if length == 0 || distance > output.len() || length > remaining {
                return Err(invalid(
                    "An invalid BCFZ back reference crosses the decoded extent.",
                ));
            }
            let start = output.len() - distance;
            output.extend_from_within(start..start + length);
        } else {
            let length = bits.reverse(2)?;
            if length == 0 || length > remaining + 1 {
                return Err(invalid(
                    "An invalid BCFZ literal crosses the decoded extent.",
                ));
            }
            for index in 0..length {
                let byte = bits.forward(8)? as u8;
                if index < remaining {
                    output.push(byte);
                } else if byte != 0 {
                    return Err(invalid("BCFZ terminal literal padding must be zero."));
                }
            }
        }
    }
    let padding = bits.bytes.len() * 8 - bits.offset;
    if padding > 7 || bits.forward(padding)? != 0 {
        return Err(invalid("BCFZ has data after the terminal token."));
    }
    Ok(output)
}

fn invalid(message: &'static str) -> Issue {
    problem("gpxContainer", message)
}

fn conflicting() -> Issue {
    problem(
        "gpPayloadConflict",
        "The GP6 directory contains conflicting file identities or payloads.",
    )
}
