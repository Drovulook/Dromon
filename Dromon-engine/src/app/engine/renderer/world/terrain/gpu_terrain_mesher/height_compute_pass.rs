//! Grilles de hauteurs du terrain calculées sur GPU (`terrain/height_grid.slang`).

use anyhow::{Result, ensure};
use ash::vk;
use bytemuck::{Pod, Zeroable};
use glam::{IVec2, UVec3};
use std::sync::Arc;

use crate::app::engine::renderer::buffer::Buffer;
use crate::app::engine::renderer::compute::{ComputePass, buffer_barrier};
use crate::app::engine::renderer::pipelines::load_spirv;
use crate::app::engine::renderer::renderer_initialize::submit_one_time;
use crate::app::engine::rendering_context::RenderingContext;
use crate::app::engine::terrain_generation::{
    CHUNK_SIZE, GpuWorldHeightParams, GridShape, NORMAL_RADIUS, macro_slope_radius,
    permutation_tables,
};
use crate::config::WorldGenConfig;

/// ⚠ = bindings du set 0 de `height_grid.slang`.
const PARAMS_BINDING: u32 = 0;
const PERMUTATIONS_BINDING: u32 = 1;
const HEIGHTS_BINDING: u32 = 2;
/// ⚠ = `WORKGROUP_SIZE` de `height_grid.slang`, axes x et y.
const WORKGROUP_SIZE: u32 = 8;

/// Capacité du buffer de hauteurs, en nœuds : 8 Mio, soit ~260 grilles L0 (89² nœuds).
/// Provisoire : à fixer au streaming, d'après le nombre de chunks maillés par frame.
const MAX_HEIGHTS: u32 = 2 * 1024 * 1024;

/// ⚠ Miroir de `HeightGridPushConstants` (height_grid.slang) : mêmes champs, même ordre.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct HeightGridPushConstants {
    origin_x: i32,
    origin_y: i32,
    step: i32,
    side: u32,
    first_height: u32,
}

/// Grille carrée de hauteurs : nœud `(x, y)` à la colonne monde `origin + step · (x, y)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HeightGridSpec {
    /// Colonne monde (voxels) du nœud `(0, 0)`.
    pub origin: IVec2,
    /// Écart entre nœuds (voxels).
    pub step: i32,
    /// Nœuds par côté.
    pub side: u32,
}

impl HeightGridSpec {
    /// Grille du chunk `coord` au pas de son LOD, avec la marge que lira le mailleur
    /// au-delà des bords. `macro_radius` : réglage `slope.macro_radius` des matériaux.
    pub fn for_chunk(coord: IVec2, lod: u8, macro_radius: f64) -> HeightGridSpec {
        let chunk_size = CHUNK_SIZE as i32;
        let step = 1i32 << lod;

        // Marge en nœuds, la plus grande de deux lectures :
        // - normales : `NORMAL_RADIUS` pas, au double pas pour la face grossière des dalles
        //   Transvoxel. Le LOD maximal n'a pas de dalle : marge trop large, sans gravité.
        // - pente macro : rayon en voxels, donc dominant aux pas fins.
        let normal_margin = 2 * NORMAL_RADIUS;
        // Division exacte : le rayon est un multiple du pas (de 4 aux pas 1 et 2).
        let macro_margin = macro_slope_radius(macro_radius, step) / step;
        let margin = normal_margin.max(macro_margin);

        HeightGridSpec {
            origin: coord * chunk_size - IVec2::splat(margin * step),
            step,
            // `+ 1` : N cellules ont N + 1 nœuds, le bord commun est calculé des deux côtés.
            side: (chunk_size / step + 2 * margin + 1) as u32,
        }
    }

    /// Nombre de nœuds, donc de `f32` occupés dans le buffer de hauteurs.
    pub fn node_count(&self) -> u32 {
        self.side * self.side
    }
}

/// Calcul des grilles de hauteurs : pipeline, réglages du relief et buffer de sortie.
///
/// Indépendant du terrain affiché : il survit à sa régénération, seuls les réglages sont
/// alors renvoyés ([`Self::upload_params`]).
pub(crate) struct HeightComputePass {
    context: Arc<RenderingContext>,
    pass: ComputePass,
    /// Un `GpuWorldHeightParams`.
    params: Buffer,
    /// Tables des bruits (`permutation_tables`).
    permutations: Buffer,
    /// Hauteurs calculées, grilles bout à bout ([`MAX_HEIGHTS`] nœuds). Partagé avec le
    /// mailleur, qui les lit.
    heights: Arc<Buffer>,
}

