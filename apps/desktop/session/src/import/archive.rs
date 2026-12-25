//! Bounded, read-only ZIP profile shared by MXL and compressed Guitar Pro.

use std::collections::BTreeMap;
use std::io::Cursor;
use std::ops::Range;

use flate2::{Decompress, FlushDecompress, Status};
use zip::read::{ArchiveOffset, Config, ZipFile};
use zip::{CompressionMethod, ZipArchive};

use super::{EXPANSION_LIMIT, Issue, SOURCE_LIMIT, xml::read_tree};

const ENTRY_LIMIT: usize = 256;
const END_SIZE: usize = 22;
const DIRECTORY_HEADER_SIZE: usize = 46;
const LOCAL_HEADER_SIZE: usize = 30;
const MXL_TYPE: &str = "application/vnd.recordare.musicxml";
const SCORE_TYPE: &str = "application/vnd.recordare.musicxml+xml";

#[derive(Debug)]
pub struct Archive {
    files: BTreeMap<String, Vec<u8>>,
}

impl Archive {
    pub fn read(bytes: &[u8]) -> Result<Self, Issue> {
        Self::read_profile(bytes, false)
    }

    /// GP-family ZIP writers can swap the two descriptor sizes. Every other
    /// directory, extent, decompression and checksum check still applies.
    pub(super) fn read_gp(bytes: &[u8]) -> Result<Self, Issue> {
        Self::read_profile(bytes, true)
    }

    fn read_profile(bytes: &[u8], gp: bool) -> Result<Self, Issue> {
        if bytes.len() > SOURCE_LIMIT {
            return Err(Issue::new(
                "sourceLimit",
                "Score files may contain at most 4 MiB.",
            ));
        }
        let envelope = directory_envelope(bytes)?;
        let mut zip = ZipArchive::with_config(
            Config {
                archive_offset: ArchiveOffset::Known(0),
            },
            Cursor::new(bytes),
        )
        .map_err(zip_error)?;
        if zip.has_duplicate_names() {
            return Err(Issue::new(
                "duplicateArchivePath",
                "The archive repeats a member name.",
            ));
        }
        if zip.len() != envelope.count || zip.central_directory_start() != envelope.start as u64 {
            return Err(invalid(
                "The ZIP directory does not match the archive envelope.",
            ));
        }
        zip.validate_header_consistency().map_err(zip_error)?;

        let mut members = Vec::with_capacity(zip.len());
        let mut central = envelope.start;
        let mut expanded = 0;
        let mut paths = BTreeMap::new();
        for index in 0..zip.len() {
            let file = zip.by_index_raw(index).map_err(zip_error)?;
            let member = Member::read(&file, bytes, &mut central)?;
            expanded += member.length as u64;
            if expanded > EXPANSION_LIMIT as u64 {
                return Err(Issue::new(
                    "archiveExpansionLimit",
                    "Expanded archive contents exceed 32 MiB.",
                ));
            }
            if paths
                .insert(
                    member.name.trim_end_matches('/').to_owned(),
                    member.name.ends_with('/'),
                )
                .is_some()
            {
                return Err(Issue::new(
                    "duplicateArchivePath",
                    "Two archive entries use the same path.",
                ));
            }
            members.push(member);
        }
        if central != envelope.end {
            return Err(invalid(
                "The ZIP directory contains unlisted or incomplete data.",
            ));
        }
        members.sort_unstable_by_key(|member| member.header);
        let mut next = envelope.start;
        for member in members.iter().rev() {
            let trailer = bytes
                .get(member.data.end..next)
                .ok_or_else(|| invalid("ZIP member data overlaps another entry."))?;
            member.check_trailer(trailer, gp)?;
            next = member.header;
        }
        if next != 0 {
            return Err(invalid("A score archive must start with its first member."));
        }
        for name in paths.keys() {
            if name
                .match_indices('/')
                .any(|(index, _)| paths.get(&name[..index]) == Some(&false))
            {
                return Err(Issue::new(
                    "duplicateArchivePath",
                    "An archive file also serves as a directory.",
                ));
            }
        }
        let mut files = BTreeMap::new();
        for member in members {
            let data = member.decode(&bytes[member.data.clone()])?;
            if !member.name.ends_with('/') {
                files.insert(member.name, data);
            }
        }
        Ok(Self { files })
    }

