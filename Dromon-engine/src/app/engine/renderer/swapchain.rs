use crate::app::engine::rendering_context::{RenderingContext, SwapchainSurface};
use crate::app::logger::Logger;
use crate::config::PresentMode;
use crate::profile;
use anyhow::{Result, anyhow};
use ash::vk;
use std::sync::Arc;
use winit::window::Window;

pub struct Swapchain {
    pub desired_image_count: u32,
    pub extent: vk::Extent2D,
    // color images
    pub color_format: vk::Format,
    pub color_images: Vec<vk::Image>,
    pub color_image_views: Vec<vk::ImageView>,
    // MSAA
    pub msaa_samples: vk::SampleCountFlags,
    pub msaa_color_image: vk::Image, // HACK: le vrai nombre d'images intermédiaires est in_flight_frames_count
    msaa_color_image_memory: vk::DeviceMemory,
    pub msaa_color_image_view: vk::ImageView,
    /// Mode demandé par `render.ron`, ou `FIFO` si la surface ne le supporte pas.
    present_mode: vk::PresentModeKHR,
    /// Les images acceptent d'être source de copie (`TRANSFER_SRC`) : condition des
    /// captures d'écran. Garanti nulle part, mais quasi universel.
    pub capture_supported: bool,

    // depth image
    pub depth_format: vk::Format,
    pub depth_image: vk::Image,
    depth_image_memory: vk::DeviceMemory,
    pub depth_image_view: vk::ImageView,
    //
    handle: vk::SwapchainKHR,
    surface: SwapchainSurface,
    window: Arc<Window>,
    context: Arc<RenderingContext>,
    logger: Arc<Logger>,
    pub is_dirty: bool,
}

impl Swapchain {
    pub fn new(
        context: Arc<RenderingContext>,
        window: Arc<Window>,
        logger: Arc<Logger>,
        present_mode: PresentMode,
    ) -> Result<Self> {
        let surface = unsafe { context.create_surface(window.clone())? };
        let present_mode = Self::pick_present_mode(&surface, present_mode, &logger);
        let color_format = vk::Format::B8G8R8A8_SRGB;
        let depth_format = Self::find_supported_format(
            &context,
            &[
                vk::Format::D32_SFLOAT,
                vk::Format::D32_SFLOAT_S8_UINT,
                vk::Format::D24_UNORM_S8_UINT,
            ],
            vk::ImageTiling::OPTIMAL,
            vk::FormatFeatureFlags::DEPTH_STENCIL_ATTACHMENT,
        )?;
        let extent = if surface.capabilities.current_extent.width != u32::MAX {
            surface.capabilities.current_extent
        } else {
            let size = window.inner_size();
            vk::Extent2D {
                width: size.width,
                height: size.height,
            }
        };
        let desired_image_count = (surface.capabilities.min_image_count + 1).clamp(
            surface.capabilities.min_image_count,
            if surface.capabilities.max_image_count == 0 {
                u32::MAX
            } else {
                surface.capabilities.max_image_count
            },
        );

        let capture_supported = surface
            .capabilities
            .supported_usage_flags
            .contains(vk::ImageUsageFlags::TRANSFER_SRC);

        let msaa_samples = context
            .get_max_usable_sample_count()
            .min(vk::SampleCountFlags::TYPE_4); // réduction de x8 à x4
        logger.info(&format!("MSAA count: {:?}", msaa_samples));

        Ok(Self {
            desired_image_count,
            extent,
            color_format,
            color_images: Default::default(),
            color_image_views: Default::default(),
            msaa_samples,
            msaa_color_image: Default::default(),
            msaa_color_image_memory: Default::default(),
            msaa_color_image_view: Default::default(),
            present_mode,
            capture_supported,
            depth_format,
            depth_image: Default::default(),
            depth_image_memory: Default::default(),
            depth_image_view: Default::default(),
            handle: Default::default(),
            surface,
            window,
            context,
            logger,
            is_dirty: true,
        })
    }

