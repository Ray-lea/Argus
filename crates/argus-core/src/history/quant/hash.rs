//! Hashing for lookup tables, and the CRC-32C that closes every record on disk.

/// Fast 64-bit non-cryptographic hash (`FxHash`) for internal lookup tables.
#[derive(Default, Clone)]
pub(in crate::history) struct FastHasher(u64);

impl std::hash::Hasher for FastHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
    #[inline]
    fn write(&mut self, mut bytes: &[u8]) {
        const K: u64 = 0x517c_c1b7_2722_0a95;
        let mut h = self.0;
        while let Some((&chunk, rest)) = bytes.split_first_chunk::<8>() {
            h = (h.rotate_left(5) ^ u64::from_le_bytes(chunk)).wrapping_mul(K);
            bytes = rest;
        }
        if let Some((&chunk, rest)) = bytes.split_first_chunk::<4>() {
            h = (h.rotate_left(5) ^ u64::from(u32::from_le_bytes(chunk))).wrapping_mul(K);
            bytes = rest;
        }
        for &b in bytes {
            h = (h.rotate_left(5) ^ u64::from(b)).wrapping_mul(K);
        }
        self.0 = h;
    }
    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.0 = (self.0.rotate_left(5) ^ u64::from(i)).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.0 = (self.0.rotate_left(5) ^ i).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
    #[inline]
    fn write_i64(&mut self, i: i64) {
        self.write_u64(i as u64);
    }
    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.write_u64(i as u64);
    }
}

pub(in crate::history) type FastBuildHasher = std::hash::BuildHasherDefault<FastHasher>;
pub(in crate::history) type FastMap<K, V> = std::collections::HashMap<K, V, FastBuildHasher>;

/// Castagnoli CRC-32C checksum for torn-write and bit-corruption detection.
pub(in crate::history) fn crc32c(bytes: &[u8]) -> u32 {
    let mut crc = Crc32c::new();
    crc.update(bytes);
    crc.finish()
}

/// `crc32c` over bytes that arrive in pieces: the same value as `crc32c` of their
/// concatenation.
pub(in crate::history) struct Crc32c(u32);

impl Crc32c {
    pub(in crate::history) fn new() -> Self {
        Self(0xffff_ffff)
    }

    pub(in crate::history) fn update(&mut self, bytes: &[u8]) {
        #[cfg(target_arch = "x86_64")]
        {
            if std::arch::is_x86_feature_detected!("sse4.2") {
                // SAFETY: Guarded by runtime SSE4.2 feature check.
                self.0 = unsafe { crc32c_sse42(self.0, bytes) };
                return;
            }
        }
        self.0 = crc32c_sw(self.0, bytes);
    }

    pub(in crate::history) fn finish(self) -> u32 {
        self.0 ^ 0xffff_ffff
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse4.2")]
unsafe fn crc32c_sse42(mut crc: u32, mut bytes: &[u8]) -> u32 {
    use std::arch::x86_64::{_mm_crc32_u8, _mm_crc32_u64};
    let mut crc64 = u64::from(crc);
    while let Some((&chunk, rest)) = bytes.split_first_chunk::<8>() {
        crc64 = _mm_crc32_u64(crc64, u64::from_le_bytes(chunk));
        bytes = rest;
    }
    crc = crc64 as u32;
    for &b in bytes {
        crc = _mm_crc32_u8(crc, b);
    }
    crc
}

const CRC32C_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 {
                0x82f6_3b78 ^ (c >> 1)
            } else {
                c >> 1
            };
            k += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
};

pub(super) fn crc32c_sw(mut crc: u32, bytes: &[u8]) -> u32 {
    for &b in bytes {
        crc = CRC32C_TABLE[((crc as u8) ^ b) as usize] ^ (crc >> 8);
    }
    crc
}
