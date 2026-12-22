//! Paramètres du relief pour le GPU : miroirs `#[repr(C)]` des structs de
//! `terrain/lib/height_field.slang` et `terrain/lib/world_height.slang`, plus les tables de
//! permutation des bruits.
//!
//! ⚠ Mêmes champs, même ordre, mêmes types que côté Slang : rien ne relie les deux
//! définitions, et un champ manquant d'un côté décale tous les suivants sans aucune
//! erreur. Garde-fous : `Pod` refuse tout bourrage, et les tailles sont vérifiées à la
//! compilation contre celles des structs Slang. Que des scalaires de 4 octets : la
//! disposition std430 du storage buffer est alors celle de `#[repr(C)]`.

use bytemuck::{Pod, Zeroable};

use super::macro_map::GridShape;
use super::permutation::{PERMUTATION_SIZE, permutation_table};
use crate::config::{HeightParams, HillsCoastParams, MAX_COAST_POINTS, WorldGenConfig};

/// Rang de la table de chaque champ dans le buffer des permutations. C'est aussi le
/// décalage de sa graine par rapport à celle du monde, comme dans `WorldSampler::new`
/// (montagne `seed`, collines `seed + 1`, falaises `seed + 2`).
const MOUNTAIN_TABLE: u32 = 0;
const HILLS_TABLE: u32 = 1;
const CLIFF_TABLE: u32 = 2;
const TABLE_COUNT: u32 = 3;

/// Indice du premier élément de la table de rang `table` dans le buffer des permutations.
fn permutation_start(table: u32) -> u32 {
    table * PERMUTATION_SIZE as u32
}

/// Tables de permutation des champs du relief, bout à bout : 256 entrées par table, dans
/// l'ordre des rangs `*_TABLE`. Une entrée = un `u32` (le Slang lit un
/// `StructuredBuffer<uint>`).
pub fn permutation_tables(world_seed: u32) -> Vec<u32> {
    (0..TABLE_COUNT)
        .flat_map(|table| permutation_table(world_seed.wrapping_add(table)))
        .map(u32::from)
        .collect()
}

/// Miroir de `HeightParams` (height_field.slang).
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct GpuHeightParams {
    base_height: f32,
    amplitude: f32,
    frequency: f32,
    octaves: u32,
    lacunarity: f32,
    gain: f32,
    erosion: f32,
    ridge: f32,
    lowland_flatness: f32,
    ridge_altitude: f32,
    ridge_smoothness: f32,
    massif_frequency: f32,
    massif_low: f32,
    massif_high: f32,
    massif_min: f32,
    warp_frequency: f32,
    warp_amplitude: f32,
    permutation_start: u32,
}

impl GpuHeightParams {
    fn new(params: &HeightParams, table: u32) -> GpuHeightParams {
        GpuHeightParams {
            base_height: params.base_height as f32,
            amplitude: params.amplitude as f32,
            frequency: params.frequency as f32,
            octaves: params.octaves as u32,
            lacunarity: params.lacunarity as f32,
            gain: params.gain as f32,
            erosion: params.erosion as f32,
            ridge: params.ridge as f32,
            lowland_flatness: params.lowland_flatness as f32,
            ridge_altitude: params.ridge_altitude as f32,
            ridge_smoothness: params.ridge_smoothness as f32,
            massif_frequency: params.massif_frequency as f32,
            massif_low: params.massif_low as f32,
            massif_high: params.massif_high as f32,
            massif_min: params.massif_min as f32,
            warp_frequency: params.warp_frequency as f32,
            warp_amplitude: params.warp_amplitude as f32,
            permutation_start: permutation_start(table),
        }
    }
}

/// Miroir de `HillsCoastParams` (world_height.slang).
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct GpuHillsCoastParams {
    fade: f32,
    cliff_sharpness: f32,
    cliff_min_height: f32,
    cliff_min_edge: f32,
    cliff_plateau_fade: f32,
    cliff_edge: f32,
    cliff_near_spread: f32,
    cliff_frequency: f32,
    cliff_threshold: f32,
    low_start: f32,
    low_fade: f32,
    cliff_permutation_start: u32,
}