    pub fn update_size(&mut self) -> Result<()> {
        profile!();
        self.logger.info("update_size");
        let size = self.window.inner_size();
        self.extent = vk::Extent2D {
            width: size.width,
            height: size.height,
        };

        if self.extent.width == 0 || self.extent.height == 0 {
            return Ok(());
        }

        let mut usage = vk::ImageUsageFlags::COLOR_ATTACHMENT;
        if self.capture_supported {
            usage |= vk::ImageUsageFlags::TRANSFER_SRC;
        }

        unsafe {
            self.context.device.device_wait_idle()?;

            let new_swapchain = self.context.swapchain_extensions.create_swapchain(
                &vk::SwapchainCreateInfoKHR::default()
                    .surface(self.surface.handle)
                    .min_image_count(self.desired_image_count)
                    .image_format(self.color_format)
                    .image_color_space(vk::ColorSpaceKHR::SRGB_NONLINEAR)
                    .image_extent(self.extent)
                    .image_array_layers(1)
                    .image_usage(usage)
                    .image_sharing_mode(vk::SharingMode::EXCLUSIVE)
                    .pre_transform(vk::SurfaceTransformFlagsKHR::IDENTITY)
                    .composite_alpha(vk::CompositeAlphaFlagsKHR::OPAQUE)
                    .present_mode(self.present_mode)
                    .clipped(true)
                    .old_swapchain(self.handle),
                None,
            )?;

            // color images + swapchain
            for image_view in self.color_image_views.drain(..) {
                self.context.device.destroy_image_view(image_view, None);
            }
            self.color_images.clear();
            self.context
                .swapchain_extensions
                .destroy_swapchain(self.handle, None);
            self.handle = new_swapchain;
            self.color_images = self
                .context
                .swapchain_extensions
                .get_swapchain_images(self.handle)?;
            for image in &self.color_images {
                self.color_image_views.push(self.context.create_image_view(
                    &image,
                    self.color_format,
                    vk::ImageAspectFlags::COLOR,
                    1,
                )?);
            }

            // MSAA color image
            self.context
                .device
                .destroy_image_view(self.msaa_color_image_view, None);
            self.context
                .device
                .destroy_image(self.msaa_color_image, None);
            self.context
                .device
                .free_memory(self.msaa_color_image_memory, None);
            let (msaa_color_image, msaa_color_image_memory) = self.context.create_image(
                self.extent.width,
                self.extent.height,
                1,
                self.msaa_samples,
                self.color_format,
                vk::ImageTiling::OPTIMAL,
                vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSIENT_ATTACHMENT,
                vk::MemoryPropertyFlags::DEVICE_LOCAL,
            )?;
            self.msaa_color_image = msaa_color_image;
            self.msaa_color_image_memory = msaa_color_image_memory;
            let msaa_color_image_view = self.context.create_image_view(
                &msaa_color_image,
                self.color_format,
                vk::ImageAspectFlags::COLOR,
                1,
            )?;
            self.msaa_color_image_view = msaa_color_image_view;

            // depth image
            self.context
                .device
                .destroy_image_view(self.depth_image_view, None);
            self.context.device.destroy_image(self.depth_image, None);
            self.context
                .device
                .free_memory(self.depth_image_memory, None);
            let (depth_image, depth_image_memory) = self.context.create_image(
                self.extent.width,
                self.extent.height,
                1,
                self.msaa_samples,
                self.depth_format,
                vk::ImageTiling::OPTIMAL,
                vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT,
                vk::MemoryPropertyFlags::DEVICE_LOCAL,
            )?;
            let depth_image_view = self.context.create_image_view(
                &depth_image,
                self.depth_format,
                vk::ImageAspectFlags::DEPTH,
                1,
            )?;
            self.depth_image = depth_image;
            self.depth_image_memory = depth_image_memory;
            self.depth_image_view = depth_image_view;
        }
        self.is_dirty = false;
        Ok(())
    }

    /// Hot reload : nouveau mode de présentation, appliqué par la recréation de la
    /// swapchain au début de la frame suivante (comme un redimensionnement).
    pub fn hot_reload(&mut self, present_mode: PresentMode) {
        self.present_mode = Self::pick_present_mode(&self.surface, present_mode, &self.logger);
        self.is_dirty = true;
    }

