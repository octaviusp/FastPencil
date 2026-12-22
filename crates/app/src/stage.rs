//! What one draw call cannot do: layers drawn apart to be blurred, blended or filtered whole,
//! glass over what is under it, and programs. A page with none of it never comes here.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::ptr::NonNull;
use std::sync::{Arc, Mutex};

use fastpencil_core::rig::Pose;
use fastpencil_core::scene::{Cut, Layer, What};
use fastpencil_core::shader::{self, Shader};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_foundation::NSString;
use objc2_metal::*;

use crate::gpu::{self, Buffer, Camera, Device, Draws, Gpu, Pipeline, Texture, Upload, View};

pub type Encoder = Retained<ProtocolObject<dyn MTLRenderCommandEncoder>>;
type Commands = ProtocolObject<dyn MTLCommandBuffer>;

/// A program as far as it has come. Both pipelines: one that covers and one that blends.
pub enum State {
    Compiling,
    Ready(Pipeline, Pipeline),
    /// What the compiler said, by the program's own lines.
    Failed(String),
}

pub type Slot = Arc<Mutex<State>>;

/// The programs met, and textures kept from one frame to the next.
#[derive(Default)]
pub struct Stage {
    programs: RefCell<HashMap<Arc<str>, Slot>>,
    /// Told when a program is ready, on whatever thread it was made.
    wake: RefCell<Option<Arc<dyn Fn() + Send + Sync>>>,
    pool: RefCell<Pool>,
    /// Frames under way, oldest first.
    frames: RefCell<std::collections::VecDeque<Retained<Commands>>>,
}

/// What a frame shows of a scene: its poses and the time its programs have.
pub struct Moment<'a> {
    pub poses: &'a [Pose],
    pub time: f32,
}


/// Where primitives are drawn: a target, and how the page lies on it.
struct Place<'a> {
    target: &'a Texture2d,
    size: (f64, f64),
    camera: Camera,
    /// The layer it is all of, whose pose and opacity wait until it is put on the page.
    apart: Option<&'a Pose>,
}

type Texture2d = ProtocolObject<dyn MTLTexture>;

/// A texture taken from the pool, and what it covers.
type Made = (Texture, [f32; 4]);

/// The sharpest a blur is worked out: past this many pixels, half as many show the same.
const FINEST: f64 = 6.0;
/// The largest side of a layer drawn apart, in pixels.
const LARGEST: f64 = 4096.0;
/// Sizes go in steps, so that a pan finds the textures of the last frame.
const STEP: f64 = 64.0;
/// How many frames a texture waits to be used again.
const PATIENCE: u64 = 90;

#[derive(Default)]
struct Pool {
    frame: u64,
    free: Vec<(Texture, u64)>,
}

impl Pool {
    fn take(&mut self, device: &Device, width: usize, height: usize, mipmapped: bool) -> Option<Texture> {
        let fits = |texture: &Texture| texture.width() == width && texture.height() == height && (texture.mipmapLevelCount() > 1) == mipmapped;
        if let Some(at) = self.free.iter().position(|(texture, _)| fits(texture)) {
            return Some(self.free.swap_remove(at).0);
        }
        let usage = MTLTextureUsage::RenderTarget | MTLTextureUsage::ShaderRead;
        gpu::texture(device, width, height, mipmapped, usage, MTLStorageMode::Private).ok()
    }

    /// What is drawn later may write over it: the GPU keeps the order.
    fn give(&mut self, texture: Texture) {
        self.free.push((texture, self.frame));
    }

    fn turn(&mut self) {
        self.frame += 1;
        let frame = self.frame;
        self.free.retain(|(_, used)| used + PATIENCE > frame);
    }
}

fn compile(device: &Device, vertex: &ProtocolObject<dyn MTLFunction>, source: &str) -> Result<(Pipeline, Pipeline), String> {
    let program = shader::program(source).map_err(|error| error.to_string())?;
    let shared = include_str!("shader.metal").replacen("// PROGRAM\n", &format!("{}{program}", include_str!("program.metal")), 1);
    let whole = NSString::from_str(&format!("#define PROGRAM\n{shared}"));
    let library = device.newLibraryWithSource_options_error(&whole, None).map_err(|error| shader::complaint(&error.localizedDescription().to_string()))?;
    let made = |draws| gpu::pipeline(device, vertex, &library, draws);
    Ok((made(Draws::Over)?, made(Draws::Blended)?))
}

