use crate::{Error, Registration, Result};

pub(crate) const HEADER_BYTES: u64 = 56;

pub(crate) fn max_frames(reg: &Registration) -> u64 {
    u64::from(u32::MAX - 48) / u64::from(reg.width())
}

/// RIFF/WAVE with a fixed 16-byte fmt chunk, a four-byte fact chunk and
/// interleaved little-endian IEEE float32 data. All chunks are word aligned.
pub(super) fn header(reg: &Registration, frames: u64) -> Result<[u8; HEADER_BYTES as usize]> {
    let width = reg.width();
    let data = frames
        .checked_mul(u64::from(width))
        .and_then(|bytes| u32::try_from(bytes).ok())
        .ok_or(Error::Invalid("WAV payload exceeds RIFF limit"))?;
    let riff_size = data
        .checked_add(48)
        .ok_or(Error::Invalid("WAV exceeds RIFF limit"))?;
    let frames = u32::try_from(frames).map_err(|_| Error::Invalid("WAV frame count"))?;
    let channels = u16::try_from(reg.inputs.len()).map_err(|_| Error::Invalid("WAV channels"))?;
    let byte_rate = reg
        .rate
        .checked_mul(width)
        .ok_or(Error::Invalid("WAV byte rate"))?;
    let align = u16::try_from(width).map_err(|_| Error::Invalid("WAV block alignment"))?;
    let mut result = [0; HEADER_BYTES as usize];
    result[..4].copy_from_slice(b"RIFF");
    result[4..8].copy_from_slice(&riff_size.to_le_bytes());
    result[8..16].copy_from_slice(b"WAVEfmt ");
    result[16..20].copy_from_slice(&16_u32.to_le_bytes());
    result[20..22].copy_from_slice(&3_u16.to_le_bytes());
    result[22..24].copy_from_slice(&channels.to_le_bytes());
    result[24..28].copy_from_slice(&reg.rate.to_le_bytes());
    result[28..32].copy_from_slice(&byte_rate.to_le_bytes());
    result[32..34].copy_from_slice(&align.to_le_bytes());
    result[34..36].copy_from_slice(&32_u16.to_le_bytes());
    result[36..40].copy_from_slice(b"fact");
    result[40..44].copy_from_slice(&4_u32.to_le_bytes());
    result[44..48].copy_from_slice(&frames.to_le_bytes());
    result[48..52].copy_from_slice(b"data");
    result[52..56].copy_from_slice(&data.to_le_bytes());
    Ok(result)
}

pub(super) fn validate_layout(
    reg: &Registration,
    found: &[u8; HEADER_BYTES as usize],
) -> Result<()> {
    // All three size fields can lag the journal or be interrupted during
    // sealing. Static fields must still describe the registered layout.
    let expected = header(reg, 0)?;
    if found[..4] == expected[..4]
        && found[8..44] == expected[8..44]
        && found[48..52] == expected[48..52]
    {
        Ok(())
    } else {
        Err(Error::Invalid("unexpected segment WAV layout"))
    }
}

#[cfg(test)]
mod tests {
    use crate::{Format, Lineage};

    use super::*;

    fn six_input_registration() -> Registration {
        Registration {
            lineage: Lineage::Unsaved(1),
            take: 2,
            source: 3,
            epoch: 4,
            rate: 48_000,
            inputs: vec![5, 3, 0, 1, 4, 2],
            format: Format::Float32Le,
            offset: 0,
            placement: 0,
            correction: 0,
            segment_frames: 512,
        }
    }

    #[test]
    fn checks_riff_size_at_4_gib_without_allocating_media() {
        let reg = six_input_registration();
        let largest = header(&reg, 178_956_968).unwrap();
        assert_eq!(&largest[4..8], &[240, 255, 255, 255]);
        assert_eq!(&largest[52..56], &[192, 255, 255, 255]);
        assert!(header(&reg, 178_956_969).is_err());
        assert!(header(&reg, 178_956_971).is_err());
        assert!(header(&reg, u64::MAX).is_err());
    }

    #[test]
    fn layout_checks_ignore_stale_lengths_but_reject_wrong_format() {
        let reg = six_input_registration();
        let header = header(&reg, 16_384).unwrap();
        assert_eq!(&header[20..24], &[3, 0, 6, 0]);
        assert_eq!(&header[44..48], &[0, 64, 0, 0]);
        validate_layout(&reg, &header).unwrap();
        let mut bad = header;
        bad[22] = 2;
        assert!(validate_layout(&reg, &bad).is_err());
    }
}