    pub fn entries(&self) -> impl Iterator<Item = (&str, &[u8])> {
        self.files
            .iter()
            .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
    }

    pub fn get(&self, path: &str) -> Option<&[u8]> {
        self.files.get(path).map(Vec::as_slice)
    }

    pub fn musicxml_rootfile(&self) -> Result<&[u8], Issue> {
        if self
            .get("mimetype")
            .is_some_and(|bytes| bytes != MXL_TYPE.as_bytes())
        {
            return Err(container_error("The MXL media type is incorrect."));
        }
        let bytes = self
            .get("META-INF/container.xml")
            .ok_or_else(|| container_error("The archive has no META-INF/container.xml."))?;
        if bytes.len() > 64 * 1024 {
            return Err(container_error("The MXL rootfile index exceeds 64 KiB."));
        }
        let root = read_tree(bytes)?;
        if root.has_default_namespace() {
            return Err(container_error(
                "The MXL index must use unqualified element names without a default namespace.",
            ));
        }
        let [rootfiles] = root.children.as_slice() else {
            return Err(container_error(
                "The MXL container must declare one rootfiles element.",
            ));
        };
        let [file] = rootfiles.children.as_slice() else {
            return Err(container_error(
                "The MXL container must declare one unambiguous score rootfile.",
            ));
        };
        if root.name != "container"
            || rootfiles.name != "rootfiles"
            || file.name != "rootfile"
            || !root.text().is_empty()
            || !rootfiles.text().is_empty()
            || !file.text().is_empty()
            || !file.children.is_empty()
            || file
                .attribute("media-type")
                .is_some_and(|kind| kind != SCORE_TYPE)
        {
            return Err(container_error(
                "The MXL index is not a supported MusicXML container.",
            ));
        }
        let path = file
            .attribute("full-path")
            .ok_or_else(|| container_error("The MXL rootfile has no path."))?;
        if !canonical(path)
            || path.ends_with('/')
            || path == "mimetype"
            || path.starts_with("META-INF/")
        {
            return Err(container_error(
                "The MXL rootfile path must name a score inside this archive.",
            ));
        }
        self.get(path)
            .ok_or_else(|| container_error("The declared MXL rootfile is missing."))
    }
}

struct Envelope {
    count: usize,
    start: usize,
    end: usize,
}

/// Restrict the crate's ZIP reader to one complete classic directory before any
/// allocation based on its entry count. Comments are allowed, ZIP64/spanned
/// directories and trailing data are outside this bounded score profile.
fn directory_envelope(bytes: &[u8]) -> Result<Envelope, Issue> {
    let begin = bytes.len().saturating_sub(END_SIZE + usize::from(u16::MAX));
    let mut records = bytes[begin..]
        .windows(END_SIZE)
        .enumerate()
        .filter(|(index, header)| {
            header.starts_with(b"PK\x05\x06")
                && begin + index + END_SIZE + le16(header, 20) == bytes.len()
        });
    let Some((index, end)) = records.next() else {
        return Err(invalid(
            "The ZIP end of directory is missing or incomplete.",
        ));
    };
    if records.next().is_some() {
        return Err(invalid("The archive has ambiguous ZIP directories."));
    }
    let count = le16(end, 10);
    if count > ENTRY_LIMIT {
        return Err(Issue::new(
            "archiveEntryLimit",
            "Score archives may have at most 256 entries.",
        ));
    }
    let start = le32(end, 16) as usize;
    let end_offset = begin + index;
    if !bytes.starts_with(b"PK\x03\x04")
        || end[4..8] != [0; 4]
        || count == 0
        || le16(end, 8) != count
        || start.checked_add(le32(end, 12) as usize) != Some(end_offset)
    {
        return Err(invalid(
            "The archive must have one complete, single-disk ZIP directory.",
        ));
    }
    Ok(Envelope {
        count,
        start,
        end: end_offset,
    })
}

