//! Recherche sur GPU des blocs que la surface du terrain traverse
//! (`terrain/active_blocks.slang`), à partir des grilles de `HeightComputePass` : les seuls que
//! le Marching Cubes aura à traiter.
//!
//! Vocabulaire (nœud, cellule, bloc, marge) : `terrain/lib/chunk_blocks.slang`.

use anyhow::{Result, ensure};
use ash::vk;
use bytemuck::{Pod, Zeroable};
use glam::{IVec2, UVec3};
use std::sync::Arc;

use super::height_compute_pass::HeightGridSpec;
use crate::app::engine::renderer::buffer::Buffer;
use crate::app::engine::renderer::compute::{ComputePass, buffer_barrier};
use crate::app::engine::renderer::pipelines::load_spirv;
use crate::app::engine::rendering_context::RenderingContext;
use crate::app::engine::terrain_generation::CHUNK_SIZE;

/// ⚠ = bindings du set 0 de `active_blocks.slang`.
const HEIGHTS_BINDING: u32 = 0;
const COUNTERS_BINDING: u32 = 1;
const ACTIVE_BLOCKS_BINDING: u32 = 2;
const BLOCK_SLOTS_BINDING: u32 = 3;
/// ⚠ = `WORKGROUP_SIZE` de `active_blocks.slang`, axes x et y.
const WORKGROUP_SIZE: u32 = 9;

/// ⚠ = `BLOCK_SIZE` de `chunk_blocks.slang` : nœuds par côté d'un bloc.
pub(super) const BLOCK_SIZE: i32 = 8;
/// ⚠ = `MAX_BLOCKS` de `chunk_blocks.slang`. Provisoire : à régler d'après les mesures.
pub(super) const MAX_BLOCKS: u32 = 1024;
/// ⚠ Limites de `packBlock` (chunk_blocks.slang) : 4 bits pour x et y, 12 pour z.
const MAX_BLOCKS_PER_SIDE: i32 = 1 << 4;
const MAX_BLOCK_LAYERS: i32 = 1 << 12;

// Pas 1 : le plus grand nombre de blocs par côté.
const _: () = assert!(blocks_per_side(1) <= MAX_BLOCKS_PER_SIDE);

/// ⚠ Miroir de `ChunkPushConstants` (chunk_blocks.slang) : mêmes champs, même ordre.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct ChunkPushConstants {
    origin_x: i32,
    origin_y: i32,
    step: i32,
    cells_per_side: i32,
    blocks_per_side: i32,
    block_layers: i32,
    heights_side: i32,
    first_height: i32,
}

/// ⚠ Miroir de `ChunkMeshCounters` (chunk_blocks.slang) : mêmes champs, même ordre. Les trois
/// premiers sont un `vk::DispatchIndirectCommand`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ChunkMeshCounters {
    block_count: u32,
    groups_y: u32,
    groups_z: u32,
    vertex_count: u32,
    index_count: u32,
}

impl ChunkMeshCounters {
    /// Valeur attendue par `active_blocks.slang` avant de compter.
    const RESET: ChunkMeshCounters = ChunkMeshCounters {
        block_count: 0,
        groups_y: 1,
        groups_z: 1,
        vertex_count: 0,
        index_count: 0,
    };
}

/// Cellules du chunk par côté.
const fn cells_per_side(step: i32) -> i32 {
    CHUNK_SIZE as i32 / step
}

/// Un bloc de plus que les cellules n'en remplissent : il porte les nœuds du bord haut.
const fn blocks_per_side(step: i32) -> i32 {
    cells_per_side(step) / BLOCK_SIZE + 1
}

/// Couches de blocs qui contiennent tous les nœuds, de z = 0 à `max_height` compris.
fn block_layers(max_height: u32, step: i32) -> i32 {
    max_height as i32 / (BLOCK_SIZE * step) + 1
}

