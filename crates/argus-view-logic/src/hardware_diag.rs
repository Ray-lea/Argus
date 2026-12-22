//! Interactive hardware self-test logic for the hardware center: the
//! on-screen keyboard layout and key coverage, pointer test counters, display
//! test patterns, sound test tones, and live probe results for sensors,
//! wireless adapters and ports built from the snapshot and the device tree.
//!
//! Pure logic only: no GPUI and no Win32, so every state transition, probe and
//! generated tone can be unit-tested without a window or real hardware.

use argus_core::Snapshot;
use argus_core::devices::{DeviceNode, DeviceState, DeviceTree};
use argus_core::hardware::SensorState;
use std::collections::BTreeSet;

/// One interactive self-test offered by the self-check panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TestKind {
    Keyboard,
    Mouse,
    Touchpad,
    Screen,
    Sound,
    Sensors,
    Wireless,
    Ports,
}

impl TestKind {
    pub const ALL: [TestKind; 8] = [
        TestKind::Keyboard,
        TestKind::Mouse,
        TestKind::Touchpad,
        TestKind::Screen,
        TestKind::Sound,
        TestKind::Sensors,
        TestKind::Wireless,
        TestKind::Ports,
    ];

    pub const fn key(self) -> &'static str {
        match self {
            Self::Keyboard => "keyboard",
            Self::Mouse => "mouse",
            Self::Touchpad => "touchpad",
            Self::Screen => "screen",
            Self::Sound => "sound",
            Self::Sensors => "sensors",
            Self::Wireless => "wireless",
            Self::Ports => "ports",
        }
    }

    pub const fn title_key(self) -> &'static str {
        match self {
            Self::Keyboard => "hardware.diag.test.keyboard",
            Self::Mouse => "hardware.diag.test.mouse",
            Self::Touchpad => "hardware.diag.test.touchpad",
            Self::Screen => "hardware.diag.test.screen",
            Self::Sound => "hardware.diag.test.sound",
            Self::Sensors => "hardware.diag.test.sensors",
            Self::Wireless => "hardware.diag.test.wireless",
            Self::Ports => "hardware.diag.test.ports",
        }
    }

    pub const fn icon_name(self) -> &'static str {
        match self {
            Self::Keyboard => "KeyboardIcon",
            Self::Mouse => "MouseIcon",
            Self::Touchpad => "PointerIcon",
            Self::Screen => "DisplayIcon",
            Self::Sound => "SpeakerIcon",
            Self::Sensors => "ThermometerIcon",
            Self::Wireless => "WifiIcon",
            Self::Ports => "UsbIcon",
        }
    }

    pub const fn hint_key(self) -> &'static str {
        match self {
            Self::Keyboard => "hardware.diag.keyboard.hint",
            Self::Mouse => "hardware.diag.mouse.hint",
            Self::Touchpad => "hardware.diag.touchpad.hint",
            Self::Screen => "hardware.diag.screen.hint",
            Self::Sound => "hardware.diag.sound.hint",
            Self::Sensors => "hardware.diag.sensors.hint",
            Self::Wireless => "hardware.diag.wireless.hint",
            Self::Ports => "hardware.diag.ports.hint",
        }
    }
}

/// One key of the on-screen keyboard diagram.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeySpec {
    /// The canonical key id, matching the GPUI keystroke name where one
    /// exists. Left/right pairs share an id (modifiers cannot be told apart).
    pub id: &'static str,
    pub label: &'static str,
    /// Width in key units; a letter key is 1.0.
    pub units: f32,
}

const fn key(id: &'static str, label: &'static str, units: f32) -> KeySpec {
    KeySpec { id, label, units }
}