struct Member {
    name: String,
    header: usize,
    data: Range<usize>,
    length: u32,
    crc: u32,
    compression: CompressionMethod,
    descriptor: bool,
    descriptor_header_matches: bool,
}

impl Member {
    fn read(
        file: &ZipFile<'_, Cursor<&[u8]>>,
        bytes: &[u8],
        central: &mut usize,
    ) -> Result<Self, Issue> {
        let directory = bytes
            .get(*central..)
            .and_then(|row| row.get(..DIRECTORY_HEADER_SIZE))
            .ok_or_else(|| invalid("A ZIP directory header is incomplete."))?;
        if file.central_header_start() != *central as u64
            || !directory.starts_with(b"PK\x01\x02")
            || le16(directory, 34) != 0
        {
            return Err(invalid(
                "A ZIP directory header is misplaced or belongs to another disk.",
            ));
        }
        let raw_name = bytes
            .get(*central + DIRECTORY_HEADER_SIZE..)
            .and_then(|row| row.get(..le16(directory, 28)))
            .ok_or_else(|| invalid("A ZIP member name is incomplete."))?;
        let name = std::str::from_utf8(raw_name)
            .ok()
            .filter(|name| canonical(name))
            .ok_or_else(|| {
                Issue::new(
                    "archivePath",
                    "The archive contains a noncanonical or escaping path.",
                )
            })?;
        if file.name_raw() != raw_name
            || file.name().map_err(zip_error)? != name
            || file.is_symlink()
        {
            return Err(Issue::new(
                "archivePath",
                "The archive uses an alternate name encoding or a symbolic link.",
            ));
        }
        *central +=
            DIRECTORY_HEADER_SIZE + raw_name.len() + le16(directory, 30) + le16(directory, 32);
        let header = usize::try_from(file.header_start())
            .map_err(|_| invalid("A ZIP member offset is out of range."))?;
        let local = bytes
            .get(header..)
            .and_then(|row| row.get(..LOCAL_HEADER_SIZE))
            .ok_or_else(|| invalid("A local ZIP member header is incomplete."))?;
        let flags = le16(directory, 8);
        // Deflate level hints, the classic descriptor flag and UTF-8 filenames.
        if flags & !0x080e != 0
            || flags != le16(local, 6)
            || (flags & 0x0800 == 0 && !name.is_ascii())
        {
            return Err(invalid(
                "A ZIP member has unsupported or conflicting flags.",
            ));
        }
        let local_name = bytes
            .get(header + LOCAL_HEADER_SIZE..)
            .and_then(|row| row.get(..le16(local, 26)));
        if local_name != Some(raw_name) {
            return Err(invalid("The local and central ZIP member names differ."));
        }
        let data_start = header + LOCAL_HEADER_SIZE + raw_name.len() + le16(local, 28);
        let length = le32(directory, 24);
        let compressed = le32(directory, 20);
        if file.data_start() != Some(data_start as u64)
            || file.size() != u64::from(length)
            || file.compressed_size() != u64::from(compressed)
            || le32(directory, 42) as usize != header
            || [
                length,
                compressed,
                le32(directory, 42),
                le32(local, 18),
                le32(local, 22),
            ]
            .contains(&u32::MAX)
            || file
                .extra_data_fields()
                .any(|field| matches!(field, zip::ExtraField::Zip64ExtendedInformation(_)))
        {
            return Err(invalid(
                "A ZIP member uses conflicting offsets or ZIP64 metadata.",
            ));
        }
        let compression = file.compression();
        if !matches!(
            compression,
            CompressionMethod::Stored | CompressionMethod::Deflated
        ) || (compression == CompressionMethod::Stored && length != compressed)
            || (file.is_dir() && length != 0)
        {
            return Err(invalid(
                "The ZIP profile supports only stored and deflated files and empty directory entries.",
            ));
        }
        let end = data_start
            .checked_add(compressed as usize)
            .filter(|end| *end <= bytes.len())
            .ok_or_else(|| invalid("A ZIP member's compressed data is incomplete."))?;
        Ok(Self {
            name: name.to_owned(),
            header,
            data: data_start..end,
            length,
            crc: file.crc32(),
            compression,
            descriptor: flags & 8 != 0,
            descriptor_header_matches: [
                (le32(local, 14), file.crc32()),
                (le32(local, 18), compressed),
                (le32(local, 22), length),
            ]
            .into_iter()
            .all(|(local, central)| local == 0 || local == central),
        })
    }