/// Recherche des blocs actifs : pipeline et buffers de sortie, dimensionnés pour **un**
/// chunk et réutilisés de chunk en chunk.
///
/// Dépend du plafond du monde : à recréer s'il change.
pub(crate) struct BlockComputePass {
    context: Arc<RenderingContext>,
    active_blocks_pass: ComputePass,
    /// Celui de `HeightComputePass`, en copropriété : le descriptor set le référence.
    heights: Arc<Buffer>,
    /// Un [`ChunkMeshCounters`]. Partagé avec les passes suivantes, comme `active_blocks` et
    /// `block_slots`.
    counters: Arc<Buffer>,
    /// Numéro → position des blocs actifs ([`MAX_BLOCKS`]).
    active_blocks: Arc<Buffer>,
    /// Position → numéro, pour tous les blocs du chunk.
    block_slots: Arc<Buffer>,
    /// Plafond du monde (voxels).
    max_height: u32,
}

impl BlockComputePass {
    pub fn new(
        context: &Arc<RenderingContext>,
        heights: Arc<Buffer>,
        max_height: u32,
    ) -> Result<BlockComputePass> {
        // Pas 1 : le plus de blocs, sur les trois axes.
        let layers = block_layers(max_height, 1);
        ensure!(
            layers <= MAX_BLOCK_LAYERS,
            "max_height = {max_height} : le mailleur GPU s'arrête à {} voxels",
            MAX_BLOCK_LAYERS * BLOCK_SIZE - 1
        );
        let active_blocks_pass = ComputePass::new(
            context,
            &load_spirv("active_blocks.spv")?,
            &[HEIGHTS_BINDING, COUNTERS_BINDING, ACTIVE_BLOCKS_BINDING, BLOCK_SLOTS_BINDING],
            None,
            size_of::<ChunkPushConstants>(),
        )?;

        // `TRANSFER_SRC` : relecture par la commande de vérification.
        let storage_buffer = |bytes: usize, usage: vk::BufferUsageFlags| {
            Buffer::new(
                context.clone(),
                bytes as vk::DeviceSize,
                vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_SRC | usage,
                vk::MemoryPropertyFlags::DEVICE_LOCAL,
            )
        };
        // `TRANSFER_DST` : remise à zéro. `INDIRECT_BUFFER` : arguments des passes suivantes.
        let counters = storage_buffer(
            size_of::<ChunkMeshCounters>(),
            vk::BufferUsageFlags::TRANSFER_DST | vk::BufferUsageFlags::INDIRECT_BUFFER,
        )?;
        let active_blocks = storage_buffer(
            MAX_BLOCKS as usize * size_of::<u32>(),
            vk::BufferUsageFlags::empty(),
        )?;
        let slot_count = blocks_per_side(1) * blocks_per_side(1) * layers;
        let block_slots = storage_buffer(
            slot_count as usize * size_of::<u32>(),
            vk::BufferUsageFlags::empty(),
        )?;
        active_blocks_pass.bind_buffer(HEIGHTS_BINDING, &heights);
        active_blocks_pass.bind_buffer(COUNTERS_BINDING, &counters);
        active_blocks_pass.bind_buffer(ACTIVE_BLOCKS_BINDING, &active_blocks);
        active_blocks_pass.bind_buffer(BLOCK_SLOTS_BINDING, &block_slots);

        Ok(BlockComputePass {
            context: context.clone(),
            active_blocks_pass,
            heights,
            counters: Arc::new(counters),
            active_blocks: Arc::new(active_blocks),
            block_slots: Arc::new(block_slots),
            max_height,
        })
    }

    /// Compteurs du chunk : arguments du dispatch indirect, puis sommets et index.
    pub fn counters(&self) -> Arc<Buffer> {
        self.counters.clone()
    }

    /// Liste des blocs actifs (`packBlock`).
    pub fn active_blocks(&self) -> Arc<Buffer> {
        self.active_blocks.clone()
    }

    /// Position (`blockIndex`) → numéro du bloc, ou `NO_BLOCK`.
    pub fn block_slots(&self) -> Arc<Buffer> {
        self.block_slots.clone()
    }

