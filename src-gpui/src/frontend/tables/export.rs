//! CSV snapshots of the rows and columns currently presented by a table.
use super::{
    CellKind, Desktop, Field, NativeTable, Page, Row, copied_cell, label, widgets::ToastKind,
};
use crate::frontend::file_picker::file_name_part;
use crate::platform::file_picker::Pick;
use gpui_kit::{App, Context, Window};
use std::{
    io::{self, BufWriter, Write},
    path::Path,
    sync::Arc,
};
use time::OffsetDateTime;

struct CsvTable {
    fields: Vec<Field>,
    rows: Arc<Vec<Row>>,
    bits: bool,
}

impl CsvTable {
    fn write_to(&self, out: &mut impl Write) -> io::Result<()> {
        out.write_all(b"\xef\xbb\xbf")?;
        write_record(
            out,
            self.fields.iter().map(|field| inert(field.label.clone())),
        )?;
        for row in self.rows.iter() {
            write_record(
                out,
                self.fields.iter().map(|field| {
                    // As copied: the protocol keeps its IPv6 tag ("TCPv6"), which
                    // the table shows as a separate mark.
                    let value = copied_cell(row, field, self.bits);
                    // Names, descriptions and command lines are external text.
                    if matches!(
                        field.kind,
                        CellKind::Name | CellKind::Text | CellKind::Mono | CellKind::ProcessText
                    ) {
                        inert(value)
                    } else {
                        value
                    }
                }),
            )?;
        }
        Ok(())
    }

    fn save(&self, path: &Path) -> io::Result<()> {
        let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
        {
            let mut out = BufWriter::new(file.as_file_mut());
            self.write_to(&mut out)?;
            out.flush()?;
        }
        file.persist(path)?;
        Ok(())
    }
}

/// Text a spreadsheet opens as text: one that would start a formula there gets
/// a leading apostrophe. For the headers too, which are interface text and
/// need not come from Argus's own catalogs.
fn inert(mut text: String) -> String {
    if text.starts_with(['\t', '\r', '\n']) || text.trim_start().starts_with(['=', '+', '-', '@']) {
        text.insert(0, '\'');
    }
    text
}

fn write_record(
    out: &mut impl Write,
    cells: impl Iterator<Item = impl AsRef<str>>,
) -> io::Result<()> {
    for (index, cell) in cells.enumerate() {
        if index > 0 {
            out.write_all(b",")?;
        }
        let cell = cell.as_ref();
        if cell.contains([',', '"', '\r', '\n']) {
            write!(out, "\"{}\"", cell.replace('"', "\"\""))?;
        } else {
            out.write_all(cell.as_bytes())?;
        }
    }
    out.write_all(b"\r\n")
}

fn suggested_name(page: Page, view: &str, rows: usize, now: OffsetDateTime) -> String {
    let mut name = label(&format!("shell.page.{page}"));
    if page == Page::Processes {
        name.push('-');
        name.push_str(&label(&format!("shell.viewMode.{view}.label")));
    }
    let name = file_name_part(&name);
    let count = file_name_part(&argus_core::tr!("shell.more.csvRows", count = rows));
    format!(
        "Argus-{name}-{}_{:02}-{:02}-{:02}-{count}.csv",
        now.date(),
        now.hour(),
        now.minute(),
        now.second()
    )
}

