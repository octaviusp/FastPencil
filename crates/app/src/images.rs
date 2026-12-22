//! Image files through ImageIO: decoded no larger than they are shown.

use fastpencil_core::media;
use objc2_core_foundation::{CFData, CFDictionary, CFMutableData, CFNumber, CFRetained, CFString, CFType, CGPoint, CGRect, CGSize, kCFBooleanTrue};
use objc2_core_graphics::{CGBitmapContextCreate, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo, CGImageByteOrderInfo};
use objc2_image_io::{
    CGImageDestination, CGImageSource, kCGImageSourceCreateThumbnailFromImageAlways, kCGImageSourceCreateThumbnailWithTransform, kCGImageSourceThumbnailMaxPixelSize,
};
use objc2_metal::{MTLBlitCommandEncoder, MTLCommandBuffer, MTLCommandEncoder, MTLCommandQueue, MTLStorageMode, MTLTextureUsage};

use crate::gpu::{self, Gpu, Texture};

/// Pixels in Metal's order, alpha multiplied in.
pub struct Pixels {
    pub width: usize,
    pub height: usize,
    pub bytes: Vec<u8>,
}

const LAYOUT: u32 = CGImageAlphaInfo::PremultipliedFirst.0 | CGImageByteOrderInfo::Order32Little.0;

/// One of the system's emoji, about `side` pixels tall.
pub fn emoji(glyph: u16, side: usize) -> Option<Pixels> {
    fastpencil_core::coretext::emoji(glyph, side).map(|(width, height, bytes)| Pixels { width, height, bytes })
}

/// Decodes an image, or the first picture of a video, so its longer side is at most `limit` pixels.
pub fn decode(data: &[u8], limit: usize) -> Option<Pixels> {
    match media::head(data) {
        Ok((media::Kind::Video, _)) => crate::play::poster(data, limit),
        _ => Source::new(data)?.decode(0, limit),
    }
}

/// An image file ready to give its frames.
pub struct Source(CFRetained<CGImageSource>);

impl Source {
    pub fn new(data: &[u8]) -> Option<Self> {
        // SAFETY: the source keeps the data, a copy of its own.
        unsafe { CGImageSource::with_data(&CFData::from_bytes(data), None) }.map(Self)
    }

    pub fn decode(&self, frame: usize, limit: usize) -> Option<Pixels> {
        thumbnail(&self.0, frame, limit)
    }
}

fn thumbnail(source: &CGImageSource, frame: usize, limit: usize) -> Option<Pixels> {
    // SAFETY: the options name ImageIO's own keys with values of the types it documents.
    let image = unsafe {
        let limit = CFNumber::new_i64(limit as i64);
        let on: &CFType = kCFBooleanTrue?.as_ref();
        let keys = [kCGImageSourceCreateThumbnailFromImageAlways, kCGImageSourceCreateThumbnailWithTransform, kCGImageSourceThumbnailMaxPixelSize];
        let options = CFDictionary::<CFString, CFType>::from_slices(&keys, &[on, on, limit.as_ref()]);
        source.thumbnail_at_index(frame, Some(options.as_opaque()))?
    };
    let (width, height) = (CGImage::width(Some(&image)), CGImage::height(Some(&image)));
    let mut bytes = vec![0u8; width * height * 4];
    // SAFETY: the context writes `height` rows of `width * 4` bytes into a buffer of that size,
    // which outlives it.
    unsafe {
        let space = CGColorSpace::with_name(Some(objc2_core_graphics::kCGColorSpaceSRGB))?;
        let context = CGBitmapContextCreate(bytes.as_mut_ptr().cast(), width, height, 8, width * 4, Some(&space), LAYOUT)?;
        let rect = CGRect { origin: CGPoint { x: 0.0, y: 0.0 }, size: CGSize { width: width as f64, height: height as f64 } };
        CGContext::draw_image(Some(&context), rect, Some(&image));
    }
    Some(Pixels { width, height, bytes })
}

/// A texture of the pixels with smaller copies for drawing it smaller.
pub fn upload(gpu: &Gpu, pixels: &Pixels) -> Option<Texture> {
    let usage = MTLTextureUsage::ShaderRead;
    let texture = gpu::texture(&gpu.device, pixels.width, pixels.height, true, usage, MTLStorageMode::Shared).ok()?;
    gpu::fill(&texture, pixels.width, pixels.height, &pixels.bytes);
    if pixels.width.max(pixels.height) > 1 {
        let commands = gpu.queue.commandBuffer()?;
        let blit = commands.blitCommandEncoder()?;
        blit.generateMipmapsForTexture(&texture);
        blit.endEncoding();
        commands.commit();
    }
    Some(texture)
}

pub fn png(pixels: &mut Pixels) -> Option<Vec<u8>> {
    let row = pixels.width * 4;
    // SAFETY: the context reads the buffer it is given, which holds every row and outlives it.
    unsafe {
        let space = CGColorSpace::with_name(Some(objc2_core_graphics::kCGColorSpaceSRGB))?;
        let context = CGBitmapContextCreate(pixels.bytes.as_mut_ptr().cast(), pixels.width, pixels.height, 8, row, Some(&space), LAYOUT)?;
        let image: CFRetained<CGImage> = objc2_core_graphics::CGBitmapContextCreateImage(Some(&context))?;
        let data = CFMutableData::new(None, 0)?;
        let destination = CGImageDestination::with_data(&data, &CFString::from_static_str("public.png"), 1, None)?;
        destination.add_image(&image, None);
        destination.finalize().then(|| data.to_vec())
    }
}

/// Pictures of one size side by side, in rows, with a little room between them.
pub fn tiled(pictures: &[Pixels]) -> Pixels {
    let Some(Pixels { width, height, .. }) = pictures.first() else { return Pixels { width: 0, height: 0, bytes: Vec::new() } };
    // About as wide as it is tall, so a reader sees each as large as can be.
    let across = (1..=pictures.len()).min_by_key(|&across| {
        let rows = pictures.len().div_ceil(across);
        (across * width).max(rows * height) + (across * rows - pictures.len()) * width / 4
    });
    let (across, gap) = (across.unwrap_or(1), 8);
    let rows = pictures.len().div_ceil(across);
    let (whole_w, whole_h) = (across * (width + gap) - gap, rows * (height + gap) - gap);
    let mut bytes = vec![0; whole_w * whole_h * 4];
    for (at, picture) in pictures.iter().enumerate() {
        let (left, top) = ((at % across) * (width + gap), (at / across) * (height + gap));
        for (row, line) in picture.bytes.chunks_exact(width * 4).enumerate() {
            let from = ((top + row) * whole_w + left) * 4;
            bytes[from..from + line.len()].copy_from_slice(line);
        }
    }
    Pixels { width: whole_w, height: whole_h, bytes }
}
