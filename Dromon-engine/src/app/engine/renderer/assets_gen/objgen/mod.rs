//! **Objgen** : modèles 3D générés depuis une recette Slang de l'app
//! (`<app>/dev_res/objgen/<nom>.slang`, harnais `dev_res/shaders/procgen/objgen.slang`) :
//! densité sur GPU dans le domaine [-1, 1]³ → Marching Cubes → `work/objgen/models/`.

use super::common::compile::compile;
use super::common::grid::{self, Grid, GridSpec};
use crate::app::engine::rendering_context::RenderingContext;
use crate::config::is_valid_asset_name;
use anyhow::{Result, ensure};
use glam::{UVec3, Vec3};
use std::sync::Arc;

/// Nœuds ajoutés autour du domaine, de chaque côté : le 1er (vide, hors de la boîte)
/// ferme le mesh sur les faces du cube ; le 2e sert aux différences centrées des
/// normales sur le 1er.
const MARGIN: u32 = 2;
/// Cellules par côté du domaine. 240 : grille de 245³ ≈ 56 Mio, sous le plafond de
/// `grid.rs`, et divisible 4 fois par 2 (LOD).
const MIN_RES: u32 = 8;
const MAX_RES: u32 = 240;

/// Densité de `recipe` sur [-1, 1]³, `res` cellules par côté, plus [`MARGIN`].
/// Bloquant (compilation + GPU).
pub(super) fn density_grid(
    context: &Arc<RenderingContext>,
    recipe: &str,
    res: u32,
    seed: u32,
) -> Result<Grid> {
    // Le nom devient un chemin : rien qui puisse sortir de dev_res/objgen/.
    ensure!(
        is_valid_asset_name(recipe),
        "nom de recette invalide : `{recipe}` (attendu : [a-z0-9_-])"
    );
    ensure!(
        (MIN_RES..=MAX_RES).contains(&res),
        "résolution {res} invalide : entre {MIN_RES} et {MAX_RES}"
    );

    let [spirv] = compile("objgen", recipe, ["densityMain"], &context.logger)?;
    let step = 2.0 / res as f32;
    let spec = GridSpec {
        origin: Vec3::splat(-1.0 - MARGIN as f32 * step),
        step,
        dims: UVec3::splat(res + 1 + 2 * MARGIN),
    };
    grid::evaluate(context, &spirv, spec, seed)
}
