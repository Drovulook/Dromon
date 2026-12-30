//! Buffers GPU constants : créés une fois au démarrage, jamais modifiés ensuite.

use super::object_mesh_handler::ObjectMeshHandler;
use crate::app::engine::marching_cubes::gpu_tables::GpuMarchingCubesTables;
use crate::app::engine::renderer::buffer::Buffer;
use crate::app::engine::renderer::compute::buffer_barrier;
use crate::app::engine::renderer::renderer_initialize::submit_one_time;
use crate::app::engine::rendering_context::RenderingContext;
use anyhow::Result;
use ash::vk;
use std::sync::Arc;

/// N'y ranger que ce qui ne dépend d'aucun réglage : rien ici n'est renvoyé au hot reload.
pub(crate) struct StaticBuffers {
    /// Un [`GpuMarchingCubesTables`], lu par les compute shaders du mailleur, qui en garde
    /// une copropriété : son descriptor set le référence.
    pub marching_cubes_tables: Arc<Buffer>,
}

impl StaticBuffers {
    /// Crée et remplit les buffers. Bloquant (envoi GPU).
    pub fn new(context: &Arc<RenderingContext>) -> Result<StaticBuffers> {
        let (tables_staging, marching_cubes_tables) =
            ObjectMeshHandler::create_staging_and_device_buffer(
                context.clone(),
                &[GpuMarchingCubesTables::new()],
                vk::BufferUsageFlags::STORAGE_BUFFER,
            )?;
        submit_one_time(context, |cb| {
            let device = &context.device;
            let region = vk::BufferCopy::default()
                .size(size_of::<GpuMarchingCubesTables>() as vk::DeviceSize);
            unsafe {
                device.cmd_copy_buffer(
                    cb,
                    tables_staging.buffer,
                    marching_cubes_tables.buffer,
                    &[region],
                )
            };
            // Attendre la fin de la copie ne suffit pas : elle doit aussi être rendue
            // visible aux caches des compute shaders.
            buffer_barrier(
                device,
                cb,
                marching_cubes_tables.buffer,
                (vk::PipelineStageFlags2::COPY, vk::AccessFlags2::TRANSFER_WRITE),
                (vk::PipelineStageFlags2::COMPUTE_SHADER, vk::AccessFlags2::SHADER_STORAGE_READ),
            );
            Ok(())
        })?;
        // Copie exécutée : le staging est détruit ici.
        Ok(StaticBuffers {
            marching_cubes_tables: Arc::new(marching_cubes_tables),
        })
    }
}
