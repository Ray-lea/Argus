//! Vector meshes imported from 3D model files: OBJ (groups and materials)
//! and STL (binary and ASCII). Vertices are normalised into the board's
//! display volume so any model fits the scene, and regions keep a stable
//! name so the interface can recolour or restyle each part of the model.
use super::board::PartId;
use super::camera::{Camera, ScreenPoint};
use super::custom::parse_part_id;
use super::math::Vec3;

/// Largest accepted model file, in bytes.
pub const MAX_MESH_BYTES: usize = 16 * 1024 * 1024;
/// Most triangles a model may carry; larger files are rejected with a
/// message instead of stalling the vector renderer.
pub const MAX_MESH_TRIANGLES: usize = 6000;
/// Most named regions a model may carry.
pub const MAX_MESH_REGIONS: usize = 64;
/// The normalised horizontal extent and height cap of an imported model.
const FIT_WIDTH: f32 = 22.0;
const FIT_HEIGHT: f32 = 12.0;

/// The file format an imported mesh came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeshFormat {
    Obj,
    Stl,
}

impl MeshFormat {
    pub fn key(self) -> &'static str {
        match self {
            MeshFormat::Obj => "obj",
            MeshFormat::Stl => "stl",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            MeshFormat::Obj => "obj",
            MeshFormat::Stl => "stl",
        }
    }

    /// The format named by a path's extension, when it is one we read.
    pub fn from_path(path: &str) -> Option<MeshFormat> {
        let lower = path.trim().to_ascii_lowercase();
        if lower.ends_with(".obj") {
            Some(MeshFormat::Obj)
        } else if lower.ends_with(".stl") {
            Some(MeshFormat::Stl)
        } else {
            None
        }
    }
}

/// One flat-shaded triangle of an imported mesh.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeshTriangle {
    pub a: Vec3,
    pub b: Vec3,
    pub c: Vec3,
    pub normal: Vec3,
}

impl MeshTriangle {
    pub fn center(&self) -> Vec3 {
        Vec3::new(
            (self.a.x + self.b.x + self.c.x) / 3.,
            (self.a.y + self.b.y + self.c.y) / 3.,
            (self.a.z + self.b.z + self.c.z) / 3.,
        )
    }
}

/// A named, independently styleable part of an imported model.
#[derive(Clone, Debug, PartialEq)]
pub struct MeshRegion {
    pub name: String,
    /// The hardware part the region is bound to, when its name is a part id
    /// such as `cpu0` or `chipset`.
    pub part: Option<PartId>,
    /// The base colour from vertex colours or a material name.
    pub color: Option<[u8; 3]>,
    pub triangles: Vec<MeshTriangle>,
    /// The region's centre in normalised board space.
    pub anchor: Vec3,
}

/// A validated model imported from a 3D file.
#[derive(Clone, Debug, PartialEq)]
pub struct MeshModel {
    pub name: Option<String>,
    pub format: MeshFormat,
    pub regions: Vec<MeshRegion>,
    /// Normalised bounds in board space.
    pub min: Vec3,
    pub max: Vec3,
}

impl MeshModel {
    pub fn triangle_count(&self) -> usize {
        self.regions
            .iter()
            .map(|region| region.triangles.len())
            .sum()
    }

    /// The index of the region called `name`.
    pub fn region_index(&self, name: &str) -> Option<usize> {
        self.regions.iter().position(|region| region.name == name)
    }
}

/// Why a 3D model file was rejected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeshError {
    TooLarge,
    UnsupportedFormat,
    Empty,
    TooManyTriangles,
    TooManyRegions,
    Invalid,
}

impl MeshError {
    /// The locale key describing the error.
    pub fn message_key(self) -> &'static str {
        match self {
            MeshError::TooLarge => "hardware.mesh.error.tooLarge",
            MeshError::UnsupportedFormat => "hardware.mesh.error.format",
            MeshError::Empty => "hardware.mesh.error.empty",
            MeshError::TooManyTriangles => "hardware.mesh.error.triangles",
            MeshError::TooManyRegions => "hardware.mesh.error.regions",
            MeshError::Invalid => "hardware.mesh.error.invalid",
        }
    }
}