    /// Plafond du monde pour lequel les buffers sont dimensionnés.
    pub fn max_height(&self) -> u32 {
        self.max_height
    }

    /// Enregistre la recherche des blocs actifs du chunk `coord`. `grid` : sa grille de
    /// hauteurs (`HeightGridSpec::for_chunk`), dont le calcul est déjà enregistré ;
    /// `grid_start` : l'indice de son premier nœud dans le buffer de hauteurs.
    ///
    /// Peut être rappelée pour un autre chunk : elle attend que les passes précédentes en
    /// aient fini avec les buffers. Leurs résultats sont alors écrasés. Sans barrière
    /// après : elle dépend de qui lit.
    ///
    /// Renvoie la description du chunk, à passer telle quelle aux passes suivantes.
    pub fn record(
        &self,
        cb: vk::CommandBuffer,
        coord: IVec2,
        grid: &HeightGridSpec,
        grid_start: u32,
    ) -> ChunkPushConstants {
        use vk::{AccessFlags2 as Access, PipelineStageFlags2 as Stage};
        let device = &self.context.device;

        // Chunk précédent terminé, avant d'écraser ses buffers. `DRAW_INDIRECT` : étape où
        // les dispatchs indirects lisent `counters`.
        for buffer in [&self.counters, &self.active_blocks, &self.block_slots] {
            buffer_barrier(
                device,
                cb,
                buffer.buffer,
                (Stage::COMPUTE_SHADER | Stage::DRAW_INDIRECT, Access::SHADER_STORAGE_WRITE),
                (
                    Stage::ALL_TRANSFER | Stage::COMPUTE_SHADER,
                    Access::TRANSFER_WRITE | Access::SHADER_STORAGE_WRITE,
                ),
            );
        }
        // Données écrites dans le command buffer lui-même : pas de staging pour 20 octets.
        unsafe {
            device.cmd_update_buffer(
                cb,
                self.counters.buffer,
                0,
                bytemuck::bytes_of(&ChunkMeshCounters::RESET),
            )
        };
        buffer_barrier(
            device,
            cb,
            self.counters.buffer,
            (Stage::ALL_TRANSFER, Access::TRANSFER_WRITE),
            // L'opération atomique lit et écrit.
            (
                Stage::COMPUTE_SHADER,
                Access::SHADER_STORAGE_READ | Access::SHADER_STORAGE_WRITE,
            ),
        );
        // Hauteurs écrites par `HeightComputePass::record`, qui laisse la barrière au lecteur.
        buffer_barrier(
            device,
            cb,
            self.heights.buffer,
            (Stage::COMPUTE_SHADER, Access::SHADER_STORAGE_WRITE),
            (Stage::COMPUTE_SHADER, Access::SHADER_STORAGE_READ),
        );

        let push = self.push_constants(coord, grid, grid_start);
        let groups = (push.blocks_per_side as u32).div_ceil(WORKGROUP_SIZE);
        self.active_blocks_pass
            .dispatch(cb, None, &push, UVec3::new(groups, groups, 1));
        push
    }

    fn push_constants(
        &self,
        coord: IVec2,
        grid: &HeightGridSpec,
        grid_start: u32,
    ) -> ChunkPushConstants {
        let origin = coord * CHUNK_SIZE as i32;
        let heights_side = grid.side as i32;
        // Marge de la grille, en nœuds : la même en x et en y.
        let margin = (origin.x - grid.origin.x) / grid.step;
        ChunkPushConstants {
            origin_x: origin.x,
            origin_y: origin.y,
            step: grid.step,
            cells_per_side: cells_per_side(grid.step),
            blocks_per_side: blocks_per_side(grid.step),
            block_layers: block_layers(self.max_height, grid.step),
            heights_side,
            // Du coin de la grille à celui du chunk : `margin` lignes, puis `margin` nœuds.
            first_height: grid_start as i32 + margin * heights_side + margin,
        }
    }
}
