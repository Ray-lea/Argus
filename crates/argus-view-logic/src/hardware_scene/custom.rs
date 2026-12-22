//! Custom board models: a documented JSON format that replaces the built-in
//! board layout while keeping the same part ids, so status colouring,
//! labels, readings and self-checks keep working on the imported geometry.
use super::board::{
    Box3, ColorRole, GPU_SLOTS, M2_BAYS, MAX_CPU_SOCKETS, MAX_RAM_SLOTS, NIC_PORTS, PartDeco,
    PartId, PartShape, SATA_BAYS,
};
use super::math::Vec3;
use serde::Deserialize;
use std::collections::HashSet;

/// The `format` field every custom model file must carry.
pub const CUSTOM_MODEL_FORMAT: &str = "argus-board-model";
/// The only model format version this build understands.
pub const CUSTOM_MODEL_VERSION: u32 = 1;
/// Largest accepted model file, in bytes.
pub const MAX_MODEL_BYTES: usize = 256 * 1024;
/// Most parts a custom model may declare.
pub const MAX_MODEL_PARTS: usize = 32;
/// Most boxes one part may declare.
pub const MAX_BOXES_PER_PART: usize = 64;
/// Board-space coordinates stay within ±24 units (the built-in board is ±12).
pub const MAX_COORDINATE: f32 = 24.;
/// Smallest and largest box side, in board units.
pub const MIN_BOX_SIZE: f32 = 0.05;
pub const MAX_BOX_SIZE: f32 = 96.;

/// A validated custom board layout, ready to draw in place of the built-in one.
#[derive(Clone, Debug, PartialEq)]
pub struct CustomBoardModel {
    /// Optional display name from the file; `None` when the file omits it.
    pub name: Option<String>,
    /// The parts in file order. Always contains the `board` part.
    pub parts: Vec<PartShape>,
}

/// Why a custom model file was rejected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BoardModelError {
    /// The file is larger than [`MAX_MODEL_BYTES`].
    TooLarge,
    /// The file is not valid JSON or has unexpected fields.
    InvalidJson,
    /// The `format` field is missing or not `argus-board-model`.
    UnsupportedFormat,
    /// The `version` field is missing or not [`CUSTOM_MODEL_VERSION`].
    UnsupportedVersion,
    /// The model has no `board` part, or marks it empty.
    MissingBoard,
    /// A part key is not one of the documented part ids.
    UnknownPart(String),
    /// A part key appears more than once.
    DuplicatePart(String),
    /// A part's boxes, role, anchor or name are outside the rules.
    InvalidGeometry(String),
}