impl Gpu {
    /// Who to tell when a program that was not there is.
    pub fn wake_with(&self, wake: impl Fn() + Send + Sync + 'static) {
        *self.stage.wake.borrow_mut() = Some(Arc::new(wake));
    }

    /// Makes something the GPU needs on a thread of its own and tells the window when it is there
    /// or, where there is no window to wait for it, right here.
    pub fn aside(&self, make: impl FnOnce() + Send + 'static) {
        match self.stage.wake.borrow().clone() {
            Some(wake) => _ = std::thread::spawn(move || {
                make();
                wake();
            }),
            None => make(),
        }
    }

    /// Keeps a frame on its way, to know how it ends.
    pub fn watch(&self, frame: &Retained<Commands>) {
        self.stage.frames.borrow_mut().push_back(frame.clone());
    }

    /// Whether a frame ended badly since last asked. macOS draws nothing more for a queue that
    /// had some of those, so there is a new one, without the programs that can be the cause.
    pub fn recover(&mut self) -> bool {
        let mut frames = self.stage.frames.borrow_mut();
        let mut failed = false;
        while let Some(status) = frames.front().map(|frame| frame.status()).filter(|status| *status == MTLCommandBufferStatus::Completed || *status == MTLCommandBufferStatus::Error) {
            failed |= status == MTLCommandBufferStatus::Error;
            frames.pop_front();
        }
        if !failed {
            return false;
        }
        frames.clear();
        drop(frames);
        let theirs = self.distrust();
        if let Some(queue) = self.device.newCommandQueue() {
            self.queue = queue;
        }
        theirs
    }

    /// The programs of a scene, each made once. Those that are new are made on a thread of their
    /// own where someone waits for the window, and right here where nobody does.
    pub fn learn(&self, programs: &[Arc<Shader>]) -> Vec<Slot> {
        let learn = |program: &Arc<Shader>| {
            let mut known = self.stage.programs.borrow_mut();
            if let Some(slot) = known.get(&program.source) {
                return Arc::clone(slot);
            }
            let slot = Arc::new(Mutex::new(State::Compiling));
            known.insert(Arc::clone(&program.source), Arc::clone(&slot));
            let (device, vertex, source, given) = (self.device.clone(), self.vertex.clone(), Arc::clone(&program.source), Arc::clone(&slot));
            let make = move || {
                let state = compile(&device, &vertex, &source).map_or_else(State::Failed, |(plain, blend)| State::Ready(plain, blend));
                if let Ok(mut slot) = given.lock() {
                    *slot = state;
                }
            };
            self.aside(make);
            slot
        };
        programs.iter().map(learn).collect()
    }

    /// Says what is wrong with a program, if anything is.
    pub fn check(&self, program: &Arc<Shader>) -> Result<(), String> {
        let slot = self.learn(std::slice::from_ref(program)).remove(0);
        match &*slot.lock().map_err(|_| "the compiler stopped")? {
            State::Failed(told) => Err(told.clone()),
            _ => Ok(()),
        }
    }

    /// Lets go of every program that was not made here: one of them stopped the GPU. Whether
    /// there was any.
    fn distrust(&self) -> bool {
        let programs = self.stage.programs.borrow();
        let ours: Vec<&str> = shader::ours().filter_map(|(name, ..)| shader::source(name)).collect();
        let mut some = false;
        for slot in programs.iter().filter(|(source, _)| !ours.contains(&&***source)).map(|(_, slot)| slot) {
            if let Ok(mut slot) = slot.lock() {
                some |= matches!(*slot, State::Ready(..));
                *slot = State::Failed("it took the GPU too long to draw: give its loops fewer steps".into());
            }
        }
        some
    }

