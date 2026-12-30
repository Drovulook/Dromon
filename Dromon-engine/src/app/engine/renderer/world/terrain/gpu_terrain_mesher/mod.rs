//! Maillage du terrain sur GPU : une suite de passes compute, un fichier par passe.
//! Hauteurs ([`height_compute_pass`]), puis blocs traversés par la surface
//! ([`block_compute_pass`]), sommets ([`vertex_compute_pass`]) et triangles
//! ([`triangle_compute_pass`]).

mod block_compute_pass;
mod height_compute_pass;
mod triangle_compute_pass;
mod vertex_compute_pass;

use anyhow::{Result, ensure};
use ash::vk;
use std::sync::Arc;

use crate::app::engine::renderer::buffer::Buffer;
use crate::app::engine::rendering_context::RenderingContext;
use crate::app::engine::terrain_generation::GridShape;
use crate::config::WorldGenConfig;
use block_compute_pass::BlockComputePass;
use height_compute_pass::HeightComputePass;
use triangle_compute_pass::TriangleComputePass;
use vertex_compute_pass::{NODES_PER_BLOCK, VertexComputePass};

/// Possède les passes et les relie : chacune lit les buffers de la précédente.
///
/// Indépendant du terrain affiché : il survit à sa régénération, qui n'envoie que les
/// nouveaux réglages ([`Self::hot_reload`]).
pub(crate) struct GpuTerrainMesher {
    context: Arc<RenderingContext>,
    height_compute_pass: HeightComputePass,
    block_compute_pass: BlockComputePass,
    vertex_compute_pass: VertexComputePass,
    triangle_compute_pass: TriangleComputePass,
    /// Celui de `StaticBuffers`, gardé pour recréer la passe des triangles.
    marching_cubes_tables: Arc<Buffer>,
}

impl GpuTerrainMesher {
    /// `world_maps_layout` : layout du set des cartes du monde, lues par les hauteurs.
    /// `macro_grid` : forme de la grille fine de la carte macro. `marching_cubes_tables` :
    /// celui de `StaticBuffers`. Bloquant (envoi GPU). Erreur si le GPU ne convient pas
    /// ([`ensure_gpu_supported`]).
    pub fn new(
        context: &Arc<RenderingContext>,
        world_maps_layout: vk::DescriptorSetLayout,
        config: &WorldGenConfig,
        macro_grid: GridShape,
        marching_cubes_tables: Arc<Buffer>,
    ) -> Result<GpuTerrainMesher> {
        ensure_gpu_supported(context)?;
        let height_compute_pass =
            HeightComputePass::new(context, world_maps_layout, config, macro_grid)?;
        let heights = height_compute_pass.heights();
        let max_height = config.macro_.world.max_height;
        let block_compute_pass = BlockComputePass::new(context, heights.clone(), max_height)?;
        let vertex_compute_pass = VertexComputePass::new(context, &heights, &block_compute_pass)?;
        let triangle_compute_pass = TriangleComputePass::new(
            context,
            &heights,
            &block_compute_pass,
            &vertex_compute_pass,
            &marching_cubes_tables,
        )?;
        Ok(GpuTerrainMesher {
            context: context.clone(),
            height_compute_pass,
            block_compute_pass,
            vertex_compute_pass,
            triangle_compute_pass,
            marching_cubes_tables,
        })
    }

    /// Applique les réglages de `config`. Bloquant. Aucune frame en vol ne doit utiliser les
    /// passes : à l'appelant d'attendre le GPU.
    pub fn hot_reload(&mut self, config: &WorldGenConfig, macro_grid: GridShape) -> Result<()> {
        self.height_compute_pass.upload_params(config, macro_grid)?;
        // Le plafond du monde dimensionne les buffers de blocs : les recréer s'il change.
        let max_height = config.macro_.world.max_height;
        if max_height != self.block_compute_pass.max_height() {
            let heights = self.height_compute_pass.heights();
            let block_compute_pass =
                BlockComputePass::new(&self.context, heights.clone(), max_height)?;
            // Les passes suivantes lisent ses buffers : recréées avec elle. Remplacées
            // ensemble, une fois toutes réussies, pour ne jamais viser des buffers différents.
            let vertex_compute_pass =
                VertexComputePass::new(&self.context, &heights, &block_compute_pass)?;
            self.triangle_compute_pass = TriangleComputePass::new(
                &self.context,
                &heights,
                &block_compute_pass,
                &vertex_compute_pass,
                &self.marching_cubes_tables,
            )?;
            self.vertex_compute_pass = vertex_compute_pass;
            self.block_compute_pass = block_compute_pass;
        }
        Ok(())
    }
}

/// Erreur si le GPU n'accepte pas les groupes des passes par bloc (sommets, triangles) : un
/// thread par nœud, ⚠ = `numthreads` de leurs shaders. Vulkan n'en garantit que 128 au total ;
/// la taille par axe (8) est toujours acceptée.
fn ensure_gpu_supported(context: &RenderingContext) -> Result<()> {
    let max_threads = context
        .physical_device
        .properties
        .limits
        .max_compute_work_group_invocations;
    ensure!(
        max_threads >= NODES_PER_BLOCK,
        "GPU non pris en charge par le mailleur du terrain : {max_threads} threads par groupe \
         de calcul au plus, il en faut {NODES_PER_BLOCK}"
    );
    Ok(())
}
