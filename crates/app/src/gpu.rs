//! Metal: one pipeline, one draw call per scene.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ptr::NonNull;

use fastpencil_core::scene::{Clip, EMOJI, Prim, Scene};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_foundation::NSString;
use objc2_metal::*;

use crate::images;

pub type Device = Retained<ProtocolObject<dyn MTLDevice>>;
pub type Buffer = Retained<ProtocolObject<dyn MTLBuffer>>;
pub type Texture = Retained<ProtocolObject<dyn MTLTexture>>;

pub const FORMAT: MTLPixelFormat = MTLPixelFormat::BGRA8Unorm;

/// Where the page sits on the target.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    /// The page's origin, in pixels from the target's top left.
    pub x: f64,
    pub y: f64,
    /// Pixels per page unit.
    pub zoom: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct View {
    scale: [f32; 2],
    offset: [f32; 2],
    zoom: f32,
    pad: f32,
}

pub struct Gpu {
    pub device: Device,
    pub queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    pipeline: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    /// Shown for an image until it is decoded.
    blank: Texture,
    /// The emoji met, each drawn once.
    emoji: RefCell<HashMap<u16, Option<Texture>>>,
}

/// A scene in memory the GPU reads.
pub struct Upload {
    prims: Buffer,
    clips: Buffer,
    words: Buffer,
    /// Texture handles, one per image of the scene: made when drawn and never written again, as a
    /// frame under way reads it and was told of the textures it had then.
    images: RefCell<Option<Buffer>>,
    textures: Vec<Option<Texture>>,
    count: usize,
    word_count: usize,
    /// Buffers of earlier frames, oldest first, to write the next one into.
    spare: std::collections::VecDeque<(Buffer, Buffer)>,
}

/// Frames the GPU may still be reading: one per drawable of the window's layer.
const IN_FLIGHT: usize = 3;

impl Upload {
    pub fn image(&self, at: usize) -> Option<Texture> {
        self.textures.get(at).cloned().flatten()
    }

    /// Puts a texture in a place that has another, or none.
    pub fn renew_image(&mut self, at: usize, texture: &Texture) {
        if !self.textures[at].as_ref().is_some_and(|known| std::ptr::eq(&raw const **known, &raw const **texture)) {
            self.set_image(at, texture.clone());
        }
    }

    pub fn set_image(&mut self, at: usize, texture: Texture) {
        self.textures[at] = Some(texture);
        self.images.take();
    }
}

impl Gpu {
    pub fn new() -> Result<Self, String> {
        let device = MTLCreateSystemDefaultDevice().ok_or("this Mac has no Metal device")?;
        let queue = device.newCommandQueue().ok_or("Metal gave no command queue")?;
        let source = NSString::from_str(include_str!("shader.metal"));
        let library = device.newLibraryWithSource_options_error(&source, None).map_err(|error| error.to_string())?;
        let function = |name| library.newFunctionWithName(&NSString::from_str(name)).ok_or("the shader lacks a function");
        let descriptor = MTLRenderPipelineDescriptor::new();
        descriptor.setVertexFunction(Some(&*function("draw_vertex")?));
        descriptor.setFragmentFunction(Some(&*function("draw_fragment")?));
        // SAFETY: attachment 0 always exists.
        let target = unsafe { descriptor.colorAttachments().objectAtIndexedSubscript(0) };
        target.setPixelFormat(FORMAT);
        target.setBlendingEnabled(true);
        target.setSourceRGBBlendFactor(MTLBlendFactor::One);
        target.setSourceAlphaBlendFactor(MTLBlendFactor::One);
        target.setDestinationRGBBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
        target.setDestinationAlphaBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
        let pipeline = device.newRenderPipelineStateWithDescriptor_error(&descriptor).map_err(|error| error.to_string())?;
        let blank = texture(&device, 1, 1, false, MTLTextureUsage::ShaderRead, MTLStorageMode::Shared)?;
        fill(&blank, 1, 1, &[60, 58, 58, 255]);
        Ok(Self { device, queue, pipeline, blank, emoji: RefCell::default() })
    }

    fn buffer<T>(&self, items: &[T]) -> Option<Buffer> {
        let size = std::mem::size_of_val(items);
        let shared = MTLResourceOptions::StorageModeShared;
        match NonNull::new(items.as_ptr().cast_mut().cast()) {
            // SAFETY: the pointer covers `size` bytes, which Metal copies before returning.
            Some(bytes) if size > 0 => unsafe { self.device.newBufferWithBytes_length_options(bytes, size, shared) },
            _ => self.device.newBufferWithLength_options(64, shared),
        }
    }

    pub fn upload(&self, scene: &Scene) -> Option<Upload> {
        let mut upload = Upload {
            prims: self.buffer::<Prim>(&scene.prims)?,
            clips: self.buffer::<Clip>(&scene.clips)?,
            words: self.buffer(&scene.words)?,
            images: RefCell::default(),
            textures: vec![None; scene.images.len()],
            count: scene.prims.len(),
            word_count: scene.words.len(),
            spare: std::collections::VecDeque::new(),
        };
        for (at, name) in scene.images.iter().enumerate() {
            if let Some(texture) = name.strip_prefix(EMOJI).and_then(|glyph| self.emoji(glyph.parse().ok()?)) {
                upload.set_image(at, texture);
            }
        }
        Some(upload)
    }