    fn check_trailer(&self, trailer: &[u8], gp: bool) -> Result<(), Issue> {
        if !self.descriptor && trailer.is_empty() {
            return Ok(());
        }
        let record = match trailer.len() {
            12 if self.descriptor => trailer,
            16 if self.descriptor && trailer.starts_with(b"PK\x07\x08") => &trailer[4..],
            _ => {
                return Err(invalid(
                    "The ZIP members are not contiguous or have an unsupported data descriptor.",
                ));
            }
        };
        let crc = le32(record, 0);
        let compressed = le32(record, 4) as usize;
        let uncompressed = le32(record, 8) as usize;
        let expected = (self.data.len(), self.length as usize);
        if crc == self.crc && (compressed, uncompressed) == expected {
            return Ok(());
        }
        if crc == self.crc && (uncompressed, compressed) == expected {
            if gp && self.descriptor_header_matches {
                return Ok(());
            }
            return Err(Issue::new(
                "archiveDescriptorOrder",
                "A ZIP data descriptor reverses the compressed and uncompressed sizes.",
            ));
        }
        Err(invalid(
            "A ZIP data descriptor disagrees with the directory.",
        ))
    }

    fn decode(&self, compressed: &[u8]) -> Result<Vec<u8>, Issue> {
        let length = self.length as usize;
        let data = if self.compression == CompressionMethod::Stored {
            compressed.to_vec()
        } else {
            // Inflate once, accepting only the entire raw Deflate stream at the
            // stated size. One extra byte detects growth beyond the declaration.
            let mut inflated = Vec::with_capacity(length + 1);
            let mut decoder = Decompress::new(false);
            let status = decoder
                .decompress_vec(compressed, &mut inflated, FlushDecompress::Finish)
                .map_err(|_| invalid("A deflated ZIP member is corrupt."))?;
            if status != Status::StreamEnd || decoder.total_in() != compressed.len() as u64 {
                return Err(invalid(
                    "A deflated ZIP member is truncated or has extra data.",
                ));
            }
            inflated
        };
        if data.len() != length || crc32fast::hash(&data) != self.crc {
            return Err(invalid(
                "A ZIP member does not match its declared size or checksum.",
            ));
        }
        Ok(data)
    }
}

fn canonical(path: &str) -> bool {
    let path = path.strip_suffix('/').unwrap_or(path);
    path.len() <= 1024
        && !path.contains(['\\', ':'])
        && !path.chars().any(char::is_control)
        && path
            .split('/')
            .all(|segment| !matches!(segment, "" | "." | ".."))
}

fn le16(header: &[u8], offset: usize) -> usize {
    usize::from(u16::from_le_bytes([header[offset], header[offset + 1]]))
}

fn le32(header: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        header[offset],
        header[offset + 1],
        header[offset + 2],
        header[offset + 3],
    ])
}

fn invalid(message: impl Into<String>) -> Issue {
    Issue::new("invalidArchive", message)
}

fn zip_error(error: zip::result::ZipError) -> Issue {
    invalid(format!("The ZIP member headers are invalid: {error}"))
}

