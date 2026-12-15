use anyhow::{Context, Result};
use dromon_engine::config::{MaterialsConfig, ModelSource};
use dromon_engine::{MeshLoadOptions, RenderObject, Scene, Timer, Transform, World};

// `res/models/<nom>/scene.gltf`.
const MODEL: &str = "dromon_ship";
// Relatif au `res/` de cette app.
const TEXTURE_PATH: &str = "models/dromon_ship/DefaultMaterial_baseColor.png";

/// Bac à sable de visualisation de modèles. Implémente `Scene` : le moteur appelle
/// `setup` une fois (chargement + placement des objets) puis `update` à chaque frame.
struct ModelSandbox;

impl Scene for ModelSandbox {
    fn setup(&mut self, world: &mut World) -> Result<()> {
        let rrm = &mut world.rrm;
        rrm.add_texture("texture1".to_string(), TEXTURE_PATH.to_string())?;
        rrm.add_texture("texture2".to_string(), TEXTURE_PATH.to_string())?;
        let model = ModelSource::Files(MODEL.to_string());
        let options = MeshLoadOptions {
            smooth: true,
            normalize: true,
        };
        // Modèle sans matériaux par sommet : table vide.
        let materials = MaterialsConfig::default();
        rrm.add_mesh("mesh1".to_string(), &model, options, &materials)?;
        rrm.add_mesh("mesh2".to_string(), &model, options, &materials)?;

        let render_objects = vec![
            RenderObject::new(
                rrm.get_mesh("mesh1")
                    .context("mesh \"mesh1\" introuvable")?,
                rrm.get_texture("texture1")
                    .context("texture \"texture1\" introuvable")?,
                Transform {
                    translation: glam::Vec3::new(0.0, 1.0, 0.0),
                    rotation: glam::Vec3::new(0.0, 1.0, 0.0),
                    scale: glam::Vec3::new(50.0, 50.0, 50.0),
                },
            ),
            RenderObject::new(
                rrm.get_mesh("mesh2")
                    .context("mesh \"mesh2\" introuvable")?,
                rrm.get_texture("texture2")
                    .context("texture \"texture2\" introuvable")?,
                Transform {
                    translation: glam::Vec3::new(0.0, -1.0, 0.0),
                    ..Default::default()
                },
            ),
        ];

        world.render_objects = render_objects;

        world.camera.position = glam::Vec3::new(-6.0, -6.0, 4.0);
        world.camera.look_at(glam::Vec3::ZERO);

        Ok(())
    }

    fn update(&mut self, world: &mut World, timer: &Timer) {
        for render_object in &mut world.render_objects {
            render_object.transform.rotation.z += timer.delta_secs();
        }
    }
}

fn main() -> Result<()> {
    dromon_engine::run(ModelSandbox, dromon_engine::app_dirs!())
}
