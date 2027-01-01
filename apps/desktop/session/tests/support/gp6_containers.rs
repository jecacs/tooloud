//! Build synthetic GPX container bytes for import integration tests.

pub const SECTOR: usize = 4096;

pub fn word(bytes: &mut [u8], offset: usize, n: usize) {
    bytes[offset..offset + 4].copy_from_slice(&(n as u32).to_le_bytes());
}

fn blocks(sector: &mut [u8], kind: usize, name: &str, size: usize, blocks: &[usize]) {
    word(sector, 0, kind);
    sector[4..4 + name.len()].copy_from_slice(name.as_bytes());
    word(sector, 0x88, 1);
    word(sector, 0x8c, size);
    for (index, &block) in blocks.iter().enumerate() {
        word(sector, 0x94 + 4 * index, block);
    }
}

pub fn filesystem(files: &[(&str, &[u8])]) -> Vec<u8> {
    let directory = 2 + files.len();
    let mut next = directory + 1;
    let count = next
        + files
            .iter()
            .map(|(_, data)| data.len().div_ceil(SECTOR))
            .sum::<usize>();
    let mut output = vec![0; 4 + count * SECTOR];
    output[..4].copy_from_slice(b"BCFS");
    output[4..4 + SECTOR].fill(0xff);
    for bit in 0..count - 1 {
        output[4 + bit / 8] &= !(1 << (bit % 8));
    }
    let sectors = &mut output[4..];
    blocks(
        &mut sectors[SECTOR..2 * SECTOR],
        1,
        "/",
        files.len() * 4,
        &[directory],
    );
    for (ordinal, (name, data)) in files.iter().enumerate() {
        let entry = ordinal + 2;
        let payload = next;
        next += data.len().div_ceil(SECTOR);
        let pointers: Vec<_> = (payload..next).collect();
        word(sectors, directory * SECTOR + ordinal * 4, entry);
        blocks(
            &mut sectors[entry * SECTOR..(entry + 1) * SECTOR],
            2,
            name,
            data.len(),
            &pointers,
        );
        sectors[payload * SECTOR..][..data.len()].copy_from_slice(data);
    }
    output
}

pub fn compressed(bytes: &[u8], terminal_padding: &[u8]) -> Vec<u8> {
    compressed_tokens(bytes, terminal_padding, None)
}

// Only the legacy container target needs to emit a deliberate back reference.
#[allow(dead_code)]
pub fn compressed_with_reference(
    bytes: &[u8],
    source: usize,
    target: usize,
    length: usize,
) -> Vec<u8> {
    assert!(length > 0 && source + length <= target);
    assert!(target + length < bytes.len());
    assert_eq!(
        bytes[source..source + length],
        bytes[target..target + length]
    );
    compressed_tokens(bytes, &[], Some((source, target, length)))
}

fn compressed_tokens(
    bytes: &[u8],
    terminal_padding: &[u8],
    reference: Option<(usize, usize, usize)>,
) -> Vec<u8> {
    struct TokenBits {
        bytes: Vec<u8>,
        bits: u8,
    }
    impl TokenBits {
        fn bit(&mut self, bit: u8) {
            if self.bits == 0 {
                self.bytes.push(0);
            }
            *self.bytes.last_mut().unwrap() |= bit << (7 - self.bits);
            self.bits = (self.bits + 1) % 8;
        }

        fn literal(&mut self, bytes: &[u8]) {
            self.bit(0);
            self.bit(bytes.len() as u8 & 1);
            self.bit(bytes.len() as u8 >> 1);
            for &byte in bytes {
                for shift in (0..8).rev() {
                    self.bit((byte >> shift) & 1);
                }
            }
        }

        fn reference(&mut self, distance: usize, length: usize) {
            let width = usize::BITS - distance.leading_zeros();
            assert!(width < 16);
            self.bit(1);
            for shift in (0..4).rev() {
                self.bit(((width >> shift) & 1) as u8);
            }
            for value in [distance, length] {
                for shift in 0..width {
                    self.bit(((value >> shift) & 1) as u8);
                }
            }
        }
    }

    let mut bits = TokenBits {
        bytes: b"BCFZ".to_vec(),
        bits: 0,
    };
    bits.bytes
        .extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    let mut start = 0;
    if let Some((source, target, length)) = reference {
        for bytes in bytes[..target].chunks(3) {
            bits.literal(bytes);
        }
        bits.reference(target - source, length);
        start = target + length;
    }
    for bytes in bytes[start..bytes.len() - 1].chunks(3) {
        bits.literal(bytes);
    }
    let tail = [&bytes[bytes.len() - 1..], terminal_padding].concat();
    bits.literal(&tail);
    bits.bytes
}
