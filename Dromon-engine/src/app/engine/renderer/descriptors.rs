use crate::app::engine::rendering_context::RenderingContext;
use anyhow::Result;
use ash::vk;
use std::sync::Arc;

/// Nombre de cartes du monde (bindings du set 3). ⚠ Synchronisé avec `WorldMaps` et
/// `lib/world_maps.slang`.
pub const WORLD_MAP_COUNT: u32 = 4;

pub struct DescriptorHandler {
    context: Arc<RenderingContext>,
    pub descriptor_pool: vk::DescriptorPool,
    pub world_descriptor_set_layout: vk::DescriptorSetLayout,
    pub texture_descriptor_set_layout: vk::DescriptorSetLayout,
    pub shadow_descriptor_set_layout: vk::DescriptorSetLayout,
    /// Set 3 : les cartes du monde (`WorldMaps`), lues par les vertex et fragment
    /// shaders, et par la génération du terrain (compute). Un binding par carte.
    pub world_maps_descriptor_set_layout: vk::DescriptorSetLayout,
    /// Set 4 : la table des matériaux (`MaterialBuffer`), un SSBO lu par le terrain.
    pub materials_descriptor_set_layout: vk::DescriptorSetLayout,
    pub world_descriptor_sets: Vec<vk::DescriptorSet>,
    // Set 2 : la shadow map. Une seule ressource (image unique) partagée par
    // toutes les frames, donc un seul descriptor set, rebindé chaque frame.
    pub shadow_descriptor_set: vk::DescriptorSet,
}

impl DescriptorHandler {
    pub fn new(
        context: Arc<RenderingContext>,
        uniform_buffer_handles: Vec<vk::Buffer>,
        shadow_map_view: vk::ImageView,
        shadow_map_sampler: vk::Sampler,
    ) -> Result<Self> {
        let ubo_count = uniform_buffer_handles.len() as u32;
        let descriptor_pool = DescriptorHandler::create_descriptor_pool(&context, ubo_count)?;
        let (
            world_descriptor_set_layout,
            texture_descriptor_set_layout,
            shadow_descriptor_set_layout,
        ) = DescriptorHandler::create_descriptor_set_layouts(&context)?;
        let world_maps_descriptor_set_layout =
            DescriptorHandler::create_world_maps_descriptor_set_layout(&context)?;
        let materials_descriptor_set_layout =
            DescriptorHandler::create_materials_descriptor_set_layout(&context)?;
        let world_descriptor_sets = DescriptorHandler::create_world_descriptor_sets(
            &context,
            descriptor_pool,
            world_descriptor_set_layout,
            uniform_buffer_handles,
        )?;
        let mut handler = Self {
            context,
            descriptor_pool,
            world_descriptor_set_layout,
            texture_descriptor_set_layout,
            shadow_descriptor_set_layout,
            world_maps_descriptor_set_layout,
            materials_descriptor_set_layout,
            world_descriptor_sets,
            // Alloué juste après, avec les méthodes communes.
            shadow_descriptor_set: vk::DescriptorSet::null(),
        };
        handler.shadow_descriptor_set = handler.allocate_set(shadow_descriptor_set_layout)?;
        handler.write_image_sampler(
            handler.shadow_descriptor_set,
            0,
            shadow_map_view,
            shadow_map_sampler,
        );
        Ok(handler)
    }