#[derive(Clone)]
struct RawRegion {
    name: String,
    color: Option<[u8; 3]>,
    triangles: Vec<(Vec3, Vec3, Vec3, Option<Vec3>)>,
}

/// Parses an OBJ or STL file into a normalised mesh. The format comes from
/// the file name when it has one, otherwise from the file's contents.
pub fn parse_mesh(bytes: &[u8], file_name: Option<&str>) -> Result<MeshModel, MeshError> {
    if bytes.len() > MAX_MESH_BYTES {
        return Err(MeshError::TooLarge);
    }
    let format = match file_name.and_then(MeshFormat::from_path) {
        Some(format) => format,
        None => sniff_format(bytes).ok_or(MeshError::UnsupportedFormat)?,
    };
    let (name, raw_regions) = match format {
        MeshFormat::Obj => parse_obj(bytes)?,
        MeshFormat::Stl => parse_stl(bytes)?,
    };
    let mut raw_regions = raw_regions;
    let total_triangles: usize = raw_regions
        .iter()
        .map(|region| region.triangles.len())
        .sum();
    if total_triangles == 0 {
        return Err(MeshError::Empty);
    }
    if total_triangles > MAX_MESH_TRIANGLES {
        return Err(MeshError::TooManyTriangles);
    }
    if raw_regions.len() > MAX_MESH_REGIONS {
        return Err(MeshError::TooManyRegions);
    }
    let mut min = Vec3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY);
    let mut max = Vec3::new(f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
    for region in &raw_regions {
        for &(a, b, c, _) in &region.triangles {
            for point in [a, b, c] {
                if !point.x.is_finite() || !point.y.is_finite() || !point.z.is_finite() {
                    return Err(MeshError::Invalid);
                }
                min.x = min.x.min(point.x);
                min.y = min.y.min(point.y);
                min.z = min.z.min(point.z);
                max.x = max.x.max(point.x);
                max.y = max.y.max(point.y);
                max.z = max.z.max(point.z);
            }
        }
    }
    let width = (max.x - min.x).max(1e-6);
    let depth = (max.z - min.z).max(1e-6);
    let height = (max.y - min.y).max(1e-6);
    if width < 1e-5 && depth < 1e-5 && height < 1e-5 {
        return Err(MeshError::Empty);
    }
    let scale = (FIT_WIDTH / width.max(depth)).min(FIT_HEIGHT / height);
    let cx = (min.x + max.x) * 0.5;
    let cz = (min.z + max.z) * 0.5;
    let transform = |point: Vec3| {
        Vec3::new(
            (point.x - cx) * scale,
            (point.y - min.y) * scale,
            (point.z - cz) * scale,
        )
    };
    let mut regions = Vec::with_capacity(raw_regions.len());
    let mut fit_min = Vec3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY);
    let mut fit_max = Vec3::new(f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
    for region in raw_regions.drain(..) {
        let mut triangles = Vec::with_capacity(region.triangles.len());
        let mut sum = Vec3::ZERO;
        for (a, b, c, normal) in region.triangles {
            let a = transform(a);
            let b = transform(b);
            let c = transform(c);
            let normal = normal
                .map(|normal| normal.normalized())
                .filter(|normal| normal.length() > 0.5)
                .unwrap_or_else(|| (b - a).cross(c - a).normalized());
            if normal.length() < 0.5 {
                continue;
            }
            let center = Vec3::new(
                (a.x + b.x + c.x) / 3.,
                (a.y + b.y + c.y) / 3.,
                (a.z + b.z + c.z) / 3.,
            );
            sum = sum + center;
            for point in [a, b, c] {
                fit_min.x = fit_min.x.min(point.x);
                fit_min.y = fit_min.y.min(point.y);
                fit_min.z = fit_min.z.min(point.z);
                fit_max.x = fit_max.x.max(point.x);
                fit_max.y = fit_max.y.max(point.y);
                fit_max.z = fit_max.z.max(point.z);
            }
            triangles.push(MeshTriangle { a, b, c, normal });
        }
        if triangles.is_empty() {
            continue;
        }
        let anchor = sum.scale(1. / triangles.len() as f32);
        let part = parse_part_id(&region.name);
        regions.push(MeshRegion {
            name: region.name,
            part,
            color: region.color,
            triangles,
            anchor,
        });
    }
    if regions.is_empty() {
        return Err(MeshError::Empty);
    }
    Ok(MeshModel {
        name,
        format,
        regions,
        min: fit_min,
        max: fit_max,
    })
}

