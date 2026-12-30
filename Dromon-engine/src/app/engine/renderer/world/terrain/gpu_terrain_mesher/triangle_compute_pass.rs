//! Triangles du Marching Cubes calculés sur GPU (`terrain/terrain_triangles.slang`) : relie
//! les sommets de `VertexComputePass`, cellule par cellule.
//!
//! Vocabulaire (nœud, cellule, bloc) : `terrain/lib/chunk_blocks.slang`.

use anyhow::Result;
use ash::vk;
use std::sync::Arc;

use super::block_compute_pass::{BlockComputePass, ChunkPushConstants};
use super::vertex_compute_pass::{MAX_VERTICES, VertexComputePass};
use crate::app::engine::renderer::buffer::Buffer;
use crate::app::engine::renderer::compute::{ComputePass, buffer_barrier};
use crate::app::engine::renderer::pipelines::load_spirv;
use crate::app::engine::rendering_context::RenderingContext;

/// ⚠ = bindings du set 0 de `terrain_triangles.slang`.
const HEIGHTS_BINDING: u32 = 0;
const COUNTERS_BINDING: u32 = 1;
const ACTIVE_BLOCKS_BINDING: u32 = 2;
const BLOCK_SLOTS_BINDING: u32 = 3;
const EDGE_VERTICES_BINDING: u32 = 4;
const TABLES_BINDING: u32 = 5;
const INDICES_BINDING: u32 = 6;

/// ⚠ = `MAX_INDICES` de `terrain_triangles.slang`. Une surface triangulée a environ deux
/// triangles par sommet, soit 6 index.
const MAX_INDICES: u32 = 6 * MAX_VERTICES;

/// Calcul des triangles : pipeline et buffer d'index, dimensionné pour **un** chunk et
/// réutilisé de chunk en chunk.
///
/// Lit les buffers d'un `BlockComputePass` et d'un `VertexComputePass` précis : à recréer
/// avec eux.
pub(crate) struct TriangleComputePass {
    context: Arc<RenderingContext>,
    triangles_pass: ComputePass,
    /// Buffers des passes précédentes, en copropriété : le descriptor set les référence.
    counters: Arc<Buffer>,
    block_slots: Arc<Buffer>,
    edge_vertices: Arc<Buffer>,
    /// Indices de sommets ([`MAX_INDICES`]), comptés depuis le premier sommet du chunk.
    indices: Buffer,
}

impl TriangleComputePass {
    /// `heights` : le buffer de hauteurs que lisent aussi `blocks` et `vertices`.
    /// `marching_cubes_tables` : celui de `StaticBuffers`.
    pub fn new(
        context: &Arc<RenderingContext>,
        heights: &Buffer,
        blocks: &BlockComputePass,
        vertices: &VertexComputePass,
        marching_cubes_tables: &Buffer,
    ) -> Result<TriangleComputePass> {
        let triangles_pass = ComputePass::new(
            context,
            &load_spirv("terrain_triangles.spv")?,
            &[
                HEIGHTS_BINDING,
                COUNTERS_BINDING,
                ACTIVE_BLOCKS_BINDING,
                BLOCK_SLOTS_BINDING,
                EDGE_VERTICES_BINDING,
                TABLES_BINDING,
                INDICES_BINDING,
            ],
            None,
            size_of::<ChunkPushConstants>(),
        )?;

        let indices = Buffer::new(
            context.clone(),
            (MAX_INDICES as usize * size_of::<u32>()) as vk::DeviceSize,
            // `TRANSFER_SRC` : relecture par la commande de vérification.
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_SRC,
            vk::MemoryPropertyFlags::DEVICE_LOCAL,
        )?;
        let counters = blocks.counters();
        let block_slots = blocks.block_slots();
        let edge_vertices = vertices.edge_vertices();
        triangles_pass.bind_buffer(HEIGHTS_BINDING, heights);
        triangles_pass.bind_buffer(COUNTERS_BINDING, &counters);
        triangles_pass.bind_buffer(ACTIVE_BLOCKS_BINDING, &blocks.active_blocks());
        triangles_pass.bind_buffer(BLOCK_SLOTS_BINDING, &block_slots);
        triangles_pass.bind_buffer(EDGE_VERTICES_BINDING, &edge_vertices);
        triangles_pass.bind_buffer(TABLES_BINDING, marching_cubes_tables);
        triangles_pass.bind_buffer(INDICES_BINDING, &indices);

        Ok(TriangleComputePass {
            context: context.clone(),
            triangles_pass,
            counters,
            block_slots,
            edge_vertices,
            indices,
        })
    }

    /// Enregistre le calcul des triangles du chunk dont `VertexComputePass::record` vient de
    /// calculer les sommets ; `chunk` : la même description.
    ///
    /// Écrase les triangles du chunk précédent, après avoir attendu les compute shaders qui
    /// les utilisent. Sans barrière après : elle dépend de qui lit.
    pub fn record(&self, cb: vk::CommandBuffer, chunk: &ChunkPushConstants) {
        use vk::{AccessFlags2 as Access, PipelineStageFlags2 as Stage};
        let device = &self.context.device;
        let shader_write = (Stage::COMPUTE_SHADER, Access::SHADER_STORAGE_WRITE);

        // Comme pour les sommets : nombre de groupes lu par le processeur de commandes, puis
        // compteur atomique (`indexCount`) dans le shader.
        buffer_barrier(
            device,
            cb,
            self.counters.buffer,
            shader_write,
            (
                Stage::DRAW_INDIRECT | Stage::COMPUTE_SHADER,
                Access::INDIRECT_COMMAND_READ
                    | Access::SHADER_STORAGE_READ
                    | Access::SHADER_STORAGE_WRITE,
            ),
        );
        // `block_slots` : écrit par la passe de blocs, lu ici pour la première fois.
        for buffer in [&self.block_slots, &self.edge_vertices] {
            buffer_barrier(
                device,
                cb,
                buffer.buffer,
                shader_write,
                (Stage::COMPUTE_SHADER, Access::SHADER_STORAGE_READ),
            );
        }
        // Chunk précédent terminé, avant d'écraser ses triangles.
        buffer_barrier(device, cb, self.indices.buffer, shader_write, shader_write);
        // Rien pour les hauteurs ni les blocs actifs, déjà rendus lisibles par les barrières
        // des passes précédentes, ni pour les tables, constantes.

        // Arguments du dispatch : les trois premiers champs de `ChunkMeshCounters`.
        self.triangles_pass
            .dispatch_indirect(cb, None, chunk, &self.counters, 0);
    }
}
