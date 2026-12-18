//! The hardware center's 3D motherboard as pure geometry: the orbit camera,
//! the board's parts and layout, picking, and (in `binding`) how live
//! hardware readings colour the parts. Nothing here depends on GPUI: the
//! interface projects the boxes and paints them.
pub mod binding;
pub mod board;
pub mod camera;
pub mod math;
pub mod pick;

pub use binding::{
    CpuReading, DiskReading, GpuReading, MemoryReading, NicReading, PartStatus, PartVisual,
    SceneReadings,
};
pub use board::{BoardCounts, Box3, ColorRole, PartDeco, PartId, PartKind, PartShape, layout};
pub use camera::{Camera, Ray, ScreenPoint};
pub use math::Vec3;
pub use pick::{RenderBox, pick_at, ray_box, sorted_boxes};
