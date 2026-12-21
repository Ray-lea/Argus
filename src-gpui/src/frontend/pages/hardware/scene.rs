//! Painting the 3D vector motherboard: projected boxes with shaded faces,
//! status glow, part decorations, label leaders and the readings shown in
//! the part detail card.
use super::*;
use argus_core::hardware::BoardMetricKind;
use argus_core::tr;
use argus_view_logic::hardware_scene::binding::{board_counts, part_visuals};
use argus_view_logic::hardware_scene::board::annotated_parts;
use argus_view_logic::hardware_scene::{
    Appearance, BoardDetail, Box3, Camera, CircuitZone, ColorRole, CpuReading, Cylinder3,
    DetailColor, DetailShape, DeviceForm, DiskReading, GpuReading, MAX_CPU_SOCKETS, MemoryReading,
    MeshModel, MeshTriangle, NicReading, PartDeco, PartId, PartShape, PartStatus, PartVisual,
    RegionLook, RenderEntry, SceneReadings, ScreenPoint, SurfaceStyle, Vec3, ZoneId, details_for,
    layout_for, sorted_entries, zones_for,
};
use gpui_kit::gpui::{Hsla, PathBuilder, Point, point, rgb};
use std::collections::BTreeMap;

/// A part's painted geometry and visual state for one frame, plus the
/// static board details and the clickable circuit zones.
pub(super) struct SceneModel {
    pub parts: Vec<PartShape>,
    pub details: Vec<BoardDetail>,
    pub zones: Vec<CircuitZone>,
    pub visuals: BTreeMap<PartId, PartVisual>,
    pub form: DeviceForm,
}

/// Reads the live hardware snapshot into the scene's plain readings.
pub(super) fn readings_from_snapshot(snapshot: &argus_core::Snapshot) -> SceneReadings {
    let hardware = &snapshot.hardware;
    let packages = hardware
        .cpu_sensors
        .as_ref()
        .map(|sensors| sensors.packages.as_slice())
        .unwrap_or(&[]);
    let cpu_temperature = packages
        .first()
        .and_then(|package| package.history_celsius())
        .filter(|value| value.is_finite() && (0.0..=150.0).contains(value))
        .or_else(|| {
            hardware
                .cpu_sensors
                .as_ref()
                .and_then(|sensors| sensors.package_celsius)
                .filter(|value| value.is_finite() && (0.0..=150.0).contains(value))
        });
    let socket_count = hardware.cpu.sockets.clamp(1, u32::from(MAX_CPU_SOCKETS)) as usize;
    let cpu_load = Some(snapshot.system.cpu.clamp(0., 100.));
    let cpu_packages: Vec<CpuReading> = (0..socket_count)
        .map(|index| {
            let package = packages.get(index);
            let temperature = package
                .and_then(|package| package.history_celsius())
                .filter(|value| value.is_finite() && (0.0..=150.0).contains(value));
            if index == 0 {
                CpuReading {
                    load: cpu_load,
                    temperature: cpu_temperature.or(temperature),
                    power: hardware
                        .power
                        .package
                        .or_else(|| package.and_then(|package| package.package_watts)),
                }
            } else {
                CpuReading {
                    load: None,
                    temperature,
                    power: package.and_then(|package| package.package_watts),
                }
            }
        })
        .collect();
    let cpu_reading = cpu_packages.first().copied().unwrap_or(CpuReading {
        load: cpu_load,
        temperature: cpu_temperature,
        power: hardware.power.package,
    });
    let memory_ratio = (snapshot.system.mem_total > 0).then(|| {
        (snapshot.system.mem_used as f32 / snapshot.system.mem_total as f32).clamp(0., 1.)
    });
    let mut nics: Vec<_> = hardware
        .nics
        .iter()
        .filter(|nic| nic.info.kind != "virtual")
        .collect();
    if nics.is_empty() {
        nics = hardware.nics.iter().collect();
    }
    SceneReadings {
        cpu: cpu_reading,
        cpu_packages,
        memory: MemoryReading {
            slots_total: hardware.memory.slots_total.min(u32::from(u8::MAX)) as u8,
            slots_used: hardware.memory.slots_used.min(u32::from(u8::MAX)) as u8,
            used_ratio: memory_ratio,
        },
        disks: hardware
            .disks
            .iter()
            .map(|disk| DiskReading {
                active: disk.active,
                temperature: disk.temperature,
                warning: disk.temperature_warning,
            })
            .collect(),
        gpus: hardware
            .gpus
            .iter()
            .map(|gpu| GpuReading {
                util: Some(gpu.util),
                temperature: gpu.temperature,
                fan_rpm: gpu.fan_rpm,
            })
            .collect(),
        nics: nics
            .iter()
            .map(|nic| NicReading {
                link_speed: nic.info.link_speed,
                rx: nic.rx,
                tx: nic.tx,
            })
            .collect(),
    }
}

/// The board layout and part visuals for the current snapshot. An imported
/// custom model replaces the built-in geometry while the visuals still bind
/// to the same part ids.
pub(super) fn scene_model(
    snapshot: Option<&argus_core::Snapshot>,
    overrides: &[(PartId, PartStatus)],
    custom: Option<&argus_view_logic::hardware_scene::custom::CustomBoardModel>,
    form: DeviceForm,
) -> SceneModel {
    let readings = snapshot.map(readings_from_snapshot).unwrap_or_default();
    let counts = board_counts(&readings);
    let parts = custom.map_or_else(|| layout_for(form, &counts), |model| model.parts.clone());
    let (details, zones) = if custom.is_some() {
        (Vec::new(), Vec::new())
    } else {
        (details_for(form, &counts), zones_for(form, &counts))
    };
    let mut visuals = part_visuals(&readings, &parts);
    argus_view_logic::hardware_scene::binding::apply_overrides(&mut visuals, overrides);
    SceneModel {
        parts,
        details,
        zones,
        visuals,
        form,
    }
}

fn screen_point(origin: Point<Pixels>, screen: ScreenPoint) -> Point<Pixels> {
    point(origin.x + px(screen.x), origin.y + px(screen.y))
}

/// One face of a box as a viewport polygon, clipped at the near plane so a
/// box near the camera never disappears as a whole.
fn face_polygon(
    camera: &Camera,
    corners: &[Vec3; 8],
    face: [usize; 4],
    width: f32,
    height: f32,
) -> Vec<ScreenPoint> {
    let points = face.map(|index| corners[index]);
    camera.project_polygon(&points, width, height)
}

/// The top face's four corners when all of them project; used for decals and
/// outlines that interpolate across the face.
fn project_quad(
    camera: &Camera,
    corners: &[Vec3; 8],
    width: f32,
    height: f32,
) -> Option<[ScreenPoint; 4]> {
    let mut out = [ScreenPoint { x: 0., y: 0. }; 4];
    for (slot, index) in (4..8).enumerate() {
        out[slot] = camera.project(corners[index], width, height)?;
    }
    Some(out)
}

