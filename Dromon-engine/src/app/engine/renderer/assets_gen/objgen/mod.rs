//! **Objgen** : modèles 3D générés depuis une recette Slang de l'app
//! (`<app>/dev_res/objgen/<nom>.slang`, harnais `dev_res/shaders/procgen/objgen.slang`) :
//! densité sur GPU dans le domaine [-1, 1]³ → Marching Cubes → `work/objgen/models/`.

mod export;

use super::common::compile::compile;
use super::common::grid::{self, Grid, GridSpec};
use crate::app::engine::marching_cubes::dense::mesh_dense;
use crate::app::engine::rendering_context::RenderingContext;
use crate::config::{MODEL_INFO_FILE, generated_model_dir, is_valid_asset_name};
use anyhow::{Result, ensure};
use glam::{UVec3, Vec3};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Instant;

/// Nœuds ajoutés autour du domaine, de chaque côté : le 1er (vide, hors de la boîte)
/// ferme le mesh sur les faces du cube ; le 2e sert aux différences centrées des
/// normales sur le 1er.
const MARGIN: u32 = 2;
/// Cellules par côté du domaine. 240 : grille de 245³ ≈ 56 Mio, sous le plafond de
/// `grid.rs`, et divisible 4 fois par 2 (LOD).
const MIN_RES: u32 = 8;
const MAX_RES: u32 = 240;

/// Génère le modèle `<recipe>-<seed>-r<res>` dans `work/objgen/models/`. Bloquant (compilation,
/// GPU, maillage, écriture). Rend un résumé JSON : nom, sommets, triangles, durées.
pub(in crate::app::engine::renderer) fn run(
    context: &Arc<RenderingContext>,
    recipe: &str,
    res: u32,
    seed: u32,
) -> Result<Value> {
    let start = Instant::now();
    // Valide aussi `recipe`, dont on fait plus bas un nom de dossier.
    let grid = density_grid(context, recipe, res, seed)?;
    let evaluated = Instant::now();

    let mut mesh = mesh_dense(&grid.values, grid.spec.dims);
    ensure!(
        !mesh.indices.is_empty(),
        "la recette `{recipe}` (graine {seed}) ne produit aucune surface : sa densité ne \
         change jamais de signe dans [-1, 1]³"
    );
    // Repère de la grille → repère de l'objet. Même échelle sur les trois axes : les
    // normales ne changent pas.
    for p in &mut mesh.positions {
        *p = grid.spec.origin + grid.spec.step * *p;
    }
    let meshed = Instant::now();

    // Résolution comprise : le cache des meshes est indexé par nom, deux résolutions de
    // même nom afficheraient la première chargée.
    let name = format!("{recipe}-{seed}-r{res}");
    let dir = generated_model_dir().join(&name);
    let description =
        format!("Généré par objgen : recette `{recipe}`, graine {seed}, résolution {res}.");
    export::write_model(&dir, &mesh, &description)?;
    let written = Instant::now();

    let ms = |from: Instant, to: Instant| (to - from).as_millis() as u64;
    let (density_ms, mesh_ms, write_ms) = (
        ms(start, evaluated),
        ms(evaluated, meshed),
        ms(meshed, written),
    );
    let (vertices, triangles) = (mesh.positions.len(), mesh.indices.len() / 3);
    context.logger.info(&format!(
        "objgen `{name}` (résolution {res}) → {} : {vertices} sommets, {triangles} \
         triangles ; densité {density_ms} ms, maillage {mesh_ms} ms, écriture {write_ms} ms",
        dir.display(),
    ));
    Ok(json!({
        "model": name,
        "generated": true,
        "info": dir.join(MODEL_INFO_FILE),
        "vertices": vertices,
        "triangles": triangles,
        "ms": { "density": density_ms, "mesh": mesh_ms, "write": write_ms },
    }))
}

/// Densité de `recipe` sur [-1, 1]³, `res` cellules par côté, plus [`MARGIN`].
/// Bloquant (compilation + GPU).
fn density_grid(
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