    /// Mode de présentation demandé s'il est supporté par la surface, sinon `FIFO` — le
    /// seul que Vulkan garantit partout.
    fn pick_present_mode(
        surface: &SwapchainSurface,
        wanted: PresentMode,
        logger: &Logger,
    ) -> vk::PresentModeKHR {
        let mode = match wanted {
            PresentMode::Fifo => vk::PresentModeKHR::FIFO,
            PresentMode::FifoRelaxed => vk::PresentModeKHR::FIFO_RELAXED,
            PresentMode::Mailbox => vk::PresentModeKHR::MAILBOX,
            PresentMode::Immediate => vk::PresentModeKHR::IMMEDIATE,
        };
        if surface.present_modes.contains(&mode) {
            logger.info(&format!("Present mode: {mode:?}"));
            mode
        } else {
            logger.warn(&format!(
                "Present mode {mode:?} non supporté par la surface, repli sur FIFO"
            ));
            vk::PresentModeKHR::FIFO
        }
    }

    fn find_supported_format(
        context: &RenderingContext,
        candidates: &[vk::Format],
        tiling: vk::ImageTiling,
        features: vk::FormatFeatureFlags,
    ) -> Result<vk::Format> {
        for &format in candidates {
            let props = unsafe {
                context
                    .instance
                    .get_physical_device_format_properties(context.physical_device.handle, format)
            };

            let supported = match tiling {
                vk::ImageTiling::LINEAR => props.linear_tiling_features,
                vk::ImageTiling::OPTIMAL => props.optimal_tiling_features,
                _ => vk::FormatFeatureFlags::empty(),
            };

            if supported.contains(features) {
                return Ok(format);
            }
        }

        Err(anyhow!("Unsupported format"))
    }

    pub fn acquire_next_image(&mut self, image_available_semaphore: vk::Semaphore) -> Result<u32> {
        unsafe {
            let (image_index, is_suboptimal) =
                self.context.swapchain_extensions.acquire_next_image(
                    self.handle,
                    u64::MAX,
                    image_available_semaphore,
                    vk::Fence::null(),
                )?;
            if is_suboptimal {
                self.is_dirty = true;
                self.logger.warn("dirty");
            }
            Ok(image_index)
        }
    }

    pub fn present(
        &mut self,
        image_index: u32,
        render_finished_semaphore: vk::Semaphore,
    ) -> Result<()> {
        profile!();
        let is_suboptimal = unsafe {
            match self.context.swapchain_extensions.queue_present(
                self.context.queues[self.context.queue_families.present as usize],
                &vk::PresentInfoKHR::default()
                    .wait_semaphores(&[render_finished_semaphore])
                    .swapchains(&[self.handle])
                    .image_indices(&[image_index]),
            ) {
                Ok(is_suboptimal) => is_suboptimal,
                Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => true,
                Err(error) => return Err(error.into()),
            }
        };

        if is_suboptimal {
            self.is_dirty = true;
        }

        Ok(())
    }
}

impl Drop for Swapchain {
    fn drop(&mut self) {
        unsafe {
            let _ = self.context.device.device_wait_idle();
            // color images
            for image_view in self.color_image_views.drain(..) {
                self.context.device.destroy_image_view(image_view, None);
            }

            // MSAA color image
            self.context
                .device
                .destroy_image_view(self.msaa_color_image_view, None);
            self.context
                .device
                .destroy_image(self.msaa_color_image, None);
            self.context
                .device
                .free_memory(self.msaa_color_image_memory, None);

            // depth image
            self.context
                .device
                .destroy_image_view(self.depth_image_view, None);
            self.context.device.destroy_image(self.depth_image, None);
            self.context
                .device
                .free_memory(self.depth_image_memory, None);

            self.context
                .swapchain_extensions
                .destroy_swapchain(self.handle, None);

            self.context
                .surface_extensions
                .destroy_surface(self.surface.handle, None);
        }
    }
}
