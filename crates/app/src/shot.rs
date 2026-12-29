//! Renders layers to PNG without a window.

use std::path::Path;

use fastpencil_core::page::{self, NONE, Page, Rgba};
use fastpencil_core::rig::{self, Pose, Take};
use fastpencil_core::shader;
use fastpencil_core::{FigFile, scene, select};
use objc2_metal::{MTLCommandBuffer, MTLCommandEncoder, MTLCommandQueue, MTLStorageMode, MTLTextureUsage};

use crate::doc::bounds;
use crate::gpu::{self, Camera, Gpu};
use crate::images::{self, Pixels};
use fastpencil_core::life::SETTLED;
use crate::stage::{Moment, State};

/// The largest side a texture may have.
const LIMIT: f64 = 16384.0;

/// The most frames a film has.
const FRAMES: usize = 24;

/// How the pictures of a call are taken.
#[derive(Default)]
struct Setting<'a> {
    bg: Option<Rgba>,
    at: Option<f32>,
    hover: Option<&'a str>,
    press: Option<&'a str>,
    film: Option<usize>,
}

/// `--shot <file> <scale> [--bg <#RRGGBB>] [--at <s>] [--hover <node>] [--press <node>]
/// [--film <frames>] (<node> <out.png>)…`. A film goes up to the moment `--at`
/// says, or through all that happens, and says the time of each frame, in ms.
pub fn run(file: &Path, scale: f64, mut wanted: &[&str]) -> Result<(), String> {
    let mut set = Setting::default();
    let id = |text: &str| select::parse_id(select::holder(text)).ok_or_else(|| format!("{text} is not a node id"));
    while let [flag, value, rest @ ..] = wanted
        && flag.starts_with("--")
    {
        let wrong = || format!("{flag} {value}: not a value it takes");
        match *flag {
            "--bg" => set.bg = Some(fastpencil_core::edit::hex(value).ok_or_else(|| format!("{value} is not a color"))?),
            "--at" => set.at = Some(value.parse().map_err(|_| wrong())?),
            "--film" => set.film = Some(value.parse::<usize>().map_err(|_| wrong())?.clamp(2, FRAMES)),
            "--hover" => set.hover = Some(value),
            "--press" => set.press = Some(value),
            _ => return Err(format!("no flag {flag}")),
        }
        wanted = rest;
    }
    let file = FigFile::open(file).map_err(|error| error.to_string())?;
    let variables = page::variables(&file);
    let gpu = Gpu::new()?;
    let mut built: Option<(usize, Page)> = None;
    for &[wanted, to] in wanted.as_chunks::<2>().0 {
        // Several layers of one page are joined by `+`, and drawn as they are placed on it.
        let ids: Vec<&str> = wanted.split('+').collect();
        let guid = id(ids[0])?;
        let index = &file.doc.index;
        // The page above the node, so only that one is built.
        let mut above = index.find(guid).ok_or_else(|| format!("the file has no node {wanted}"))?;
        while index.records[above].ty != index.ids.canvas {
            above = index.find(index.records[above].parent).ok_or_else(|| format!("{wanted} is on no page"))?;
        }
        let at = index.pages.iter().position(|&page| page == above).ok_or("the page is missing")?;
        if built.as_ref().is_none_or(|(known, _)| *known != at) {
            built = Some((at, page::build(&file, &variables, at).map_err(|error| error.to_string())?));
        }
        let Some((_, page)) = &built else { continue };
        let find = |id: &str| select::find(std::slice::from_ref(page), id).map(|(_, node)| node).map_err(|error| error.to_string());
        let nodes: Vec<u32> = if guid == page.guid { Vec::new() } else { ids.iter().map(|id| find(id)).collect::<Result<_, _>>()? };
        let take = Take { at: set.at, hover: set.hover.map(find).transpose()?, press: set.press.map(find).transpose()? };
        // What is named is drawn, also when it is a variant that is not shown now.
        let hidden: Vec<u32> = nodes.iter().flat_map(|&node| page.ancestry(node)).filter(|&node| !page.nodes[node as usize].visible).collect();
        let shown = (!hidden.is_empty()).then(|| {
            let mut page = page.clone();
            hidden.iter().for_each(|&node| page.nodes[node as usize].visible = true);
            page
        });
        let page = shown.as_ref().unwrap_or(page);
        let mut sheet = Sheet::new(&gpu, &file, page, &nodes)?;
        let Some(frames) = set.film else {
            sheet.take(take);
            write(&mut sheet.whole(&nodes, scale, set.bg)?, to.as_ref())?;
            continue;
        };
        let length = set.at.unwrap_or_else(|| take.length(page, &sheet.scene.joints, &nodes));
        let times: Vec<f32> = (0..frames).map(|frame| length * frame as f32 / (frames - 1) as f32).collect();
        let mut film = Vec::with_capacity(frames);
        for &at in &times {
            sheet.take(Take { at: Some(at), ..take });
            film.push(sheet.whole(&nodes, scale, set.bg)?);
        }
        write(&mut images::tiled(&film), to.as_ref())?;
        println!("{}", times.iter().map(|time| format!("{:.0}", time * 1e3)).collect::<Vec<_>>().join(" "));
    }
    Ok(())
}

