use super::gpui::Styled;

pub(super) fn is_rtl() -> bool {
    argus_core::i18n::locale() == argus_core::i18n::Locale::ArSa
}

/// Flow controls in reading order while retaining their logical and focus order.
pub(super) trait ReadingOrder: Styled {
    fn reading_row(self) -> Self {
        if is_rtl() {
            self.flex_row_reverse()
        } else {
            self
        }
    }
}

impl<T: Styled> ReadingOrder for T {}
