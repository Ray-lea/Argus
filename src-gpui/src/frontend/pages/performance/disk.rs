//! Disk performance overview view and disk title/medium helpers.
use super::super::super::*;
use super::{Device, HALF_MIN, fmt_capacity, missing};
use argus_view_logic::disk_health_sheet::disk_kind;
use argus_view_logic::monitor_projection::recent_disk_temperature;
use charts::{ChartHeight, Line, Look, MetricFormat, RateScale, Scale};

/// A disk by its number and drive letters, or the folder its first volume is
/// mounted in when none has a letter.
pub(super) fn disk_title(info: &argus_core::hardware::DiskInfo) -> String {
    let volumes = if info.volumes.is_empty() {
        info.folders.first().cloned().unwrap_or_default()
    } else {
        info.volumes.join(" ")
    };
    if volumes.is_empty() {
        tr!("performance.disk.title", index = info.index)
    } else {
        tr!(
            "performance.disk.titleVolumes",
            index = info.index,
            volumes = volumes
        )
    }
}

/// The drive letters, and under them a line for each volume that is only
/// mounted in a folder.
pub(super) fn disk_volumes(letters: &[String], folders: &[String]) -> AnyElement {
    if letters.is_empty() && folders.is_empty() {
        return div().child(label("common.none")).into_any_element();
    }
    div()
        .flex()
        .flex_col()
        .when(!letters.is_empty(), |list| {
            list.child(div().child(letters.join(" ")))
        })
        .children(folders.iter().map(|folder| div().child(folder.clone())))
        .into_any_element()
}

impl Desktop {
    /// The sampled temperature, or the one its details gave within the last
    /// minute: some drives answer only the latter, which is not asked of a
    /// drive unless its page is opened.
    pub(super) fn disk_temperature(&self, disk: &argus_core::hardware::DiskStats) -> Option<f32> {
        recent_disk_temperature(
            disk.temperature,
            disk.info.index,
            self.snapshot.as_deref()?.timestamp,
            Some(&self.held.disk_details),
        )
    }

