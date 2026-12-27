//! Sommet à matériaux mélangés des objets générés (objgen).

use ash::vk;
use bytemuck::{Pod, Zeroable};
use glam::Vec3;
use std::mem::offset_of;

/// Canaux de matériau : 4 et non `VOXEL_MATERIALS` (3), car Vulkan ne garantit pas les
/// formats de sommet 8/16 bits à 3 composantes. Le quatrième reste à zéro.
const VERTEX_MATERIAL_CHANNELS: usize = 4;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct MaterialObjectVertex {
    /// Repère de l'objet.
    pub pos: Vec3,
    pub normal: Vec3,
    /// `R16G16B16A16_UINT` : IDs de matériau (indices dans la table GPU).
    pub material_ids: [u16; VERTEX_MATERIAL_CHANNELS],
    /// Poids associés (`R8G8B8A8_UINT`, entiers : le shader les compacte tels quels),
    /// somme 255.
    pub weights: [u8; VERTEX_MATERIAL_CHANNELS],
}

impl MaterialObjectVertex {
    pub fn get_binding_description() -> vk::VertexInputBindingDescription {
        vk::VertexInputBindingDescription {
            binding: 0,
            stride: std::mem::size_of::<MaterialObjectVertex>() as u32,
            input_rate: vk::VertexInputRate::VERTEX,
        }
    }

    pub fn get_attribute_descriptions() -> [vk::VertexInputAttributeDescription; 4] {
        [
            vk::VertexInputAttributeDescription {
                binding: 0,
                location: 0,
                format: vk::Format::R32G32B32_SFLOAT,
                offset: offset_of!(MaterialObjectVertex, pos) as u32,
            },
            vk::VertexInputAttributeDescription {
                binding: 0,
                location: 1,
                format: vk::Format::R32G32B32_SFLOAT,
                offset: offset_of!(MaterialObjectVertex, normal) as u32,
            },
            vk::VertexInputAttributeDescription {
                binding: 0,
                location: 2,
                format: vk::Format::R16G16B16A16_UINT,
                offset: offset_of!(MaterialObjectVertex, material_ids) as u32,
            },
            vk::VertexInputAttributeDescription {
                binding: 0,
                location: 3,
                format: vk::Format::R8G8B8A8_UINT,
                offset: offset_of!(MaterialObjectVertex, weights) as u32,
            },
        ]
    }
}