/// A US laptop keyboard layout: 75 distinct keys in six rows, the function
/// row included. Every row stretches to the same on-screen width.
pub const KEY_ROWS: &[&[KeySpec]] = &[
    &[
        key("escape", "Esc", 1.0),
        key("f1", "F1", 1.0),
        key("f2", "F2", 1.0),
        key("f3", "F3", 1.0),
        key("f4", "F4", 1.0),
        key("f5", "F5", 1.0),
        key("f6", "F6", 1.0),
        key("f7", "F7", 1.0),
        key("f8", "F8", 1.0),
        key("f9", "F9", 1.0),
        key("f10", "F10", 1.0),
        key("f11", "F11", 1.0),
        key("f12", "F12", 1.0),
        key("delete", "Del", 1.0),
    ],
    &[
        key("`", "`", 1.0),
        key("1", "1", 1.0),
        key("2", "2", 1.0),
        key("3", "3", 1.0),
        key("4", "4", 1.0),
        key("5", "5", 1.0),
        key("6", "6", 1.0),
        key("7", "7", 1.0),
        key("8", "8", 1.0),
        key("9", "9", 1.0),
        key("0", "0", 1.0),
        key("-", "-", 1.0),
        key("=", "=", 1.0),
        key("backspace", "Back", 2.0),
    ],
    &[
        key("tab", "Tab", 1.5),
        key("q", "Q", 1.0),
        key("w", "W", 1.0),
        key("e", "E", 1.0),
        key("r", "R", 1.0),
        key("t", "T", 1.0),
        key("y", "Y", 1.0),
        key("u", "U", 1.0),
        key("i", "I", 1.0),
        key("o", "O", 1.0),
        key("p", "P", 1.0),
        key("[", "[", 1.0),
        key("]", "]", 1.0),
        key("\\", "\\", 1.5),
    ],
    &[
        key("capslock", "Caps", 1.75),
        key("a", "A", 1.0),
        key("s", "S", 1.0),
        key("d", "D", 1.0),
        key("f", "F", 1.0),
        key("g", "G", 1.0),
        key("h", "H", 1.0),
        key("j", "J", 1.0),
        key("k", "K", 1.0),
        key("l", "L", 1.0),
        key(";", ";", 1.0),
        key("'", "'", 1.0),
        key("enter", "Enter", 2.25),
    ],
    &[
        key("shift", "Shift", 2.25),
        key("z", "Z", 1.0),
        key("x", "X", 1.0),
        key("c", "C", 1.0),
        key("v", "V", 1.0),
        key("b", "B", 1.0),
        key("n", "N", 1.0),
        key("m", "M", 1.0),
        key(",", ",", 1.0),
        key(".", ".", 1.0),
        key("/", "/", 1.0),
        key("shift", "Shift", 2.75),
    ],
    &[
        key("ctrl", "Ctrl", 1.25),
        key("fn", "Fn", 1.0),
        key("win", "Win", 1.25),
        key("alt", "Alt", 1.25),
        key("space", "Space", 5.0),
        key("alt", "Alt", 1.25),
        key("ctrl", "Ctrl", 1.25),
        key("left", "←", 1.0),
        key("up", "↑", 1.0),
        key("down", "↓", 1.0),
        key("right", "→", 1.0),
    ],
];

/// Maps a platform keystroke name (GPUI's `keystroke.key`, lowercased) to a
/// layout key id. Shifted punctuation folds back to its base key so that
/// Shift+1 still covers the `1` key.
pub fn normalize_key(raw: &str) -> Option<&'static str> {
    let lower = raw.to_ascii_lowercase();
    let folded = match lower.as_str() {
        "!" => "1",
        "@" => "2",
        "#" => "3",
        "$" => "4",
        "%" => "5",
        "^" => "6",
        "&" => "7",
        "*" => "8",
        "(" => "9",
        ")" => "0",
        "_" => "-",
        "+" => "=",
        "{" => "[",
        "}" => "]",
        "|" => "\\",
        ":" => ";",
        "\"" => "'",
        "<" => ",",
        ">" => ".",
        "?" => "/",
        "~" => "`",
        " " | "space" | "spacebar" => "space",
        "esc" | "escape" => "escape",
        "del" | "delete" => "delete",
        "return" | "enter" => "enter",
        "backspace" | "back" => "backspace",
        "tab" => "tab",
        "caps" | "capslock" | "caps_lock" => "capslock",
        "shift" | "lshift" | "rshift" => "shift",
        "ctrl" | "control" | "lctrl" | "rctrl" => "ctrl",
        "alt" | "option" | "lalt" | "ralt" => "alt",
        "win" | "windows" | "super" | "cmd" | "command" | "meta" | "lwin" | "rwin" => "win",
        "fn" | "function" => "fn",
        "left" | "arrowleft" => "left",
        "right" | "arrowright" => "right",
        "up" | "arrowup" => "up",
        "down" | "arrowdown" => "down",
        other => other,
    };
    KEY_ROWS
        .iter()
        .flat_map(|row| row.iter())
        .find(|spec| spec.id == folded)
        .map(|spec| spec.id)
}

/// Keyboard test coverage: the set of keys pressed at least once.
#[derive(Debug, Default)]
pub struct KeyboardTest {
    pressed: BTreeSet<&'static str>,
}

impl KeyboardTest {
    /// Records a key; returns whether it was newly covered.
    pub fn press(&mut self, id: &'static str) -> bool {
        self.pressed.insert(id)
    }

    pub fn is_pressed(&self, id: &str) -> bool {
        self.pressed.contains(id)
    }

    pub fn pressed_count(&self) -> usize {
        self.pressed.len()
    }

    /// The number of distinct keys on the diagram.
    pub fn total(&self) -> usize {
        KEY_ROWS
            .iter()
            .flat_map(|row| row.iter())
            .map(|spec| spec.id)
            .collect::<BTreeSet<_>>()
            .len()
    }

    pub fn complete(&self) -> bool {
        self.pressed_count() >= self.total()
    }

    pub fn reset(&mut self) {
        self.pressed.clear();
    }
}

/// A pointer button recorded by the mouse or touchpad test.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerButton {
    Left,
    Right,
    Middle,
}

