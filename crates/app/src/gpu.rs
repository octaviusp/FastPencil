//! Metal: one pipeline, one draw call per scene. What takes more than that is in `stage`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ptr::NonNull;

use fastpencil_core::rig::Pose;
use fastpencil_core::scene::{Clip, Cut, EMOJI, Prim, Scene, What};
use fastpencil_core::shader::Uses;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_foundation::NSString;
use objc2_metal::*;

use crate::images;
use crate::stage::{Encoder, Slot, Stage};

pub type Device = Retained<ProtocolObject<dyn MTLDevice>>;
pub type Buffer = Retained<ProtocolObject<dyn MTLBuffer>>;
pub type Texture = Retained<ProtocolObject<dyn MTLTexture>>;
pub type Pipeline = Retained<ProtocolObject<dyn MTLRenderPipelineState>>;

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

/// The layout is the shader's, which says what each is.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct View {
    scale: [f32; 2],
    offset: [f32; 2],
    origin: [f32; 2],
    zoom: f32,
    pub fade: f32,
    pub undo: [[f32; 4]; 3],
    pub redo: [[f32; 4]; 3],
    pub region: [f32; 4],
    pub under: [f32; 4],
    time: f32,
    pub turned: f32,
    pad: [f32; 2],
}

/// The points behind the page, in points of the window. The layout is the shader's.
#[repr(C, align(16))]
#[derive(Clone, Copy)]
pub struct Lattice {
    pub size: [f32; 2],
    /// Where one of them is, within the first 24.
    pub origin: [f32; 2],
    /// Where a hand has just worked, and its color; one that is not there has no alpha.
    pub hand: [f32; 2],
    /// How many there are in a row, and in all rows.
    across: [f32; 2],
    pub agent: [f32; 4],
    pub scale: f32,
    pub time: f32,
    pub light: f32,
}

impl Lattice {
    pub fn new(size: (f64, f64), origin: [f32; 2], scale: f64, time: f32) -> Self {
        let size = [size.0 as f32, size.1 as f32];
        Self { size, origin, hand: [0.0; 2], across: size.map(|side| (side / 24.0).ceil() + 1.0), agent: [0.0; 4], scale: scale as f32, time, light: 0.0 }
    }
}

impl View {
    pub fn new(camera: Camera, (width, height): (f64, f64), time: f32) -> Self {
        Self {
            scale: [(camera.zoom * 2.0 / width) as f32, (-camera.zoom * 2.0 / height) as f32],
            offset: [(camera.x * 2.0 / width - 1.0) as f32, (1.0 - camera.y * 2.0 / height) as f32],
            origin: [camera.x as f32, camera.y as f32],
            zoom: camera.zoom as f32,
            fade: 1.0,
            undo: Pose::REST.back,
            redo: Pose::REST.back,
            region: [0.0, 0.0, 1.0, 1.0],
            under: [0.0, 0.0, 1.0, 1.0],
            time,
            turned: 0.0,
            pad: [0.0; 2],
        }
    }
}

pub struct Gpu {
    pub device: Device,
    pub queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    pub vertex: Retained<ProtocolObject<dyn MTLFunction>>,
    pub pipeline: Pipeline,
    /// The same, for what sees what is under it.
    pub blend: Pipeline,
    /// For the interface, which blends too and has signals of its own.
    interface: Pipeline,
    lattice: Pipeline,
    pub blur: Pipeline,
    /// Shown for an image until it is decoded.
    blank: Texture,
    /// The one pose of a scene where nothing moves.
    rest: Buffer,
    /// The emoji met, each drawn once.
    emoji: RefCell<HashMap<u16, Option<Texture>>>,
    pub stage: Stage,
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
    pub cuts: Vec<Cut>,
    /// What each cut covers on the page as drawn, its pose, and whether it blends.
    pub places: Vec<[f32; 4]>,
    pub poses: Vec<u32>,
    pub blends: Vec<bool>,
    pub programs: Vec<(Slot, Uses)>,
    /// Buffers of earlier frames, oldest first, to write the next one into.
    spare: std::collections::VecDeque<(Buffer, Buffer)>,
}

