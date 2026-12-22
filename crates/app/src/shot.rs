//! Renders layers to PNG without a window.

use std::path::Path;

use fastpencil_core::page::{self, NONE, Page, Rgba};
use fastpencil_core::{FigFile, scene, select};
use objc2_metal::{MTLCommandBuffer, MTLCommandEncoder, MTLCommandQueue, MTLStorageMode, MTLTextureUsage};

use crate::doc::bounds;
use crate::gpu::{self, Camera, Gpu};
use crate::images::{self, Pixels};

/// The largest side a texture may have.
const LIMIT: f64 = 16384.0;

/// `--shot <file> <scale> [--bg <#RRGGBB>] (<node> <out.png>)…`
pub fn run(file: &Path, scale: f64, wanted: &[&str]) -> Result<(), String> {
    let (bg, wanted) = match wanted {
        ["--bg", color, rest @ ..] => (Some(fastpencil_core::edit::hex(color).ok_or_else(|| format!("{color} is not a color"))?), rest),
        _ => (None, wanted),
    };
    let file = FigFile::open(file).map_err(|error| error.to_string())?;
    let variables = page::variables(&file);
    let gpu = Gpu::new()?;
    let mut built: Option<(usize, Page)> = None;
    for &[wanted, to] in wanted.as_chunks::<2>().0 {
        // Several layers of one page are joined by `+`, and drawn as they are placed on it.
        let ids: Vec<&str> = wanted.split('+').collect();
        let guid = select::parse_id(select::holder(ids[0])).ok_or_else(|| format!("{wanted} is not a node id"))?;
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
        let nodes: Vec<u32> = match page.guid == guid {
            true => Vec::new(),
            false => ids.iter().map(|id| select::find(std::slice::from_ref(page), id).map(|(_, node)| node)).collect::<Result<_, _>>().map_err(|error| error.to_string())?,
        };
        write(&mut render(&gpu, &file, page, &nodes, scale, bg)?, to.as_ref())?;
    }
    Ok(())
}

/// One layer over nothing, several as the page shows them or, with none, all of the page. `bg`
/// takes the place of what is behind them.
pub fn render(gpu: &Gpu, file: &FigFile, page: &Page, nodes: &[u32], scale: f64, bg: Option<Rgba>) -> Result<Pixels, String> {
    let sheet = Sheet::new(gpu, file, page, nodes)?;
    match nodes {
        &[node] => sheet.print(bounds(page, node), std::slice::from_ref(&sheet.span(node)), bg.unwrap_or([0.0; 4]), scale),
        _ => {
            let all: Vec<u32> = if nodes.is_empty() { page.children(NONE).collect() } else { nodes.to_vec() };
            let rect = sheet.around(&all).ok_or("the page is empty")?;
            sheet.print(rect, std::slice::from_ref(&(0..usize::MAX)), bg.unwrap_or(page.background), scale)
        }
    }
}

/// A page ready to be drawn from, as many times as there are pictures to make.
pub struct Sheet<'a> {
    gpu: &'a Gpu,
    page: &'a Page,
    scene: scene::Scene,
    upload: gpu::Upload,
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
        Ok(Self { gpu, page, scene, upload })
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
        let encoder = gpu.begin(&commands, &target, clear).ok_or("Metal gave no encoder")?;
        let camera = Camera { x: -rect.x0 * zoom, y: -rect.y0 * zoom, zoom };
        spans.iter().for_each(|span| gpu.draw(&encoder, &self.upload, span.clone(), camera, width, height));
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
