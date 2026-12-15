//! Application d'un changement de config au `Renderer` (cf. `engine/hot_reload/`).

use super::render_systems::{MaterialObjectRenderSystem, ObjectRenderSystem, TerrainRenderSystem};
use super::shadow_map::ShadowMap;
use super::{Renderer, polygon_mode};
use crate::app::engine::hot_reload::{Reload, Reloads};
use crate::config::{DisplayMode, EngineConfig, WorldGenConfig};
use anyhow::Result;
use std::sync::Arc;

impl Renderer {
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
        let reload_textures = reloads.contains(Reload::MaterialTextures);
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
        let material_object_render_system = MaterialObjectRenderSystem::new(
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
        self.material_object_render_system = material_object_render_system;
        self.terrain_render_sytem = terrain_render_sytem;
        Ok(())
    }
}
