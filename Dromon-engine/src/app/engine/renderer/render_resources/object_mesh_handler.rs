use super::material_object_vertex::MaterialObjectVertex;
use crate::app::engine::renderer::buffer::Buffer;
use crate::app::engine::renderer::render_resources::object_mesh::ObjectMesh;
use crate::app::engine::renderer::render_resources::object_mesh::ObjectVertex;
use crate::app::engine::terrain_generation::VOXEL_MATERIALS;
use crate::app::{engine::rendering_context::RenderingContext, logger::Logger};
use crate::config::MaterialsConfig;
use anyhow::{Context, Result};
use ash::vk;
use glam::{Mat3, Mat4, Vec2, Vec3};
use gltf::accessor::{DataType, Dimensions};
use gltf::mesh::Semantic;
use serde::Deserialize;
use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

/// Matériaux d'un sommet tels que le shader les lit : IDs de la table, poids (somme 255).
type Channels = ([u16; 4], [u8; 4]);

/// Sommets lus d'une scène glTF.
pub enum LoadedVertices {
    /// glTF ordinaire (texture).
    Plain(Vec<ObjectVertex>),
    /// Au moins une primitive porte `_MATERIAL_SLOTS` et `_MATERIAL_WEIGHTS` (objgen).
    Materials(Vec<MaterialObjectVertex>),
}

/// Mesh prêt à envoyer au GPU, selon ses sommets.
pub enum LoadedMesh {
    Plain(ObjectMesh),
    Materials(ObjectMesh<MaterialObjectVertex>),
}

/// `extras` d'un mesh écrit par objgen. Champs inconnus ignorés (autres exporteurs).
#[derive(Deserialize, Default)]
struct MeshExtras {
    #[serde(default)]
    materials: Vec<String>,
}

/// Accumulé par `append_node` sur toute la scène : un élément par sommet dans chaque
/// tableau, dans le même ordre. Les sommets (`ObjectVertex` ou `MaterialObjectVertex`) ne
/// sont assemblés qu'à la fin.
#[derive(Default)]
struct SceneData {
    /// Repère du moteur (Z en haut).
    positions: Vec<Vec3>,
    normals: Vec<Vec3>,
    tex_coords: Vec<Vec2>,
    channels: Vec<Channels>,
    indices: Vec<u32>,
    /// Une primitive au moins porte des matériaux.
    has_materials: bool,
}

/// Noms de matériaux → IDs de la table ; inconnu → matériau de debug. Chaque
/// avertissement n'est émis qu'une fois par fichier.
struct MaterialResolver<'a> {
    config: &'a MaterialsConfig,
    logger: &'a Logger,
    path: &'a Path,
    warned: HashSet<String>,
}

impl MaterialResolver<'_> {
    fn id(&mut self, name: &str) -> u16 {
        match self.config.id_of(name) {
            Some(id) => id,
            None => {
                self.warn_once(&format!("matériau `{name}` absent de materials.ron (debug)"));
                self.debug()
            }
        }
    }

    fn debug(&self) -> u16 {
        self.config.debug_id()
    }

    fn info(&self, message: &str) {
        self.logger
            .info(&format!("{} : {message}", self.path.display()));
    }

    fn warn_once(&mut self, message: &str) {
        if self.warned.insert(message.to_owned()) {
            self.logger
                .warn(&format!("{} : {message}", self.path.display()));
        }
    }
}

/// Traitements appliqués à un glTF au chargement.
#[derive(Clone, Copy, Debug)]
pub struct MeshLoadOptions {
    /// Normales lissées (modèle exporté en flat shading).
    pub smooth: bool,
    /// Recentré et ramené à 2 unités de côté. `false` : unités et origine du fichier.
    pub normalize: bool,
}

pub struct ObjectMeshHandler {
    pub context: Arc<RenderingContext>,
    pub logger: Arc<Logger>,
}

impl ObjectMeshHandler {
    pub fn new(context: Arc<RenderingContext>, logger: Arc<Logger>) -> ObjectMeshHandler {
        ObjectMeshHandler { context, logger }
    }

    /// Mesh lu depuis un fichier glTF (chemin complet, cf. `ModelSource::resolve`).
    /// `materials` : table des noms de matériaux (modèles objgen).
    pub fn create_model(
        &self,
        model_path: &Path,
        options: MeshLoadOptions,
        materials: &MaterialsConfig,
    ) -> Result<LoadedMesh> {
        let (vertices, indices) = self.load_scene(model_path, options, materials)?;
        Ok(match vertices {
            LoadedVertices::Plain(v) => LoadedMesh::Plain(self.create_mesh_from_data(v, indices)?),
            LoadedVertices::Materials(v) => {
                LoadedMesh::Materials(self.create_mesh_from_data(v, indices)?)
            }
        })
    }