fn sniff_format(bytes: &[u8]) -> Option<MeshFormat> {
    let text = std::str::from_utf8(bytes).ok();
    if let Some(text) = text {
        let trimmed = text.trim_start();
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("solid") && lower.contains("facet") {
            return Some(MeshFormat::Stl);
        }
        if text.lines().any(|line| line.trim_start().starts_with("v ")) {
            return Some(MeshFormat::Obj);
        }
    }
    if bytes.len() >= 84 {
        let count = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as usize;
        if count > 0 && bytes.len() >= 84 + count * 50 {
            return Some(MeshFormat::Stl);
        }
    }
    None
}

fn material_color(material: &str) -> Option<[u8; 3]> {
    let lower = material.to_ascii_lowercase();
    let palette: [(&[&str], [u8; 3]); 10] = [
        (&["black", "dark", "carbon"], [0x22, 0x25, 0x2a]),
        (&["white", "ivory"], [0xe8, 0xec, 0xf1]),
        (
            &[
                "silver",
                "aluminum",
                "aluminium",
                "steel",
                "metal",
                "chrome",
            ],
            [0xa7, 0xae, 0xb8],
        ),
        (&["gold", "brass", "copper", "bronze"], [0xc7, 0xa2, 0x4a]),
        (&["red", "crimson"], [0xd9, 0x53, 0x4f]),
        (&["green", "emerald"], [0x4c, 0xaf, 0x6a]),
        (&["blue", "azure"], [0x3d, 0x8b, 0xd9]),
        (&["yellow", "amber"], [0xd9, 0xb2, 0x3d]),
        (&["purple", "violet"], [0x8b, 0x6f, 0xd6]),
        (&["gray", "grey", "graphite"], [0x6d, 0x74, 0x7e]),
    ];
    palette
        .iter()
        .find(|(names, _)| names.iter().any(|name| lower.contains(name)))
        .map(|(_, color)| *color)
}

fn parse_obj(bytes: &[u8]) -> Result<(Option<String>, Vec<RawRegion>), MeshError> {
    let text = std::str::from_utf8(bytes).map_err(|_| MeshError::Invalid)?;
    let mut positions: Vec<Vec3> = Vec::new();
    let mut vertex_colors: Vec<Option<[u8; 3]>> = Vec::new();
    let mut normals: Vec<Vec3> = Vec::new();
    let mut regions: Vec<RawRegion> = Vec::new();
    let mut name: Option<String> = None;
    let mut group = String::new();
    let mut material = String::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(kind) = parts.next() else {
            continue;
        };
        match kind {
            "v" => {
                let values: Vec<f32> = parts.filter_map(|value| value.parse().ok()).collect();
                if values.len() < 3 {
                    return Err(MeshError::Invalid);
                }
                positions.push(Vec3::new(values[0], values[1], values[2]));
                let color = if values.len() >= 6 {
                    Some([
                        (values[3].clamp(0., 1.) * 255.).round() as u8,
                        (values[4].clamp(0., 1.) * 255.).round() as u8,
                        (values[5].clamp(0., 1.) * 255.).round() as u8,
                    ])
                } else {
                    None
                };
                vertex_colors.push(color);
            }
            "vn" => {
                let values: Vec<f32> = parts.filter_map(|value| value.parse().ok()).collect();
                if values.len() >= 3 {
                    normals.push(Vec3::new(values[0], values[1], values[2]));
                }
            }
            "g" | "o" => {
                let value = parts.collect::<Vec<_>>().join(" ");
                group = value.trim().to_string();
                if name.is_none() && kind == "o" && !group.is_empty() {
                    name = Some(group.clone());
                }
            }
            "usemtl" => {
                material = parts.collect::<Vec<_>>().join(" ");
            }
            "f" => {
                let mut face: Vec<(usize, Option<usize>)> = Vec::new();
                for token in parts {
                    let mut pieces = token.split('/');
                    let Some(position) = pieces.next().and_then(|value| value.parse::<i32>().ok())
                    else {
                        continue;
                    };
                    let index = resolve_index(position, positions.len())?;
                    let _ = pieces.next();
                    let normal = pieces
                        .next()
                        .and_then(|value| value.parse::<i32>().ok())
                        .and_then(|value| resolve_index(value, normals.len()).ok());
                    face.push((index, normal));
                }
                if face.len() < 3 {
                    continue;
                }
                let region_name = if !group.is_empty() && group != "default" {
                    group.clone()
                } else if !material.is_empty() {
                    material.clone()
                } else {
                    "model".to_string()
                };
                let region_index =
                    match regions.iter().position(|region| region.name == region_name) {
                        Some(index) => index,
                        None => {
                            let color = material_color(&material);
                            regions.push(RawRegion {
                                name: region_name,
                                color,
                                triangles: Vec::new(),
                            });
                            regions.len() - 1
                        }
                    };
                let region = &mut regions[region_index];
                for index in 1..face.len() - 1 {
                    let (ia, na) = face[0];
                    let (ib, nb) = face[index];
                    let (ic, nc) = face[index + 1];
                    let (a, b, c) = (positions[ia], positions[ib], positions[ic]);
                    let normal = match (na, nb, nc) {
                        (Some(na), Some(nb), Some(nc)) => {
                            Some((normals[na] + normals[nb] + normals[nc]).normalized())
                        }
                        _ => None,
                    };
                    if let (Some(color), None) = (vertex_colors[ia], region.color) {
                        region.color = Some(color);
                    }
                    region.triangles.push((a, b, c, normal));
                }
            }
            _ => {}
        }
    }
    if regions.is_empty() {
        return Err(MeshError::Empty);
    }
    Ok((name, regions))
}

