use anyhow::Result;
use ash::vk;
use bytemuck::{Pod, Zeroable};
use glam::{Mat3, Mat4, Vec4};
use std::sync::Arc;

use crate::app::engine::renderer::descriptors::DescriptorHandler;
use crate::app::engine::renderer::pipelines;
use crate::app::engine::renderer::render_resources::{MaterialBuffer, MaterialObjectVertex};
use crate::app::engine::renderer::world::objects::MaterialObject;
use crate::app::engine::rendering_context::RenderingContext;
use crate::profile;

/// Push constants de `material_object.slang` (offsets 0, 64, 112 ; 116 octets lus).
/// `_pad` explicite : Rust arrondirait de toute façon à 128 (alignement de `Mat4`), et
/// `Pod` refuse le remplissage implicite.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PushConstants {
    model: Mat4,
    /// Lignes de la matrice normale (M⁻¹)ᵀ, xyz.
    normal_rows: [Vec4; 3],
    rain: f32,
    _pad: [f32; 3],
}

impl PushConstants {
    fn new(object: &MaterialObject) -> Self {
        let model = object.transform.to_matrix();
        // Ligne i de (M⁻¹)ᵀ = colonne i de M⁻¹ (glam stocke par colonnes).
        let inv = Mat3::from_mat4(model).inverse();
        Self {
            model,
            normal_rows: [inv.x_axis, inv.y_axis, inv.z_axis].map(|c| c.extend(0.0)),
            rain: object.rain,
            _pad: [0.0; 3],
        }
    }
}

/// Le fragment lit `rain` : un seul range pour les deux stages. `cmd_push_constants`
/// doit reprendre exactement ces drapeaux, passe d'ombre comprise.
const PUSH_STAGES: vk::ShaderStageFlags =
    vk::ShaderStageFlags::from_raw(vk::ShaderStageFlags::VERTEX.as_raw() | vk::ShaderStageFlags::FRAGMENT.as_raw());

/// Pipelines des `MaterialObject` (objets à matériaux par sommet, modèles d'objgen).
pub(crate) struct MaterialObjectRenderSystem {
    context: Arc<RenderingContext>,
    descriptor_handler: Arc<DescriptorHandler>,
    pipeline: vk::Pipeline,
    pipeline_layout: vk::PipelineLayout,
    shadow_pipeline: vk::Pipeline,
}

