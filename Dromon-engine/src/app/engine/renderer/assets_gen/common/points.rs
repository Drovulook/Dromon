//! Passe de recette évaluée en une liste de points, puis relue : un thread par point.
//!
//! Contrat d'un harnais de points (ex. `materialsMain` de `procgen/objgen.slang`) :
//! - binding 1 : `StructuredBuffer<float4>`, positions (w ignoré) ;
//! - binding 2 : `RWStructuredBuffer<T>`, un résultat par point, même indice ;
//! - push constants : [`PointsPushConstants`] ;
//! - `numthreads(64, 1, 1)` ([`WORKGROUP_SIZE`]).

use crate::app::engine::renderer::buffer::Buffer;
use crate::app::engine::renderer::compute::{ComputePass, copy_to_readback, read_buffer};
use crate::app::engine::renderer::renderer_initialize::submit_one_time;
use crate::app::engine::rendering_context::RenderingContext;
use anyhow::{Result, ensure};
use ash::vk;
use bytemuck::{Pod, Zeroable};
use glam::{UVec3, Vec3};
use std::sync::Arc;

/// ⚠ = `numthreads` du harnais, axe x.
const WORKGROUP_SIZE: u32 = 64;
/// ⚠ = bindings du harnais. Pas 0 : déjà pris par la grille dans le même fichier.
const POSITIONS_BINDING: u32 = 1;
const RESULTS_BINDING: u32 = 2;
/// Minimum garanti par Vulkan de `maxComputeWorkGroupCount[0]`.
const MAX_GROUPS: u32 = 65_535;

/// ⚠ Disposition = `PointsPushConstants` du harnais.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PointsPushConstants {
    count: u32,
    seed: u32,
}

/// Exécute le point d'entrée `spirv` en chaque point de `positions` et relit un `T` par
/// point, dans le même ordre. ⚠ `T` a la disposition std430 de la struct de sortie du
/// harnais. Bloquant : attend la fin du GPU.
pub(crate) fn evaluate<T: Pod>(
    context: &Arc<RenderingContext>,
    spirv: &[u32],
    positions: &[Vec3],
    seed: u32,
) -> Result<Vec<T>> {
    // Vulkan refuse les buffers de taille 0.
    if positions.is_empty() {
        return Ok(Vec::new());
    }
    let count = positions.len();
    let groups = (count as u32).div_ceil(WORKGROUP_SIZE);
    ensure!(
        count <= u32::MAX as usize && groups <= MAX_GROUPS,
        "{count} points : au plus {} par évaluation",
        MAX_GROUPS * WORKGROUP_SIZE
    );

    // std430 : un tableau de float3 a un pas de 16 octets → on envoie des float4.
    let padded: Vec<[f32; 4]> = positions.iter().map(|p| p.extend(0.0).to_array()).collect();
    let positions_bytes = std::mem::size_of_val(padded.as_slice()) as vk::DeviceSize;
    let results_bytes = (count * std::mem::size_of::<T>()) as vk::DeviceSize;

    let pass = ComputePass::new(
        context,
        spirv,
        &[POSITIONS_BINDING, RESULTS_BINDING],
        None,
        std::mem::size_of::<PointsPushConstants>(),
    )?;
    // Lues une seule fois par le shader : visibles du CPU, sans copie vers la mémoire GPU.
    let positions_buffer = Buffer::new(
        context.clone(),
        positions_bytes,
        vk::BufferUsageFlags::STORAGE_BUFFER,
        vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
    )?;
    // Écrit avant la soumission dans une mémoire cohérente : visible du GPU sans barrière.
    positions_buffer.upload(&padded)?;
    let results_buffer = Buffer::new(
        context.clone(),
        results_bytes,
        vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_SRC,
        vk::MemoryPropertyFlags::DEVICE_LOCAL,
    )?;
    let readback = Buffer::readback(context, results_bytes)?;
    pass.bind_buffer(POSITIONS_BINDING, &positions_buffer);
    pass.bind_buffer(RESULTS_BINDING, &results_buffer);

    let push = PointsPushConstants {
        count: count as u32,
        seed,
    };
    submit_one_time(context, |cb| {
        pass.dispatch(cb, None, &push, UVec3::new(groups, 1, 1));
        copy_to_readback(&context.device, cb, &results_buffer, &readback, results_bytes);
        Ok(())
    })?;

    read_buffer(&readback, count)
}
