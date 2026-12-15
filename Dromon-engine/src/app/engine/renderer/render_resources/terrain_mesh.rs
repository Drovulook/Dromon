use crate::app::engine::renderer::gpu_memory::arena::ArenaSlice;
use crate::app::engine::renderer::gpu_memory::staging_ring::StagingRing;
use crate::app::engine::renderer::world::terrain::arenas::TerrainArenas;
use super::material_vertex::{EXTRA_CHANNEL, MaterialVertex};
use crate::app::engine::rendering_context::RenderingContext;
use crate::profile;
use anyhow::Result;
use ash::vk;
use std::ops::Range;
use std::sync::Arc;

// Rôle d'un sommet dans la couture, dans le canal libre de `MaterialVertex::material_ids`.
// Toujours posé explicitement (`with_seam_role`). ⚠ Synchronisés avec `lib/chunk_seam.slang`.
/// Surface MC : comprimée près d'une face à dalle.
pub const SEAM_VERTEX_BODY: u16 = 0;
/// Jamais déplacé : dalle côté voisin, fond et parois.
pub const SEAM_VERTEX_FIXED: u16 = 1;
/// Dalle côté chunk : `+ i` pour la face d'index `i` dans `Face::ALL`.
pub const SEAM_VERTEX_SLAB_HIGH: u16 = 2;

/// Couture du terrain : rôle dans le canal libre (cf. [`EXTRA_CHANNEL`]).
impl MaterialVertex {
    pub fn with_seam_role(mut self, role: u16) -> MaterialVertex {
        self.material_ids[EXTRA_CHANNEL] = role;
        self
    }
}

/// Géométrie d'un chunk **côté CPU**, telle que la produit le mailleur.
///
/// Toujours manipulée derrière un `Arc` : le même bloc est référencé à la fois par le
/// [`TerrainMesh`] affiché et par le cache multi-LOD, sans être dupliqué. Un chunk
/// re-maillé puis revisité ne repaie donc que l'upload GPU (~50 µs), pas le maillage
/// (2–10 ms).
pub struct MeshData {
    pub vertices: Vec<MaterialVertex>,
    /// Le corps du chunk (surface, fond, parois), puis les dalles, à la suite.
    pub indices: Vec<u32>,
    /// Plage d'`indices` de la dalle de chaque face, dans l'ordre de `Face::ALL`.
    pub slabs: [Range<u32>; 4],
}

impl MeshData {
    /// Nombre d'index du corps : tout ce qui précède la première dalle.
    pub fn body_index_count(&self) -> u32 {
        self.slabs[0].start
    }

    /// Chunk sans géométrie (entièrement plein ou entièrement vide). Vulkan interdit les
    /// buffers de taille 0 : ces chunks n'ont pas de [`TerrainMesh`] du tout.
    pub fn is_empty(&self) -> bool {
        self.vertices.is_empty() || self.indices.is_empty()
    }

    /// Empreinte RAM approximative, pour le budget du cache. La **capacité** et non la
    /// longueur : c'est ce qui est réellement alloué.
    pub fn byte_size(&self) -> usize {
        self.vertices.capacity() * size_of::<MaterialVertex>()
            + self.indices.capacity() * size_of::<u32>()
    }
}

/// Faute de place, un mesh n'a pas pu être construit ; rien n'est réservé.
pub enum NoRoom {
    /// Une arène est pleine : à signaler, il faut l'agrandir.
    Arena,
    /// Budget d'envoi de la frame atteint : normal, à retenter à la frame suivante.
    Staging,
}

/// Les index suivent les sommets dans le ring, à un offset aligné (cf. `StagingRing`).
const STAGING_INDEX_ALIGN: u64 = 16;

/// Le mesh d'un chunk de terrain, côté GPU : deux tranches des arènes du terrain. Ses
/// données transitent par le ring de staging le temps d'une copie.
///
/// Pas de `Drop` : les tranches se rendent par [`TerrainMesh::release`], qui a accès
/// aux arènes. Un mesh simplement droppé laisse ses tranches occupées.
pub struct TerrainMesh {
    context: Arc<RenderingContext>,
    /// Géométrie source, partagée avec le cache multi-LOD.
    pub data: Arc<MeshData>,
    vertices: ArenaSlice,
    indices: ArenaSlice,
    /// Position des sommets dans le ring, valable jusqu'à [`TerrainMesh::record_upload`]
    /// de la même frame.
    staging_offset: u64,
}