    fn create_descriptor_pool(
        context: &RenderingContext,
        frame_count: u32,
    ) -> Result<vk::DescriptorPool> {
        const MAX_TEXTURES: u32 = 64;
        let pool_sizes = [
            vk::DescriptorPoolSize::default()
                .ty(vk::DescriptorType::UNIFORM_BUFFER)
                .descriptor_count(frame_count),
            // + la shadow map + les cartes du monde + les 2 arrays du terrain, aussi des
            // combined image samplers.
            vk::DescriptorPoolSize::default()
                .ty(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(MAX_TEXTURES + 1 + WORLD_MAP_COUNT + 2),
            // La table des matériaux.
            vk::DescriptorPoolSize::default()
                .ty(vk::DescriptorType::STORAGE_BUFFER)
                .descriptor_count(1),
        ];

        unsafe {
            Ok(context.device.create_descriptor_pool(
                &vk::DescriptorPoolCreateInfo::default()
                    // .flags(vk::DescriptorPoolCreateFlags::FREE_DESCRIPTOR_SET)
                    .pool_sizes(&pool_sizes)
                    // frame_count sets UBO + un set par texture + 1 set shadow map
                    // + 1 set cartes du monde + 1 set matériaux
                    .max_sets(frame_count + MAX_TEXTURES + 3),
                None,
            )?)
        }
    }

    pub fn create_descriptor_set_layouts(
        context: &RenderingContext,
    ) -> Result<(
        vk::DescriptorSetLayout,
        vk::DescriptorSetLayout,
        vk::DescriptorSetLayout,
    )> {
        let world_descriptor_set_layout = unsafe {
            context.device.create_descriptor_set_layout(
                &vk::DescriptorSetLayoutCreateInfo::default().bindings(&[
                    vk::DescriptorSetLayoutBinding::default()
                        .binding(0)
                        .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                        .descriptor_count(1)
                        // VERTEX : matrices view/proj. FRAGMENT : données de lumière.
                        .stage_flags(vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT),
                ]),
                None,
            )?
        };

        let texture_descriptor_set_layout = unsafe {
            context.device.create_descriptor_set_layout(
                &vk::DescriptorSetLayoutCreateInfo::default().bindings(&[
                    vk::DescriptorSetLayoutBinding::default()
                        .binding(0) // ← binding 0 DANS le set 1
                        .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                        .descriptor_count(1)
                        .stage_flags(vk::ShaderStageFlags::FRAGMENT),
                ]),
                None,
            )?
        };

        // Set 2 : la shadow map, échantillonnée uniquement dans le frag shader.
        let shadow_descriptor_set_layout = unsafe {
            context.device.create_descriptor_set_layout(
                &vk::DescriptorSetLayoutCreateInfo::default().bindings(&[
                    vk::DescriptorSetLayoutBinding::default()
                        .binding(0)
                        .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                        .descriptor_count(1)
                        .stage_flags(vk::ShaderStageFlags::FRAGMENT),
                ]),
                None,
            )?
        };

        Ok((
            world_descriptor_set_layout,
            texture_descriptor_set_layout,
            shadow_descriptor_set_layout,
        ))
    }

    fn create_world_maps_descriptor_set_layout(
        context: &RenderingContext,
    ) -> Result<vk::DescriptorSetLayout> {
        let bindings: Vec<vk::DescriptorSetLayoutBinding> = (0..WORLD_MAP_COUNT)
            .map(|binding| {
                vk::DescriptorSetLayoutBinding::default()
                    .binding(binding)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .descriptor_count(1)
                    // VERTEX : amortissement des vagues ; FRAGMENT : couleur, écume ;
                    // COMPUTE : hauteur du terrain.
                    .stage_flags(
                        vk::ShaderStageFlags::VERTEX
                            | vk::ShaderStageFlags::FRAGMENT
                            | vk::ShaderStageFlags::COMPUTE,
                    )
            })
            .collect();
        unsafe {
            Ok(context.device.create_descriptor_set_layout(
                &vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings),
                None,
            )?)
        }
    }

