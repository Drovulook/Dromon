//! Grille de valeurs évaluée sur GPU puis relue : un thread par nœud, un `f32` par nœud.
//!
//! Contrat d'un harnais de grille (ex. `procgen/objgen.slang`) :
//! - binding 0 : `RWStructuredBuffer<float>`, nœud `(i, j, k)` à l'indice
//!   `i + nx·(j + ny·k)` ;
//! - push constants : [`GridPushConstants`] ;
//! - `numthreads(4, 4, 4)` ([`WORKGROUP_SIZE`]).

use super::gpu::{compute_pipeline, read_buffer};
use crate::app::engine::renderer::buffer::Buffer;
use crate::app::engine::renderer::renderer_initialize::submit_one_time;
use crate::app::engine::rendering_context::RenderingContext;
use anyhow::{Result, ensure};
use ash::vk;
use bytemuck::{Pod, Zeroable};
use glam::{UVec3, Vec3};
use std::sync::Arc;

/// ⚠ = `numthreads` du harnais, sur chaque axe.
const WORKGROUP_SIZE: u32 = 4;
/// Un bloc de l'allocateur : au-delà, bloc dédié jamais rendu (cf. Dette-Technique).
const MAX_GRID_BYTES: usize = 64 * 1024 * 1024;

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

    /// ⚠ Même formule que le harnais.
    #[inline]
    pub fn index(&self, i: UVec3) -> usize {
        i.x as usize + self.dims.x as usize * (i.y as usize + self.dims.y as usize * i.z as usize)
    }

    pub fn position(&self, i: UVec3) -> Vec3 {
        self.origin + self.step * i.as_vec3()
    }
}

/// Valeurs relues, indexées par [`GridSpec::index`].
pub(crate) struct Grid {
    pub spec: GridSpec,
    pub values: Vec<f32>,
}

impl Grid {
    #[inline]
    pub fn at(&self, i: UVec3) -> f32 {
        self.values[self.spec.index(i)]
    }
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

    let pipeline = GridPipeline::new(context, spirv)?;
    let grid_buffer = Buffer::new(
        context.clone(),
        bytes as vk::DeviceSize,
        vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_SRC,
        vk::MemoryPropertyFlags::DEVICE_LOCAL,
    )?;
    let readback = Buffer::readback(context, bytes as vk::DeviceSize)?;
    pipeline.write_buffer(&grid_buffer);

    let push = GridPushConstants {
        origin: spec.origin.to_array(),
        step: spec.step,
        dims: spec.dims.to_array(),
        seed,
    };
    let groups = spec.dims.map(|n| n.div_ceil(WORKGROUP_SIZE));
    submit_one_time(context, |cb| {
        let device = &context.device;
        unsafe {
            device.cmd_bind_pipeline(cb, vk::PipelineBindPoint::COMPUTE, pipeline.pipeline);
            device.cmd_bind_descriptor_sets(
                cb,
                vk::PipelineBindPoint::COMPUTE,
                pipeline.layout,
                0,
                &[pipeline.set],
                &[],
            );
            device.cmd_push_constants(
                cb,
                pipeline.layout,
                vk::ShaderStageFlags::COMPUTE,
                0,
                bytemuck::bytes_of(&push),
            );
            device.cmd_dispatch(cb, groups.x, groups.y, groups.z);
        }
        // Écritures du shader → lecture par la copie.
        buffer_barrier(
            device,
            cb,
            grid_buffer.buffer,
            (vk::PipelineStageFlags2::COMPUTE_SHADER, vk::AccessFlags2::SHADER_STORAGE_WRITE),
            (vk::PipelineStageFlags2::COPY, vk::AccessFlags2::TRANSFER_READ),
        );
        unsafe {
            device.cmd_copy_buffer(
                cb,
                grid_buffer.buffer,
                readback.buffer,
                &[vk::BufferCopy::default().size(bytes as vk::DeviceSize)],
            );
        }
        // La fin d'exécution ne suffit pas : la copie doit être rendue visible au CPU.
        buffer_barrier(
            device,
            cb,
            readback.buffer,
            (vk::PipelineStageFlags2::COPY, vk::AccessFlags2::TRANSFER_WRITE),
            (vk::PipelineStageFlags2::HOST, vk::AccessFlags2::HOST_READ),
        );
        Ok(())
    })?;