impl HeightComputePass {
    /// `world_maps_layout` : layout du set des cartes du monde, lues par le shader.
    /// `macro_grid` : forme de la grille fine de la carte macro. Bloquant (envoi GPU).
    pub fn new(
        context: &Arc<RenderingContext>,
        world_maps_layout: vk::DescriptorSetLayout,
        config: &WorldGenConfig,
        macro_grid: GridShape,
    ) -> Result<HeightComputePass> {
        let pass = ComputePass::new(
            context,
            &load_spirv("height_grid.spv")?,
            &[PARAMS_BINDING, PERMUTATIONS_BINDING, HEIGHTS_BINDING],
            Some(world_maps_layout),
            size_of::<HeightGridPushConstants>(),
        )?;

        // Mémoire du GPU : chaque nœud lit réglages et tables des dizaines de fois.
        let storage_buffer = |bytes: usize, transfer: vk::BufferUsageFlags| {
            Buffer::new(
                context.clone(),
                bytes as vk::DeviceSize,
                vk::BufferUsageFlags::STORAGE_BUFFER | transfer,
                vk::MemoryPropertyFlags::DEVICE_LOCAL,
            )
        };
        let tables_bytes = size_of_val(permutation_tables(config.macro_.seed).as_slice());
        let params = storage_buffer(
            size_of::<GpuWorldHeightParams>(),
            vk::BufferUsageFlags::TRANSFER_DST,
        )?;
        let permutations = storage_buffer(tables_bytes, vk::BufferUsageFlags::TRANSFER_DST)?;
        // `TRANSFER_SRC` : relecture par la commande de vérification.
        let heights = storage_buffer(
            MAX_HEIGHTS as usize * size_of::<f32>(),
            vk::BufferUsageFlags::TRANSFER_SRC,
        )?;
        pass.bind_buffer(PARAMS_BINDING, &params);
        pass.bind_buffer(PERMUTATIONS_BINDING, &permutations);
        pass.bind_buffer(HEIGHTS_BINDING, &heights);

        let compute = HeightComputePass {
            context: context.clone(),
            pass,
            params,
            permutations,
            heights: Arc::new(heights),
        };
        compute.upload_params(config, macro_grid)?;
        Ok(compute)
    }

    /// Buffer des hauteurs calculées, pour les passes qui les lisent.
    pub fn heights(&self) -> Arc<Buffer> {
        self.heights.clone()
    }

    /// Envoie les réglages du relief et les tables de bruit : à la création, puis au hot
    /// reload. Même taille quels que soient les réglages, donc mêmes buffers et même set.
    /// Bloquant. Aucune frame en vol ne doit les lire : à l'appelant d'attendre le GPU.
    pub fn upload_params(&self, config: &WorldGenConfig, macro_grid: GridShape) -> Result<()> {
        let params = [GpuWorldHeightParams::new(config, macro_grid)];
        let tables = permutation_tables(config.macro_.seed);
        let params_staging = self.staging(&params)?;
        let tables_staging = self.staging(&tables)?;
        submit_one_time(&self.context, |cb| {
            self.record_copy(cb, &params_staging, &self.params, size_of_val(&params));
            self.record_copy(
                cb,
                &tables_staging,
                &self.permutations,
                size_of_val(tables.as_slice()),
            );
            Ok(())
        })
        // Copies exécutées : les stagings peuvent être détruits (fin de fonction).
    }

    /// Enregistre le calcul des `grids`, rangées bout à bout dans `heights` et dans l'ordre :
    /// la première à l'indice 0, chacune occupant `node_count()` nœuds. Erreur si elles
    /// dépassent [`MAX_HEIGHTS`]. `world_maps_set` : le set de `WorldMaps`.
    ///
    /// Sans barrière : entre les grilles, chacune a sa zone, le GPU les calcule en
    /// parallèle ; après, elle dépend de qui lit (copie, mailleur) et revient au lecteur.
    pub fn record(
        &self,
        cb: vk::CommandBuffer,
        world_maps_set: vk::DescriptorSet,
        grids: &[HeightGridSpec],
    ) -> Result<()> {
        // Vérifié avant d'enregistrer quoi que ce soit : tout ou rien.
        let total: u32 = grids.iter().map(HeightGridSpec::node_count).sum();
        ensure!(
            total <= MAX_HEIGHTS,
            "{} grilles, {total} hauteurs : au plus {MAX_HEIGHTS} par lot",
            grids.len()
        );
        let mut first_height = 0;
        for grid in grids {
            let push = HeightGridPushConstants {
                origin_x: grid.origin.x,
                origin_y: grid.origin.y,
                step: grid.step,
                side: grid.side,
                first_height,
            };
            let groups = grid.side.div_ceil(WORKGROUP_SIZE);
            self.pass
                .dispatch(cb, Some(world_maps_set), &push, UVec3::new(groups, groups, 1));
            first_height += grid.node_count();
        }
        Ok(())
    }

    /// Buffer visible du CPU, rempli avec `data`, source d'une copie vers le GPU.
    fn staging<T: Pod>(&self, data: &[T]) -> Result<Buffer> {
        let staging = Buffer::new(
            self.context.clone(),
            size_of_val(data) as vk::DeviceSize,
            vk::BufferUsageFlags::TRANSFER_SRC,
            vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
        )?;
        staging.upload(data)?;
        Ok(staging)
    }

    /// Copie `bytes` octets de `staging` vers `target`, puis les rend visibles aux compute
    /// shaders : attendre la fin de la copie ne garantit pas que leurs caches la voient.
    fn record_copy(&self, cb: vk::CommandBuffer, staging: &Buffer, target: &Buffer, bytes: usize) {
        let device = &self.context.device;
        let region = vk::BufferCopy::default().size(bytes as vk::DeviceSize);
        unsafe { device.cmd_copy_buffer(cb, staging.buffer, target.buffer, &[region]) };
        buffer_barrier(
            device,
            cb,
            target.buffer,
            (vk::PipelineStageFlags2::COPY, vk::AccessFlags2::TRANSFER_WRITE),
            (vk::PipelineStageFlags2::COMPUTE_SHADER, vk::AccessFlags2::SHADER_STORAGE_READ),
        );
    }
}