impl TerrainMesh {
    /// Réserve les tranches et copie les données dans le ring de staging. La copie vers
    /// les arènes s'enregistre **dans la même frame** via [`TerrainMesh::record_upload`] :
    /// la zone du ring est recyclée quelques frames plus tard.
    pub fn new(
        context: Arc<RenderingContext>,
        data: Arc<MeshData>,
        arenas: &mut TerrainArenas,
        ring: &mut StagingRing,
    ) -> Result<Result<TerrainMesh, NoRoom>> {
        profile!();
        // Arènes d'abord : leurs tranches se rendent aussitôt, pas une réservation du ring.
        let Some(vertices) = arenas.vertices.allocate(data.vertices.len() as u32) else {
            return Ok(Err(NoRoom::Arena));
        };
        let Some(indices) = arenas.indices.allocate(data.indices.len() as u32) else {
            arenas.vertices.free(vertices);
            return Ok(Err(NoRoom::Arena));
        };
        let index_start = Self::staging_index_start(&data);
        let index_bytes = std::mem::size_of_val(data.indices.as_slice()) as u64;
        let Some(staging_offset) = ring.allocate(index_start + index_bytes) else {
            arenas.vertices.free(vertices);
            arenas.indices.free(indices);
            return Ok(Err(NoRoom::Staging));
        };
        ring.write(staging_offset, &data.vertices)?;
        ring.write(staging_offset + index_start, &data.indices)?;

        Ok(Ok(TerrainMesh {
            context,
            data,
            vertices,
            indices,
            staging_offset,
        }))
    }

    /// Début des index dans la réservation du ring, après les sommets.
    fn staging_index_start(data: &MeshData) -> u64 {
        (std::mem::size_of_val(data.vertices.as_slice()) as u64)
            .next_multiple_of(STAGING_INDEX_ALIGN)
    }

    /// Rend les tranches aux arènes. ⚠ Aucune frame en vol ne doit plus les lire
    /// (cf. `Graveyard`).
    pub fn release(self, arenas: &mut TerrainArenas) {
        arenas.vertices.free(self.vertices);
        arenas.indices.free(self.indices);
    }

    /// Draw du corps du chunk, placé en tête de ses index.
    pub fn body_draw(&self) -> vk::DrawIndexedIndirectCommand {
        self.draw(0..self.data.body_index_count())
    }

    /// Draw de la dalle de la face d'index `face` dans `Face::ALL`.
    pub fn slab_draw(&self, face: usize) -> vk::DrawIndexedIndirectCommand {
        self.draw(self.data.slabs[face].clone())
    }

    /// `indices` : plage relative au chunk. `vertex_offset` est ajouté à chaque index
    /// lu : les index du mailleur, relatifs au chunk, restent valides dans l'arène.
    fn draw(&self, indices: Range<u32>) -> vk::DrawIndexedIndirectCommand {
        vk::DrawIndexedIndirectCommand {
            index_count: indices.end - indices.start,
            instance_count: 1,
            first_index: self.indices.first + indices.start,
            vertex_offset: self.vertices.first as i32,
            first_instance: 0,
        }
    }

    /// Enregistre la copie ring → arènes, **dans la frame qui a construit le mesh**.
    /// L'appelant pose derrière une barrière `TRANSFER_WRITE → VERTEX_ATTRIBUTE_READ |
    /// INDEX_READ` (cf. `Terrain::record_uploads`).
    pub fn record_upload(
        &self,
        command_buffer: &vk::CommandBuffer,
        arenas: &TerrainArenas,
        ring: &StagingRing,
    ) {
        let copies = [
            (
                self.staging_offset,
                &arenas.vertices,
                &self.vertices,
                std::mem::size_of_val(self.data.vertices.as_slice()),
            ),
            (
                self.staging_offset + Self::staging_index_start(&self.data),
                &arenas.indices,
                &self.indices,
                std::mem::size_of_val(self.data.indices.as_slice()),
            ),
        ];
        for (src_offset, arena, slice, size) in copies {
            unsafe {
                self.context.device.cmd_copy_buffer(
                    *command_buffer,
                    ring.buffer(),
                    arena.buffer(),
                    &[vk::BufferCopy {
                        src_offset,
                        dst_offset: arena.byte_offset(slice),
                        size: size as u64,
                    }],
                );
            }
        }
    }
}
