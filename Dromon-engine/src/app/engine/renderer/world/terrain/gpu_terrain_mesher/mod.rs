//! Maillage du terrain sur GPU : une suite de passes compute, un fichier par passe.
//! Hauteurs ([`height_compute_pass`]), puis blocs traversés par la surface ([`block_compute_pass`]).

mod block_compute_pass;
mod height_compute_pass;

use anyhow::Result;
use ash::vk;
use std::sync::Arc;

use crate::app::engine::rendering_context::RenderingContext;
use crate::app::engine::terrain_generation::GridShape;
use crate::config::WorldGenConfig;
use block_compute_pass::BlockComputePass;
use height_compute_pass::HeightComputePass;

/// Possède les passes et les relie : chacune lit les buffers de la précédente.
///
/// Indépendant du terrain affiché : il survit à sa régénération, qui n'envoie que les
/// nouveaux réglages ([`Self::hot_reload`]).
pub(crate) struct GpuTerrainMesher {
    context: Arc<RenderingContext>,
    height_compute_pass: HeightComputePass,
    block_compute_pass: BlockComputePass,
}

impl GpuTerrainMesher {
    /// `world_maps_layout` : layout du set des cartes du monde, lues par les hauteurs.
    /// `macro_grid` : forme de la grille fine de la carte macro. Bloquant (envoi GPU).
    pub fn new(
        context: &Arc<RenderingContext>,
        world_maps_layout: vk::DescriptorSetLayout,
        config: &WorldGenConfig,
        macro_grid: GridShape,
    ) -> Result<GpuTerrainMesher> {
        let height_compute_pass =
            HeightComputePass::new(context, world_maps_layout, config, macro_grid)?;
        let block_compute_pass = BlockComputePass::new(
            context,
            height_compute_pass.heights(),
            config.macro_.world.max_height,
        )?;
        Ok(GpuTerrainMesher {
            context: context.clone(),
            height_compute_pass,
            block_compute_pass,
        })
    }

    /// Applique les réglages de `config`. Bloquant. Aucune frame en vol ne doit utiliser les
    /// passes : à l'appelant d'attendre le GPU.
    pub fn hot_reload(&mut self, config: &WorldGenConfig, macro_grid: GridShape) -> Result<()> {
        self.height_compute_pass.upload_params(config, macro_grid)?;
        // Le plafond du monde dimensionne les buffers de blocs : les recréer s'il change.
        let max_height = config.macro_.world.max_height;
        if max_height != self.block_compute_pass.max_height() {
            self.block_compute_pass = BlockComputePass::new(
                &self.context,
                self.height_compute_pass.heights(),
                max_height,
            )?;
        }
        Ok(())
    }
}
