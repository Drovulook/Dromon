//! Fonctions du `Renderer` déclenchées par une commande (cf. `engine/commands.rs`).

use super::assets_gen::{objgen, texgen};
use super::Renderer;
use super::screenshot::ScreenshotRequest;
use crate::config::MaterialsConfig;
use anyhow::Result;
use serde_json::Value;

impl Renderer {
    /// Capture de l'image d'une prochaine frame (cf. [`super::Screenshots`]).
    pub(crate) fn request_screenshot(&mut self, request: ScreenshotRequest) {
        if self.swapchain.capture_supported {
            self.screenshots.request(request);
        } else {
            (request.done)(Err(anyhow::anyhow!(
                "capture impossible : la surface refuse TRANSFER_SRC"
            )));
        }
    }

    /// Textures d'une recette texgen (cf. [`texgen::run`]). Bloquant : gèle la frame.
    pub(crate) fn texgen(&self, recipe: &str, size: u32, seed: u32) -> Result<Value> {
        texgen::run(&self.context, recipe, size, seed)
    }

    /// Modèle 3D d'une recette objgen (cf. [`objgen::run`]). Bloquant : gèle la frame.
    pub(crate) fn objgen(
        &self,
        recipe: &str,
        res: u32,
        seed: u32,
        materials: &MaterialsConfig,
    ) -> Result<Value> {
        objgen::run(&self.context, recipe, res, seed, materials)
    }
}