/// Frames the GPU may still be reading: one per drawable of the window's layer.
const IN_FLIGHT: usize = 3;

impl Upload {
    /// Whether a program that changes by itself shows in a part of the page.
    pub fn runs(&self, seen: kurbo::Rect) -> bool {
        self.uses(|uses| uses.time).any(|[x0, y0, x1, y1]| kurbo::Rect::new(x0.into(), y0.into(), x1.into(), y1.into()).overlaps(seen))
    }

    /// Whether some of it needs what is already on the target.
    pub fn looks_under(&self) -> bool {
        self.cuts.iter().any(|cut| matches!(cut.what, What::Behind(_))) || self.uses(|uses| uses.behind).next().is_some()
    }

    fn uses(&self, asks: impl Fn(&Uses) -> bool) -> impl Iterator<Item = [f32; 4]> {
        self.cuts.iter().zip(&self.places).filter_map(move |(cut, place)| {
            let program = match &cut.what {
                What::Program(program) => *program,
                What::Layer(layer) => layer.program?,
                _ => return None,
            };
            asks(&self.programs.get(program as usize)?.1).then_some(*place)
        })
    }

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
        let vertex = function("draw_vertex")?;
        let made = |draws| pipeline(&device, &vertex, &library, draws);
        // Side by side: the first frame waits for them.
        let (usual, blend, interface) = std::thread::scope(|threads| {
            let others = [Draws::Blended, Draws::Interface].map(|draws| threads.spawn(move || made(draws)));
            let usual = made(Draws::Over);
            let [blend, interface] = others.map(|thread| thread.join().unwrap_or_else(|_| Err("a pipeline was not made".into())));
            Ok::<_, String>((usual?, blend?, interface?))
        })?;
        let descriptor = MTLRenderPipelineDescriptor::new();
        descriptor.setVertexFunction(Some(&*function("blur_vertex")?));
        descriptor.setFragmentFunction(Some(&*function("blur_fragment")?));
        // SAFETY: attachment 0 always exists.
        unsafe { descriptor.colorAttachments().objectAtIndexedSubscript(0) }.setPixelFormat(FORMAT);
        let blur = device.newRenderPipelineStateWithDescriptor_error(&descriptor).map_err(|error| error.to_string())?;
        let blank = texture(&device, 1, 1, false, MTLTextureUsage::ShaderRead, MTLStorageMode::Shared)?;
        fill(&blank, 1, 1, &[60, 58, 58, 255]);
        let rest = held(&device, &[Pose::REST]).ok_or("out of graphics memory")?;
        descriptor.setVertexFunction(Some(&*function("lattice_vertex")?));
        descriptor.setFragmentFunction(Some(&*function("lattice_fragment")?));
        // SAFETY: as above.
        lay_over(&*unsafe { descriptor.colorAttachments().objectAtIndexedSubscript(0) });
        let lattice = device.newRenderPipelineStateWithDescriptor_error(&descriptor).map_err(|error| error.to_string())?;
        Ok(Self { device, queue, vertex, pipeline: usual, blend, interface, lattice, blur, blank, rest, emoji: RefCell::default(), stage: Stage::default() })
    }

    fn buffer<T>(&self, items: &[T]) -> Option<Buffer> {
        held(&self.device, items)
    }

    /// The poses of a frame. A page where nothing moves takes none.
    pub fn poses(&self, poses: &[Pose]) -> Option<Buffer> {
        if poses.len() < 2 { Some(self.rest.clone()) } else { self.buffer(poses) }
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
            cuts: scene.cuts.clone(),
            places: scene.cuts.iter().map(|cut| placed(scene, cut)).collect(),
            poses: scene.cuts.iter().map(|cut| scene.prims[cut.prims.start as usize].pose).collect(),
            blends: scene.cuts.iter().map(|cut| scene.prims[cut.prims.start as usize].kind >> 8 != 0).collect(),
            programs: self.learn(&scene.programs).into_iter().zip(scene.programs.iter().map(|program| program.uses)).collect(),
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

    /// Begins drawing on a target, cleared or, without a color, over what is there.
    pub fn pass(&self, commands: &ProtocolObject<dyn MTLCommandBuffer>, target: &ProtocolObject<dyn MTLTexture>, clear: Option<[f32; 4]>) -> Option<Encoder> {
        let pass = MTLRenderPassDescriptor::new();
        // SAFETY: attachment 0 always exists.
        let color = unsafe { pass.colorAttachments().objectAtIndexedSubscript(0) };
        color.setTexture(Some(target));
        color.setLoadAction(if clear.is_some() { MTLLoadAction::Clear } else { MTLLoadAction::Load });
        color.setStoreAction(MTLStoreAction::Store);
        let [red, green, blue, alpha] = clear.unwrap_or_default().map(f64::from);
        color.setClearColor(MTLClearColor { red, green, blue, alpha });
        commands.renderCommandEncoderWithDescriptor(&pass)
    }

    /// Clears a target to draw scenes on it that need no more than one pass.
    pub fn begin(&self, commands: &ProtocolObject<dyn MTLCommandBuffer>, target: &ProtocolObject<dyn MTLTexture>, clear: [f32; 4]) -> Option<Encoder> {
        self.pass(commands, target, Some(clear))
    }

    /// Tells the GPU of a scene, before any of it is drawn.
    pub fn bind(&self, encoder: &Encoder, scene: &Upload, poses: &Buffer, view: &View) -> Option<()> {
        let images = self.table(scene)?;
        encoder.setRenderPipelineState(&self.pipeline);
        for texture in std::iter::once(&self.blank).chain(scene.textures.iter().flatten()) {
            encoder.useResource_usage_stages(ProtocolObject::from_ref(&**texture), MTLResourceUsage::Read, MTLRenderStages::Fragment);
        }
        // SAFETY: each buffer matches the shader's declaration at its index.
        unsafe {
            for (at, buffer) in [(0, &scene.prims), (1, &scene.clips), (5, poses)] {
                encoder.setVertexBuffer_offset_atIndex(Some(buffer), 0, at);
                encoder.setFragmentBuffer_offset_atIndex(Some(buffer), 0, at);
            }
            encoder.setFragmentBuffer_offset_atIndex(Some(&scene.words), 0, 3);
            encoder.setFragmentBuffer_offset_atIndex(Some(&images), 0, 4);
            encoder.setFragmentTexture_atIndex(Some(&self.blank), 0);
            encoder.setFragmentTexture_atIndex(Some(&self.blank), 1);
        }
        self.send(encoder, view);
        Some(())
    }

    pub fn send(&self, encoder: &Encoder, view: &View) {
        let (bytes, size) = (NonNull::from(view).cast(), size_of::<View>());
        // SAFETY: the bytes are a `View`, which is what both functions take there.
        unsafe {
            encoder.setVertexBytes_length_atIndex(bytes, size, 2);
            encoder.setFragmentBytes_length_atIndex(bytes, size, 2);
        }
    }

    /// Draws a stretch of the primitives of the scene that is bound.
    pub fn instances(&self, encoder: &Encoder, scene: &Upload, range: std::ops::Range<usize>) {
        let range = range.start..range.end.min(scene.count);
        if !range.is_empty() {
            // SAFETY: `range` lies in the primitives uploaded.
            unsafe { encoder.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(MTLPrimitiveType::TriangleStrip, 0, 4, range.len(), range.start) };
        }
    }

    /// Draws a scene of the interface onto a target `width` by `height` pixels, at a time of its
    /// signals.
    pub fn draw(&self, encoder: &Encoder, scene: &Upload, camera: Camera, (width, height): (f64, f64), time: f32) {
        if self.bind(encoder, scene, &self.rest, &View::new(camera, (width, height), time)).is_some() {
            encoder.setRenderPipelineState(&self.interface);
            self.instances(encoder, scene, 0..usize::MAX);
        }
    }

    /// Draws the points behind the page.
    pub fn draw_lattice(&self, encoder: &Encoder, lattice: &Lattice) {
        let (bytes, size) = (NonNull::from(lattice).cast(), size_of::<Lattice>());
        encoder.setRenderPipelineState(&self.lattice);
        // SAFETY: the bytes are a `Lattice`, which is what both functions take there; the rest are
        // counts.
        unsafe {
            encoder.setVertexBytes_length_atIndex(bytes, size, 0);
            encoder.setFragmentBytes_length_atIndex(bytes, size, 0);
            let count = (lattice.across[0] * lattice.across[1]) as usize;
            encoder.drawPrimitives_vertexStart_vertexCount_instanceCount(MTLPrimitiveType::TriangleStrip, 0, 4, count);
        }
    }
}

