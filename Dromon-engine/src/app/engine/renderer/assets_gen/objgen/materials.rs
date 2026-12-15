//! Matériaux d'une recette objgen : constantes `MAT_<NOM>` générées depuis
//! `materials.ron`, détection de la fonction facultative `materials()`.

use crate::AppDirs;
use crate::app::engine::terrain_generation::{VOXEL_MATERIALS, Voxel};
use crate::config::{MaterialsConfig, is_valid_asset_name};
use anyhow::{Context, Result, anyhow, bail};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::PathBuf;

// Attributs glTF en VEC4 : un canal de plus et ils seraient tronqués.
const _: () = assert!(VOXEL_MATERIALS <= 4);

/// Matériaux des sommets, prêts pour le glTF : emplacements **locaux** (indices dans
/// `names`), pour que réordonner materials.ron ne demande pas de régénérer.
pub(super) struct VertexMaterials {
    pub names: Vec<String>,
    /// Par sommet ; 4ᵉ composante et canaux vides à 0 (poids nul : sans effet).
    pub slots: Vec<[u8; 4]>,
    /// Somme 255 par sommet.
    pub weights: Vec<[u8; 4]>,
}

/// IDs de la table → emplacements locaux, numérotés par ordre de première apparition.
pub(super) fn local_slots(voxels: &[Voxel], config: &MaterialsConfig) -> Result<VertexMaterials> {
    let mut slot_of: HashMap<u16, u8> = HashMap::new();
    let mut names = Vec::new();
    let mut slots = Vec::with_capacity(voxels.len());
    let mut weights = Vec::with_capacity(voxels.len());
    for voxel in voxels {
        let (mut s, mut w) = ([0u8; 4], [0u8; 4]);
        for ch in 0..VOXEL_MATERIALS {
            if voxel.weights[ch] == 0 {
                continue;
            }
            let id = voxel.materials[ch];
            let slot = match slot_of.get(&id) {
                Some(&slot) => slot,
                None => {
                    let slot = u8::try_from(names.len())
                        .map_err(|_| anyhow!("plus de 256 matériaux dans un même objet"))?;
                    // ID = position + 1 (0 = air, jamais de poids non nul).
                    let material = (id as usize)
                        .checked_sub(1)
                        .and_then(|i| config.materials.get(i))
                        .ok_or_else(|| anyhow!("ID de matériau {id} absent de materials.ron"))?;
                    names.push(material.name.clone());
                    slot_of.insert(id, slot);
                    slot
                }
            };
            s[ch] = slot;
            w[ch] = voxel.weights[ch];
        }
        slots.push(s);
        weights.push(w);
    }
    Ok(VertexMaterials {
        names,
        slots,
        weights,
    })
}

/// ⚠ = nom inclus par `procgen/lib/objgen.slang`. Préfixé : un `materials.slang` du
/// dossier des recettes, cherché en premier, le masquerait.
const HEADER_FILE: &str = "objgen_materials.slang";

/// Écrit l'en-tête des IDs de matériaux (`static const uint MAT_BARK = 7;`) et rend son
/// dossier, à passer en include. Réécrit à chaque génération : suit `materials.ron`.
pub(super) fn write_header(config: &MaterialsConfig) -> Result<PathBuf> {
    let mut text = String::from(
        "// Généré par objgen depuis materials.ron : ne pas modifier.\n#pragma once\n\n",
    );
    // Constante → nom : `a-b` et `a_b` donneraient la même.
    let mut constants: HashMap<String, &str> = HashMap::new();
    for material in &config.materials {
        let name = material.name.as_str();
        // [a-z0-9_-] : avec `-` → `_` et le préfixe, toujours un identifiant valide.
        if !is_valid_asset_name(name) {
            bail!("materials.ron : nom `{name}` invalide pour objgen (attendu : [a-z0-9_-])");
        }
        let constant = format!("MAT_{}", name.to_uppercase().replace('-', "_"));
        if let Some(other) = constants.insert(constant.clone(), name) {
            bail!("materials.ron : `{other}` et `{name}` donnent la même constante {constant}");
        }
        let id = config
            .id_of(name)
            .expect("nom tiré de la table elle-même");
        writeln!(text, "static const uint {constant} = {id};").expect("écriture dans une String");
    }

    let dir = AppDirs::get().work().join("objgen/include");
    std::fs::create_dir_all(&dir).with_context(|| format!("création de {}", dir.display()))?;
    let path = dir.join(HEADER_FILE);
    std::fs::write(&path, text).with_context(|| format!("écriture de {}", path.display()))?;
    Ok(dir)
}

/// La recette définit-elle `MaterialMix materials(` ? Commentaires `//` ignorés ; un
/// `/* … */` qui en contiendrait une est pris pour une définition (slangc le dira).
pub(super) fn defines_materials(source: &str) -> bool {
    source.lines().any(|line| {
        let code = line.split("//").next().unwrap_or("");
        code.match_indices("MaterialMix").any(|(at, word)| {
            let rest = &code[at + word.len()..];
            // Au moins un espace : `MaterialMixmaterials` n'est pas une définition.
            let after_type = rest.trim_start();
            after_type.len() < rest.len()
                && after_type
                    .strip_prefix("materials")
                    .is_some_and(|r| r.trim_start().starts_with('('))
        })
    })
}