/// `--check`: whether programs, as a design keeps them and with a 0 byte between, compile and
/// can be drawn. What is wrong with one is an error, by its own lines.
pub fn check(text: &str) -> Result<(), String> {
    let gpu = Gpu::new()?;
    let folder = std::env::temp_dir().join(format!("fastpencil-check-{}", std::process::id()));
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let texts = text.split('\0').filter(|text| !text.trim().is_empty()).enumerate();
    let wrong: Vec<String> = texts.filter_map(|(at, text)| tried(&gpu, text, &folder.join(at.to_string())).err()).collect();
    let _ = std::fs::remove_dir_all(&folder);
    if wrong.is_empty() { Ok(()) } else { Err(wrong.join("\n")) }
}

/// Draws a program once, on a design of its own: one that never ends has to be found out here
/// and not in a window.
fn tried(gpu: &Gpu, text: &str, folder: &Path) -> Result<(), String> {
    let said = |error: fastpencil_core::Error| error.to_string();
    let shader = std::sync::Arc::new(shader::Shader::saved(text).map_err(said)?);
    let told = |told: String| format!("shader {} {told}", shader.name);
    gpu.check(&shader).map_err(|lines| told(format!("does not compile:\n    {}", lines.trim().replace('\n', "\n    "))))?;
    std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
    let (design, program) = (folder.join("check.fig"), folder.join("check.glsl"));
    std::fs::write(&program, &*shader.source).map_err(|error| error.to_string())?;
    FigFile::create(&design).map_err(said)?;
    let mut file = FigFile::open(&design).map_err(said)?;
    let script = format!("new frame Check in \"Page 1\" w=512 h=512 fill=#808080 shader=\"{}\"", program.display());
    fastpencil_core::edit::run(&mut file, &script).map_err(said)?;
    let page = page::build(&file, &page::variables(&file), 0).map_err(said)?;
    let sheet = Sheet::new(gpu, &file, &page, &[0])?;
    sheet.whole(&[0], 1.0, None).map(drop).map_err(|_| told("takes the GPU too long to draw: give its loops an end, and fewer steps".into()))
}

/// A page ready to be drawn from, as many times as there are pictures to make.
pub struct Sheet<'a> {
    gpu: &'a Gpu,
    page: &'a Page,
    scene: scene::Scene,
    upload: gpu::Upload,
    poses: Vec<Pose>,
    time: f32,
}

impl<'a> Sheet<'a> {
    /// With the images that `nodes` show, or all of them.
    pub fn new(gpu: &'a Gpu, file: &FigFile, page: &'a Page, nodes: &[u32]) -> Result<Self, String> {
        Self::with(gpu, file, page, nodes, 4096)
    }

