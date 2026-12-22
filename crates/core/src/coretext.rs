//! The part of CoreText this program needs: fonts by family and weight, shaped lines, and glyph
//! outlines. Shaping, fallback, and font files all stay with the system.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{c_char, c_void};
use std::ptr::null;
use std::sync::LazyLock;

use kurbo::{BezPath, Point};

type Ref = *const c_void;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CgPoint {
    x: f64,
    y: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Range {
    at: isize,
    length: isize,
}

/// A box, y up, as CoreGraphics gives it.
#[repr(C)]
#[derive(Clone, Copy)]
struct CgRect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

#[repr(C)]
struct PathElement {
    kind: i32,
    points: *const CgPoint,
}

/// Declares functions of a system framework that load it at the first call. Linking CoreText
/// would cost every run of the command line its start, and most never lay out text.
macro_rules! system {
    ($($library:literal { $(fn $name:ident($($arg:ident: $kind:ty),*) $(-> $back:ty)?;)* })*) => {$($(
        #[allow(non_snake_case)]
        unsafe fn $name($($arg: $kind),*) $(-> $back)? {
            static AT: LazyLock<usize> = LazyLock::new(|| symbol(concat!("/System/Library/Frameworks/", $library, ".framework/", $library, "\0"), concat!(stringify!($name), "\0")));
            // SAFETY: the address is the function's own, and the signature is its declared one.
            unsafe { std::mem::transmute::<usize, unsafe extern "C" fn($($kind),*) $(-> $back)?>(*AT)($($arg),*) }
        }
    )*)*};
}

unsafe extern "C" {
    fn dlopen(path: *const c_char, mode: i32) -> *mut c_void;
    fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
}

/// Where a framework keeps a symbol. Both names end in a zero byte.
fn symbol(library: &str, name: &str) -> usize {
    assert!(library.ends_with('\0') && name.ends_with('\0'));
    // SAFETY: both strings end in a zero byte, as asserted; 1 is `RTLD_LAZY`.
    let at = unsafe { dlsym(dlopen(library.as_ptr().cast(), 1), name.as_ptr().cast()) };
    assert!(!at.is_null(), "macOS lacks {name}");
    at as usize
}

/// The value of a constant CoreText exports, such as an attribute's name.
macro_rules! constant {
    ($name:ident) => {{
        static AT: LazyLock<usize> = LazyLock::new(|| symbol("/System/Library/Frameworks/CoreText.framework/CoreText\0", concat!(stringify!($name), "\0")));
        // SAFETY: the symbol is a constant object reference, set before the library is opened.
        #[allow(unused_unsafe)]
        unsafe { *(*AT as *const Ref) }
    }};
}

system! {
    "CoreFoundation" {
        fn CFRelease(object: Ref);
        fn CFRetain(object: Ref) -> Ref;
        fn CFStringCreateWithBytes(alloc: Ref, bytes: *const u8, length: isize, encoding: u32, external: u8) -> Ref;
        fn CFStringGetLength(string: Ref) -> isize;
        fn CFStringGetCString(string: Ref, out: *mut c_char, room: isize, encoding: u32) -> u8;
        fn CFStringCompare(a: Ref, b: Ref, options: usize) -> isize;
        fn CFNumberCreate(alloc: Ref, kind: isize, value: *const c_void) -> Ref;
        fn CFDictionaryCreate(alloc: Ref, keys: *const Ref, values: *const Ref, count: isize, k: Ref, v: Ref) -> Ref;
        fn CFDictionaryGetValue(dictionary: Ref, key: Ref) -> Ref;
        fn CFDataCreateWithBytesNoCopy(alloc: Ref, bytes: *const u8, length: isize, free: Ref) -> Ref;
        fn CFAttributedStringCreateMutable(alloc: Ref, max: isize) -> Ref;
        fn CFAttributedStringReplaceString(string: Ref, range: Range, with: Ref);
        fn CFAttributedStringSetAttribute(string: Ref, range: Range, name: Ref, value: Ref);
        fn CFArrayGetCount(array: Ref) -> isize;
        fn CFArrayGetValueAtIndex(array: Ref, at: isize) -> Ref;
    }
    "CoreGraphics" {
        fn CGPathApply(path: Ref, info: *mut c_void, each: extern "C" fn(*mut c_void, *const PathElement));
        fn CGPathRelease(path: Ref);
        fn CGPathCreateCopyByNormalizing(path: Ref, even_odd: bool) -> Ref;
        fn CGColorSpaceCreateDeviceRGB() -> Ref;
        fn CGColorSpaceRelease(space: Ref);
        fn CGBitmapContextCreate(data: *mut u8, width: usize, height: usize, bits: usize, row: usize, space: Ref, layout: u32) -> Ref;
        fn CGContextRelease(context: Ref);
    }
    "CoreText" {
        fn CTFontDescriptorCreateWithAttributes(attributes: Ref) -> Ref;
        fn CTFontDescriptorCreateCopyWithAttributes(descriptor: Ref, attributes: Ref) -> Ref;
        fn CTFontManagerCopyAvailableFontFamilyNames() -> Ref;
        fn CTFontManagerCreateFontDescriptorFromData(data: Ref) -> Ref;
        fn CTFontCreateWithFontDescriptor(descriptor: Ref, size: f64, matrix: Ref) -> Ref;
        fn CTFontCreateUIFontForLanguage(kind: u32, size: f64, language: Ref) -> Ref;
        fn CTFontCopyFamilyName(font: Ref) -> Ref;
        fn CTFontCopyPostScriptName(font: Ref) -> Ref;
        fn CTFontGetAscent(font: Ref) -> f64;
        fn CTFontGetDescent(font: Ref) -> f64;
        fn CTFontGetLeading(font: Ref) -> f64;
        fn CTFontGetSize(font: Ref) -> f64;
        fn CTFontGetSymbolicTraits(font: Ref) -> u32;
        fn CTFontGetBoundingRectsForGlyphs(font: Ref, orientation: u32, glyphs: *const u16, boxes: *mut CgRect, count: isize) -> CgRect;
        fn CTFontDrawGlyphs(font: Ref, glyphs: *const u16, at: *const CgPoint, count: usize, context: Ref);
        fn CTFontCreatePathForGlyph(font: Ref, glyph: u16, matrix: Ref) -> Ref;
        fn CTTypesetterCreateWithAttributedString(string: Ref) -> Ref;
        fn CTTypesetterSuggestLineBreak(typesetter: Ref, start: isize, width: f64) -> isize;
        fn CTTypesetterCreateLine(typesetter: Ref, range: Range) -> Ref;
        fn CTLineGetGlyphRuns(line: Ref) -> Ref;
        fn CTLineGetTypographicBounds(line: Ref, ascent: *mut f64, descent: *mut f64, leading: *mut f64) -> f64;
        fn CTLineGetTrailingWhitespaceWidth(line: Ref) -> f64;
        fn CTRunGetGlyphCount(run: Ref) -> isize;
        fn CTRunGetGlyphs(run: Ref, range: Range, out: *mut u16);
        fn CTRunGetPositions(run: Ref, range: Range, out: *mut CgPoint);
        fn CTRunGetStringIndices(run: Ref, range: Range, out: *mut isize);
        fn CTRunGetAttributes(run: Ref) -> Ref;
    }
}

const UTF8: u32 = 0x0800_0100;
const ALL: Range = Range { at: 0, length: 0 };

/// An owned CoreFoundation object.
struct Owned(Ref);

impl Owned {
    fn new(object: Ref) -> Option<Self> {
        (!object.is_null()).then_some(Self(object))
    }

    fn string(text: &str) -> Self {
        // SAFETY: the bytes are valid UTF-8 for the length given, and the string copies them.
        Self(unsafe { CFStringCreateWithBytes(null(), text.as_ptr(), text.len() as isize, UTF8, 0) })
    }

    fn number(value: f64) -> Self {
        // SAFETY: 13 is `kCFNumberDoubleType`, and the number copies the value.
        Self(unsafe { CFNumberCreate(null(), 13, (&raw const value).cast()) })
    }

    fn integer(value: i64) -> Self {
        // SAFETY: 4 is `kCFNumberSInt64Type`, and the number copies the value.
        Self(unsafe { CFNumberCreate(null(), 4, (&raw const value).cast()) })
    }

    fn dictionary(entries: &[(Ref, Ref)]) -> Self {
        let keys: Vec<Ref> = entries.iter().map(|entry| entry.0).collect();
        let values: Vec<Ref> = entries.iter().map(|entry| entry.1).collect();
        // SAFETY: both arrays hold `entries.len()` live objects, which the dictionary retains.
        Self(unsafe {
            CFDictionaryCreate(
                null(),
                keys.as_ptr(),
                values.as_ptr(),
                entries.len() as isize,
                symbol("/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation\0", "kCFTypeDictionaryKeyCallBacks\0") as *const c_void,
                symbol("/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation\0", "kCFTypeDictionaryValueCallBacks\0") as *const c_void,
            )
        })
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: the object was owned by this value alone.
        unsafe { CFRelease(self.0) }
    }
}

/// A font at one size.
pub struct Font(Owned);

impl Clone for Font {
    fn clone(&self) -> Self {
        // SAFETY: the font is alive; the clone owns the retain.
        Self(Owned(unsafe { CFRetain(self.0.0) }))
    }
}

/// Inter, the family OpenPencil bundles: what a file asks for most, and what stands in for a
/// family this machine lacks.
static INTER: &[u8] = include_bytes!("../fonts/InterVariable.ttf");

fn inter(weight: u16, size: f64) -> Option<Font> {
    // SAFETY: the font's bytes are static, so the data object may refer to them; every other
    // object lives in an `Owned` through the calls that read it.
    unsafe {
        let data = Owned::new(CFDataCreateWithBytesNoCopy(null(), INTER.as_ptr(), INTER.len() as isize, constant!(kCFAllocatorNull)))?;
        let base = Owned::new(CTFontManagerCreateFontDescriptorFromData(data.0))?;
        // Axis tags as numbers: `wght`, and `opsz`, which follows the size up to Inter's display cut.
        let (wght, opsz) = (Owned::integer(0x7767_6874), Owned::integer(0x6f70_737a));
        let (heavy, optical) = (Owned::number(f64::from(weight)), Owned::number(size.clamp(14.0, 32.0)));
        let axes = Owned::dictionary(&[(wght.0, heavy.0), (opsz.0, optical.0)]);
        let attributes = Owned::dictionary(&[(constant!(kCTFontVariationAttribute), axes.0)]);
        let descriptor = Owned::new(CTFontDescriptorCreateCopyWithAttributes(base.0, attributes.0))?;
        Owned::new(CTFontCreateWithFontDescriptor(descriptor.0, size, null())).map(Font)
    }
}

/// CoreText's weight trait for a CSS weight.
fn trait_weight(weight: u16) -> f64 {
    match weight {
        0..=149 => -0.8,
        150..=249 => -0.6,
        250..=349 => -0.4,
        350..=449 => 0.0,
        450..=549 => 0.23,
        550..=649 => 0.3,
        650..=749 => 0.4,
        750..=849 => 0.56,
        _ => 0.62,
    }
}

impl Font {
    /// The installed family, or Inter in its place. Fonts are kept: a page asks for the same few
    /// over and over, and CoreText takes longer to make one than to shape a line with it.
    pub fn new(family: &str, weight: u16, italic: bool, size: f64) -> Self {
        type Known = HashMap<(String, u16, bool, u64), Font>;
        thread_local!(static KNOWN: RefCell<Known> = RefCell::default());
        KNOWN.with_borrow_mut(|known| {
            let made = || Self::make(family, weight, italic, size);
            known.entry((family.to_owned(), weight, italic, size.to_bits())).or_insert_with(made).clone()
        })
    }

    /// Tells one font object from another; equal faces may still differ in it.
    pub fn address(&self) -> usize {
        self.0.0 as usize
    }

    fn make(family: &str, weight: u16, italic: bool, size: f64) -> Self {
        let size = size.max(0.1);
        let installed = (!family.is_empty() && family != "Inter").then(|| Self::installed(family, weight, italic, size));
        installed.flatten().or_else(|| inter(weight, size)).unwrap_or_else(|| Self::system(size, false))
    }

    fn installed(family: &str, weight: u16, italic: bool, size: f64) -> Option<Self> {
        // SAFETY: every object passed lives in an `Owned` through the call that reads it.
        unsafe {
            let name = Owned::string(family);
            let (heavy, slant) = (Owned::number(trait_weight(weight)), Owned::integer(i64::from(italic)));
            let traits = Owned::dictionary(&[(constant!(kCTFontWeightTrait), heavy.0), (constant!(kCTFontSymbolicTrait), slant.0)]);
            let attributes = Owned::dictionary(&[(constant!(kCTFontFamilyNameAttribute), name.0), (constant!(kCTFontTraitsAttribute), traits.0)]);
            let descriptor = Owned::new(CTFontDescriptorCreateWithAttributes(attributes.0))?;
            let font = Owned::new(CTFontCreateWithFontDescriptor(descriptor.0, size, null()))?;
            // CoreText answers a missing family with another one.
            let found = Owned::new(CTFontCopyFamilyName(font.0))?;
            (CFStringCompare(found.0, name.0, 1) == 0).then_some(Self(font))
        }
    }

    /// The system's interface font, as macOS draws its own controls.
    pub fn system(size: f64, emphasized: bool) -> Self {
        // SAFETY: the kinds are `kCTFontUIFontSystem` and its emphasized form, which always exist.
        Self(Owned(unsafe { CTFontCreateUIFontForLanguage(if emphasized { 3 } else { 2 }, size, null()) }))
    }

    pub fn ascent(&self) -> f64 {
        // SAFETY: the font is alive.
        unsafe { CTFontGetAscent(self.0.0) }
    }

    pub fn descent(&self) -> f64 {
        // SAFETY: the font is alive.
        unsafe { CTFontGetDescent(self.0.0) }
    }

    pub fn line_height(&self) -> f64 {
        // SAFETY: the font is alive.
        self.ascent() + self.descent() + unsafe { CTFontGetLeading(self.0.0) }
    }

    pub fn size(&self) -> f64 {
        // SAFETY: the font is alive.
        unsafe { CTFontGetSize(self.0.0) }
    }

    /// Whether two fonts draw the same outlines at the same size.
    pub fn same_face(&self, other: &Self) -> bool {
        // SAFETY: both fonts are alive, and the names live through the comparison.
        self.0.0 == other.0.0
            || self.size() == other.size()
                && unsafe {
                    let (a, b) = (CTFontCopyPostScriptName(self.0.0), CTFontCopyPostScriptName(other.0.0));
                    let (a, b) = (Owned(a), Owned(b));
                    CFStringCompare(a.0, b.0, 0) == 0
                }
    }

    /// Whether its glyphs are pictures, which have no outline.
    pub fn is_emoji(&self) -> bool {
        const COLOR_GLYPHS: u32 = 1 << 13;
        // SAFETY: the font is alive.
        unsafe { CTFontGetSymbolicTraits(self.0.0) & COLOR_GLYPHS != 0 }
    }

    fn glyph_box(&self, glyph: u16) -> CgRect {
        // SAFETY: the font is alive, and one glyph is read.
        unsafe { CTFontGetBoundingRectsForGlyphs(self.0.0, 0, &raw const glyph, std::ptr::null_mut(), 1) }
    }

    /// The box a glyph fills, in points, y down, from its origin on the baseline.
    pub fn bounds(&self, glyph: u16) -> kurbo::Rect {
        let CgRect { x, y, w, h } = self.glyph_box(glyph);
        kurbo::Rect::new(x, -y - h, x + w, -y)
    }

    /// A glyph's outline in points, y down, from its origin on the baseline.
    pub fn outline(&self, glyph: u16) -> BezPath {
        extern "C" fn add(info: *mut c_void, element: *const PathElement) {
            // SAFETY: `info` is the path passed below, and CoreGraphics gives each element the
            // points its kind names.
            unsafe {
                let path = &mut *info.cast::<BezPath>();
                let at = |index: usize| {
                    let point = *(*element).points.add(index);
                    Point::new(point.x, -point.y)
                };
                match (*element).kind {
                    0 => path.move_to(at(0)),
                    1 => path.line_to(at(0)),
                    2 => path.quad_to(at(0), at(1)),
                    3 => path.curve_to(at(0), at(1), at(2)),
                    _ => path.close_path(),
                }
            }
        }
        let mut path = BezPath::new();
        // SAFETY: the font is alive; a glyph without an outline gives a null path.
        unsafe {
            let outline = CTFontCreatePathForGlyph(self.0.0, glyph, null());
            if !outline.is_null() {
                // Variable fonts build letters from shapes that overlap, whose shared edges
                // would count twice.
                let whole = CGPathCreateCopyByNormalizing(outline, false);
                CGPathApply(if whole.is_null() { outline } else { whole }, (&raw mut path).cast(), add);
                CGPathRelease(outline);
                CGPathRelease(whole);
            }
        }
        path
    }
}

/// The picture of a glyph of the system's emoji, about `side` pixels tall: its width, height and
/// pixels in blue, green, red and alpha, which is multiplied in.
pub fn emoji(glyph: u16, side: usize) -> Option<(usize, usize, Vec<u8>)> {
    const LAYOUT: u32 = 2 | 2 << 12; // Alpha first, in little-endian words.
    let font = Font::installed("Apple Color Emoji", 400, false, side as f64)?;
    let CgRect { x, y, w, h } = font.glyph_box(glyph);
    let (width, height) = (w.ceil() as usize, h.ceil() as usize);
    if width == 0 || height == 0 || width > 8192 || height > 8192 {
        return None;
    }
    let mut pixels = vec![0u8; width * height * 4];
    // SAFETY: the context draws in `height` rows of `width * 4` bytes, which outlive it.
    unsafe {
        let space = CGColorSpaceCreateDeviceRGB();
        let context = CGBitmapContextCreate(pixels.as_mut_ptr(), width, height, 8, width * 4, space, LAYOUT);
        CGColorSpaceRelease(space);
        if context.is_null() {
            return None;
        }
        let origin = CgPoint { x: -x, y: -y };
        CTFontDrawGlyphs(font.0.0, &raw const glyph, &raw const origin, 1, context);
        CGContextRelease(context);
    }
    Some((width, height, pixels))
}

/// Whether text in this family is drawn in it, not in Inter in its place.
pub fn installed(family: &str) -> bool {
    family == "Inter" || !family.is_empty() && Font::installed(family, 400, false, 16.0).is_some()
}

/// The families a design can use, by name: those of this Mac, and Inter.
pub fn families() -> Vec<String> {
    let mut found = vec!["Inter".to_owned()];
    // SAFETY: the array is owned here and holds strings; each is copied, with its end, into a
    // buffer that has room for the longest UTF-8 its length allows.
    unsafe {
        let Some(names) = Owned::new(CTFontManagerCopyAvailableFontFamilyNames()) else { return found };
        for at in 0..CFArrayGetCount(names.0) {
            let name = CFArrayGetValueAtIndex(names.0, at);
            let mut bytes = vec![0u8; CFStringGetLength(name) as usize * 4 + 1];
            if CFStringGetCString(name, bytes.as_mut_ptr().cast(), bytes.len() as isize, UTF8) != 0
                && let Ok(name) = std::ffi::CStr::from_bytes_until_nul(&bytes)
            {
                found.push(name.to_string_lossy().into_owned());
            }
        }
    }
    // A name with a dot first is the system's own, and not for others to ask for.
    found.retain(|name| !name.starts_with('.'));
    found.sort_by_cached_key(|name| name.to_lowercase());
    found.dedup();
    found
}

/// A stretch of text in one font.
pub struct Span<'a> {
    pub text: &'a str,
    pub font: &'a Font,
    /// Points added after each character.
    pub tracking: f64,
}