/// What the primitives of a cut cover, on the page as drawn.
fn placed(scene: &Scene, cut: &Cut) -> [f32; 4] {
    if let What::Layer(layer) = &cut.what {
        return layer.rect;
    }
    let boxes = scene.prims[cut.prims.start as usize..cut.prims.end as usize].iter().map(|prim| {
        let ([a, b, c, d], [x, y]) = (prim.matrix, prim.offset);
        let rect = kurbo::Rect::new(prim.rect[0].into(), prim.rect[1].into(), prim.rect[2].into(), prim.rect[3].into());
        kurbo::Affine::new([a, b, c, d, x, y].map(f64::from)).transform_rect_bbox(rect)
    });
    let whole = boxes.reduce(|a, b| a.union(b)).unwrap_or_default();
    [whole.x0 as f32, whole.y0 as f32, whole.x1 as f32, whole.y1 as f32]
}

fn held<T>(device: &Device, items: &[T]) -> Option<Buffer> {
    let size = std::mem::size_of_val(items);
    let shared = MTLResourceOptions::StorageModeShared;
    match NonNull::new(items.as_ptr().cast_mut().cast()) {
        // SAFETY: the pointer covers `size` bytes, which Metal copies before returning.
        Some(bytes) if size > 0 => unsafe { device.newBufferWithBytes_length_options(bytes, size, shared) },
        _ => device.newBufferWithLength_options(64, shared),
    }
}