fn resolve_index(index: i32, len: usize) -> Result<usize, MeshError> {
    let resolved = if index > 0 {
        index as isize - 1
    } else if index < 0 {
        len as isize + index as isize
    } else {
        -1
    };
    if resolved < 0 || resolved as usize >= len {
        Err(MeshError::Invalid)
    } else {
        Ok(resolved as usize)
    }
}

fn parse_stl(bytes: &[u8]) -> Result<(Option<String>, Vec<RawRegion>), MeshError> {
    let text = std::str::from_utf8(bytes).ok();
    let ascii = text.is_some_and(|text| {
        let lower = text.trim_start().to_ascii_lowercase();
        lower.starts_with("solid") && lower.contains("facet")
    });
    if ascii {
        parse_stl_ascii(text.unwrap())
    } else {
        parse_stl_binary(bytes)
    }
}

fn parse_stl_ascii(text: &str) -> Result<(Option<String>, Vec<RawRegion>), MeshError> {
    let mut regions: Vec<RawRegion> = Vec::new();
    let mut name: Option<String> = None;
    let mut normal = Vec3::UP;
    let mut vertices: Vec<Vec3> = Vec::new();
    for line in text.lines() {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.is_empty() {
            continue;
        }
        match tokens[0].to_ascii_lowercase().as_str() {
            "solid" => {
                let solid = tokens[1..].join(" ");
                if name.is_none() && !solid.is_empty() {
                    name = Some(solid.clone());
                }
                if !solid.is_empty() && !regions.iter().any(|region| region.name == solid) {
                    regions.push(RawRegion {
                        name: solid,
                        color: None,
                        triangles: Vec::new(),
                    });
                }
            }
            "facet" => {
                if tokens.len() >= 5 {
                    normal = Vec3::new(
                        tokens[2].parse().unwrap_or(0.),
                        tokens[3].parse().unwrap_or(0.),
                        tokens[4].parse().unwrap_or(0.),
                    );
                }
                vertices.clear();
            }
            "vertex" => {
                if tokens.len() >= 4 {
                    vertices.push(Vec3::new(
                        tokens[1].parse().map_err(|_| MeshError::Invalid)?,
                        tokens[2].parse().map_err(|_| MeshError::Invalid)?,
                        tokens[3].parse().map_err(|_| MeshError::Invalid)?,
                    ));
                }
            }
            "endfacet" => {
                if vertices.len() == 3 {
                    if regions.is_empty() {
                        regions.push(RawRegion {
                            name: "model".to_string(),
                            color: None,
                            triangles: Vec::new(),
                        });
                    }
                    let region = regions.last_mut().unwrap();
                    region
                        .triangles
                        .push((vertices[0], vertices[1], vertices[2], Some(normal)));
                }
                vertices.clear();
            }
            _ => {}
        }
    }
    if regions.is_empty() {
        return Err(MeshError::Empty);
    }
    Ok((name, regions))
}

