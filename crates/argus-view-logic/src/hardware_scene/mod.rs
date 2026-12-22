//! The hardware center's 3D motherboard as pure geometry: the orbit camera,
//! the board's parts and layout, picking, and (in `binding`) how live
//! hardware readings colour the parts. Nothing here depends on GPUI: the
//! interface projects the boxes and paints them.
pub mod appearance;
pub mod binding;
pub mod board;
pub mod camera;
pub mod custom;
pub mod decor;
pub mod math;
pub mod mesh;
pub mod pick;
pub mod zones;

pub use appearance::{
    APPEARANCE_FORMAT, APPEARANCE_VERSION, Appearance, COLOR_PRESETS, RegionLook, SurfaceStyle,
};
pub use binding::{
    CpuReading, DiskReading, GpuReading, MemoryReading, NicReading, PartStatus, PartVisual,
    SceneReadings,
};
pub use board::{
    BoardCounts, Box3, ColorRole, DeviceForm, MAX_CPU_SOCKETS, PartCategory, PartDeco, PartId,
    PartKind, PartShape, annotated_parts, annotated_parts_all, layout, layout_for,
};
pub use camera::{Camera, Ray, ScreenPoint};
pub use custom::{
    BoardModelError, CustomBoardModel, EXAMPLE_MODEL, parse_board_model, parse_part_id,
};
pub use decor::{BoardDetail, Cylinder3, DetailColor, DetailShape, details_for};
pub use math::Vec3;
pub use mesh::{
    MAX_MESH_BYTES, MAX_MESH_REGIONS, MAX_MESH_TRIANGLES, MeshError, MeshFormat, MeshModel,
    MeshRegion, MeshTriangle, example_mesh_obj, example_mesh_stl, parse_mesh, pick_mesh_region,
};
pub use pick::{RenderBox, RenderEntry, pick_at, ray_box, sorted_boxes, sorted_entries};
pub use zones::{CircuitZone, ZoneId, zones_for};
