//! Application services separated from rendering and platform window lifecycle.
pub mod automation;
pub mod channel;
pub mod commands;
pub mod config;
pub mod desktop_identity;
pub mod explorer;
pub mod installer;
pub mod installing;
pub mod plugins;
pub mod ports;
pub mod preferences;
pub mod read_marker;
pub mod reveal;
pub mod sampler;
pub mod settings;
mod staging;
pub mod tasks;
#[cfg(test)]
mod test_dir;
