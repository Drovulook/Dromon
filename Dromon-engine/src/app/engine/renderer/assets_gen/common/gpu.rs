//! Petits utilitaires Vulkan communs aux générateurs.

use crate::app::engine::renderer::buffer::Buffer;
use crate::app::engine::renderer::pipelines::{create_compute_pipeline, create_shader_module};
use anyhow::Result;
use ash::vk;
use bytemuck::Pod;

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