    /// Mesh depuis des données en mémoire. La copie vers le device reste à enregistrer
    /// (`initialize`).
    pub fn create_mesh_from_data<V: Copy>(
        &self,
        vertices: Vec<V>,
        indices: Vec<u32>,
    ) -> Result<ObjectMesh<V>> {
        let (vertex_staging_buffer, vertex_buffer) = Self::create_staging_and_device_buffer(
            self.context.clone(),
            vertices.as_slice(),
            vk::BufferUsageFlags::VERTEX_BUFFER,
        )?;

        let (index_staging_buffer, index_buffer) = Self::create_staging_and_device_buffer(
            self.context.clone(),
            indices.as_slice(),
            vk::BufferUsageFlags::INDEX_BUFFER,
        )?;
        Ok(ObjectMesh::new(
            self.context.clone(),
            vertices,
            vertex_staging_buffer,
            vertex_buffer,
            indices,
            index_staging_buffer,
            index_buffer,
        ))
    }

    /// Charge la scène glTF ENTIÈRE et la fusionne en une seule paire
    /// (vertices, indices). Sommets à matériaux si une primitive au moins en porte.
    pub fn load_scene(
        &self,
        full_path: &Path,
        options: MeshLoadOptions,
        materials: &MaterialsConfig,
    ) -> Result<(LoadedVertices, Vec<u32>)> {
        // On évite gltf::import() qui chargerait AUSSI toutes les images
        // référencées par le .gltf.
        let gltf = gltf::Gltf::open(full_path)
            .with_context(|| format!("ouverture glTF {}", full_path.display()))?;
        let base = full_path.parent();
        let buffers = gltf::import_buffers(&gltf.document, base, gltf.blob)
            .context("chargement des buffers (scene.bin)")?;
        let document = gltf.document;

        let mut data = SceneData::default();
        let mut resolver = MaterialResolver {
            config: materials,
            logger: &self.logger,
            path: full_path,
            warned: HashSet::new(),
        };

        // glTF est Y-up par convention ; notre moteur est Z-up (caméra up = +Z).
        let y_up_to_z_up = Mat4::from_rotation_x(std::f32::consts::FRAC_PI_2);

        let scene = document
            .scenes()
            .next()
            .context("le glTF n'a aucune scène")?;
        for node in scene.nodes() {
            Self::append_node(node, y_up_to_z_up, &buffers, &mut data, &mut resolver);
        }

        // Lissage optionnel : le modèle est exporté en flat shading (une normale
        // par facette, vertices dupliqués aux coutures). On recalcule des normales
        // LISSES en moyennant celles qui partagent une même position.
        if options.smooth {
            Self::smooth_normals(&data.positions, &mut data.normals);
        }

        if options.normalize {
            Self::normalize(&mut data.positions);
        }

        let attributes = data.positions.iter().zip(&data.normals);
        let vertices = if data.has_materials {
            LoadedVertices::Materials(
                attributes
                    .zip(&data.channels)
                    .map(|((&pos, &normal), &(material_ids, weights))| MaterialObjectVertex {
                        pos,
                        normal,
                        material_ids,
                        weights,
                    })
                    .collect(),
            )
        } else {
            LoadedVertices::Plain(
                attributes
                    .zip(&data.tex_coords)
                    .map(|((&pos, &normal), &tex_coord)| ObjectVertex {
                        pos,
                        color: Vec3::ONE,
                        texCoord: tex_coord,
                        normal,
                    })
                    .collect(),
            )
        };
        Ok((vertices, data.indices))
    }

