//! Pure search matching for sectioned settings pages (Settings and Components).
//!
//! Queries split on whitespace into case-insensitive terms that must all match
//! somewhere across the section title and a card's searchable terms. A token
//! also matches across whitespace inside a single term so space-omitted
//! mixed-script input (such as "CPU温度" or "AI访问") finds spaced labels.

// Russian speakers often type е for ё. Keep this equivalence local to
// settings labels so it doesn't change how program names are identified.
fn fold_label(text: &str) -> String {
    let folded = crate::search_fold::fold(text);
    if folded.contains('ё') {
        folded.replace('ё', "е")
    } else {
        folded
    }
}

/// Splits a raw search query into normalized lowercase tokens.
pub fn parse_query(query: &str) -> Vec<String> {
    query
        .split_whitespace()
        .map(fold_label)
        .filter(|token| !token.is_empty())
        .collect()
}

/// Normalizes one searchable string into `(folded, compact_without_whitespace)`.
fn normalize_text(text: &str) -> (String, Option<String>) {
    let lower = fold_label(text);
    if lower.chars().any(char::is_whitespace) {
        let compact: String = lower.chars().filter(|ch| !ch.is_whitespace()).collect();
        (lower, Some(compact))
    } else {
        (lower, None)
    }
}

fn normalized_contains((lower, compact): &(String, Option<String>), token: &str) -> bool {
    lower.contains(token)
        || compact
            .as_deref()
            .is_some_and(|compact| compact.contains(token))
}

/// Returns whether a card in `section_name` with `card_terms` matches all
/// normalized `tokens`.
pub fn card_matches(tokens: &[String], section_name: &str, card_terms: &[String]) -> bool {
    if tokens.is_empty() {
        return true;
    }
    let section = normalize_text(section_name);
    let terms: Vec<_> = card_terms.iter().map(|t| normalize_text(t)).collect();
    tokens.iter().all(|token| {
        normalized_contains(&section, token)
            || terms.iter().any(|term| normalized_contains(term, token))
    })
}

#[cfg(test)]
mod tests {
    use super::{card_matches, parse_query};

    fn terms(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn empty_and_whitespace_queries_match_everything() {
        assert!(parse_query("").is_empty());
        assert!(parse_query("   \t\n  ").is_empty());
        assert!(card_matches(
            &parse_query("   "),
            "语言与外观",
            &terms(&["主题"])
        ));
    }

    #[test]
    fn matches_title_description_and_case_insensitively() {
        let card = terms(&["硬件加速", "使用 GPU 渲染界面，关闭后改为软件渲染。"]);
        assert!(card_matches(&parse_query("gpu"), "动画", &card));
        assert!(card_matches(&parse_query("GPU"), "动画", &card));
        assert!(card_matches(&parse_query("软件渲染"), "动画", &card));
        assert!(!card_matches(&parse_query("快捷键"), "动画", &card));
    }

    #[test]
    fn multi_token_query_can_span_section_and_card() {
        let desktop_opacity = terms(&["不透明度"]);
        let taskbar_opacity = terms(&["不透明度", "调整任务栏监控的背景透明度。"]);
        let tokens = parse_query("桌面 透明");
        assert!(card_matches(&tokens, "桌面监控", &desktop_opacity));
        assert!(!card_matches(&tokens, "任务栏监控", &taskbar_opacity));

        let both = parse_query("透明");
        assert!(card_matches(&both, "桌面监控", &desktop_opacity));
        assert!(card_matches(&both, "任务栏监控", &taskbar_opacity));
    }

    #[test]
    fn matches_spaced_mixed_script_labels_without_spaces() {
        assert!(card_matches(
            &parse_query("AI访问"),
            "AI 访问",
            &terms(&["允许 AI 客户端访问"])
        ));
        assert!(card_matches(
            &parse_query("cpu温度"),
            "阈值",
            &terms(&["CPU 温度", "GPU 温度"])
        ));
    }

    #[test]
    fn section_title_alone_matches_all_cards_in_section() {
        let card = terms(&["默认页面", "启动 Argus 后首次显示窗口时打开的页面。"]);
        assert!(card_matches(
            &parse_query("启动与后台"),
            "启动与后台",
            &card
        ));
        assert!(!card_matches(&parse_query("更新"), "启动与后台", &card));
    }

    #[test]
    fn russian_e_and_yo_match_in_queries_and_labels() {
        let card = terms(&["Объём памяти"]);
        assert!(card_matches(&parse_query("ОБЪЕМ"), "", &card));
        assert!(card_matches(&parse_query("ОБЪЁМ"), "", &card));
        assert!(card_matches(
            &parse_query("учёт память"),
            "Учет",
            &terms(&["Память"])
        ));
        assert!(!card_matches(&parse_query("объем диска"), "", &card));
    }

    #[test]
    fn turkish_dotted_capital_i_matches_a_plain_i() {
        let card = terms(&["Ayrıcalıklı hizmet", "İşlem önceliklerini değiştirir."]);
        assert!(card_matches(&parse_query("izin"), "İzinler", &card));
        assert!(card_matches(&parse_query("işlem"), "İzinler", &card));
        assert!(card_matches(&parse_query("AYRICALIKLI"), "İzinler", &card));
    }
}