/// Pointer test counters: movement, each button, wheel and double click.
#[derive(Debug, Default)]
pub struct MouseTest {
    pub moved: bool,
    pub left: u32,
    pub right: u32,
    pub middle: u32,
    pub wheel: u32,
    pub double_click: bool,
}

impl MouseTest {
    pub fn record_move(&mut self) {
        self.moved = true;
    }

    pub fn record_button(&mut self, button: PointerButton, click_count: u8) {
        let counter = match button {
            PointerButton::Left => &mut self.left,
            PointerButton::Right => &mut self.right,
            PointerButton::Middle => &mut self.middle,
        };
        *counter = counter.saturating_add(1);
        if click_count >= 2 {
            self.double_click = true;
        }
    }

    pub fn record_wheel(&mut self, delta: f32) {
        if delta != 0.0 {
            self.wheel = self.wheel.saturating_add(1);
        }
    }

    /// A pointer is verified once it moved, both main buttons and the wheel
    /// were exercised.
    pub fn complete(&self) -> bool {
        self.moved && self.left > 0 && self.right > 0 && self.wheel > 0
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// The solid colours and gradient shown by the display test.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenPattern {
    Red,
    Green,
    Blue,
    White,
    Black,
    Gray,
    Gradient,
}

impl ScreenPattern {
    pub const ALL: [ScreenPattern; 7] = [
        ScreenPattern::Red,
        ScreenPattern::Green,
        ScreenPattern::Blue,
        ScreenPattern::White,
        ScreenPattern::Black,
        ScreenPattern::Gray,
        ScreenPattern::Gradient,
    ];

    pub const fn key(self) -> &'static str {
        match self {
            Self::Red => "red",
            Self::Green => "green",
            Self::Blue => "blue",
            Self::White => "white",
            Self::Black => "black",
            Self::Gray => "gray",
            Self::Gradient => "gradient",
        }
    }

    pub const fn label_key(self) -> &'static str {
        match self {
            Self::Red => "hardware.diag.screen.pattern.red",
            Self::Green => "hardware.diag.screen.pattern.green",
            Self::Blue => "hardware.diag.screen.pattern.blue",
            Self::White => "hardware.diag.screen.pattern.white",
            Self::Black => "hardware.diag.screen.pattern.black",
            Self::Gray => "hardware.diag.screen.pattern.gray",
            Self::Gradient => "hardware.diag.screen.pattern.gradient",
        }
    }

    /// The fill colour; `None` for the gradient, painted as bands.
    pub const fn rgb(self) -> Option<[u8; 3]> {
        match self {
            Self::Red => Some([255, 0, 0]),
            Self::Green => Some([0, 255, 0]),
            Self::Blue => Some([0, 0, 255]),
            Self::White => Some([255, 255, 255]),
            Self::Black => Some([0, 0, 0]),
            Self::Gray => Some([128, 128, 128]),
            Self::Gradient => None,
        }
    }

    pub fn next(self) -> Self {
        let index = Self::ALL.iter().position(|item| *item == self).unwrap_or(0);
        Self::ALL[(index + 1) % Self::ALL.len()]
    }

    pub fn previous(self) -> Self {
        let index = Self::ALL.iter().position(|item| *item == self).unwrap_or(0);
        Self::ALL[(index + Self::ALL.len() - 1) % Self::ALL.len()]
    }
}

/// The channel selection of the sound test.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoundTone {
    Left,
    Right,
    Stereo,
}

impl SoundTone {
    pub const ALL: [SoundTone; 3] = [SoundTone::Left, SoundTone::Right, SoundTone::Stereo];

    pub const fn key(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Stereo => "stereo",
        }
    }

    pub const fn label_key(self) -> &'static str {
        match self {
            Self::Left => "hardware.diag.sound.left",
            Self::Right => "hardware.diag.sound.right",
            Self::Stereo => "hardware.diag.sound.stereo",
        }
    }

    /// Which stereo channels carry the tone: `(left, right)`.
    pub const fn channels(self) -> (bool, bool) {
        match self {
            Self::Left => (true, false),
            Self::Right => (false, true),
            Self::Stereo => (true, true),
        }
    }
}

/// A 16-bit stereo PCM WAV tone with a short fade in and out so playback
/// starts and ends without a click. Only the channels selected by `tone`
/// carry signal; the others stay silent.
pub fn tone_wav(tone: SoundTone, frequency_hz: f32, duration_ms: u32, sample_rate: u32) -> Vec<u8> {
    let sample_rate = sample_rate.max(8000);
    let frames = (u64::from(sample_rate) * u64::from(duration_ms) / 1000).max(1) as usize;
    let data_len = (frames * 4) as u32;
    let mut bytes = Vec::with_capacity(44 + data_len as usize);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
    bytes.extend_from_slice(b"WAVE");
    bytes.extend_from_slice(b"fmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&sample_rate.to_le_bytes());
    bytes.extend_from_slice(&(sample_rate * 4).to_le_bytes());
    bytes.extend_from_slice(&4u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_len.to_le_bytes());
    let (left_on, right_on) = tone.channels();
    let amplitude = 0.32 * f32::from(i16::MAX);
    let fade = ((sample_rate as f32) * 0.012).max(1.0);
    for frame in 0..frames {
        let time = frame as f32 / sample_rate as f32;
        let phase = std::f32::consts::TAU * frequency_hz * time;
        let envelope = (frame as f32 / fade)
            .min((frames - frame) as f32 / fade)
            .clamp(0.0, 1.0);
        let sample = ((phase.sin() * amplitude * envelope).round() as i16).to_le_bytes();
        bytes.extend_from_slice(if left_on { &sample } else { &[0, 0] });
        bytes.extend_from_slice(if right_on { &sample } else { &[0, 0] });
    }
    bytes
}

/// The outcome of a live hardware probe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProbeStatus {
    Pass,
    Warn,
    Fail,
    Unavailable,
}