impl BoardModelError {
    /// The locale key describing this error; unknown/duplicate part and
    /// geometry errors take the part name as `{name}`.
    pub fn message_key(&self) -> &'static str {
        match self {
            BoardModelError::TooLarge => "hardware.model.error.tooLarge",
            BoardModelError::InvalidJson => "hardware.model.error.json",
            BoardModelError::UnsupportedFormat => "hardware.model.error.format",
            BoardModelError::UnsupportedVersion => "hardware.model.error.version",
            BoardModelError::MissingBoard => "hardware.model.error.board",
            BoardModelError::UnknownPart(_) | BoardModelError::DuplicatePart(_) => {
                "hardware.model.error.part"
            }
            BoardModelError::InvalidGeometry(_) => "hardware.model.error.geometry",
        }
    }

    /// The part name carried by part-related errors.
    pub fn part_name(&self) -> Option<&str> {
        match self {
            BoardModelError::UnknownPart(name)
            | BoardModelError::DuplicatePart(name)
            | BoardModelError::InvalidGeometry(name) => Some(name),
            _ => None,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawModel {
    format: Option<String>,
    version: Option<u32>,
    name: Option<String>,
    parts: Option<Vec<RawPart>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPart {
    part: String,
    boxes: Vec<RawBox>,
    role: Option<String>,
    anchor: Option<[f32; 3]>,
    empty: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawBox {
    center: [f32; 3],
    size: [f32; 3],
}

/// Every part id a custom model may use, in the documented order.
pub fn all_part_ids() -> Vec<PartId> {
    let mut ids = vec![PartId::Board];
    ids.extend((0..MAX_CPU_SOCKETS).map(PartId::Cpu));
    ids.extend((0..MAX_RAM_SLOTS).map(PartId::Ram));
    ids.extend((0..M2_BAYS).map(PartId::M2));
    ids.extend((0..SATA_BAYS).map(PartId::Sata));
    ids.extend((0..GPU_SLOTS).map(PartId::Gpu));
    ids.extend((0..NIC_PORTS).map(PartId::Nic));
    ids.extend([PartId::Vrm, PartId::Chipset, PartId::SelfCheck, PartId::Io]);
    ids
}

/// Parses a documented part key such as `cpu0`, `cpu1`, `ram0`, `m2_0` or
/// `gpu1`. The bare `cpu` key is accepted as `cpu0` for older files.
pub fn parse_part_id(key: &str) -> Option<PartId> {
    let key = key.trim().to_ascii_lowercase();
    if key == "cpu" {
        return Some(PartId::Cpu(0));
    }
    all_part_ids().into_iter().find(|id| id.key() == key)
}

/// Parses a colour role name, ignoring case and `-`/`_` separators.
pub fn parse_role(name: &str) -> Option<ColorRole> {
    let normalized = name.trim().to_ascii_lowercase().replace(['-', '_'], "");
    Some(match normalized.as_str() {
        "board" => ColorRole::Board,
        "socket" => ColorRole::Socket,
        "chip" => ColorRole::Chip,
        "memory" => ColorRole::Memory,
        "memoryslot" => ColorRole::MemorySlot,
        "storage" => ColorRole::Storage,
        "storageempty" => ColorRole::StorageEmpty,
        "gpu" => ColorRole::Gpu,
        "gpuempty" => ColorRole::GpuEmpty,
        "nic" => ColorRole::Nic,
        "heatsink" => ColorRole::Heatsink,
        "metal" => ColorRole::Metal,
        "button" => ColorRole::Button,
        "connector" => ColorRole::Connector,
        _ => return None,
    })
}

/// The colour role a part gets when the file does not set one.
pub fn default_role(id: PartId, empty: bool) -> ColorRole {
    match id {
        PartId::Board => ColorRole::Board,
        PartId::Cpu(_) => ColorRole::Socket,
        PartId::Ram(_) if empty => ColorRole::MemorySlot,
        PartId::Ram(_) => ColorRole::Memory,
        PartId::M2(_) | PartId::Sata(_) if empty => ColorRole::StorageEmpty,
        PartId::M2(_) | PartId::Sata(_) => ColorRole::Storage,
        PartId::Gpu(_) if empty => ColorRole::GpuEmpty,
        PartId::Gpu(_) => ColorRole::Gpu,
        PartId::Nic(_) => ColorRole::Nic,
        PartId::Vrm => ColorRole::Heatsink,
        PartId::Chipset => ColorRole::Chip,
        PartId::SelfCheck => ColorRole::Button,
        PartId::Io
        | PartId::IoDp(_)
        | PartId::IoHdmi
        | PartId::IoTypeC(_)
        | PartId::IoUsbA(_)
        | PartId::IoAudio(_)
        | PartId::IoAntenna(_)
        | PartId::IoBiosFlashback
        | PartId::Power24Pin
        | PartId::CpuPower8(_)
        | PartId::Gen5Aux6
        | PartId::FrontUsbC
        | PartId::FrontUsb3(_)
        | PartId::FrontUsb2(_)
        | PartId::FanHeader(_)
        | PartId::AuraHeader(_)
        | PartId::SataPower(_) => ColorRole::Connector,
        PartId::CrystalSound => ColorRole::Metal,
        PartId::CmosBattery | PartId::FrontButtonCluster => ColorRole::Chip,
    }
}

fn finite_vec3(value: [f32; 3]) -> Option<Vec3> {
    let vec = Vec3::new(value[0], value[1], value[2]);
    (vec.x.is_finite() && vec.y.is_finite() && vec.z.is_finite()).then_some(vec)
}

fn within_coordinates(vec: Vec3) -> bool {
    vec.x.abs() <= MAX_COORDINATE && vec.y.abs() <= MAX_COORDINATE && vec.z.abs() <= MAX_COORDINATE
}

/// Parses and validates a custom model file against the documented rules.
pub fn parse_board_model(source: &str) -> Result<CustomBoardModel, BoardModelError> {
    if source.len() > MAX_MODEL_BYTES {
        return Err(BoardModelError::TooLarge);
    }
    let raw: RawModel = serde_json::from_str(source).map_err(|_| BoardModelError::InvalidJson)?;
    if raw.format.as_deref() != Some(CUSTOM_MODEL_FORMAT) {
        return Err(BoardModelError::UnsupportedFormat);
    }
    if raw.version != Some(CUSTOM_MODEL_VERSION) {
        return Err(BoardModelError::UnsupportedVersion);
    }
    let name = match raw.name {
        Some(name) => {
            let trimmed = name.trim().to_string();
            if trimmed.chars().count() > 64 {
                return Err(BoardModelError::InvalidGeometry("name".into()));
            }
            (!trimmed.is_empty()).then_some(trimmed)
        }
        None => None,
    };
    let raw_parts = raw.parts.unwrap_or_default();
    if raw_parts.is_empty() || raw_parts.len() > MAX_MODEL_PARTS {
        return Err(BoardModelError::InvalidGeometry("parts".into()));
    }
    let mut seen = HashSet::new();
    let mut parts = Vec::with_capacity(raw_parts.len());
    for raw_part in raw_parts {
        let id = parse_part_id(&raw_part.part)
            .ok_or_else(|| BoardModelError::UnknownPart(raw_part.part.clone()))?;
        if !seen.insert(id) {
            return Err(BoardModelError::DuplicatePart(raw_part.part));
        }
        let key = id.key();
        if raw_part.boxes.is_empty() || raw_part.boxes.len() > MAX_BOXES_PER_PART {
            return Err(BoardModelError::InvalidGeometry(key));
        }
        let mut boxes = Vec::with_capacity(raw_part.boxes.len());
        let mut min = Vec3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY);
        let mut max = Vec3::new(f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
        for raw_box in raw_part.boxes {
            let center = finite_vec3(raw_box.center)
                .ok_or_else(|| BoardModelError::InvalidGeometry(key.clone()))?;
            let size = finite_vec3(raw_box.size)
                .ok_or_else(|| BoardModelError::InvalidGeometry(key.clone()))?;
            if !within_coordinates(center)
                || !(MIN_BOX_SIZE..=MAX_BOX_SIZE).contains(&size.x)
                || !(MIN_BOX_SIZE..=MAX_BOX_SIZE).contains(&size.y)
                || !(MIN_BOX_SIZE..=MAX_BOX_SIZE).contains(&size.z)
            {
                return Err(BoardModelError::InvalidGeometry(key));
            }
            let b = Box3::new(center, size);
            let (bmin, bmax) = (b.min(), b.max());
            min = Vec3::new(min.x.min(bmin.x), min.y.min(bmin.y), min.z.min(bmin.z));
            max = Vec3::new(max.x.max(bmax.x), max.y.max(bmax.y), max.z.max(bmax.z));
            boxes.push(b);
        }
        let empty = raw_part.empty.unwrap_or(false);
        if id == PartId::Board && empty {
            return Err(BoardModelError::MissingBoard);
        }
        let role = match raw_part.role.as_deref() {
            Some(name) => {
                parse_role(name).ok_or_else(|| BoardModelError::InvalidGeometry(key.clone()))?
            }
            None => default_role(id, empty),
        };
        let anchor = match raw_part.anchor {
            Some(anchor) => finite_vec3(anchor)
                .filter(|vec| within_coordinates(*vec))
                .ok_or_else(|| BoardModelError::InvalidGeometry(key.clone()))?,
            None => Vec3::new(
                (min.x + max.x) * 0.5,
                (min.y + max.y) * 0.5,
                (min.z + max.z) * 0.5,
            ),
        };
        parts.push(PartShape {
            id,
            role,
            boxes,
            anchor,
            deco: PartDeco::None,
            empty,
        });
    }
    if !seen.contains(&PartId::Board) {
        return Err(BoardModelError::MissingBoard);
    }
    Ok(CustomBoardModel { name, parts })
}

/// A small complete model that follows the rules, used as the fixture's
/// import sample and as the documented starting point.
pub const EXAMPLE_MODEL: &str = r#"{
  "format": "argus-board-model",
  "version": 1,
  "name": "Example Board",
  "parts": [
    { "part": "board", "boxes": [{ "center": [0, -0.22, 0], "size": [22, 0.44, 22] }] },
    { "part": "cpu0", "boxes": [{ "center": [-3.2, 0.7, -4.2], "size": [5.2, 1.4, 5.2] }] },
    { "part": "ram0", "boxes": [{ "center": [2.6, 1.6, -1.8], "size": [1.1, 3.2, 9.0] }] },
    { "part": "m2_0", "boxes": [{ "center": [-4.2, 0.35, 2.0], "size": [8.0, 0.7, 2.2] }] },
    { "part": "gpu0", "boxes": [{ "center": [-3.6, 1.2, 6.2], "size": [12.0, 2.4, 3.0] }] },
    { "part": "vrm", "boxes": [
      { "center": [-8.2, 1.0, -4.2], "size": [1.6, 2.0, 5.0] },
      { "center": [-8.2, 1.0, 2.0], "size": [1.6, 2.0, 5.0] }
    ] },
    { "part": "chipset", "boxes": [{ "center": [7.6, 0.5, 3.0], "size": [2.6, 1.0, 2.6] }] },
    { "part": "selfcheck", "boxes": [{ "center": [8.4, 0.4, 8.4], "size": [2.0, 0.8, 2.0] }] },
    { "part": "io", "boxes": [{ "center": [0, 1.6, -10.2], "size": [12.0, 3.2, 1.4] }] }
  ]
}"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn example_model_follows_the_rules() {
        let model = parse_board_model(EXAMPLE_MODEL).expect("example parses");
        assert_eq!(model.name.as_deref(), Some("Example Board"));
        assert_eq!(model.parts.len(), 9);
        let board = model.parts.iter().find(|p| p.id == PartId::Board).unwrap();
        assert_eq!(board.role, ColorRole::Board);
        let cpu = model.parts.iter().find(|p| p.id == PartId::Cpu(0)).unwrap();
        assert!((cpu.anchor.x + 3.2).abs() < 1e-4);
        assert!((cpu.anchor.y - 0.7).abs() < 1e-4);
        assert!((cpu.anchor.z + 4.2).abs() < 1e-4);
        let vrm = model.parts.iter().find(|p| p.id == PartId::Vrm).unwrap();
        assert_eq!(vrm.boxes.len(), 2);
    }

    #[test]
    fn role_and_empty_override_the_defaults() {
        let source = r#"{
          "format": "argus-board-model", "version": 1,
          "parts": [
            { "part": "board", "boxes": [{ "center": [0, -0.2, 0], "size": [24, 0.4, 24] }] },
            { "part": "gpu1", "role": "gpu-empty", "empty": true, "boxes": [{ "center": [0, 0.5, 5], "size": [8, 1, 2] }] }
          ]
        }"#;
        let model = parse_board_model(source).expect("valid");
        let gpu = model.parts.iter().find(|p| p.id == PartId::Gpu(1)).unwrap();
        assert_eq!(gpu.role, ColorRole::GpuEmpty);
        assert!(gpu.empty);
    }

    #[test]
    fn rejects_bad_format_version_and_missing_board() {
        assert_eq!(
            parse_board_model("{").unwrap_err(),
            BoardModelError::InvalidJson
        );
        assert_eq!(
            parse_board_model(r#"{"format":"other","version":1,"parts":[]}"#).unwrap_err(),
            BoardModelError::UnsupportedFormat
        );
        assert_eq!(
            parse_board_model(r#"{"format":"argus-board-model","version":2,"parts":[]}"#)
                .unwrap_err(),
            BoardModelError::UnsupportedVersion
        );
        assert_eq!(
            parse_board_model(
                r#"{"format":"argus-board-model","version":1,"parts":[{"part":"cpu","boxes":[{"center":[0,1,0],"size":[4,1,4]}]}]}"#
            )
            .unwrap_err(),
            BoardModelError::MissingBoard
        );
    }

    #[test]
    fn rejects_unknown_duplicate_and_invalid_parts() {
        let base = r#"{"format":"argus-board-model","version":1,"parts":[
            {"part":"board","boxes":[{"center":[0,-0.2,0],"size":[24,0.4,24]}]},
            {"part":"fan","boxes":[{"center":[0,1,0],"size":[4,1,4]}]}
        ]}"#;
        assert_eq!(
            parse_board_model(base).unwrap_err(),
            BoardModelError::UnknownPart("fan".into())
        );
        let duplicate = r#"{"format":"argus-board-model","version":1,"parts":[
            {"part":"board","boxes":[{"center":[0,-0.2,0],"size":[24,0.4,24]}]},
            {"part":"cpu","boxes":[{"center":[0,1,0],"size":[4,1,4]}]},
            {"part":"cpu","boxes":[{"center":[1,1,0],"size":[4,1,4]}]}
        ]}"#;
        assert_eq!(
            parse_board_model(duplicate).unwrap_err(),
            BoardModelError::DuplicatePart("cpu".into())
        );
        let bad_box = r#"{"format":"argus-board-model","version":1,"parts":[
            {"part":"board","boxes":[{"center":[0,-0.2,0],"size":[24,0.4,24]}]},
            {"part":"cpu","boxes":[{"center":[0,1,0],"size":[0,1,4]}]}
        ]}"#;
        assert_eq!(
            parse_board_model(bad_box).unwrap_err(),
            BoardModelError::InvalidGeometry("cpu0".into())
        );
        let bad_role = r#"{"format":"argus-board-model","version":1,"parts":[
            {"part":"board","boxes":[{"center":[0,-0.2,0],"size":[24,0.4,24]}]},
            {"part":"cpu","role":"glow","boxes":[{"center":[0,1,0],"size":[4,1,4]}]}
        ]}"#;
        assert_eq!(
            parse_board_model(bad_role).unwrap_err(),
            BoardModelError::InvalidGeometry("cpu0".into())
        );
    }

    #[test]
    fn dual_socket_cpu_parts_parse_and_bare_cpu_is_the_first() {
        let source = r#"{
          "format": "argus-board-model", "version": 1,
          "parts": [
            { "part": "board", "boxes": [{ "center": [0, -0.2, 0], "size": [24, 0.4, 24] }] },
            { "part": "cpu0", "boxes": [{ "center": [0, 1, -5], "size": [4, 1, 4] }] },
            { "part": "cpu1", "boxes": [{ "center": [0, 1, 0], "size": [4, 1, 4] }] }
          ]
        }"#;
        let model = parse_board_model(source).expect("valid");
        assert!(model.parts.iter().any(|p| p.id == PartId::Cpu(0)));
        assert!(model.parts.iter().any(|p| p.id == PartId::Cpu(1)));
        assert_eq!(parse_part_id("cpu"), Some(PartId::Cpu(0)));
        assert_eq!(parse_part_id("cpu2"), None);
    }

    #[test]
    fn part_keys_round_trip() {
        for id in all_part_ids() {
            assert_eq!(parse_part_id(&id.key()), Some(id));
        }
        assert_eq!(parse_part_id("ram9"), None);
        assert_eq!(parse_part_id("m2-0"), None);
    }
}