/// What a pipeline draws: what covers what is under it, what reads that to blend with it, or the
/// interface.
#[derive(Clone, Copy, PartialEq)]
pub enum Draws {
    Over,
    Blended,
    Interface,
}

/// Colors that carry their alpha, one over the other.
fn lay_over(target: &MTLRenderPipelineColorAttachmentDescriptor) {
    target.setBlendingEnabled(true);
    target.setSourceRGBBlendFactor(MTLBlendFactor::One);
    target.setSourceAlphaBlendFactor(MTLBlendFactor::One);
    target.setDestinationRGBBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
    target.setDestinationAlphaBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
}

/// The program that draws primitives, for one use.
pub fn pipeline(device: &Device, vertex: &ProtocolObject<dyn MTLFunction>, library: &ProtocolObject<dyn MTLLibrary>, draws: Draws) -> Result<Pipeline, String> {
    let constants = MTLFunctionConstantValues::new();
    let blends = draws != Draws::Over;
    for (at, value) in [blends, draws == Draws::Interface].iter().enumerate() {
        // SAFETY: the constants are bools, and are read before this returns.
        unsafe { constants.setConstantValue_type_atIndex(NonNull::from(value).cast(), MTLDataType::Bool, at) };
    }
    let fragment = library.newFunctionWithName_constantValues_error(&NSString::from_str("draw_fragment"), &constants).map_err(|error| error.to_string())?;
    let descriptor = MTLRenderPipelineDescriptor::new();
    descriptor.setVertexFunction(Some(vertex));
    descriptor.setFragmentFunction(Some(&fragment));
    // SAFETY: attachment 0 always exists.
    let target = unsafe { descriptor.colorAttachments().objectAtIndexedSubscript(0) };
    target.setPixelFormat(FORMAT);
    if !blends {
        lay_over(&target);
    }
    device.newRenderPipelineStateWithDescriptor_error(&descriptor).map_err(|error| error.to_string())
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
            gpu.draw(&encoder, &upload, Camera { x: 0.0, y: 0.0, zoom: 2.0 }, (2048.0, 2048.0), 0.0);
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