fn parse_stl_binary(bytes: &[u8]) -> Result<(Option<String>, Vec<RawRegion>), MeshError> {
    if bytes.len() < 84 {
        return Err(MeshError::Invalid);
    }
    let count = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as usize;
    if count == 0 {
        return Err(MeshError::Empty);
    }
    if count > MAX_MESH_TRIANGLES {
        return Err(MeshError::TooManyTriangles);
    }
    let needed = 84usize
        .checked_add(count.checked_mul(50).ok_or(MeshError::Invalid)?)
        .ok_or(MeshError::Invalid)?;
    if bytes.len() < needed {
        return Err(MeshError::Invalid);
    }
    let header = String::from_utf8_lossy(&bytes[..80]);
    let name = header
        .trim_matches(|c: char| c == '\0' || c.is_whitespace())
        .to_string();
    let name = (!name.is_empty()).then_some(name);
    let read = |offset: usize| -> f32 {
        f32::from_le_bytes([
            bytes[offset],
            bytes[offset + 1],
            bytes[offset + 2],
            bytes[offset + 3],
        ])
    };
    let mut triangles = Vec::with_capacity(count);
    for index in 0..count {
        let base = 84 + index * 50;
        let normal = Vec3::new(read(base), read(base + 4), read(base + 8));
        let a = Vec3::new(read(base + 12), read(base + 16), read(base + 20));
        let b = Vec3::new(read(base + 24), read(base + 28), read(base + 32));
        let c = Vec3::new(read(base + 36), read(base + 40), read(base + 44));
        triangles.push((a, b, c, Some(normal)));
    }
    Ok((
        name,
        vec![RawRegion {
            name: "model".to_string(),
            color: None,
            triangles,
        }],
    ))
}

/// The region under a viewport pixel, picking the nearest triangle.
pub fn pick_mesh_region(
    model: &MeshModel,
    camera: &Camera,
    width: f32,
    height: f32,
    screen: ScreenPoint,
) -> Option<usize> {
    let mut best: Option<(f32, usize)> = None;
    for (index, region) in model.regions.iter().enumerate() {
        for triangle in &region.triangles {
            let Some(a) = camera.project(triangle.a, width, height) else {
                continue;
            };
            let Some(b) = camera.project(triangle.b, width, height) else {
                continue;
            };
            let Some(c) = camera.project(triangle.c, width, height) else {
                continue;
            };
            if !point_in_triangle(screen, a, b, c) {
                continue;
            }
            let depth = camera.depth(triangle.center());
            if best.is_none_or(|(best_depth, _)| depth < best_depth) {
                best = Some((depth, index));
            }
        }
    }
    best.map(|(_, index)| index)
}

fn point_in_triangle(p: ScreenPoint, a: ScreenPoint, b: ScreenPoint, c: ScreenPoint) -> bool {
    let sign = |p1: ScreenPoint, p2: ScreenPoint, p3: ScreenPoint| {
        (p1.x - p3.x) * (p2.y - p3.y) - (p2.x - p3.x) * (p1.y - p3.y)
    };
    let d1 = sign(p, a, b);
    let d2 = sign(p, b, c);
    let d3 = sign(p, c, a);
    let has_negative = d1 < 0. || d2 < 0. || d3 < 0.;
    let has_positive = d1 > 0. || d2 > 0. || d3 > 0.;
    !(has_negative && has_positive)
}