    fn create_materials_descriptor_set_layout(
        context: &RenderingContext,
    ) -> Result<vk::DescriptorSetLayout> {
        let bindings = [
            vk::DescriptorSetLayoutBinding::default()
                .binding(0)
                .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                .descriptor_count(1)
                // Lue par le mélange des matériaux au pixel.
                .stage_flags(vk::ShaderStageFlags::FRAGMENT),
            // Textures du terrain (texture arrays) : albédo + hauteur.
            vk::DescriptorSetLayoutBinding::default()
                .binding(1)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT),
            // Normales + AO.
            vk::DescriptorSetLayoutBinding::default()
                .binding(2)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT),
        ];
        unsafe {
            Ok(context.device.create_descriptor_set_layout(
                &vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings),
                None,
            )?)
        }
    }

    fn create_world_descriptor_sets(
        context: &RenderingContext,
        descriptor_pool: vk::DescriptorPool,
        descriptor_set_layout: vk::DescriptorSetLayout,
        uniform_buffer_handles: Vec<vk::Buffer>,
    ) -> Result<Vec<vk::DescriptorSet>> {
        let layouts = vec![descriptor_set_layout; uniform_buffer_handles.len()];

        let descriptor_sets = unsafe {
            context.device.allocate_descriptor_sets(
                &vk::DescriptorSetAllocateInfo::default()
                    .descriptor_pool(descriptor_pool)
                    .set_layouts(&layouts),
            )?
        };

        let buffer_infos: Vec<[vk::DescriptorBufferInfo; 1]> = uniform_buffer_handles
            .iter()
            .map(|&handle| {
                [vk::DescriptorBufferInfo::default()
                    .buffer(handle)
                    .offset(0)
                    .range(vk::WHOLE_SIZE)]
            })
            .collect();

        let writes: Vec<vk::WriteDescriptorSet> = descriptor_sets
            .iter()
            .zip(buffer_infos.iter())
            .map(|(&descriptor_set, buffer_info)| {
                // set 0, binding 0 : uniform buffer (caméra)
                vk::WriteDescriptorSet::default()
                    .dst_set(descriptor_set)
                    .dst_binding(0)
                    .dst_array_element(0)
                    .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                    .buffer_info(buffer_info)
            })
            .collect();

        unsafe {
            context.device.update_descriptor_sets(&writes, &[]);
        }

        Ok(descriptor_sets)
    }

    /// Alloue un set de `layout` dans le pool commun.
    fn allocate_set(&self, layout: vk::DescriptorSetLayout) -> Result<vk::DescriptorSet> {
        let sets = unsafe {
            self.context.device.allocate_descriptor_sets(
                &vk::DescriptorSetAllocateInfo::default()
                    .descriptor_pool(self.descriptor_pool)
                    .set_layouts(&[layout]),
            )?
        };
        Ok(sets[0])
    }

    // called in texture_handler
    pub fn create_texture_descriptor_set(
        &self,
        texture_image_view: &vk::ImageView,
        texture_sampler: &vk::Sampler,
    ) -> Result<vk::DescriptorSet> {
        let descriptor_set = self.allocate_set(self.texture_descriptor_set_layout)?;
        self.write_image_sampler(descriptor_set, 0, *texture_image_view, *texture_sampler);
        Ok(descriptor_set)
    }

    /// Écrit un binding image + sampler, à la création d'un set comme au hot reload. Le
    /// set ne doit être utilisé par aucune frame en vol. L'image est déclarée en
    /// SHADER_READ_ONLY_OPTIMAL : son état quand les shaders la lisent (pour la shadow
    /// map, après la transition qui suit la passe d'ombre).
    pub fn write_image_sampler(
        &self,
        descriptor_set: vk::DescriptorSet,
        binding: u32,
        image_view: vk::ImageView,
        sampler: vk::Sampler,
    ) {
        let image_info = [vk::DescriptorImageInfo::default()
            .sampler(sampler)
            .image_view(image_view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let write = vk::WriteDescriptorSet::default()
            .dst_set(descriptor_set)
            .dst_binding(binding)
            .dst_array_element(0)
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .image_info(&image_info);
        unsafe { self.context.device.update_descriptor_sets(&[write], &[]) };
    }

    /// Alloue le set des cartes du monde (set 3), écrit par [`Self::write_world_maps`].
    /// Alloué une seule fois : le hot reload réécrit le même (le pool ne libère pas).
    pub fn allocate_world_maps_set(&self) -> Result<vk::DescriptorSet> {
        self.allocate_set(self.world_maps_descriptor_set_layout)
    }

    /// Écrit le set des cartes du monde : `views[i]` va au binding `i`, toutes avec le
    /// même `sampler`.
    pub fn write_world_maps(
        &self,
        descriptor_set: vk::DescriptorSet,
        views: &[vk::ImageView],
        sampler: vk::Sampler,
    ) {
        debug_assert_eq!(views.len(), WORLD_MAP_COUNT as usize);
        for (binding, &view) in views.iter().enumerate() {
            self.write_image_sampler(descriptor_set, binding as u32, view, sampler);
        }
    }

    /// Alloue et écrit le set de la table des matériaux (set 4) : `buffer` entier au
    /// binding 0, textures du terrain aux bindings 1 (albédo) et 2 (normales).
    pub fn create_materials_descriptor_set(
        &self,
        buffer: vk::Buffer,
        albedo: vk::ImageView,
        normal: vk::ImageView,
        sampler: vk::Sampler,
    ) -> Result<vk::DescriptorSet> {
        let descriptor_set = self.allocate_set(self.materials_descriptor_set_layout)?;
        self.write_materials_buffer(descriptor_set, buffer);
        self.write_materials_textures(descriptor_set, albedo, normal, sampler);
        Ok(descriptor_set)
    }

    /// Table des matériaux du set 4 (binding 0), entière. À la création comme au hot
    /// reload. Le set ne doit être utilisé par aucune frame en vol.
    pub fn write_materials_buffer(&self, descriptor_set: vk::DescriptorSet, buffer: vk::Buffer) {
        let buffer_info = [vk::DescriptorBufferInfo::default()
            .buffer(buffer)
            .offset(0)
            .range(vk::WHOLE_SIZE)];
        let write = vk::WriteDescriptorSet::default()
            .dst_set(descriptor_set)
            .dst_binding(0)
            .dst_array_element(0)
            .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
            .buffer_info(&buffer_info);
        unsafe { self.context.device.update_descriptor_sets(&[write], &[]) };
    }

    /// Textures du terrain du set 4 : albédo au binding 1, normales au binding 2. À la
    /// création comme au hot reload du sampler.
    pub fn write_materials_textures(
        &self,
        descriptor_set: vk::DescriptorSet,
        albedo: vk::ImageView,
        normal: vk::ImageView,
        sampler: vk::Sampler,
    ) {
        self.write_image_sampler(descriptor_set, 1, albedo, sampler);
        self.write_image_sampler(descriptor_set, 2, normal, sampler);
    }
}

impl Drop for DescriptorHandler {
    fn drop(&mut self) {
        unsafe {
            self.context
                .device
                .destroy_descriptor_pool(self.descriptor_pool, None);
            self.context
                .device
                .destroy_descriptor_set_layout(self.world_descriptor_set_layout, None);
            self.context
                .device
                .destroy_descriptor_set_layout(self.texture_descriptor_set_layout, None);
            self.context
                .device
                .destroy_descriptor_set_layout(self.shadow_descriptor_set_layout, None);
            self.context
                .device
                .destroy_descriptor_set_layout(self.world_maps_descriptor_set_layout, None);
            self.context
                .device
                .destroy_descriptor_set_layout(self.materials_descriptor_set_layout, None);
        }
    }
}