    /// As [`Self::new`], with images no larger than `most` pixels.
    pub fn with(gpu: &'a Gpu, file: &FigFile, page: &'a Page, nodes: &[u32], most: usize) -> Result<Self, String> {
        let scene = scene::build(file, page, &mut scene::Glyphs::default());
        let mut upload = gpu.upload(&scene).ok_or("out of graphics memory")?;
        for told in upload.programs.iter().filter_map(|(slot, _)| if let State::Failed(told) = &*slot.lock().ok()? { Some(told.trim().to_owned()) } else { None }) {
            eprintln!("a shader does not compile, so its colors are drawn as a gradient:\n    {told}");
        }
        let several = nodes.len() != 1;
        let shown = |prim: usize| several || nodes.iter().any(|&node| scene.spans[node as usize].contains(&(prim as u32)));
        let mut used = vec![false; scene.images.len()];
        for (_, prim) in scene.prims.iter().enumerate().filter(|(at, prim)| prim.paint_kind == 2 && shown(*at)) {
            used[scene.words[prim.paint as usize] as usize] = true;
        }
        for (at, hash) in scene.images.iter().enumerate().filter(|(at, _)| used[*at]) {
            let pixels = file.image(hash).and_then(|data| images::decode(&data, most));
            if let Some(texture) = pixels.and_then(|pixels| images::upload(gpu, &pixels)) {
                upload.set_image(at, texture);
            }
        }
        let mut sheet = Self { gpu, page, scene, upload, poses: Vec::new(), time: SETTLED };
        sheet.take(Take::default());
        Ok(sheet)
    }

    /// Goes to another moment.
    pub fn take(&mut self, take: Take) {
        self.poses = rig::poses(&self.scene.joints, |joint| take.now(self.page, joint));
        self.time = take.at.unwrap_or(SETTLED);
    }

    /// One layer over nothing, several as the page shows them or, with none, all of the page.
    fn whole(&self, nodes: &[u32], scale: f64, bg: Option<Rgba>) -> Result<Pixels, String> {
        if let &[node] = nodes {
            return self.print(bounds(self.page, node), std::slice::from_ref(&self.span(node)), bg.unwrap_or([0.0; 4]), scale);
        }
        let all: Vec<u32> = if nodes.is_empty() { self.page.children(NONE).collect() } else { nodes.to_vec() };
        let rect = self.around(&all).ok_or("the page is empty")?;
        self.print(rect, std::slice::from_ref(&(0..usize::MAX)), bg.unwrap_or(self.page.background), scale)
    }

    fn span(&self, node: u32) -> std::ops::Range<usize> {
        let span = &self.scene.spans[node as usize];
        span.start as usize..span.end as usize
    }

    fn around(&self, nodes: &[u32]) -> Option<kurbo::Rect> {
        nodes.iter().map(|&node| bounds(self.page, node)).reduce(|a, b| a.union(b))
    }

    /// Some layers where they lie, over nothing, and nothing else of the page.
    pub fn only(&self, nodes: &[u32], scale: f64) -> Result<Pixels, String> {
        let mut spans: Vec<_> = nodes.iter().map(|&node| self.span(node)).collect();
        spans.sort_by_key(|span| (span.start, std::cmp::Reverse(span.end)));
        // One picked with the layer around it is drawn with that.
        let mut end = 0;
        spans.retain(|span| {
            let further = span.end > end;
            end = end.max(span.end);
            further
        });
        self.print(self.around(nodes).ok_or("nothing to draw")?, &spans, [0.0; 4], scale)
    }

    /// All that shows in a part of the page.
    pub fn part(&self, rect: kurbo::Rect, scale: f64) -> Result<Pixels, String> {
        self.print(rect, std::slice::from_ref(&(0..usize::MAX)), [0.0; 4], scale)
    }

    fn print(&self, rect: kurbo::Rect, spans: &[std::ops::Range<usize>], clear: [f32; 4], scale: f64) -> Result<Pixels, String> {
        let zoom = scale.min(LIMIT / rect.width().max(rect.height()).max(1.0));
        let (width, height) = ((rect.width() * zoom).ceil().max(1.0), (rect.height() * zoom).ceil().max(1.0));
        let gpu = self.gpu;
        let target = gpu::texture(&gpu.device, width as usize, height as usize, false, MTLTextureUsage::RenderTarget, MTLStorageMode::Shared)?;
        let commands = gpu.queue.commandBuffer().ok_or("Metal gave no command buffer")?;
        let camera = Camera { x: -rect.x0 * zoom, y: -rect.y0 * zoom, zoom };
        let moment = Moment { poses: &self.poses, time: self.time };
        let encoder = gpu.page(&commands, &target, clear, &|_| {}, &self.upload, &moment, spans, camera, (width, height)).ok_or("Metal gave no encoder")?;
        encoder.endEncoding();
        commands.commit();
        commands.waitUntilCompleted();
        if let Some(error) = commands.error() {
            return Err(error.to_string());
        }
        Ok(pixels(&target, width as usize, height as usize))
    }
}