/// Builds a compact OBJ example with several named regions and materials;
/// used as the fixture's 3D import sample and as a documented starting point.
pub fn example_mesh_obj() -> String {
    let mut obj = String::from("# Argus 3D example board\n");
    let mut base = 0usize;
    let boxes: [(&str, &str, [f32; 3], [f32; 3]); 11] = [
        ("board", "matte_black", [0., 0., 0.], [24., 0.5, 24.]),
        ("vrm", "metal_silver", [-8.2, 1.2, -3.8], [2.2, 1.8, 7.0]),
        ("vrm", "metal_silver", [-3.0, 1.0, -8.3], [5.0, 1.4, 1.4]),
        ("cpu0", "metal_silver", [-3.0, 0.7, -3.8], [5.0, 1.0, 5.0]),
        ("cpu0", "matte_black", [-3.0, 1.4, -3.8], [2.8, 0.4, 2.8]),
        ("ram0", "graphite", [4.7, 1.3, -2.8], [0.7, 1.8, 9.6]),
        ("ram1", "graphite", [6.2, 1.3, -2.8], [0.7, 1.8, 9.6]),
        ("chipset", "matte_black", [2.0, 0.9, 2.4], [3.6, 1.2, 3.6]),
        ("gpu0", "graphite", [-3.4, 1.4, 7.0], [9.6, 1.4, 2.6]),
        ("m2_0", "metal_silver", [-6.0, 0.6, 0.7], [7.6, 0.5, 1.3]),
        ("io", "metal_silver", [-0.6, 1.4, -11.2], [6.4, 2.0, 1.2]),
    ];
    for (group, material, center, size) in boxes {
        obj.push_str(&format!("o {group}\nusemtl {material}\n"));
        let half = [size[0] * 0.5, size[1] * 0.5, size[2] * 0.5];
        let mut corners = Vec::with_capacity(8);
        for &y in &[-1., 1.] {
            for &z in &[-1., 1.] {
                for &x in &[-1., 1.] {
                    corners.push([
                        center[0] + x * half[0],
                        center[1] + y * half[1],
                        center[2] + z * half[2],
                    ]);
                }
            }
        }
        for corner in &corners {
            obj.push_str(&format!("v {} {} {}\n", corner[0], corner[1], corner[2]));
        }
        // Corner indices are y/z/x with -1 first: 0..7.
        let faces: [[usize; 4]; 6] = [
            [0, 1, 3, 2],
            [4, 6, 7, 5],
            [0, 4, 5, 1],
            [2, 3, 7, 6],
            [0, 2, 6, 4],
            [1, 5, 7, 3],
        ];
        for face in faces {
            let indices: Vec<String> = face
                .iter()
                .map(|index| (base + index + 1).to_string())
                .collect();
            obj.push_str(&format!("f {}\n", indices.join(" ")));
        }
        base += 8;
    }
    obj
}

