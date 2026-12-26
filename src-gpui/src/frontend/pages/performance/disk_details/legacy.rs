//! ATA/SCSI health cards and raw attributes, with model-specific SSD readings.
use super::*;

/// What a figure of the summary counts.
#[derive(Clone, Copy)]
enum Counts {
    Bytes,
    Hours,
    Times,
}

impl Desktop {
    pub(super) fn disk_legacy_health(
        &self,
        disk: &argus_core::hardware::DiskStats,
        details: &DiskDetails,
        health: &SmartHealth,
        read_at: Option<String>,
        width: f32,
        hint: Option<AnyElement>,
    ) -> AnyElement {
        let summary = details.ata_health.as_ref();
        let (status, reasons) = assess_legacy(health, summary);
        let p = self.nav.palette;
        let color = match status {
            "bad" => Condition::Bad.color(p),
            "caution" => Condition::Caution.color(p),
            "good" => Condition::Good.color(p),
            _ => p.muted,
        };
        let temperature = disk
            .temperature
            .map(f64::from)
            .filter(|value| *value != 0.)
            .or_else(|| health.temperature_celsius.map(f64::from))
            .or_else(|| {
                summary
                    .and_then(|summary| summary.temperature_celsius)
                    .map(f64::from)
            });
        let state = self
            .sensor_reading(
                label("common.status"),
                label(&format!("performance.disk.status.{status}")),
                "",
            )
            .text_color(color)
            .into_any_element();
        let state = if let Some(life) = summary.and_then(|summary| summary.remaining_life_percent) {
            self.disk_tile(
                state,
                self.disk_meter(f64::from(life) / 100., None, color),
                Some(tr!("performance.disk.lifeLeft", percent = life)),
                None,
            )
        } else {
            state
        };
        let mut readings = vec![
            state,
            self.sensor_reading(
                label("common.resource.temperature"),
                temperature
                    .map(|v| v.round().to_string())
                    .unwrap_or_else(missing),
                "°C",
            )
            .into_any_element(),
        ];
        if let Some(spare) = summary.and_then(|summary| summary.available_spare_percent) {
            let threshold = summary.and_then(|summary| summary.spare_threshold_percent);
            readings.push(
                self.disk_tile(
                    self.sensor_reading(label("performance.disk.spare"), spare.to_string(), "%")
                        .into_any_element(),
                    self.disk_meter(
                        f64::from(spare) / 100.,
                        threshold.map(|value| f64::from(value) / 100.),
                        if threshold.is_some_and(|threshold| spare < threshold) {
                            p.danger
                        } else {
                            Condition::Good.color(p)
                        },
                    ),
                    threshold.map(|value| tr!("performance.disk.spareThreshold", percent = value)),
                    None,
                ),
            );
        }
        let columns = ((width + TILE_GAP) / (TILE_MIN + TILE_GAP))
            .floor()
            .max(1.)
            .min(readings.len() as f32) as u16;
        let mut body = div().flex().flex_col().gap(px(12.)).child(
            div()
                .grid()
                .grid_cols(columns)
                .gap_x(px(TILE_GAP))
                .gap_y(px(18.))
                .children(readings),
        );
        if !reasons.is_empty() {
            body = body.child(div().text_color(color).child(reason_list(&reasons)));
        }
        if let Some(summary) = summary {
            let rotational = summary.rotational;
            let fields = if rotational {
                vec![
                    (summary.power_on_hours, "powerOnHours", Counts::Hours),
                    (summary.power_cycles, "powerCycles", Counts::Times),
                    (summary.start_stop_count, "ata.startStop", Counts::Times),
                    (summary.load_cycle_count, "ata.loadCycles", Counts::Times),
                    (
                        summary.reallocated_sectors,
                        "ata.reallocated",
                        Counts::Times,
                    ),
                    (summary.pending_sectors, "ata.pending", Counts::Times),
                    (
                        summary.offline_uncorrectable,
                        "ata.offlineUncorrectable",
                        Counts::Times,
                    ),
                    (summary.interface_crc_errors, "ata.crc", Counts::Times),
                    (summary.host_read_bytes, "totalRead", Counts::Bytes),
                    (summary.host_written_bytes, "totalWritten", Counts::Bytes),
                ]
            } else {
                vec![
                    (summary.host_read_bytes, "totalRead", Counts::Bytes),
                    (summary.host_written_bytes, "totalWritten", Counts::Bytes),
                    (summary.power_on_hours, "powerOnHours", Counts::Hours),
                    (summary.power_cycles, "powerCycles", Counts::Times),
                    (summary.unsafe_shutdowns, "unsafeShutdowns", Counts::Times),
                    (
                        summary.uncorrectable_errors,
                        "uncorrectableErrors",
                        Counts::Times,
                    ),
                ]
            };
            let readings = fields
                .into_iter()
                .filter(|(figure, _, _)| !rotational || figure.is_some())
                .map(|(figure, title, counts)| {
                    let count = || grouped_known(figure.map(|figure| figure.0));
                    let (value, unit) = match counts {
                        Counts::Bytes => split(
                            figure
                                .map(|figure| fmt_capacity(counter(figure)))
                                .unwrap_or_else(missing),
                        ),
                        Counts::Hours => (count(), Some(label("performance.disk.unit.hours"))),
                        Counts::Times => (count(), None),
                    };
                    self.sensor_reading(
                        label(&format!("performance.disk.{title}")),
                        value,
                        unit.as_deref().unwrap_or(""),
                    )
                    .into_any_element()
                })
                .collect();
            body = body.child(
                div()
                    .pt(px(16.))
                    .border_t_1()
                    .border_color(p.stroke)
                    .child(self.reading_grid(readings, width)),
            );
        }
        // Where the figures of a supported model would be.
        body = body.children(hint);
        if let Some(asc) = health.scsi_asc.filter(|asc| *asc != 0) {
            body = body.child(div().text_color(p.danger).child(tr!(
                "performance.disk.scsi.sense",
                asc = format!("{asc:02X}"),
                ascq = format!("{:02X}", health.scsi_ascq.unwrap_or(0))
            )));
        }
        if let Some(limit) = health.temperature_limit_celsius.map(f64::from) {
            body = body.child(
                div()
                    .text_color(p.muted)
                    .child(tr!("performance.disk.warningAt", value = limit.round())),
            );
        }
        if let Some(status) = details.queries.iter().find(|status| {
            status.query == DiskQuery::Service && status.state != DiskQueryState::Ready
        }) {
            body = body.child(self.disk_note(
                label(&format!(
                    "performance.disk.healthMissing.{}",
                    status.state.as_str()
                )),
                Some(status),
            ));
        }
        self.card(
            label("performance.disk.health"),
            Some(source(health.source)),
            read_at,
            status == "bad",
            body,
        )
    }