impl MaterialObjectRenderSystem {
    pub(crate) fn new(
        context: Arc<RenderingContext>,
        descriptor_handler: Arc<DescriptorHandler>,
        color_format: vk::Format,
        depth_format: vk::Format,
        msaa_samples: vk::SampleCountFlags,
        extent: vk::Extent2D,
        shadow_map_format: vk::Format,
        polygon_mode: vk::PolygonMode,
    ) -> Result<Self> {
        unsafe {
            let vertex_shader =
                pipelines::load_shader_module(&context.device, "material_object_vert.spv")?;
            let fragment_shader =
                pipelines::load_shader_module(&context.device, "material_object_frag.spv")?;
            let push_constant_ranges = [vk::PushConstantRange::default()
                .stage_flags(PUSH_STAGES)
                .offset(0)
                .size(size_of::<PushConstants>() as u32)];

            // Les numéros de set sont figés dans les shaders (materials.slang : set 4).
            // Un pipeline layout ne peut pas sauter de numéro : 1 et 3 sont remplis par
            // leurs layouts habituels, jamais bindés (le shader n'y lit rien).
            let pipeline_layout = context.device.create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default()
                    .set_layouts(&[
                        descriptor_handler.world_descriptor_set_layout, // 0 : UBO
                        descriptor_handler.texture_descriptor_set_layout, // 1 : inutilisé
                        descriptor_handler.shadow_descriptor_set_layout, // 2 : shadow map
                        descriptor_handler.world_maps_descriptor_set_layout, // 3 : inutilisé
                        descriptor_handler.materials_descriptor_set_layout, // 4 : matériaux
                    ])
                    .push_constant_ranges(&push_constant_ranges),
                None,
            )?;

            let pipeline = pipelines::create_graphics_pipeline(
                &context.device,
                vertex_shader,
                fragment_shader,
                pipeline_layout,
                &[MaterialObjectVertex::get_binding_description()],
                &MaterialObjectVertex::get_attribute_descriptions(),
                extent,
                color_format,
                depth_format,
                msaa_samples,
                polygon_mode,
                vk::PipelineCache::default(),
            )?;
            context.device.destroy_shader_module(vertex_shader, None);
            context.device.destroy_shader_module(fragment_shader, None);

            let shadow_vertex_shader =
                pipelines::load_shader_module(&context.device, "material_object_shadow_vert.spv")?;
            let shadow_pipeline = pipelines::create_shadow_pipeline(
                &context.device,
                shadow_vertex_shader,
                pipeline_layout,
                &[MaterialObjectVertex::get_binding_description()],
                &MaterialObjectVertex::get_attribute_descriptions(),
                shadow_map_format,
                vk::PipelineCache::default(),
            )?;
            context.device.destroy_shader_module(shadow_vertex_shader, None);

            Ok(Self {
                context,
                descriptor_handler,
                pipeline,
                pipeline_layout,
                shadow_pipeline,
            })
        }
    }

    pub(crate) fn record_render_objects<'a>(
        &self,
        command_buffer: vk::CommandBuffer,
        frame_index: usize,
        materials: &MaterialBuffer,
        objects: impl IntoIterator<Item = &'a MaterialObject>,
    ) {
        profile!();
        let device = &self.context.device;
        unsafe {
            device.cmd_bind_pipeline(command_buffer, vk::PipelineBindPoint::GRAPHICS, self.pipeline);
            let sets = [
                (0, self.descriptor_handler.world_descriptor_sets[frame_index]),
                (2, self.descriptor_handler.shadow_descriptor_set),
                (4, materials.descriptor_set),
            ];
            for (index, set) in sets {
                device.cmd_bind_descriptor_sets(
                    command_buffer,
                    vk::PipelineBindPoint::GRAPHICS,
                    self.pipeline_layout,
                    index,
                    &[set],
                    &[],
                );
            }
            for object in objects {
                self.draw(command_buffer, object);
            }
        }
    }

    pub(crate) fn record_shadow_objects<'a>(
        &self,
        command_buffer: vk::CommandBuffer,
        frame_index: usize,
        objects: impl IntoIterator<Item = &'a MaterialObject>,
    ) {
        profile!();
        let device = &self.context.device;
        unsafe {
            device.cmd_bind_pipeline(
                command_buffer,
                vk::PipelineBindPoint::GRAPHICS,
                self.shadow_pipeline,
            );
            // set 0 : le shadow vertex shader y lit lightViewProj.
            device.cmd_bind_descriptor_sets(
                command_buffer,
                vk::PipelineBindPoint::GRAPHICS,
                self.pipeline_layout,
                0,
                &[self.descriptor_handler.world_descriptor_sets[frame_index]],
                &[],
            );
            for object in objects {
                self.draw(command_buffer, object);
            }
        }
    }

    /// Push constants, buffers du mesh, draw. Pipeline et sets déjà bindés.
    fn draw(&self, command_buffer: vk::CommandBuffer, object: &MaterialObject) {
        let device = &self.context.device;
        unsafe {
            device.cmd_push_constants(
                command_buffer,
                self.pipeline_layout,
                PUSH_STAGES,
                0,
                bytemuck::bytes_of(&PushConstants::new(object)),
            );
            object.mesh.bind(command_buffer);
            device.cmd_draw_indexed(command_buffer, object.mesh.indices.len() as u32, 1, 0, 0, 0);
        }
    }
}

impl Drop for MaterialObjectRenderSystem {
    fn drop(&mut self) {
        unsafe {
            self.context.device.destroy_pipeline(self.pipeline, None);
            self.context.device.destroy_pipeline(self.shadow_pipeline, None);
            self.context
                .device
                .destroy_pipeline_layout(self.pipeline_layout, None);
        }
    }
}