fn container_error(message: &str) -> Issue {
    Issue::new("invalidMxlContainer", message)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use zip::ZipWriter;
    use zip::write::SimpleFileOptions;

    use super::*;

    const INDEX: &str = "META-INF/container.xml";
    const ROOT: &[u8] = b"<score-partwise version=\"4.0\"/>";
    const CONTAINER: &[u8] = b"<container><rootfiles><rootfile full-path=\"score.xml\" media-type=\"application/vnd.recordare.musicxml+xml\"/></rootfiles></container>";

    fn options(compression: CompressionMethod) -> SimpleFileOptions {
        SimpleFileOptions::default().compression_method(compression)
    }

    fn packed(entries: &[(&str, &[u8])], compression: CompressionMethod) -> Vec<u8> {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in entries {
            writer.start_file(*name, options(compression)).unwrap();
            writer.write_all(data).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    #[test]
    fn stored_and_deflated_mxl_choose_the_same_exact_score_bytes() {
        for method in [CompressionMethod::Stored, CompressionMethod::Deflated] {
            let bytes = packed(&[(INDEX, CONTAINER), ("score.xml", ROOT)], method);
            let archive = Archive::read(&bytes).unwrap();
            assert_eq!(archive.musicxml_rootfile().unwrap(), ROOT);
            assert_eq!(archive.entries().count(), 2);
        }
    }

    #[test]
    fn archive_entry_limit_checks_both_sides_of_the_boundary() {
        for count in [ENTRY_LIMIT, ENTRY_LIMIT + 1] {
            let names: Vec<_> = (0..count).map(|index| format!("entry-{index}")).collect();
            let files: Vec<_> = names.iter().map(|name| (name.as_str(), &b""[..])).collect();
            let bytes = packed(&files, CompressionMethod::Stored);
            let parsed = Archive::read(&bytes);
            if count == ENTRY_LIMIT {
                assert_eq!(parsed.unwrap().entries().count(), ENTRY_LIMIT);
            } else {
                assert_eq!(parsed.unwrap_err().code, "archiveEntryLimit");
            }
        }
    }

    #[test]
    fn archive_expansion_budget_sums_all_members_before_inflating() {
        let payload = vec![0_u8; EXPANSION_LIMIT / 2];
        let payload_plus_one = vec![0_u8; payload.len() + 1];
        for member in [payload.as_slice(), payload_plus_one.as_slice()] {
            let archive = packed(
                &[("a", &payload), ("b", member)],
                CompressionMethod::Deflated,
            );
            let result = Archive::read(&archive);
            if member.len() == payload.len() {
                assert_eq!(result.unwrap().get("b").unwrap().len(), EXPANSION_LIMIT / 2);
            } else {
                assert_eq!(result.unwrap_err().code, "archiveExpansionLimit");
            }
        }
    }

    #[test]
    fn archive_rejects_noncanonical_duplicate_and_conflicting_paths() {
        for path in [
            "../score.xml",
            "/score.xml",
            "sub/../score.xml",
            "sub//score.xml",
            "C:/score.xml",
            "sub\\score.xml",
        ] {
            let bytes = packed(&[(path, ROOT)], CompressionMethod::Stored);
            assert!(Archive::read(&bytes).is_err(), "accepted {path}");
        }
        let files = [("a", ROOT), ("a/b", ROOT)];
        let bytes = packed(&files, CompressionMethod::Stored);
        assert_eq!(
            Archive::read(&bytes).unwrap_err().code,
            "duplicateArchivePath"
        );
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        writer
            .add_symlink(
                "score.xml",
                "../outside.xml",
                options(CompressionMethod::Stored),
            )
            .unwrap();
        let symlink = writer.finish().unwrap().into_inner();
        assert_eq!(Archive::read(&symlink).unwrap_err().code, "archivePath");
        let mut bytes = packed(
            &[("a.xml", ROOT), ("b.xml", ROOT)],
            CompressionMethod::Stored,
        );
        for offset in (0..bytes.len())
            .filter(|offset| {
                bytes
                    .get(*offset..)
                    .is_some_and(|tail| tail.starts_with(b"b.xml"))
            })
            .collect::<Vec<_>>()
        {
            bytes[offset] = b'a';
        }
        assert_eq!(
            Archive::read(&bytes).unwrap_err().code,
            "duplicateArchivePath"
        );
    }

    #[test]
    fn archive_rejects_conflicting_headers_incomplete_data_and_bad_crc() {
        let original = packed(&[("score.xml", ROOT)], CompressionMethod::Stored);
        // Local flags, compression ID, CRC, size and member name disagree in turn.
        for offset in [6, 8, 14, 18, LOCAL_HEADER_SIZE] {
            let mut altered = original.clone();
            altered[offset] ^= 1;
            assert!(
                Archive::read(&altered).is_err(),
                "accepted altered header byte {offset}"
            );
        }
        let end = directory_envelope(&original).unwrap();
        let mut bad_crc = original.clone();
        bad_crc[end.start - 1] ^= 1;
        assert!(
            Archive::read(&bad_crc)
                .unwrap_err()
                .message
                .contains("checksum")
        );
        assert!(Archive::read(&original[..original.len() - 1]).is_err());
        let mut trailing = original;
        trailing.push(0);
        assert!(Archive::read(&trailing).is_err());
    }

    #[test]
    fn archive_validates_both_classic_descriptor_forms_and_rejects_a_mismatch() {
        let mut writer = ZipWriter::new_stream(Vec::new());
        writer
            .start_file("score.xml", options(CompressionMethod::Deflated))
            .unwrap();
        writer.write_all(ROOT).unwrap();
        let signed = writer.finish().unwrap().into_inner();
        assert_eq!(Archive::read(&signed).unwrap().get("score.xml"), Some(ROOT));
        let end = directory_envelope(&signed).unwrap();
        assert_eq!(&signed[end.start - 16..end.start - 12], b"PK\x07\x08");
        let mut unsigned = signed.clone();
        unsigned.drain(end.start - 16..end.start - 12);
        unsigned[end.end - 4 + 16..end.end - 4 + 20]
            .copy_from_slice(&((end.start - 4) as u32).to_le_bytes());
        assert_eq!(
            Archive::read(&unsigned).unwrap().get("score.xml"),
            Some(ROOT)
        );
        let mut reversed = unsigned;
        let compressed = reversed[end.start - 12..end.start - 8].to_vec();
        let uncompressed = reversed[end.start - 8..end.start - 4].to_vec();
        assert_ne!(compressed, uncompressed);
        reversed[end.start - 12..end.start - 8].copy_from_slice(&uncompressed);
        reversed[end.start - 8..end.start - 4].copy_from_slice(&compressed);
        assert_eq!(
            Archive::read(&reversed).unwrap_err().code,
            "archiveDescriptorOrder"
        );
        let mut wrong = signed;
        wrong[end.start - 12] ^= 1;
        assert!(
            Archive::read(&wrong)
                .unwrap_err()
                .message
                .contains("descriptor")
        );
    }

    #[test]
    fn inflater_requires_the_complete_stream_with_no_trailing_compressed_data() {
        let mut encoder =
            flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
        encoder.write_all(ROOT).unwrap();
        let mut compressed = encoder.finish().unwrap();
        let member = Member {
            name: "score.xml".into(),
            header: 0,
            data: 0..compressed.len(),
            length: ROOT.len() as u32,
            crc: crc32fast::hash(ROOT),
            compression: CompressionMethod::Deflated,
            descriptor: false,
            descriptor_header_matches: false,
        };
        assert_eq!(member.decode(&compressed).unwrap(), ROOT);
        assert!(member.decode(&compressed[..compressed.len() - 1]).is_err());
        compressed.push(0);
        assert!(member.decode(&compressed).is_err());
    }

    #[test]
    fn mxl_requires_an_existing_single_local_score_rootfile() {
        for container in [
            &b"<container><rootfiles><rootfile full-path=\"../score.xml\"/></rootfiles></container>"[..],
            &b"<container><rootfiles><rootfile full-path=\"missing.xml\"/></rootfiles></container>"[..],
            &b"<container><rootfiles><rootfile full-path=\"https://example.test/score.xml\"/></rootfiles></container>"[..],
            &b"<container><rootfiles><rootfile full-path=\"score.xml\"/><rootfile full-path=\"other.xml\"/></rootfiles></container>"[..],
            &b"<container xmlns=\"urn:foreign\"><rootfiles><rootfile full-path=\"score.xml\"/></rootfiles></container>"[..],
        ] {
            let bytes = packed(&[(INDEX, container), ("score.xml", ROOT)], CompressionMethod::Stored);
            assert_eq!(Archive::read(&bytes).unwrap().musicxml_rootfile().unwrap_err().code, "invalidMxlContainer");
        }
    }
}
