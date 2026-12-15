//! **Objgen** : modèles 3D générés depuis une recette Slang de l'app
//! (`<app>/dev_res/objgen/<nom>.slang`, harnais `dev_res/shaders/procgen/objgen.slang`) :
//! densité sur GPU dans le domaine [-1, 1]³ → Marching Cubes → `work/objgen/models/`.

mod export;
mod materials;

use super::common::compile::{CompileOptions, compile, recipe_path};
use super::common::grid::{self, Grid, GridSpec};
use super::common::points;
use crate::app::engine::marching_cubes::dense::mesh_dense;
use crate::app::engine::rendering_context::RenderingContext;
use crate::app::engine::terrain_generation::Voxel;
use crate::config::{MODEL_INFO_FILE, MaterialsConfig, generated_model_dir, is_valid_asset_name};
use anyhow::{Context, Result, ensure};
use bytemuck::{Pod, Zeroable};
use glam::{UVec3, Vec3};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Instant;

/// Nœuds ajoutés autour du domaine, de chaque côté : le 1er (vide, hors de la boîte)
/// ferme le mesh sur les faces du cube ; le 2e sert aux différences centrées des
/// normales sur le 1er.
const MARGIN: u32 = 2;
/// Cellules par côté du domaine. 320 : grille de 325³ ≈ 131 Mio, sous le plafond de
/// `grid.rs`, et divisible 6 fois par 2 (LOD).
const MIN_RES: u32 = 8;
const MAX_RES: u32 = 320;

/// SPIR-V des passes d'une recette ; `materials` si elle définit `materials()`.
struct RecipeShaders {
    density: Vec<u32>,
    materials: Option<Vec<u32>>,
}

/// ⚠ Disposition = `MaterialSample` du harnais (std430 : `uint4` puis `float4`).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct MaterialSample {
    ids: [u32; 4],
    weights: [f32; 4],
}

/// Génère le modèle `<recipe>-<seed>-r<res>` dans `work/objgen/models/`. Bloquant (compilation,
/// GPU, maillage, écriture). Rend un résumé JSON : nom, sommets, triangles, durées.
pub(in crate::app::engine::renderer) fn run(
    context: &Arc<RenderingContext>,
    recipe: &str,
    res: u32,
    seed: u32,
    materials_config: &MaterialsConfig,
) -> Result<Value> {
    let start = Instant::now();
    // Avant tout accès disque : `recipe` devient un chemin.
    validate(recipe, res)?;
    let shaders = compile_recipe(context, recipe, materials_config)?;
    let grid = density_grid(context, &shaders.density, res, seed)?;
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

    // Après la conversion : même repère que density().
    let materials = match &shaders.materials {
        Some(spirv) => {
            let voxels = vertex_materials(context, spirv, &mesh.positions, seed, materials_config)?;
            Some(materials::local_slots(&voxels, materials_config)?)
        }
        None => None,
    };
    let painted = Instant::now();

    // Résolution comprise : le cache des meshes est indexé par nom, deux résolutions de
    // même nom afficheraient la première chargée.
    let name = format!("{recipe}-{seed}-r{res}");
    let dir = generated_model_dir().join(&name);
    let description =
        format!("Généré par objgen : recette `{recipe}`, graine {seed}, résolution {res}.");
    export::write_model(&dir, &mesh, materials.as_ref(), &description)?;
    let written = Instant::now();

    let ms = |from: Instant, to: Instant| (to - from).as_millis() as u64;
    // `density` : compilation comprise.
    let (density_ms, mesh_ms, materials_ms, write_ms) = (
        ms(start, evaluated),
        ms(evaluated, meshed),
        ms(meshed, painted),
        ms(painted, written),
    );
    let (vertices, triangles) = (mesh.positions.len(), mesh.indices.len() / 3);
    context.logger.info(&format!(
        "objgen `{name}` (résolution {res}) → {} : {vertices} sommets, {triangles} \
         triangles ; densité {density_ms} ms, maillage {mesh_ms} ms, matériaux \
         {materials_ms} ms, écriture {write_ms} ms",
        dir.display(),
    ));
    Ok(json!({
        "model": name,
        "generated": true,
        "info": dir.join(MODEL_INFO_FILE),
        "vertices": vertices,
        "triangles": triangles,
        "ms": {
            "density": density_ms,
            "mesh": mesh_ms,
            "materials": materials_ms,
            "write": write_ms,
        },
    }))
}

