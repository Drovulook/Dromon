//! Création (`new`) et destruction (`Drop`) du `Renderer`.

use super::descriptors::DescriptorHandler;
use super::render_systems::{
    MaterialObjectRenderSystem, ObjectRenderSystem, SkyRenderSystem, TerrainRenderSystem,
    WaterRenderSystem,
};
use super::screenshot::Screenshots;
use super::shadow_map::ShadowMap;
use super::world::World;
use super::{Frame, IN_FLIGHT_FRAMES_COUNT, Renderer, polygon_mode, swapchain, uniform_buffer};
use crate::Scene;
use crate::app::engine::rendering_context::RenderingContext;
use crate::app::logger::Logger;
use crate::config::EngineConfig;
use crate::profiling::render::GpuProfiler;
use anyhow::Result;
use ash::vk;
use std::sync::Arc;
use winit::window::Window;

impl Renderer {
    pub(crate) fn new(
        context: Arc<RenderingContext>,
        window: Arc<Window>,
        logger: Arc<Logger>,
        scene: &mut dyn Scene,
        config: Arc<EngineConfig>,
    ) -> Result<Self> {
        let mut swapchain = swapchain::Swapchain::new(
            context.clone(),
            window.clone(),
            logger.clone(),
            config.render.present_mode,
        )?;
        swapchain.update_size()?;

        unsafe {
            let frame_command_pool = context.device.create_command_pool(
                &vk::CommandPoolCreateInfo::default()
                    .queue_family_index(context.queue_families.graphics)
                    .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER),
                None,
            )?;

            let command_buffers = context.device.allocate_command_buffers(
                &vk::CommandBufferAllocateInfo::default()
                    .command_pool(frame_command_pool)
                    .level(vk::CommandBufferLevel::PRIMARY)
                    .command_buffer_count(IN_FLIGHT_FRAMES_COUNT as u32),
            )?;

            let mut frames = Vec::with_capacity(command_buffers.len());
            for &command_buffer in command_buffers.iter() {
                let in_flight_fence = context.device.create_fence(
                    &vk::FenceCreateInfo::default().flags(vk::FenceCreateFlags::SIGNALED),
                    None,
                )?;
                let uniform_buffer = uniform_buffer::UniformBuffer::new(context.clone())?;
                frames.push(Frame {
                    command_buffer,
                    in_flight_fence,
                    uniform_buffer,
                });
            }

            // Shadow map : créée avant les descriptor sets car son image view et son
            // sampler sont écrits dans le descriptor set 2 dès la construction.
            let shadow_map = ShadowMap::new(context.clone(), config.render.shadow.map_resolution)?;

            // creating descriptor sets
            let uniform_buffer_handles: Vec<vk::Buffer> = frames
                .iter()
                .map(|frame| frame.uniform_buffer.get_handle())
                .collect();
            let descriptor_handler = Arc::new(DescriptorHandler::new(
                context.clone(),
                uniform_buffer_handles,
                shadow_map.image_view,
                shadow_map.sampler,
            )?);

            // Lu avant que `config` parte dans `World`.
            let polygon_mode = polygon_mode(config.render.display_mode);

            let mut world = World::new(
                logger.clone(),
                context.clone(),
                descriptor_handler.clone(),
                Renderer::create_static_resources(&context)?,
                IN_FLIGHT_FRAMES_COUNT,
                config,
            )?;

            // La scène peuple le monde (assets + RenderObject) AVANT l'upload GPU
            // (`Renderer::initialize` plus bas copie ces données vers le device).
            scene.setup(&mut world)?;

            let image_count = swapchain.color_images.len();

            // N+1 sémaphores en rotation : garantit qu'on ne réutilise pas un sémaphore
            // encore tenu par WSI (image X non ré-acquise depuis sa dernière présentation)
            let mut image_available_semaphores = Vec::with_capacity(image_count + 1);
            for _ in 0..image_count + 1 {
                image_available_semaphores.push(
                    context
                        .device
                        .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)?,
                );
            }

            // N sémaphores indexés par image_index : réutilisables dès que l'image est ré-acquise
            let mut render_finished_semaphores = Vec::with_capacity(image_count);
            for _ in 0..image_count {
                render_finished_semaphores.push(
                    context
                        .device
                        .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)?,
                );
            }

            let object_render_system = ObjectRenderSystem::new(
                context.clone(),
                descriptor_handler.clone(),
                swapchain.color_format,
                swapchain.depth_format,
                swapchain.msaa_samples,
                swapchain.extent,
                shadow_map.format,
                polygon_mode,
            )?;

            let material_object_render_system = MaterialObjectRenderSystem::new(
                context.clone(),
                descriptor_handler.clone(),
                swapchain.color_format,
                swapchain.depth_format,
                swapchain.msaa_samples,
                swapchain.extent,
                shadow_map.format,
                polygon_mode,
            )?;

            let terrain_render_sytem = TerrainRenderSystem::new(
                context.clone(),
                descriptor_handler.clone(),
                swapchain.color_format,
                swapchain.depth_format,
                swapchain.msaa_samples,
                swapchain.extent,
                shadow_map.format,
                polygon_mode,
            )?;

            let sky_render_system = SkyRenderSystem::new(
                context.clone(),
                descriptor_handler.clone(),
                swapchain.color_format,
                swapchain.depth_format,
                swapchain.msaa_samples,
            )?;

            let water_render_system = WaterRenderSystem::new(
                context.clone(),
                descriptor_handler.clone(),
                swapchain.color_format,
                swapchain.depth_format,
                swapchain.msaa_samples,
            )?;

            Renderer::initialize(context.clone(), &mut world)?;

            // Profiler GPU : nb de nanosecondes par tick + support des timestamps sur
            // la queue graphique (0 bit valide = non supporté).
            let timestamp_valid_bits = context
                .physical_device
                .queue_families
                .iter()
                .find(|f| f.index == context.queue_families.graphics)
                .map_or(0, |f| f.properties.timestamp_valid_bits);
            let gpu_profiler = GpuProfiler::new(
                context.device.clone(),
                logger.clone(),
                context.physical_device.properties.limits.timestamp_period,
                timestamp_valid_bits,
                IN_FLIGHT_FRAMES_COUNT,
            )?;

            let screenshots = Screenshots::new(context.clone(), IN_FLIGHT_FRAMES_COUNT);

            Ok(Self {
                in_flight_frames_count: IN_FLIGHT_FRAMES_COUNT,
                frame_index: 0,
                frames,
                image_available_semaphores,
                render_finished_semaphores,
                acquire_semaphore_index: 0,
                frame_command_pool,
                object_render_system,
                material_object_render_system,
                terrain_render_sytem,
                sky_render_system,
                water_render_system,
                shadow_map,
                swapchain,
                context,
                descriptor_handler,
                gpu_profiler,
                screenshots,
                world,
            })
        }
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        unsafe {
            let _ = self.context.device.device_wait_idle();
            self.gpu_profiler.destroy();
            self.frames.drain(..).for_each(|frame| {
                self.context
                    .device
                    .destroy_fence(frame.in_flight_fence, None);
            });
            for semaphore in self.image_available_semaphores.drain(..) {
                self.context.device.destroy_semaphore(semaphore, None);
            }
            for semaphore in self.render_finished_semaphores.drain(..) {
                self.context.device.destroy_semaphore(semaphore, None);
            }
            self.context
                .device
                .destroy_command_pool(self.frame_command_pool, None);
        }
    }
}