impl GpuHillsCoastParams {
    fn new(params: &HillsCoastParams) -> GpuHillsCoastParams {
        GpuHillsCoastParams {
            fade: params.fade as f32,
            cliff_sharpness: params.cliff_sharpness as f32,
            cliff_min_height: params.cliff_min_height as f32,
            cliff_min_edge: params.cliff_min_edge as f32,
            cliff_plateau_fade: params.cliff_plateau_fade as f32,
            cliff_edge: params.cliff_edge as f32,
            cliff_near_spread: params.cliff_near_spread as f32,
            cliff_frequency: params.cliff_frequency as f32,
            cliff_threshold: params.cliff_threshold as f32,
            low_start: params.low_start as f32,
            low_fade: params.low_fade as f32,
            cliff_permutation_start: permutation_start(CLIFF_TABLE),
        }
    }
}

/// Miroir de `MacroGridShape` (world_height.slang).
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct GpuMacroGridShape {
    origin: f32,
    cell_size: f32,
    cell_count: u32,
}

/// Miroir de `WorldHeightParams` (world_height.slang) : tout ce que `worldHeight` lit,
/// hormis les grilles de la carte macro et les tables de permutation.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct GpuWorldHeightParams {
    mountain: GpuHeightParams,
    hills: GpuHeightParams,
    hills_coast: GpuHillsCoastParams,
    sea_level: f32,
    macro_grid: GpuMacroGridShape,
    coast_point_count: u32,
    // Profil côtier en deux tableaux de scalaires (un `float2[]` serait aligné sur 8
    // octets en std430). Entrées au-delà de `coast_point_count` : zéros, jamais lues.
    coast_distances: [f32; MAX_COAST_POINTS],
    coast_heights: [f32; MAX_COAST_POINTS],
}

impl GpuWorldHeightParams {
    /// `config` doit être validée : son profil côtier a au plus `MAX_COAST_POINTS` points
    /// (cf. `CoastProfile::validate`). `macro_grid` : forme des grilles `coast_distance` et
    /// `mountains` de la carte macro.
    pub fn new(config: &WorldGenConfig, macro_grid: GridShape) -> GpuWorldHeightParams {
        let points = &config.macro_.coast.points;
        let mut coast_distances = [0.0; MAX_COAST_POINTS];
        let mut coast_heights = [0.0; MAX_COAST_POINTS];
        for (i, &(distance, height)) in points.iter().enumerate() {
            coast_distances[i] = distance as f32;
            coast_heights[i] = height as f32;
        }
        GpuWorldHeightParams {
            mountain: GpuHeightParams::new(&config.detail.mountain, MOUNTAIN_TABLE),
            hills: GpuHeightParams::new(&config.detail.hills, HILLS_TABLE),
            hills_coast: GpuHillsCoastParams::new(&config.detail.hills_coast),
            sea_level: config.macro_.world.sea_level as f32,
            macro_grid: GpuMacroGridShape {
                origin: macro_grid.origin as f32,
                cell_size: macro_grid.cell_size as f32,
                cell_count: macro_grid.n as u32,
            },
            coast_point_count: points.len() as u32,
            coast_distances,
            coast_heights,
        }
    }
}

// Tailles des structs Slang (4 octets par champ, sans bourrage).
const _: () = assert!(size_of::<GpuHeightParams>() == 18 * 4);
const _: () = assert!(size_of::<GpuHillsCoastParams>() == 12 * 4);
const _: () = assert!(size_of::<GpuMacroGridShape>() == 3 * 4);
const _: () = assert!(
    size_of::<GpuWorldHeightParams>() == 2 * 18 * 4 + 12 * 4 + 4 + 3 * 4 + 4 + 2 * MAX_COAST_POINTS * 4
);
