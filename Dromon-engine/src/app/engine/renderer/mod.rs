mod assets_gen;
mod buffer;
pub(crate) mod camera;
mod commands;
mod compute;
mod descriptors;
mod frustum_culling;
pub(crate) mod gpu_memory;
pub mod image_layout_state;
mod pipelines;
pub(crate) mod render_resources;
mod render_systems;
mod renderer_create;
mod renderer_frame;
mod renderer_hot_reload;
mod renderer_initialize;
mod renderer_record_pass;
pub(crate) mod screenshot;
mod shadow_map;
mod swapchain;
mod uniform_buffer;
pub(crate) mod world;

use crate::app::engine::renderer::descriptors::DescriptorHandler;
use crate::app::engine::renderer::render_systems::{
    MaterialObjectRenderSystem, ObjectRenderSystem, SkyRenderSystem, TerrainRenderSystem,
    WaterRenderSystem,
};
use crate::app::engine::renderer::screenshot::Screenshots;
use crate::app::engine::renderer::shadow_map::ShadowMap;
use crate::app::engine::renderer::uniform_buffer::UniformBuffer;
use crate::app::engine::renderer::world::World;
use crate::app::engine::rendering_context::RenderingContext;
use crate::config::{DisplayMode, WorldGenConfig};
use crate::profiling::render::GpuProfiler;
use ash::vk;
use std::sync::Arc;

struct Frame {
    command_buffer: vk::CommandBuffer,
    in_flight_fence: vk::Fence,
    uniform_buffer: UniformBuffer,
}

const IN_FLIGHT_FRAMES_COUNT: usize = 2;

/// Ses méthodes sont réparties par rôle : création et destruction (`renderer_create`),
/// envoi initial au GPU (`renderer_initialize`), frame (`renderer_frame`), passes de rendu
/// (`renderer_record_pass`), hot reload (`renderer_hot_reload`), commandes (`commands`).
pub struct Renderer {
    in_flight_frames_count: usize,
    frame_index: usize,
    frames: Vec<Frame>,
    image_available_semaphores: Vec<vk::Semaphore>,
    render_finished_semaphores: Vec<vk::Semaphore>,
    acquire_semaphore_index: usize,
    frame_command_pool: vk::CommandPool,
    object_render_system: ObjectRenderSystem,
    material_object_render_system: MaterialObjectRenderSystem,
    terrain_render_sytem: TerrainRenderSystem,
    sky_render_system: SkyRenderSystem,
    water_render_system: WaterRenderSystem,
    shadow_map: ShadowMap,
    swapchain: swapchain::Swapchain,
    context: Arc<RenderingContext>,
    descriptor_handler: Arc<DescriptorHandler>,
    gpu_profiler: GpuProfiler,
    screenshots: Screenshots,
    world: World,
}

impl Renderer {
    pub fn resize(&mut self) {
        self.swapchain.is_dirty = true;
    }

    pub(crate) fn world_mut(&mut self) -> &mut World {
        &mut self.world
    }

    /// Config de génération du terrain, s'il y en a un, ou celle gardée par le lookdev.
    pub(crate) fn world_gen(&self) -> Option<&WorldGenConfig> {
        self.world
            .terrain
            .as_ref()
            .map(|terrain| &terrain.world_gen)
            .or(self.world.lookdev_world_gen.as_ref())
    }
}

/// Mode de rastérisation des meshes, figé dans leurs pipelines.
fn polygon_mode(display_mode: DisplayMode) -> vk::PolygonMode {
    match display_mode {
        DisplayMode::Fill => vk::PolygonMode::FILL,
        DisplayMode::Edges => vk::PolygonMode::LINE,
        DisplayMode::Vertices => vk::PolygonMode::POINT,
    }
}
