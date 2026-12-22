//! Grille de valeurs évaluée sur GPU puis relue : un thread par nœud, un `f32` par nœud.
//!
//! Contrat d'un harnais de grille (ex. `procgen/objgen.slang`) :
//! - binding 0 : `RWStructuredBuffer<float>`, nœud `(i, j, k)` à l'indice
//!   `i + nx·(j + ny·k)` ;
//! - push constants : [`GridPushConstants`] ;
//! - `numthreads(4, 4, 4)` ([`WORKGROUP_SIZE`]).

use crate::app::engine::renderer::buffer::Buffer;
use crate::app::engine::renderer::compute::{ComputePass, copy_to_readback, read_buffer};
use crate::app::engine::renderer::renderer_initialize::submit_one_time;
use crate::app::engine::rendering_context::RenderingContext;
use anyhow::{Result, ensure};
use ash::vk;
use bytemuck::{Pod, Zeroable};
use glam::{UVec3, Vec3};
use std::sync::Arc;

/// ⚠ = `numthreads` du harnais, sur chaque axe.
const WORKGROUP_SIZE: u32 = 4;
/// ⚠ = binding de la grille dans le harnais.
const GRID_BINDING: u32 = 0;
/// Au-delà de 64 Mio (un bloc de l'allocateur), grille et relecture prennent chacune un
/// bloc dédié, gardé jusqu'à la fermeture (cf. Dette-Technique) mais réutilisé ensuite.
const MAX_GRID_BYTES: usize = 160 * 1024 * 1024;

/// Disposition de la grille : nœud `(i, j, k)` en `origin + step·(i, j, k)`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct GridSpec {
    pub origin: Vec3,
    pub step: f32,
    pub dims: UVec3,
}

impl GridSpec {
    pub fn len(&self) -> usize {
        self.dims.x as usize * self.dims.y as usize * self.dims.z as usize
    }
}

/// Valeurs relues : nœud `(i, j, k)` à l'indice `i + nx·(j + ny·k)`.
pub(crate) struct Grid {
    pub spec: GridSpec,
    pub values: Vec<f32>,
}

/// ⚠ Disposition = `GridPushConstants` du harnais (32 octets, mêmes offsets en
/// std140 et std430 : un `float3` suivi d'un scalaire occupe 16 octets).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GridPushConstants {
    origin: [f32; 3],
    step: f32,
    dims: [u32; 3],
    seed: u32,
}

/// Exécute le point d'entrée `spirv` sur chaque nœud de `spec` et relit la grille.
/// Bloquant : attend la fin du GPU.
pub(crate) fn evaluate(
    context: &Arc<RenderingContext>,
    spirv: &[u32],
    spec: GridSpec,
    seed: u32,
) -> Result<Grid> {
    let len = spec.len();
    let bytes = len * std::mem::size_of::<f32>();
    ensure!(len > 0, "grille vide : {:?}", spec.dims);
    ensure!(
        bytes <= MAX_GRID_BYTES,
        "grille de {} Mio : au plus {} Mio",
        bytes >> 20,
        MAX_GRID_BYTES >> 20
    );

    let pass = ComputePass::new(
        context,
        spirv,
        &[GRID_BINDING],
        None,
        std::mem::size_of::<GridPushConstants>(),
    )?;
    let grid_buffer = Buffer::new(
        context.clone(),
        bytes as vk::DeviceSize,
        vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_SRC,
        vk::MemoryPropertyFlags::DEVICE_LOCAL,
    )?;
    let readback = Buffer::readback(context, bytes as vk::DeviceSize)?;
    pass.bind_buffer(GRID_BINDING, &grid_buffer);

    let push = GridPushConstants {
        origin: spec.origin.to_array(),
        step: spec.step,
        dims: spec.dims.to_array(),
        seed,
    };
    let groups = spec.dims.map(|n| n.div_ceil(WORKGROUP_SIZE));
    submit_one_time(context, |cb| {
        pass.dispatch(cb, None, &push, groups);
        copy_to_readback(
            &context.device,
            cb,
            &grid_buffer,
            &readback,
            bytes as vk::DeviceSize,
        );
        Ok(())
    })?;

    Ok(Grid {
        spec,
        values: read_buffer(&readback, len)?,
    })
}
