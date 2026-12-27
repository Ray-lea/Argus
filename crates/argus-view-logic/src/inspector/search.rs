//! Search the displayed snapshot only. Row numbers always refer to the original report.
use crate::search_fold::{contains, fold};
use argus_core::inspector::{Entry, Report};
use std::collections::BTreeMap;
use std::ops::Range;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    pub query: String,
    pub object_type: Option<String>,
    pub exact: bool,
    pub case_sensitive: bool,
}

impl Filter {
    pub fn rows(&self, report: &Report) -> Vec<usize> {
        let query = self.query.trim();
        let needle = if self.case_sensitive {
            query.to_owned()
        } else {
            fold(query)
        };
        let matches = |text: &str| {
            let compare = |text: &str| {
                if self.exact {
                    text == needle
                } else {
                    text.contains(&needle)
                }
            };
            if self.case_sensitive {
                compare(text)
            } else if self.exact {
                fold(text) == needle
            } else {
                contains(text, &needle)
            }
        };
        report
            .entries
            .iter()
            .enumerate()
            .filter_map(|(i, entry)| {
                if let Some(kind) = &self.object_type
                    && !matches!(entry, Entry::Handle { object_type: Some(t), .. } if t == kind)
                {
                    return None;
                }
                (needle.is_empty() || super::cells(entry).iter().any(|s| s != "—" && matches(s)))
                    .then_some(i)
            })
            .collect()
    }

    /// Map folded matches back to the original UTF-8 offsets for the visible cells.
    pub fn highlights(&self, text: &str) -> Vec<Range<usize>> {
        let needle = self.query.trim();
        if needle.is_empty() || text == "—" {
            return Vec::new();
        }
        let (haystack, query) = if self.case_sensitive {
            (text.to_owned(), needle.to_owned())
        } else {
            (fold(text), fold(needle))
        };
        if self.exact && haystack != query {
            return Vec::new();
        }
        let mut ranges = haystack
            .match_indices(&query)
            .map(|(start, _)| start..start + query.len())
            .collect::<Vec<_>>();
        if !ranges.is_empty() && !self.case_sensitive && !text.is_ascii() {
            let mut offsets = vec![0; haystack.len() + 1];
            let mut pos = 0;
            for (start, ch) in text.char_indices() {
                let len = match ch {
                    'İ' | 'ı' => 1,
                    _ => ch.to_lowercase().map(char::len_utf8).sum(),
                };
                offsets[pos..pos + len].fill(start);
                pos += len;
            }
            offsets[pos] = text.len();
            for range in &mut ranges {
                *range = offsets[range.start]..offsets[range.end];
            }
        }
        ranges
    }
}

/// Numeric input identifies a PID exclusively; names may contain those digits too.
pub fn matches_process(name: &str, pid: u32, query: &str) -> bool {
    let query = query.trim();
    if query.is_empty() {
        return true;
    }
    if query.bytes().all(|c| c.is_ascii_digit()) {
        return query.parse::<u32>() == Ok(pid);
    }
    contains(name, &fold(query))
}

pub fn types(report: &Report) -> Vec<(String, usize)> {
    let mut counts = BTreeMap::new();
    for entry in &report.entries {
        if let Entry::Handle {
            object_type: Some(kind),
            ..
        } = entry
        {
            *counts.entry(kind.as_str()).or_insert(0) += 1;
        }
    }
    counts.into_iter().map(|(k, n)| (k.to_owned(), n)).collect()
}

/// A fresh report must still contain the same row, not just a reused number.
pub fn locate(rows: &[usize], report: &Report, original: &Entry) -> Option<usize> {
    rows.iter().position(|&i| {
        std::mem::discriminant(&report.entries[i]) == std::mem::discriminant(original)
            && super::cells(&report.entries[i]) == super::cells(original)
    })
}

#[cfg(test)]
mod tests {
    use super::{Filter, locate, matches_process, types};
    use argus_core::inspector::{Entry, Report};

    fn report() -> Report {
        Report {
            entries: vec![
                Entry::Handle {
                    value: 64,
                    object_type: Some("Event".into()),
                    name: Some("ContosoReady".into()),
                    access: 1,
                },
                Entry::Handle {
                    value: 68,
                    object_type: None,
                    name: None,
                    access: 2,
                },
                Entry::Handle {
                    value: 72,
                    object_type: Some("Event".into()),
                    name: Some("Δelta".into()),
                    access: 3,
                },
            ],
            incomplete: true,
            ..Default::default()
        }
    }

    #[test]
    fn process_scope_and_unicode_offsets() {
        assert!(matches_process("Contoso.exe", 23, "23"));
        assert!(!matches_process("Contoso23.exe", 123, "23"));
        assert!(matches_process("Contoso23.exe", 123, "OSO"));
        assert!(!matches_process("Contoso.exe", 123, "99999999999999999999"));
        let text = "中文İzinler/ıZİN";
        let filter = Filter {
            query: "izin".into(),
            ..Default::default()
        };
        assert_eq!(
            filter
                .highlights(text)
                .into_iter()
                .map(|range| &text[range])
                .collect::<Vec<_>>(),
            ["İzin", "ıZİN"]
        );
    }

    #[test]
    fn filter_intersects_type_and_text_without_changing_source_indices() {
        let report = report();
        let mut filter = Filter::default();
        assert_eq!(types(&report), [("Event".into(), 2)]);
        assert_eq!(filter.rows(&report), [0, 1, 2]);
        filter.query = " 0x44 ".into();
        assert_eq!(filter.rows(&report), [1]);
        filter.object_type = Some("Event".into());
        assert!(filter.rows(&report).is_empty());
        filter.query = "δE".into();
        assert_eq!(filter.rows(&report), [2]);
        filter.exact = true;
        assert!(filter.rows(&report).is_empty());
        filter.query = "δelta".into();
        assert_eq!(filter.rows(&report), [2]);
        filter.case_sensitive = true;
        assert!(filter.rows(&report).is_empty());
    }

    #[test]
    fn module_file_thread_and_stale_navigation() {
        let mut report = report();
        let old = report.entries[0].clone();
        assert_eq!(locate(&[2, 0], &report, &old), Some(1));
        if let Entry::Handle { name, .. } = &mut report.entries[0] {
            *name = Some("Changed".into());
        }
        assert_eq!(locate(&[0], &report, &old), None);
        report.entries = vec![
            Entry::Module {
                base: 123,
                size: None,
                path: Some("工具.dll".into()),
            },
            Entry::File {
                value: 44,
                path: Some("Contoso.log".into()),
                access: None,
            },
            Entry::Thread {
                tid: 5678,
                start: 0,
                priority: 0,
                state: 2,
                wait_reason: 3,
                cpu_ms: 0,
                switches: 0,
            },
        ];
        for (i, query) in ["工具.DLL", "oso.lo", "5678"].into_iter().enumerate() {
            assert_eq!(
                Filter {
                    query: query.into(),
                    ..Default::default()
                }
                .rows(&report),
                [i]
            );
        }
    }
}
