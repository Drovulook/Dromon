//! Source d'un modèle 3D, sur le modèle de [`TextureSource`](super::TextureSource).

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use super::utils::is_valid_asset_name;
use crate::AppDirs;

/// Fichier lu dans le dossier d'un modèle.
pub const MODEL_FILE: &str = "scene.gltf";
/// Fiche du modèle (description, dimensions), pour l'agent ; le moteur ne la lit pas.
pub const MODEL_INFO_FILE: &str = "model.ron";

/// Modèles fournis : `res/models/<nom>/`.
pub fn model_dir() -> PathBuf {
    AppDirs::get().res().join("models")
}

/// Modèles écrits par la commande `objgen`, même disposition.
pub fn generated_model_dir() -> PathBuf {
    AppDirs::get().work().join("objgen/models")
}

/// Modèles présents sur disque : `Generated` pour `work/objgen/models/`, `Files` pour
/// `res/models/`, triés par nom. Suit les liens symboliques (`std::fs`).
pub fn available_models() -> Vec<ModelSource> {
    let mut models = Vec::new();
    for (dir, generated) in [(generated_model_dir(), true), (model_dir(), false)] {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue; // dossier absent : aucun modèle de ce côté
        };
        let mut names: Vec<String> = entries
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .filter(|name| is_valid_asset_name(name) && dir.join(name).join(MODEL_FILE).is_file())
            .collect();
        names.sort();
        models.extend(names.into_iter().map(|name| match generated {
            true => ModelSource::Generated(name),
            false => ModelSource::Files(name),
        }));
    }
    models
}

/// Pas de `None` : un objet a toujours un modèle.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ModelSource {
    /// Modèle fourni : `res/models/<nom>/`.
    Files(String),
    /// Modèle généré par `objgen` : `work/objgen/models/<nom>/`, à défaut le dossier
    /// de même nom de `res/`.
    Generated(String),
}

impl ModelSource {
    pub fn name(&self) -> &str {
        match self {
            Self::Files(name) | Self::Generated(name) => name,
        }
    }

    /// Fichiers où chercher le modèle, par ordre de préférence.
    pub fn candidate_paths(&self) -> Vec<PathBuf> {
        let file = |dir: PathBuf| dir.join(self.name()).join(MODEL_FILE);
        match self {
            Self::Files(_) => vec![file(model_dir())],
            Self::Generated(_) => vec![file(generated_model_dir()), file(model_dir())],
        }
    }

    /// Premier fichier existant. Nom hors `[a-z0-9_-]` refusé : il vient parfois d'une
    /// commande, et `../` sortirait des dossiers prévus.
    pub fn resolve(&self) -> Result<PathBuf> {
        if !is_valid_asset_name(self.name()) {
            bail!("nom de modèle invalide {:?} (attendu : [a-z0-9_-])", self.name());
        }
        let candidates = self.candidate_paths();
        if let Some(path) = candidates.iter().find(|path| path.is_file()) {
            return Ok(path.clone());
        }
        let tried: Vec<_> = candidates.iter().map(|p| p.display().to_string()).collect();
        bail!("modèle {self:?} introuvable (essayé : {})", tried.join(", "))
    }
}
