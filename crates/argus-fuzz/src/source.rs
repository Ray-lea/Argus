//! Typed values read from a fuzz input, for code that takes no bytes:
//! layout, formatting and other arithmetic. Extremes come often.

pub struct Source<'a>(&'a [u8]);

impl<'a> Source<'a> {
    pub fn new(input: &'a [u8]) -> Self {
        Self(input)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn u8(&mut self) -> u8 {
        let Some((first, rest)) = self.0.split_first() else {
            return 0;
        };
        self.0 = rest;
        *first
    }

    fn raw(&mut self) -> u64 {
        let mut bytes = [0; 8];
        for byte in &mut bytes {
            *byte = self.u8();
        }
        u64::from_le_bytes(bytes)
    }

    pub fn bool(&mut self) -> bool {
        self.u8() & 1 != 0
    }

    /// Below `end`; 0 where `end` is 0.
    pub fn below(&mut self, end: usize) -> usize {
        let n = u16::from_le_bytes([self.u8(), self.u8()]);
        usize::from(n) % end.max(1)
    }

    pub fn pick<'b, T>(&mut self, of: &'b [T]) -> &'b T {
        &of[self.below(of.len())]
    }

    /// Small, near a power of two, or an end of the range.
    pub fn u64(&mut self) -> u64 {
        match self.u8() % 6 {
            0 => u64::from(self.u8()),
            1 => 1u64.checked_shl(u32::from(self.u8() % 64)).unwrap_or(0),
            2 => (1u64 << (self.u8() % 64)).wrapping_sub(1),
            3 => *self.pick(&[
                0,
                1,
                u64::MAX,
                i64::MAX as u64,
                i64::MIN as u64,
                u32::MAX as u64,
            ]),
            _ => self.raw(),
        }
    }

    pub fn u32(&mut self) -> u32 {
        self.u64() as u32
    }

    pub fn i64(&mut self) -> i64 {
        let n = self.u64() as i64;
        if self.bool() { n.wrapping_neg() } else { n }
    }

    pub fn i32(&mut self) -> i32 {
        self.i64() as i32
    }

    pub fn usize(&mut self) -> usize {
        self.u64() as usize
    }

    /// Any number, the ones that are none included.
    pub fn f64(&mut self) -> f64 {
        match self.u8() % 6 {
            0 => f64::from(self.u8()),
            1 => *self.pick(&[
                0.,
                -0.,
                1.,
                -1.,
                0.5,
                100.,
                f64::NAN,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::MAX,
                f64::MIN,
                f64::MIN_POSITIVE,
                f64::EPSILON,
                1e-320,
                f32::MAX as f64,
            ]),
            2 => self.i64() as f64 / 1000.,
            3 => self.i64() as f64,
            4 => f64::from(self.u32() as i32) / 65536.,
            _ => f64::from_bits(self.raw()),
        }
    }

    pub fn f32(&mut self) -> f32 {
        self.f64() as f32
    }

    /// Of an ordinary size: what a layout is really given.
    pub fn near(&mut self, most: f32) -> f32 {
        f32::from(u16::from_le_bytes([self.u8(), self.u8()])) / 65535. * most
    }

    pub fn option<T>(&mut self, read: impl FnOnce(&mut Self) -> T) -> Option<T> {
        self.bool().then(|| read(self))
    }

    pub fn list<T>(&mut self, most: usize, mut read: impl FnMut(&mut Self) -> T) -> Vec<T> {
        (0..self.below(most + 1)).map(|_| read(self)).collect()
    }

    pub fn text(&mut self, most: usize) -> String {
        let len = self.below(most + 1).min(self.0.len());
        let (text, rest) = self.0.split_at(len);
        self.0 = rest;
        String::from_utf8_lossy(text).into_owned()
    }

    pub fn rest(&mut self) -> &'a [u8] {
        std::mem::take(&mut self.0)
    }
}
