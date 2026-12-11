//! Écriture d'un modèle généré, lisible par `ObjectMeshHandler::load_scene`.

use crate::app::engine::marching_cubes::dense::SurfaceMesh;
use crate::config::{MODEL_FILE, MODEL_INFO_FILE};
use anyhow::{Context, Result};
use glam::Vec3;
use serde_json::{Value, json};
use std::path::Path;

/// Données binaires du modèle, désignées par `scene.gltf`.
const BIN_FILE: &str = "scene.bin";
/// Codes de type (`componentType`) fixés par la norme glTF.
const GLTF_F32: u32 = 5126;
const GLTF_U32: u32 = 5125;

/// Écrit `mesh` (repère du moteur, non vide) dans `dir`, créé au besoin. `description` :
/// texte de la fiche.
pub(super) fn write_model(dir: &Path, mesh: &SurfaceMesh, description: &str) -> Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("création de {}", dir.display()))?;

    let positions: Vec<[f32; 3]> = mesh.positions.iter().copied().map(to_gltf).collect();
    let normals: Vec<[f32; 3]> = mesh.normals.iter().copied().map(to_gltf).collect();

    // Trois tableaux bout à bout : positions, normales, indices. Leurs éléments font tous
    // 4 octets (f32, u32) : chacun commence bien à un multiple de 4, exigé par glTF.
    let sections: [&[u8]; 3] = [
        bytemuck::cast_slice(&positions),
        bytemuck::cast_slice(&normals),
        bytemuck::cast_slice(&mesh.indices),
    ];
    let document = gltf_document(&positions, mesh.indices.len(), &sections);

    let write = |name: &str, bytes: &[u8]| {
        let path = dir.join(name);
        std::fs::write(&path, bytes).with_context(|| format!("écriture de {}", path.display()))
    };
    // Le glTF en dernier : c'est lui qui fait apparaître le modèle dans `object.models`.
    write(BIN_FILE, &sections.concat())?;
    write(MODEL_INFO_FILE, model_info(mesh, description).as_bytes())?;
    write(MODEL_FILE, &serde_json::to_vec_pretty(&document)?)?;
    Ok(())
}

/// Contenu de `scene.gltf` : une scène, un node, un mesh. `sections` : les tableaux de
/// `scene.bin`, dans l'ordre positions, normales, indices. `positions` non vide (glTF
/// impose leur min/max).
fn gltf_document(positions: &[[f32; 3]], index_count: usize, sections: &[&[u8]; 3]) -> Value {
    // Une tranche par tableau, chacune commençant où finit la précédente.
    let mut offset = 0;
    let buffer_views = sections.map(|bytes| {
        let view = json!({ "buffer": 0, "byteOffset": offset, "byteLength": bytes.len() });
        offset += bytes.len();
        view
    });
    let total_bytes = offset;

    let (min, max) = bounds(positions.iter().copied().map(Vec3::from));
    let vertex_count = positions.len();
    json!({
        "asset": { "version": "2.0", "generator": "Dromon objgen" },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{ "mesh": 0 }],
        // Ici, les nombres sont des numéros d'accessors.
        "meshes": [{ "primitives": [{
            "attributes": { "POSITION": 0, "NORMAL": 1 },
            "indices": 2,
        }] }],
        "accessors": [
            {
                "bufferView": 0, "componentType": GLTF_F32, "type": "VEC3",
                "count": vertex_count, "min": min.to_array(), "max": max.to_array(),
            },
            {
                "bufferView": 1, "componentType": GLTF_F32, "type": "VEC3",
                "count": vertex_count,
            },
            {
                "bufferView": 2, "componentType": GLTF_U32, "type": "SCALAR",
                "count": index_count,
            },
        ],
        "bufferViews": buffer_views,
        "buffers": [{ "uri": BIN_FILE, "byteLength": total_bytes }],
    })
}

/// Contenu de la fiche `model.ron`, lue par l'agent. Dimensions dans le repère du moteur
/// (celles du glTF ont Y en haut).
fn model_info(mesh: &SurfaceMesh, description: &str) -> String {
    let (min, max) = bounds(mesh.positions.iter().copied());
    let tuple = |v: Vec3| format!("({:.3}, {:.3}, {:.3})", v.x, v.y, v.z);
    // `{:?}` : met la description entre guillemets et échappe ceux qu'elle contient.
    format!(
        "// Fiche écrite par objgen. Repère du moteur (Z vers le haut).\n\
         (\n    \
             description: {description:?},\n    \
             min: {},\n    \
             max: {},\n    \
             size: {},\n    \
             vertices: {},\n    \
             triangles: {},\n\
         )\n",
        tuple(min),
        tuple(max),
        tuple(max - min),
        mesh.positions.len(),
        mesh.indices.len() / 3,
    )
}

/// Coins min et max de la boîte englobante.
fn bounds(points: impl Iterator<Item = Vec3>) -> (Vec3, Vec3) {
    points.fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(min, max), p| {
        (min.min(p), max.max(p))
    })
}

/// Moteur (Z en haut) → glTF (Y en haut). Inverse exact de la rotation de +90° autour
/// de X que `load_scene` applique à la lecture. Une rotation (pas un miroir) : le sens
/// des triangles est conservé.
fn to_gltf(v: Vec3) -> [f32; 3] {
    [v.x, v.z, -v.y]
}
