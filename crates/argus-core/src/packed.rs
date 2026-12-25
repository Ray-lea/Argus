//! Text compiled into the programs deflated, as `build-support/packed-text.rs`
//! writes it, and inflated when it is first read.

use std::sync::OnceLock;

/// A deflated text. Once read, the plain one is kept.
pub struct Text {
    packed: &'static [u8],
    plain: OnceLock<Box<str>>,
}

impl Text {
    pub const fn new(packed: &'static [u8]) -> Self {
        Self {
            packed,
            plain: OnceLock::new(),
        }
    }

    pub fn read(&self) -> &str {
        self.plain.get_or_init(|| {
            let bytes = miniz_oxide::inflate::decompress_to_vec(self.packed);
            String::from_utf8(bytes.expect("a text packed by the build script"))
                .expect("a UTF-8 text")
                .into_boxed_str()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Text;

    #[test]
    fn a_text_reads_as_it_was_packed() {
        for text in ["", "a", "进程 {count}\0\u{1}\0עברית"] {
            let packed = miniz_oxide::deflate::compress_to_vec(text.as_bytes(), 9);
            let kept = Text::new(packed.leak());
            assert_eq!(kept.read(), text);
            assert!(std::ptr::eq(kept.read(), kept.read()));
        }
    }
}