/// A small ASCII STL example used by tests and the fixture.
pub fn example_mesh_stl() -> String {
    let mut stl = String::from("solid argus_example\n");
    let mut triangle = |normal: [f32; 3], a: [f32; 3], b: [f32; 3], c: [f32; 3]| {
        stl.push_str(&format!(
            "facet normal {} {} {}\nouter loop\nvertex {} {} {}\nvertex {} {} {}\nvertex {} {} {}\nendloop\nendfacet\n",
            normal[0], normal[1], normal[2], a[0], a[1], a[2], b[0], b[1], b[2], c[0], c[1], c[2]
        ));
    };
    let x0 = -8.;
    let x1 = 8.;
    let z0 = -6.;
    let z1 = 6.;
    let y0 = 0.;
    let y1 = 1.;
    // Top and bottom.
    triangle([0., 1., 0.], [x0, y1, z0], [x1, y1, z0], [x1, y1, z1]);
    triangle([0., 1., 0.], [x0, y1, z0], [x1, y1, z1], [x0, y1, z1]);
    triangle([0., -1., 0.], [x0, y0, z0], [x1, y0, z1], [x1, y0, z0]);
    triangle([0., -1., 0.], [x0, y0, z0], [x0, y0, z1], [x1, y0, z1]);
    // Sides.
    triangle([0., 0., -1.], [x0, y0, z0], [x1, y0, z0], [x1, y1, z0]);
    triangle([0., 0., -1.], [x0, y0, z0], [x1, y1, z0], [x0, y1, z0]);
    triangle([0., 0., 1.], [x0, y0, z1], [x1, y1, z1], [x1, y0, z1]);
    triangle([0., 0., 1.], [x0, y0, z1], [x0, y1, z1], [x1, y1, z1]);
    triangle([-1., 0., 0.], [x0, y0, z0], [x0, y1, z0], [x0, y1, z1]);
    triangle([-1., 0., 0.], [x0, y0, z0], [x0, y1, z1], [x0, y0, z1]);
    triangle([1., 0., 0.], [x1, y0, z0], [x1, y0, z1], [x1, y1, z1]);
    triangle([1., 0., 0.], [x1, y0, z0], [x1, y1, z1], [x1, y1, z0]);
    stl.push_str("endsolid argus_example\n");
    stl
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn obj_example_parses_regions_and_part_bindings() {
        let source = example_mesh_obj();
        let model = parse_mesh(source.as_bytes(), Some("example.obj")).expect("obj parses");
        assert_eq!(model.format, MeshFormat::Obj);
        assert_eq!(model.name.as_deref(), Some("board"));
        assert!(model.regions.len() >= 9);
        assert!(model.triangle_count() >= 100);
        let cpu = model
            .regions
            .iter()
            .find(|region| region.name == "cpu0")
            .expect("cpu0 region");
        assert_eq!(cpu.part, Some(PartId::Cpu(0)));
        assert!(cpu.color.is_some());
        assert!(model.regions.iter().any(|region| region.name == "chipset"));
        let extent_x = model.max.x - model.min.x;
        let extent_z = model.max.z - model.min.z;
        assert!(extent_x <= FIT_WIDTH + 0.01);
        assert!(extent_z <= FIT_WIDTH + 0.01);
        assert!(model.min.y.abs() < 0.01);
    }

    #[test]
    fn ascii_and_binary_stl_parse_into_one_region() {
        let ascii = example_mesh_stl();
        let model = parse_mesh(ascii.as_bytes(), Some("example.stl")).expect("ascii stl");
        assert_eq!(model.format, MeshFormat::Stl);
        assert_eq!(model.name.as_deref(), Some("argus_example"));
        assert_eq!(model.regions.len(), 1);
        assert_eq!(model.triangle_count(), 12);

        let mut binary = vec![0u8; 80];
        binary[..4].copy_from_slice(b"test");
        binary.extend_from_slice(&1u32.to_le_bytes());
        let mut push = |values: [f32; 12]| {
            for value in values {
                binary.extend_from_slice(&value.to_le_bytes());
            }
            binary.extend_from_slice(&0u16.to_le_bytes());
        };
        push([0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.]);
        let model = parse_mesh(&binary, Some("part.stl")).expect("binary stl");
        assert_eq!(model.triangle_count(), 1);
        assert!(model.max.x - model.min.x > 1.);
    }

    #[test]
    fn malformed_and_oversized_meshes_are_rejected() {
        assert_eq!(
            parse_mesh(b"not a model", Some("x.obj")).unwrap_err(),
            MeshError::Empty
        );
        assert_eq!(
            parse_mesh(b"{}", Some("x.json")).unwrap_err(),
            MeshError::UnsupportedFormat
        );
        assert_eq!(
            parse_mesh(&vec![0u8; MAX_MESH_BYTES + 1], Some("x.stl")).unwrap_err(),
            MeshError::TooLarge
        );
        let mut bad = String::from("v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 9\n");
        assert_eq!(
            parse_mesh(bad.as_bytes(), Some("bad.obj")).unwrap_err(),
            MeshError::Invalid
        );
        bad.clear();
        assert_eq!(
            parse_mesh(bad.as_bytes(), Some("bad.obj")).unwrap_err(),
            MeshError::Empty
        );
    }

    #[test]
    fn picking_finds_the_region_under_the_center_of_the_model() {
        let model = parse_mesh(example_mesh_obj().as_bytes(), Some("example.obj")).unwrap();
        let camera = Camera::reset();
        let (width, height) = (800., 600.);
        let center = ScreenPoint {
            x: width * 0.5,
            y: height * 0.5,
        };
        let picked = pick_mesh_region(&model, &camera, width, height, center);
        assert!(picked.is_some());
        assert!(picked.unwrap() < model.regions.len());
        let outside = ScreenPoint { x: -20., y: -20. };
        assert!(pick_mesh_region(&model, &camera, width, height, outside).is_none());
    }
}