    Ok(Grid {
        spec,
        values: read_buffer(&readback, len)?,
    })
}

/// Barrière sur tout `buffer`, de `(étape, accès)` source vers destination.
fn buffer_barrier(
    device: &ash::Device,
    cb: vk::CommandBuffer,
    buffer: vk::Buffer,
    src: (vk::PipelineStageFlags2, vk::AccessFlags2),
    dst: (vk::PipelineStageFlags2, vk::AccessFlags2),
) {
    let barrier = vk::BufferMemoryBarrier2::default()
        .src_stage_mask(src.0)
        .src_access_mask(src.1)
        .dst_stage_mask(dst.0)
        .dst_access_mask(dst.1)
        .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .buffer(buffer)
        .size(vk::WHOLE_SIZE);
    unsafe {
        device.cmd_pipeline_barrier2(
            cb,
            &vk::DependencyInfo::default().buffer_memory_barriers(&[barrier]),
        );
    }
}

/// Objets Vulkan de la passe, détruits ensemble (`Drop`), y compris si la création
/// échoue en route : les champs encore nuls sont ignorés par Vulkan.
struct GridPipeline {
    context: Arc<RenderingContext>,
    /// Un storage buffer, binding 0.
    set_layout: vk::DescriptorSetLayout,
    layout: vk::PipelineLayout,
    pipeline: vk::Pipeline,
    pool: vk::DescriptorPool,
    set: vk::DescriptorSet,
}

impl GridPipeline {
    fn new(context: &Arc<RenderingContext>, spirv: &[u32]) -> Result<Self> {
        let mut p = Self {
            context: context.clone(),
            set_layout: vk::DescriptorSetLayout::null(),
            layout: vk::PipelineLayout::null(),
            pipeline: vk::Pipeline::null(),
            pool: vk::DescriptorPool::null(),
            set: vk::DescriptorSet::null(),
        };
        let device = &context.device;

        let bindings = [vk::DescriptorSetLayoutBinding::default()
            .binding(0)
            .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
            .descriptor_count(1)
            .stage_flags(vk::ShaderStageFlags::COMPUTE)];
        p.set_layout = unsafe {
            device.create_descriptor_set_layout(
                &vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings),
                None,
            )?
        };
        let push_ranges = [vk::PushConstantRange::default()
            .stage_flags(vk::ShaderStageFlags::COMPUTE)
            .offset(0)
            .size(std::mem::size_of::<GridPushConstants>() as u32)];
        p.layout = unsafe {
            device.create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default()
                    .set_layouts(&[p.set_layout])
                    .push_constant_ranges(&push_ranges),
                None,
            )?
        };
        p.pipeline = compute_pipeline(device, spirv, p.layout)?;

        p.pool = unsafe {
            device.create_descriptor_pool(
                &vk::DescriptorPoolCreateInfo::default()
                    .pool_sizes(&[vk::DescriptorPoolSize::default()
                        .ty(vk::DescriptorType::STORAGE_BUFFER)
                        .descriptor_count(1)])
                    .max_sets(1),
                None,
            )?
        };
        p.set = unsafe {
            device.allocate_descriptor_sets(
                &vk::DescriptorSetAllocateInfo::default()
                    .descriptor_pool(p.pool)
                    .set_layouts(&[p.set_layout]),
            )?[0]
        };
        Ok(p)
    }

    /// `buffer` entier → binding 0.
    fn write_buffer(&self, buffer: &Buffer) {
        let info = [vk::DescriptorBufferInfo::default()
            .buffer(buffer.buffer)
            .offset(0)
            .range(vk::WHOLE_SIZE)];
        let write = vk::WriteDescriptorSet::default()
            .dst_set(self.set)
            .dst_binding(0)
            .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
            .buffer_info(&info);
        unsafe { self.context.device.update_descriptor_sets(&[write], &[]) };
    }
}

impl Drop for GridPipeline {
    fn drop(&mut self) {
        let device = &self.context.device;
        unsafe {
            // Détruire le pool libère son set.
            device.destroy_descriptor_pool(self.pool, None);
            device.destroy_pipeline(self.pipeline, None);
            device.destroy_pipeline_layout(self.layout, None);
            device.destroy_descriptor_set_layout(self.set_layout, None);
        }
    }
}
