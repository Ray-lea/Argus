//! The disk details page: health, device information and protocol-specific SMART
//! log as cards, read once each time the page opens (`hardware::disk_details`).
//! After a session that ended with a read pending, the page waits to be asked
//! instead (`disk_reads`).
use super::*;
use argus_core::hardware::disk_details::{
    DiskCounter, DiskDetails, DiskQuery, DiskQueryState, DiskQueryStatus, NvmeHealth, SmartHealth,
    UsbSpeed,
};
use argus_view_logic::disk_health_sheet::{
    Arrangement, Attribute, CELL_GAP, Condition, GROUP_GAP, IdentityText, SPLIT_ROWS, SPLIT_TABLES,
    Sheet, arrange, assess, assess_legacy, ata_name, ata_standard, attributes, band_rows, counter,
    grouped, grouped_known, identity_text, interface, link, missing, raw_bytes, reason_list,
    sata_link, sector, source, temperature_condition, time_of_day, udma_link, usb_link,
};
use widgets::ButtonExt as _;
mod legacy;

/// Tiles under the health card's title: three a row where each gets this
/// much, else one a row (two would leave the third alone).
const TILE_MIN: f32 = 170.;
const TILE_GAP: f32 = 24.;
/// The group of a table row, for the band under the pointer.
const ROW_GROUP: &str = "disk-table-row";
/// How long a first read may take before the page says it is reading.
const QUIET_WAIT: Duration = Duration::from_millis(400);
/// The notice in place of a withheld read: its button (the control's name,
/// and where tests reach it) and the button's height, its icon, and how wide
/// its text runs.
const HELD_READ: &str = "disk-details-read";
const HELD_ACTION: f32 = 32.;
const HELD_ICON: f32 = 14.;
const HELD_ICON_GAP: f32 = 8.;
const HELD_TEXT: f32 = 680.;

trait ConditionExt {
    fn color(self, palette: Palette) -> Hsla;
}

impl ConditionExt for Condition {
    fn color(self, palette: Palette) -> Hsla {
        match self {
            Self::Good => palette.network,
            Self::Caution => palette.io,
            Self::Bad => palette.danger,
        }
    }
}

/// The answer a disk's details are asked for as, by PhysicalDrive number.
fn key(index: u64) -> Answer {
    Answer::DiskDetails(index)
}

/// The widest of `texts` as one line of interface text, with a pixel to
/// spare: a column this wide holds each of them unwrapped.
fn widest<'a>(
    texts: impl IntoIterator<Item = &'a str>,
    size: Pixels,
    weight: FontWeight,
    window: &Window,
    cx: &App,
) -> f32 {
    Sheet::widest(texts, |text| {
        let run = theme::text_run(text, weight, cx);
        let line = window.text_system().layout_line(text, size, &[run], None);
        f32::from(line.width)
    })
}