    /// Parcourt récursivement un node et ses enfants en accumulant la transformation.
    /// `parent` est la matrice monde du parent ; `world = parent * locale`.
    fn append_node(
        node: gltf::Node,
        parent: Mat4,
        buffers: &[gltf::buffer::Data],
        data: &mut SceneData,
        resolver: &mut MaterialResolver,
    ) {
        // transform().matrix() renvoie la matrice locale en column-major,
        // exactement le layout attendu par glam.
        let local = Mat4::from_cols_array_2d(&node.transform().matrix());
        let world = parent * local;

        if let Some(mesh) = node.mesh() {
            // Emplacement → ID de la table, pour toutes les primitives du mesh.
            let extras: MeshExtras = mesh
                .extras()
                .as_ref()
                .and_then(|raw| serde_json::from_str(raw.get()).ok())
                .unwrap_or_default();
            let slot_ids: Vec<u16> = extras.materials.iter().map(|n| resolver.id(n)).collect();
            if !slot_ids.is_empty() {
                let pairs: Vec<String> = (extras.materials.iter().zip(&slot_ids))
                    .map(|(name, id)| format!("{name} → {id}"))
                    .collect();
                resolver.info(&format!("matériaux {}", pairs.join(", ")));
            }

            for primitive in mesh.primitives() {
                let reader = primitive.reader(|buffer| Some(&buffers[buffer.index()]));

                let Some(positions) = reader.read_positions() else {
                    continue; // primitive sans géométrie : on ignore
                };
                let positions: Vec<[f32; 3]> = positions.collect();

                // Les UV peuvent manquer sur certaines primitives : on retombe sur (0,0).
                let tex_coords: Vec<[f32; 2]> = reader
                    .read_tex_coords(0)
                    .map(|tc| tc.into_f32().collect())
                    .unwrap_or_default();

                // Normales par vertex (attribut NORMAL du .bin). Peut manquer sur
                // certaines primitives : on retombe alors sur +Z (faute de mieux).
                let normals: Vec<[f32; 3]> = reader
                    .read_normals()
                    .map(|n| n.collect())
                    .unwrap_or_default();

                // Une normale ne se transforme pas comme un point : il faut la
                // matrice normale = inverse-transposée de la partie 3x3 de world.
                let normal_matrix = Mat3::from_mat4(world).inverse().transpose();

                // base = nombre de vertices déjà accumulés. Les indices de CETTE
                // primitive sont relatifs à ses propres vertices : on les décale
                let base = data.positions.len() as u32;

                for (i, pos) in positions.iter().enumerate() {
                    // transform_point3 applique rotation + échelle + translation.
                    data.positions.push(world.transform_point3(Vec3::from(*pos)));
                    let uv = tex_coords.get(i).copied().unwrap_or([0.0, 0.0]);
                    data.tex_coords.push(Vec2::from(uv));
                    let normal = normals.get(i).copied().unwrap_or([0.0, 0.0, 1.0]);
                    // On renormalise : la matrice normale ne préserve pas la longueur.
                    data.normals.push((normal_matrix * Vec3::from(normal)).normalize());
                }

                // Sans matériaux : debug, visible si d'autres primitives en ont.
                match Self::read_materials(&primitive, buffers, &slot_ids, resolver, positions.len()) {
                    Some(channels) => {
                        data.has_materials = true;
                        data.channels.extend(channels);
                    }
                    None => {
                        let debug = ([resolver.debug(), 0, 0, 0], [255, 0, 0, 0]);
                        data.channels.extend(std::iter::repeat_n(debug, positions.len()));
                    }
                }

                match reader.read_indices() {
                    Some(read) => {
                        for idx in read.into_u32() {
                            data.indices.push(base + idx);
                        }
                    }
                    // Primitive non indexée : les vertices se suivent en triangles.
                    None => {
                        for i in 0..positions.len() as u32 {
                            data.indices.push(base + i);
                        }
                    }
                }
            }
        }

        for child in node.children() {
            Self::append_node(child, world, buffers, data, resolver);
        }
    }

    /// Matériaux par sommet si la primitive porte `_MATERIAL_SLOTS` et `_MATERIAL_WEIGHTS`
    /// (objgen) ; `None` sinon. `slot_ids` : emplacement → ID (noms du mesh) ; emplacement
    /// hors liste → debug. Quatrième canal ignoré, laissé à 0.
    fn read_materials(
        primitive: &gltf::mesh::Primitive,
        buffers: &[gltf::buffer::Data],
        slot_ids: &[u16],
        resolver: &mut MaterialResolver,
        count: usize,
    ) -> Option<Vec<Channels>> {
        let slots = Self::read_u8x4(primitive, "MATERIAL_SLOTS", buffers, resolver)?;
        let weights = Self::read_u8x4(primitive, "MATERIAL_WEIGHTS", buffers, resolver)?;
        if slots.len() != count || weights.len() != count {
            resolver.warn_once("attributs de matériaux : nombre de sommets incohérent, ignorés");
            return None;
        }
        let channels = slots
            .iter()
            .zip(&weights)
            .map(|(slot, weight)| {
                let (mut ids, mut ws) = ([0u16; 4], [0u8; 4]);
                for ch in 0..VOXEL_MATERIALS {
                    if weight[ch] == 0 {
                        continue;
                    }
                    ids[ch] = match slot_ids.get(slot[ch] as usize) {
                        Some(&id) => id,
                        None => {
                            resolver.warn_once("emplacement de matériau hors de extras.materials (debug)");
                            resolver.debug()
                        }
                    };
                    ws[ch] = weight[ch];
                }
                (ids, ws)
            })
            .collect();
        Some(channels)
    }