impl ProbeStatus {
    pub const fn key(self) -> &'static str {
        match self {
            Self::Pass => "hardware.diag.pass",
            Self::Warn => "hardware.diag.warn",
            Self::Fail => "hardware.diag.fail",
            Self::Unavailable => "hardware.diag.unavailable",
        }
    }

    pub const fn short_key(self) -> &'static str {
        match self {
            Self::Pass => "hardware.check.status.pass",
            Self::Warn => "hardware.check.status.warn",
            Self::Fail => "hardware.check.status.fail",
            Self::Unavailable => "hardware.diag.unavailable",
        }
    }
}

/// One line of a probe list: a sensor reading, a wireless adapter or a port
/// group with its measured detail and outcome.
#[derive(Clone, Debug, PartialEq)]
pub struct ProbeItem {
    pub id: &'static str,
    pub label_key: &'static str,
    /// The measured value or device name; an em dash when unavailable.
    pub detail: String,
    pub status: ProbeStatus,
}

fn temperature_status(value: f32, warn: f32, fail: f32) -> ProbeStatus {
    if value >= fail {
        ProbeStatus::Fail
    } else if value >= warn {
        ProbeStatus::Warn
    } else {
        ProbeStatus::Pass
    }
}

/// Live readings from the sensors this build can actually read: processor
/// temperature and fan, board sensors, GPU and disk temperatures, memory
/// modules and batteries. Sensors a machine does not expose stay
/// `Unavailable` rather than being guessed.
pub fn sensor_probes(snapshot: &Snapshot) -> Vec<ProbeItem> {
    let hardware = &snapshot.hardware;
    let sensors = hardware.cpu_sensors.as_ref();
    let mut items = Vec::new();

    let cpu_temp = sensors.and_then(|sensors| {
        if sensors.state == SensorState::Ready {
            sensors
                .package_celsius
                .filter(|value| value.is_finite())
                .or_else(|| sensors.history_celsius())
        } else {
            None
        }
    });
    items.push(ProbeItem {
        id: "cpu_temp",
        label_key: "hardware.diag.sensor.cpuTemp",
        detail: cpu_temp.map_or_else(|| "—".into(), |value| format!("{value:.0} °C")),
        status: cpu_temp.map_or(ProbeStatus::Unavailable, |value| {
            temperature_status(value, 90.0, 100.0)
        }),
    });

    let fan = sensors
        .and_then(|sensors| sensors.board_fans.first())
        .map(|fan| fan.rpm)
        .filter(|rpm| rpm.is_finite());
    items.push(ProbeItem {
        id: "cpu_fan",
        label_key: "hardware.diag.sensor.cpuFan",
        detail: fan.map_or_else(|| "—".into(), |rpm| format!("{rpm:.0} RPM")),
        status: fan.map_or(ProbeStatus::Unavailable, |rpm| {
            if rpm > 0.0 {
                ProbeStatus::Pass
            } else {
                ProbeStatus::Warn
            }
        }),
    });

    let board_count = sensors.map_or(0, |sensors| {
        sensors
            .board_metrics
            .iter()
            .filter(|metric| metric.value.is_finite())
            .count()
    });
    items.push(ProbeItem {
        id: "board",
        label_key: "hardware.diag.sensor.board",
        detail: if board_count > 0 {
            board_count.to_string()
        } else {
            "—".into()
        },
        status: if board_count > 0 {
            ProbeStatus::Pass
        } else {
            ProbeStatus::Unavailable
        },
    });

    let gpu_temp = hardware
        .gpus
        .iter()
        .filter_map(|gpu| gpu.temperature)
        .filter(|value| value.is_finite())
        .reduce(f32::max);
    items.push(ProbeItem {
        id: "gpu_temp",
        label_key: "hardware.diag.sensor.gpuTemp",
        detail: gpu_temp.map_or_else(|| "—".into(), |value| format!("{value:.0} °C")),
        status: gpu_temp.map_or(ProbeStatus::Unavailable, |value| {
            temperature_status(value, 85.0, 95.0)
        }),
    });

    let disk = hardware
        .disks
        .iter()
        .filter_map(|disk| {
            disk.temperature
                .filter(|value| value.is_finite())
                .map(|value| (value, disk.temperature_warning))
        })
        .max_by(|a, b| a.0.total_cmp(&b.0));
    items.push(ProbeItem {
        id: "disk_temp",
        label_key: "hardware.diag.sensor.diskTemp",
        detail: disk.map_or_else(|| "—".into(), |(value, _)| format!("{value:.0} °C")),
        status: disk.map_or(ProbeStatus::Unavailable, |(value, warning)| {
            let warn = warning.filter(|limit| limit.is_finite()).unwrap_or(70.0);
            temperature_status(value, warn, (warn + 10.0).min(85.0))
        }),
    });

    let memory_temp = hardware
        .memory_sensors
        .as_ref()
        .and_then(|sensors| sensors.hottest_celsius())
        .filter(|value| value.is_finite());
    items.push(ProbeItem {
        id: "memory_temp",
        label_key: "hardware.diag.sensor.memoryTemp",
        detail: memory_temp.map_or_else(|| "—".into(), |value| format!("{value:.0} °C")),
        status: memory_temp.map_or(ProbeStatus::Unavailable, |value| {
            temperature_status(value, 85.0, 95.0)
        }),
    });

    let battery = hardware.batteries.first();
    items.push(ProbeItem {
        id: "battery",
        label_key: "hardware.diag.sensor.battery",
        detail: battery.map_or_else(
            || "—".into(),
            |battery| {
                if battery.temperature.is_some_and(|value| value.is_finite()) {
                    format!(
                        "{:.0}% · {:.0} °C",
                        battery.percent,
                        battery.temperature.unwrap_or_default()
                    )
                } else {
                    format!("{:.0}%", battery.percent)
                }
            },
        ),
        status: battery.map_or(ProbeStatus::Unavailable, |battery| {
            if battery.critical {
                ProbeStatus::Fail
            } else if battery.percent < 15.0 {
                ProbeStatus::Warn
            } else {
                ProbeStatus::Pass
            }
        }),
    });

    // Motion and ambient-light sensors are not exposed through this
    // collection path; report them as unavailable instead of inventing data.
    items.push(ProbeItem {
        id: "motion",
        label_key: "hardware.diag.sensor.motion",
        detail: "—".into(),
        status: ProbeStatus::Unavailable,
    });

    items
}