    pub(super) fn disk_view(
        &self,
        device: &Device,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let p = self.nav.palette;
        let Some(disk) = self
            .snapshot
            .as_deref()
            .and_then(|snap| snap.hardware.disks.get(device.index))
        else {
            return Vec::new();
        };
        let info = &disk.info;
        let details = self.perf.disk_page == DevicePage::Details;
        let pages = self.segments(
            "disk-page",
            DevicePage::ALL
                .iter()
                .map(|&page| {
                    (
                        label(&format!("performance.disk.page.{page}")),
                        None,
                        FrontendAction::Preference("diskPage".into(), json!(page)),
                        self.perf.disk_page == page,
                    )
                })
                .collect(),
            cx,
        );
        let controls = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(pages)
            .when_some(details.then_some(u64::from(info.index)), |d, index| {
                d.child(self.disk_refresh_button(index, cx))
            })
            .into_any_element();
        let head = self.perf_head(
            device.title.clone(),
            Some(device.model.clone()),
            Some(controls),
        );
        if details {
            return vec![head, self.disk_details(device, window, cx)];
        }
        let counter_volumes = disk.performance_volumes.as_deref().unwrap_or(&[]);
        let volume_note = (!counter_volumes.is_empty()).then(|| {
            let volumes = counter_volumes.join(&label("common.listSeparator"));
            if counter_volumes.len() == 1 {
                tr!("performance.disk.volumeCounters", volumes = volumes)
            } else {
                tr!("performance.disk.volumeCountersMultiple", volumes = volumes)
            }
        });
        let head = div()
            .flex()
            .flex_col()
            .child(head)
            .when(
                disk.active.is_none()
                    && disk.read.is_none()
                    && disk.write.is_none()
                    && disk.response_ms.is_none(),
                |d| {
                    d.child(
                        div()
                            .mt(px(6.))
                            .text_size(theme::font(12.))
                            .text_color(p.muted)
                            .child(label("performance.disk.performanceUnavailable")),
                    )
                },
            )
            .when_some(volume_note, |d, note| {
                d.child(
                    div()
                        .mt(px(6.))
                        .text_size(theme::font(12.))
                        .text_color(p.muted)
                        .child(note),
                )
            })
            .into_any_element();
        let prefix = format!("hardware.disks.{}", device.index);
        let mut stats = vec![
            self.stat(
                label("performance.disk.activeTime"),
                disk.active
                    .map(f64::from)
                    .map(|v| format!("{}", v.round()))
                    .unwrap_or_else(missing),
                disk.active.is_some().then(|| "%".into()),
                None,
            ),
            self.stat(
                label("performance.disk.responseTime"),
                disk.response_ms
                    .map(f64::from)
                    .map(|v| crate::regional::number!("{v:.1}"))
                    .unwrap_or_else(missing),
                disk.response_ms
                    .is_some()
                    .then(|| label("performance.disk.ms")),
                None,
            ),
            self.stat_parts(
                label("performance.disk.readSpeed"),
                disk.read
                    .map(|v| charts::byte_rate(v as f64))
                    .unwrap_or_else(missing),
            ),
            self.stat_parts(
                label("performance.disk.writeSpeed"),
                disk.write
                    .map(|v| charts::byte_rate(v as f64))
                    .unwrap_or_else(missing),
            ),
        ];
        if let Some(celsius) = self.disk_temperature(disk).map(f64::from) {
            stats.push(self.stat(
                label("common.resource.temperature"),
                format!("{}", celsius.round()),
                Some("°C".into()),
                None,
            ));
        }
        let plain = |value: String| div().child(value).into_any_element();
        let kind = disk_kind(info);
        let mut rows = vec![
            (
                label("performance.disk.capacity"),
                plain(if info.size > 0 {
                    fmt_capacity(info.size as f64)
                } else {
                    missing()
                }),
            ),
            (
                label("performance.disk.type"),
                plain(if kind.is_empty() { missing() } else { kind }),
            ),
            (
                label("performance.disk.volumes"),
                disk_volumes(&info.volumes, &info.folders),
            ),
        ];
        if info.removable {
            rows.push((
                label("performance.disk.removable"),
                plain(label("performance.disk.yes")),
            ));
        }
        if let Some(warning) = disk.temperature_warning.map(f64::from).filter(|v| *v > 0.) {
            rows.push((
                label("performance.disk.warningTemperature"),
                plain(format!("{warning} °C")),
            ));
        }
        let disk_unit =
            argus_view_logic::unit_history::PerformanceUnit::Disk(device.stable.clone());
        let active_look = self.unit_chart_look(
            "disk-active",
            disk_unit.clone(),
            Look::boxed(label("performance.disk.activeTime"))
                .top("100%")
                .format(MetricFormat::RoundPercent)
                .min_height(px(HALF_MIN)),
            false,
            cx,
        );
        let rate_look = self.unit_chart_look(
            "disk-rate",
            disk_unit.clone(),
            Look::boxed(label("performance.disk.transferRate"))
                .format(MetricFormat::ByteRate)
                .min_height(px(HALF_MIN))
                .legend(vec![
                    (label("performance.disk.read"), false),
                    (label("performance.disk.write"), true),
                ]),
            false,
            cx,
        );
        vec![
            head,
            self.chart_view(
                "disk-active",
                &[Line::new(format!("{prefix}.active"), p.io)],
                Some(Scale::Fixed(100.)),
                ChartHeight::Fill,
                active_look,
                cx,
            ),
            div()
                .mt(px(18.))
                .flex_1()
                .flex()
                .flex_col()
                .child(
                    self.chart_view(
                        "disk-rate",
                        &[
                            Line::new(format!("{prefix}.read"), p.io)
                                .label(label("performance.disk.read")),
                            Line::new(format!("{prefix}.write"), p.io)
                                .dashed()
                                .label(label("performance.disk.write")),
                        ],
                        Some(Scale::Rate(RateScale::Disk)),
                        ChartHeight::Fill,
                        rate_look,
                        cx,
                    ),
                )
                .into_any_element(),
            self.perf_stats(stats, rows, false, window),
            self.unit_process_panel(disk_unit, device.title.clone(), p.io, None, window, cx),
        ]
    }
}
