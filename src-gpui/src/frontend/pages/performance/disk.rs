//! Disk performance overview view and disk title/medium helpers.
use super::super::super::*;
use super::{Device, HALF_MIN, fmt_capacity, missing};
use charts::{ChartHeight, Line, Look, MetricFormat, RateScale, Scale};

pub(super) fn disk_title(info: &argus_core::hardware::DiskInfo) -> String {
    if info.volumes.is_empty() {
        tr!("performance.disk.title", index = info.index)
    } else {
        tr!(
            "performance.disk.titleVolumes",
            index = info.index,
            volumes = info.volumes.join(" ")
        )
    }
}

/// A disk's medium and bus, e.g. "SSD (NVMe)".
pub(super) fn disk_kind(info: &argus_core::hardware::DiskInfo) -> String {
    let bus = match info.bus {
        "nvme" => "NVMe",
        "iscsi" => "iSCSI",
        "usb" => "USB",
        "sata" => "SATA",
        "ata" => "ATA",
        "scsi" => "SCSI",
        "sas" => "SAS",
        "raid" => "RAID",
        _ => "",
    };
    let media = match info.ssd {
        Some(true) => "SSD".into(),
        Some(false) => "HDD".into(),
        None if info.removable => label("performance.disk.removableMedia"),
        // Match Task Manager's default presentation; iSCSI often reports no media kind.
        None if info.bus == "iscsi" => "HDD".into(),
        None => String::new(),
    };
    [
        media,
        if bus.is_empty() {
            String::new()
        } else {
            format!("({bus})")
        },
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join(" ")
}

#[cfg(test)]
mod tests {
    use super::disk_kind;
    use argus_core::hardware::DiskInfo;

    #[test]
    fn iscsi_bus_is_shown_without_changing_the_media_kind() {
        let mut disk = DiskInfo::default();
        disk.bus = "iscsi";
        disk.ssd = Some(true);

        assert_eq!(disk_kind(&disk), "SSD (iSCSI)");
        disk.ssd = None;
        assert_eq!(disk_kind(&disk), "HDD (iSCSI)");
    }
}

impl Desktop {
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
        if let Some(celsius) = disk.temperature.map(f64::from).filter(|v| *v != 0.) {
            stats.push(self.stat(
                label("common.resource.temperature"),
                format!("{}", celsius.round()),
                Some("°C".into()),
                None,
            ));
        }
        let plain = |value: String| div().child(value).into_any_element();
        let volumes = info.volumes.join(" ");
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
                plain(if volumes.is_empty() {
                    label("common.none")
                } else {
                    volumes
                }),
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
        vec![
            head,
            self.chart_view(
                "disk-active",
                &[Line::new(format!("{prefix}.active"), p.io)],
                Some(Scale::Fixed(100.)),
                ChartHeight::Fill,
                Look::boxed(label("performance.disk.activeTime"))
                    .top("100%")
                    .format(MetricFormat::RoundPercent)
                    .min_height(px(HALF_MIN)),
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
                        Look::boxed(label("performance.disk.transferRate"))
                            .format(MetricFormat::ByteRate)
                            .min_height(px(HALF_MIN))
                            .legend(vec![
                                (label("performance.disk.read"), false),
                                (label("performance.disk.write"), true),
                            ]),
                        cx,
                    ),
                )
                .into_any_element(),
            self.perf_stats(stats, rows, false, window),
        ]
    }
}