    /// The handles of a scene's textures, as they are now.
    fn table(&self, scene: &Upload) -> Option<Buffer> {
        let mut table = scene.images.borrow_mut();
        if table.is_none() {
            let handles: Vec<MTLResourceID> = scene.textures.iter().map(|texture| texture.as_ref().unwrap_or(&self.blank).gpuResourceID()).collect();
            *table = self.buffer(&handles);
        }
        table.clone()
    }

    fn emoji(&self, glyph: u16) -> Option<Texture> {
        // The size of Apple's own drawings.
        const SIDE: usize = 160;
        let draw = || images::upload(self, &images::emoji(glyph, SIDE)?);
        self.emoji.borrow_mut().entry(glyph).or_insert_with(draw).clone()
    }

    /// Takes a frame's new primitives; outlines are sent again only when there are more of them.
    pub fn refill(&self, upload: &mut Option<Upload>, scene: &Scene) {
        match upload.as_mut().filter(|upload| upload.word_count == scene.words.len()) {
            Some(kept) => self.redraw(kept, &scene.prims, &scene.clips),
            None => *upload = self.upload(scene),
        }
    }

    /// Takes other primitives for the same outlines and images.
    pub fn redraw(&self, kept: &mut Upload, prims: &[Prim], clips: &[Clip]) {
        let count = prims.len();
        let old = if kept.spare.len() >= IN_FLIGHT { kept.spare.pop_front() } else { None };
        let (old_prims, old_clips) = old.map_or((None, None), |(prims, clips)| (Some(prims), Some(clips)));
        let (Some(prims), Some(clips)) = (self.rewrite(old_prims, prims), self.rewrite(old_clips, clips)) else { return };
        let last = (std::mem::replace(&mut kept.prims, prims), std::mem::replace(&mut kept.clips, clips));
        kept.spare.push_back(last);
        kept.count = count;
    }

    /// Writes into a buffer no frame uses any more, or a new one with room to grow.
    fn rewrite<T: Copy>(&self, old: Option<Buffer>, items: &[T]) -> Option<Buffer> {
        let size = std::mem::size_of_val(items);
        let buffer = match old.filter(|old| old.length() >= size) {
            Some(old) => old,
            None => self.device.newBufferWithLength_options((size * 3 / 2).max(4096), MTLResourceOptions::StorageModeShared)?,
        };
        // SAFETY: the buffer is at least `size` bytes long and nothing else reads it now.
        unsafe { buffer.contents().cast::<T>().copy_from_nonoverlapping(NonNull::from(items).cast(), items.len()) };
        Some(buffer)
    }

    pub fn begin(&self, commands: &ProtocolObject<dyn MTLCommandBuffer>, target: &ProtocolObject<dyn MTLTexture>, clear: [f32; 4]) -> Option<Retained<ProtocolObject<dyn MTLRenderCommandEncoder>>> {
        let pass = MTLRenderPassDescriptor::new();
        // SAFETY: attachment 0 always exists.
        let color = unsafe { pass.colorAttachments().objectAtIndexedSubscript(0) };
        color.setTexture(Some(target));
        color.setLoadAction(MTLLoadAction::Clear);
        color.setStoreAction(MTLStoreAction::Store);
        let [red, green, blue, alpha] = clear.map(f64::from);
        color.setClearColor(MTLClearColor { red, green, blue, alpha });
        let encoder = commands.renderCommandEncoderWithDescriptor(&pass)?;
        encoder.setRenderPipelineState(&self.pipeline);
        encoder.useResource_usage_stages(ProtocolObject::from_ref(&*self.blank), MTLResourceUsage::Read, MTLRenderStages::Fragment);
        Some(encoder)
    }

    /// Draws a stretch of a scene's primitives onto a target `width` by `height` pixels.
    pub fn draw(&self, encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>, scene: &Upload, range: std::ops::Range<usize>, camera: Camera, width: f64, height: f64) {
        let range = range.start..range.end.min(scene.count);
        if range.is_empty() {
            return;
        }
        let Some(images) = self.table(scene) else { return };
        let view = View {
            scale: [(camera.zoom * 2.0 / width) as f32, (-camera.zoom * 2.0 / height) as f32],
            offset: [(camera.x * 2.0 / width - 1.0) as f32, (1.0 - camera.y * 2.0 / height) as f32],
            zoom: camera.zoom as f32,
            pad: 0.0,
        };
        for texture in scene.textures.iter().flatten() {
            encoder.useResource_usage_stages(ProtocolObject::from_ref(&**texture), MTLResourceUsage::Read, MTLRenderStages::Fragment);
        }
        // SAFETY: each buffer matches the shader's declaration at its index, and `range` lies in
        // the primitives uploaded.
        unsafe {
            let bytes = NonNull::from(&view).cast();
            let size = size_of::<View>();
            for (at, buffer) in [(0, &scene.prims), (1, &scene.clips)] {
                encoder.setVertexBuffer_offset_atIndex(Some(buffer), 0, at);
                encoder.setFragmentBuffer_offset_atIndex(Some(buffer), 0, at);
            }
            encoder.setVertexBytes_length_atIndex(bytes, size, 2);
            encoder.setFragmentBytes_length_atIndex(bytes, size, 2);
            encoder.setFragmentBuffer_offset_atIndex(Some(&scene.words), 0, 3);
            encoder.setFragmentBuffer_offset_atIndex(Some(&images), 0, 4);
            encoder.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(MTLPrimitiveType::TriangleStrip, 0, 4, range.len(), range.start);
        }
    }
}