impl Desktop {
    /// Reads a disk's details once, on a worker; the answer replaces the last.
    pub(in crate::frontend) fn read_disk_details(
        &mut self,
        index: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Its page waits from now, unless it is waiting for a read already.
        if !self.reading_disk_details(index)
            && let Some(open) = &mut self.perf.disk_details_open
            && open.disk == index
        {
            let asked = Instant::now();
            open.asked = asked;
            // Past the quiet wait the page says that it is reading: drawn
            // then, rather than with whichever sample comes next.
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(QUIET_WAIT).await;
                let _ = this.update(cx, |this, cx| {
                    let waiting = this
                        .perf
                        .disk_details_open
                        .is_some_and(|open| open.disk == index && open.asked == asked);
                    if waiting && this.reading_disk_details(index) {
                        if this.has_region(regions::RegionKind::Page) {
                            this.refresh_region(regions::RegionKind::Page, cx);
                        } else {
                            cx.notify();
                        }
                    }
                });
            })
            .detach();
        }
        self.request(
            crate::app_command::AppCommand::DiskDetails {
                index: index as u32,
            },
            Some(key(index)),
            crate::app_command::RequestMeta::default(),
            window,
            cx,
        );
    }
    /// Whether a read of the disk's details is in flight.
    fn reading_disk_details(&self, index: u64) -> bool {
        self.awaits(&key(index))
    }
    /// Whether details pages wait for a request instead of reading when they
    /// open: the last session ended with a read pending (`disk_reads`). A
    /// fixture reads nothing; a test sets `diskReadsHeld` to see the page so.
    fn disk_reads_held(&self) -> bool {
        if self.options.fixture.is_some() {
            self.trace.disk_reads_held
        } else {
            crate::disk_reads::held()
        }
    }
    /// Reads the shown disk's details each time its details page opens:
    /// another disk, the overview and back, or the performance page again.
    /// Where reads are held, the page offers the read instead.
    pub(super) fn open_disk_details(
        &mut self,
        device: Option<&Device>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let index = device
            .filter(|device| device.kind == "disk" && self.perf.disk_page == DevicePage::Details)
            .and_then(|device| {
                self.snapshot
                    .as_deref()
                    .and_then(|snap| snap.hardware.disks.get(device.index))
                    .map(|disk| u64::from(disk.info.index))
            });
        let open = index.map(|index| (index, self.nav.page_epoch));
        if open
            == self
                .perf
                .disk_details_open
                .map(|open| (open.disk, open.epoch))
        {
            return;
        }
        // Asked once for each opening: a page that says why it did not read
        // keeps saying so until it is left, also once reads run again.
        let held = index.is_some() && self.disk_reads_held();
        self.perf.disk_details_open = open.map(|(disk, epoch)| DiskDetailsOpen {
            disk,
            epoch,
            asked: Instant::now(),
            held,
        });
        if let Some(index) = index
            && !held
        {
            self.read_disk_details(index, window, cx);
        }
    }
    /// The open details page, as tests see it (`inspectLayout`).
    pub(super) fn disk_details_test_state(&self) -> Value {
        json!(
            self.perf
                .disk_details_open
                .map(|open| json!({"disk": open.disk, "held": open.held}))
        )
    }
    /// The SMART attributes card's choice of how raw values read: decimal (the
    /// default) or hexadecimal, for every disk.
    fn disk_raw_switch(&self, cx: &Context<Self>) -> AnyElement {
        self.segments(
            "disk-raw-radix",
            [("rawDecimal", false), ("rawHex", true)]
                .into_iter()
                .map(|(key, hex)| {
                    (
                        label(&format!("performance.disk.{key}")),
                        None,
                        FrontendAction::Preference(DISK_RAW_HEX.into(), json!(hex)),
                        self.perf.disk_raw_hex == hex,
                    )
                })
                .collect(),
            cx,
        )
    }
    /// The head's button reading the details again.
    pub(super) fn disk_refresh_button(&self, index: u64, cx: &mut Context<Self>) -> AnyElement {
        self.btn_small(
            "disk-details-refresh",
            "",
            Some("RefreshIcon"),
            widgets::Tone::Ghost,
        )
        .accessibility_label(label("performance.disk.refresh"))
        .tooltip(|window, cx| widgets::tooltip(label("performance.disk.refresh"), window, cx))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.act(FrontendAction::RefreshDiskDetails(index), window, cx)
        }))
        .into_any_element()
    }
    pub(super) fn disk_details(
        &self,
        device: &Device,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(disk) = self
            .snapshot
            .as_deref()
            .and_then(|snap| snap.hardware.disks.get(device.index))
        else {
            return div().into_any_element();
        };
        let index = u64::from(disk.info.index);
        let Some(details) = self.held.disk_details.get(&index) else {
            return self.disk_details_waiting(index, cx);
        };
        let mut read_at = Some(tr!(
            "performance.disk.readAt",
            time = time_of_day(details.queried_at)
        ));
        let failure = |query: DiskQuery| {
            details
                .queries
                .iter()
                .find(|status| status.query == query)
                .filter(|status| status.state != DiskQueryState::Ready)
        };
        if let Some(status) = failure(DiskQuery::Open) {
            return self.card(
                label("performance.disk.device"),
                None,
                read_at,
                false,
                self.disk_note(label("performance.disk.openFailed"), Some(status)),
            );
        }
        // The card's content box: its padding and border.
        let width = (self.detail_width(window) - 34.).max(160.);
        let mut cards = Vec::new();
        let hint = self.support_hint(hardware_support::SupportScope::Disk(disk.info.index), cx);
        if let Some(health) = &details.nvme_health {
            cards.push(self.disk_health(disk, details, health, read_at.take(), width));
        } else if let Some(health) = &details.smart_health {
            cards.push(self.disk_legacy_health(disk, details, health, read_at.take(), width, hint));
        } else if let Some(hint) = hint {
            cards.push(self.card(
                label("performance.disk.health"),
                None,
                read_at.take(),
                false,
                hint,
            ));
        } else {
            let nvme = details
                .identity
                .as_ref()
                .is_some_and(|identity| identity.bus == "nvme");
            let status = if nvme {
                failure(DiskQuery::NvmeHealth)
            } else {
                failure(DiskQuery::Service)
                    .or_else(|| failure(DiskQuery::SmartAccess))
                    .or_else(|| failure(DiskQuery::UsbBridgeIdentity))
                    .or_else(|| failure(DiskQuery::AtaAttributes))
                    .or_else(|| failure(DiskQuery::ScsiHealth))
                    .or_else(|| failure(DiskQuery::FailurePrediction))
            };
            let smart_enabled = details
                .ata_identity
                .as_ref()
                .and_then(|identity| identity.smart_enabled);
            let state = match status {
                _ if smart_enabled == Some(false) => "smartDisabled",
                Some(status) => status.state.as_str(),
                None => "unsupported",
            };
            // Nothing about the disk is at fault where its driver is not asked.
            let message = match details.unasked_driver() {
                Some(driver) if state == "unsupported" => {
                    tr!("performance.disk.vendorDriver", driver = driver)
                }
                _ => label(&format!("performance.disk.healthMissing.{state}")),
            };
            cards.push(self.card(
                label("performance.disk.health"),
                None,
                read_at.take(),
                false,
                self.disk_note(message, status),
            ));
        }
        cards.push(self.disk_device(details, index, width, window, cx));
        if let Some(health) = &details.nvme_health {
            let body = self.disk_attributes(health, width, window, cx);
            let source = if health.scope == "bridge" {
                "performance.disk.smartSourceBridge"
            } else {
                "performance.disk.smartSource"
            };
            cards.push(self.card_with_control(
                label("performance.disk.smart"),
                Some(label(source)),
                self.disk_raw_switch(cx),
                body,
            ));
        } else if let Some(health) = &details.smart_health {
            cards.extend(self.disk_legacy_attributes(details, health, width, window, cx));
        }
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .children(cards)
            .into_any_element()
    }
    /// Before the first answer: nothing for a moment (a read takes a few
    /// milliseconds), then a note that it is reading. Where the read on
    /// opening was withheld, why, and the read on request.
    fn disk_details_waiting(&self, index: u64, cx: &mut Context<Self>) -> AnyElement {
        let reading = self.reading_disk_details(index);
        let open = self
            .perf
            .disk_details_open
            .filter(|open| open.disk == index);
        let quiet = open.is_some_and(|open| open.asked.elapsed() < QUIET_WAIT);
        if open.is_some_and(|open| open.held) {
            return self.disk_details_held(index, reading, quiet, cx);
        }
        if reading && quiet {
            return div().into_any_element();
        }
        self.disk_details_note(reading)
    }
    /// A line in place of the details: that they are being read, or that
    /// there are none.
    fn disk_details_note(&self, reading: bool) -> AnyElement {
        let p = self.nav.palette;
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(theme::font(12.))
            .text_color(p.muted)
            .when(reading, |d| d.child(self.spinner(12., p.accent)))
            .child(label(if reading {
                "performance.disk.loading"
            } else {
                "performance.disk.unavailable"
            }))
            .into_any_element()
    }
    /// In place of the read on opening, after a session that ended with a
    /// read pending: what happened and what reading does, and the read on
    /// request. The button stays through a read's first moment and gives way
    /// to the note that it is reading, as an opening page does.
    fn disk_details_held(
        &self,
        index: u64,
        reading: bool,
        quiet: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let action = if reading && !quiet {
            self.disk_details_note(true)
        } else {
            // Where tests reach the button.
            let anchor = self.options.test.then(|| {
                let anchors = self.nav.anchors.clone();
                canvas(
                    move |bounds, _, _| {
                        anchors.borrow_mut().insert(HELD_READ.into(), bounds);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0()
            });
            div()
                .relative()
                .child(
                    self.btn(
                        HELD_READ,
                        label("performance.disk.held.read"),
                        None,
                        widgets::Tone::Plain,
                    )
                    .inert(reading)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.act(FrontendAction::RefreshDiskDetails(index), window, cx)
                    })),
                )
                .children(anchor)
                .into_any_element()
        };
        // The title leads the text instead of heading the card: it wraps
        // with the text where the card is narrow, as a card's title cannot.
        let text = div()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .text_size(theme::font(14.))
                    .font_weight(theme::LABEL_WEIGHT)
                    .child(label("performance.disk.held.title")),
            )
            .child(label("performance.disk.held.reason"));
        self.card_frame(false)
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(
                // As wide as the card up to a width that still reads well.
                div()
                    .max_w(px(HELD_TEXT))
                    .flex()
                    .gap(px(HELD_ICON_GAP))
                    .child(
                        div()
                            .mt(px(3.))
                            .flex_shrink_0()
                            .child(icon("WarningIcon", p.io).size(px(HELD_ICON))),
                    )
                    .child(text),
            )
            // Under the text, not under the icon, no wider than it needs, and
            // as tall with the note as with the button: the card keeps its
            // height when one gives way to the other.
            .child(
                div()
                    .flex()
                    .items_center()
                    .min_h(px(HELD_ACTION))
                    .pl(px(HELD_ICON + HELD_ICON_GAP))
                    .child(action),
            )
            .into_any_element()
    }
    /// Why a part of the details is missing, with the Windows error code of
    /// the query that failed, if one did and has any.
    fn disk_note(&self, message: String, status: Option<&DiskQueryStatus>) -> AnyElement {
        let p = self.nav.palette;
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .text_color(p.muted)
            .child(message)
            .when_some(status.and_then(|status| status.win32_error), |d, code| {
                d.child(
                    div()
                        .text_size(theme::font(12.))
                        .text_color(p.faint)
                        .child(tr!("performance.disk.errorCode", code = code)),
                )
            })
            .into_any_element()
    }
    /// A level bar under a tile's figure: `level` of the track (0–1), with
    /// an optional mark at `mark`, such as a threshold.
    fn disk_meter(&self, level: f64, mark: Option<f64>, color: Hsla) -> Div {
        let unit = |value: f64| {
            if value.is_finite() {
                value.clamp(0., 1.) as f32
            } else {
                0.
            }
        };
        div()
            .relative()
            .mt(px(10.))
            .h(px(6.))
            .rounded(px(3.))
            .bg(self.nav.palette.stroke_strong)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left_0()
                    .w(relative(unit(level)))
                    .rounded(px(3.))
                    .bg(color),
            )
            .when_some(mark, |d, mark| {
                d.child(
                    div()
                        .absolute()
                        .top(px(-2.))
                        .h(px(10.))
                        .left(relative(unit(mark)))
                        .ml(px(-1.))
                        .w(px(2.))
                        .rounded(px(1.))
                        .bg(self.nav.palette.ink.opacity(0.65)),
                )
            })
    }
    /// A figure, its bar and a line or two under it.
    fn disk_tile(
        &self,
        figure: AnyElement,
        meter: Div,
        caption: Option<String>,
        alert: Option<(String, Hsla)>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let line = |text: String, color: Hsla| {
            div()
                .mt(px(6.))
                .text_size(theme::font(12.))
                .text_color(color)
                .child(text)
        };
        div()
            .min_w_0()
            .flex()
            .flex_col()
            .child(figure)
            .child(meter)
            .when_some(caption, |d, caption| d.child(line(caption, p.muted)))
            .when_some(alert, |d, (text, color)| d.child(line(text, color)))
            .into_any_element()
    }
    /// The drive's condition, remaining life, temperature and spare as bars,
    /// with its lifetime totals under them.
    fn disk_health(
        &self,
        disk: &argus_core::hardware::DiskStats,
        details: &DiskDetails,
        health: &NvmeHealth,
        read_at: Option<String>,
        width: f32,
    ) -> AnyElement {
        let p = self.nav.palette;
        let identity = details.nvme_identity.as_ref();
        let (condition, reasons) = assess(health);
        let tone = condition.color(p);
        let life = health.remaining_life_percent;
        let state = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(div().size(px(10.)).flex_shrink_0().rounded_full().bg(tone))
            .child(label(&format!(
                "performance.disk.status.{}",
                condition.key()
            )))
            .into_any_element();
        let mut tiles = vec![self.disk_tile(
            self.stat_element(label("common.status"), state, None),
            self.disk_meter(f64::from(life) / 100., None, tone),
            Some(tr!("performance.disk.lifeLeft", percent = life)),
            (!reasons.is_empty()).then(|| {
                (
                    reason_list(&reasons),
                    if condition == Condition::Bad {
                        p.danger
                    } else {
                        p.ink
                    },
                )
            }),
        )];
        // The live reading, as on the overview; the log's if there is none.
        let temperature = disk
            .temperature
            .map(f64::from)
            .filter(|v| *v != 0.)
            .or_else(|| health.temperature.celsius.map(f64::from));
        let warning = identity
            .and_then(|identity| identity.warning_temperature_celsius)
            .map(f64::from);
        let critical = identity
            .and_then(|identity| identity.critical_temperature_celsius)
            .map(f64::from);
        let top = critical.or(warning).unwrap_or(100.).max(1.);
        let temperature_color = temperature_condition(temperature, warning, critical)
            .map(|condition| condition.color(p))
            .unwrap_or(p.muted);
        let limits = [
            warning.map(|v| tr!("performance.disk.warningAt", value = v.round())),
            critical.map(|v| tr!("performance.disk.criticalAt", value = v.round())),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
        tiles.push(
            self.disk_tile(
                self.stat(
                    label("common.resource.temperature"),
                    temperature
                        .map(|v| v.round().to_string())
                        .unwrap_or_else(missing),
                    Some("°C".into()),
                    None,
                ),
                self.disk_meter(
                    temperature.unwrap_or(0.) / top,
                    warning.filter(|_| critical.is_some()).map(|v| v / top),
                    temperature_color,
                ),
                (!limits.is_empty()).then(|| limits.join(" · ")),
                None,
            ),
        );
        let spare = health.available_spare_percent;
        let threshold = health.spare_threshold_percent;
        let low = spare
            .zip(threshold)
            .is_some_and(|(spare, threshold)| spare < threshold);
        tiles.push(self.disk_tile(
            self.stat(
                label("performance.disk.spare"),
                spare.map(|v| v.to_string()).unwrap_or_else(missing),
                Some("%".into()),
                None,
            ),
            self.disk_meter(
                f64::from(spare.unwrap_or(0)) / 100.,
                threshold.map(|v| f64::from(v) / 100.),
                if low {
                    p.danger
                } else {
                    Condition::Good.color(p)
                },
            ),
            threshold.map(|v| tr!("performance.disk.spareThreshold", percent = v)),
            None,
        ));
        let columns = if width >= 3. * TILE_MIN + 2. * TILE_GAP {
            3
        } else {
            1
        };
        let total = |bytes: Option<DiskCounter>, title: &str| {
            let (value, unit) = split(
                bytes
                    .map(|bytes| fmt_capacity(counter(bytes)))
                    .unwrap_or_else(missing),
            );
            self.sensor_reading(label(title), value, unit.as_deref().unwrap_or(""))
                .into_any_element()
        };
        let count = |count: DiskCounter, title: &str, unit: Option<&str>| {
            self.sensor_reading(
                label(title),
                grouped(count.0),
                &unit
                    .map(|unit| label(&format!("performance.disk.unit.{unit}")))
                    .unwrap_or_default(),
            )
            .into_any_element()
        };
        let readings = vec![
            total(health.host_read_bytes, "performance.disk.totalRead"),
            total(health.host_written_bytes, "performance.disk.totalWritten"),
            count(
                health.power_on_hours,
                "performance.disk.powerOnHours",
                Some("hours"),
            ),
            count(health.power_cycles, "performance.disk.powerCycles", None),
            count(
                health.unsafe_shutdowns,
                "performance.disk.unsafeShutdowns",
                None,
            ),
            count(health.media_errors, "performance.disk.mediaErrors", None),
        ];
        let body = div()
            .flex()
            .flex_col()
            .child(
                div()
                    .grid()
                    .grid_cols(columns)
                    .gap_x(px(TILE_GAP))
                    .gap_y(px(18.))
                    .children(tiles),
            )
            .child(
                div()
                    .mt(px(18.))
                    .pt(px(16.))
                    .border_t_1()
                    .border_color(p.stroke)
                    .child(self.reading_grid(readings, width)),
            );
        self.card(
            label("performance.disk.health"),
            None,
            read_at,
            condition == Condition::Bad,
            body,
        )
    }
    /// Identity, link, standard and capabilities, in two lists where they fit.
    fn disk_device(
        &self,
        details: &DiskDetails,
        index: u64,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let nvme = details.nvme_identity.as_ref();
        let ata = details.ata_identity.as_ref();
        let plain = |value: String| div().child(value).into_any_element();
        let either = |text: IdentityText| {
            identity_text(details, text)
                .map(String::from)
                .unwrap_or_else(missing)
        };
        let capacity = details
            .capacity_bytes
            .filter(|bytes| *bytes > 0)
            .map(|bytes| {
                let exact = theme::counted("performance.disk.bytes", bytes, &[]);
                tr!(
                    "performance.withAlt",
                    value = fmt_capacity(bytes as f64),
                    alt = exact
                )
            })
            .unwrap_or_else(missing);
        let folders = self
            .snapshot
            .as_deref()
            .and_then(|snap| {
                let disks = &snap.hardware.disks;
                disks.iter().find(|disk| disk.info.index == details.index)
            })
            .map_or(&[][..], |disk| &disk.info.folders);
        let identity_rows = vec![
            (
                label("performance.disk.model"),
                plain(either(IdentityText::Model)),
            ),
            (
                label("performance.disk.firmware"),
                plain(either(IdentityText::FirmwareRevision)),
            ),
            (
                label("performance.disk.serial"),
                self.disk_serial(
                    identity_text(details, IdentityText::SerialNumber),
                    index,
                    window,
                    cx,
                ),
            ),
            (label("performance.disk.capacity"), plain(capacity)),
            (
                label("performance.disk.volumes"),
                super::disk::disk_volumes(&details.volumes, folders),
            ),
        ];
        let bus = details
            .identity
            .as_ref()
            .map_or("", |identity| identity.bus.as_str());
        let mut link_rows = vec![(label("performance.disk.interface"), plain(interface(bus)))];
        let sata = (
            ata.and_then(|ata| ata.sata_current_gbps),
            ata.and_then(|ata| ata.sata_maximum_gbps),
        );
        let (current, maximum) = if let Some(pcie) = &details.pcie_link {
            (link(pcie.current), link(pcie.maximum))
        } else if sata.0.is_some() || sata.1.is_some() {
            (sata_link(sata.0), sata_link(sata.1))
        } else {
            (
                udma_link(ata.and_then(|ata| ata.udma_current_mode)),
                udma_link(ata.and_then(|ata| ata.udma_maximum_mode)),
            )
        };
        if let Some(transfer) = match (current, maximum) {
            (Some(current), Some(maximum)) if current != maximum => Some(tr!(
                "performance.disk.linkMaximum",
                current = current,
                maximum = maximum
            )),
            (Some(current), _) => Some(current),
            (None, maximum) => maximum,
        } {
            link_rows.push((label("performance.disk.transfer"), plain(transfer)));
        }
        if details.pcie_link.as_ref().is_some_and(|link| link.tunneled) {
            link_rows.push((
                label("performance.disk.tunnel"),
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child("Thunderbolt / USB4")
                    .child(
                        div()
                            .text_color(p.muted)
                            .child(label("performance.disk.tunnelHint")),
                    )
                    .into_any_element(),
            ));
        }
        if let Some(usb) = details.usb_link {
            let hint = usb.slower_than_capable().then(|| {
                div()
                    .text_color(p.muted)
                    .child(label(if usb.speed == UsbSpeed::Super {
                        "performance.disk.usbSlowerPlus"
                    } else {
                        "performance.disk.usbSlower"
                    }))
            });
            link_rows.push((
                label("performance.disk.usbLink"),
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(usb_link(usb))
                    .children(hint)
                    .into_any_element(),
            ));
        }
        if let Some(version) = nvme.and_then(|nvme| nvme.version) {
            let (major, minor, tertiary) = (version.major, version.minor, version.tertiary);
            link_rows.push((
                label("performance.disk.standard"),
                plain(if tertiary > 0 {
                    format!("NVMe {major}.{minor}.{tertiary}")
                } else {
                    format!("NVMe {major}.{minor}")
                }),
            ));
        } else if let Some(standard) = ata_standard(ata.and_then(|ata| ata.major_version)) {
            link_rows.push((label("performance.disk.standard"), plain(standard)));
        }
        if let (Some(logical), Some(physical)) =
            (details.logical_sector_bytes, details.physical_sector_bytes)
        {
            link_rows.push((
                label("performance.disk.sectors"),
                plain(tr!(
                    "performance.disk.sectorSizes",
                    logical = sector(u64::from(logical)),
                    physical = sector(u64::from(physical))
                )),
            ));
        }
        // What the drive is known to have: a capability it does not tell of
        // is not listed.
        let told = |capability: Option<bool>| capability == Some(true);
        let features = [
            (
                details.nvme_health.is_some()
                    || details.smart_health.is_some()
                    || told(ata.and_then(|ata| ata.smart_supported)),
                "smart",
            ),
            (
                told(details.trim_enabled) || nvme.is_some_and(|nvme| nvme.dataset_management),
                "trim",
            ),
            (
                nvme.is_some_and(|nvme| nvme.volatile_write_cache)
                    || told(ata.and_then(|ata| ata.write_cache_supported)),
                "writeCache",
            ),
            (told(ata.and_then(|ata| ata.ncq_supported)), "ncq"),
        ]
        .into_iter()
        .filter(|(present, _)| *present)
        .map(|(_, feature)| label(&format!("performance.disk.feature.{feature}")))
        .collect::<Vec<_>>();
        if !features.is_empty() {
            // Capabilities as tags, as the CPU's instruction sets.
            link_rows.push((
                label("performance.disk.features"),
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(4.))
                    .children(features.into_iter().map(|name| {
                        div()
                            .px(px(6.))
                            .py(px(1.))
                            .rounded(px(4.))
                            .bg(p.ink.opacity(0.06))
                            .text_color(p.muted)
                            .text_size(theme::font(11.))
                            .line_height(px(16.))
                            .child(name)
                    }))
                    .into_any_element(),
            ));
        }
        if let Some(rpm) = ata.and_then(|ata| ata.rotation_rpm) {
            link_rows.push((
                label("performance.disk.rotation"),
                plain(tr!("performance.disk.rpm", value = rpm)),
            ));
        }
        let wide = width >= 2. * 300. + GROUP_GAP;
        let body = if wide {
            div()
                .grid()
                .grid_cols(2)
                .gap_x(px(GROUP_GAP))
                // A shorter list keeps its row spacing.
                .items_start()
                .child(self.disk_info_list(identity_rows))
                .child(self.disk_info_list(link_rows))
                .into_any_element()
        } else {
            self.disk_info_list(identity_rows.into_iter().chain(link_rows).collect())
        };
        self.card(label("performance.disk.device"), None, None, false, body)
    }
    /// Device identities and links may contain long, unbroken strings. Keep
    /// both columns within their own grid track so neighbours cannot overlap.
    fn disk_info_list(&self, rows: Vec<(String, AnyElement)>) -> AnyElement {
        div()
            .min_w_0()
            .w_full()
            .grid()
            .grid_cols(2)
            .gap_x(px(20.))
            .gap_y(px(6.))
            .items_start()
            .children(rows.into_iter().flat_map(|(name, value)| {
                [
                    div()
                        .min_w_0()
                        .text_color(self.nav.palette.muted)
                        .child(name)
                        .into_any_element(),
                    div().min_w_0().max_w_full().child(value).into_any_element(),
                ]
            }))
            .into_any_element()
    }
    /// The serial number, hidden until asked for: pages like this one end up
    /// in screenshots.
    fn disk_serial(
        &self,
        serial: Option<&str>,
        index: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(serial) = serial else {
            return div().child(missing()).into_any_element();
        };
        let p = self.nav.palette;
        let state = window.use_keyed_state(
            SharedString::from(format!("disk-serial-{index}")),
            cx,
            |_, _| false,
        );
        let shown = *state.read(cx);
        let owner = cx.entity().downgrade();
        div()
            .min_w_0()
            .flex()
            .flex_wrap()
            .items_baseline()
            .gap_x(px(10.))
            .gap_y(px(4.))
            .child(div().min_w_0().max_w_full().child(if shown {
                serial.to_owned()
            } else {
                "•".repeat(12)
            }))
            .child(
                div()
                    .id(SharedString::from(format!("disk-serial-toggle-{index}")))
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .text_size(theme::font(12.))
                    .text_color(p.accent)
                    .cursor_pointer()
                    .child(label(if shown {
                        "performance.disk.hide"
                    } else {
                        "performance.disk.show"
                    }))
                    .on_click(move |_, _, cx| {
                        state.update(cx, |shown, _| *shown = !*shown);
                        let _ = owner.update(cx, |_, cx| cx.notify());
                    }),
            )
            .into_any_element()
    }
    /// A table row: the name, then each figure right-aligned in its column
    /// (`Sheet::cells`), or the figures under the name where the table is
    /// too narrow for both. A `body` row is picked out under the pointer, to
    /// follow it from the name to its figures.
    fn table_row(
        &self,
        sheet: &Sheet,
        name: AnyElement,
        cells: Vec<AnyElement>,
        body: bool,
    ) -> Div {
        let p = self.nav.palette;
        let figures = cells.into_iter().zip(&sheet.cells).map(|(cell, width)| {
            div()
                .w(px(*width))
                .flex_shrink_0()
                .flex()
                .justify_end()
                .whitespace_nowrap()
                .child(cell)
        });
        let row = div()
            .relative()
            .flex()
            .py(px(6.))
            .border_b_1()
            .border_color(p.stroke)
            .when(body, |d| {
                // Wider than the row, as the lists' own highlights are.
                d.group(ROW_GROUP).child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(px(-8.))
                        .right(px(-8.))
                        .rounded(px(4.))
                        .group_hover(ROW_GROUP, move |style| style.bg(p.hover)),
                )
            });
        if sheet.stacked {
            row.flex_col()
                .gap(px(2.))
                .child(div().min_w_0().child(name))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .justify_end()
                        .gap_x(px(CELL_GAP))
                        .gap_y(px(2.))
                        .children(figures),
                )
        } else {
            row.items_baseline()
                .gap(px(CELL_GAP))
                .child(div().flex_1().min_w_0().child(name))
                .children(figures)
        }
    }
    /// One of the tables side by side: an even share of the width, up to
    /// the sheet's limit.
    fn table_lane(&self, sheet: &Sheet) -> Div {
        div()
            .flex_1()
            .min_w_0()
            .when_some(sheet.limit, |d, limit| d.max_w(px(limit)))
            .flex()
            .flex_col()
    }
    /// Tables side by side; width past their limit goes between them.
    fn table_lanes(&self, lanes: Vec<Div>) -> Div {
        div()
            .flex()
            .items_start()
            .justify_between()
            .gap(px(GROUP_GAP))
            .children(lanes)
    }
    /// The SMART/health log as tables, one per group: side by side where
    /// that leaves the columns about even, otherwise one under another with
    /// each group's rows across the width.
    fn disk_attributes(
        &self,
        health: &NvmeHealth,
        width: f32,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let p = self.nav.palette;
        let size = theme::font(12.);
        let title_size = theme::font(13.);
        let groups = attributes(health, self.perf.disk_raw_hex)
            .into_iter()
            .map(|(group, list)| (label(&format!("performance.disk.group.{group}")), list))
            .collect::<Vec<_>>();
        let heads =
            ["value", "raw"].map(|column| label(&format!("performance.disk.column.{column}")));
        let rows = || groups.iter().flat_map(|(_, list)| list);
        let plain = FontWeight::NORMAL;
        let name =
            widest(rows().map(|row| row.name.as_str()), size, plain, window, cx).max(widest(
                groups.iter().map(|(title, _)| title.as_str()),
                title_size,
                theme::LABEL_WEIGHT,
                window,
                cx,
            ));
        let values = rows().map(|row| row.value.as_str());
        let raws = rows().map(|row| row.raw.as_str());
        let cells = [
            widest(values.chain([heads[0].as_str()]), size, plain, window, cx),
            widest(raws.chain([heads[1].as_str()]), size, plain, window, cx),
        ];
        let sheet = Sheet::fit(width, name, &cells, groups.len());
        // A table continuing a group keeps the header's height without its title.
        let table = |title: Option<&str>, list: &[Attribute]| {
            let head = self
                .table_row(
                    &sheet,
                    div()
                        .text_size(title_size)
                        .font_weight(theme::LABEL_WEIGHT)
                        .text_color(p.ink)
                        .child(title.unwrap_or("\u{a0}").to_owned())
                        .into_any_element(),
                    heads
                        .iter()
                        .map(|head| div().child(head.clone()).into_any_element())
                        .collect(),
                    false,
                )
                .text_color(p.muted)
                .pt(px(0.));
            div()
                .flex()
                .flex_col()
                .child(head)
                .children(list.iter().map(|attribute| {
                    self.table_row(
                        &sheet,
                        div().child(attribute.name.clone()).into_any_element(),
                        vec![
                            div()
                                .when(attribute.alert, |d| d.text_color(p.danger))
                                .child(attribute.value.clone())
                                .into_any_element(),
                            div()
                                .text_color(p.muted)
                                .child(attribute.raw.clone())
                                .into_any_element(),
                        ],
                        true,
                    )
                }))
        };
        let counts = groups
            .iter()
            .map(|(_, list)| list.len())
            .collect::<Vec<_>>();
        let body = match arrange(&counts, sheet.tables) {
            Arrangement::Columns(runs) => {
                let mut groups = groups.iter();
                self.table_lanes(
                    runs.into_iter()
                        .map(|run| {
                            self.table_lane(&sheet).gap(px(20.)).children(
                                groups
                                    .by_ref()
                                    .take(run)
                                    .map(|(title, list)| table(Some(title), list)),
                            )
                        })
                        .collect(),
                )
            }
            Arrangement::Bands => div()
                .flex()
                .flex_col()
                .gap(px(20.))
                .children(groups.iter().map(|(title, list)| {
                    let mut lanes = list
                        .chunks(band_rows(list.len(), sheet.tables))
                        .enumerate()
                        .map(|(index, rows)| {
                            self.table_lane(&sheet)
                                .child(table((index == 0).then_some(title.as_str()), rows))
                        })
                        .collect::<Vec<_>>();
                    // Every band keeps the same columns.
                    lanes.resize_with(sheet.tables, || self.table_lane(&sheet));
                    self.table_lanes(lanes)
                })),
        };
        body.text_size(size).into_any_element()
    }
}
