//! The start screen's picture. It is drawn on a texture of its own, again only when it moved,
//! so a scroll over it costs one copy; and it is not there, nor its programs, until that screen
//! is.

use std::ptr::NonNull;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use objc2::runtime::ProtocolObject;
use objc2_foundation::NSString;
use objc2_metal::*;

use crate::gpu::{self, Device, FORMAT, Pipeline, Texture};
use crate::stage::Encoder;
use crate::ui::GROUND;
use crate::viewer::Viewer;

/// How long it moves for whoever comes to the start screen, and how long it takes to come to rest.
const AWAKE: f32 = 2.0;
const SETTLES: f32 = 0.6;
/// Its first moment, and the one shown with less motion.
const FIRST: f32 = 3.0;
/// The rows of the land, as the shader sets them.
const ROWS: usize = 64;
const FARTHEST: f64 = 0.75 + 63.0 * 0.055 + 63.0 * 63.0 * 0.0009;
/// As `hero.metal` has them: the pencil's angle and its place, from the middle.
const ANGLE: f64 = 2.52;
const PLACE: (f64, f64) = (0.215, -0.19);

/// The picture's own time, which stops when nothing is left to say.
pub struct Drift {
    pub time: f32,
    pub hover: f32,
    speed: f32,
    began: Option<Instant>,
    last: Instant,
}

impl Default for Drift {
    fn default() -> Self {
        Self { time: FIRST, hover: 0.0, speed: 0.0, began: None, last: Instant::now() }
    }
}

impl Drift {
    /// Whether the screen it is on was shown yet.
    fn begin(&mut self) {
        if self.began.is_none() {
            (self.began, self.last, self.speed) = (Some(Instant::now()), Instant::now(), 1.0);
        }
    }

    /// Greets again the next time the screen is shown.
    pub fn rest(&mut self) {
        (self.began, self.speed) = (None, 0.0);
    }

    /// Goes on, as long as there is work, a pointer over it, or it has just come; whether it moved.
    pub fn step(&mut self, works: bool, over: bool) -> bool {
        let Some(began) = self.began else { return false };
        let passed = std::mem::replace(&mut self.last, Instant::now()).elapsed().as_secs_f32().min(0.1);
        let goes = works || over || began.elapsed().as_secs_f32() < AWAKE;
        let toward = |from: f32, to: f32| from + (to - from).clamp(-passed / SETTLES, passed / SETTLES);
        self.speed = toward(self.speed, f32::from(u8::from(goes)));
        self.hover = toward(self.hover, f32::from(u8::from(over)));
        self.time += passed * self.speed;
        self.speed > 0.0 || self.hover > 0.0
    }
}

/// Whether a point of a window that size is on the pencil.
pub fn covers((w, h): (f64, f64), (x, y): (f64, f64)) -> bool {
    let unit = h / 3.3;
    let from = kurbo::Vec2::new(x - w * (0.5 + PLACE.0), y - h * (0.5 + PLACE.1)) / unit;
    let axis = kurbo::Vec2::from_angle(ANGLE);
    from.cross(axis).abs() < 0.46 && (-3.0..2.7).contains(&from.dot(axis))
}

/// The layout is the shader's.
#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
struct Shot {
    size: [f32; 2],
    mouse: [f32; 2],
    time: f32,
    hover: f32,
    scale: f32,
    veil: f32,
}

struct Made {
    land: Pipeline,
    pencil: Pipeline,
    show: Pipeline,
}

#[derive(Default)]
pub struct Hero {
    made: Arc<Mutex<Option<Made>>>,
    asked: bool,
    picture: Option<(Texture, Shot)>,
}

fn compile(device: &Device) -> Result<Made, String> {
    let source = NSString::from_str(&format!("{}{}", include_str!("shader.metal"), include_str!("hero.metal")));
    let library = device.newLibraryWithSource_options_error(&source, None).map_err(|error| error.to_string())?;
    let function = |name: &str| library.newFunctionWithName(&NSString::from_str(name)).ok_or_else(|| format!("there is no {name}"));
    let made = |vertex: &str, fragment: &str, brightest: bool| {
        let descriptor = MTLRenderPipelineDescriptor::new();
        descriptor.setVertexFunction(Some(&*function(vertex)?));
        descriptor.setFragmentFunction(Some(&*function(fragment)?));
        // SAFETY: attachment 0 always exists.
        let target = unsafe { descriptor.colorAttachments().objectAtIndexedSubscript(0) };
        target.setPixelFormat(FORMAT);
        if brightest {
            // Of points one over the other the brightest shows.
            target.setBlendingEnabled(true);
            target.setRgbBlendOperation(MTLBlendOperation::Max);
            target.setAlphaBlendOperation(MTLBlendOperation::Max);
        }
        device.newRenderPipelineStateWithDescriptor_error(&descriptor).map_err(|error| error.to_string())
    };
    Ok(Made { land: made("land_vertex", "land_fragment", true)?, pencil: made("pencil_vertex", "pencil_fragment", false)?, show: made("blur_vertex", "show_fragment", false)? })
}