    /// The raw attributes as a table, split into several side by side where
    /// they fit, and the SCSI log counters.
    pub(super) fn disk_legacy_attributes(
        &self,
        details: &DiskDetails,
        health: &SmartHealth,
        width: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let p = self.nav.palette;
        let mut cards = Vec::new();
        let attributes = &health.attributes;
        if !attributes.is_empty() {
            let size = theme::font(12.);
            let name_head = label("performance.disk.column.attribute");
            let heads = ["current", "worst", "threshold", "raw"]
                .map(|column| label(&format!("performance.disk.column.{column}")));
            let rows = attributes
                .iter()
                .map(|attribute| {
                    let id = attribute.id;
                    (
                        format!("{id:02X}  {}", ata_name(id, details.ata_health.as_ref())),
                        [
                            grouped(attribute.current),
                            grouped(attribute.worst),
                            grouped_known(attribute.threshold),
                            raw_bytes(&attribute.raw, self.perf.disk_raw_hex),
                        ],
                        attribute.failing,
                    )
                })
                .collect::<Vec<_>>();
            let plain = FontWeight::NORMAL;
            let names = rows.iter().map(|(name, ..)| name.as_str());
            let name = widest(names.chain([name_head.as_str()]), size, plain, window, cx);
            let cells: [f32; 4] = std::array::from_fn(|index| {
                let column = rows.iter().map(|(_, cells, _)| cells[index].as_str());
                widest(
                    column.chain([heads[index].as_str()]),
                    size,
                    plain,
                    window,
                    cx,
                )
            });
            let most = (rows.len() / SPLIT_ROWS).clamp(1, SPLIT_TABLES);
            let sheet = Sheet::fit(width, name, &cells, most);
            let cell = |text: &str| div().child(text.to_owned()).into_any_element();
            let tables = rows
                .chunks(rows.len().div_ceil(sheet.tables))
                .map(|rows| {
                    let head = self
                        .table_row(
                            &sheet,
                            cell(&name_head),
                            heads.iter().map(|head| cell(head)).collect(),
                            false,
                        )
                        .text_color(p.muted)
                        .pt(px(0.));
                    self.table_lane(&sheet)
                        .child(head)
                        .children(rows.iter().map(|(name, figures, failing)| {
                            self.table_row(
                                &sheet,
                                cell(name),
                                figures.iter().map(|figure| cell(figure)).collect(),
                                true,
                            )
                            .when(*failing, |d| d.text_color(p.danger))
                        }))
                })
                .collect();
            let body = self.table_lanes(tables).text_size(size);
            cards.push(self.card_with_control(
                label("performance.disk.smart"),
                Some(source(health.source)),
                self.disk_raw_switch(cx),
                body,
            ));
        }
        let counters = &health.counters;
        if !counters.is_empty() {
            let rows = counters
                .iter()
                .map(|logged| {
                    let operation = label(if logged.write {
                        "performance.disk.scsi.write"
                    } else {
                        "performance.disk.scsi.read"
                    });
                    let key = match logged.parameter {
                        0 => "fast",
                        1 => "delayed",
                        2 => "retry",
                        3 => "corrected",
                        4 => "corrections",
                        5 => "processedBytes",
                        _ => "uncorrected",
                    };
                    (
                        format!(
                            "{operation} · {}",
                            label(&format!("performance.disk.scsi.{key}"))
                        ),
                        div().child(grouped(logged.value)).into_any_element(),
                    )
                })
                .collect();
            cards.push(self.card(
                label("performance.disk.scsi.counters"),
                Some(source(health.source)),
                None,
                false,
                self.info_list(rows),
            ));
        }
        cards
    }
}