fn wireless_name(node: &DeviceNode) -> bool {
    let text =
        format!("{} {} {}", node.name, node.description, node.class_key).to_ascii_lowercase();
    text.contains("wireless")
        || text.contains("wifi")
        || text.contains("wi-fi")
        || text.contains("wlan")
        || text.contains("802.11")
}

fn device_status(nodes: &[&DeviceNode]) -> ProbeStatus {
    if nodes.is_empty() {
        return ProbeStatus::Unavailable;
    }
    if nodes.iter().any(|node| node.status == DeviceState::Problem) {
        ProbeStatus::Fail
    } else if nodes
        .iter()
        .any(|node| node.status == DeviceState::Disabled)
    {
        ProbeStatus::Warn
    } else {
        ProbeStatus::Pass
    }
}

fn device_names(nodes: &[&DeviceNode]) -> String {
    let names: Vec<&str> = nodes.iter().map(|node| node.name.as_str()).collect();
    names.join(" · ")
}

fn format_link_speed(bps: u64) -> String {
    if bps >= 1_000_000_000 {
        format!("{:.1} Gbps", bps as f64 / 1e9)
    } else if bps >= 1_000_000 {
        format!("{} Mbps", bps / 1_000_000)
    } else {
        format!("{} bps", bps)
    }
}

/// Wireless checks: Wi-Fi adapters reported in the snapshot, their device
/// manager state and Bluetooth radios from the device tree.
pub fn wireless_probes(
    snapshot: Option<&Snapshot>,
    devices: Option<&DeviceTree>,
) -> Vec<ProbeItem> {
    let mut items = Vec::new();
    let wifi: Vec<_> = snapshot
        .map(|snapshot| {
            snapshot
                .hardware
                .nics
                .iter()
                .filter(|nic| nic.info.kind == "wifi")
                .collect()
        })
        .unwrap_or_default();
    items.push(ProbeItem {
        id: "wifi",
        label_key: "hardware.diag.wireless.wifi",
        detail: wifi.first().map_or_else(
            || "—".into(),
            |nic| {
                if nic.info.link_speed > 0 {
                    format!(
                        "{} · {}",
                        nic.info.description,
                        format_link_speed(nic.info.link_speed)
                    )
                } else {
                    nic.info.description.clone()
                }
            },
        ),
        status: if wifi.is_empty() {
            ProbeStatus::Unavailable
        } else {
            ProbeStatus::Pass
        },
    });

    let present: Vec<&DeviceNode> = devices
        .map(|tree| tree.devices.iter().filter(|node| node.present).collect())
        .unwrap_or_default();

    let adapters: Vec<&DeviceNode> = present
        .iter()
        .copied()
        .filter(|node| {
            node.class_key.eq_ignore_ascii_case("Net")
                || node.class_key.eq_ignore_ascii_case("Network")
        })
        .filter(|node| wireless_name(node))
        .collect();
    items.push(ProbeItem {
        id: "adapter",
        label_key: "hardware.diag.wireless.adapter",
        detail: if adapters.is_empty() {
            "—".into()
        } else {
            device_names(&adapters)
        },
        status: device_status(&adapters),
    });

    let bluetooth: Vec<&DeviceNode> = present
        .iter()
        .copied()
        .filter(|node| node.class_key.eq_ignore_ascii_case("Bluetooth"))
        .collect();
    items.push(ProbeItem {
        id: "bluetooth",
        label_key: "hardware.diag.wireless.bluetooth",
        detail: if bluetooth.is_empty() {
            "—".into()
        } else {
            device_names(&bluetooth)
        },
        status: device_status(&bluetooth),
    });

    items
}