fn tell(encoder: &Encoder, shot: &Shot) {
    let (bytes, size) = (NonNull::from(shot).cast(), size_of::<Shot>());
    // SAFETY: the bytes are a `Shot`, which is what the functions take there.
    unsafe {
        encoder.setVertexBytes_length_atIndex(bytes, size, 0);
        encoder.setFragmentBytes_length_atIndex(bytes, size, 0);
    }
}

impl Hero {
    /// Draws the picture if the start screen is shown and it is not as it should be by now, and
    /// lets go of it on any other.
    pub fn prepare(&mut self, viewer: &mut Viewer, commands: &ProtocolObject<dyn MTLCommandBuffer>) {
        if viewer.active.is_some() {
            self.picture = None;
            return;
        }
        // Not beside the first frame, which it would slow: once the workspaces are looked through.
        if viewer.looked && !std::mem::replace(&mut self.asked, true) {
            let (device, slot) = (viewer.gpu.device.clone(), Arc::clone(&self.made));
            viewer.gpu.aside(move || {
                if let (Ok(made), Ok(mut slot)) = (compile(&device), slot.lock()) {
                    *slot = Some(made);
                }
            });
        }
        let Ok(made) = self.made.lock() else { return };
        let Some(made) = made.as_ref() else { return };
        viewer.drift.begin();
        let ((w, h), scale, drift) = (viewer.size, viewer.scale, &viewer.drift);
        let shot = Shot {
            size: [w as f32, h as f32],
            mouse: if drift.hover > 0.0 { [(viewer.mouse.0 / w) as f32, (viewer.mouse.1 / h) as f32] } else { [0.5; 2] },
            // Sixty times a second is all it moves, whatever else does.
            time: (drift.time * 60.0).floor() / 60.0,
            hover: drift.hover,
            scale: scale as f32,
            veil: 1.0,
        };
        if self.picture.as_ref().is_some_and(|(_, last)| *last == shot) {
            return;
        }
        let (wide, tall) = ((w * scale).round() as usize, (h * scale).round() as usize);
        let kept = self.picture.take().map(|(texture, _)| texture).filter(|texture| (texture.width(), texture.height()) == (wide, tall));
        let usage = MTLTextureUsage::RenderTarget | MTLTextureUsage::ShaderRead;
        let Some(texture) = kept.or_else(|| gpu::texture(&viewer.gpu.device, wide, tall, false, usage, MTLStorageMode::Private).ok()) else { return };
        let Some(encoder) = viewer.gpu.pass(commands, &texture, Some(GROUND)) else { return };
        tell(&encoder, &shot);
        let across = (((w / h * FARTHEST / 0.045) as u32 + 4) & !1).max(2);
        encoder.setRenderPipelineState(&made.land);
        // SAFETY: the bytes are a number, which the function takes there; the rest are counts.
        unsafe {
            encoder.setVertexBytes_length_atIndex(NonNull::from(&across).cast(), size_of::<u32>(), 1);
            encoder.drawPrimitives_vertexStart_vertexCount_instanceCount(MTLPrimitiveType::TriangleStrip, 0, 4, across as usize * ROWS);
            encoder.setRenderPipelineState(&made.pencil);
            encoder.drawPrimitives_vertexStart_vertexCount(MTLPrimitiveType::TriangleStrip, 0, 4);
        }
        encoder.endEncoding();
        self.picture = Some((texture, shot));
    }

    /// Puts it on the ground, `veil` of it showing.
    pub fn show(&self, encoder: &Encoder, veil: f32) {
        let (Ok(made), Some((texture, shot))) = (self.made.lock(), &self.picture) else { return };
        let Some(made) = made.as_ref().filter(|_| veil > 0.0) else { return };
        encoder.setRenderPipelineState(&made.show);
        tell(encoder, &Shot { veil, ..*shot });
        // SAFETY: the function has a texture there, and draws one triangle.
        unsafe {
            encoder.setFragmentTexture_atIndex(Some(texture), 0);
            encoder.drawPrimitives_vertexStart_vertexCount(MTLPrimitiveType::Triangle, 0, 3);
        }
    }

    #[cfg(test)]
    pub fn is_there(&self) -> bool {
        self.picture.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_moves_for_a_while_and_then_not_at_all() {
        let mut drift = Drift::default();
        assert!(!drift.step(true, true), "nobody has seen it yet");
        drift.begin();
        assert!(drift.step(false, false));
        drift.began = Instant::now().checked_sub(std::time::Duration::from_secs(3));
        for _ in 0..12 {
            drift.last = Instant::now().checked_sub(std::time::Duration::from_millis(100)).unwrap();
            drift.step(false, false);
        }
        let still = drift.time;
        assert!(!drift.step(false, false) && drift.time == still);
        assert!(drift.step(true, false));
        drift.last = Instant::now().checked_sub(std::time::Duration::from_millis(50)).unwrap();
        assert!(drift.step(true, false) && drift.time > still);
    }

    #[test]
    fn the_pointer_is_on_the_pencil_only_there() {
        let window = (1440.0, 900.0);
        assert!(covers(window, (1000.0, 280.0)) && covers(window, (620.0, 560.0)));
        assert!(!covers(window, (300.0, 300.0)) && !covers(window, (1200.0, 700.0)));
    }
}
