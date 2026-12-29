//! Petits utilitaires Vulkan pour le compute (générateurs d'assets, terrain) : passe
//! compute à storage buffers, barrières, relecture.

use crate::app::engine::renderer::buffer::Buffer;
use crate::app::engine::renderer::pipelines::{create_compute_pipeline, create_shader_module};
use crate::app::engine::rendering_context::RenderingContext;
use anyhow::Result;
use ash::vk;
use bytemuck::Pod;
use glam::UVec3;
use std::sync::Arc;

/// Pipeline compute d'un SPIR-V ; le module ne sert qu'à la création.
pub(crate) fn compute_pipeline(
    device: &ash::Device,
    code: &[u32],
    layout: vk::PipelineLayout,
) -> Result<vk::Pipeline> {
    let module = create_shader_module(device, code)?;
    let pipeline = create_compute_pipeline(device, module, layout, vk::PipelineCache::null());
    unsafe { device.destroy_shader_module(module, None) };
    pipeline
}

/// Copie les `count` premiers éléments d'un buffer de relecture, une fois le GPU fini.
pub(crate) fn read_buffer<T: Pod>(buffer: &Buffer, count: usize) -> Result<Vec<T>> {
    let len = count * std::mem::size_of::<T>();
    let ptr = buffer.map()?;
    // SAFETY : l'appelant a créé le buffer d'au moins `len` octets ; il est mappé tant
    // qu'il vit, et le GPU a fini d'y écrire (`submit_one_time` attend la queue).
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
    // Copie octet à octet : le mapping ne garantit pas l'alignement de `T`.
    Ok(bytemuck::pod_collect_to_vec(bytes))
}

