//! Sommet à matériaux mélangés, commun au terrain et aux objets générés (objgen).

use crate::app::engine::terrain_generation::{VOXEL_MATERIALS, Voxel};
use ash::vk;
use bytemuck::{Pod, Zeroable};
use glam::Vec3;
use std::mem::offset_of;

/// Canaux de matériau d'un sommet : 4 et non [`VOXEL_MATERIALS`] (3), car Vulkan ne
/// garantit les formats de sommet 8/16 bits qu'en 4 composantes.
const VERTEX_MATERIAL_CHANNELS: usize = 4;
/// Canal libre de `material_ids` (poids toujours nul) : rôle de couture du terrain,
/// 0 pour les objets.
pub const EXTRA_CHANNEL: usize = VOXEL_MATERIALS;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct MaterialVertex {
    /// Repère du mesh (monde pour le terrain, avant la déformation de la couture).
    pub pos: Vec3,
    pub normal: Vec3,
    /// `R16G16B16A16_UINT` : 3 IDs de matériau (indices dans la table GPU), puis le canal
    /// libre [`EXTRA_CHANNEL`].
    pub material_ids: [u16; VERTEX_MATERIAL_CHANNELS],
    /// Poids associés (`R8G8B8A8_UINT`, entiers : le shader les compacte tels quels),
    /// somme 255.
    pub weights: [u8; VERTEX_MATERIAL_CHANNELS],
}

impl MaterialVertex {
    /// Canal libre à 0 (= `SEAM_VERTEX_BODY` pour le terrain).
    pub fn new(pos: Vec3, normal: Vec3, voxel: Voxel) -> MaterialVertex {
        let mut material_ids = [0; VERTEX_MATERIAL_CHANNELS];
        let mut weights = [0; VERTEX_MATERIAL_CHANNELS];
        material_ids[..VOXEL_MATERIALS].copy_from_slice(&voxel.materials);
        weights[..VOXEL_MATERIALS].copy_from_slice(&voxel.weights);
        MaterialVertex {
            pos,
            normal,
            material_ids,
            weights,
        }
    }

    /// Remplace les matériaux par `material` seul (teintes de debug), sans toucher au
    /// canal libre.
    pub fn set_material(&mut self, material: u16) {
        let extra = self.material_ids[EXTRA_CHANNEL];
        *self = MaterialVertex::new(self.pos, self.normal, Voxel::solid(material));
        self.material_ids[EXTRA_CHANNEL] = extra;
    }

    pub fn get_binding_description() -> vk::VertexInputBindingDescription {
        vk::VertexInputBindingDescription {
            binding: 0,
            stride: std::mem::size_of::<MaterialVertex>() as u32,
            input_rate: vk::VertexInputRate::VERTEX,
        }
    }

    pub fn get_attribute_descriptions() -> [vk::VertexInputAttributeDescription; 4] {
        [
            vk::VertexInputAttributeDescription {
                binding: 0,
                location: 0,
                format: vk::Format::R32G32B32_SFLOAT,
                offset: offset_of!(MaterialVertex, pos) as u32,
            },
            vk::VertexInputAttributeDescription {
                binding: 0,
                location: 1,
                format: vk::Format::R32G32B32_SFLOAT,
                offset: offset_of!(MaterialVertex, normal) as u32,
            },
            vk::VertexInputAttributeDescription {
                binding: 0,
                location: 2,
                format: vk::Format::R16G16B16A16_UINT,
                offset: offset_of!(MaterialVertex, material_ids) as u32,
            },
            vk::VertexInputAttributeDescription {
                binding: 0,
                location: 3,
                format: vk::Format::R8G8B8A8_UINT,
                offset: offset_of!(MaterialVertex, weights) as u32,
            },
        ]
    }
}