fn class_matches(node: &DeviceNode, classes: &[&str]) -> bool {
    classes
        .iter()
        .any(|class| node.class_key.eq_ignore_ascii_case(class))
}

fn port_probe(
    id: &'static str,
    label_key: &'static str,
    nodes: &[&DeviceNode],
    extra_detail: Option<String>,
) -> ProbeItem {
    let status = device_status(nodes);
    let detail = if nodes.is_empty() {
        "—".into()
    } else {
        let count = nodes.len().to_string();
        match extra_detail {
            Some(extra) => format!("{count} · {extra}"),
            None => count,
        }
    };
    ProbeItem {
        id,
        label_key,
        detail,
        status,
    }
}

/// Internal controllers and external port groups from the device tree:
/// USB, audio, display outputs, wired networking, storage controllers, input
/// devices and cameras. Non-present (phantom) entries are ignored.
pub fn port_probes(devices: Option<&DeviceTree>) -> Vec<ProbeItem> {
    let present: Vec<&DeviceNode> = devices
        .map(|tree| tree.devices.iter().filter(|node| node.present).collect())
        .unwrap_or_default();
    let group = |classes: &[&str]| -> Vec<&DeviceNode> {
        present
            .iter()
            .copied()
            .filter(|node| class_matches(node, classes))
            .collect()
    };

    let mut items = Vec::new();
    items.push(port_probe(
        "usb",
        "hardware.diag.ports.usb",
        &group(&["USB", "USBDevice"]),
        None,
    ));
    items.push(port_probe(
        "audio",
        "hardware.diag.ports.audio",
        &group(&["MEDIA", "AudioEndpoint", "Sound"]),
        None,
    ));
    items.push(port_probe(
        "display",
        "hardware.diag.ports.display",
        &group(&["Display", "Monitor"]),
        None,
    ));
    let wired_net: Vec<&DeviceNode> = present
        .iter()
        .copied()
        .filter(|node| {
            (node.class_key.eq_ignore_ascii_case("Net")
                || node.class_key.eq_ignore_ascii_case("Network"))
                && !wireless_name(node)
        })
        .collect();
    items.push(port_probe(
        "network",
        "hardware.diag.ports.network",
        &wired_net,
        None,
    ));
    items.push(port_probe(
        "storage",
        "hardware.diag.ports.storage",
        &group(&["DiskDrive", "SCSIAdapter", "NVMe", "HDC"]),
        None,
    ));
    items.push(port_probe(
        "input",
        "hardware.diag.ports.input",
        &group(&["Mouse", "Keyboard", "HIDClass"]),
        None,
    ));
    items.push(port_probe(
        "camera",
        "hardware.diag.ports.camera",
        &group(&["Camera", "Image"]),
        None,
    ));
    items
}