/// Barrière sur tout `buffer`, de `(étape, accès)` source vers destination.
pub(crate) fn buffer_barrier(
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

/// Enregistre la relecture de `bytes` octets de `src`, écrit par un compute shader,
/// vers `readback` : barrière, copie, puis barrière qui rend la copie visible au CPU.
pub(crate) fn copy_to_readback(
    device: &ash::Device,
    cb: vk::CommandBuffer,
    src: &Buffer,
    readback: &Buffer,
    bytes: vk::DeviceSize,
) {
    buffer_barrier(
        device,
        cb,
        src.buffer,
        (vk::PipelineStageFlags2::COMPUTE_SHADER, vk::AccessFlags2::SHADER_STORAGE_WRITE),
        (vk::PipelineStageFlags2::COPY, vk::AccessFlags2::TRANSFER_READ),
    );
    unsafe {
        device.cmd_copy_buffer(
            cb,
            src.buffer,
            readback.buffer,
            &[vk::BufferCopy::default().size(bytes)],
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
}

/// Une passe compute : un point d'entrée, des storage buffers (set 0, aux bindings
/// donnés), des push constants, et au besoin un set externe (set 1) : des ressources qui
/// appartiennent à un autre objet, comme les textures de `WorldMaps`. Objets Vulkan
/// détruits ensemble (`Drop`), y compris si la création échoue en route : les champs
/// encore nuls sont ignorés par Vulkan. Le set externe et son layout ne sont pas détruits.
pub(crate) struct ComputePass {
    context: Arc<RenderingContext>,
    set_layout: vk::DescriptorSetLayout,
    layout: vk::PipelineLayout,
    pipeline: vk::Pipeline,
    pool: vk::DescriptorPool,
    set: vk::DescriptorSet,
    /// La pipeline déclare un set 1 : chaque `dispatch` doit alors en fournir un.
    has_external_set: bool,
}

impl ComputePass {
    /// `bindings` : un storage buffer par numéro, ⚠ ceux du shader. `external_layout` :
    /// layout du set 1, ses bindings doivent inclure l'étage `COMPUTE`. `push_size` :
    /// taille de la struct de push constants, en octets.
    pub fn new(
        context: &Arc<RenderingContext>,
        spirv: &[u32],
        bindings: &[u32],
        external_layout: Option<vk::DescriptorSetLayout>,
        push_size: usize,
    ) -> Result<Self> {
        let mut p = Self {
            context: context.clone(),
            set_layout: vk::DescriptorSetLayout::null(),
            layout: vk::PipelineLayout::null(),
            pipeline: vk::Pipeline::null(),
            pool: vk::DescriptorPool::null(),
            set: vk::DescriptorSet::null(),
            has_external_set: external_layout.is_some(),
        };
        let device = &context.device;

        let layout_bindings: Vec<_> = bindings
            .iter()
            .map(|&b| {
                vk::DescriptorSetLayoutBinding::default()
                    .binding(b)
                    .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                    .descriptor_count(1)
                    .stage_flags(vk::ShaderStageFlags::COMPUTE)
            })
            .collect();
        p.set_layout = unsafe {
            device.create_descriptor_set_layout(
                &vk::DescriptorSetLayoutCreateInfo::default().bindings(&layout_bindings),
                None,
            )?
        };
        let push_ranges = [vk::PushConstantRange::default()
            .stage_flags(vk::ShaderStageFlags::COMPUTE)
            .offset(0)
            .size(push_size as u32)];
        // Le rang dans la liste donne le numéro du set : 0 = le nôtre, 1 = l'externe.
        // `chain` accepte une `Option` : elle s'itère comme une liste de 0 ou 1 élément.
        let set_layouts: Vec<_> = std::iter::once(p.set_layout).chain(external_layout).collect();
        p.layout = unsafe {
            device.create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default()
                    .set_layouts(&set_layouts)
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
                        .descriptor_count(bindings.len() as u32)])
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

    /// `buffer` entier → `binding` (l'un de ceux passés à [`ComputePass::new`]).
    pub fn bind_buffer(&self, binding: u32, buffer: &Buffer) {
        let info = [vk::DescriptorBufferInfo::default()
            .buffer(buffer.buffer)
            .offset(0)
            .range(vk::WHOLE_SIZE)];
        let write = vk::WriteDescriptorSet::default()
            .dst_set(self.set)
            .dst_binding(binding)
            .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
            .buffer_info(&info);
        unsafe { self.context.device.update_descriptor_sets(&[write], &[]) };
    }

    /// Enregistre la passe avec `groups` groupes de threads. `push` : de la taille donnée à
    /// `new`. `external_set` : le set 1, à fournir si et seulement si `new` a reçu son layout.
    pub fn dispatch<P: Pod>(
        &self,
        cb: vk::CommandBuffer,
        external_set: Option<vk::DescriptorSet>,
        push: &P,
        groups: UVec3,
    ) {
        self.bind(cb, external_set, push);
        let device = &self.context.device;
        unsafe { device.cmd_dispatch(cb, groups.x, groups.y, groups.z) };
    }

    /// Comme [`Self::dispatch`], mais le GPU lit le nombre de groupes dans `args`, à
    /// `offset` octets (multiple de 4), au moment d'exécuter : trois `u32` x, y, z
    /// (`vk::DispatchIndirectCommand`), qu'une passe précédente a pu écrire.
    ///
    /// ⚠ `args` doit avoir l'usage `INDIRECT_BUFFER`. Écrit par un shader, il demande une
    /// barrière vers `DRAW_INDIRECT` / `INDIRECT_COMMAND_READ` (étape valable aussi pour les
    /// dispatchs) : c'est le processeur de commandes qui le lit, pas le compute shader.
    pub fn dispatch_indirect<P: Pod>(
        &self,
        cb: vk::CommandBuffer,
        external_set: Option<vk::DescriptorSet>,
        push: &P,
        args: &Buffer,
        offset: vk::DeviceSize,
    ) {
        self.bind(cb, external_set, push);
        let device = &self.context.device;
        unsafe { device.cmd_dispatch_indirect(cb, args.buffer, offset) };
    }

    /// État commun aux deux dispatchs : pipeline, descriptor sets, push constants.
    fn bind<P: Pod>(
        &self,
        cb: vk::CommandBuffer,
        external_set: Option<vk::DescriptorSet>,
        push: &P,
    ) {
        debug_assert_eq!(
            external_set.is_some(),
            self.has_external_set,
            "set externe : `new` et `dispatch` en désaccord"
        );
        let device = &self.context.device;
        let sets: Vec<_> = std::iter::once(self.set).chain(external_set).collect();
        unsafe {
            device.cmd_bind_pipeline(cb, vk::PipelineBindPoint::COMPUTE, self.pipeline);
            device.cmd_bind_descriptor_sets(
                cb,
                vk::PipelineBindPoint::COMPUTE,
                self.layout,
                0,
                &sets,
                &[],
            );
            device.cmd_push_constants(
                cb,
                self.layout,
                vk::ShaderStageFlags::COMPUTE,
                0,
                bytemuck::bytes_of(push),
            );
        }
    }
}

impl Drop for ComputePass {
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
