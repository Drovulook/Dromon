//! **Fichiers de configuration** du moteur (RON) : chargement, validation, écriture.
//!
//! Un fichier = une struct qui implémente [`ConfigFile`]. Ce module ne contient que des
//! données : les systèmes (terrain, rendu…) lisent ces structs, jamais l'inverse.
//!
//! Chaque struct porte `#[serde(default, deny_unknown_fields)]` :
//! - `default` : un champ absent prend sa valeur par défaut → les anciens fichiers se
//!   chargent encore après l'ajout d'un paramètre ;
//! - `deny_unknown_fields` : un champ inconnu est une **erreur** → une faute de frappe
//!   ne retombe pas silencieusement sur la valeur par défaut.

mod debug;
mod environment;
mod material_rules;
mod material_textures;
mod materials;
mod models;
mod render;
mod utils;
mod world_gen;

pub use debug::{DebugConfig, LookdevParams, MeshDebug};
pub use environment::{
    AtmosphereParams, ClockParams, DayNightParams, EnvironmentConfig, SkyKeyframe, StarsParams,
    SunDisk, WaterParams, WaveParams,
};
pub use material_rules::{
    ClimateEdge, CoastMoisture, DirtPatchParams, MaterialNoiseParams, MaterialRulesConfig,
    NoiseLayer, OutcropParams, ShoreParams, SlopeAngle, SlopeParams, SnowDryness, StrataParams,
};
pub use material_textures::MaterialTexturesConfig;
pub use materials::{
    HumidityTint, MaterialDef, MaterialsConfig, TEXTURE_AO, TEXTURE_COLOR, TEXTURE_HEIGHT,
    TEXTURE_MAPS, TEXTURE_NORMAL, TextureSource, generated_texture_dir, has_all_maps,
    material_texture_dir,
};
pub use models::{
    MODEL_FILE, MODEL_INFO_FILE, ModelSource, available_models, generated_model_dir, model_dir,
};
pub use utils::is_valid_asset_name;
pub use render::{
    Anisotropy, CameraParams, DisplayMode, LodParams, PresentMode, RenderConfig, ShadowConfig,
    ShadowSettings, TerrainRenderParams, TextureParams, TonemapParams, WaterRenderParams,
};
pub use world_gen::{
    BaseNoise, ClimateParams, CoastProfile, ContinentParams, HeightParams, HillsCoastParams,
    MAX_COAST_POINTS, MountainParams,
    OctaveNoise, WorldDetailConfig, WorldGenConfig, WorldMacroConfig, WorldShape,
};

use crate::AppDirs;
use anyhow::{Context, Result};
use serde::{Serialize, de::DeserializeOwned};
use std::path::{Path, PathBuf};

/// Configs lues par le **moteur** au démarrage, avant la création du renderer
/// (`render.ron`, `environment.ron`, `debug.ron`, `materials.ron`,
/// `material_rules.ron`, `material_textures.ron`). Les configs propres à une scène (ex. [`WorldGenConfig`]) sont
/// chargées par la scène.
#[derive(Clone, Debug)]
pub(crate) struct EngineConfig {
    pub render: RenderConfig,
    pub environment: EnvironmentConfig,
    pub debug: DebugConfig,
    /// Lue par la génération (IDs) et par le rendu (table GPU).
    pub materials: MaterialsConfig,
    /// Lue par la génération (règles de placement) et par le rendu (humidité côtière).
    pub material_rules: MaterialRulesConfig,
    /// Rendu des textures du terrain (shader).
    pub material_textures: MaterialTexturesConfig,
}

impl EngineConfig {
    pub fn load() -> Result<EngineConfig> {
        Ok(EngineConfig {
            render: RenderConfig::load()?,
            environment: EnvironmentConfig::load()?,
            debug: DebugConfig::load()?,
            materials: MaterialsConfig::load()?,
            material_rules: MaterialRulesConfig::load()?,
            material_textures: MaterialTexturesConfig::load()?,
        })
    }
}

/// Une struct sérialisée dans son propre fichier RON du dossier `config/` de l'app.
pub trait ConfigFile: Serialize + DeserializeOwned {
    /// Nom du fichier dans `config/` (ex. `"render.ron"`).
    const FILE_NAME: &'static str;

    /// Rejette les valeurs qui casseraient le moteur (pas les réglages discutables).
    fn validate(&self) -> Result<()> {
        Ok(())
    }

    /// Chemin par défaut du fichier.
    fn default_path() -> PathBuf {
        AppDirs::get().config().join(Self::FILE_NAME)
    }

    /// Charge et valide le fichier par défaut.
    fn load() -> Result<Self> {
        Self::load_from(Self::default_path())
    }

    /// Charge et valide un fichier quelconque.
    fn load_from(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("lecture de {}", path.display()))?;
        let config: Self =
            ron::from_str(&text).with_context(|| format!("{} invalide", path.display()))?;
        config
            .validate()
            .with_context(|| format!("{} invalide", path.display()))?;
        Ok(config)
    }

    /// Écrit la config en RON indenté. ⚠ Les commentaires d'un fichier existant sont
    /// perdus : à réserver aux fichiers générés (valeurs par défaut, export).
    fn save_to(&self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        let text = ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default())
            .context("sérialisation RON")?;
        std::fs::write(path, text).with_context(|| format!("écriture de {}", path.display()))
    }
}