/// Touchpads found in the device tree, by name. Empty when the machine has
/// no touchpad or the device tree has not been loaded.
pub fn touchpad_devices(devices: Option<&DeviceTree>) -> Vec<String> {
    let Some(tree) = devices else {
        return Vec::new();
    };
    tree.devices
        .iter()
        .filter(|node| node.present)
        .filter(|node| {
            let class = node.class_key.to_ascii_lowercase();
            let name = format!("{} {}", node.name, node.description).to_ascii_lowercase();
            let pointer_class = class == "mouse" || class == "hidclass" || class == "hid";
            pointer_class
                && (name.contains("touchpad")
                    || name.contains("touch pad")
                    || name.contains("precision touch"))
        })
        .map(|node| node.name.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use argus_core::devices::DeviceTree;
    use argus_core::hardware::{
        BatteryInfo, BatteryStats, CpuFanReading, CpuSensors, DiskStats, GpuStats, Hardware,
        MemorySensors, MemoryTemperature, NicInfo, NicStats,
    };
    use std::sync::Arc;

    fn snapshot_with(hardware: Hardware) -> Snapshot {
        Snapshot {
            hardware,
            ..Snapshot::default()
        }
    }

    fn node(name: &str, class_key: &str, status: DeviceState) -> DeviceNode {
        DeviceNode {
            id: format!("TEST\\{name}"),
            name: name.to_string(),
            class_key: class_key.to_string(),
            status,
            problem_code: if status == DeviceState::Problem {
                43
            } else {
                0
            },
            present: status != DeviceState::NotPresent,
            ..DeviceNode::default()
        }
    }

    #[test]
    fn keyboard_layout_has_a_full_laptop_key_set() {
        let test = KeyboardTest::default();
        assert_eq!(test.total(), 75);
        let mut test = KeyboardTest::default();
        assert!(test.press("a"));
        assert!(!test.press("a"));
        assert!(test.is_pressed("a"));
        assert_eq!(test.pressed_count(), 1);
        assert!(!test.complete());
        test.reset();
        assert_eq!(test.pressed_count(), 0);
    }

    #[test]
    fn shifted_punctuation_folds_back_to_the_base_key() {
        assert_eq!(normalize_key("!"), Some("1"));
        assert_eq!(normalize_key("@"), Some("2"));
        assert_eq!(normalize_key("~"), Some("`"));
        assert_eq!(normalize_key("A"), Some("a"));
        assert_eq!(normalize_key("ArrowUp"), Some("up"));
        assert_eq!(normalize_key("control"), Some("ctrl"));
        assert_eq!(normalize_key("enter"), Some("enter"));
        assert_eq!(normalize_key("F5"), Some("f5"));
        assert_eq!(normalize_key("unknown-key"), None);
    }

    #[test]
    fn mouse_test_requires_movement_both_buttons_and_wheel() {
        let mut test = MouseTest::default();
        assert!(!test.complete());
        test.record_move();
        test.record_button(PointerButton::Left, 1);
        test.record_button(PointerButton::Right, 1);
        assert!(!test.complete());
        test.record_wheel(1.0);
        assert!(test.complete());
        test.record_wheel(0.0);
        assert_eq!(test.wheel, 1);
        test.record_button(PointerButton::Left, 2);
        assert!(test.double_click);
        test.reset();
        assert!(!test.complete());
    }

    #[test]
    fn screen_patterns_cycle_and_wrap() {
        let mut pattern = ScreenPattern::ALL[0];
        for _ in 0..ScreenPattern::ALL.len() {
            pattern = pattern.next();
        }
        assert_eq!(pattern, ScreenPattern::ALL[0]);
        assert_eq!(ScreenPattern::ALL[0].previous(), ScreenPattern::ALL[6]);
        assert!(ScreenPattern::Gradient.rgb().is_none());
        assert_eq!(ScreenPattern::Red.rgb(), Some([255, 0, 0]));
    }

    #[test]
    fn tone_wav_is_a_stereo_pcm_tone_on_the_selected_channels() {
        let wav = tone_wav(SoundTone::Left, 880.0, 100, 44_100);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[12..16], b"fmt ");
        assert_eq!(&wav[36..40], b"data");
        let frames = 44_100 * 100 / 1000;
        assert_eq!(wav.len(), 44 + frames * 4);
        // Right channel stays silent on a left-only tone; the left channel
        // carries signal somewhere past the fade-in.
        let right_peak = (44..wav.len())
            .step_by(4)
            .map(|index| i16::from_le_bytes([wav[index + 2], wav[index + 3]]).abs())
            .max()
            .unwrap();
        let left_peak = (44..wav.len())
            .step_by(4)
            .map(|index| i16::from_le_bytes([wav[index], wav[index + 1]]).abs())
            .max()
            .unwrap();
        assert_eq!(right_peak, 0);
        assert!(left_peak > 1000);
        let stereo = tone_wav(SoundTone::Stereo, 440.0, 50, 44_100);
        let stereo_right_peak = (44..stereo.len())
            .step_by(4)
            .map(|index| i16::from_le_bytes([stereo[index + 2], stereo[index + 3]]).abs())
            .max()
            .unwrap();
        assert!(stereo_right_peak > 1000);
    }

    #[test]
    fn sensor_probes_read_live_values_and_leave_unknown_sensors_unavailable() {
        let hardware = Hardware {
            cpu_sensors: Some(CpuSensors {
                state: SensorState::Ready,
                package_celsius: Some(56.0),
                board_fans: vec![CpuFanReading {
                    channel: 0,
                    rpm: 1200.0,
                }],
                ..CpuSensors::default()
            }),
            gpus: vec![GpuStats {
                temperature: Some(52.0),
                ..GpuStats::default()
            }],
            disks: vec![DiskStats {
                temperature: Some(48.0),
                temperature_warning: Some(70.0),
                ..DiskStats::default()
            }],
            memory_sensors: Some(Arc::new(MemorySensors {
                temperatures: vec![MemoryTemperature {
                    address: 0,
                    celsius: 45.0,
                }],
                ..MemorySensors::default()
            })),
            batteries: vec![BatteryStats {
                info: Arc::new(BatteryInfo::default()),
                percent: 84.0,
                ..BatteryStats::default()
            }],
            ..Hardware::default()
        };
        let probes = sensor_probes(&snapshot_with(hardware));
        let by_id = |id: &str| probes.iter().find(|item| item.id == id).unwrap();
        assert_eq!(by_id("cpu_temp").status, ProbeStatus::Pass);
        assert_eq!(by_id("cpu_temp").detail, "56 °C");
        assert_eq!(by_id("cpu_fan").detail, "1200 RPM");
        assert_eq!(by_id("gpu_temp").status, ProbeStatus::Pass);
        assert_eq!(by_id("disk_temp").status, ProbeStatus::Pass);
        assert_eq!(by_id("memory_temp").status, ProbeStatus::Pass);
        assert_eq!(by_id("battery").detail, "84%");
        assert_eq!(by_id("board").status, ProbeStatus::Unavailable);
        assert_eq!(by_id("motion").status, ProbeStatus::Unavailable);
    }

    #[test]
    fn sensor_probes_flag_hot_and_missing_hardware() {
        let hardware = Hardware {
            cpu_sensors: Some(CpuSensors {
                state: SensorState::Ready,
                package_celsius: Some(102.0),
                board_fans: vec![CpuFanReading {
                    channel: 0,
                    rpm: 0.0,
                }],
                ..CpuSensors::default()
            }),
            ..Hardware::default()
        };
        let probes = sensor_probes(&snapshot_with(hardware));
        let by_id = |id: &str| probes.iter().find(|item| item.id == id).unwrap();
        assert_eq!(by_id("cpu_temp").status, ProbeStatus::Fail);
        assert_eq!(by_id("cpu_fan").status, ProbeStatus::Warn);
        assert_eq!(by_id("gpu_temp").status, ProbeStatus::Unavailable);
        assert_eq!(by_id("battery").status, ProbeStatus::Unavailable);
    }

    #[test]
    fn wireless_probes_report_adapters_from_the_snapshot_and_device_tree() {
        let mut hardware = Hardware::default();
        let mut info = NicInfo::default();
        info.description = "Contoso Wi-Fi 6E".into();
        info.kind = "wifi";
        info.link_speed = 866_000_000;
        hardware.nics = vec![NicStats {
            info: Arc::new(info),
            ..NicStats::default()
        }];
        let snapshot = snapshot_with(hardware);
        let tree = DeviceTree {
            devices: vec![
                node("Contoso Wireless Adapter", "Net", DeviceState::Disabled),
                node("Contoso Bluetooth Radio", "Bluetooth", DeviceState::Problem),
            ],
            ..DeviceTree::default()
        };
        let probes = wireless_probes(Some(&snapshot), Some(&tree));
        let by_id = |id: &str| probes.iter().find(|item| item.id == id).unwrap();
        assert_eq!(by_id("wifi").status, ProbeStatus::Pass);
        assert!(by_id("wifi").detail.contains("866 Mbps"));
        assert_eq!(by_id("adapter").status, ProbeStatus::Warn);
        assert_eq!(by_id("bluetooth").status, ProbeStatus::Fail);
    }

    #[test]
    fn port_probes_group_present_devices_and_ignore_phantoms() {
        let tree = DeviceTree {
            devices: vec![
                node("Contoso USB Controller", "USB", DeviceState::Started),
                node("Contoso Audio", "MEDIA", DeviceState::Started),
                node("Contoso Ethernet", "Net", DeviceState::Started),
                node("Contoso Wireless", "Net", DeviceState::Started),
                node("Contoso NVMe", "DiskDrive", DeviceState::Started),
                node("Contoso Mouse", "Mouse", DeviceState::Started),
                node("Contoso Serial", "Ports", DeviceState::NotPresent),
            ],
            ..DeviceTree::default()
        };
        let probes = port_probes(Some(&tree));
        let by_id = |id: &str| probes.iter().find(|item| item.id == id).unwrap();
        assert_eq!(by_id("usb").status, ProbeStatus::Pass);
        assert_eq!(by_id("usb").detail, "1");
        assert_eq!(by_id("audio").status, ProbeStatus::Pass);
        assert_eq!(by_id("network").status, ProbeStatus::Pass);
        assert_eq!(by_id("storage").status, ProbeStatus::Pass);
        assert_eq!(by_id("input").status, ProbeStatus::Pass);
        assert_eq!(by_id("camera").status, ProbeStatus::Unavailable);
        assert!(
            port_probes(None)
                .iter()
                .all(|item| item.status == ProbeStatus::Unavailable)
        );
    }

    #[test]
    fn touchpad_detection_matches_pointer_names_only() {
        let tree = DeviceTree {
            devices: vec![
                node("Contoso Precision Touchpad", "Mouse", DeviceState::Started),
                node("Contoso Optical Mouse", "Mouse", DeviceState::Started),
                node("Contoso Touchpad", "Mouse", DeviceState::NotPresent),
            ],
            ..DeviceTree::default()
        };
        assert_eq!(
            touchpad_devices(Some(&tree)),
            vec!["Contoso Precision Touchpad".to_string()]
        );
        assert!(touchpad_devices(None).is_empty());
    }
}