/// A shaped glyph, by its offset from the start of its line.
#[derive(Clone)]
pub struct Shaped {
    pub font: Font,
    pub glyph: u16,
    pub x: f64,
    pub y: f64,
    /// The span it came from.
    pub span: usize,
}

pub struct Line {
    pub glyphs: Vec<Shaped>,
    /// Without the space the line breaks at.
    pub width: f64,
    pub ascent: f64,
    pub descent: f64,
}

/// Breaks one paragraph into lines no wider than `width`.
pub fn paragraph(spans: &[Span<'_>], width: f64) -> Vec<Line> {
    // SAFETY: every range passed lies in the string built here, buffers hold as many items as
    // the run they are read from, and objects live through the calls that read them.
    unsafe {
        let string = Owned(CFAttributedStringCreateMutable(null(), 0));
        let mut starts = Vec::with_capacity(spans.len());
        let mut length = 0;
        for span in spans {
            let text = Owned::string(span.text);
            let range = Range { at: length, length: CFStringGetLength(text.0) };
            starts.push(length);
            CFAttributedStringReplaceString(string.0, Range { at: length, length: 0 }, text.0);
            CFAttributedStringSetAttribute(string.0, range, constant!(kCTFontAttributeName), span.font.0.0);
            if span.tracking != 0.0 {
                CFAttributedStringSetAttribute(string.0, range, constant!(kCTKernAttributeName), Owned::number(span.tracking).0);
            }
            length += range.length;
        }
        let Some(typesetter) = Owned::new(CTTypesetterCreateWithAttributedString(string.0)) else { return Vec::new() };
        let mut lines = Vec::new();
        let mut at = 0;
        while at < length {
            let count = CTTypesetterSuggestLineBreak(typesetter.0, at, width).max(1);
            let line = Owned(CTTypesetterCreateLine(typesetter.0, Range { at, length: count }));
            lines.push(read_line(&line, &starts));
            at += count;
        }
        lines
    }
}

/// # Safety
/// `line` holds a `CTLine`.
unsafe fn read_line(line: &Owned, starts: &[isize]) -> Line {
    // SAFETY: as in `paragraph`.
    unsafe {
        let (mut ascent, mut descent, mut leading) = (0.0, 0.0, 0.0);
        let width = CTLineGetTypographicBounds(line.0, &raw mut ascent, &raw mut descent, &raw mut leading);
        let mut glyphs = Vec::new();
        let runs = CTLineGetGlyphRuns(line.0);
        for at in 0..CFArrayGetCount(runs) {
            let run = CFArrayGetValueAtIndex(runs, at);
            let count = CTRunGetGlyphCount(run) as usize;
            let (mut ids, mut positions, mut indices) = (vec![0u16; count], vec![CgPoint::default(); count], vec![0isize; count]);
            CTRunGetGlyphs(run, ALL, ids.as_mut_ptr());
            CTRunGetPositions(run, ALL, positions.as_mut_ptr());
            CTRunGetStringIndices(run, ALL, indices.as_mut_ptr());
            let font = CFDictionaryGetValue(CTRunGetAttributes(run), constant!(kCTFontAttributeName));
            if font.is_null() {
                continue;
            }
            for index in 0..count {
                glyphs.push(Shaped {
                    font: Font(Owned(CFRetain(font))),
                    glyph: ids[index],
                    x: positions[index].x,
                    y: -positions[index].y,
                    span: starts.partition_point(|&start| start <= indices[index]).saturating_sub(1),
                });
            }
        }
        Line { glyphs, width: width - CTLineGetTrailingWhitespaceWidth(line.0), ascent, descent }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_and_breaks_text_with_the_bundled_family() {
        let font = Font::new("Inter", 400, false, 16.0);
        let wide = paragraph(&[Span { text: "Hello world", font: &font, tracking: 0.0 }], 1e6);
        assert_eq!((wide.len(), wide[0].glyphs.len()), (1, 11));
        assert!((wide[0].width - 85.0).abs() < 4.0, "{}", wide[0].width);
        let narrow = paragraph(&[Span { text: "Hello world", font: &font, tracking: 0.0 }], 50.0);
        assert_eq!(narrow.len(), 2);
        assert!(!font.outline(wide[0].glyphs[0].glyph).elements().is_empty());
        let bold = Font::new("Inter", 700, false, 16.0);
        let heavy = paragraph(&[Span { text: "Hello world", font: &bold, tracking: 0.0 }], 1e6);
        assert!(heavy[0].width > wide[0].width);
        let missing = Font::new("No Such Family", 400, false, 16.0);
        assert!(missing.same_face(&font));
    }

    #[test]
    fn a_family_is_listed_when_text_can_be_drawn_in_it() {
        let families = families();
        assert!(families.windows(2).all(|pair| pair[0].to_lowercase() <= pair[1].to_lowercase()));
        for name in ["Inter", "Helvetica", "Menlo"] {
            assert!(families.iter().any(|family| family == name) && installed(name), "{name}");
        }
        assert!(installed("helvetica"));
        assert!(!installed("No Such Family") && !installed(""));
    }

    #[test]
    fn an_emoji_is_a_picture_in_color() {
        let font = Font::new("Inter", 400, false, 40.0);
        let line = paragraph(&[Span { text: "a🌧", font: &font, tracking: 0.0 }], f64::MAX).remove(0);
        let [letter, rain] = &line.glyphs[..] else { panic!("two glyphs") };
        assert!(!letter.font.is_emoji() && rain.font.is_emoji());
        assert!(rain.font.bounds(rain.glyph).width() > 30.0);
        let (width, height, pixels) = emoji(rain.glyph, 128).unwrap();
        assert!(width >= 100 && height >= 100);
        // Something is drawn, and not in gray.
        assert!(pixels.chunks(4).any(|pixel| pixel[3] > 200 && pixel[0].abs_diff(pixel[2]) > 40));
    }
}
