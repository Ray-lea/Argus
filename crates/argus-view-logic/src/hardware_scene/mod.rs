//! The hardware center's 3D motherboard as pure geometry: the orbit camera,
//! the board's parts and layout, picking, and (in `binding`) how live
//! hardware readings colour the parts. Nothing here depends on GPUI: the
//! interface projects the boxes and paints them.
pub mod binding;
pub mod board;
pub mod camera;
pub mod custom;
pub mod math;
pub mod pick;

pub use binding::{
    CpuReading, DiskReading, GpuReading, MemoryReading, NicReading, PartStatus, PartVisual,
    SceneReadings,
};
pub use board::{
    BoardCounts, Box3, ColorRole, DeviceForm, MAX_CPU_SOCKETS, PartDeco, PartId, PartKind,
    PartShape, layout, layout_for,
};
pub use camera::{Camera, Ray, ScreenPoint};
pub use custom::{
    BoardModelError, CustomBoardModel, EXAMPLE_MODEL, parse_board_model, parse_part_id,
};
pub use math::Vec3;
pub use pick::{RenderBox, pick_at, ray_box, sorted_boxes};