pub fn pixels(target: &gpu::Texture, width: usize, height: usize) -> Pixels {
    Pixels { width, height, bytes: gpu::read(target, width, height) }
}

pub fn write(pixels: &mut Pixels, to: &Path) -> Result<(), String> {
    let png = images::png(pixels).ok_or("ImageIO refused the picture")?;
    std::fs::write(to, png).map_err(|error| format!("{}: {error}", to.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn design(name: &str, script: &str) -> (std::path::PathBuf, FigFile) {
        let path = std::env::temp_dir().join(format!("fastpencil-shot-{}-{name}.fig", std::process::id()));
        let _ = std::fs::remove_file(&path);
        FigFile::create(&path).unwrap();
        let mut file = FigFile::open(&path).unwrap();
        fastpencil_core::edit::run(&mut file, script).unwrap();
        (path, file)
    }

    /// Red first, though they are kept blue first.
    fn pixel(picture: &Pixels, x: usize, y: usize) -> [u8; 4] {
        let at = (y * picture.width + x) * 4;
        [2, 1, 0, 3].map(|channel| picture.bytes[at + channel])
    }

    #[test]
    fn every_shader_of_ours_compiles_and_draws() {
        let mut script = String::from("new frame Board in \"Page 1\" w=2000 h=800 fill=#336699");
        for (at, (name, ..)) in shader::ours().enumerate() {
            script += &format!("; new frame \"{name}\" in @1 x={} y={} w=96 h=96 fill=#EC4899 shader={name}", at % 16 * 100, at / 16 * 100);
        }
        let (path, file) = design("ours", &script);
        let gpu = Gpu::new().unwrap();
        let page = page::build(&file, &page::variables(&file), 0).unwrap();
        for (name, ..) in shader::ours() {
            let shader = std::sync::Arc::new(shader::Shader::written(name).unwrap());
            gpu.check(&shader).unwrap_or_else(|told| panic!("{name}: {told}"));
        }
        let mut sheet = Sheet::new(&gpu, &file, &page, &[0]).unwrap();
        let hovered: Vec<Pixels> = [None, Some(1.0)].into_iter().map(|at| {
            sheet.take(Take { at, ..Take::default() });
            sheet.whole(&[0], 1.0, None).unwrap()
        }).collect();
        let changed = hovered[0].bytes.iter().zip(&hovered[1].bytes).filter(|(a, b)| a != b).count();
        assert!(changed > 100_000, "{changed}");
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn all_that_glsl_has_and_metal_has_not_is_understood() {
        let gpu = Gpu::new().unwrap();
        let programs = [
            // Words Metal keeps for itself, and names of ours.
            "uniform float level = 1.0; float half(float vertex) { return vertex * 0.5; } vec4 paint(vec2 uv) { float bias = half(level); return vec4(vec3(bias), 1.0); }",
            "const int N = 3; const float W[3] = float[3](0.1, 0.2, 0.7); vec4 paint(vec2 uv) { float s = 0.0; for (int i = 0; i < N; i++) s += W[i] * mod(uv.x, 0.3); return vec4(s); }",
            "void turn(inout vec2 p, in float a, out float far) { p *= rot(a); far = length(p); } vec4 paint(vec2 uv) { float d; turn(uv, atan(uv.y, uv.x) + atan(1.0), d); return vec4(uv, d, 1.0); }",
            "#define PI 3.14159\n#define S(a, b, t) smoothstep(a, b, t)\nvec4 paint(vec2 uv) { return vec4(S(0.0, 1.0, sin(uv.x * PI)), fwidth(uv.x), inversesqrt(4.0), 1.0); }",
            "struct Ray { vec3 o; vec3 d; }; float map(vec3 p) { return length(p) - 1.0; } vec4 paint(vec2 uv) { Ray r = Ray(vec3(0.0, 0.0, -3.0), normalize(vec3(uv - 0.5, 1.0))); float t = 0.0; for (int i = 0; i < 32; i++) t += map(r.o + r.d * t); return vec4(vec3(t / 6.0), 1.0); }",
            "void mainImage(out vec4 fragColor, in vec2 fragCoord) { vec2 uv = fragCoord / iResolution.xy; vec3 col = 0.5 + 0.5 * cos(iTime + uv.xyx + vec3(0, 2, 4)); fragColor = vec4(col, 1.0); }",
            "vec4 paint(vec2 uv) { vec4 a = content(uv + noise(uv * 9.0) * 0.1); return mix(a, behind(uv, 8.0), hover); }",
        ];
        for program in programs {
            let shader = std::sync::Arc::new(shader::Shader::written(program).unwrap());
            gpu.check(&shader).unwrap_or_else(|told| panic!("{program}\n{told}"));
        }
        let wrong = check("mine \nvec4 paint(vec2 uv) {\n  return vec4(uvv, 0.0, 1.0);\n}").unwrap_err();
        assert!(wrong.contains("mine") && wrong.contains("line 2") && wrong.contains("uvv"), "{wrong}");
    }

    #[test]
    fn glass_that_comes_into_focus_shows_what_is_behind_it() {
        for glass in ["backdrop=8 fill=#FFFFFF10", "shader=\"vec4 paint(vec2 uv) { return behind(uv, 4.0); }\""] {
            let (path, file) = design("focus", &format!("new frame Board in \"Page 1\" w=300 h=100 fill=#4080FF; new frame Pill in @1 x=50 y=20 w=200 h=60 {glass} enter=\"opacity=0 blur=8 100ms linear\""));
            let gpu = Gpu::new().unwrap();
            let page = page::build(&file, &page::variables(&file), 0).unwrap();
            let mut sheet = Sheet::new(&gpu, &file, &page, &[0]).unwrap();
            for at in [0.02, 0.05, 0.09, 1.0] {
                sheet.take(Take { at: Some(at), hover: None, press: None });
                let [r, g, b, _] = pixel(&sheet.whole(&[0], 1.0, None).unwrap(), 150, 50);
                assert!(r.abs_diff(0x40) < 14 && g.abs_diff(0x80) < 14 && b > 240, "{glass} at {at}: {r} {g} {b}");
            }
            std::fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn a_moment_is_drawn_as_it_is_then() {
        let (path, file) = design("moment", "new frame Board in \"Page 1\" w=300 h=100 fill=#FFFFFF; new rect Box in @1 x=0 y=25 w=50 h=50 fill=#FF0000 hover=\"x=200 fill=#0000FF 100ms linear\"; new rect Glass in @1 x=100 y=0 w=100 h=100 fill=#FFFFFF00 backdrop=8; new rect Dark in @1 x=125 y=40 w=20 h=20 fill=#808080 blend=multiply");
        let gpu = Gpu::new().unwrap();
        let page = page::build(&file, &page::variables(&file), 0).unwrap();
        let mut sheet = Sheet::new(&gpu, &file, &page, &[0]).unwrap();
        let mut drawn = |at: Option<f32>, hover: bool| {
            sheet.take(Take { at, hover: hover.then_some(1), press: None });
            sheet.whole(&[0], 1.0, None).unwrap()
        };
        let still = drawn(None, false);
        assert_eq!((pixel(&still, 25, 50), pixel(&still, 225, 50)), ([255, 0, 0, 255], [255; 4]));
        let half = drawn(Some(0.05), true);
        let [r, g, b, _] = pixel(&half, 125, 30);
        // Half way it is under the glass, purple, with some of the white around it.
        assert!(r.abs_diff(b) < 3 && (130..190).contains(&r) && (30..110).contains(&g), "{r} {g} {b}");
        assert_eq!(pixel(&half, 25, 50), [255; 4]);
        let [dark, ..] = pixel(&half, 135, 50);
        assert!((50..80).contains(&dark), "{dark}");
        let done = drawn(None, true);
        assert_eq!((pixel(&done, 25, 50), pixel(&done, 225, 50)), ([255; 4], [0, 0, 255, 255]));
        std::fs::remove_file(path).unwrap();
    }
}
