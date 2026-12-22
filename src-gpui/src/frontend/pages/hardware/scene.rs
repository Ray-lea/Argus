//! Painting the 3D vector motherboard: projected boxes with shaded faces,
//! status glow, part decorations, label leaders and the readings shown in
//! the part detail card.
use super::*;
use argus_core::hardware::BoardMetricKind;
use argus_core::tr;
use argus_view_logic::hardware_scene::binding::{board_counts, part_visuals};
use argus_view_logic::hardware_scene::board::annotated_parts_for_view;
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

/// The axis-aligned bounds of every box in the model, for fitting the camera.
pub(super) fn model_bounds(model: &SceneModel) -> Option<(Vec3, Vec3)> {
    let mut min = Vec3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY);
    let mut max = Vec3::new(f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
    for part in &model.parts {
        for volume in &part.boxes {
            let (lo, hi) = (volume.min(), volume.max());
            min = Vec3::new(min.x.min(lo.x), min.y.min(lo.y), min.z.min(lo.z));
            max = Vec3::new(max.x.max(hi.x), max.y.max(hi.y), max.z.max(hi.z));
        }
    }
    (min.x.is_finite() && max.x.is_finite()).then_some((min, max))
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

/// Projects any four-corner face of a box into its screen-space quad.
/// `face` must list the four corner indices (from `Box3::corners()`) in
/// counter-clockwise order when viewed from outside the box.
fn project_quad_face(
    camera: &Camera,
    corners: &[Vec3; 8],
    face: [usize; 4],
    width: f32,
    height: f32,
) -> Option<[ScreenPoint; 4]> {
    let mut out = [ScreenPoint { x: 0., y: 0. }; 4];
    for (slot, &index) in face.iter().enumerate() {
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

fn regular_ellipse(center: ScreenPoint, rx: f32, ry: f32, sides: usize) -> Vec<ScreenPoint> {
    (0..sides)
        .map(|index| {
            let angle = std::f32::consts::TAU * index as f32 / sides as f32;
            ScreenPoint {
                x: center.x + rx * angle.cos(),
                y: center.y + ry * angle.sin(),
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

#[allow(clippy::too_many_arguments)]
fn paint_deco(
    window: &mut Window,
    origin: Point<Pixels>,
    top: &[ScreenPoint; 4],
    volume: &Box3,
    deco: PartDeco,
    palette: &Palette,
    visual: &PartVisual,
    camera: &Camera,
    width: f32,
    height: f32,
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
                if visual.active {
                    palette.accent
                } else {
                    detail_color(DetailColor::Dark)
                },
            );
            let line = [bilinear(top, 0.3, 0.5), bilinear(top, 0.75, 0.5)];
            stroke_polygon(window, origin, &line, 0.9, palette.ink.opacity(0.2), false);
            if camera.eye().x > volume.center.x {
                let corners = volume.corners();
                if let Some(face) = project_quad_face(camera, &corners, [1, 2, 6, 5], width, height)
                {
                    let shell = [
                        bilinear(&face, 0.06, 0.1),
                        bilinear(&face, 0.94, 0.1),
                        bilinear(&face, 0.94, 0.9),
                        bilinear(&face, 0.06, 0.9),
                    ];
                    fill_polygon(
                        window,
                        origin,
                        &shell,
                        detail_color(DetailColor::MetalLight).opacity(0.85),
                    );
                    let cavity = [
                        bilinear(&face, 0.18, 0.22),
                        bilinear(&face, 0.82, 0.22),
                        bilinear(&face, 0.82, 0.78),
                        bilinear(&face, 0.18, 0.78),
                    ];
                    fill_polygon(window, origin, &cavity, rgb(0x111317).into());
                    let contact = [
                        bilinear(&face, 0.25, 0.47),
                        bilinear(&face, 0.75, 0.47),
                        bilinear(&face, 0.75, 0.54),
                        bilinear(&face, 0.25, 0.54),
                    ];
                    fill_polygon(
                        window,
                        origin,
                        &contact,
                        detail_color(DetailColor::Metal).opacity(0.8),
                    );
                    stroke_polygon(window, origin, &shell, 0.8, palette.ink.opacity(0.35), true);
                }
            }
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
        // --- Rear I/O panel decorations -------------------------------------
        // The shield and every port protrudes left of the PCB and opens
        // toward x negative, so we project the left face (x min, indices
        // [0, 3, 7, 4]) and bilinear-interpolate decals onto it.
        PartDeco::ProArtRearShield => {
            // Metallic brushed backdrop — a slightly inset plate so the PCB
            // edge shows as a dark bezel around it.
            let corners = volume.corners();
            let Some(rear) = project_quad_face(camera, &corners, [0, 3, 7, 4], width, height)
            else {
                return;
            };
            let metal = detail_color(DetailColor::MetalLight);
            let ink = palette.ink;
            // Brushed metal plate with slight inset bezel.
            let plate = [
                bilinear(&rear, 0.04, 0.03),
                bilinear(&rear, 0.96, 0.03),
                bilinear(&rear, 0.96, 0.97),
                bilinear(&rear, 0.04, 0.97),
            ];
            fill_polygon(window, origin, &plate, metal.opacity(0.92));
            stroke_polygon(window, origin, &plate, 0.8, ink.opacity(0.25), true);
            // Subtle brushed streaks.
            for t in 0..16 {
                let v = 0.08 + t as f32 * 0.054;
                let line = [bilinear(&rear, 0.06, v), bilinear(&rear, 0.94, v)];
                stroke_polygon(window, origin, &line, 0.4, ink.opacity(0.07), false);
            }
            // Vertical ProArt gold logo strip along the left edge of the plate.
            let gold = detail_color(DetailColor::Gold);
            let logo = [
                bilinear(&rear, 0.07, 0.06),
                bilinear(&rear, 0.13, 0.06),
                bilinear(&rear, 0.13, 0.94),
                bilinear(&rear, 0.07, 0.94),
            ];
            fill_polygon(window, origin, &logo, gold.opacity(0.85));
            // Gold dividing line between ProArt strip and ports area.
            let rule = [bilinear(&rear, 0.15, 0.05), bilinear(&rear, 0.15, 0.95)];
            stroke_polygon(window, origin, &rule, 0.8, gold.opacity(0.7), false);
        }
        PartDeco::IoAntenna => {
            let corners = volume.corners();
            let Some(rear) = project_quad_face(camera, &corners, [0, 3, 7, 4], width, height)
            else {
                return;
            };
            let gold = detail_color(DetailColor::Gold);
            let center = bilinear(&rear, 0.5, 0.5);
            let edge = bilinear(&rear, 0.5, 0.0);
            let r = (((center.x - edge.x).powi(2) + (center.y - edge.y).powi(2)).sqrt() * 0.65)
                .clamp(4., 14.);
            // Gold-plated circular rim with a dark inner hole.
            let ring_outer = regular_polygon(center, r, 24, 0.);
            fill_polygon(window, origin, &ring_outer, gold.opacity(0.9));
            let ring_inner = regular_polygon(center, r * 0.55, 20, 0.);
            fill_polygon(window, origin, &ring_inner, rgb(0x0a0b0d).into());
            stroke_polygon(
                window,
                origin,
                &ring_outer,
                0.8,
                palette.ink.opacity(0.3),
                true,
            );
            stroke_polygon(window, origin, &ring_inner, 0.6, gold.opacity(0.6), true);
        }
        PartDeco::IoAudio { ring_color } => {
            let corners = volume.corners();
            let Some(rear) = project_quad_face(camera, &corners, [0, 3, 7, 4], width, height)
            else {
                return;
            };
            let center = bilinear(&rear, 0.5, 0.5);
            let edge = bilinear(&rear, 0.5, 0.0);
            let r = (((center.x - edge.x).powi(2) + (center.y - edge.y).powi(2)).sqrt() * 0.72)
                .clamp(5., 18.);
            let ring_hsla = Hsla {
                h: ((ring_color >> 16) & 0xff) as f32 / 255.0 * 360.0,
                s: 0.75,
                l: 0.48,
                a: 1.0,
            };
            // Outer plastic rim (dark).
            let outer = regular_polygon(center, r, 24, 0.);
            fill_polygon(window, origin, &outer, rgb(0x1b1d21).into());
            // Coloured ring — the user-facing hallmark of each jack position.
            let ring = regular_polygon(center, r * 0.82, 22, 0.);
            fill_polygon(window, origin, &ring, ring_hsla);
            // Inner socket hole.
            let hole = regular_polygon(center, r * 0.48, 20, 0.);
            fill_polygon(window, origin, &hole, rgb(0x0a0b0d).into());
            stroke_polygon(window, origin, &ring, 0.8, palette.ink.opacity(0.3), true);
        }
        PartDeco::IoBiosFlashback => {
            let corners = volume.corners();
            let Some(rear) = project_quad_face(camera, &corners, [0, 3, 7, 4], width, height)
            else {
                return;
            };
            let face = [
                bilinear(&rear, 0.1, 0.1),
                bilinear(&rear, 0.9, 0.1),
                bilinear(&rear, 0.9, 0.9),
                bilinear(&rear, 0.1, 0.9),
            ];
            fill_polygon(window, origin, &face, rgb(0x242a35).into());
            stroke_polygon(window, origin, &face, 1., palette.ink.opacity(0.45), true);
            // Centred button pad.
            let pad = [
                bilinear(&rear, 0.22, 0.22),
                bilinear(&rear, 0.78, 0.22),
                bilinear(&rear, 0.78, 0.78),
                bilinear(&rear, 0.22, 0.78),
            ];
            fill_polygon(window, origin, &pad, rgb(0x3a4458).into());
            stroke_polygon(window, origin, &pad, 0.8, palette.ink.opacity(0.3), true);
        }
        PartDeco::IoUsbA { inner_color } => {
            let corners = volume.corners();
            let Some(rear) = project_quad_face(camera, &corners, [0, 3, 7, 4], width, height)
            else {
                return;
            };
            // Metallic shell.
            let shell = [
                bilinear(&rear, 0.05, 0.18),
                bilinear(&rear, 0.95, 0.18),
                bilinear(&rear, 0.95, 0.82),
                bilinear(&rear, 0.05, 0.82),
            ];
            fill_polygon(
                window,
                origin,
                &shell,
                detail_color(DetailColor::MetalLight).opacity(0.85),
            );
            stroke_polygon(window, origin, &shell, 0.9, palette.ink.opacity(0.35), true);
            // Cavity (plastic tongue and colour).
            let cavity = [
                bilinear(&rear, 0.15, 0.3),
                bilinear(&rear, 0.85, 0.3),
                bilinear(&rear, 0.85, 0.7),
                bilinear(&rear, 0.15, 0.7),
            ];
            let inner_hsla = Hsla {
                h: ((inner_color >> 16) & 0xff) as f32 / 255.0 * 360.0,
                s: 0.55,
                l: 0.45,
                a: 1.0,
            };
            fill_polygon(window, origin, &cavity, inner_hsla);
            // Inner tongue (the metal contact strip on USB-A).
            let tongue = [
                bilinear(&rear, 0.2, 0.55),
                bilinear(&rear, 0.8, 0.55),
                bilinear(&rear, 0.8, 0.62),
                bilinear(&rear, 0.2, 0.62),
            ];
            fill_polygon(
                window,
                origin,
                &tongue,
                detail_color(DetailColor::Metal).opacity(0.85),
            );
            stroke_polygon(
                window,
                origin,
                &tongue,
                0.5,
                palette.ink.opacity(0.25),
                true,
            );
        }
        PartDeco::IoTypeC => {
            let corners = volume.corners();
            let Some(rear) = project_quad_face(camera, &corners, [0, 3, 7, 4], width, height)
            else {
                return;
            };
            let center = bilinear(&rear, 0.5, 0.5);
            let edge_x = bilinear(&rear, 1.0, 0.5);
            let edge_y = bilinear(&rear, 0.5, 0.0);
            let rx = ((center.x - edge_x.x).powi(2) + (center.y - edge_x.y).powi(2)).sqrt() * 0.55;
            let ry = ((center.x - edge_y.x).powi(2) + (center.y - edge_y.y).powi(2)).sqrt() * 0.45;
            let rx = rx.clamp(6., 18.);
            let ry = ry.clamp(4., 12.);
            // Metallic oval shell — Type-C is symmetric top/bottom.
            let shell = regular_ellipse(center, rx, ry, 28);
            fill_polygon(
                window,
                origin,
                &shell,
                detail_color(DetailColor::MetalLight).opacity(0.85),
            );
            stroke_polygon(window, origin, &shell, 0.9, palette.ink.opacity(0.35), true);
            // Inner cavity.
            let cavity = regular_ellipse(center, rx * 0.6, ry * 0.55, 24);
            fill_polygon(window, origin, &cavity, rgb(0x1a1d22).into());
            // Two contact rows (top and bottom of the oval).
            for row_v in [0.28, 0.72] {
                let row = [bilinear(&rear, 0.28, row_v), bilinear(&rear, 0.72, row_v)];
                stroke_polygon(
                    window,
                    origin,
                    &row,
                    0.8,
                    detail_color(DetailColor::Metal).opacity(0.75),
                    false,
                );
            }
        }
        PartDeco::IoHdmi => {
            let corners = volume.corners();
            let Some(rear) = project_quad_face(camera, &corners, [0, 3, 7, 4], width, height)
            else {
                return;
            };
            // HDMI is a D-shaped trapezoid (wider at the bottom edge).
            let shell = [
                bilinear(&rear, 0.12, 0.18),
                bilinear(&rear, 0.88, 0.18),
                bilinear(&rear, 0.96, 0.82),
                bilinear(&rear, 0.04, 0.82),
            ];
            fill_polygon(
                window,
                origin,
                &shell,
                detail_color(DetailColor::MetalLight).opacity(0.85),
            );
            stroke_polygon(window, origin, &shell, 0.9, palette.ink.opacity(0.35), true);
            // Dark inner cavity.
            let cavity = [
                bilinear(&rear, 0.22, 0.3),
                bilinear(&rear, 0.78, 0.3),
                bilinear(&rear, 0.84, 0.7),
                bilinear(&rear, 0.16, 0.7),
            ];
            fill_polygon(window, origin, &cavity, rgb(0x101318).into());
            // Pin contact strips.
            for t in [0.4, 0.5, 0.6] {
                let line = [bilinear(&rear, 0.28, t), bilinear(&rear, 0.72, t)];
                stroke_polygon(
                    window,
                    origin,
                    &line,
                    0.7,
                    detail_color(DetailColor::Metal).opacity(0.7),
                    false,
                );
            }
        }
        PartDeco::IoDp => {
            let corners = volume.corners();
            let Some(rear) = project_quad_face(camera, &corners, [0, 3, 7, 4], width, height)
            else {
                return;
            };
            // DisplayPort trapezoid — the top edge is narrower than the bottom.
            let shell = [
                bilinear(&rear, 0.25, 0.2),
                bilinear(&rear, 0.75, 0.2),
                bilinear(&rear, 0.95, 0.82),
                bilinear(&rear, 0.05, 0.82),
            ];
            fill_polygon(
                window,
                origin,
                &shell,
                detail_color(DetailColor::MetalLight).opacity(0.85),
            );
            stroke_polygon(window, origin, &shell, 0.9, palette.ink.opacity(0.35), true);
            // Dark inner cavity with its characteristic right-hand notch.
            let cavity = [
                bilinear(&rear, 0.32, 0.3),
                bilinear(&rear, 0.68, 0.3),
                bilinear(&rear, 0.88, 0.55),
                bilinear(&rear, 0.82, 0.72),
                bilinear(&rear, 0.18, 0.72),
                bilinear(&rear, 0.12, 0.55),
            ];
            fill_polygon(window, origin, &cavity, rgb(0x101318).into());
            // A small embossed "DP" logo marker on the metal flange.
            let marker = [
                bilinear(&rear, 0.5, 0.88),
                bilinear(&rear, 0.58, 0.88),
                bilinear(&rear, 0.58, 0.94),
                bilinear(&rear, 0.5, 0.94),
            ];
            fill_polygon(window, origin, &marker, palette.accent.opacity(0.6));
        }
        PartDeco::WifiLabel | PartDeco::ProArtLogo => {
            // These are drawn as static lines on the shield itself instead of
            // per-port decals, so the painter can ignore them here.
        }
        // --- PCB top-side front-panel connectors & power headers -------------
        // All of these sit on the board's top face, so we project the top
        // face of their box (y max) and interpolate the decal onto it.
        PartDeco::Power24Pin { row_length, rows } => {
            let Some(top) = project_quad(camera, &volume.corners(), width, height) else {
                return;
            };
            let dark = rgb(0x121418);
            let gold = detail_color(DetailColor::Gold);
            // Black plastic shroud filling the whole top face with an inset
            // inner rectangle for the pins.
            let shroud = [
                bilinear(&top, 0.02, 0.08),
                bilinear(&top, 0.98, 0.08),
                bilinear(&top, 0.98, 0.92),
                bilinear(&top, 0.02, 0.92),
            ];
            fill_polygon(window, origin, &shroud, dark.into());
            stroke_polygon(
                window,
                origin,
                &shroud,
                0.6,
                palette.ink.opacity(0.25),
                true,
            );
            // Row of pins along the x axis.
            for r in 0..rows {
                let v_center = 0.28 + 0.44 * r as f32;
                for c in 0..row_length {
                    let u_center = 0.08 + 0.84 * c as f32 / (row_length as f32 - 1.0);
                    let pin_pts = [
                        bilinear(&top, u_center - 0.015, v_center - 0.06),
                        bilinear(&top, u_center + 0.015, v_center - 0.06),
                        bilinear(&top, u_center + 0.015, v_center + 0.06),
                        bilinear(&top, u_center - 0.015, v_center + 0.06),
                    ];
                    fill_polygon(window, origin, &pin_pts, detail_color(DetailColor::Metal));
                }
            }
            // Latch notch on one side (ATX standard).
            let notch = [
                bilinear(&top, 0.70, 0.0),
                bilinear(&top, 0.76, 0.0),
                bilinear(&top, 0.76, 0.08),
                bilinear(&top, 0.70, 0.08),
            ];
            fill_polygon(window, origin, &notch, gold.opacity(0.5));
        }
        PartDeco::CpuPower8 => {
            let Some(top) = project_quad(camera, &volume.corners(), width, height) else {
                return;
            };
            let dark = rgb(0x101215);
            let shroud = [
                bilinear(&top, 0.05, 0.05),
                bilinear(&top, 0.95, 0.05),
                bilinear(&top, 0.95, 0.95),
                bilinear(&top, 0.05, 0.95),
            ];
            fill_polygon(window, origin, &shroud, dark.into());
            // Split 4 + 4 connector with a gap in the middle.
            for r in 0..2 {
                let v_center = 0.34 + 0.32 * r as f32;
                for c in 0..4 {
                    let u_center = 0.12 + 0.19 * c as f32 + if c >= 2 { 0.06 } else { 0.0 };
                    let pin_pts = [
                        bilinear(&top, u_center - 0.03, v_center - 0.08),
                        bilinear(&top, u_center + 0.03, v_center - 0.08),
                        bilinear(&top, u_center + 0.03, v_center + 0.08),
                        bilinear(&top, u_center - 0.03, v_center + 0.08),
                    ];
                    fill_polygon(window, origin, &pin_pts, detail_color(DetailColor::Metal));
                }
            }
            stroke_polygon(
                window,
                origin,
                &shroud,
                0.6,
                palette.ink.opacity(0.25),
                true,
            );
        }
        PartDeco::Gen5Aux6 => {
            let Some(top) = project_quad(camera, &volume.corners(), width, height) else {
                return;
            };
            let shroud = [
                bilinear(&top, 0.04, 0.06),
                bilinear(&top, 0.96, 0.06),
                bilinear(&top, 0.96, 0.94),
                bilinear(&top, 0.04, 0.94),
            ];
            fill_polygon(window, origin, &shroud, rgb(0x101215).into());
            for r in 0..2 {
                let v_center = 0.32 + 0.36 * r as f32;
                for c in 0..3 {
                    let u_center = 0.2 + 0.3 * c as f32;
                    let pin_pts = [
                        bilinear(&top, u_center - 0.05, v_center - 0.08),
                        bilinear(&top, u_center + 0.05, v_center - 0.08),
                        bilinear(&top, u_center + 0.05, v_center + 0.08),
                        bilinear(&top, u_center - 0.05, v_center + 0.08),
                    ];
                    fill_polygon(window, origin, &pin_pts, detail_color(DetailColor::Metal));
                }
            }
            stroke_polygon(window, origin, &shroud, 0.6, palette.ink.opacity(0.3), true);
        }
        PartDeco::FrontUsbC => {
            let Some(top) = project_quad(camera, &volume.corners(), width, height) else {
                return;
            };
            let dark = rgb(0x14171c);
            // Oval shroud with rounded corners.
            let shroud_pts: Vec<ScreenPoint> = (0..20)
                .map(|i| {
                    let angle = std::f32::consts::TAU * i as f32 / 20.0;
                    let u = 0.5 + 0.45 * angle.cos();
                    let v = 0.5 + 0.4 * angle.sin();
                    bilinear(&top, u, v)
                })
                .collect();
            fill_polygon(window, origin, &shroud_pts, dark.into());
            // Inner contact rows.
            for v in [0.30, 0.70] {
                stroke_polygon(
                    window,
                    origin,
                    &[bilinear(&top, 0.25, v), bilinear(&top, 0.75, v)],
                    1.0,
                    detail_color(DetailColor::Metal).opacity(0.8),
                    false,
                );
            }
            stroke_polygon(
                window,
                origin,
                &shroud_pts,
                0.6,
                palette.ink.opacity(0.3),
                false,
            );
        }
        PartDeco::FrontUsb3 => {
            let Some(top) = project_quad(camera, &volume.corners(), width, height) else {
                return;
            };
            // Dark plastic pin header.
            let shroud = [
                bilinear(&top, 0.02, 0.08),
                bilinear(&top, 0.98, 0.08),
                bilinear(&top, 0.98, 0.92),
                bilinear(&top, 0.02, 0.92),
            ];
            fill_polygon(window, origin, &shroud, rgb(0x1a1d22).into());
            // Two rows of 10 pins each (19 actual + 1 missing for key).
            for r in 0..2 {
                let v_center = 0.3 + 0.4 * r as f32;
                for c in 0..10 {
                    if r == 0 && c == 5 {
                        // Key pin missing (offset pin 10 indicator omitted).
                        continue;
                    }
                    let u_center = 0.08 + 0.088 * c as f32;
                    let pin = bilinear(&top, u_center, v_center);
                    let hole = regular_polygon(pin, 1.2, 6, 0.);
                    fill_polygon(
                        window,
                        origin,
                        &hole,
                        detail_color(DetailColor::Metal).opacity(0.85),
                    );
                }
            }
            stroke_polygon(window, origin, &shroud, 0.6, palette.ink.opacity(0.3), true);
        }
        PartDeco::FrontUsb2 => {
            let Some(top) = project_quad(camera, &volume.corners(), width, height) else {
                return;
            };
            let shroud = [
                bilinear(&top, 0.02, 0.08),
                bilinear(&top, 0.98, 0.08),
                bilinear(&top, 0.98, 0.92),
                bilinear(&top, 0.02, 0.92),
            ];
            fill_polygon(window, origin, &shroud, rgb(0x1a1d22).into());
            for r in 0..2 {
                let v_center = 0.3 + 0.4 * r as f32;
                for c in 0..5 {
                    let u_center = 0.1 + 0.2 * c as f32;
                    if r == 0 && c == 2 {
                        // Key pin — omitted (9 pins instead of 10).
                        continue;
                    }
                    let pin = bilinear(&top, u_center, v_center);
                    let hole = regular_polygon(pin, 1.1, 6, 0.);
                    fill_polygon(
                        window,
                        origin,
                        &hole,
                        detail_color(DetailColor::Metal).opacity(0.85),
                    );
                }
            }
            stroke_polygon(window, origin, &shroud, 0.6, palette.ink.opacity(0.3), true);
        }
        PartDeco::FanHeader => {
            let Some(top) = project_quad(camera, &volume.corners(), width, height) else {
                return;
            };
            let shroud = [
                bilinear(&top, 0.05, 0.05),
                bilinear(&top, 0.95, 0.05),
                bilinear(&top, 0.95, 0.95),
                bilinear(&top, 0.05, 0.95),
            ];
            fill_polygon(window, origin, &shroud, rgb(0x1a1d22).into());
            // Four pins on one edge, slightly spaced for a 4-pin PWM header.
            for (i, u) in [0.18, 0.40, 0.60, 0.82].iter().enumerate() {
                let v = 0.5;
                let pin = bilinear(&top, *u, v);
                let hole = regular_polygon(pin, if i == 2 { 1.0 } else { 1.2 }, 6, 0.);
                fill_polygon(
                    window,
                    origin,
                    &hole,
                    detail_color(DetailColor::Metal).opacity(0.85),
                );
            }
            stroke_polygon(window, origin, &shroud, 0.6, palette.ink.opacity(0.3), true);
        }
        PartDeco::PinHeader { pins } => {
            let Some(top) = project_quad(camera, &volume.corners(), width, height) else {
                return;
            };
            let shroud = [
                bilinear(&top, 0.04, 0.08),
                bilinear(&top, 0.96, 0.08),
                bilinear(&top, 0.96, 0.92),
                bilinear(&top, 0.04, 0.92),
            ];
            fill_polygon(window, origin, &shroud, rgb(0x1a1d22).into());
            for c in 0..pins {
                let u = 0.12 + 0.76 * c as f32 / (pins as f32 - 1.0);
                let pin = bilinear(&top, u, 0.5);
                let hole = regular_polygon(pin, 1.1, 6, 0.);
                fill_polygon(window, origin, &hole, detail_color(DetailColor::Metal));
            }
            stroke_polygon(window, origin, &shroud, 0.6, palette.ink.opacity(0.3), true);
        }
        PartDeco::CmosBattery => {
            let Some(top) = project_quad(camera, &volume.corners(), width, height) else {
                return;
            };
            // Metal holder ring first.
            let center = bilinear(&top, 0.5, 0.5);
            let edge = bilinear(&top, 0.5, 0.0);
            let r = ((center.x - edge.x).powi(2) + (center.y - edge.y).powi(2)).sqrt() * 0.85;
            let ring = regular_polygon(center, r, 32, 0.);
            fill_polygon(
                window,
                origin,
                &ring,
                detail_color(DetailColor::Metal).opacity(0.7),
            );
            // Flat battery disc (dark grey top).
            let disc = regular_polygon(center, r * 0.65, 28, 0.);
            fill_polygon(window, origin, &disc, rgb(0x3a3d42).into());
            stroke_polygon(window, origin, &ring, 0.8, palette.ink.opacity(0.4), true);
            stroke_polygon(window, origin, &disc, 0.5, palette.ink.opacity(0.3), true);
            // Small positive (+) terminal dot.
            let plus = regular_polygon(center, r * 0.15, 10, 0.);
            fill_polygon(window, origin, &plus, palette.accent.opacity(0.8));
        }
        PartDeco::CrystalSound => {
            let Some(top) = project_quad(camera, &volume.corners(), width, height) else {
                return;
            };
            // Dark metallic audio shielding box.
            let plate = [
                bilinear(&top, 0.02, 0.02),
                bilinear(&top, 0.98, 0.02),
                bilinear(&top, 0.98, 0.98),
                bilinear(&top, 0.02, 0.98),
            ];
            fill_polygon(
                window,
                origin,
                &plate,
                detail_color(DetailColor::Metal).opacity(0.4),
            );
            stroke_polygon(window, origin, &plate, 0.9, palette.ink.opacity(0.3), true);
            // Gold "Crystal Sound" logo block in the top-left corner.
            let gold = detail_color(DetailColor::Gold);
            let logo = [
                bilinear(&top, 0.08, 0.08),
                bilinear(&top, 0.28, 0.08),
                bilinear(&top, 0.28, 0.28),
                bilinear(&top, 0.08, 0.28),
            ];
            fill_polygon(window, origin, &logo, gold.opacity(0.9));
            // Inner circuit detail (small chips scattered on the shield).
            for (u, v, size) in [
                (0.40, 0.20, 0.08),
                (0.60, 0.22, 0.07),
                (0.45, 0.55, 0.10),
                (0.70, 0.65, 0.08),
            ] {
                let chip = [
                    bilinear(&top, u - size / 2., v - size / 2.),
                    bilinear(&top, u + size / 2., v - size / 2.),
                    bilinear(&top, u + size / 2., v + size / 2.),
                    bilinear(&top, u - size / 2., v + size / 2.),
                ];
                fill_polygon(window, origin, &chip, rgb(0x2a2d33).into());
                stroke_polygon(window, origin, &chip, 0.5, palette.ink.opacity(0.3), true);
            }
        }
        PartDeco::AuraHeader { gen2 } => {
            let Some(top) = project_quad(camera, &volume.corners(), width, height) else {
                return;
            };
            let shroud = [
                bilinear(&top, 0.05, 0.15),
                bilinear(&top, 0.95, 0.15),
                bilinear(&top, 0.95, 0.85),
                bilinear(&top, 0.05, 0.85),
            ];
            let color = if gen2 { rgb(0x2a2d33) } else { rgb(0x1a1d22) };
            fill_polygon(window, origin, &shroud, color.into());
            let pins = if gen2 { 4 } else { 3 };
            for c in 0..pins {
                let u = 0.20 + 0.60 * c as f32 / (pins as f32 - 1.0);
                let v = 0.5;
                let pin = bilinear(&top, u, v);
                let hole = regular_polygon(pin, 1.2, 6, 0.);
                let is_data_pin = gen2 && c == 2; // Gen2 addressable data line
                fill_polygon(
                    window,
                    origin,
                    &hole,
                    if is_data_pin {
                        rgb(0xd84a7a).into()
                    } else {
                        detail_color(DetailColor::Metal).opacity(0.85)
                    },
                );
            }
            stroke_polygon(window, origin, &shroud, 0.6, palette.ink.opacity(0.3), true);
        }
        PartDeco::SataPower => {
            let Some(top) = project_quad(camera, &volume.corners(), width, height) else {
                return;
            };
            // 4-pin Molex / SATA power D-shaped shroud.
            let shroud: Vec<ScreenPoint> = (0..24)
                .map(|i| {
                    let angle = std::f32::consts::TAU * i as f32 / 24.0;
                    let u = 0.5 + 0.45 * angle.cos() * 0.9;
                    let v = 0.5 + 0.42 * angle.sin() * if angle.sin() < 0. { 0.7 } else { 1.0 };
                    bilinear(&top, u, v)
                })
                .collect();
            fill_polygon(window, origin, &shroud, rgb(0x121418).into());
            for c in 0..4 {
                let u = 0.2 + 0.2 * c as f32;
                let v = 0.55;
                let pin = bilinear(&top, u, v);
                let hole = regular_polygon(pin, 1.4, 6, 0.);
                fill_polygon(
                    window,
                    origin,
                    &hole,
                    detail_color(DetailColor::Metal).opacity(0.85),
                );
            }
            stroke_polygon(
                window,
                origin,
                &shroud,
                0.6,
                palette.ink.opacity(0.3),
                false,
            );
        }
        PartDeco::FrontButtonCluster => {
            let Some(top) = project_quad(camera, &volume.corners(), width, height) else {
                return;
            };
            let shroud = [
                bilinear(&top, 0.02, 0.05),
                bilinear(&top, 0.98, 0.05),
                bilinear(&top, 0.98, 0.95),
                bilinear(&top, 0.02, 0.95),
            ];
            fill_polygon(window, origin, &shroud, rgb(0x1a1d22).into());
            // Power button (round) on the left.
            let power_center = bilinear(&top, 0.18, 0.5);
            let power = regular_polygon(power_center, 6., 20, 0.);
            fill_polygon(window, origin, &power, rgb(0x2d323a).into());
            stroke_polygon(window, origin, &power, 1.0, palette.ink.opacity(0.4), false);
            // Reset button (small square).
            let reset = [
                bilinear(&top, 0.35, 0.30),
                bilinear(&top, 0.45, 0.30),
                bilinear(&top, 0.45, 0.70),
                bilinear(&top, 0.35, 0.70),
            ];
            fill_polygon(window, origin, &reset, rgb(0x2d323a).into());
            stroke_polygon(window, origin, &reset, 0.8, palette.ink.opacity(0.4), true);
            // POST code 2-digit 7-segment display on the right.
            let post = [
                bilinear(&top, 0.60, 0.35),
                bilinear(&top, 0.92, 0.35),
                bilinear(&top, 0.92, 0.65),
                bilinear(&top, 0.60, 0.65),
            ];
            fill_polygon(window, origin, &post, rgb(0x0a0c10).into());
            stroke_polygon(window, origin, &post, 0.6, palette.ink.opacity(0.5), true);
            stroke_polygon(window, origin, &shroud, 0.8, palette.ink.opacity(0.3), true);
        }
        PartDeco::PcieSlot {
            dark_slot,
            with_armour,
        } => {
            let Some(top) = project_quad(camera, &volume.corners(), width, height) else {
                return;
            };
            let plate: Hsla = if dark_slot {
                rgb(0x15171b).into()
            } else {
                rgb(0x202329).into()
            };
            let channel = [
                bilinear(&top, 0.03, 0.27),
                bilinear(&top, 0.97, 0.27),
                bilinear(&top, 0.97, 0.73),
                bilinear(&top, 0.03, 0.73),
            ];
            fill_polygon(window, origin, &channel, plate);
            let contacts = [
                bilinear(&top, 0.08, 0.43),
                bilinear(&top, 0.84, 0.43),
                bilinear(&top, 0.84, 0.57),
                bilinear(&top, 0.08, 0.57),
            ];
            fill_polygon(
                window,
                origin,
                &contacts,
                detail_color(DetailColor::MetalLight).opacity(0.88),
            );
            let key = [
                bilinear(&top, 0.34, 0.4),
                bilinear(&top, 0.38, 0.4),
                bilinear(&top, 0.38, 0.6),
                bilinear(&top, 0.34, 0.6),
            ];
            fill_polygon(window, origin, &key, rgb(0x101216).into());
            let latch = [
                bilinear(&top, 0.9, 0.16),
                bilinear(&top, 0.98, 0.16),
                bilinear(&top, 0.98, 0.84),
                bilinear(&top, 0.9, 0.84),
            ];
            fill_polygon(
                window,
                origin,
                &latch,
                if with_armour {
                    detail_color(DetailColor::MetalLight).opacity(0.85)
                } else {
                    rgb(0x292d34).into()
                },
            );
            stroke_polygon(
                window,
                origin,
                &channel,
                0.8,
                palette.ink.opacity(0.4),
                true,
            );
        }
        PartDeco::RamSlot => {
            let Some(top) = project_quad(camera, &volume.corners(), width, height) else {
                return;
            };
            let channel = [
                bilinear(&top, 0.08, 0.18),
                bilinear(&top, 0.92, 0.18),
                bilinear(&top, 0.92, 0.82),
                bilinear(&top, 0.08, 0.82),
            ];
            fill_polygon(window, origin, &channel, rgb(0x111317).into());
            stroke_polygon(
                window,
                origin,
                &channel,
                0.8,
                detail_color(DetailColor::Metal).opacity(0.7),
                true,
            );
        }
        // Portable shells are painted by `paint_portable_box` on every box.
        PartDeco::Laptop | PartDeco::MacBook | PartDeco::SurfaceBook | PartDeco::Tablet => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_io_status_indicator(
    window: &mut Window,
    origin: Point<Pixels>,
    camera: &Camera,
    width: f32,
    height: f32,
    volume: &Box3,
    status: PartStatus,
    palette: &Palette,
) {
    if camera.eye().x >= volume.center.x {
        return;
    }
    let radius = (volume.size.y.min(volume.size.z) * 0.12).clamp(0.045, 0.12);
    let x = volume.min().x - 0.015;
    let center_y = volume.max().y - radius * 1.6;
    let center_z = volume.max().z - radius * 1.6;
    let ring: Vec<Vec3> = (0..16)
        .map(|index| {
            let angle = std::f32::consts::TAU * index as f32 / 16.0;
            Vec3::new(
                x,
                center_y + radius * angle.cos(),
                center_z + radius * angle.sin(),
            )
        })
        .collect();
    let projected = camera.project_polygon(&ring, width, height);
    fill_polygon(window, origin, &projected, status_tint(status, palette));
    stroke_polygon(
        window,
        origin,
        &projected,
        0.8,
        palette.ink.opacity(0.9),
        true,
    );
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

#[allow(clippy::too_many_arguments)]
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

#[allow(clippy::too_many_arguments)]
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

/// The four corners of an axis-aligned rectangle on the plane `z`.
fn quad_z(z: f32, x0: f32, x1: f32, y0: f32, y1: f32) -> [Vec3; 4] {
    [
        Vec3::new(x0, y0, z),
        Vec3::new(x1, y0, z),
        Vec3::new(x1, y1, z),
        Vec3::new(x0, y1, z),
    ]
}

/// The four corners of an axis-aligned rectangle on the plane `y`.
fn quad_y(y: f32, x0: f32, x1: f32, z0: f32, z1: f32) -> [Vec3; 4] {
    [
        Vec3::new(x0, y, z0),
        Vec3::new(x1, y, z0),
        Vec3::new(x1, y, z1),
        Vec3::new(x0, y, z1),
    ]
}

/// The four corners of an axis-aligned rectangle on the plane `x`.
fn quad_x(x: f32, z0: f32, z1: f32, y0: f32, y1: f32) -> [Vec3; 4] {
    [
        Vec3::new(x, y0, z0),
        Vec3::new(x, y0, z1),
        Vec3::new(x, y1, z1),
        Vec3::new(x, y1, z0),
    ]
}

/// Paints the display, keyboard deck, hinge, kickstand or pen details on a
/// portable shell box. The shell boxes are ordinary `Chassis` boxes; these
/// details sit just in front of their faces.
#[allow(clippy::too_many_arguments)]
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
    if size.x > 26.0 && size.y > 8.0 && size.z < 1.5 {
        paint_display(window, origin, camera, width, height, volume, eye, deco);
    } else if size.y < 2.5 && size.x > 15.0 && size.z > 4.0 {
        paint_keyboard_deck(window, origin, camera, width, height, volume, eye, deco);
    } else if size.x > 15.0 && size.y > 5.0 && size.z < 1.0 {
        paint_kickstand(window, origin, camera, width, height, volume, eye);
    } else if size.x > 6.0 && size.x <= 15.0 && size.y < 1.2 && size.z < 1.2 {
        paint_pen(window, origin, camera, width, height, volume, eye);
    } else if size.x > 4.0 && size.y > 0.2 && size.y < 2.5 && size.z <= 3.0 {
        paint_hinge(window, origin, camera, width, height, volume, eye);
    }
}

/// Paints the screen (or the back of the lid) on an upright display box.
#[allow(clippy::too_many_arguments)]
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
    let z = if front { max.z + 0.02 } else { min.z - 0.02 };
    let (bezel_x, bezel_y) = match deco {
        PartDeco::MacBook => (0.5, 0.6),
        PartDeco::Tablet => (0.55, 0.95),
        PartDeco::SurfaceBook => (0.55, 0.85),
        _ => (0.9, 1.2),
    };
    let (x0, x1) = (min.x + bezel_x, max.x - bezel_x);
    let (y0, y1) = (min.y + bezel_y, max.y - bezel_y);
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let white: Hsla = rgb(0xffffff).into();
    if front {
        // Dark glass bezel covering the whole lid front.
        let bezel: Hsla = rgb(0x070a0e).into();
        fill_projected(
            window,
            origin,
            camera,
            width,
            height,
            &quad_z(z, min.x, max.x, min.y, max.y),
            bezel,
            None,
        );
        // Wallpaper: a vertical gradient from deep blue to teal.
        let bands = 10;
        for band in 0..bands {
            let t = band as f32 / (bands - 1) as f32;
            let r = (14. + t * 8.) as u32;
            let g = (40. + t * 90.) as u32;
            let b = (86. + t * 70.) as u32;
            let ya = y0 + (y1 - y0) * (band as f32 / bands as f32);
            let yb = y0 + (y1 - y0) * ((band + 1) as f32 / bands as f32) + 0.01;
            let color: Hsla = rgb((r << 16) | (g << 8) | b).into();
            fill_projected(
                window,
                origin,
                camera,
                width,
                height,
                &quad_z(z + 0.01, x0, x1, ya, yb.min(y1)),
                color,
                None,
            );
        }
        // A soft glare across the upper-left of the panel.
        let glare = [
            Vec3::new(x0 + (x1 - x0) * 0.05, y0 + (y1 - y0) * 0.45, z + 0.02),
            Vec3::new(x0 + (x1 - x0) * 0.34, y1, z + 0.02),
            Vec3::new(x0 + (x1 - x0) * 0.48, y1, z + 0.02),
            Vec3::new(x0 + (x1 - x0) * 0.18, y0 + (y1 - y0) * 0.45, z + 0.02),
        ];
        fill_projected(
            window,
            origin,
            camera,
            width,
            height,
            &glare,
            white.opacity(0.07),
            None,
        );
        // Taskbar along the bottom of the screen with a few dock items.
        let bar_h = (y1 - y0) * 0.055;
        let bar: Hsla = rgb(0x10161e).into();
        fill_projected(
            window,
            origin,
            camera,
            width,
            height,
            &quad_z(z + 0.02, x0, x1, y0, y0 + bar_h),
            bar.opacity(0.92),
            None,
        );
        let item_w = (x1 - x0) * 0.028;
        let item_gap = item_w * 0.5;
        let count = 7;
        let total = item_w * count as f32 + item_gap * (count - 1) as f32;
        let start = (x0 + x1) * 0.5 - total * 0.5;
        for index in 0..count {
            let ix0 = start + index as f32 * (item_w + item_gap);
            let ix1 = ix0 + item_w;
            let iy0 = y0 + bar_h * 0.22;
            let iy1 = y0 + bar_h * 0.78;
            fill_projected(
                window,
                origin,
                camera,
                width,
                height,
                &quad_z(z + 0.03, ix0, ix1, iy0, iy1),
                white.opacity(0.45),
                None,
            );
        }
        // Camera on the top bezel; a MacBook adds the camera notch.
        if deco == PartDeco::MacBook {
            let notch_w = (max.x - min.x) * 0.19;
            let notch_h = bezel_y * 0.86;
            let nx0 = (min.x + max.x) * 0.5 - notch_w * 0.5;
            let nx1 = nx0 + notch_w;
            let notch: Hsla = rgb(0x05070a).into();
            fill_projected(
                window,
                origin,
                camera,
                width,
                height,
                &quad_z(z + 0.04, nx0, nx1, max.y - notch_h, max.y),
                notch,
                None,
            );
            if let Some(dot) = camera.project(
                Vec3::new((nx0 + nx1) * 0.5, max.y - notch_h * 0.5, z + 0.05),
                width,
                height,
            ) {
                let ring: Hsla = rgb(0x1e2a3a).into();
                fill_polygon(window, origin, &regular_polygon(dot, 2.2, 12, 0.), ring);
            }
        } else if let Some(dot) = camera.project(
            Vec3::new((min.x + max.x) * 0.5, y1 + bezel_y * 0.45, z + 0.03),
            width,
            height,
        ) {
            let ring: Hsla = rgb(0x1e2a3a).into();
            fill_polygon(window, origin, &regular_polygon(dot, 2.2, 12, 0.), ring);
        }
    } else {
        // The back of the lid: the maker's mark and the camera near the top.
        let center_3d = Vec3::new((min.x + max.x) * 0.5, (min.y + max.y) * 0.5, z);
        let Some(center) = camera.project(center_3d, width, height) else {
            return;
        };
        let half_width = match (
            camera.project(Vec3::new(min.x, center_3d.y, z), width, height),
            camera.project(Vec3::new(max.x, center_3d.y, z), width, height),
        ) {
            (Some(left), Some(right)) => {
                ((right.x - left.x).powi(2) + (right.y - left.y).powi(2)).sqrt() * 0.5
            }
            _ => 0.,
        };
        match deco {
            PartDeco::MacBook => {
                let radius = (half_width * 0.085).max(2.);
                let body = regular_polygon(center, radius, 24, 0.);
                fill_polygon(window, origin, &body, white.opacity(0.72));
                // A bite on the right edge, filled with the chassis tone.
                let chassis: Hsla = rgb(0xaeb6c2).into();
                let bite = regular_polygon(
                    ScreenPoint {
                        x: center.x + radius * 0.78,
                        y: center.y + radius * 0.05,
                    },
                    radius * 0.42,
                    16,
                    0.,
                );
                fill_polygon(window, origin, &bite, chassis.opacity(0.92));
                let leaf_center = ScreenPoint {
                    x: center.x + radius * 0.28,
                    y: center.y - radius * 1.12,
                };
                let leaf = regular_polygon(leaf_center, radius * 0.36, 12, 0.6);
                fill_polygon(window, origin, &leaf, white.opacity(0.72));
            }
            PartDeco::Tablet | PartDeco::SurfaceBook => {
                // Four-pane Surface mark.
                let pane = (half_width * 0.095).max(2.5);
                let gap = pane * 0.22;
                let offset = (pane + gap) * 0.5;
                let panes: Hsla = rgb(0xf2f5f8).into();
                for (dx, dy) in [(-1., -1.), (1., -1.), (-1., 1.), (1., 1.)] {
                    let cx = center.x + dx * offset;
                    let cy = center.y + dy * offset;
                    let quad = [
                        ScreenPoint {
                            x: cx - pane * 0.5,
                            y: cy - pane * 0.5,
                        },
                        ScreenPoint {
                            x: cx + pane * 0.5,
                            y: cy - pane * 0.5,
                        },
                        ScreenPoint {
                            x: cx + pane * 0.5,
                            y: cy + pane * 0.5,
                        },
                        ScreenPoint {
                            x: cx - pane * 0.5,
                            y: cy + pane * 0.5,
                        },
                    ];
                    fill_polygon(window, origin, &quad, panes.opacity(0.85));
                }
            }
            _ => {
                let radius = (half_width * 0.07).max(2.);
                let ring = regular_polygon(center, radius, 20, 0.);
                stroke_polygon(window, origin, &ring, 1.5, white.opacity(0.38), true);
            }
        }
        if let Some(camera_dot) = camera.project(
            Vec3::new((min.x + max.x) * 0.5, max.y - bezel_y * 0.45, z),
            width,
            height,
        ) {
            let dark: Hsla = rgb(0x1a1f26).into();
            fill_polygon(
                window,
                origin,
                &regular_polygon(camera_dot, 2.0, 10, 0.),
                dark.opacity(0.7),
            );
        }
    }
}

/// Paints the keyboard rows, touchpad, speaker grilles and side ports on a
/// flat laptop deck or tablet keyboard cover.
#[allow(clippy::too_many_arguments)]
fn paint_keyboard_deck(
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
    if eye.y <= volume.center.y {
        return;
    }
    let y = max.y + 0.02;
    let white: Hsla = rgb(0xffffff).into();
    let tablet = deco == PartDeco::Tablet;
    let d = max.z - min.z;
    let center_x = (min.x + max.x) * 0.5;

    let (kx0, kx1, kb_z0, kb_z1, tp_x0, tp_x1, tp_z0, tp_z1) = if tablet {
        let kx0 = min.x + 0.85;
        let kx1 = max.x - 0.85;
        let kb_z0 = min.z + 0.35;
        let kb_z1 = min.z + d * 0.66;
        let tp_w = (kx1 - kx0) * 0.32;
        (
            kx0,
            kx1,
            kb_z0,
            kb_z1,
            center_x - tp_w * 0.5,
            center_x + tp_w * 0.5,
            kb_z1 + 0.45,
            max.z - 0.45,
        )
    } else {
        let strip = 3.6_f32.min(d - 6.0);
        let kx0 = min.x + 1.0;
        let kx1 = max.x - 1.0;
        let kb_z0 = min.z + strip + 0.55;
        let remaining = max.z - 0.5 - kb_z0;
        let kb_z1 = kb_z0 + remaining * 0.62;
        let tp_w = (kx1 - kx0)
            * if deco == PartDeco::MacBook {
                0.56
            } else {
                0.40
            };
        (
            kx0,
            kx1,
            kb_z0,
            kb_z1,
            center_x - tp_w * 0.5,
            center_x + tp_w * 0.5,
            kb_z1 + 0.55,
            max.z - 0.7,
        )
    };

    if !tablet {
        // Cutaway PCB strip along the rear of the deck.
        let strip_z0 = min.z + 0.35;
        let strip_z1 = strip_z0 + 3.6_f32.min(d - 6.0);
        let board: Hsla = rgb(0x14191f).into();
        fill_projected(
            window,
            origin,
            camera,
            width,
            height,
            &quad_y(y + 0.005, min.x + 0.55, max.x - 0.55, strip_z0, strip_z1),
            board.opacity(0.9),
            Some((0.8, white.opacity(0.16))),
        );
    }
    if kx1 <= kx0 || kb_z1 <= kb_z0 {
        return;
    }
    // Keyboard well.
    let well: Hsla = rgb(0x0d1116).into();
    fill_projected(
        window,
        origin,
        camera,
        width,
        height,
        &quad_y(y + 0.01, kx0 - 0.22, kx1 + 0.22, kb_z0 - 0.22, kb_z1 + 0.22),
        well.opacity(0.94),
        Some((0.8, white.opacity(0.10))),
    );

    // Function row plus five standard rows, each with real key widths.
    const ROWS: [&[f32]; 6] = [
        &[
            1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0,
        ],
        &[
            1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 2.0,
        ],
        &[
            1.5, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.5,
        ],
        &[
            1.75, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 2.25,
        ],
        &[2.25, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 2.75],
        &[1.25, 1.0, 1.25, 1.25, 5.0, 1.25, 1.25, 1.0, 1.0, 1.0, 1.0],
    ];
    const WEIGHTS: [f32; 6] = [0.62, 1.0, 1.0, 1.0, 1.0, 1.0];
    let total_weight: f32 = WEIGHTS.iter().sum();
    let gap_z = 0.07;
    let avail = (kb_z1 - kb_z0) - gap_z * (ROWS.len() - 1) as f32;
    let mut cursor = kb_z0;
    for (row, widths) in ROWS.iter().enumerate() {
        let row_h = avail * WEIGHTS[row] / total_weight;
        let rz0 = cursor;
        let rz1 = cursor + row_h;
        cursor = rz1 + gap_z;
        let sum: f32 = widths.iter().sum();
        let gap_x = 0.06;
        let row_w = (kx1 - kx0) - gap_x * (widths.len() - 1) as f32;
        let mut cx = kx0;
        let key_color: Hsla = if row == 0 {
            rgb(0x1a2027).into()
        } else {
            rgb(0x222a33).into()
        };
        for &units in widths.iter() {
            let kw = row_w * units / sum;
            let kx_a = cx;
            let kx_b = cx + kw;
            cx = kx_b + gap_x;
            fill_projected(
                window,
                origin,
                camera,
                width,
                height,
                &quad_y(y + 0.02, kx_a, kx_b, rz0, rz1),
                key_color.opacity(0.96),
                Some((0.5, white.opacity(0.10))),
            );
        }
    }

    // Speaker grilles either side of a laptop keyboard.
    if !tablet && matches!(deco, PartDeco::MacBook | PartDeco::SurfaceBook) {
        let grill: Hsla = rgb(0x2a323c).into();
        for (gx0, gx1) in [(min.x + 0.45, kx0 - 0.35), (kx1 + 0.35, max.x - 0.45)] {
            if gx1 > gx0 {
                fill_projected(
                    window,
                    origin,
                    camera,
                    width,
                    height,
                    &quad_y(y + 0.015, gx0, gx1, kb_z0, kb_z1),
                    grill.opacity(0.55),
                    Some((0.6, white.opacity(0.10))),
                );
            }
        }
    }

    // Touchpad: a glass rectangle centered in front of the keyboard.
    if tp_x1 > tp_x0 && tp_z1 > tp_z0 {
        let pad_fill: Hsla = rgb(0x1c232b).into();
        fill_projected(
            window,
            origin,
            camera,
            width,
            height,
            &quad_y(y + 0.015, tp_x0, tp_x1, tp_z0, tp_z1),
            pad_fill.opacity(if deco == PartDeco::MacBook {
                0.55
            } else {
                0.42
            }),
            Some((1.0, white.opacity(0.30))),
        );
    }

    // Side ports on the visible deck edge.
    if !tablet {
        let port_h = (max.y - min.y) * 0.30;
        let py0 = volume.center.y - port_h * 0.5;
        let py1 = py0 + port_h;
        let port_color: Hsla = rgb(0x0b0e12).into();
        let port_z = |index: usize| min.z + 4.6 + index as f32 * 1.15;
        let left_ports = match deco {
            PartDeco::MacBook => 4,
            PartDeco::SurfaceBook => 3,
            _ => 3,
        };
        if eye.x < volume.center.x {
            for index in 0..left_ports {
                let zc = port_z(index);
                fill_projected(
                    window,
                    origin,
                    camera,
                    width,
                    height,
                    &quad_x(min.x - 0.015, zc - 0.42, zc + 0.42, py0, py1),
                    port_color.opacity(0.9),
                    None,
                );
            }
        }
        if eye.x > volume.center.x {
            for index in 0..3 {
                let zc = port_z(index);
                fill_projected(
                    window,
                    origin,
                    camera,
                    width,
                    height,
                    &quad_x(max.x + 0.015, zc - 0.42, zc + 0.42, py0, py1),
                    port_color.opacity(0.9),
                    None,
                );
            }
        }
    }
}

/// Paints a highlight band on the visible faces of a hinge barrel.
fn paint_hinge(
    window: &mut Window,
    origin: Point<Pixels>,
    camera: &Camera,
    width: f32,
    height: f32,
    volume: &Box3,
    eye: Vec3,
) {
    let (min, max) = (volume.min(), volume.max());
    let white: Hsla = rgb(0xffffff).into();
    let barrel: Hsla = rgb(0x3a424c).into();
    if eye.y > volume.center.y {
        fill_projected(
            window,
            origin,
            camera,
            width,
            height,
            &quad_y(
                max.y + 0.02,
                min.x + 0.15,
                max.x - 0.15,
                min.z + 0.08,
                max.z - 0.08,
            ),
            barrel.opacity(0.55),
            Some((0.6, white.opacity(0.14))),
        );
    }
    let z = if eye.z > volume.center.z {
        max.z + 0.02
    } else {
        min.z - 0.02
    };
    let h = max.y - min.y;
    fill_projected(
        window,
        origin,
        camera,
        width,
        height,
        &quad_z(
            z,
            min.x + 0.2,
            max.x - 0.2,
            min.y + h * 0.25,
            min.y + h * 0.75,
        ),
        barrel.opacity(0.45),
        None,
    );
}

/// Paints the barrel and silver tip of a stylus resting on a tablet.
fn paint_pen(
    window: &mut Window,
    origin: Point<Pixels>,
    camera: &Camera,
    width: f32,
    height: f32,
    volume: &Box3,
    eye: Vec3,
) {
    let (min, max) = (volume.min(), volume.max());
    let white: Hsla = rgb(0xffffff).into();
    let body: Hsla = rgb(0x2b323b).into();
    let tip: Hsla = rgb(0xc9d1da).into();
    if eye.y > volume.center.y {
        let y = max.y + 0.02;
        fill_projected(
            window,
            origin,
            camera,
            width,
            height,
            &quad_y(y, min.x + 0.2, max.x - 0.2, min.z + 0.08, max.z - 0.08),
            body.opacity(0.9),
            Some((0.5, white.opacity(0.18))),
        );
        fill_projected(
            window,
            origin,
            camera,
            width,
            height,
            &quad_y(
                y + 0.005,
                min.x + 0.2,
                min.x + 1.3,
                min.z + 0.14,
                max.z - 0.14,
            ),
            tip.opacity(0.85),
            None,
        );
    }
    if eye.z > volume.center.z {
        fill_projected(
            window,
            origin,
            camera,
            width,
            height,
            &quad_z(
                max.z + 0.02,
                min.x + 0.2,
                max.x - 0.2,
                min.y + 0.12,
                max.y - 0.12,
            ),
            body.opacity(0.8),
            None,
        );
    }
}

/// Paints a thin frame and the hinge line on the visible face of a kickstand.
fn paint_kickstand(
    window: &mut Window,
    origin: Point<Pixels>,
    camera: &Camera,
    width: f32,
    height: f32,
    volume: &Box3,
    eye: Vec3,
) {
    let (min, max) = (volume.min(), volume.max());
    let z = if eye.z > volume.center.z {
        max.z + 0.03
    } else {
        min.z - 0.03
    };
    let inset = 0.6;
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
        white.opacity(0.24),
        true,
    );
    let hinge_y = min.y + 0.9;
    stroke_projected(
        window,
        origin,
        camera,
        width,
        height,
        &[
            Vec3::new(min.x + 0.5, hinge_y, z),
            Vec3::new(max.x - 0.5, hinge_y, z),
        ],
        1.,
        white.opacity(0.2),
        false,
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
    let mut top_vertices = Vec::with_capacity(segments);
    let mut bottom_vertices = Vec::with_capacity(segments);
    let mut top_ring = Vec::with_capacity(segments);
    let mut silhouette = Vec::with_capacity(segments * 2);
    let mut all_visible = true;
    for index in 0..segments {
        let angle = std::f32::consts::TAU * index as f32 / segments as f32;
        let x = cylinder.center.x + cylinder.radius * angle.cos();
        let z = cylinder.center.z + cylinder.radius * angle.sin();
        let top = Vec3::new(x, cylinder.center.y + cylinder.height, z);
        let bottom = Vec3::new(x, cylinder.center.y, z);
        top_vertices.push(top);
        bottom_vertices.push(bottom);
        if let (Some(top_point), Some(bottom_point)) = (
            camera.project(top, width, height),
            camera.project(bottom, width, height),
        ) {
            top_ring.push(top_point);
            silhouette.push(top_point);
            silhouette.push(bottom_point);
        } else {
            all_visible = false;
        }
    }
    if all_visible {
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
    } else {
        for index in 0..segments {
            let next = (index + 1) % segments;
            let side = [
                top_vertices[index],
                top_vertices[next],
                bottom_vertices[next],
                bottom_vertices[index],
            ];
            let projected = camera.project_polygon(&side, width, height);
            fill_polygon(window, origin, &projected, shade(color, 0.58));
        }
        let clipped_top = camera.project_polygon(&top_vertices, width, height);
        fill_polygon(window, origin, &clipped_top, color);
        stroke_polygon(
            window,
            origin,
            &clipped_top,
            0.8,
            shade(color, 0.38).opacity(0.75),
            true,
        );
    }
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
            let points =
                projected.unwrap_or_else(|| camera.project_polygon(&corners, width, height));
            if points.len() < 3 {
                continue;
            }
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
                && let Some((a, b)) = camera.project_segment(from, to, width, height)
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
        points: Vec<ScreenPoint>,
    }
    let light = Vec3::new(-0.35, 0.82, 0.45).normalized();
    let mut faces: Vec<Face> = Vec::with_capacity(mesh.triangle_count());
    for (index, region) in mesh.regions.iter().enumerate() {
        for tri in &region.triangles {
            let points = camera.project_polygon(&[tri.a, tri.b, tri.c], width, height);
            if points.len() < 3 {
                continue;
            }
            faces.push(Face {
                region: index,
                tri,
                depth: (camera.depth(tri.a) + camera.depth(tri.b) + camera.depth(tri.c)) / 3.,
                points,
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
                (-10.8, -13.5),
                (10.8, -13.5),
                (10.8, 13.5),
                (-10.8, 13.5),
                (-10.8, 3.0),
                (10.8, 1.875),
                (-6.0, 13.75),
                (5.2, 13.625),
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
                    && matches!(
                        deco,
                        PartDeco::Laptop
                            | PartDeco::MacBook
                            | PartDeco::SurfaceBook
                            | PartDeco::Tablet
                    )
                {
                    paint_portable_box(window, origin, camera, width, height, &volume, eye, deco);
                } else if let Some(quad) = top_quad
                    && (matches!(deco, PartDeco::Fins { .. } | PartDeco::ProArtVrm)
                        || top_boxes.get(&part) == Some(&volume))
                {
                    paint_deco(
                        window, origin, &quad, &volume, deco, palette, &visual, camera, width,
                        height,
                    );
                }
                if matches!(part, PartId::Gpu(_))
                    && top_boxes.get(&part).is_some_and(|top| top != &volume)
                    && let Some(quad) = top_quad
                {
                    paint_deco(
                        window,
                        origin,
                        &quad,
                        &volume,
                        PartDeco::PcieSlot {
                            dark_slot: matches!(part, PartId::Gpu(0)),
                            with_armour: false,
                        },
                        palette,
                        &visual,
                        camera,
                        width,
                        height,
                    );
                }
                if matches!(
                    part,
                    PartId::Nic(_)
                        | PartId::IoDp(_)
                        | PartId::IoHdmi
                        | PartId::IoTypeC(_)
                        | PartId::IoUsbA(_)
                        | PartId::IoAudio(_)
                        | PartId::IoAntenna(_)
                        | PartId::IoBiosFlashback
                ) {
                    paint_io_status_indicator(
                        window,
                        origin,
                        camera,
                        width,
                        height,
                        &volume,
                        visual.status,
                        palette,
                    );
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
    zones: &[CircuitZone],
    camera: &Camera,
    width: f32,
    height: f32,
    filter: Option<argus_view_logic::hardware_scene::PartCategory>,
    show_all: bool,
) -> Vec<LabelPlacement> {
    let mut labels = Vec::new();
    for id in annotated_parts_for_view(parts, filter, show_all) {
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
    let zone_anchors: Vec<ScreenPoint> = zones
        .iter()
        .filter_map(|zone| camera.project(zone.anchor, width, height))
        .collect();
    for side_left in [true, false] {
        let mut side: Vec<&mut LabelPlacement> = labels
            .iter_mut()
            .filter(|label| label.side_left == side_left)
            .collect();
        side.sort_by(|a, b| a.anchor.y.total_cmp(&b.anchor.y));
        let mut cursor = pad;
        for label in side {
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
            let mut y = label.anchor.y - LABEL_HEIGHT * 0.5;
            if y < cursor {
                y = cursor;
            }
            let bottom_limit = (height - pad - LABEL_HEIGHT).max(pad);
            if y > bottom_limit {
                y = bottom_limit;
            }
            for _ in 0..zone_anchors.len() {
                let Some(blocker) = zone_anchors.iter().find(|blocker| {
                    blocker.x >= label.x - 11.
                        && blocker.x <= label.x + label.width + 11.
                        && blocker.y >= y - 11.
                        && blocker.y <= y + LABEL_HEIGHT + 11.
                }) else {
                    break;
                };
                let after = blocker.y + 14.;
                let before = blocker.y - LABEL_HEIGHT - 14.;
                if after > y && after + LABEL_HEIGHT <= bottom_limit {
                    y = after;
                } else if before >= cursor {
                    y = before;
                } else {
                    break;
                }
            }
            label.y = y;
            cursor = y + LABEL_HEIGHT + 4.;
        }
    }
    labels
}

/// Paints the leader lines and anchor dots under the label cards.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_leaders(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    parts: &[PartShape],
    zones: &[CircuitZone],
    camera: &Camera,
    palette: &Palette,
    filter: Option<argus_view_logic::hardware_scene::PartCategory>,
    show_all: bool,
) {
    let width = f32::from(bounds.size.width);
    let height = f32::from(bounds.size.height);
    if width < 2. || height < 2. {
        return;
    }
    let origin = bounds.origin;
    for label in label_layout(parts, zones, camera, width, height, filter, show_all) {
        let edge = ScreenPoint {
            x: if label.side_left {
                label.x + label.width
            } else {
                label.x
            },
            y: label.y + LABEL_HEIGHT * 0.5,
        };
        // The leader is drawn in the accent colour at a readable weight so it
        // stays clear of the dark board in both themes.
        stroke_polygon(
            window,
            origin,
            &[label.anchor, edge],
            1.5,
            palette.accent.opacity(0.9),
            false,
        );
        let radius = 3.;
        let dot = [
            ScreenPoint {
                x: label.anchor.x,
                y: label.anchor.y - radius,
            },
            ScreenPoint {
                x: label.anchor.x + radius,
                y: label.anchor.y,
            },
            ScreenPoint {
                x: label.anchor.x,
                y: label.anchor.y + radius,
            },
            ScreenPoint {
                x: label.anchor.x - radius,
                y: label.anchor.y,
            },
        ];
        fill_polygon(window, origin, &dot, palette.ink.opacity(0.95));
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