fn fill_polygon(window: &mut Window, origin: Point<Pixels>, points: &[ScreenPoint], color: Hsla) {
    if points.len() < 3 {
        return;
    }
    let mut path = PathBuilder::fill();
    path.move_to(screen_point(origin, points[0]));
    for point in &points[1..] {
        path.line_to(screen_point(origin, *point));
    }
    path.close();
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

fn stroke_polygon(
    window: &mut Window,
    origin: Point<Pixels>,
    points: &[ScreenPoint],
    width: f32,
    color: Hsla,
    close: bool,
) {
    if points.len() < 2 {
        return;
    }
    let mut path = PathBuilder::stroke(px(width));
    path.move_to(screen_point(origin, points[0]));
    for point in &points[1..] {
        path.line_to(screen_point(origin, *point));
    }
    if close {
        path.close();
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

/// Expands a polygon around its centroid, for a glow halo behind a face.
fn expanded(points: &[ScreenPoint], factor: f32) -> Vec<ScreenPoint> {
    if points.is_empty() {
        return Vec::new();
    }
    let count = points.len() as f32;
    let cx = points.iter().map(|p| p.x).sum::<f32>() / count;
    let cy = points.iter().map(|p| p.y).sum::<f32>() / count;
    points
        .iter()
        .map(|p| ScreenPoint {
            x: cx + (p.x - cx) * factor,
            y: cy + (p.y - cy) * factor,
        })
        .collect()
}

/// A hardware-realistic colour: the board stays dark graphite and the parts
/// keep their metal, plastic and slot tones in both themes. Status problems
/// still recolour a part and glow rings stay theme-driven.
fn role_color(role: ColorRole, palette: &Palette, empty: bool) -> Hsla {
    if empty {
        return rgb(0x15181c).into();
    }
    match role {
        ColorRole::Board => rgb(0x1a1d21).into(),
        ColorRole::Chassis => rgb(0xaeb6c2).into(),
        ColorRole::Socket => rgb(0x1b1e23).into(),
        ColorRole::Chip => rgb(0x2e333b).into(),
        ColorRole::Memory => rgb(0x20262f).into(),
        ColorRole::MemorySlot => rgb(0x0f1114).into(),
        ColorRole::Storage => rgb(0x262b32).into(),
        ColorRole::StorageEmpty => rgb(0x14171b).into(),
        ColorRole::Gpu => rgb(0x252a31).into(),
        ColorRole::GpuEmpty => rgb(0x121417).into(),
        ColorRole::Nic => rgb(0x8b929c).into(),
        ColorRole::Heatsink => rgb(0x24272c).into(),
        ColorRole::Metal => rgb(0x9ba2ac).into(),
        ColorRole::Button => palette.accent,
        ColorRole::Connector => rgb(0x6f767f).into(),
    }
}

/// Converts an appearance colour to a theme colour.
fn look_color(color: [u8; 3]) -> Hsla {
    let packed = (u32::from(color[0]) << 16) | (u32::from(color[1]) << 8) | u32::from(color[2]);
    rgb(packed).into()
}

/// Darkens (or lightens) a colour's lightness for shaded faces.
fn shade(color: Hsla, factor: f32) -> Hsla {
    Hsla {
        l: (color.l * factor).clamp(0., 1.),
        ..color
    }
}

/// The realistic colour of a static board detail.
fn detail_color(color: DetailColor) -> Hsla {
    match color {
        DetailColor::Trace => rgb(0x333941).opacity(0.85).into(),
        DetailColor::Silk => rgb(0xd9dee5).opacity(0.5).into(),
        DetailColor::Metal => rgb(0xa8afb9).into(),
        DetailColor::MetalDark => rgb(0x6d747e).into(),
        DetailColor::MetalLight => rgb(0xd2d8e0).into(),
        DetailColor::Heatsink => rgb(0x24272c).into(),
        DetailColor::Inductor => rgb(0x30343a).into(),
        DetailColor::Capacitor => rgb(0x7d848e).into(),
        DetailColor::Chip => rgb(0x1c1f24).into(),
        DetailColor::Plastic => rgb(0x131518).into(),
        DetailColor::Slot => rgb(0x0e1013).into(),
        DetailColor::Pin => rgb(0xc9ced6).into(),
        DetailColor::Gold => rgb(0xc7a24a).into(),
        DetailColor::Red => rgb(0xd9534f).into(),
        DetailColor::Green => rgb(0x4caf6a).into(),
        DetailColor::Blue => rgb(0x3d8bd9).into(),
        DetailColor::Pink => rgb(0xd97fa3).into(),
        DetailColor::Yellow => rgb(0xd9b23d).into(),
        DetailColor::Battery => rgb(0xb9c0c9).into(),
        DetailColor::Dark => rgb(0x0d0f12).into(),
    }
}

fn status_color(base: Hsla, status: PartStatus, palette: &Palette) -> Hsla {
    match status {
        PartStatus::Unknown => base.opacity(0.88),
        PartStatus::Healthy | PartStatus::Busy => base,
        PartStatus::Warn => palette.io,
        PartStatus::Fault => palette.danger,
    }
}

fn glow_color(status: PartStatus, palette: &Palette) -> Option<Hsla> {
    match status {
        PartStatus::Busy => Some(palette.accent),
        PartStatus::Warn => Some(palette.io),
        PartStatus::Fault => Some(palette.danger),
        PartStatus::Unknown | PartStatus::Healthy => None,
    }
}

/// Bilinear point on a projected quad (p0..p3 in ring order).
fn bilinear(quad: &[ScreenPoint; 4], u: f32, v: f32) -> ScreenPoint {
    let top = ScreenPoint {
        x: quad[0].x + (quad[1].x - quad[0].x) * u,
        y: quad[0].y + (quad[1].y - quad[0].y) * u,
    };
    let bottom = ScreenPoint {
        x: quad[3].x + (quad[2].x - quad[3].x) * u,
        y: quad[3].y + (quad[2].y - quad[3].y) * u,
    };
    ScreenPoint {
        x: top.x + (bottom.x - top.x) * v,
        y: top.y + (bottom.y - top.y) * v,
    }
}

fn regular_polygon(
    center: ScreenPoint,
    radius: f32,
    sides: usize,
    rotation: f32,
) -> Vec<ScreenPoint> {
    (0..sides)
        .map(|index| {
            let angle = rotation + std::f32::consts::TAU * index as f32 / sides as f32;
            ScreenPoint {
                x: center.x + radius * angle.cos(),
                y: center.y + radius * angle.sin(),
            }
        })
        .collect()
}

fn top_radius(top: &[ScreenPoint; 4]) -> f32 {
    let center = bilinear(top, 0.5, 0.5);
    let edge = bilinear(top, 0.5, 0.0);
    ((center.x - edge.x).powi(2) + (center.y - edge.y).powi(2))
        .sqrt()
        .max(2.)
        * 0.55
}

#[allow(clippy::too_many_arguments)]
fn paint_fan(
    window: &mut Window,
    origin: Point<Pixels>,
    top: &[ScreenPoint; 4],
    u: f32,
    v: f32,
    scale: f32,
    palette: &Palette,
    visual: &PartVisual,
) {
    let center = bilinear(top, u, v);
    let edge = bilinear(top, u, 0.0);
    let screen_radius = (((center.x - edge.x).powi(2) + (center.y - edge.y).powi(2))
        .sqrt()
        .max(2.)
        * 0.62
        * scale)
        .clamp(3., 42.);
    fill_polygon(
        window,
        origin,
        &regular_polygon(center, screen_radius, 18, 0.),
        palette.background.opacity(0.55),
    );
    let ring = regular_polygon(center, screen_radius, 18, 0.);
    stroke_polygon(window, origin, &ring, 1.25, palette.ink.opacity(0.5), true);
    let rotation = if visual.active { 0.4 } else { 0. };
    for blade in 0..7 {
        let angle = rotation + std::f32::consts::TAU * blade as f32 / 7.;
        let tip = ScreenPoint {
            x: center.x + screen_radius * 0.82 * angle.cos(),
            y: center.y + screen_radius * 0.82 * angle.sin(),
        };
        stroke_polygon(
            window,
            origin,
            &[center, tip],
            1.,
            palette.ink.opacity(0.35),
            false,
        );
    }
    fill_polygon(
        window,
        origin,
        &regular_polygon(center, (screen_radius * 0.22).max(2.), 10, 0.),
        palette.ink.opacity(0.65),
    );
}

fn paint_deco(
    window: &mut Window,
    origin: Point<Pixels>,
    top: &[ScreenPoint; 4],
    volume: &Box3,
    deco: PartDeco,
    palette: &Palette,
    visual: &PartVisual,
) {
    match deco {
        PartDeco::None => {}
        PartDeco::Pins { columns, rows } => {
            let color = palette.background.opacity(0.55);
            for row in 0..rows.max(1) {
                for column in 0..columns.max(1) {
                    let u = 0.12 + 0.76 * column as f32 / (columns.max(1) - 1).max(1) as f32;
                    let v = 0.12 + 0.76 * row as f32 / (rows.max(1) - 1).max(1) as f32;
                    let center = bilinear(top, u, v);
                    let dot = [
                        ScreenPoint {
                            x: center.x - 1.6,
                            y: center.y - 1.6,
                        },
                        ScreenPoint {
                            x: center.x + 1.6,
                            y: center.y - 1.6,
                        },
                        ScreenPoint {
                            x: center.x + 1.6,
                            y: center.y + 1.6,
                        },
                        ScreenPoint {
                            x: center.x - 1.6,
                            y: center.y + 1.6,
                        },
                    ];
                    fill_polygon(window, origin, &dot, color);
                }
            }
        }
        PartDeco::Fins { count } => {
            let color = rgb(0x1c2025).into();
            let color = Hsla { a: 0.5, ..color };
            let count = count.max(1);
            for index in 0..count {
                let t = 0.08 + 0.84 * index as f32 / (count - 1).max(1) as f32;
                let line = if volume.size.x >= volume.size.z {
                    [bilinear(top, t, 0.1), bilinear(top, t, 0.9)]
                } else {
                    [bilinear(top, 0.1, t), bilinear(top, 0.9, t)]
                };
                stroke_polygon(window, origin, &line, 1., color, false);
            }
        }
        PartDeco::Fan { radius } => {
            let scale = (radius / 1.05).clamp(0.5, 1.4);
            if volume.size.x > 6.0 {
                paint_fan(window, origin, top, 0.28, 0.5, scale, palette, visual);
                paint_fan(window, origin, top, 0.72, 0.5, scale, palette, visual);
            } else {
                paint_fan(window, origin, top, 0.5, 0.5, scale, palette, visual);
            }
        }
        PartDeco::Button => {
            let center = bilinear(top, 0.5, 0.5);
            let screen_radius = top_radius(top);
            let ring = regular_polygon(center, screen_radius.min(12.), 16, 0.);
            stroke_polygon(
                window,
                origin,
                &ring,
                1.5,
                palette.on_accent.opacity(0.85),
                true,
            );
            fill_polygon(
                window,
                origin,
                &regular_polygon(center, 2.5, 10, 0.),
                palette.on_accent.opacity(0.9),
            );
        }
        PartDeco::Socket => {
            let inset = [
                bilinear(top, 0.22, 0.25),
                bilinear(top, 0.78, 0.25),
                bilinear(top, 0.78, 0.75),
                bilinear(top, 0.22, 0.75),
            ];
            stroke_polygon(
                window,
                origin,
                &inset,
                1.,
                palette.background.opacity(0.5),
                true,
            );
        }
        PartDeco::Capacitors { .. } => {}
        PartDeco::CpuSocket => {
            let inner = [
                bilinear(top, 0.3, 0.3),
                bilinear(top, 0.7, 0.3),
                bilinear(top, 0.7, 0.7),
                bilinear(top, 0.3, 0.7),
            ];
            fill_polygon(window, origin, &inner, palette.background.opacity(0.28));
            stroke_polygon(window, origin, &inner, 0.9, palette.ink.opacity(0.22), true);
            for (u, v, du, dv) in [
                (0.14, 0.14, 0.08, 0.08),
                (0.86, 0.14, -0.08, 0.08),
                (0.86, 0.86, -0.08, -0.08),
                (0.14, 0.86, 0.08, -0.08),
            ] {
                let corner = bilinear(top, u, v);
                let arm_u = bilinear(top, u + du, v);
                let arm_v = bilinear(top, u, v + dv);
                stroke_polygon(
                    window,
                    origin,
                    &[arm_u, corner, arm_v],
                    1.1,
                    palette.ink.opacity(0.42),
                    false,
                );
            }
            let p = bilinear(top, 0.14, 0.14);
            let tri = [
                p,
                ScreenPoint {
                    x: p.x + 4.,
                    y: p.y,
                },
                ScreenPoint {
                    x: p.x,
                    y: p.y + 4.,
                },
            ];
            fill_polygon(
                window,
                origin,
                &tri,
                detail_color(DetailColor::Gold).opacity(0.85),
            );
        }
        PartDeco::Memory => {
            for u in [0.28, 0.5, 0.72] {
                let line = [bilinear(top, u, 0.06), bilinear(top, u, 0.94)];
                stroke_polygon(window, origin, &line, 0.9, palette.ink.opacity(0.16), false);
            }
            let sticker = [
                bilinear(top, 0.12, 0.32),
                bilinear(top, 0.88, 0.32),
                bilinear(top, 0.88, 0.52),
                bilinear(top, 0.12, 0.52),
            ];
            fill_polygon(
                window,
                origin,
                &sticker,
                detail_color(DetailColor::MetalLight).opacity(0.85),
            );
            let stripe = [
                bilinear(top, 0.12, 0.39),
                bilinear(top, 0.88, 0.39),
                bilinear(top, 0.88, 0.45),
                bilinear(top, 0.12, 0.45),
            ];
            fill_polygon(window, origin, &stripe, palette.accent.opacity(0.65));
        }
        PartDeco::M2 => {
            let sticker = [
                bilinear(top, 0.28, 0.18),
                bilinear(top, 0.62, 0.18),
                bilinear(top, 0.62, 0.82),
                bilinear(top, 0.28, 0.82),
            ];
            fill_polygon(
                window,
                origin,
                &sticker,
                detail_color(DetailColor::MetalLight).opacity(0.75),
            );
            let stripe = [
                bilinear(top, 0.34, 0.3),
                bilinear(top, 0.56, 0.3),
                bilinear(top, 0.56, 0.5),
                bilinear(top, 0.34, 0.5),
            ];
            fill_polygon(window, origin, &stripe, palette.accent.opacity(0.55));
            let center = bilinear(top, 0.92, 0.5);
            let edge = bilinear(top, 0.92, 0.0);
            let radius = (((center.x - edge.x).powi(2) + (center.y - edge.y).powi(2)).sqrt()
                * 0.25)
                .clamp(2., 6.);
            fill_polygon(
                window,
                origin,
                &regular_polygon(center, radius, 10, 0.),
                detail_color(DetailColor::MetalDark),
            );
            stroke_polygon(
                window,
                origin,
                &regular_polygon(center, radius, 10, 0.),
                0.8,
                palette.ink.opacity(0.4),
                true,
            );
        }
        PartDeco::Chipset => {
            let inset = [
                bilinear(top, 0.12, 0.12),
                bilinear(top, 0.88, 0.12),
                bilinear(top, 0.88, 0.88),
                bilinear(top, 0.12, 0.88),
            ];
            fill_polygon(window, origin, &inset, rgb(0x3b414a).into());
            stroke_polygon(window, origin, &inset, 1., palette.ink.opacity(0.3), true);
            let stripe = [
                bilinear(top, 0.12, 0.62),
                bilinear(top, 0.62, 0.12),
                bilinear(top, 0.88, 0.12),
                bilinear(top, 0.38, 0.88),
                bilinear(top, 0.12, 0.88),
            ];
            fill_polygon(window, origin, &stripe, rgb(0x2a2f36).into());
            let center = bilinear(top, 0.55, 0.5);
            let edge = bilinear(top, 0.55, 0.0);
            let radius = (((center.x - edge.x).powi(2) + (center.y - edge.y).powi(2)).sqrt()
                * 0.32)
                .clamp(3., 18.);
            let ring = regular_polygon(center, radius, 20, 0.);
            stroke_polygon(window, origin, &ring, 1.4, palette.ink.opacity(0.45), true);
            fill_polygon(
                window,
                origin,
                &regular_polygon(center, radius * 0.35, 12, 0.),
                palette.ink.opacity(0.35),
            );
        }
        PartDeco::Sata => {
            let notch = [
                bilinear(top, 0.08, 0.3),
                bilinear(top, 0.24, 0.3),
                bilinear(top, 0.24, 0.7),
                bilinear(top, 0.08, 0.7),
            ];
            fill_polygon(
                window,
                origin,
                &notch,
                detail_color(DetailColor::Dark).opacity(0.85),
            );
            let led = bilinear(top, 0.86, 0.3);
            fill_polygon(
                window,
                origin,
                &regular_polygon(led, 2.2, 8, 0.),
                detail_color(DetailColor::Green),
            );
            let line = [bilinear(top, 0.3, 0.5), bilinear(top, 0.75, 0.5)];
            stroke_polygon(window, origin, &line, 0.9, palette.ink.opacity(0.2), false);
        }
        PartDeco::ProArtVrm => {
            let gold = detail_color(DetailColor::Gold);
            let silver = detail_color(DetailColor::MetalLight);
            let inset = [
                bilinear(top, 0.08, 0.08),
                bilinear(top, 0.92, 0.08),
                bilinear(top, 0.92, 0.92),
                bilinear(top, 0.08, 0.92),
            ];
            stroke_polygon(window, origin, &inset, 1.1, gold.opacity(0.75), true);
            for (a, b) in [
                ((0.12, 0.86), (0.56, 0.14)),
                ((0.26, 0.9), (0.7, 0.18)),
                ((0.62, 0.86), (0.88, 0.5)),
            ] {
                stroke_polygon(
                    window,
                    origin,
                    &[bilinear(top, a.0, a.1), bilinear(top, b.0, b.1)],
                    1.1,
                    gold.opacity(0.7),
                    false,
                );
            }
            for t in [0.36, 0.5, 0.64] {
                stroke_polygon(
                    window,
                    origin,
                    &[bilinear(top, 0.14, t), bilinear(top, 0.86, t)],
                    0.7,
                    silver.opacity(0.28),
                    false,
                );
            }
            let logo = [
                bilinear(top, 0.42, 0.52),
                bilinear(top, 0.5, 0.42),
                bilinear(top, 0.58, 0.52),
            ];
            stroke_polygon(window, origin, &logo, 1.2, silver.opacity(0.75), false);
        }
        PartDeco::ProArtBar => {
            let gold = detail_color(DetailColor::Gold);
            let silver = detail_color(DetailColor::MetalLight);
            stroke_polygon(
                window,
                origin,
                &[bilinear(top, 0.05, 0.74), bilinear(top, 0.95, 0.74)],
                1.1,
                gold.opacity(0.8),
                false,
            );
            for index in 0..9 {
                let u = 0.08 + index as f32 * 0.095;
                let line = [bilinear(top, u, 0.34), bilinear(top, u + 0.055, 0.34)];
                stroke_polygon(window, origin, &line, 1.5, silver.opacity(0.55), false);
            }
        }
        PartDeco::ProArtArmor => {
            let gold = detail_color(DetailColor::Gold);
            let silver = detail_color(DetailColor::MetalLight);
            let inset = [
                bilinear(top, 0.04, 0.14),
                bilinear(top, 0.96, 0.14),
                bilinear(top, 0.96, 0.86),
                bilinear(top, 0.04, 0.86),
            ];
            stroke_polygon(window, origin, &inset, 1.1, gold.opacity(0.7), true);
            for (a, b) in [
                ((0.04, 0.14), (0.1, 0.86)),
                ((0.96, 0.14), (0.9, 0.86)),
                ((0.1, 0.5), (0.22, 0.5)),
                ((0.78, 0.5), (0.9, 0.5)),
            ] {
                stroke_polygon(
                    window,
                    origin,
                    &[bilinear(top, a.0, a.1), bilinear(top, b.0, b.1)],
                    1.,
                    gold.opacity(0.65),
                    false,
                );
            }
            let logo = [
                bilinear(top, 0.46, 0.66),
                bilinear(top, 0.5, 0.34),
                bilinear(top, 0.54, 0.66),
            ];
            stroke_polygon(window, origin, &logo, 1.2, silver.opacity(0.7), true);
        }
        PartDeco::ProArtChipset => {
            let gold = detail_color(DetailColor::Gold);
            let silver = detail_color(DetailColor::MetalLight);
            let inset = [
                bilinear(top, 0.1, 0.1),
                bilinear(top, 0.9, 0.1),
                bilinear(top, 0.9, 0.9),
                bilinear(top, 0.1, 0.9),
            ];
            fill_polygon(window, origin, &inset, rgb(0x2d3137).into());
            stroke_polygon(window, origin, &inset, 1.5, gold.opacity(0.85), true);
            // Diagonal silver stripes.
            for offset in [0.0, 0.18, 0.36] {
                let stripe = [
                    bilinear(top, 0.14 + offset, 0.82),
                    bilinear(top, 0.56 + offset, 0.18),
                    bilinear(top, 0.7 + offset, 0.18),
                    bilinear(top, 0.28 + offset, 0.82),
                ];
                fill_polygon(window, origin, &stripe, silver.opacity(0.24));
            }
            // Gold corner triangle and logo chevron.
            let corner = [
                bilinear(top, 0.16, 0.16),
                bilinear(top, 0.3, 0.16),
                bilinear(top, 0.16, 0.3),
            ];
            fill_polygon(window, origin, &corner, gold.opacity(0.9));
            let center = bilinear(top, 0.5, 0.5);
            let edge = bilinear(top, 0.5, 0.0);
            let radius = (((center.x - edge.x).powi(2) + (center.y - edge.y).powi(2)).sqrt() * 0.2)
                .clamp(3., 16.);
            let ring = regular_polygon(center, radius, 18, 0.);
            stroke_polygon(window, origin, &ring, 1.4, gold.opacity(0.85), true);
            let chevron = [
                ScreenPoint {
                    x: center.x - radius * 0.5,
                    y: center.y + radius * 0.25,
                },
                ScreenPoint {
                    x: center.x,
                    y: center.y - radius * 0.4,
                },
                ScreenPoint {
                    x: center.x + radius * 0.5,
                    y: center.y + radius * 0.25,
                },
            ];
            stroke_polygon(window, origin, &chevron, 1.3, gold.opacity(0.9), false);
        }
        // Portable shells are painted by `paint_portable_box` on every box.
        PartDeco::Laptop | PartDeco::Tablet => {}
    }
}

fn project_points(
    camera: &Camera,
    width: f32,
    height: f32,
    points: &[Vec3],
) -> Option<Vec<ScreenPoint>> {
    points
        .iter()
        .map(|point| camera.project(*point, width, height))
        .collect()
}

fn fill_projected(
    window: &mut Window,
    origin: Point<Pixels>,
    camera: &Camera,
    width: f32,
    height: f32,
    points: &[Vec3],
    color: Hsla,
    stroke: Option<(f32, Hsla)>,
) {
    let Some(projected) = project_points(camera, width, height, points) else {
        return;
    };
    fill_polygon(window, origin, &projected, color);
    if let Some((stroke_width, stroke_color)) = stroke {
        stroke_polygon(window, origin, &projected, stroke_width, stroke_color, true);
    }
}

fn stroke_projected(
    window: &mut Window,
    origin: Point<Pixels>,
    camera: &Camera,
    width: f32,
    height: f32,
    points: &[Vec3],
    stroke_width: f32,
    color: Hsla,
    close: bool,
) {
    let Some(projected) = project_points(camera, width, height, points) else {
        return;
    };
    stroke_polygon(window, origin, &projected, stroke_width, color, close);
}

/// Paints the display, keyboard deck or kickstand details on a portable
/// shell box. The shell boxes are ordinary `Chassis` boxes; these details
/// sit just in front of their faces.
fn paint_portable_box(
    window: &mut Window,
    origin: Point<Pixels>,
    camera: &Camera,
    width: f32,
    height: f32,
    volume: &Box3,
    eye: Vec3,
    deco: PartDeco,
) {
    let size = volume.size;
    if size.y > 10.0 && size.z < 1.5 && size.x > 10.0 {
        paint_display(window, origin, camera, width, height, volume, eye, deco);
    } else if size.y < 1.0 && size.x > 15.0 && size.z > 4.0 {
        paint_keyboard_deck(window, origin, camera, width, height, volume);
    } else if size.y > 5.0 && size.z < 1.0 {
        paint_kickstand(window, origin, camera, width, height, volume);
    }
}

/// Paints the screen (or the back of the lid) on an upright display box.
fn paint_display(
    window: &mut Window,
    origin: Point<Pixels>,
    camera: &Camera,
    width: f32,
    height: f32,
    volume: &Box3,
    eye: Vec3,
    deco: PartDeco,
) {
    let (min, max) = (volume.min(), volume.max());
    let front = eye.z > volume.center.z;
    let z = if front { max.z + 0.03 } else { min.z - 0.03 };
    let inset_x = (max.x - min.x) * 0.04;
    let inset_y = (max.y - min.y) * 0.05;
    let (x0, x1) = (min.x + inset_x, max.x - inset_x);
    let (y0, y1) = (min.y + inset_y, max.y - inset_y);
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let center_3d = Vec3::new((x0 + x1) * 0.5, (y0 + y1) * 0.5, z);
    let Some(center) = camera.project(center_3d, width, height) else {
        return;
    };
    let half_width = match (
        camera.project(Vec3::new(x0, (y0 + y1) * 0.5, z), width, height),
        camera.project(Vec3::new(x1, (y0 + y1) * 0.5, z), width, height),
    ) {
        (Some(left), Some(right)) => {
            ((right.x - left.x).powi(2) + (right.y - left.y).powi(2)).sqrt() * 0.5
        }
        _ => 0.,
    };
    let white: Hsla = rgb(0xffffff).into();
    if front {
        let panel = [
            Vec3::new(x0, y0, z),
            Vec3::new(x1, y0, z),
            Vec3::new(x1, y1, z),
            Vec3::new(x0, y1, z),
        ];
        let screen: Hsla = rgb(0x0d1722).into();
        fill_projected(
            window,
            origin,
            camera,
            width,
            height,
            &panel,
            screen,
            Some((1., white.opacity(0.18))),
        );
        // A soft glare across the upper-left of the panel.
        let glare = [
            Vec3::new(x0 + (x1 - x0) * 0.06, y0 + (y1 - y0) * 0.5, z + 0.01),
            Vec3::new(x0 + (x1 - x0) * 0.38, y1 - (y1 - y0) * 0.08, z + 0.01),
            Vec3::new(x0 + (x1 - x0) * 0.52, y1 - (y1 - y0) * 0.08, z + 0.01),
            Vec3::new(x0 + (x1 - x0) * 0.2, y0 + (y1 - y0) * 0.5, z + 0.01),
        ];
        fill_projected(
            window,
            origin,
            camera,
            width,
            height,
            &glare,
            white.opacity(0.06),
            None,
        );
        match deco {
            PartDeco::Laptop => {
                let radius = (half_width * 0.085).max(2.);
                let body = regular_polygon(center, radius, 24, 0.);
                fill_polygon(window, origin, &body, white.opacity(0.78));
                let leaf_center = ScreenPoint {
                    x: center.x + radius * 0.28,
                    y: center.y - radius * 1.12,
                };
                let leaf = regular_polygon(leaf_center, radius * 0.36, 12, 0.6);
                fill_polygon(window, origin, &leaf, white.opacity(0.78));
            }
            PartDeco::Tablet => {
                let pane = (half_width * 0.11).max(2.5);
                let offset = pane * 0.62;
                let panes: Hsla = rgb(0x3b9cff).into();
                let panes = panes.opacity(0.92);
                for (dx, dy) in [(-1., -1.), (1., -1.), (-1., 1.), (1., 1.)] {
                    let x = center.x + dx * offset;
                    let y = center.y + dy * offset;
                    let quad = [
                        ScreenPoint {
                            x: x - pane * 0.5,
                            y: y - pane * 0.5,
                        },
                        ScreenPoint {
                            x: x + pane * 0.5,
                            y: y - pane * 0.5,
                        },
                        ScreenPoint {
                            x: x + pane * 0.5,
                            y: y + pane * 0.5,
                        },
                        ScreenPoint {
                            x: x - pane * 0.5,
                            y: y + pane * 0.5,
                        },
                    ];
                    fill_polygon(window, origin, &quad, panes);
                }
            }
            _ => {}
        }
    } else {
        // The back of the lid: a faint logo and the camera dot near the top.
        let radius = (half_width * 0.07).max(2.);
        let ring = regular_polygon(center, radius, 20, 0.);
        stroke_polygon(window, origin, &ring, 1.5, white.opacity(0.38), true);
        if let Some(camera_dot) = camera.project(
            Vec3::new((x0 + x1) * 0.5, y1 - (y1 - y0) * 0.06, z),
            width,
            height,
        ) {
            let dark: Hsla = rgb(0x1a1f26).into();
            let dot = regular_polygon(camera_dot, 1.8, 10, 0.);
            fill_polygon(window, origin, &dot, dark.opacity(0.7));
        }
    }
}

/// Paints the keyboard grid and touchpad on a flat deck or keyboard cover.
fn paint_keyboard_deck(
    window: &mut Window,
    origin: Point<Pixels>,
    camera: &Camera,
    width: f32,
    height: f32,
    volume: &Box3,
) {
    let (min, max) = (volume.min(), volume.max());
    let y = max.y + 0.03;
    let x0 = min.x + 0.9;
    let x1 = max.x - 0.9;
    let z0 = volume.center.z + 0.5;
    let z1 = max.z - 0.5;
    if x1 <= x0 || z1 <= z0 {
        return;
    }
    let span = z1 - z0;
    let key_z1 = z0 + span * 0.62;
    let rows: usize = if span > 5.5 { 4 } else { 3 };
    let cols = 12;
    let gap = 0.08;
    let dark: Hsla = rgb(0x1a1f26).into();
    let key_color = dark.opacity(0.72);
    for row in 0..rows {
        let kz0 = z0 + (key_z1 - z0) * (row as f32 / rows as f32) + gap * 0.5;
        let kz1 = z0 + (key_z1 - z0) * ((row + 1) as f32 / rows as f32) - gap * 0.5;
        for col in 0..cols {
            let kx0 = x0 + (x1 - x0) * (col as f32 / cols as f32) + gap * 0.5;
            let kx1 = x0 + (x1 - x0) * ((col + 1) as f32 / cols as f32) - gap * 0.5;
            let key = [
                Vec3::new(kx0, y, kz0),
                Vec3::new(kx1, y, kz0),
                Vec3::new(kx1, y, kz1),
                Vec3::new(kx0, y, kz1),
            ];
            fill_projected(window, origin, camera, width, height, &key, key_color, None);
        }
    }
    let pad_x0 = volume.center.x - (x1 - x0) * 0.22;
    let pad_x1 = volume.center.x + (x1 - x0) * 0.22;
    let pad_z0 = key_z1 + span * 0.08;
    let pad_z1 = z1;
    if pad_z1 > pad_z0 && pad_x1 > pad_x0 {
        let white: Hsla = rgb(0xffffff).into();
        let black: Hsla = rgb(0x000000).into();
        let pad = [
            Vec3::new(pad_x0, y, pad_z0),
            Vec3::new(pad_x1, y, pad_z0),
            Vec3::new(pad_x1, y, pad_z1),
            Vec3::new(pad_x0, y, pad_z1),
        ];
        fill_projected(
            window,
            origin,
            camera,
            width,
            height,
            &pad,
            black.opacity(0.16),
            Some((1., white.opacity(0.28))),
        );
    }
}

/// Paints a thin frame on the visible face of a kickstand.
fn paint_kickstand(
    window: &mut Window,
    origin: Point<Pixels>,
    camera: &Camera,
    width: f32,
    height: f32,
    volume: &Box3,
) {
    let (min, max) = (volume.min(), volume.max());
    let z = max.z + 0.03;
    let inset = 0.5;
    let frame = [
        Vec3::new(min.x + inset, min.y + inset, z),
        Vec3::new(max.x - inset, min.y + inset, z),
        Vec3::new(max.x - inset, max.y - inset, z),
        Vec3::new(min.x + inset, max.y - inset, z),
    ];
    let white: Hsla = rgb(0xffffff).into();
    stroke_projected(
        window,
        origin,
        camera,
        width,
        height,
        &frame,
        1.,
        white.opacity(0.22),
        true,
    );
}

/// The convex hull of a set of screen points, in order.
fn convex_hull(points: &[ScreenPoint]) -> Vec<ScreenPoint> {
    let mut sorted: Vec<ScreenPoint> = points.to_vec();
    sorted.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    if sorted.len() <= 2 {
        return sorted;
    }
    let cross = |o: ScreenPoint, a: ScreenPoint, b: ScreenPoint| {
        (a.x - o.x) * (b.y - o.y) - (a.y - o.y) * (b.x - o.x)
    };
    let mut lower: Vec<ScreenPoint> = Vec::new();
    for &p in &sorted {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 0. {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper: Vec<ScreenPoint> = Vec::new();
    for &p in sorted.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 0. {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// Paints a solid box: the two side faces facing the camera, then the top.
#[allow(clippy::too_many_arguments)]
fn paint_solid_box(
    window: &mut Window,
    origin: Point<Pixels>,
    camera: &Camera,
    width: f32,
    height: f32,
    volume: &Box3,
    color: Hsla,
    eye: Vec3,
) {
    let corners = volume.corners();
    let center = volume.center;
    if eye.x > center.x {
        fill_polygon(
            window,
            origin,
            &face_polygon(camera, &corners, [1, 2, 6, 5], width, height),
            shade(color, 0.58),
        );
    } else {
        fill_polygon(
            window,
            origin,
            &face_polygon(camera, &corners, [0, 4, 7, 3], width, height),
            shade(color, 0.58),
        );
    }
    if eye.z > center.z {
        fill_polygon(
            window,
            origin,
            &face_polygon(camera, &corners, [3, 7, 6, 2], width, height),
            shade(color, 0.7),
        );
    } else {
        fill_polygon(
            window,
            origin,
            &face_polygon(camera, &corners, [0, 1, 5, 4], width, height),
            shade(color, 0.7),
        );
    }
    let top = face_polygon(camera, &corners, [4, 5, 6, 7], width, height);
    fill_polygon(window, origin, &top, color);
    stroke_polygon(
        window,
        origin,
        &top,
        0.75,
        shade(color, 0.35).opacity(0.55),
        true,
    );
}

/// Paints a vertical cylinder: its silhouette in a shaded side tone, then
/// the visible top cap.
fn paint_cylinder(
    window: &mut Window,
    origin: Point<Pixels>,
    camera: &Camera,
    width: f32,
    height: f32,
    cylinder: &Cylinder3,
    color: Hsla,
) {
    let segments = 14usize;
    let mut top_ring = Vec::with_capacity(segments);
    let mut silhouette = Vec::with_capacity(segments * 2);
    for index in 0..segments {
        let angle = std::f32::consts::TAU * index as f32 / segments as f32;
        let x = cylinder.center.x + cylinder.radius * angle.cos();
        let z = cylinder.center.z + cylinder.radius * angle.sin();
        let top = Vec3::new(x, cylinder.center.y + cylinder.height, z);
        let bottom = Vec3::new(x, cylinder.center.y, z);
        if let (Some(top_point), Some(bottom_point)) = (
            camera.project(top, width, height),
            camera.project(bottom, width, height),
        ) {
            top_ring.push(top_point);
            silhouette.push(top_point);
            silhouette.push(bottom_point);
        }
    }
    if top_ring.len() < 3 {
        return;
    }
    let hull = convex_hull(&silhouette);
    fill_polygon(window, origin, &hull, shade(color, 0.58));
    fill_polygon(window, origin, &top_ring, color);
    stroke_polygon(
        window,
        origin,
        &top_ring,
        0.8,
        shade(color, 0.38).opacity(0.75),
        true,
    );
    // A recessed ring on the top cap makes capacitors and the battery read
    // as metal cans instead of flat discs.
    let top_y = cylinder.center.y + cylinder.height;
    if let (Some(center), Some(edge)) = (
        camera.project(
            Vec3::new(cylinder.center.x, top_y, cylinder.center.z),
            width,
            height,
        ),
        camera.project(
            Vec3::new(
                cylinder.center.x + cylinder.radius,
                top_y,
                cylinder.center.z,
            ),
            width,
            height,
        ),
    ) {
        let radius = ((center.x - edge.x).powi(2) + (center.y - edge.y).powi(2)).sqrt();
        if radius > 2. {
            let ring = regular_polygon(center, radius * 0.55, 12, 0.);
            stroke_polygon(
                window,
                origin,
                &ring,
                0.7,
                shade(color, 0.35).opacity(0.5),
                true,
            );
        }
    }
}

/// Paints a connector's pin grid as small projected squares in one path.
#[allow(clippy::too_many_arguments)]
fn paint_pin_grid(
    window: &mut Window,
    origin: Point<Pixels>,
    camera: &Camera,
    width: f32,
    height: f32,
    center: Vec3,
    columns: u8,
    rows: u8,
    pitch_x: f32,
    pitch_z: f32,
    pin: f32,
    color: Hsla,
) {
    let columns = columns.max(1);
    let rows = rows.max(1);
    let half = pin * 0.5;
    let mut path = PathBuilder::fill();
    let mut any = false;
    for row in 0..rows {
        for column in 0..columns {
            let x = center.x + (column as f32 - (columns as f32 - 1.) * 0.5) * pitch_x;
            let z = center.z + (row as f32 - (rows as f32 - 1.) * 0.5) * pitch_z;
            let corners = [
                Vec3::new(x - half, center.y, z - half),
                Vec3::new(x + half, center.y, z - half),
                Vec3::new(x + half, center.y, z + half),
                Vec3::new(x - half, center.y, z + half),
            ];
            let projected: Option<Vec<ScreenPoint>> = corners
                .iter()
                .map(|corner| camera.project(*corner, width, height))
                .collect();
            let Some(points) = projected else {
                continue;
            };
            path.move_to(screen_point(origin, points[0]));
            for point in &points[1..] {
                path.line_to(screen_point(origin, *point));
            }
            path.close();
            any = true;
        }
    }
    if any && let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

/// Paints the copper traces and silkscreen lines flat on the board, batched
/// into one stroke path per colour.
fn paint_detail_lines(
    window: &mut Window,
    origin: Point<Pixels>,
    camera: &Camera,
    width: f32,
    height: f32,
    details: &[BoardDetail],
) {
    for (detail_color_kind, stroke_width) in [(DetailColor::Trace, 1.1), (DetailColor::Silk, 0.9)] {
        let mut path = PathBuilder::stroke(px(stroke_width));
        let mut any = false;
        for detail in details
            .iter()
            .filter(|detail| detail.color == detail_color_kind)
        {
            if let DetailShape::Line { from, to, .. } = detail.shape
                && let (Some(a), Some(b)) = (
                    camera.project(from, width, height),
                    camera.project(to, width, height),
                )
            {
                path.move_to(screen_point(origin, a));
                path.line_to(screen_point(origin, b));
                any = true;
            }
        }
        if any && let Ok(path) = path.build() {
            window.paint_path(path, detail_color(detail_color_kind));
        }
    }
}

/// Paints a circuit zone's highlight plate and outline on the board plane.
fn paint_zone_highlight(
    window: &mut Window,
    origin: Point<Pixels>,
    camera: &Camera,
    width: f32,
    height: f32,
    zone: &CircuitZone,
    color: Hsla,
) {
    let [x0, z0, x1, z1] = zone.bounds;
    let y = 0.035;
    let corners = [
        Vec3::new(x0, y, z0),
        Vec3::new(x1, y, z0),
        Vec3::new(x1, y, z1),
        Vec3::new(x0, y, z1),
    ];
    let Some(points) = project_points(camera, width, height, &corners) else {
        return;
    };
    fill_polygon(window, origin, &points, color.opacity(0.12));
    stroke_polygon(window, origin, &points, 1.6, color.opacity(0.92), true);
}

/// Default hardware tones assigned to mesh regions without an explicit
/// colour, chosen from a stable hash of the region name.
fn mesh_tone(index: usize, name: &str) -> Hsla {
    const TONES: [[u8; 3]; 8] = [
        [0x8b, 0x93, 0x9e],
        [0x4f, 0x6d, 0x8f],
        [0xb5, 0x92, 0x4a],
        [0x4a, 0x8a, 0x6b],
        [0x9a, 0x5b, 0x5b],
        [0x6c, 0x63, 0xa8],
        [0x5d, 0x8f, 0x9e],
        [0xa8, 0x8f, 0x77],
    ];
    let mut hash = index.wrapping_mul(31);
    for byte in name.bytes() {
        hash = hash.wrapping_mul(131).wrapping_add(usize::from(byte));
    }
    look_color(TONES[hash % TONES.len()])
}

/// The resolved colour and surface style of one imported mesh region.
fn mesh_region_look(
    mesh: &MeshModel,
    index: usize,
    appearance: &Appearance,
) -> (Hsla, SurfaceStyle) {
    let Some(region) = mesh.regions.get(index) else {
        return (look_color([0x8b, 0x93, 0x9e]), SurfaceStyle::Matte);
    };
    let look = appearance.region(&region.name).copied().unwrap_or_default();
    let color = look
        .color
        .map(look_color)
        .or_else(|| region.color.map(look_color))
        .unwrap_or_else(|| mesh_tone(index, &region.name));
    let style = look.style.unwrap_or(SurfaceStyle::Matte);
    (color, style)
}

/// Paints an imported 3D mesh as depth-sorted, shaded vector triangles with
/// per-region colour and surface style effects (metal sheen, glass, emissive
/// glow and wireframe).
#[allow(clippy::too_many_arguments)]
fn paint_mesh(
    window: &mut Window,
    origin: Point<Pixels>,
    camera: &Camera,
    width: f32,
    height: f32,
    mesh: &MeshModel,
    appearance: &Appearance,
    hover_region: Option<usize>,
    selected_region: Option<usize>,
    palette: &Palette,
) {
    struct Face<'a> {
        region: usize,
        tri: &'a MeshTriangle,
        depth: f32,
        points: [ScreenPoint; 3],
    }
    let light = Vec3::new(-0.35, 0.82, 0.45).normalized();
    let mut faces: Vec<Face> = Vec::with_capacity(mesh.triangle_count());
    for (index, region) in mesh.regions.iter().enumerate() {
        for tri in &region.triangles {
            let (Some(a), Some(b), Some(c)) = (
                camera.project_depth(tri.a, width, height),
                camera.project_depth(tri.b, width, height),
                camera.project_depth(tri.c, width, height),
            ) else {
                continue;
            };
            faces.push(Face {
                region: index,
                tri,
                depth: (a.1 + b.1 + c.1) / 3.,
                points: [a.0, b.0, c.0],
            });
        }
    }
    faces.sort_by(|a, b| b.depth.total_cmp(&a.depth));
    let looks: Vec<(Hsla, SurfaceStyle)> = (0..mesh.regions.len())
        .map(|index| mesh_region_look(mesh, index, appearance))
        .collect();
    let highlight = detail_color(DetailColor::MetalLight);
    for face in &faces {
        let (base, style) = looks[face.region];
        let facing = face.tri.normal.dot(light).abs().clamp(0., 1.);
        let brightness = match style {
            SurfaceStyle::Metal => 0.42 + 0.95 * facing,
            SurfaceStyle::Emissive => 1.05,
            SurfaceStyle::Glass => 0.72 + 0.35 * facing,
            SurfaceStyle::Matte | SurfaceStyle::Wireframe => 0.55 + 0.5 * facing,
        };
        let mut color = shade(base, brightness);
        if style == SurfaceStyle::Emissive {
            color = Hsla {
                l: (color.l + 0.12).min(1.),
                ..color
            };
        }
        match style {
            SurfaceStyle::Glass => fill_polygon(window, origin, &face.points, color.opacity(0.5)),
            SurfaceStyle::Wireframe => {
                fill_polygon(window, origin, &face.points, color.opacity(0.12))
            }
            SurfaceStyle::Emissive => {
                fill_polygon(
                    window,
                    origin,
                    &expanded(&face.points, 1.35),
                    base.opacity(0.22),
                );
                fill_polygon(window, origin, &face.points, color.opacity(0.92));
            }
            SurfaceStyle::Matte | SurfaceStyle::Metal => {
                fill_polygon(window, origin, &face.points, color)
            }
        }
        let stroke = match style {
            SurfaceStyle::Wireframe => Some((1.3, color.opacity(0.95))),
            SurfaceStyle::Emissive => Some((1.0, color.opacity(0.85))),
            SurfaceStyle::Glass => Some((0.9, highlight.opacity(0.55))),
            SurfaceStyle::Metal => Some((0.8, highlight.opacity(0.32))),
            SurfaceStyle::Matte => Some((0.5, palette.stroke_strong.opacity(0.18))),
        };
        if let Some((stroke_width, stroke_color)) = stroke {
            stroke_polygon(
                window,
                origin,
                &face.points,
                stroke_width,
                stroke_color,
                true,
            );
        }
        if hover_region == Some(face.region) {
            fill_polygon(window, origin, &face.points, palette.ink.opacity(0.14));
            stroke_polygon(
                window,
                origin,
                &face.points,
                1.2,
                palette.ink.opacity(0.75),
                true,
            );
        }
        if selected_region == Some(face.region) {
            fill_polygon(window, origin, &face.points, palette.accent.opacity(0.16));
            stroke_polygon(
                window,
                origin,
                &face.points,
                1.4,
                palette.accent.opacity(0.95),
                true,
            );
        }
    }
    // A marker ring on the hovered or selected region's anchor.
    for (region, color, radius) in [
        (hover_region, palette.ink.opacity(0.8), 7.),
        (selected_region, palette.accent, 10.),
    ] {
        let Some(index) = region else {
            continue;
        };
        let Some(region) = mesh.regions.get(index) else {
            continue;
        };
        if let Some(center) = camera.project(region.anchor, width, height) {
            stroke_polygon(
                window,
                origin,
                &regular_polygon(center, radius, 20, 0.),
                1.6,
                color,
                true,
            );
            fill_polygon(window, origin, &regular_polygon(center, 2.5, 10, 0.), color);
        }
    }
}

/// Paints the whole board inside `bounds`. When an imported 3D model is
/// present it replaces the built-in board and is painted as a shaded vector
/// mesh with the chosen surface styles.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_scene(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    model: &SceneModel,
    camera: &Camera,
    hover: Option<PartId>,
    selected: Option<PartId>,
    hover_zone: Option<ZoneId>,
    selected_zone: Option<ZoneId>,
    mesh: Option<&MeshModel>,
    appearance: &Appearance,
    hover_region: Option<usize>,
    selected_region: Option<usize>,
    palette: &Palette,
) {
    let width = f32::from(bounds.size.width);
    let height = f32::from(bounds.size.height);
    if width < 2. || height < 2. {
        return;
    }
    let origin = bounds.origin;
    if let Some(mesh) = mesh {
        paint_mesh(
            window,
            origin,
            camera,
            width,
            height,
            mesh,
            appearance,
            hover_region,
            selected_region,
            palette,
        );
        return;
    }
    let eye = camera.eye();
    let role_of = |part: PartId| {
        model
            .parts
            .iter()
            .find(|shape| shape.id == part)
            .map(|shape| (shape.role, shape.empty, shape.deco))
    };
    // The PCB first, as an opaque ProArt-black slab: the two sides facing the
    // camera, then the top face with mounting holes and the static traces
    // and silkscreen before any 3D part.
    let board_look = appearance.part("board").copied();
    let pcb_top: Hsla = board_look
        .and_then(|look| look.color)
        .map(look_color)
        .unwrap_or_else(|| rgb(0x1a1d21).into());
    let pcb_side_x: Hsla = shade(pcb_top, 0.55);
    let pcb_side_z: Hsla = shade(pcb_top, 0.72);
    let pcb_edge: Hsla = rgb(0xffffff).into();
    let pcb_edge = Hsla {
        a: 0.22,
        ..pcb_edge
    };
    let pcb_ring: Hsla = rgb(0x8f96a0).into();
    let pcb_hole: Hsla = rgb(0x0b0d10).into();
    for shape in model
        .parts
        .iter()
        .filter(|shape| shape.id == PartId::Board && shape.role == ColorRole::Board)
    {
        for volume in &shape.boxes {
            let corners = volume.corners();
            let center = volume.center;
            if eye.x > center.x {
                fill_polygon(
                    window,
                    origin,
                    &face_polygon(camera, &corners, [1, 2, 6, 5], width, height),
                    pcb_side_x,
                );
            } else {
                fill_polygon(
                    window,
                    origin,
                    &face_polygon(camera, &corners, [0, 4, 7, 3], width, height),
                    pcb_side_x,
                );
            }
            if eye.z > center.z {
                fill_polygon(
                    window,
                    origin,
                    &face_polygon(camera, &corners, [3, 7, 6, 2], width, height),
                    pcb_side_z,
                );
            } else {
                fill_polygon(
                    window,
                    origin,
                    &face_polygon(camera, &corners, [0, 1, 5, 4], width, height),
                    pcb_side_z,
                );
            }
            let top = face_polygon(camera, &corners, [4, 5, 6, 7], width, height);
            fill_polygon(window, origin, &top, pcb_top);
            stroke_polygon(window, origin, &top, 1.25, pcb_edge, true);
            // Mounting holes with silver rings and dark centres.
            for (x, z) in [
                (-10.8, -10.8),
                (10.8, -10.8),
                (10.8, 10.8),
                (-10.8, 10.8),
                (-10.8, 2.4),
                (10.8, 1.5),
                (-6.0, 11.0),
                (5.2, 10.9),
            ] {
                if let Some(center) = camera.project(Vec3::new(x, 0.02, z), width, height) {
                    let ring = regular_polygon(center, 4.4, 16, 0.);
                    fill_polygon(window, origin, &ring, pcb_ring);
                    let hole = regular_polygon(center, 2.6, 14, 0.);
                    fill_polygon(window, origin, &hole, pcb_hole);
                    stroke_polygon(window, origin, &ring, 0.8, pcb_edge, true);
                }
            }
        }
    }
    paint_detail_lines(window, origin, camera, width, height, &model.details);

    // The topmost box of each part carries its decoration; heatsink fins
    // paint on every box of the heatsink.
    let mut top_boxes: BTreeMap<PartId, Box3> = BTreeMap::new();
    for shape in &model.parts {
        if let Some(top) = shape
            .boxes
            .iter()
            .max_by(|a, b| a.center.y.total_cmp(&b.center.y))
        {
            top_boxes.insert(shape.id, *top);
        }
    }
    for entry in sorted_entries(&model.parts, &model.details, camera) {
        match entry {
            RenderEntry::Detail(detail) => match detail.shape {
                DetailShape::Box(volume) => paint_solid_box(
                    window,
                    origin,
                    camera,
                    width,
                    height,
                    &volume,
                    detail_color(detail.color),
                    eye,
                ),
                DetailShape::Cylinder(cylinder) => paint_cylinder(
                    window,
                    origin,
                    camera,
                    width,
                    height,
                    &cylinder,
                    detail_color(detail.color),
                ),
                DetailShape::PinGrid {
                    center,
                    columns,
                    rows,
                    pitch_x,
                    pitch_z,
                    pin,
                } => paint_pin_grid(
                    window,
                    origin,
                    camera,
                    width,
                    height,
                    center,
                    columns,
                    rows,
                    pitch_x,
                    pitch_z,
                    pin,
                    detail_color(detail.color),
                ),
                DetailShape::Line { .. } => {}
            },
            RenderEntry::Part { part, volume } => {
                let Some((role, empty, deco)) = role_of(part) else {
                    continue;
                };
                // The desktop board's PCB is painted above as a closed slab;
                // a portable shell uses the ordinary box pass.
                if part == PartId::Board && role == ColorRole::Board {
                    continue;
                }
                let corners = volume.corners();
                let visual = model
                    .visuals
                    .get(&part)
                    .copied()
                    .unwrap_or_else(PartVisual::unknown);
                let look: Option<RegionLook> = appearance.part(&part.key()).copied();
                let base = match look.and_then(|look| look.color) {
                    Some(custom) => look_color(custom),
                    None => role_color(role, palette, empty),
                };
                let color = if role == ColorRole::Chassis {
                    base
                } else {
                    status_color(base, visual.status, palette)
                };
                let style = look.and_then(|look| look.style);
                let center = volume.center;
                let top = face_polygon(camera, &corners, [4, 5, 6, 7], width, height);
                let top_quad = project_quad(camera, &corners, width, height);
                // Glow behind the part when it is busy or has a problem.
                if let Some(glow) = glow_color(visual.status, palette) {
                    let alpha = (0.08 + 0.24 * visual.intensity).min(0.36);
                    fill_polygon(window, origin, &expanded(&top, 1.12), glow.opacity(alpha));
                }
                if style == Some(SurfaceStyle::Emissive) {
                    fill_polygon(window, origin, &expanded(&top, 1.2), color.opacity(0.22));
                    fill_polygon(window, origin, &expanded(&top, 1.08), color.opacity(0.16));
                }
                let chassis = role == ColorRole::Chassis;
                let mut side_x_color = if chassis {
                    shade(color, 0.82)
                } else if eye.x > center.x {
                    shade(color, 0.58)
                } else {
                    shade(color, 0.72)
                };
                let mut side_z_color = if chassis {
                    shade(color, 0.76)
                } else if eye.z > center.z {
                    shade(color, 0.7)
                } else {
                    shade(color, 0.56)
                };
                match style {
                    Some(SurfaceStyle::Glass) => {
                        side_x_color = Hsla {
                            a: 0.42,
                            ..side_x_color
                        };
                        side_z_color = Hsla {
                            a: 0.42,
                            ..side_z_color
                        };
                    }
                    Some(SurfaceStyle::Wireframe) => {
                        side_x_color = color.opacity(0.06);
                        side_z_color = color.opacity(0.06);
                    }
                    _ => {}
                }
                // Side faces: the two facing the camera.
                if eye.x > center.x {
                    fill_polygon(
                        window,
                        origin,
                        &face_polygon(camera, &corners, [1, 2, 6, 5], width, height),
                        side_x_color,
                    );
                } else {
                    fill_polygon(
                        window,
                        origin,
                        &face_polygon(camera, &corners, [0, 4, 7, 3], width, height),
                        side_x_color,
                    );
                }
                if eye.z > center.z {
                    fill_polygon(
                        window,
                        origin,
                        &face_polygon(camera, &corners, [3, 7, 6, 2], width, height),
                        side_z_color,
                    );
                } else {
                    fill_polygon(
                        window,
                        origin,
                        &face_polygon(camera, &corners, [0, 1, 5, 4], width, height),
                        side_z_color,
                    );
                }
                let top_color = match style {
                    Some(SurfaceStyle::Glass) => color.opacity(0.55),
                    Some(SurfaceStyle::Wireframe) => color.opacity(0.12),
                    Some(SurfaceStyle::Emissive) => color.opacity(0.96),
                    _ if chassis || visual.status != PartStatus::Unknown => color,
                    _ => color.opacity(0.9),
                };
                fill_polygon(window, origin, &top, top_color);
                // A thin outline keeps a part readable on a light theme and
                // when a thin board is seen at a low pitch.
                let outline_color = match style {
                    Some(SurfaceStyle::Metal) => {
                        detail_color(DetailColor::MetalLight).opacity(0.45)
                    }
                    Some(SurfaceStyle::Glass) => {
                        detail_color(DetailColor::MetalLight).opacity(0.65)
                    }
                    Some(SurfaceStyle::Wireframe) => color.opacity(0.95),
                    Some(SurfaceStyle::Emissive) => color.opacity(0.95),
                    _ => palette.stroke_strong.opacity(0.3),
                };
                let outline_width = match style {
                    Some(SurfaceStyle::Wireframe) | Some(SurfaceStyle::Emissive) => 1.5,
                    _ => 1.,
                };
                stroke_polygon(window, origin, &top, outline_width, outline_color, true);
                if model.form != DeviceForm::Board
                    && matches!(deco, PartDeco::Laptop | PartDeco::Tablet)
                {
                    paint_portable_box(window, origin, camera, width, height, &volume, eye, deco);
                } else if let Some(quad) = top_quad
                    && (matches!(deco, PartDeco::Fins { .. } | PartDeco::ProArtVrm)
                        || top_boxes.get(&part) == Some(&volume))
                {
                    paint_deco(window, origin, &quad, &volume, deco, palette, &visual);
                }
                let outline: &[ScreenPoint] = top_quad
                    .as_ref()
                    .map(|quad| quad.as_slice())
                    .unwrap_or(&top);
                // Status outline: a glow for busy/problem parts, plus hover
                // and selection rings.
                if let Some(glow) = glow_color(visual.status, palette) {
                    stroke_polygon(
                        window,
                        origin,
                        outline,
                        1.5,
                        glow.opacity(0.55 + 0.35 * visual.intensity),
                        true,
                    );
                }
                if hover == Some(part) {
                    stroke_polygon(
                        window,
                        origin,
                        outline,
                        1.5,
                        palette.ink.opacity(0.65),
                        true,
                    );
                }
                if selected == Some(part) {
                    stroke_polygon(window, origin, outline, 2., palette.accent, true);
                }
            }
        }
    }
    // Circuit zone highlights on the board plane, under the vector badges.
    for (zone_id, color) in [
        (hover_zone, palette.ink.opacity(0.65)),
        (selected_zone, palette.accent),
    ] {
        let Some(zone_id) = zone_id else {
            continue;
        };
        let Some(zone) = model.zones.iter().find(|zone| zone.id == zone_id) else {
            continue;
        };
        paint_zone_highlight(window, origin, camera, width, height, zone, color);
    }
}

/// One temperature or fan reading pinned beside a spot on the board model.
#[derive(Clone, Debug)]
pub(super) struct ThermalTag {
    /// Stable key for test anchors and overlap handling.
    pub key: String,
    /// The part the reading belongs to, highlighted when it is selected.
    pub part: Option<PartId>,
    /// Board-space point the tag sits beside.
    pub anchor: Vec3,
    pub name: String,
    pub value: String,
}

/// Where a thermal tag sits inside the scene, in viewport pixels.
#[derive(Clone, Debug)]
pub(super) struct ThermalTagPlacement {
    pub key: String,
    pub part: Option<PartId>,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub name: String,
    pub value: String,
}

pub(super) const THERMAL_TAG_HEIGHT: f32 = 20.;

fn valid_temperature(value: Option<f32>) -> Option<f32> {
    value.filter(|value| value.is_finite() && (0.0..=150.0).contains(value))
}

/// A temperature line: one degree with its unit, or an em dash when absent.
fn temperature_text(value: Option<f32>) -> String {
    valid_temperature(value).map_or_else(|| "—".into(), |value| format!("{value:.0} °C"))
}

fn part_anchor(parts: &[PartShape], id: PartId) -> Option<Vec3> {
    parts
        .iter()
        .find(|part| part.id == id && !part.empty)
        .map(|part| part.anchor)
}

/// The board's extent on the board plane (x min, x max, z min, z max), from
/// the board part's boxes or the built-in 24-unit board when it is missing.
fn board_bounds(parts: &[PartShape]) -> (f32, f32, f32, f32) {
    let mut bounds = None::<(f32, f32, f32, f32)>;
    for part in parts.iter().filter(|part| part.id == PartId::Board) {
        for b in &part.boxes {
            let (min, max) = (b.min(), b.max());
            bounds = Some(match bounds {
                Some((x0, x1, z0, z1)) => {
                    (x0.min(min.x), x1.max(max.x), z0.min(min.z), z1.max(max.z))
                }
                None => (min.x, max.x, min.z, max.z),
            });
        }
    }
    bounds.unwrap_or((-12., 12., -12., 12.))
}

/// The live temperature and fan readings of the parts that have no label card
/// (VRM, motherboard, board fans), anchored to the part they belong to.
/// Labelled parts carry their readings inside the label card instead.
pub(super) fn thermal_tags(
    snapshot: Option<&argus_core::Snapshot>,
    parts: &[PartShape],
) -> Vec<ThermalTag> {
    let mut tags = Vec::new();
    let (min_x, max_x, min_z, max_z) = board_bounds(parts);
    let board_front = Vec3::new(min_x * 0.95, 0.05, max_z * 0.95);
    let board_back = Vec3::new(max_x * 0.95, 0.05, min_z * 0.95);
    let Some(snapshot) = snapshot else {
        tags.push(ThermalTag {
            key: "board-fans".into(),
            part: Some(PartId::Board),
            anchor: board_back,
            name: label("hardware.thermal.fans"),
            value: "—".into(),
        });
        return tags;
    };
    let hardware = &snapshot.hardware;
    let sensors = hardware.cpu_sensors.as_ref();
    if let Some(sensors) = sensors {
        for metric in &sensors.board_metrics {
            let (part, anchor) = match metric.kind {
                BoardMetricKind::VrmCelsius => (Some(PartId::Vrm), part_anchor(parts, PartId::Vrm)),
                BoardMetricKind::MotherboardCelsius => (Some(PartId::Board), Some(board_front)),
                _ => continue,
            };
            let Some(anchor) = anchor else {
                continue;
            };
            tags.push(ThermalTag {
                key: format!("board-{}", metric.kind.as_str()),
                part,
                anchor,
                name: label(&format!(
                    "performance.cpu.boardMetrics.{}",
                    metric.kind.as_str()
                )),
                value: temperature_text(Some(metric.value)),
            });
        }
    }
    let mut board_fans = Vec::new();
    if let Some(sensors) = sensors {
        for fan in &sensors.board_fans {
            if fan.rpm.is_finite() && fan.rpm >= 0.0 {
                board_fans.push(format!("{:.0} RPM", fan.rpm));
            }
        }
    }
    if !board_fans.is_empty() {
        tags.push(ThermalTag {
            key: "board-fans".into(),
            part: Some(PartId::Board),
            anchor: board_back,
            name: label("hardware.thermal.fans"),
            value: board_fans.join(" · "),
        });
    } else if hardware.gpus.is_empty() {
        tags.push(ThermalTag {
            key: "board-fans".into(),
            part: Some(PartId::Board),
            anchor: board_back,
            name: label("hardware.thermal.fans"),
            value: "—".into(),
        });
    }
    tags
}

/// The label text of a part: the plain category name when one part of that
/// kind is present, numbered (`处理器 1`, `显卡 2`, `存储设备 3`) when several
/// share the category.
pub(super) fn part_display_name(part: PartId, parts: &[PartShape]) -> String {
    let kind_count = |predicate: &dyn Fn(PartId) -> bool| {
        parts
            .iter()
            .filter(|shape| !shape.empty && predicate(shape.id))
            .count()
    };
    match part {
        PartId::Cpu(index) => {
            if kind_count(&|id| matches!(id, PartId::Cpu(_))) > 1 {
                tr!("hardware.part.cpuIndexed", index = index + 1)
            } else {
                label("hardware.part.cpu")
            }
        }
        PartId::Ram(index) => {
            if kind_count(&|id| matches!(id, PartId::Ram(_))) > 1 {
                tr!("hardware.part.memoryIndexed", index = index + 1)
            } else {
                label("hardware.part.memory")
            }
        }
        PartId::Gpu(index) => {
            if kind_count(&|id| matches!(id, PartId::Gpu(_))) > 1 {
                tr!("hardware.part.gpuIndexed", index = index + 1)
            } else {
                label("hardware.part.gpu")
            }
        }
        PartId::M2(_) | PartId::Sata(_) => {
            let m2_bays = argus_view_logic::hardware_scene::board::M2_BAYS;
            let disk_index = match part {
                PartId::M2(index) => index,
                PartId::Sata(index) => m2_bays + index,
                _ => 0,
            };
            let disks = kind_count(&|id| matches!(id, PartId::M2(_) | PartId::Sata(_)));
            if disks > 1 {
                tr!("hardware.part.diskIndexed", index = disk_index + 1)
            } else {
                label("hardware.part.disk")
            }
        }
        other => label(other.label_key()),
    }
}

/// The temperature and fan reading a part's label card carries, if any.
/// Missing sensors show an em dash instead of an invented value.
pub(super) fn part_readings(
    part: PartId,
    snapshot: Option<&argus_core::Snapshot>,
) -> Option<String> {
    let snapshot = snapshot?;
    let hardware = &snapshot.hardware;
    let sensors = hardware.cpu_sensors.as_ref();
    match part {
        PartId::Cpu(index) => {
            let temperature = hardware
                .cpu_sensors
                .as_ref()
                .and_then(|sensors| sensors.packages.get(index as usize))
                .and_then(|package| package.history_celsius())
                .filter(|value| value.is_finite() && (0.0..=150.0).contains(value))
                .or_else(|| {
                    (index == 0).then(|| {
                        sensors
                            .and_then(|sensors| sensors.history_celsius())
                            .filter(|value| value.is_finite() && (0.0..=150.0).contains(value))
                    })?
                });
            Some(temperature_text(temperature))
        }
        PartId::Ram(_) => hardware
            .memory_sensors
            .as_deref()
            .and_then(|sensors| sensors.hottest_celsius())
            .map(|value| temperature_text(Some(value))),
        PartId::M2(index) => Some(temperature_text(
            hardware
                .disks
                .get(index as usize)
                .and_then(|disk| disk.temperature),
        )),
        PartId::Sata(index) => Some(temperature_text(
            hardware
                .disks
                .get((argus_view_logic::hardware_scene::board::M2_BAYS + index) as usize)
                .and_then(|disk| disk.temperature),
        )),
        PartId::Gpu(index) => {
            let gpu = hardware.gpus.get(index as usize)?;
            let temperature = temperature_text(gpu.temperature);
            let mut fan_parts = Vec::new();
            if let Some(rpm) = gpu.fan_rpm {
                fan_parts.push(format!("{rpm} RPM"));
            }
            if let Some(percent) = gpu
                .details
                .as_deref()
                .and_then(|details| details.fan_percent)
                .filter(|value| value.is_finite())
            {
                fan_parts.push(format!("{:.0}%", percent.clamp(0.0, 100.0)));
            }
            let fan = if fan_parts.is_empty() {
                "—".into()
            } else {
                fan_parts.join(" · ")
            };
            Some(format!("{temperature} · {fan}"))
        }
        PartId::Chipset => sensors
            .and_then(|sensors| {
                sensors
                    .board_metrics
                    .iter()
                    .find(|metric| metric.kind == BoardMetricKind::ChipsetCelsius)
            })
            .map(|metric| temperature_text(Some(metric.value))),
        _ => None,
    }
}

/// Projects the thermal tags onto the scene, placing each beside its anchor
/// and nudging overlapping tags and part labels apart.
pub(super) fn thermal_tag_layout(
    tags: &[ThermalTag],
    labels: &[LabelPlacement],
    camera: &Camera,
    width: f32,
    height: f32,
) -> Vec<ThermalTagPlacement> {
    let pad = 6.;
    let mut placed: Vec<ThermalTagPlacement> = Vec::new();
    for tag in tags {
        let Some(anchor) = camera.project(tag.anchor, width, height) else {
            continue;
        };
        if anchor.x < -40. || anchor.x > width + 40. || anchor.y < -40. || anchor.y > height + 40. {
            continue;
        }
        let approx = (tag.name.chars().count() + tag.value.chars().count()) as f32 * 6.5 + 16.;
        let tag_width = approx.clamp(64., 190.);
        let x = (anchor.x + 10.).min(width - pad - tag_width).max(pad);
        let mut y = (anchor.y - 30.).max(pad);
        for _ in 0..16 {
            let overlaps_tag = placed.iter().any(|other| {
                x < other.x + other.width + 4.
                    && x + tag_width + 4. > other.x
                    && y < other.y + THERMAL_TAG_HEIGHT + 2.
                    && y + THERMAL_TAG_HEIGHT + 2. > other.y
            });
            let overlaps_label = labels.iter().any(|label| {
                x < label.x + label.width + 4.
                    && x + tag_width + 4. > label.x
                    && y < label.y + LABEL_HEIGHT + 2.
                    && y + THERMAL_TAG_HEIGHT + 2. > label.y
            });
            if !overlaps_tag && !overlaps_label {
                break;
            }
            y += THERMAL_TAG_HEIGHT + 3.;
        }
        if y + THERMAL_TAG_HEIGHT > height - pad {
            y = (height - pad - THERMAL_TAG_HEIGHT).max(pad);
        }
        placed.push(ThermalTagPlacement {
            key: tag.key.clone(),
            part: tag.part,
            x,
            y,
            width: tag_width,
            name: tag.name.clone(),
            value: tag.value.clone(),
        });
    }
    placed
}

/// Where a part's label card sits inside the scene, in viewport pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct LabelPlacement {
    pub part: PartId,
    pub anchor: ScreenPoint,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub side_left: bool,
}

/// Approximate card size used for placement; the card truncates its name.
/// Wide enough for the name, status and the per-part self-check button.
pub(super) const LABEL_WIDTH: f32 = 216.;
pub(super) const LABEL_HEIGHT: f32 = 24.;

/// Places one label per annotated part, on the side of the board its anchor
/// is on, clamped inside the viewport and kept from overlapping its
/// neighbours.
pub(super) fn label_layout(
    parts: &[PartShape],
    camera: &Camera,
    width: f32,
    height: f32,
) -> Vec<LabelPlacement> {
    let mut labels = Vec::new();
    for id in annotated_parts(parts) {
        let Some(part) = parts.iter().find(|part| part.id == id) else {
            continue;
        };
        let Some(anchor) = camera.project(part.anchor, width, height) else {
            continue;
        };
        if anchor.x < -120. || anchor.x > width + 120. || anchor.y < -60. || anchor.y > height + 60.
        {
            continue;
        }
        labels.push(LabelPlacement {
            part: id,
            anchor,
            x: 0.,
            y: 0.,
            width: LABEL_WIDTH,
            side_left: anchor.x < width * 0.5,
        });
    }
    let pad = 8.;
    let gap = 12.;
    // The board's screen extent: labels sit in columns outside its left and
    // right edges, as on an illustrated diagram, falling back to the anchor's
    // own side when the viewport is too narrow.
    let mut board_left = f32::INFINITY;
    let mut board_right = f32::NEG_INFINITY;
    let (min_x, max_x, min_z, max_z) = board_bounds(parts);
    for corner in [
        Vec3::new(min_x, 0., min_z),
        Vec3::new(max_x, 0., min_z),
        Vec3::new(max_x, 0., max_z),
        Vec3::new(min_x, 0., max_z),
    ] {
        if let Some(point) = camera.project(corner, width, height) {
            board_left = board_left.min(point.x);
            board_right = board_right.max(point.x);
        }
    }
    let max_x = (width - pad - LABEL_WIDTH).max(pad);
    for side_left in [true, false] {
        let mut side: Vec<&mut LabelPlacement> = labels
            .iter_mut()
            .filter(|label| label.side_left == side_left)
            .collect();
        side.sort_by(|a, b| a.anchor.y.total_cmp(&b.anchor.y));
        let mut cursor = pad;
        for label in side {
            let mut y = label.anchor.y - LABEL_HEIGHT * 0.5;
            if y < cursor {
                y = cursor;
            }
            let bottom_limit = (height - pad - LABEL_HEIGHT).max(pad);
            if y > bottom_limit {
                y = bottom_limit;
            }
            label.y = y;
            label.x = if side_left {
                let outside = board_left - gap - LABEL_WIDTH;
                if outside >= pad {
                    outside
                } else {
                    (label.anchor.x - gap - LABEL_WIDTH).max(pad)
                }
            } else {
                let outside = board_right + gap;
                if outside <= max_x {
                    outside
                } else {
                    (label.anchor.x + gap).min(max_x).max(pad)
                }
            };
            cursor = y + LABEL_HEIGHT + 4.;
        }
    }
    labels
}

/// Paints the leader lines and anchor dots under the label cards.
pub(super) fn paint_leaders(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    parts: &[PartShape],
    camera: &Camera,
    palette: &Palette,
) {
    let width = f32::from(bounds.size.width);
    let height = f32::from(bounds.size.height);
    if width < 2. || height < 2. {
        return;
    }
    let origin = bounds.origin;
    for label in label_layout(parts, camera, width, height) {
        let edge = ScreenPoint {
            x: if label.side_left {
                label.x + label.width
            } else {
                label.x
            },
            y: label.y + LABEL_HEIGHT * 0.5,
        };
        stroke_polygon(
            window,
            origin,
            &[label.anchor, edge],
            1.,
            palette.stroke_strong.opacity(0.7),
            false,
        );
        let dot = [
            ScreenPoint {
                x: label.anchor.x,
                y: label.anchor.y - 2.6,
            },
            ScreenPoint {
                x: label.anchor.x + 2.6,
                y: label.anchor.y,
            },
            ScreenPoint {
                x: label.anchor.x,
                y: label.anchor.y + 2.6,
            },
            ScreenPoint {
                x: label.anchor.x - 2.6,
                y: label.anchor.y,
            },
        ];
        fill_polygon(window, origin, &dot, palette.ink.opacity(0.85));
    }
}

fn format_bytes(bytes: u64) -> String {
    argus_view_logic::units::ByteUnit::current().size(bytes as f64)
}

fn format_rate(bytes_per_second: u64) -> String {
    format!("{}/s", format_bytes(bytes_per_second))
}

fn optional_value(value: Option<String>) -> String {
    value.unwrap_or_else(|| "—".into())
}

/// The lines of a part's detail card: its spec line and live reading, from
/// the same snapshot the scene colours it with.
pub(super) fn part_detail(
    part: PartId,
    snapshot: Option<&argus_core::Snapshot>,
    visual: &PartVisual,
) -> (String, String) {
    let Some(snapshot) = snapshot else {
        return (String::new(), String::new());
    };
    let hardware = &snapshot.hardware;
    let spec = match part {
        PartId::Cpu(_) => {
            let cpu = &hardware.cpu;
            let cores = if cpu.performance_cores > 0 && cpu.efficiency_cores > 0 {
                format!("{}P+{}E", cpu.performance_cores, cpu.efficiency_cores)
            } else {
                format!("{}", cpu.cores)
            };
            format!(
                "{} · {}C/{}T\u{a0}·\u{a0}{:.2}\u{a0}GHz",
                cpu.name,
                cores,
                cpu.logical,
                cpu.base_mhz as f32 / 1000.
            )
        }
        PartId::Ram(index) => {
            let memory = &hardware.memory;
            format!(
                "{} {} · {} MT/s · {}/{} · slot {}",
                format_bytes(memory.installed),
                memory.kind.as_deref().unwrap_or(""),
                memory
                    .speed
                    .map_or_else(|| "—".into(), |speed| speed.to_string()),
                memory.slots_used,
                memory.slots_total,
                index + 1,
            )
        }
        PartId::M2(index) => disk_spec(hardware.disks.get(index as usize)),
        PartId::Sata(index) => disk_spec(
            hardware
                .disks
                .get((argus_view_logic::hardware_scene::board::M2_BAYS + index) as usize),
        ),
        PartId::Gpu(index) => hardware
            .gpus
            .get(index as usize)
            .map(|gpu| {
                format!(
                    "{} · {}",
                    gpu.info.name,
                    if gpu.info.dedicated_total > 0 {
                        format_bytes(gpu.info.dedicated_total)
                    } else {
                        "—".into()
                    }
                )
            })
            .unwrap_or_default(),
        PartId::Nic(index) => hardware
            .nics
            .iter()
            .filter(|nic| nic.info.kind != "virtual")
            .nth(index as usize)
            .or_else(|| hardware.nics.get(index as usize))
            .map(|nic| {
                let speed = nic.info.link_speed;
                format!(
                    "{} · {}",
                    nic.info.description,
                    if speed > 0 {
                        format!("{:.1} Gbps", speed as f64 / 1e9)
                    } else {
                        "—".into()
                    }
                )
            })
            .unwrap_or_default(),
        _ => String::new(),
    };
    let live = match part {
        PartId::Cpu(index) => {
            let load = visual
                .load
                .map_or_else(|| "—".into(), |load| format!("{}%", load.round() as i32));
            let power = hardware
                .cpu_sensors
                .as_ref()
                .and_then(|sensors| sensors.packages.get(index as usize))
                .and_then(|package| package.package_watts)
                .or_else(|| (index == 0).then_some(hardware.power.package).flatten())
                .map_or_else(|| "—".into(), |watts| format!("{watts:.1} W"));
            format!(
                "{load} · {} · {power}",
                optional_value(visual.temperature.map(|temp| format!("{temp:.0} °C")))
            )
        }
        PartId::Ram(_) => format!(
            "{}% · {} / {}",
            visual.intensity * 100.,
            format_bytes(snapshot.system.mem_used),
            format_bytes(snapshot.system.mem_total)
        ),
        PartId::M2(index) | PartId::Sata(index) => {
            let disk_index = if matches!(part, PartId::Sata(_)) {
                argus_view_logic::hardware_scene::board::M2_BAYS + index
            } else {
                index
            };
            hardware
                .disks
                .get(disk_index as usize)
                .map(|disk| {
                    format!(
                        "{}% · {} · {} / {}",
                        disk.active.unwrap_or(0.).round() as i32,
                        optional_value(disk.temperature.map(|temp| format!("{temp:.0} °C"))),
                        format_rate(disk.read.unwrap_or(0)),
                        format_rate(disk.write.unwrap_or(0)),
                    )
                })
                .unwrap_or_default()
        }
        PartId::Gpu(index) => hardware
            .gpus
            .get(index as usize)
            .map(|gpu| {
                format!(
                    "{}% · {} · {}",
                    gpu.util.round() as i32,
                    optional_value(gpu.temperature.map(|temp| format!("{temp:.0} °C"))),
                    optional_value(gpu.fan_rpm.map(|rpm| format!("{rpm} RPM")))
                )
            })
            .unwrap_or_default(),
        PartId::Nic(index) => hardware
            .nics
            .iter()
            .filter(|nic| nic.info.kind != "virtual")
            .nth(index as usize)
            .or_else(|| hardware.nics.get(index as usize))
            .map(|nic| format!("↓ {} · ↑ {}", format_rate(nic.rx), format_rate(nic.tx)))
            .unwrap_or_default(),
        _ => String::new(),
    };
    (spec, live)
}

fn disk_spec(disk: Option<&argus_core::hardware::DiskStats>) -> String {
    let Some(disk) = disk else {
        return String::new();
    };
    let volumes = if disk.info.volumes.is_empty() {
        String::new()
    } else {
        format!(" · {}", disk.info.volumes.join(" "))
    };
    format!(
        "{} · {} · {}{}",
        if disk.info.model.is_empty() {
            "—"
        } else {
            disk.info.model.as_str()
        },
        format_bytes(disk.info.size),
        disk.info.bus,
        volumes
    )
}

/// The localized name of a status.
pub(super) fn status_label(status: PartStatus) -> String {
    match status {
        PartStatus::Unknown => label("hardware.state.unknown"),
        PartStatus::Healthy => label("hardware.state.healthy"),
        PartStatus::Busy => label("hardware.state.busy"),
        PartStatus::Warn => label("hardware.state.warn"),
        PartStatus::Fault => label("hardware.state.fault"),
    }
}

/// The palette colour a status is written in.
pub(super) fn status_tint(status: PartStatus, palette: &Palette) -> Hsla {
    match status {
        PartStatus::Unknown => palette.faint,
        PartStatus::Healthy => palette.network,
        PartStatus::Busy => palette.accent,
        PartStatus::Warn => palette.io,
        PartStatus::Fault => palette.danger,
    }
}
