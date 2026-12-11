//! Argus: the compiled shaders of a debug build, kept for the process.
//!
//! A debug build compiles its shaders from `shaders.hlsl` with FXC
//! (`build_shader_blob`) for every renderer, that is for every window it
//! opens: some twenty compiles, the better part of a second in an
//! unoptimized build, with the UI thread waiting. A window after the first
//! reuses the first one's bytecode instead, which does not depend on the
//! device. Renderers are made on the UI thread and the blobs are not `Send`,
//! so they are kept per thread. A change to `shaders.hlsl` shows in the
//! next process, as the development script restarts it. Release builds embed
//! the compiled shaders and do not use this.

use super::shader_resources::{ShaderModule, ShaderTarget, build_shader_blob};
use anyhow::Result;
use std::cell::RefCell;
use windows::Win32::Graphics::Direct3D::ID3DBlob;

thread_local! {
    static BLOBS: RefCell<Vec<((ShaderModule, ShaderTarget), ID3DBlob)>> =
        const { RefCell::new(Vec::new()) };
}

/// The bytecode of `module`'s `target` stage, compiled the first time a
/// renderer on this thread asks for it.
pub(super) fn blob(module: ShaderModule, target: ShaderTarget) -> Result<ID3DBlob> {
    let key = (module, target);
    let kept = BLOBS.with_borrow(|blobs| {
        blobs
            .iter()
            .find(|(kept, _)| *kept == key)
            .map(|(_, blob)| blob.clone())
    });
    if let Some(blob) = kept {
        return Ok(blob);
    }
    let blob = build_shader_blob(module, target)?;
    BLOBS.with_borrow_mut(|blobs| blobs.push((key, blob.clone())));
    Ok(blob)
}
