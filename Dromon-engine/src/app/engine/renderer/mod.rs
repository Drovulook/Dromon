mod buffer;
pub(crate) mod camera;
mod descriptors;
mod frustum_culling;
pub(crate) mod gpu_memory;
pub mod image_layout_state;
mod pipelines;
pub(crate) mod render_resources;
mod render_systems;
mod renderer_initialize;
mod renderer_record_pass;
pub(crate) mod screenshot;
mod shadow_map;
mod swapchain;
mod assets_gen;
mod uniform_buffer;
pub(crate) mod world;

use crate::app::engine::events::input::InputState;
use crate::app::engine::hot_reload::{Reload, Reloads};
use crate::app::engine::renderer::descriptors::DescriptorHandler;
use crate::app::engine::renderer::render_systems::{
    SkyRenderSystem, TerrainRenderSystem, WaterRenderSystem,
};
use crate::app::engine::renderer::screenshot::{ScreenshotRequest, Screenshots};
use crate::app::engine::renderer::shadow_map::ShadowMap;
use crate::app::engine::renderer::uniform_buffer::UniformBuffer;
use crate::app::engine::renderer::world::World;
use crate::app::engine::rendering_context::RenderingContext;
use crate::app::engine::timer::Timer;
use crate::app::logger::Logger;
use crate::config::{DisplayMode, EngineConfig, WorldGenConfig};
use crate::profile;
use crate::profiling::render::GpuProfiler;
use crate::{Scene, app::engine::renderer::render_systems::ObjectRenderSystem};
use anyhow::{Context, Result};
use ash::vk;
use std::sync::Arc;
use winit::window::Window;

struct Frame {
    command_buffer: vk::CommandBuffer,
    in_flight_fence: vk::Fence,
    uniform_buffer: UniformBuffer,
}

const IN_FLIGHT_FRAMES_COUNT: usize = 2;

pub struct Renderer {
    in_flight_frames_count: usize,
    frame_index: usize,
    frames: Vec<Frame>,
    image_available_semaphores: Vec<vk::Semaphore>,
    render_finished_semaphores: Vec<vk::Semaphore>,
    acquire_semaphore_index: usize,
    frame_command_pool: vk::CommandPool,
    object_render_system: ObjectRenderSystem,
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

    pub fn resize(&mut self) {
        self.swapchain.is_dirty = true;
    }

    /// Capture de l'image d'une prochaine frame (cf. [`Screenshots`]).
    pub(crate) fn request_screenshot(&mut self, request: ScreenshotRequest) {
        if self.swapchain.capture_supported {
            self.screenshots.request(request);
        } else {
            (request.done)(Err(anyhow::anyhow!(
                "capture impossible : la surface refuse TRANSFER_SRC"
            )));
        }
    }

