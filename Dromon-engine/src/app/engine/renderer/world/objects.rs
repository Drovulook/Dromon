//! Objets posés dans la scène (instances de meshes partagés).

use std::sync::Arc;

use crate::app::engine::renderer::render_resources::{MaterialObjectVertex, ObjectMesh, Transform};

/// Objet à matériaux par sommet (modèle d'objgen) : textures lues dans la table des
/// matériaux, pas de texture propre.
pub(crate) struct MaterialObject {
    pub mesh: Arc<ObjectMesh<MaterialObjectVertex>>,
    pub transform: Transform,
    /// Précipitations au point de pose (teinte d'humidité des matériaux), normalisées
    /// comme `precipitation()` côté shader.
    pub rain: f32,
}