    /// Attribut `_<name>` en VEC4 `u8`. Absent → `None` ; autre format → `None` et
    /// avertissement (l'itérateur lirait les octets sans vérifier).
    fn read_u8x4(
        primitive: &gltf::mesh::Primitive,
        name: &str,
        buffers: &[gltf::buffer::Data],
        resolver: &mut MaterialResolver,
    ) -> Option<Vec<[u8; 4]>> {
        // La crate retire le `_` du nom (`Semantic::Extras`).
        let accessor = primitive.get(&Semantic::Extras(name.to_owned()))?;
        if accessor.data_type() != DataType::U8 || accessor.dimensions() != Dimensions::Vec4 {
            resolver.warn_once(&format!("_{name} : VEC4 u8 attendu, ignoré"));
            return None;
        }
        let values = gltf::accessor::Iter::<[u8; 4]>::new(accessor, |buffer| {
            buffers.get(buffer.index()).map(|data| &data[..])
        })?;
        Some(values.collect())
    }

    /// `normals[i]` ← moyenne des normales des sommets à la même position que `i`.
    fn smooth_normals(positions: &[Vec3], normals: &mut [Vec3]) {
        use std::collections::HashMap;

        const QUANT: f32 = 1.0e4;
        let key = |p: Vec3| -> [i32; 3] {
            [
                (p.x * QUANT).round() as i32,
                (p.y * QUANT).round() as i32,
                (p.z * QUANT).round() as i32,
            ]
        };

        // Somme des normales par position partagée.
        let mut sums: HashMap<[i32; 3], Vec3> = HashMap::new();
        for (&p, &n) in positions.iter().zip(normals.iter()) {
            *sums.entry(key(p)).or_insert(Vec3::ZERO) += n;
        }

        // Réassigne à chaque vertex la normale moyenne (renormalisée) de sa
        // position.
        for (&p, n) in positions.iter().zip(normals.iter_mut()) {
            if let Some(&sum) = sums.get(&key(p)) {
                *n = sum.normalize_or_zero();
            }
        }
    }

    /// Recentre le maillage sur l'origine et le met à l'échelle pour que sa plus
    /// grande dimension fasse ~2 unités. Modifie les positions en place.
    fn normalize(positions: &mut [Vec3]) {
        if positions.is_empty() {
            return;
        }

        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        for &p in positions.iter() {
            min = min.min(p);
            max = max.max(p);
        }

        let center = (min + max) * 0.5;
        let extent = max - min;
        let largest = extent.x.max(extent.y).max(extent.z);
        let scale = if largest > 0.0 { 2.0 / largest } else { 1.0 };

        for p in positions.iter_mut() {
            *p = (*p - center) * scale;
        }
    }

    pub fn create_staging_and_device_buffer<T: Copy>(
        context: Arc<RenderingContext>,
        data: &[T],
        role: vk::BufferUsageFlags,
    ) -> Result<(Buffer, Buffer)> {
        let staging_buffer = Buffer::new(
            context.clone(),
            std::mem::size_of_val(data) as u64,
            vk::BufferUsageFlags::TRANSFER_SRC,
            vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
        )?;

        staging_buffer.upload(data)?;

        let device_buffer = Buffer::new(
            context.clone(),
            std::mem::size_of_val(data) as u64,
            vk::BufferUsageFlags::TRANSFER_DST | role,
            vk::MemoryPropertyFlags::DEVICE_LOCAL,
        )?;

        Ok((staging_buffer, device_buffer))
    }

    pub fn initialize<V>(&self, mesh: &ObjectMesh<V>, command_buffer: &vk::CommandBuffer) {
        unsafe {
            self.context.device.cmd_copy_buffer(
                *command_buffer,
                mesh.vertex_staging_buffer.buffer,
                mesh.vertex_buffer.buffer,
                &[vk::BufferCopy {
                    src_offset: 0,
                    dst_offset: 0,
                    size: std::mem::size_of_val(mesh.vertices.as_slice()) as u64,
                }],
            );

            self.context.device.cmd_copy_buffer(
                *command_buffer,
                mesh.index_staging_buffer.buffer,
                mesh.index_buffer.buffer,
                &[vk::BufferCopy {
                    src_offset: 0,
                    dst_offset: 0,
                    size: std::mem::size_of_val(mesh.indices.as_slice()) as u64,
                }],
            );
        }
    }
}