fn validate(recipe: &str, res: u32) -> Result<()> {
    // Le nom devient un chemin : rien qui puisse sortir de dev_res/objgen/.
    ensure!(
        is_valid_asset_name(recipe),
        "nom de recette invalide : `{recipe}` (attendu : [a-z0-9_-])"
    );
    ensure!(
        (MIN_RES..=MAX_RES).contains(&res),
        "résolution {res} invalide : entre {MIN_RES} et {MAX_RES}"
    );
    Ok(())
}

/// Écrit l'en-tête des matériaux, puis compile `densityMain`, et `materialsMain` si la
/// recette définit `materials()`.
fn compile_recipe(
    context: &Arc<RenderingContext>,
    recipe: &str,
    materials_config: &MaterialsConfig,
) -> Result<RecipeShaders> {
    let path = recipe_path("objgen", recipe);
    let source = std::fs::read_to_string(&path)
        .with_context(|| format!("recette `{recipe}` introuvable : {}", path.display()))?;
    let mut options = CompileOptions {
        include_dirs: vec![materials::write_header(materials_config)?],
        defines: Vec::new(),
    };
    // `compile` rend un tableau de taille fixe : un appel par cas.
    if materials::defines_materials(&source) {
        options.defines.push("OBJGEN_MATERIALS".to_owned());
        let [density, materials] = compile(
            "objgen",
            recipe,
            ["densityMain", "materialsMain"],
            &options,
            &context.logger,
        )?;
        Ok(RecipeShaders {
            density,
            materials: Some(materials),
        })
    } else {
        let [density] = compile("objgen", recipe, ["densityMain"], &options, &context.logger)?;
        Ok(RecipeShaders {
            density,
            materials: None,
        })
    }
}

/// Densité sur [-1, 1]³, `res` cellules par côté, plus [`MARGIN`]. Bloquant (GPU).
fn density_grid(
    context: &Arc<RenderingContext>,
    spirv: &[u32],
    res: u32,
    seed: u32,
) -> Result<Grid> {
    let step = 2.0 / res as f32;
    let spec = GridSpec {
        origin: Vec3::splat(-1.0 - MARGIN as f32 * step),
        step,
        dims: UVec3::splat(res + 1 + 2 * MARGIN),
    };
    grid::evaluate(context, spirv, spec, seed)
}

/// Matériaux de chaque sommet (repère de l'objet) : `materials()` sur GPU, puis
/// réduction aux 3 plus forts. Bloquant (GPU).
fn vertex_materials(
    context: &Arc<RenderingContext>,
    spirv: &[u32],
    positions: &[Vec3],
    seed: u32,
    materials_config: &MaterialsConfig,
) -> Result<Vec<Voxel>> {
    let samples: Vec<MaterialSample> = points::evaluate(context, spirv, positions, seed)?;
    // IDs de la table : 1..=len ; 0 = entrée libre.
    let max_id = materials_config.materials.len() as u32;
    let mut voxels = Vec::with_capacity(samples.len());
    for sample in &samples {
        let mut entries = [(0u16, 0.0f64); 4];
        for (entry, (&id, &w)) in entries
            .iter_mut()
            .zip(sample.ids.iter().zip(&sample.weights))
        {
            ensure!(
                id <= max_id,
                "materials() : ID {id} inconnu (materials.ron en a {max_id}) ; utiliser \
                 les constantes MAT_<NOM>"
            );
            *entry = (id as u16, w as f64);
        }
        voxels.push(Voxel::from_weights(entries));
    }
    Ok(voxels)
}