impl Desktop {
    pub(in crate::frontend) fn exportable_table<'a>(
        &'a self,
        cx: &'a App,
    ) -> Option<&'a NativeTable> {
        let table = self.table_chrome.table.as_ref()?.read(cx).delegate();
        (table.page == self.nav.page && !table.fields.is_empty()).then_some(table)
    }

    pub(in crate::frontend) fn export_table_csv(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(table) = self.exportable_table(cx) else {
            return;
        };
        let export = CsvTable {
            fields: table.fields.clone(),
            rows: table.rows.clone(),
            bits: table.bits,
        };
        let now = OffsetDateTime::now_local().unwrap_or_else(|_| OffsetDateTime::now_utc());
        let name = suggested_name(table.page, &table.scope.0, export.rows.len(), now);
        if self.options.fixture.is_some() {
            let mut bytes = Vec::new();
            export.write_to(&mut bytes).expect("write CSV to memory");
            let content = String::from_utf8(bytes).expect("CSV is UTF-8");
            self.trace.table_csv = Some(serde_json::json!({ "name": name, "content": content }));
            return;
        }
        let dialog = rfd::FileDialog::new()
            .add_filter(label("shell.more.csvFile"), &["csv"])
            .set_file_name(name);
        let Some(picker) = self.start_picker(window, cx, "csv", dialog, Pick::Save) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let Some(path) = picker.choose().await else {
                return;
            };
            if this.upgrade().is_none() {
                return;
            }
            let started = std::time::Instant::now();
            let result = cx
                .background_executor()
                .spawn(async move { export.save(&path) })
                .await;
            log::info!(
                "csv write returned; success={}; elapsed_ms={}",
                result.is_ok(),
                started.elapsed().as_millis()
            );
            drop(picker);
            let _ = this.update(cx, |this, cx| {
                let (kind, key) = match result {
                    Ok(()) => (ToastKind::Success, "shell.more.csvSaved"),
                    Err(_) => (ToastKind::Error, "shell.more.csvFailed"),
                };
                this.notify_toast(kind, label(key));
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{CellKind, CsvTable, Field, Page, Row, suggested_name};
    use crate::frontend::tables::Track;
    use argus_core::{connections::Connection, startup::StartupItem};
    use std::sync::Arc;

    #[test]
    fn resource_units_follow_the_exported_column_even_after_the_table_changes() {
        use crate::frontend::columns::ResourceScale;
        use argus_core::{ProcessRow, Snapshot};
        let snapshot = Arc::new(Snapshot {
            processes: vec![ProcessRow {
                private_ws: 256,
                disk_read: Some(100),
                net_sent: 125,
                cpu: 5.,
                gpu: 25.,
                ..Default::default()
            }],
            ..Default::default()
        });
        let fields = [
            ("cpu", CellKind::Percent, ResourceScale::BusyTime(4)),
            ("mem", CellKind::Memory, ResourceScale::Memory(1024)),
            (
                "disk",
                CellKind::Rate,
                ResourceScale::Disk {
                    active: Some(80.),
                    rate: 400.,
                },
            ),
            ("net", CellKind::NetworkRate, ResourceScale::Network(2000)),
            ("gpu", CellKind::Percent, ResourceScale::BusyTime(1)),
        ]
        .map(|(key, kind, scale)| Field {
            key,
            kind,
            scale: Some(scale),
            label: key.into(),
            track: Track::Fixed(100.),
            end: true,
        });
        let table = CsvTable {
            fields: fields.into(),
            rows: Arc::new(vec![Row::process_row(snapshot, 0, 0)]),
            bits: true,
        };
        let mut output = Vec::new();
        table.write_to(&mut output).unwrap();
        let csv = String::from_utf8(output).unwrap();
        assert_eq!(csv.lines().nth(1), Some("200 ms/s,25%,≈20%,≈50%,250 ms/s"));
    }

    #[test]
    fn filenames_use_local_time_and_distinguish_pages_views_and_row_counts() {
        crate::catalog::register();
        let now = time::OffsetDateTime::from_unix_timestamp(0)
            .unwrap()
            .to_offset(time::UtcOffset::from_hms(-8, 0, 0).unwrap());
        let name = |page, view, count| suggested_name(page, view, count, now);
        let list = name(Page::Processes, "list", 12);
        assert!(list.contains("1969-12-31_16-00-00"));
        assert!(list.ends_with(".csv"));
        assert!(!list.contains(['<', '>', ':', '"', '/', '\\', '|', '?', '*']));
        assert_ne!(list, name(Page::Processes, "tree", 12));
        assert_ne!(list, name(Page::Processes, "list", 0));
        assert_ne!(list, name(Page::Startup, "list", 12));
        assert_eq!(
            name(Page::Network, "apps", 12),
            name(Page::Network, "tree", 12)
        );
    }

    #[test]
    fn export_replaces_the_file_with_the_current_columns_and_rows() {
        let field = |key, kind| Field {
            key,
            kind,
            scale: None,
            label: key.to_owned(),
            track: Track::Fixed(80.),
            end: false,
        };
        let startup = |command: &str| {
            Arc::new(StartupItem {
                command: command.into(),
                ..Default::default()
            })
        };
        let mut table = CsvTable {
            fields: vec![
                field("command", CellKind::Mono),
                field("name", CellKind::Name),
            ],
            rows: Arc::new(vec![
                Row::startup(startup("a,\"b\"\r\nc"), "1".into(), "中文".into()),
                Row::startup(startup("\t=1+1"), "2".into(), " @test".into()),
            ]),
            bits: false,
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("table.csv");
        table.save(&path).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "\u{feff}command,name\r\n\"a,\"\"b\"\"\r\nc\",中文\r\n'\t=1+1,' @test\r\n"
        );
        table.rows = Arc::new(Vec::new());
        table.save(&path).unwrap();
        assert_eq!(
            std::fs::read_to_string(path).unwrap(),
            "\u{feff}command,name\r\n"
        );
    }

    #[test]
    fn headers_cannot_start_a_formula() {
        let field = |label: &str| Field {
            key: "name",
            kind: CellKind::Name,
            scale: None,
            label: label.into(),
            track: Track::Fixed(80.),
            end: false,
        };
        let table = CsvTable {
            fields: vec![field("=1+1"), field(" @a"), field("-b"), field("CPU")],
            rows: Arc::new(Vec::new()),
            bits: false,
        };
        let mut out = Vec::new();
        table.write_to(&mut out).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "\u{feff}'=1+1,' @a,'-b,CPU\r\n"
        );
    }

    #[test]
    fn exported_protocols_keep_the_ipv6_tag() {
        let conn = |protocol, ipv6| {
            Arc::new(Connection {
                protocol,
                ipv6,
                ..Default::default()
            })
        };
        let table = CsvTable {
            fields: vec![Field {
                key: "protocol",
                kind: CellKind::Protocol,
                scale: None,
                label: "protocol".into(),
                track: Track::Fixed(80.),
                end: false,
            }],
            rows: Arc::new(vec![
                Row::connection(conn("tcp", false), "1".into(), "a".into()),
                Row::connection(conn("tcp", true), "2".into(), "b".into()),
                Row::connection(conn("udp", true), "3".into(), "c".into()),
            ]),
            bits: false,
        };
        let mut out = Vec::new();
        table.write_to(&mut out).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "\u{feff}protocol\r\nTCP\r\nTCPv6\r\nUDPv6\r\n"
        );
    }
}

