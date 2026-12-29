//! Sommets du Marching Cubes calculés sur GPU (`terrain/terrain_vertices.slang`), un par arête
//! traversée des blocs trouvés par `BlockComputePass`.
//!
//! Vocabulaire (nœud, arête, bloc) : `terrain/lib/chunk_blocks.slang`.

use anyhow::{Result, ensure};
use ash::vk;
use std::sync::Arc;

use super::block_compute_pass::{BLOCK_SIZE, BlockComputePass, ChunkPushConstants, MAX_BLOCKS};
use crate::app::engine::renderer::buffer::Buffer;
use crate::app::engine::renderer::compute::{ComputePass, buffer_barrier};
use crate::app::engine::renderer::pipelines::load_spirv;
use crate::app::engine::renderer::render_resources::TerrainVertex;
use crate::app::engine::rendering_context::RenderingContext;

/// ⚠ = bindings du set 0 de `terrain_vertices.slang`.
const HEIGHTS_BINDING: u32 = 0;
const COUNTERS_BINDING: u32 = 1;
const ACTIVE_BLOCKS_BINDING: u32 = 2;
const VERTICES_BINDING: u32 = 3;
const EDGE_VERTICES_BINDING: u32 = 4;

/// ⚠ = `MAX_VERTICES` de `terrain_vertices.slang`. Provisoire : à régler d'après les mesures.
const MAX_VERTICES: u32 = 65536;
const NODES_PER_BLOCK: u32 = (BLOCK_SIZE * BLOCK_SIZE * BLOCK_SIZE) as u32;
/// ⚠ = `EDGES_PER_BLOCK` de `chunk_blocks.slang` : une arête par nœud et par axe.
const EDGES_PER_BLOCK: u32 = 3 * NODES_PER_BLOCK;
/// ⚠ Threads d'un groupe de `terrain_vertices.slang` : un par nœud du bloc.
const WORKGROUP_THREADS: u32 = NODES_PER_BLOCK;

/// Calcul des sommets : pipeline et buffers de sortie, dimensionnés pour **un** chunk et
/// réutilisés de chunk en chunk.
///
/// Lit les buffers d'un `BlockComputePass` précis : à recréer avec lui.
pub(crate) struct VertexComputePass {
    context: Arc<RenderingContext>,
    vertices_pass: ComputePass,
    /// Ceux de `BlockComputePass`, en copropriété : le descriptor set les référence.
    counters: Arc<Buffer>,
    active_blocks: Arc<Buffer>,
    /// Sommets du chunk ([`MAX_VERTICES`] `TerrainVertex`), dans un ordre quelconque.
    vertices: Buffer,
    /// Arête d'un bloc actif → indice de son sommet ([`EDGES_PER_BLOCK`] par bloc).
    edge_vertices: Buffer,
}

impl VertexComputePass {
    /// `heights` : le buffer de hauteurs que lit aussi `blocks`. Erreur si le GPU n'accepte
    /// pas des groupes de [`WORKGROUP_THREADS`] threads.
    pub fn new(
        context: &Arc<RenderingContext>,
        heights: &Buffer,
        blocks: &BlockComputePass,
    ) -> Result<VertexComputePass> {
        // Vulkan n'en garantit que 128. La taille par axe (8) est toujours acceptée.
        let max_threads = context
            .physical_device
            .properties
            .limits
            .max_compute_work_group_invocations;
        ensure!(
            max_threads >= WORKGROUP_THREADS,
            "GPU non pris en charge par le mailleur du terrain : {max_threads} threads par \
             groupe de calcul au plus, il en faut {WORKGROUP_THREADS}"
        );

        let vertices_pass = ComputePass::new(
            context,
            &load_spirv("terrain_vertices.spv")?,
            &[
                HEIGHTS_BINDING,
                COUNTERS_BINDING,
                ACTIVE_BLOCKS_BINDING,
                VERTICES_BINDING,
                EDGE_VERTICES_BINDING,
            ],
            None,
            size_of::<ChunkPushConstants>(),
        )?;

        // `TRANSFER_SRC` : relecture par la commande de vérification.
        let storage_buffer = |bytes: usize| {
            Buffer::new(
                context.clone(),
                bytes as vk::DeviceSize,
                vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_SRC,
                vk::MemoryPropertyFlags::DEVICE_LOCAL,
            )
        };
        let vertices = storage_buffer(MAX_VERTICES as usize * size_of::<TerrainVertex>())?;
        let edge_vertices =
            storage_buffer((MAX_BLOCKS * EDGES_PER_BLOCK) as usize * size_of::<u32>())?;
        let counters = blocks.counters();
        let active_blocks = blocks.active_blocks();
        vertices_pass.bind_buffer(HEIGHTS_BINDING, heights);
        vertices_pass.bind_buffer(COUNTERS_BINDING, &counters);
        vertices_pass.bind_buffer(ACTIVE_BLOCKS_BINDING, &active_blocks);
        vertices_pass.bind_buffer(VERTICES_BINDING, &vertices);
        vertices_pass.bind_buffer(EDGE_VERTICES_BINDING, &edge_vertices);

        Ok(VertexComputePass {
            context: context.clone(),
            vertices_pass,
            counters,
            active_blocks,
            vertices,
            edge_vertices,
        })
    }

    /// Enregistre le calcul des sommets du chunk que `BlockComputePass::record` vient de
    /// traiter ; `chunk` : ce qu'elle a renvoyé.
    ///
    /// Écrase les sommets du chunk précédent, après avoir attendu les compute shaders qui
    /// les utilisent. Sans barrière après : elle dépend de qui lit.
    pub fn record(&self, cb: vk::CommandBuffer, chunk: &ChunkPushConstants) {
        use vk::{AccessFlags2 as Access, PipelineStageFlags2 as Stage};
        let device = &self.context.device;

        // Deux lecteurs : le processeur de commandes (`DRAW_INDIRECT`) y prend le nombre de
        // groupes, puis le shader y numérote les sommets (atomique : lit et écrit).
        buffer_barrier(
            device,
            cb,
            self.counters.buffer,
            (Stage::COMPUTE_SHADER, Access::SHADER_STORAGE_WRITE),
            (
                Stage::DRAW_INDIRECT | Stage::COMPUTE_SHADER,
                Access::INDIRECT_COMMAND_READ
                    | Access::SHADER_STORAGE_READ
                    | Access::SHADER_STORAGE_WRITE,
            ),
        );
        buffer_barrier(
            device,
            cb,
            self.active_blocks.buffer,
            (Stage::COMPUTE_SHADER, Access::SHADER_STORAGE_WRITE),
            (Stage::COMPUTE_SHADER, Access::SHADER_STORAGE_READ),
        );
        // Chunk précédent terminé, avant d'écraser ses sommets.
        for buffer in [&self.vertices, &self.edge_vertices] {
            buffer_barrier(
                device,
                cb,
                buffer.buffer,
                (Stage::COMPUTE_SHADER, Access::SHADER_STORAGE_WRITE),
                (Stage::COMPUTE_SHADER, Access::SHADER_STORAGE_WRITE),
            );
        }
        // Rien pour les hauteurs : la barrière de `BlockComputePass::record` les a rendues
        // lisibles par tous les compute shaders qui suivent.

        // Arguments du dispatch : les trois premiers champs de `ChunkMeshCounters`.
        self.vertices_pass
            .dispatch_indirect(cb, None, chunk, &self.counters, 0);
    }
}