    /// Textures d'une recette texgen (cf. [`assets_gen::texgen::run`]). Bloquant : gèle la frame.
    pub(crate) fn texgen(&self, recipe: &str, size: u32, seed: u32) -> Result<serde_json::Value> {
        assets_gen::texgen::run(&self.context, recipe, size, seed)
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

    /// Hot reload : un traitement par [`Reload`] géré (cf. `Reload::is_supported`).
    /// `world_gen` : config de génération à jour, `None` sans terrain.
    pub(crate) fn hot_reload(
        &mut self,
        config: Arc<EngineConfig>,
        world_gen: Option<&WorldGenConfig>,
        reloads: &Reloads,
    ) -> Result<()> {
        if reloads.contains(Reload::Swapchain) {
            self.swapchain.hot_reload(config.render.present_mode);
        }
        if reloads.contains(Reload::MeshPipelines) {
            self.rebuild_mesh_pipelines(config.render.display_mode)?;
        }
        if reloads.contains(Reload::ShadowMap) {
            self.rebuild_shadow_map(config.render.shadow.map_resolution)?;
        }
        if reloads.contains(Reload::Sampler) {
            self.world
                .hot_reload_sampler(config.render.textures.anisotropy)?;
        }
        if reloads.contains(Reload::Live) {
            self.world.hot_reload_live(&config);
        }
        let old_lookdev = self.world.config.debug.lookdev;
        // Toujours : `World` porte la config de référence (UBO, passes, génération), qui
        // doit rester celle de l'`Engine` quel que soit le rechargement.
        self.world.config = config;
        // Après le remplacement : matériaux, génération et lookdev lisent `world.config`.
        let reload_textures = reloads.contains(Reload::TerrainTextures);
        if reload_textures || reloads.contains(Reload::Materials) {
            self.world.hot_reload_materials(reload_textures)?;
        }
        if reloads.contains(Reload::Lookdev) {
            self.world.hot_reload_lookdev(&old_lookdev)?;
            // Sol, ou eau, cartes du monde et matériaux du terrain recréé.
            Self::initialize(self.context.clone(), &mut self.world)?;
        }
        if (reloads.contains(Reload::Terrain) || reloads.contains(Reload::MacroMap))
            && let Some(world_gen) = world_gen
        {
            self.world.regenerate_terrain(world_gen)?;
        }
        Ok(())
    }

    /// Nouvelle résolution de shadow map. Les pipelines d'ombre restent valides (viewport
    /// dynamique, même format) et l'image repart de `UNDEFINED` à chaque frame : seul le
    /// set 2 qui la référence est à réécrire.
    fn rebuild_shadow_map(&mut self, resolution: u32) -> Result<()> {
        let shadow_map = ShadowMap::new(self.context.clone(), resolution)?;
        // Les frames en vol lisent peut-être encore le set 2 et l'ancienne image.
        unsafe { self.context.device.device_wait_idle()? };
        self.descriptor_handler.write_image_sampler(
            self.descriptor_handler.shadow_descriptor_set,
            0,
            shadow_map.image_view,
            shadow_map.sampler,
        );
        self.shadow_map = shadow_map;
        // Taille d'un texel pour l'UBO (biais, PCF).
        self.world.light.shadow_map_resolution = resolution;
        Ok(())
    }

    /// Les pipelines figent le `polygon_mode` : on recrée celles des meshes (objets,
    /// terrain). Si la création échoue, les anciennes restent en place.
    fn rebuild_mesh_pipelines(&mut self, display_mode: DisplayMode) -> Result<()> {
        let polygon_mode = polygon_mode(display_mode);
        let object_render_system = ObjectRenderSystem::new(
            self.context.clone(),
            self.descriptor_handler.clone(),
            self.swapchain.color_format,
            self.swapchain.depth_format,
            self.swapchain.msaa_samples,
            self.swapchain.extent,
            self.shadow_map.format,
            polygon_mode,
        )?;
        let terrain_render_sytem = TerrainRenderSystem::new(
            self.context.clone(),
            self.descriptor_handler.clone(),
            self.swapchain.color_format,
            self.swapchain.depth_format,
            self.swapchain.msaa_samples,
            self.swapchain.extent,
            self.shadow_map.format,
            polygon_mode,
        )?;
        // Les frames en vol utilisent peut-être encore les anciennes pipelines, détruites
        // par le remplacement (Drop).
        unsafe { self.context.device.device_wait_idle()? };
        self.object_render_system = object_render_system;
        self.terrain_render_sytem = terrain_render_sytem;
        Ok(())
    }

    pub fn render(
        &mut self,
        timer: &Timer,
        input_state: &InputState,
        scene: &mut dyn Scene,
    ) -> Result<()> {
        profile!();
        // ratio largeur/hauteur de la fenêtre, pour la projection de la caméra.
        // `.max(1)` évite une division par zéro quand la fenêtre est minimisée.
        let aspect =
            self.swapchain.extent.width as f32 / self.swapchain.extent.height.max(1) as f32;
        self.world.update_world_data(timer, input_state, aspect);
        // Terrain vivant : le LOD suit la caméra qu'on vient de déplacer. Le gros du
        // travail (re-maillage) part sur le pool rayon ; ici on ne fait que récolter les
        // résultats et installer ceux que le budget de la frame autorise.
        self.world.update_terrain()?;
        // La logique de jeu (déplacement/rotation des objets) est déléguée à la scène.
        scene.update(&mut self.world, timer);

        let frame = &self.frames[self.frame_index];

        unsafe {
            {
                profile!("wait for fences");
                self.context
                    .device
                    .wait_for_fences(&[frame.in_flight_fence], true, u64::MAX)?;
            }

            // Fence passé → les timestamps GPU de la dernière soumission de ce slot
            // sont prêts. On les lit avant de réutiliser le slot.
            self.gpu_profiler.resolve(self.frame_index);
            // Même raison : la copie de capture de ce slot est terminée.
            self.screenshots.collect(self.frame_index);

            if self.swapchain.is_dirty {
                self.swapchain.update_size()?;
            }

            if self.swapchain.extent.width == 0 || self.swapchain.extent.height == 0 {
                return Ok(());
            }

            self.context.device.reset_fences(&[frame.in_flight_fence])?;
            self.context
                .device
                .reset_command_buffer(frame.command_buffer, vk::CommandBufferResetFlags::empty())?;

            let image_available_semaphore =
                self.image_available_semaphores[self.acquire_semaphore_index];
            self.acquire_semaphore_index =
                (self.acquire_semaphore_index + 1) % self.image_available_semaphores.len();

            let image_index = {
                profile!("acquire next image");
                self.swapchain
                    .acquire_next_image(image_available_semaphore)?
            };

            let render_finished_semaphore = self.render_finished_semaphores[image_index as usize];

            // Commands
            self.context.device.begin_command_buffer(
                frame.command_buffer,
                &vk::CommandBufferBeginInfo::default()
                    .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
            )?;

            // Reset du query pool obligatoire avant d'y écrire, hors rendering scope.
            self.gpu_profiler
                .reset(frame.command_buffer, self.frame_index);

            // Meshes de terrain installés depuis la dernière frame : leur copie
            // staging → device s'enregistre ici, hors rendering scope, suivie de sa
            // barrière. Les passes ci-dessous les dessineront dans cette même frame.
            self.world.record_terrain_uploads(frame.command_buffer)?;
            // Commandes de dessin du terrain, après le fence : ce slot n'est plus lu par le GPU.
            if let Some(terrain) = self.world.terrain.as_mut() {
                terrain.write_draws(self.frame_index)?;
            }

            // L'UBO est mis à jour AVANT toute passe : la passe d'ombre comme la
            // passe principale lisent la même `light_view_proj` depuis le set 0.
            frame.uniform_buffer.update(
                &self.world.camera,
                &self.world.light,
                &self.world.atmosphere,
                &self.world.stars,
                self.world.world_maps.as_ref(),
                self.world.water.as_ref(),
                &self.world.config,
                self.world.game_clock.sim_secs as f32,
            );

            // Scope GPU englobant les deux passes ; les scopes internes se cumulent
            // dessous. Droppé avant `end_command_buffer` pour écrire son timestamp de fin.
            let gpu_frame =
                self.gpu_profiler
                    .scope(frame.command_buffer, self.frame_index, "frame");

            // 1re passe : on remplit la shadow map depuis le point de vue de la lumière.
            {
                let _gpu =
                    self.gpu_profiler
                        .scope(frame.command_buffer, self.frame_index, "shadow pass");
                self.record_shadow_pass(frame.command_buffer, self.frame_index);
            }

            // 2nde passe : on dessine le monde.
            {
                let _gpu =
                    self.gpu_profiler
                        .scope(frame.command_buffer, self.frame_index, "render pass");
                self.record_render_pass(frame, image_index);
            }

            // Image → présentable, copiée au passage si une capture attend.
            self.screenshots.record(
                frame.command_buffer,
                self.frame_index,
                self.swapchain.color_images[image_index as usize],
                self.swapchain.extent,
                self.swapchain.color_format,
            );

            drop(gpu_frame);
            self.context
                .device
                .end_command_buffer(frame.command_buffer)?;
            // End on commands

            self.context.device.queue_submit(
                self.context.queues[self.context.queue_families.graphics as usize],
                &[vk::SubmitInfo::default()
                    .command_buffers(&[frame.command_buffer])
                    .wait_semaphores(&[image_available_semaphore])
                    .wait_dst_stage_mask(&[vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT])
                    .signal_semaphores(&[render_finished_semaphore])],
                frame.in_flight_fence,
            )?;

            self.swapchain
                .present(image_index, render_finished_semaphore)?;

            self.frame_index = (self.frame_index + 1) % self.in_flight_frames_count;
        }

        Ok(())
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