#[cfg(test)]
mod fuzz {
    use super::{inert, write_record};

    /// The cells of a record as RFC 4180 reads them.
    fn read_record(text: &str) -> Vec<String> {
        let (mut cells, mut cell, mut quoted) = (Vec::new(), String::new(), false);
        let mut chars = text
            .strip_suffix("\r\n")
            .expect("a whole record")
            .chars()
            .peekable();
        while let Some(c) = chars.next() {
            match c {
                '"' if quoted && chars.peek() == Some(&'"') => cell.extend(chars.next()),
                '"' => quoted = !quoted,
                ',' if !quoted => cells.push(std::mem::take(&mut cell)),
                _ => cell.push(c),
            }
        }
        assert!(!quoted, "a quote is left open");
        cells.push(cell);
        cells
    }

    /// Names, descriptions and command lines are what other programs say:
    /// none breaks the table apart or becomes a formula.
    #[test]
    fn fuzz_csv_records() {
        argus_fuzz::Fuzz::new(
            "host-csv-records",
            [
                "a\x1fb,\"c\"\r\nd\x1f=1+1",
                "\t=cmd|' /C calc'!A0\x1f -1\x1f\x1f\u{feff}@x",
            ],
        )
        .words(&[
            "\"", "\"\"", ",", "\r\n", "\n", "=", "@", "\x1f", "\u{3000}", "\u{a0}=",
        ])
        .run(|input| {
            let text = String::from_utf8_lossy(input);
            let cells: Vec<String> = text.split('\x1f').map(|cell| inert(cell.into())).collect();
            for cell in &cells {
                assert!(
                    !cell.trim_start().starts_with(['=', '+', '-', '@']),
                    "{cell:?}"
                );
            }
            let mut out = Vec::new();
            write_record(&mut out, cells.iter()).unwrap();
            assert_eq!(read_record(std::str::from_utf8(&out).unwrap()), cells);
        });
    }
}
