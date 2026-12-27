//! Sommet du terrain, compacté : 28 octets, attributs de morphing compris.

use crate::app::engine::terrain_generation::Voxel;
use ash::vk;
use bytemuck::{Pod, Zeroable};
use glam::{Vec2, Vec2Swizzles, Vec3};
use std::mem::offset_of;

/// ⚠ Disposition partagée avec les shaders (entrées de `terrain.slang`, puis le mailleur
/// GPU, qui écrira ces sommets). Côté Slang, `pos` devra être trois `float` : un `float3`
/// s'aligne sur 16 octets en std430 et porterait le sommet à 32.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct TerrainVertex {
    /// Repère monde, avant la déformation de la couture.
    pub pos: Vec3,
    /// Normale octaédrique (cf. [`encode_octahedral`]).
    normal: [i16; 2],
    /// Indices dans la table des matériaux. 8 bits suffisent : `MAX_MATERIALS` < 256.
    material_ids: [u8; 3],
    /// Rôle dans la couture (`SEAM_VERTEX_*`), lu avec `material_ids`.
    seam_role: u8,
    /// Poids des deux premiers matériaux. Le troisième s'en déduit, la somme valant
    /// toujours 255 : `255 − w0 − w1`.
    weights: [u8; 2],
    /// Morphing (pas encore lu, à zéro) : décalage vers la surface du LOD suivant, en
    /// voxels, bits d'un `f16`.
    morph_offset: u16,
    /// Morphing (pas encore lu, à zéro) : normale de cette surface, octaédrique.
    morph_normal: [i16; 2],
}

// Un champ ajouté ou élargi changerait la taille sans erreur côté shader.
const _: () = assert!(size_of::<TerrainVertex>() == 28);

impl TerrainVertex {
    /// Rôle de couture à 0 (`SEAM_VERTEX_BODY`), morphing à zéro. `normal` : unitaire.
    pub fn new(pos: Vec3, normal: Vec3, voxel: Voxel) -> TerrainVertex {
        // L'air (poids tous nuls) casserait la déduction du troisième poids : aucun
        // sommet n'en porte, une surface borde toujours de la matière.
        debug_assert_eq!(
            voxel.weights.iter().map(|&w| w as u32).sum::<u32>(),
            255,
            "poids de matériaux de somme ≠ 255"
        );
        debug_assert!(
            voxel.materials.iter().all(|&id| id <= u8::MAX as u16),
            "ID de matériau sur plus de 8 bits"
        );
        TerrainVertex {
            pos,
            normal: encode_octahedral(normal),
            material_ids: voxel.materials.map(|id| id as u8),
            seam_role: 0,
            weights: [voxel.weights[0], voxel.weights[1]],
            morph_offset: 0,
            morph_normal: [0; 2],
        }
    }

    pub fn with_seam_role(mut self, role: u8) -> TerrainVertex {
        self.seam_role = role;
        self
    }

    /// Remplace les matériaux par `material` seul (teintes de debug).
    pub fn set_material(&mut self, material: u16) {
        let voxel = Voxel::solid(material);
        self.material_ids = voxel.materials.map(|id| id as u8);
        self.weights = [voxel.weights[0], voxel.weights[1]];
    }

    pub fn get_binding_description() -> vk::VertexInputBindingDescription {
        vk::VertexInputBindingDescription {
            binding: 0,
            stride: size_of::<TerrainVertex>() as u32,
            input_rate: vk::VertexInputRate::VERTEX,
        }
    }

    /// Locations 0 à 3 ; la couture par instance (`ChunkSeam`) prend la suite. Les champs
    /// de morphing ne sont pas déclarés tant qu'aucun shader ne les lit.
    pub fn get_attribute_descriptions() -> [vk::VertexInputAttributeDescription; 4] {
        [
            vk::VertexInputAttributeDescription {
                binding: 0,
                location: 0,
                format: vk::Format::R32G32B32_SFLOAT,
                offset: offset_of!(TerrainVertex, pos) as u32,
            },
            // Les deux moitiés en un mot brut, et non `R16G16_SNORM` : le vertex shader le
            // recopie tel quel, le fragment le décode (moins de mémoire d'attributs).
            vk::VertexInputAttributeDescription {
                binding: 0,
                location: 1,
                format: vk::Format::R32_UINT,
                offset: offset_of!(TerrainVertex, normal) as u32,
            },
            // Un mot brut là aussi : IDs dans les 24 bits de poids faible, `seam_role` (l'octet
            // qui suit) au-dessus.
            vk::VertexInputAttributeDescription {
                binding: 0,
                location: 2,
                format: vk::Format::R32_UINT,
                offset: offset_of!(TerrainVertex, material_ids) as u32,
            },
            vk::VertexInputAttributeDescription {
                binding: 0,
                location: 3,
                format: vk::Format::R8G8_UINT,
                offset: offset_of!(TerrainVertex, weights) as u32,
            },
        ]
    }
}

/// Direction unitaire → 2 × 16 bits signés normalisés (SNORM).
///
/// La sphère est projetée sur l'octaèdre `|x| + |y| + |z| = 1`. Vu de dessus, sa moitié
/// haute remplit le losange `|x| + |y| ≤ 1` ; la moitié basse est rabattue dans les quatre
/// coins restants du carré `[-1, 1]²`. `z` se retrouve au décodage : `1 − |x| − |y|`.
fn encode_octahedral(direction: Vec3) -> [i16; 2] {
    let on_octahedron = direction / direction.abs().element_sum();
    let mut square = on_octahedron.truncate();
    if on_octahedron.z < 0.0 {
        // Rabat : symétrie par rapport au côté du losange, d'où l'échange de x et y.
        // `signum` de Rust vaut ±1 même en 0, ce qu'il faut ici.
        square = (Vec2::ONE - square.yx().abs()) * square.signum();
    }
    (square * i16::MAX as f32).round().to_array().map(|c| c as i16)
}
