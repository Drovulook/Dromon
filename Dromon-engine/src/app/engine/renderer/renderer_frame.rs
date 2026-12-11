//! Déroulement d'une frame.

use super::Renderer;
use crate::Scene;
use crate::app::engine::events::input::InputState;
use crate::app::engine::timer::Timer;
use crate::profile;
use anyhow::Result;
use ash::vk;

impl Renderer {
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