pub fn texture(device: &Device, width: usize, height: usize, mipmapped: bool, usage: MTLTextureUsage, storage: MTLStorageMode) -> Result<Texture, String> {
    // SAFETY: the sizes are at least one.
    let descriptor = unsafe {
        MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(FORMAT, width.max(1), height.max(1), mipmapped)
    };
    descriptor.setUsage(usage);
    descriptor.setStorageMode(storage);
    device.newTextureWithDescriptor(&descriptor).ok_or_else(|| "out of graphics memory".into())
}

fn region(width: usize, height: usize) -> MTLRegion {
    MTLRegion { origin: MTLOrigin { x: 0, y: 0, z: 0 }, size: MTLSize { width, height, depth: 1 } }
}

/// Writes a texture's pixels, four bytes each.
pub fn fill(texture: &Texture, width: usize, height: usize, pixels: &[u8]) {
    assert!(pixels.len() >= width * height * 4);
    // SAFETY: the slice covers every row, as asserted.
    unsafe {
        let bytes = NonNull::from(pixels).cast();
        texture.replaceRegion_mipmapLevel_withBytes_bytesPerRow(region(width, height), 0, bytes, width * 4);
    }
}

pub fn read(texture: &Texture, width: usize, height: usize) -> Vec<u8> {
    let mut pixels = vec![0u8; width * height * 4];
    // SAFETY: the vector holds every row.
    unsafe {
        let bytes = NonNull::from(&mut pixels[..]).cast();
        texture.getBytes_bytesPerRow_fromRegion_mipmapLevel(bytes, width * 4, region(width, height), 0);
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture may change while the GPU still draws frames with the last one. Metal ends a
    /// frame that reads a texture it was not told of, and after a few, all those that follow.
    #[test]
    fn a_picture_that_changes_leaves_the_frames_under_way_alone() {
        let path = std::env::temp_dir().join(format!("fastpencil-app-{}-gpu.fig", std::process::id()));
        let _ = std::fs::remove_file(&path);
        fastpencil_core::FigFile::create(&path).unwrap();
        let mut file = fastpencil_core::FigFile::open(&path).unwrap();
        let mut dot = images::Pixels { width: 1, height: 1, bytes: vec![255; 4] };
        std::fs::write(path.with_extension("png"), images::png(&mut dot).unwrap()).unwrap();
        let script = format!("new image A in \"Page 1\" src=\"{}\" w=900 h=900", path.with_extension("png").display());
        fastpencil_core::edit::run(&mut file, &script).unwrap();
        let page = fastpencil_core::page::build(&file, &fastpencil_core::page::variables(&file), 0).unwrap();
        let scene = fastpencil_core::scene::build(&file, &page, &mut fastpencil_core::scene::Glyphs::default());
        let gpu = Gpu::new().unwrap();
        let mut upload = gpu.upload(&scene).unwrap();
        assert_eq!(upload.textures.len(), 1);
        let target = texture(&gpu.device, 2048, 2048, false, MTLTextureUsage::RenderTarget, MTLStorageMode::Private).unwrap();
        let mut frames = std::collections::VecDeque::new();
        for turn in 0..400 {
            let commands = gpu.queue.commandBuffer().unwrap();
            let encoder = gpu.begin(&commands, &target, [0.0; 4]).unwrap();
            gpu.draw(&encoder, &upload, 0..usize::MAX, Camera { x: 0.0, y: 0.0, zoom: 2.0 }, 2048.0, 2048.0);
            encoder.endEncoding();
            commands.commit();
            frames.push_back(commands);
            // The last one is let go of here, with its frame still to be drawn.
            let next = texture(&gpu.device, 512, 512, false, MTLTextureUsage::ShaderRead, MTLStorageMode::Shared).unwrap();
            upload.set_image(0, next);
            if frames.len() > IN_FLIGHT || turn == 399 {
                let done = frames.pop_front().unwrap();
                done.waitUntilCompleted();
                assert!(done.error().is_none(), "frame {turn}: {}", done.error().unwrap());
            }
        }
        [path.clone(), path.with_extension("png")].iter().for_each(|path| std::fs::remove_file(path).unwrap());
    }
}