    /// Clears a target and draws parts of a scene on it. The encoder is left open, for what goes
    /// over them. `beneath` draws on the ground, before the page.
    #[allow(clippy::too_many_arguments)]
    pub fn page(&self, commands: &Commands, target: &Texture2d, clear: [f32; 4], beneath: &dyn Fn(&Encoder), scene: &Upload, moment: &Moment, spans: &[Range<usize>], camera: Camera, size: (f64, f64)) -> Option<Encoder> {
        self.stage.pool.borrow_mut().turn();
        let show = Show { gpu: self, commands, beneath, scene, moment, poses: self.poses(moment.poses)? };
        show.draw(&Place { target, size, camera, apart: None }, spans, Some(clear))
    }
}

/// One scene on its way to a target.
struct Show<'a> {
    gpu: &'a Gpu,
    commands: &'a Commands,
    beneath: &'a dyn Fn(&Encoder),
    scene: &'a Upload,
    moment: &'a Moment<'a>,
    poses: Buffer,
}

fn covers(outer: &Range<usize>, cut: &Cut) -> bool {
    outer.start <= cut.prims.start as usize && cut.prims.end as usize <= outer.end
}

impl Show<'_> {
    /// `rect` of the page as pixels of a place, as far as they lie on it.
    fn pixels(&self, place: &Place, rect: [f32; 4], pose: u32) -> Option<[f64; 4]> {
        let mut corners = [[rect[0], rect[1]], [rect[2], rect[1]], [rect[0], rect[3]], [rect[2], rect[3]]];
        for corner in &mut corners {
            if let Some(pose) = self.moment.poses.get(pose as usize).filter(|_| pose != 0) {
                *corner = pose.place(*corner);
            }
            if let Some(apart) = place.apart {
                *corner = Pose { to: apart.back, ..Pose::REST }.place(*corner);
            }
        }
        let across = |axis: usize, from: f64, limit: f64| {
            let all = corners.map(|corner| f64::from(corner[axis]) * place.camera.zoom + from);
            (all.iter().copied().fold(f64::MAX, f64::min).clamp(0.0, limit), all.iter().copied().fold(f64::MIN, f64::max).clamp(0.0, limit))
        };
        let ((x0, x1), (y0, y1)) = (across(0, place.camera.x, place.size.0), across(1, place.camera.y, place.size.1));
        (x1 - x0 >= 1.0 && y1 - y0 >= 1.0).then_some([x0, y0, x1, y1])
    }

    /// The blur a layer has now, in units of the page.
    fn blur(&self, layer: &Layer) -> f32 {
        if layer.own { self.moment.poses.get(layer.pose as usize).map_or(0.0, Pose::blur) } else { layer.blur }
    }

    fn view(&self, place: &Place) -> View {
        let mut view = View::new(place.camera, place.size, self.moment.time);
        if let Some(apart) = place.apart {
            (view.undo, view.redo, view.turned) = (apart.back, apart.to, f32::from(u8::from(!apart.is_flat())));
            view.fade = 1.0 / apart.opacity().max(1e-3);
        }
        view
    }

    fn draw(&self, place: &Place, spans: &[Range<usize>], clear: Option<[f32; 4]>) -> Option<Encoder> {
        let cuts = &self.scene.cuts;
        // Layers come first: a pass cannot begin within another.
        let mut layers: HashMap<usize, Option<Made>> = HashMap::new();
        let mut at = 0;
        while at < cuts.len() {
            let cut = &cuts[at];
            at += 1;
            let What::Layer(layer) = &cut.what else { continue };
            if !spans.iter().any(|span| covers(span, cut)) || !self.is_apart(layer) {
                continue;
            }
            layers.insert(at - 1, self.apart(place, at - 1, layer));
            at += cuts[at..].iter().take_while(|inner| inner.prims.start < cut.prims.end).count();
        }
        let mut view = self.view(place);
        let mut encoder = self.gpu.pass(self.commands, place.target, clear)?;
        if place.apart.is_none() {
            (self.beneath)(&encoder);
        }
        self.bind(&encoder, &view)?;
        for span in spans {
            let mut from = span.start;
            let mut at = cuts.partition_point(|cut| (cut.prims.start as usize) < span.start);
            while let Some(cut) = cuts.get(at).filter(|cut| (cut.prims.start as usize) < span.end) {
                let (start, end) = (cut.prims.start as usize, cut.prims.end as usize);
                self.plain(&encoder, from..start);
                at += 1;
                from = end;
                match &cut.what {
                    What::Layer(layer) => match layers.get(&at.wrapping_sub(1)) {
                        // Without a blur there is nothing to it but what it holds.
                        None => from = start + 1,
                        Some(made) => {
                            for glass in self.glass(at - 1, layer) {
                                self.look(place, glass, &mut encoder, &mut view)?;
                            }
                            at += cuts[at..].iter().take_while(|inner| (inner.prims.start as usize) < end).count();
                            let Some((texture, region)) = made else { continue };
                            let behind = layer.program.and_then(|program| self.scene.programs.get(program as usize)).is_some_and(|(_, uses)| uses.behind);
                            let under = if behind { self.under(place, layer.rect, layer.pose, 0.0, &mut encoder, &mut view)? } else { None };
                            view.region = *region;
                            self.send(&encoder, &view);
                            self.see(&encoder, 0, texture);
                            self.with(&encoder, layer.program, layer.blend, start..start + 1);
                            self.free(under);
                        }
                    },
                    What::Blend => self.with(&encoder, None, true, start..end),
                    What::Program(_) | What::Behind(_) => self.look(place, at - 1, &mut encoder, &mut view)?,
                }
            }
            self.plain(&encoder, from..span.end);
        }
        layers.into_values().for_each(|made| self.free(made));
        Some(encoder)
    }

    /// Draws a program, or what is behind a layer, out of focus.
    fn look(&self, place: &Place, at: usize, encoder: &mut Encoder, view: &mut View) -> Option<()> {
        let (cut, rect, pose) = (&self.scene.cuts[at], self.scene.places[at], self.scene.poses[at]);
        let prims = cut.prims.start as usize..cut.prims.end as usize;
        match cut.what {
            What::Program(program) => {
                let under = if self.sees_behind(at) { self.under(place, rect, pose, 0.0, encoder, view)? } else { None };
                self.with(encoder, Some(program), self.scene.blends[at], prims);
                self.free(under);
            }
            What::Behind(deviation) => {
                let under = self.under(place, rect, pose, deviation, encoder, view)?;
                if under.is_some() {
                    self.plain(encoder, prims);
                }
                self.free(under);
            }
            What::Layer(_) | What::Blend => {}
        }
        Some(())
    }

    /// Whether what a cut draws is made of what lies under it.
    fn sees_behind(&self, at: usize) -> bool {
        match self.scene.cuts[at].what {
            What::Behind(_) => true,
            What::Program(program) => self.scene.programs.get(program as usize).is_some_and(|(_, uses)| uses.behind),
            What::Layer(_) | What::Blend => false,
        }
    }

    /// The glass a layer apart is itself made of. On its own texture nothing is behind it, so it
    /// goes on the target first, and the rest of the layer over it.
    fn glass(&self, at: usize, layer: &Layer) -> Range<usize> {
        let end = self.scene.cuts[at].prims.end;
        let own = |&cut: &usize| {
            self.scene.cuts.get(cut).is_some_and(|inner| inner.prims.start < end)
                && self.sees_behind(cut)
                && self.scene.poses[cut] == layer.pose
        };
        at + 1..at + 1 + (at + 1..).take_while(own).count()
    }

    fn free(&self, made: Option<Made>) {
        if let Some((texture, _)) = made {
            self.gpu.stage.pool.borrow_mut().give(texture);
        }
    }

    fn is_apart(&self, layer: &Layer) -> bool {
        !layer.only_blur || self.blur(layer) > 0.01
    }

    /// Draws a layer on a texture of its own, as large as what shows of it.
    fn apart(&self, place: &Place, at: usize, layer: &Layer) -> Option<Made> {
        let cut = &self.scene.cuts[at];
        let pose = self.moment.poses.get(layer.pose as usize)?;
        if layer.own && pose.opacity() <= 0.002 {
            return None;
        }
        let blur = f64::from(self.blur(layer));
        let seen = self.pixels(place, grown(layer.rect, (blur * 3.0) as f32), layer.pose)?;
        let flat = place.apart.map_or(layer.pose == 0 || pose.is_flat(), |apart| apart.to == pose.to);
        let whole = grown(layer.rect, (blur * 3.0) as f32).map(f64::from);
        // As sharp as it is seen, and with a wide blur far less.
        let mut zoom = place.camera.zoom * if flat { 1.0 } else { f64::from(pose.scale()).clamp(0.25, 3.0) };
        while blur * zoom > FINEST {
            zoom /= 2.0;
        }
        let around = if flat && layer.program.is_none() {
            // Only what is on the target, with what its blur takes from around it.
            let camera = place.camera;
            let more = blur * 3.0;
            let page = [(seen[0] - camera.x) / camera.zoom - more, (seen[1] - camera.y) / camera.zoom - more, (seen[2] - camera.x) / camera.zoom + more, (seen[3] - camera.y) / camera.zoom + more];
            [page[0].max(whole[0]), page[1].max(whole[1]), page[2].min(whole[2]), page[3].min(whole[3])]
        } else {
            whole
        };
        let longest = (around[2] - around[0]).max(around[3] - around[1]);
        zoom = zoom.min(LARGEST / longest.max(1e-3));
        // On the grid of the target's own pixels, so nothing is resampled at rest.
        let grid = |value: f64, origin: f64| (value * zoom + origin).floor() - origin;
        let origin = if flat { [place.camera.x, place.camera.y] } else { [0.0; 2] };
        let (left, top) = (grid(around[0], origin[0]), grid(around[1], origin[1]));
        let side = |low: f64, high: f64| ((high - low + 1.0) / STEP).ceil().max(1.0) * STEP;
        let (width, height) = (side(left, around[2] * zoom), side(top, around[3] * zoom));
        let region = [(left / zoom) as f32, (top / zoom) as f32, (width / zoom) as f32, (height / zoom) as f32];
        let take = || self.gpu.stage.pool.borrow_mut().take(&self.gpu.device, width as usize, height as usize, false);
        let target = take()?;
        let inner = Place { target: &target, size: (width, height), camera: Camera { x: -left, y: -top, zoom }, apart: Some(pose) };
        let mut inside = Vec::with_capacity(2);
        let mut from = cut.prims.start as usize + 1;
        for glass in self.glass(at, layer) {
            let glass = &self.scene.cuts[glass].prims;
            inside.push(from..glass.start as usize);
            from = glass.end as usize;
        }
        inside.push(from..cut.prims.end as usize);
        self.draw(&inner, &inside, Some([0.0; 4]))?.endEncoding();
        if blur * zoom <= 0.05 {
            return Some((target, region));
        }
        let (across, down) = (take()?, take()?);
        self.smear(&target, &across, [1.0 / width as f32, 0.0], (blur * zoom) as f32, 0, true);
        self.smear(&across, &down, [0.0, 1.0 / height as f32], (blur * zoom) as f32, 0, true);
        self.free(Some((target, region)));
        self.free(Some((across, region)));
        Some((down, region))
    }

    fn smear(&self, from: &Texture, to: &Texture, step: [f32; 2], deviation: f32, level: u32, open: bool) {
        #[repr(C)]
        struct Smear {
            step: [f32; 2],
            deviation: f32,
            level: f32,
        }
        let Some(encoder) = self.gpu.pass(self.commands, to, Some([0.0; 4])) else { return };
        let smear = Smear { step, deviation, level: level as f32 };
        encoder.setRenderPipelineState(&self.gpu.blur);
        // SAFETY: the sizes and places are those the shader declares.
        unsafe {
            encoder.setFragmentTexture_atIndex(Some(from), 0);
            encoder.setFragmentBytes_length_atIndex(NonNull::from(&smear).cast(), size_of::<Smear>(), 0);
            encoder.setFragmentBytes_length_atIndex(NonNull::from(&open).cast(), 1, 1);
            encoder.drawPrimitives_vertexStart_vertexCount(MTLPrimitiveType::Triangle, 0, 3);
        }
        encoder.endEncoding();
    }

    /// Takes what is on the target by now under a part of it, blurred by a deviation or, with
    /// none, sharp and in every smaller size. The pass ends for it and goes on in another. The
    /// first `None` is out of memory, the second that none of it shows.
    fn under(&self, place: &Place, rect: [f32; 4], pose: u32, deviation: f32, encoder: &mut Encoder, view: &mut View) -> Option<Option<Made>> {
        let scale = place.camera.zoom;
        let far = f64::from(deviation) * scale;
        let Some(seen) = self.pixels(place, rect, pose) else { return Some(None) };
        // Room for what a blur, or glass, takes from around it.
        let more = if deviation > 0.0 { far * 3.0 } else { 96.0 * scale };
        let low = |value: f64| (((value - more) / STEP).floor() * STEP).max(0.0);
        let high = |value: f64, limit: f64| (((value + more) / STEP).ceil() * STEP).min(limit);
        let (x, y) = (low(seen[0]), low(seen[1]));
        let (width, height) = (high(seen[2], place.size.0.floor()) - x, high(seen[3], place.size.1.floor()) - y);
        if width < 1.0 || height < 1.0 {
            return Some(None);
        }
        encoder.endEncoding();
        let pool = &self.gpu.stage.pool;
        let copy = pool.borrow_mut().take(&self.gpu.device, width as usize, height as usize, true)?;
        let blit = self.commands.blitCommandEncoder()?;
        // SAFETY: the region lies on the target, as clamped above, and the copy is its size.
        unsafe {
            blit.copyFromTexture_sourceSlice_sourceLevel_sourceOrigin_sourceSize_toTexture_destinationSlice_destinationLevel_destinationOrigin(
                place.target,
                0,
                0,
                MTLOrigin { x: x as usize, y: y as usize, z: 0 },
                MTLSize { width: width as usize, height: height as usize, depth: 1 },
                &copy,
                0,
                0,
                MTLOrigin { x: 0, y: 0, z: 0 },
            );
        }
        if copy.mipmapLevelCount() > 1 {
            blit.generateMipmapsForTexture(&copy);
        }
        blit.endEncoding();
        let region = [x as f32, y as f32, width as f32, height as f32];
        let made = if deviation > 0.0 {
            let (mut level, mut by) = (0u32, 1.0);
            while far / by > FINEST && (level as usize) < copy.mipmapLevelCount() - 1 {
                (level, by) = (level + 1, by * 2.0);
            }
            let (small_w, small_h) = ((width / by).ceil(), (height / by).ceil());
            let take = || pool.borrow_mut().take(&self.gpu.device, small_w as usize, small_h as usize, false);
            let (across, down) = (take()?, take()?);
            self.smear(&copy, &across, [1.0 / small_w as f32, 0.0], (far / by) as f32, level, false);
            self.smear(&across, &down, [0.0, 1.0 / small_h as f32], (far / by) as f32, 0, false);
            self.free(Some((copy, region)));
            self.free(Some((across, region)));
            down
        } else {
            copy
        };
        *encoder = self.gpu.pass(self.commands, place.target, None)?;
        view.under = region;
        self.bind(encoder, view)?;
        self.see(encoder, 1, &made);
        Some(Some((made, region)))
    }

    fn bind(&self, encoder: &Encoder, view: &View) -> Option<()> {
        self.gpu.bind(encoder, self.scene, &self.poses, view)
    }

    fn send(&self, encoder: &Encoder, view: &View) {
        self.gpu.send(encoder, view);
    }

    fn see(&self, encoder: &Encoder, at: usize, texture: &Texture) {
        // SAFETY: the shader has a texture at both places.
        unsafe { encoder.setFragmentTexture_atIndex(Some(texture), at) };
    }

    fn plain(&self, encoder: &Encoder, range: Range<usize>) {
        self.gpu.instances(encoder, self.scene, range);
    }

    /// Draws with a program, or with what blends, and goes back to the usual one.
    fn with(&self, encoder: &Encoder, program: Option<u32>, blends: bool, range: Range<usize>) {
        let slot = program.and_then(|program| self.scene.programs.get(program as usize)).and_then(|(slot, _)| slot.lock().ok());
        let own = match slot.as_deref() {
            Some(State::Ready(plain, blend)) => Some(if blends { blend } else { plain }),
            _ => blends.then_some(&self.gpu.blend),
        };
        if let Some(own) = own {
            encoder.setRenderPipelineState(own);
        }
        self.plain(encoder, range);
        if own.is_some() {
            encoder.setRenderPipelineState(&self.gpu.pipeline);
        }
    }
}

fn grown([x0, y0, x1, y1]: [f32; 4], by: f32) -> [f32; 4] {
    [x0 - by, y0 - by, x1 + by, y1 + by]
}
