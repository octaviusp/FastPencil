//! AppKit: one window whose view is a Metal layer, the menu, and a text view for the search.
//! A frame is drawn only when the viewer says it is stale.

use std::cell::{Cell, OnceCell, RefCell};
use std::path::PathBuf;
use std::ptr::NonNull;
use std::time::{Duration, Instant};

use fastpencil_core::coretext::Font;
use fastpencil_core::live::{self, Tail};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::CGColorSpace;
use objc2_foundation::*;
use objc2_metal::{MTLTexture, MTLCommandBuffer, MTLCommandQueue};
use objc2_quartz_core::{CAFrameRateRange, CAMetalDisplayLink, CAMetalDisplayLinkDelegate, CAMetalDisplayLinkUpdate, CAMetalDrawable, CAMetalLayer, kCAGravityTopLeft};

use crate::bell::Bell;
use crate::bench::Bench;
use crate::gpu::{FORMAT, Gpu};
use crate::intake::{self, Intake, Item, Source};
use crate::paint::{Loader, Painter};
use crate::online::Online;
use crate::reader::Reader;
use crate::viewer::{Clip, Key, Mods, Talk, Viewer};

pub struct State {
    viewer: RefCell<Viewer>,
    painter: RefCell<Painter>,
    loader: Loader,
    layer: Retained<CAMetalLayer>,
    link: OnceCell<Retained<CAMetalDisplayLink>>,
    /// The frames a second asked of the display.
    pace: Cell<f32>,
    text: OnceCell<Retained<NSTextView>>,
    /// Whether the text view is on screen.
    typing: Cell<bool>,
    /// Where words to an agent are written, in what scrolls them; whether the keys go there; and
    /// what it shows, by the conversation and the times it was rewritten.
    writer: OnceCell<(Retained<NSScrollView>, Retained<NSTextView>)>,
    writing: Cell<bool>,
    written: Cell<(u64, u64)>,
    bench: RefCell<Option<Bench>>,
    started: Instant,
    shown: Cell<bool>,
}

define_class!(
    // SAFETY: NSView has no subclassing requirements beyond being used on the main thread.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = State]
    #[name = "FastPencilView"]
    pub struct View;

    // SAFETY: the protocol asks nothing of implementers.
    unsafe impl NSObjectProtocol for View {}

    // SAFETY: the methods have the protocol's signatures.
    unsafe impl NSTextDelegate for View {
        #[unsafe(method(textDidChange:))]
        fn text_changed(&self, of: &NSNotification) {
            if self.writes(of) {
                return self.wrote();
            }
            if let Some(text) = self.ivars().text.get() {
                let (value, letter) = (text.string().to_string(), next_letter(text));
                self.with(|viewer| {
                    viewer.typed(&value);
                    viewer.typing_at(letter);
                });
            }
        }
    }

    // SAFETY: as above.
    unsafe impl NSTextViewDelegate for View {
        #[unsafe(method(textViewDidChangeSelection:))]
        fn letter_changed(&self, of: &NSNotification) {
            if self.writes(of) {
                return self.wrote();
            }
            if let Some(text) = self.ivars().text.get() {
                let letter = next_letter(text);
                self.with(|viewer| viewer.typing_at(letter));
            }
        }

        #[unsafe(method(textView:doCommandBySelector:))]
        fn text_command(&self, text: &NSTextView, command: Sel) -> bool {
            if self.ivars().writer.get().is_some_and(|(_, writer)| std::ptr::eq(&**writer, text)) { self.write_commanded(command) } else { self.commanded(command) }
        }
    }

    // SAFETY: the method has the protocol's signature.
    unsafe impl CAMetalDisplayLinkDelegate for View {
        #[unsafe(method(metalDisplayLink:needsUpdate:))]
        fn needs_update(&self, link: &CAMetalDisplayLink, update: &CAMetalDisplayLinkUpdate) {
            self.tick(link, update);
        }
    }

    // SAFETY: the overrides have NSView's and NSResponder's own signatures.
    impl View {
        #[unsafe(method(acceptsFirstResponder))]
        fn accepts(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn first_mouse(&self, _: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(isFlipped))]
        fn flipped(&self) -> bool {
            true
        }

        #[unsafe(method(mouseDownCanMoveWindow))]
        fn moves_window(&self) -> bool {
            false
        }

        #[unsafe(method(setFrameSize:))]
        fn set_frame_size(&self, size: NSSize) {
            // SAFETY: the superclass's own method.
            let () = unsafe { msg_send![super(self), setFrameSize: size] };
            self.fit();
        }

        #[unsafe(method(viewDidChangeBackingProperties))]
        fn backing_changed(&self) {
            self.fit();
        }

        #[unsafe(method(imageReady))]
        fn image_ready(&self) {
            // What plays rests while nobody can see it; the next frame drawn starts it again.
            if self.window().is_some_and(|window| !window.occlusionState().contains(NSWindowOcclusionState::Visible)) {
                self.ivars().loader.rest();
            }
            self.with(|viewer| self.ivars().loader.take(viewer));
        }

        #[unsafe(method(programReady))]
        fn program_ready(&self) {
            self.with(|viewer| viewer.stale = true);
        }

        #[unsafe(method(filesChanged))]
        fn files_changed(&self) {
            self.with(Viewer::follow);
        }

        #[unsafe(method(wake))]
        fn wake(&self) {
            self.with(|viewer| _ = viewer.animate());
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            let (x, y) = self.at(event);
            if self.ivars().writing.get() && let Some(window) = self.window() {
                // The viewer gives the keys back where the click asks for it.
                window.makeFirstResponder(Some(self));
                self.ivars().writing.set(false);
            }
            // The empty part of the bar moves the window, and a double click there zooms it.
            let bar = y < crate::viewer::BAR && !self.ivars().viewer.borrow().hits.iter().any(|(rect, _)| crate::ui::inside(*rect, x, y));
            if let (true, Some(window)) = (bar, self.window()) {
                if event.clickCount() == 2 { window.performZoom(None) } else { window.performWindowDragWithEvent(event) }
                return;
            }
            self.with(|viewer| viewer.mouse_down(x, y, event.clickCount(), mods(event)));
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            let (x, y) = self.at(event);
            self.with(|viewer| viewer.mouse_dragged(x, y));
            self.point();
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, _: &NSEvent) {
            self.with(Viewer::mouse_up);
            self.point();
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, event: &NSEvent) {
            let (x, y) = self.at(event);
            self.with(|viewer| viewer.mouse_moved(x, y));
            self.point();
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_left(&self, _: &NSEvent) {
            self.with(Viewer::mouse_left);
        }

        #[unsafe(method(scrollWheel:))]
        fn scrolled(&self, event: &NSEvent) {
            let lines = if event.hasPreciseScrollingDeltas() { 1.0 } else { 12.0 };
            let (dx, dy) = (event.scrollingDeltaX() * lines, event.scrollingDeltaY() * lines);
            self.with(|viewer| viewer.wheel(dx, dy, mods(event).command));
        }

        #[unsafe(method(magnifyWithEvent:))]
        fn magnified(&self, event: &NSEvent) {
            self.with(|viewer| viewer.pinch(1.0 + event.magnification()));
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            if event.keyCode() == SPACE {
                self.with(|viewer| viewer.space = true);
                return self.point();
            }
            self.pressed(event);
        }

        #[unsafe(method(keyUp:))]
        fn key_up(&self, event: &NSEvent) {
            if event.keyCode() == SPACE {
                self.with(|viewer| viewer.space = false);
                self.point();
            }
        }

        /// Undo picked in the menu: of what is typed in a search, else of what the hand did.
        #[unsafe(method(undo:))]
        fn undo_picked(&self, _: Option<&AnyObject>) {
            let text = match self.ivars().writer.get() {
                _ if self.ivars().typing.get() => self.text_view(),
                Some((_, writer)) if self.ivars().writing.get() => writer,
                _ => return self.with(|viewer| viewer.act(crate::viewer::Action::Undo)),
            };
            if let Some(undo) = text.undoManager().filter(|undo| undo.canUndo()) {
                undo.undo();
            }
        }

        #[unsafe(method(performKeyEquivalent:))]
        fn key_equivalent(&self, event: &NSEvent) -> bool {
            // While something is searched, ⌘C, ⌘V, ⌘Z and ⌘A are the text view's.
            let edits = || matches!(key(event), Some(Key::Char('a' | 'c' | 'v' | 'x' | 'z' | 'A' | 'C' | 'V' | 'X' | 'Z')));
            // With ⌃ they are the system's, as ⌃⌘F.
            let control = event.modifierFlags().contains(NSEventModifierFlags::Control);
            let writes = self.ivars().writing.get() && !self.ivars().typing.get();
            let pictured = writes && matches!(key(event), Some(Key::Char('v' | 'V'))) && mods(event).command && self.paste_picture();
            pictured || mods(event).command && !control && !((self.ivars().typing.get() || writes) && edits()) && self.pressed(event)
        }
    }

    // SAFETY: the methods have the protocol's signatures.
    unsafe impl NSDraggingDestination for View {
        #[unsafe(method(draggingEntered:))]
        fn dragging_entered(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            self.dragging(sender, offered(&sender.draggingPasteboard()))
        }

        #[unsafe(method(draggingUpdated:))]
        fn dragging_updated(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            // What it is was read when it came in: a move only says where.
            self.dragging(sender, Vec::new())
        }

        #[unsafe(method(draggingExited:))]
        fn dragging_exited(&self, _: Option<&ProtocolObject<dyn NSDraggingInfo>>) {
            self.with(Viewer::away);
        }

        #[unsafe(method(performDragOperation:))]
        fn dropped(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
            let items = offered(&sender.draggingPasteboard());
            let (x, y) = self.over(sender);
            let done = !items.is_empty();
            self.with(|viewer| if done { viewer.dropped(items, x, y, option_down()) } else { viewer.away() });
            done
        }
    }
);

/// Whether ⌥ is held now: a drag sends no event of its own to ask.
fn option_down() -> Mods {
    Mods { option: NSEvent::modifierFlags_class().contains(NSEventModifierFlags::Option), ..Mods::default() }
}

/// The things a drag or the clipboard holds, each with the ways to get it, best first.
fn offered(board: &NSPasteboard) -> Vec<Item> {
    // SAFETY: the types are AppKit's own names.
    let (file, web, html, string, png, tiff) = unsafe { (NSPasteboardTypeFileURL, NSPasteboardTypeURL, NSPasteboardTypeHTML, NSPasteboardTypeString, NSPasteboardTypePNG, NSPasteboardTypeTIFF) };
    let text = |kind: &NSPasteboardType| board.stringForType(kind).map(|text| text.to_string());
    let path = |item: Retained<NSPasteboardItem>| {
        let url = NSURL::URLWithString(&*item.stringForType(file)?)?;
        // Finder names files by number: this is their path.
        Some(vec![Source::File(url.filePathURL()?.path()?.to_string().into())])
    };
    let files: Vec<Item> = board.pasteboardItems().map(|items| items.iter().filter_map(path).collect()).unwrap_or_default();
    if !files.is_empty() {
        return files;
    }
    let data = [png, tiff].into_iter().find_map(|kind| board.dataForType(kind)).map(|data| Source::Data(data.to_vec()));
    let address = text(html).and_then(|html| intake::pictured(&html)).or_else(|| text(web).filter(|address| address.starts_with("http"))).map(Source::Address);
    let written = || text(string).map(|text| intake::named(&text)).unwrap_or_default();
    match (data, address) {
        // The picture itself is there but, of one that moves, only a still.
        (Some(data), Some(Source::Address(address))) if intake::moves(&address) => vec![vec![Source::Address(address), data]],
        (Some(data), other) => vec![std::iter::once(data).chain(other).collect()],
        // Several addresses in a text are more than the first.
        (None, address) => match written() {
            named if !named.is_empty() => named,
            _ => address.map(|address| vec![vec![address]]).unwrap_or_default(),
        },
    }
}

/// Where the next letter goes in a text.
fn next_letter(text: &NSTextView) -> usize {
    let picked = NSTextInputClient::selectedRange(text);
    picked.location + picked.length
}

const SPACE: u16 = 49;

fn put(clip: &Clip, board: &NSPasteboard) {
    board.clearContents();
    // SAFETY: the types are AppKit's own names.
    unsafe {
        match clip {
            Clip::Png(png) => board.setData_forType(Some(&NSData::with_bytes(png)), NSPasteboardTypePNG),
            Clip::Text(text) => board.setString_forType(&NSString::from_str(text), NSPasteboardTypeString),
        };
    }
}

fn mods(event: &NSEvent) -> Mods {
    let flags = event.modifierFlags();
    Mods {
        command: flags.contains(NSEventModifierFlags::Command),
        shift: flags.contains(NSEventModifierFlags::Shift),
        option: flags.contains(NSEventModifierFlags::Option),
    }
}

fn key(event: &NSEvent) -> Option<Key> {
    Some(match event.keyCode() {
        53 => Key::Escape,
        36 | 76 => Key::Enter,
        125 => Key::Down,
        126 => Key::Up,
        // The digit keys by their place, whatever ⇧ makes of them on this layout.
        18 if event.modifierFlags().contains(NSEventModifierFlags::Shift) => Key::Char('!'),
        19 if event.modifierFlags().contains(NSEventModifierFlags::Shift) => Key::Char('@'),
        _ => Key::Char(event.charactersIgnoringModifiers()?.to_string().chars().next()?),
    })
}

impl View {
    fn new(viewer: Viewer, bench: Option<Bench>, started: Instant, mtm: MainThreadMarker) -> Retained<Self> {
        let layer = CAMetalLayer::new();
        layer.setDevice(Some(&viewer.gpu.device));
        layer.setPixelFormat(FORMAT);
        layer.setFramebufferOnly(true);
        // With two, a frame waits for the compositor to let go of the last one and half are lost.
        layer.setMaximumDrawableCount(3);
        // SAFETY: the gravity is CoreAnimation's own. A window being resized keeps its scale.
        layer.setContentsGravity(unsafe { kCAGravityTopLeft });
        layer.setOpaque(true);
        // SAFETY: the name is one of CoreGraphics' own.
        let space = CGColorSpace::with_name(Some(unsafe { objc2_core_graphics::kCGColorSpaceSRGB }));
        layer.setColorspace(space.as_deref());
        let target = Main(Cell::new(None));
        let shared = std::sync::Arc::new(target);
        let waker = std::sync::Arc::clone(&shared);
        let state = State {
            viewer: RefCell::new(viewer),
            painter: RefCell::default(),
            loader: Loader::new(move || waker.call(sel!(imageReady))),
            layer,
            link: OnceCell::new(),
            pace: Cell::new(0.0),
            text: OnceCell::new(),
            typing: Cell::new(false),
            writer: OnceCell::new(),
            writing: Cell::new(false),
            written: Cell::new((0, 0)),
            bench: RefCell::new(bench),
            started,
            shown: Cell::new(false),
        };
        let this = Self::alloc(mtm).set_ivars(state);
        // SAFETY: the superclass's designated initializer.
        let view: Retained<Self> = unsafe { msg_send![super(this), init] };
        shared.0.set(Some(NonNull::from(&*view).cast()));
        std::mem::forget(std::sync::Arc::clone(&shared));
        let waker = std::sync::Arc::clone(&shared);
        view.ivars().viewer.borrow().gpu.wake_with(move || waker.call(sel!(programReady)));
        let waker = std::sync::Arc::clone(&shared);
        view.ivars().viewer.borrow_mut().intake = Intake::new(move || waker.call(sel!(filesChanged)));
        // SAFETY: the types are AppKit's own names.
        let kinds = unsafe { [NSPasteboardTypeFileURL, NSPasteboardTypeURL, NSPasteboardTypePNG, NSPasteboardTypeTIFF, NSPasteboardTypeHTML, NSPasteboardTypeString] };
        view.registerForDraggedTypes(&NSArray::from_slice(&kinds));
        let waker = std::sync::Arc::clone(&shared);
        view.ivars().viewer.borrow_mut().reader = Some(Reader::new(move || waker.call(sel!(filesChanged))));
        let waker = std::sync::Arc::clone(&shared);
        view.ivars().viewer.borrow_mut().online = Some(Online::new(move || waker.call(sel!(filesChanged))));
        let waker = std::sync::Arc::clone(&shared);
        view.ivars().viewer.borrow_mut().talk.wake_with(move || waker.call(sel!(filesChanged)));
        watch(shared);
        view.setLayer(Some(&view.ivars().layer));
        view.setWantsLayer(true);
        // Only to hear that the pointer left: its moves come by themselves.
        let options = NSTrackingAreaOptions::MouseEnteredAndExited | NSTrackingAreaOptions::ActiveAlways | NSTrackingAreaOptions::InVisibleRect;
        // SAFETY: the view is the owner and outlives the area, and `mouseExited:` is defined above.
        let area = unsafe { NSTrackingArea::initWithRect_options_owner_userInfo(<NSTrackingArea as objc2::AnyThread>::alloc(), CGRect::default(), options, Some(&view), None) };
        view.addTrackingArea(&area);
        view.setLayerContentsRedrawPolicy(NSViewLayerContentsRedrawPolicy::Never);
        view
    }

    /// Keys the text view leaves to the search: whether they did something there.
    fn commanded(&self, command: Sel) -> bool {
        let key = match () {
            () if command == sel!(cancelOperation:) => Key::Escape,
            () if command == sel!(insertNewline:) || command == sel!(insertTab:) => Key::Enter,
            () if command == sel!(moveUp:) => Key::Up,
            () if command == sel!(moveDown:) => Key::Down,
            () => return false,
        };
        self.with(|viewer| _ = viewer.key(key, Mods::default()));
        true
    }

    fn writes(&self, of: &NSNotification) -> bool {
        let object = of.object();
        self.ivars().writer.get().zip(object).is_some_and(|((_, writer), object)| std::ptr::addr_eq(&**writer, &*object))
    }

    /// Tells the viewer what is written to an agent. That it is means that the keys go there.
    fn wrote(&self) {
        let Some((_, writer)) = self.ivars().writer.get() else { return };
        let (words, letter) = (writer.string().to_string(), next_letter(writer));
        let here = self.window().and_then(|window| window.firstResponder()).is_some_and(|first| std::ptr::addr_eq(&*first, &**writer));
        self.with(|viewer| {
            viewer.written(&words, letter);
            if here && !viewer.talk.typing {
                viewer.talk.typing = true;
                viewer.refresh();
            }
        });
    }

    fn write_commanded(&self, command: Sel) -> bool {
        let key = match () {
            () if command == sel!(cancelOperation:) => Key::Escape,
            () if command == sel!(insertNewline:) => Key::Enter,
            () if command == sel!(moveUp:) => Key::Up,
            () => return false,
        };
        // ⇧↵ begins another line.
        let flags = NSEvent::modifierFlags_class();
        let mods = Mods { shift: flags.contains(NSEventModifierFlags::Shift), option: flags.contains(NSEventModifierFlags::Option), command: false };
        let mut done = false;
        self.with(|viewer| done = viewer.write_key(key, mods));
        done
    }

    /// Gives the agent the picture on the clipboard, as a file: whether there was one.
    fn paste_picture(&self) -> bool {
        let board = NSPasteboard::generalPasteboard();
        // SAFETY: the types are AppKit's own names.
        let (file, string) = unsafe { (NSPasteboardTypeFileURL, NSPasteboardTypeString) };
        let has = |kind| board.stringForType(kind).is_some_and(|text| !text.to_string().trim().is_empty());
        // Words are pasted as words, also with a picture of them beside or when they begin with "/".
        if has(string) && !has(file) {
            return false;
        }
        let items = offered(&board);
        let files: Vec<PathBuf> = items.iter().filter_map(|item| match item.first()? {
            Source::File(path) => Some(path.clone()),
            Source::Data(bytes) => intake::kept(bytes),
            Source::Address(_) => None,
        }).collect();
        if files.is_empty() {
            return false;
        }
        self.with(|viewer| viewer.attach(&files));
        true
    }

    fn over(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> (f64, f64) {
        let point = self.convertPoint_fromView(sender.draggingLocation(), None);
        (point.x, point.y)
    }

    fn dragging(&self, sender: &ProtocolObject<dyn NSDraggingInfo>, items: Vec<Item>) -> NSDragOperation {
        let (x, y) = self.over(sender);
        let mut taken = false;
        self.with(|viewer| taken = viewer.held(items, x, y, option_down()));
        if taken { NSDragOperation::Copy } else { NSDragOperation::None }
    }

    fn at(&self, event: &NSEvent) -> (f64, f64) {
        let point = self.convertPoint_fromView(event.locationInWindow(), None);
        (point.x, point.y)
    }

    /// Runs something on the viewer, then brings AppKit in line with what it became. Nothing of
    /// AppKit is called while the viewer is borrowed: it may call back.
    fn with(&self, act: impl FnOnce(&mut Viewer)) {
        let Ok(mut viewer) = self.ivars().viewer.try_borrow_mut() else { return };
        act(&mut viewer);
        let (ask, folder) = (std::mem::take(&mut viewer.ask), std::mem::take(&mut viewer.ask_folder));
        let paste = std::mem::take(&mut viewer.ask_paste);
        let clip = viewer.clip.take();
        let (stale, wake) = (viewer.stale, viewer.wake());
        if let Ok(mut watched) = WATCHED.lock()
            && !watched.iter().eq(viewer.watched())
        {
            *watched = viewer.watched().cloned().collect();
        }
        drop(viewer);
        if stale && let Some(link) = self.ivars().link.get() {
            link.setPaused(false);
        }
        if let Some(delay) = wake {
            // One is enough, the next to come: there would be another for each move of the mouse.
            // SAFETY: `wake` is defined above and takes no argument.
            unsafe {
                let () = msg_send![objc2::class!(NSObject), cancelPreviousPerformRequestsWithTarget: self, selector: sel!(wake), object: None::<&AnyObject>];
                self.performSelector_withObject_afterDelay(sel!(wake), None, delay.as_secs_f64()) };
        }
        self.sync_text();
        self.sync_writer();
        if let Some(clip) = clip {
            put(&clip, &NSPasteboard::generalPasteboard());
        }
        if ask {
            self.ask_file();
        }
        if folder {
            self.ask_folder();
        }
        if paste {
            self.paste();
        }
    }

    fn paste(&self) {
        let items = offered(&NSPasteboard::generalPasteboard());
        self.with(|viewer| viewer.paste(items));
    }

    fn pressed(&self, event: &NSEvent) -> bool {
        let Some(key) = key(event) else { return false };
        let mut done = false;
        self.with(|viewer| done = viewer.key(key, mods(event)));
        self.point();
        done
    }

    fn point(&self) {
        let viewer = self.ivars().viewer.borrow();
        let cursor = match () {
            () if viewer.panning() => NSCursor::closedHandCursor(),
            () if viewer.pointing() => NSCursor::pointingHandCursor(),
            () => NSCursor::arrowCursor(),
        };
        cursor.set();
    }

    fn fit(&self) {
        let size = self.bounds().size;
        let scale = self.window().map_or(2.0, |window| window.backingScaleFactor());
        if size.width < 1.0 || size.height < 1.0 {
            return;
        }
        let layer = &self.ivars().layer;
        layer.setContentsScale(scale);
        layer.setDrawableSize(CGSize { width: (size.width * scale).round(), height: (size.height * scale).round() });
        self.with(|viewer| viewer.resized(size.width, size.height, scale));
    }

    /// The display is ready for a frame and hands over the buffer to draw it in.
    fn tick(&self, link: &CAMetalDisplayLink, update: &CAMetalDisplayLinkUpdate) {
        let state = self.ivars();
        let Ok(mut viewer) = state.viewer.try_borrow_mut() else { return };
        let mut bench = state.bench.borrow_mut();
        if let Some(bench) = bench.as_mut() {
            bench.step(&mut viewer, update.targetPresentationTimestamp());
        }
        let moving = viewer.animate();
        let pace = viewer.pace();
        if state.pace.replace(pace) != pace {
            link.setPreferredFrameRateRange(CAFrameRateRange { minimum: pace / 2.0, maximum: pace, preferred: pace });
        }
        if !viewer.stale && bench.is_none() {
            link.setPaused(!moving);
            return;
        }
        let begun = Instant::now();
        let drawable = update.drawable();
        // Glass reads what is drawn so far, which a drawable allows only when told in advance.
        let reads = viewer.doc().and_then(|doc| doc.upload.as_ref()).is_some_and(crate::gpu::Upload::looks_under);
        if state.layer.framebufferOnly() == reads {
            state.layer.setFramebufferOnly(!reads);
        }
        if reads && drawable.texture().isFramebufferOnly() {
            return;
        }
        if viewer.gpu.recover() {
            viewer.fail("A shader took the GPU too long and was stopped");
        }
        let Some(commands) = viewer.gpu.queue.commandBuffer() else { return };
        state.painter.borrow_mut().paint(&mut viewer, &state.loader, &commands, &drawable.texture());
        commands.presentDrawable(ProtocolObject::from_ref(&*drawable));
        commands.commit();
        viewer.gpu.watch(&commands);
        if let Some(bench) = bench.as_mut() {
            bench.drew(begun.elapsed(), &commands);
        }
        if !state.shown.replace(true) && std::env::var_os("FASTPENCIL_TIMING").is_some() {
            commands.waitUntilCompleted();
            eprintln!("first frame {:.1} ms after launch", state.started.elapsed().as_secs_f64() * 1e3);
        }
    }

    fn text_view(&self) -> &NSTextView {
        self.ivars().text.get_or_init(|| {
            let text = NSTextView::initWithFrame(NSTextView::alloc(self.mtm()), CGRect::default());
            text.setDrawsBackground(false);
            text.setRichText(false);
            text.setAllowsUndo(true);
            text.setAutomaticQuoteSubstitutionEnabled(false);
            text.setAutomaticDashSubstitutionEnabled(false);
            text.setAutomaticTextReplacementEnabled(false);
            text.setAutomaticSpellingCorrectionEnabled(false);
            text.setContinuousSpellCheckingEnabled(false);
            text.setTextContainerInset(NSSize { width: 0.0, height: 0.0 });
            text.setHorizontallyResizable(false);
            text.setVerticallyResizable(false);
            // SAFETY: the container is the view's own, read on the main thread.
            if let Some(container) = unsafe { text.textContainer() } {
                container.setLineFragmentPadding(0.0);
            }
            let font = Font::system(18.0, false);
            // SAFETY: a CTFont is an NSFont: the two are toll-free bridged.
            text.setFont(Some(unsafe { &*(font.address() as *const NSFont) }));
            // The search draws the letters and the place of the next one itself.
            text.setTextColor(Some(&NSColor::clearColor()));
            text.setInsertionPointColor(Some(&NSColor::clearColor()));
            text.setDelegate(Some(ProtocolObject::from_ref(self)));
            text
        })
    }

    fn writer(&self) -> &(Retained<NSScrollView>, Retained<NSTextView>) {
        self.ivars().writer.get_or_init(|| {
            let text = NSTextView::initWithFrame(NSTextView::alloc(self.mtm()), CGRect::default());
            text.setDrawsBackground(false);
            text.setRichText(false);
            text.setAllowsUndo(true);
            text.setAutomaticQuoteSubstitutionEnabled(false);
            text.setAutomaticDashSubstitutionEnabled(false);
            text.setTextContainerInset(NSSize { width: 0.0, height: 0.0 });
            text.setHorizontallyResizable(false);
            text.setVerticallyResizable(true);
            text.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
            // SAFETY: the container is the view's own, read on the main thread.
            if let Some(container) = unsafe { text.textContainer() } {
                container.setLineFragmentPadding(0.0);
                container.setWidthTracksTextView(true);
            }
            // As tall as the lines the panel makes room for.
            let lines = NSMutableParagraphStyle::new();
            lines.setMinimumLineHeight(crate::agent::draw::LEADING.into());
            lines.setMaximumLineHeight(crate::agent::draw::LEADING.into());
            text.setDefaultParagraphStyle(Some(&lines));
            let font = Font::system(crate::agent::prose::SIZE, false);
            // SAFETY: a CTFont is an NSFont: the two are toll-free bridged.
            text.setFont(Some(unsafe { &*(font.address() as *const NSFont) }));
            let color = |[r, g, b, a]: [f32; 4]| NSColor::colorWithSRGBRed_green_blue_alpha(r.into(), g.into(), b.into(), a.into());
            text.setTextColor(Some(&color(crate::ui::TEXT)));
            text.setInsertionPointColor(Some(&color(crate::ui::SIGNAL)));
            text.setDelegate(Some(ProtocolObject::from_ref(self)));
            let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(self.mtm()), CGRect::default());
            scroll.setDrawsBackground(false);
            scroll.setHasVerticalScroller(false);
            scroll.setDocumentView(Some(&text));
            (scroll, text)
        })
    }

    /// Lays the text view over the place to write in, with the words of the conversation shown.
    fn sync_writer(&self) {
        let state = self.ivars();
        let now = {
            let Ok(viewer) = state.viewer.try_borrow() else { return };
            // While it slides in there is nothing to lie over yet, and a search covers it.
            let there = viewer.talk.turned.is_none() && viewer.palette.is_none();
            let field = crate::agent::draw::field(&viewer).filter(|_| there);
            field.zip(viewer.chat().map(|chat| ((chat.number, viewer.talk.rewritten), chat.draft.clone()))).map(|(field, (key, words))| (field, key, words, viewer.talk.typing))
        };
        let Some((field, key, words, types)) = now else {
            if let Some((scroll, _)) = state.writer.get().filter(|(scroll, _)| unsafe { scroll.superview() }.is_some()) {
                let had = state.writing.replace(false);
                scroll.removeFromSuperview();
                if let Some(window) = self.window().filter(|_| had && !state.typing.get()) {
                    window.makeFirstResponder(Some(self));
                }
            }
            return;
        };
        let (scroll, text) = self.writer();
        let [x0, y0, x1, y1] = field.map(f64::from);
        let frame = CGRect { origin: CGPoint { x: x0, y: y0 }, size: CGSize { width: x1 - x0, height: y1 - y0 } };
        if scroll.frame() != frame {
            scroll.setFrame(frame);
            text.setMinSize(frame.size);
            text.setMaxSize(CGSize { width: frame.size.width, height: 1e7 });
            text.setFrameSize(CGSize { width: frame.size.width, height: text.frame().size.height.max(frame.size.height) });
        }
        // SAFETY: only read, on the main thread.
        if unsafe { scroll.superview() }.is_none() {
            self.addSubview(scroll);
        }
        if state.written.replace(key) != key && text.string().to_string() != words {
            text.setString(&NSString::from_str(&words));
            // What was typed before cannot be put back in other words.
            text.breakUndoCoalescing();
            if let Some(undo) = text.undoManager() {
                undo.removeAllActions();
            }
            text.scrollRangeToVisible(NSRange { location: words.encode_utf16().count(), length: 0 });
        }
        if state.writing.replace(types) != types
            && let Some(window) = self.window()
        {
            if types { window.makeFirstResponder(Some(text)) } else { window.makeFirstResponder(Some(self)) };
        }
    }

    /// The text is emptied for every search, and what was typed in the last one cannot be put
    /// back in it: AppKit throws when it tries.
    fn forget_typing(&self) {
        let text = self.text_view();
        text.breakUndoCoalescing();
        if let Some(undo) = text.undoManager() {
            undo.removeAllActions();
        }
    }

    /// Shows the text view while there is a search, and takes it away after.
    fn sync_text(&self) {
        let (open, field) = {
            let viewer = self.ivars().viewer.borrow();
            (viewer.palette.is_some(), viewer.palette_input())
        };
        if self.ivars().typing.replace(open) == open {
            return;
        }
        let text = self.text_view();
        if !open {
            self.forget_typing();
            text.removeFromSuperview();
            if let Some(window) = self.window() {
                window.makeFirstResponder(Some(self));
            }
            return;
        }
        text.setString(&NSString::from_str(""));
        let [x0, y0, x1, y1] = field.map(f64::from);
        text.setFrame(CGRect { origin: CGPoint { x: x0, y: y0 }, size: CGSize { width: x1 - x0, height: y1 - y0 } });
        self.addSubview(text);
        self.forget_typing();
        if let Some(window) = self.window() {
            window.makeFirstResponder(Some(text));
        }
    }

    fn ask_folder(&self) {
        let panel = NSOpenPanel::openPanel(self.mtm());
        panel.setCanChooseFiles(false);
        panel.setCanChooseDirectories(true);
        panel.setCanCreateDirectories(true);
        panel.setPrompt(Some(&NSString::from_str("Export")));
        panel.setMessage(Some(&NSString::from_str("A PNG of each layer picked goes in this folder")));
        if panel.runModal() == NSModalResponseOK
            && let Some(folder) = panel.URLs().iter().next().and_then(|url| url.path())
        {
            self.with(|viewer| viewer.export(folder.to_string().as_ref()));
        }
    }

    fn ask_file(&self) {
        let panel = NSOpenPanel::openPanel(self.mtm());
        panel.setAllowsMultipleSelection(true);
        // A folder becomes a workspace.
        panel.setCanChooseDirectories(true);
        panel.setMessage(Some(&NSString::from_str("Open .fig files, or add a folder as a workspace")));
        #[allow(deprecated)]
        panel.setAllowedFileTypes(Some(&NSArray::from_retained_slice(&[NSString::from_str("fig")])));
        if panel.runModal() == NSModalResponseOK {
            let paths: Vec<PathBuf> = panel.URLs().iter().filter_map(|url| url.path()).map(|path| PathBuf::from(path.to_string())).collect();
            self.with(|viewer| paths.iter().for_each(|path| viewer.open(path)));
        }
    }
}

/// The view, for threads that may only ask the main one to call it.
struct Main(Cell<Option<NonNull<AnyObject>>>);

// SAFETY: the pointer is set before any other thread sees it and the view lives as long as the
// process; other threads only pass it to `performSelectorOnMainThread`, which any thread may call.
unsafe impl Send for Main {}
// SAFETY: as above.
unsafe impl Sync for Main {}

impl Main {
    fn call(&self, method: Sel) {
        if let Some(view) = self.0.get() {
            // SAFETY: the methods named take no argument and run on the main thread.
            let () = unsafe { msg_send![view.as_ref(), performSelectorOnMainThread: method, withObject: None::<&AnyObject>, waitUntilDone: false] };
        }
    }
}

/// Looks at the open files' dates off the main thread, which hears only of a change.
fn watch(main: std::sync::Arc<Main>) {
    std::thread::spawn(move || {
        let mut known = Vec::new();
        let bell = Bell::new();
        loop {
            // An agent's word comes at once; what other programs write, at the next look.
            let rang = bell.wait(Duration::from_millis(300));
            let mut paths = WATCHED.lock().map(|paths| paths.clone()).unwrap_or_default();
            paths.extend(crate::home::list());
            let now: Vec<_> = paths.iter().map(|path| crate::doc::modified(path)).collect();
            if rang || now != known {
                known = now;
                main.call(sel!(filesChanged));
            }
        }
    });
}

pub static WATCHED: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

define_class!(
    // SAFETY: NSObject has no subclassing requirements.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = OnceCell<Retained<View>>]
    #[name = "FastPencilDelegate"]
    struct Delegate;

    // SAFETY: the protocol asks nothing of implementers.
    unsafe impl NSObjectProtocol for Delegate {}

    // SAFETY: the methods have the protocol's signatures.
    unsafe impl NSApplicationDelegate for Delegate {
        #[unsafe(method(applicationShouldTerminateAfterLastWindowClosed:))]
        fn ends_with_window(&self, _: &NSApplication) -> bool {
            true
        }

        #[unsafe(method(applicationWillTerminate:))]
        fn ends(&self, _: &NSNotification) {
            crate::play::sweep();
            if let Some(view) = self.ivars().get() {
                view.with(|viewer| {
                    viewer.online = None;
                    viewer.talk.end();
                });
            }
        }

        #[unsafe(method(applicationDidBecomeActive:))]
        fn became_active(&self, _: &NSNotification) {
            if let Some(view) = self.ivars().get() {
                view.with(|viewer| {
                    viewer.calm = calm();
                    viewer.follow();
                });
            }
        }

        #[unsafe(method(applicationDidResignActive:))]
        fn resigned_active(&self, _: &NSNotification) {
            if let Some(view) = self.ivars().get() {
                view.with(Viewer::keys_left);
            }
        }

        #[unsafe(method(application:openURLs:))]
        fn open_urls(&self, _: &NSApplication, urls: &NSArray<NSURL>) {
            let paths: Vec<PathBuf> = urls.iter().filter_map(|url| url.path()).map(|path| PathBuf::from(path.to_string())).collect();
            if let Some(view) = self.ivars().get() {
                view.with(|viewer| paths.iter().for_each(|path| viewer.open(path)));
            }
        }
    }
);

/// Whether the person asked for less motion, of the system or of FastPencil alone.
fn calm() -> bool {
    std::env::var_os("FASTPENCIL_CALM").is_some() || NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

fn menu(mtm: MainThreadMarker) -> Retained<NSMenu> {
    let bar = NSMenu::new(mtm);
    let add = |title: &str, items: &[(&str, Sel, &str)]| {
        let holder = NSMenuItem::new(mtm);
        let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(title));
        for (name, action, key) in items {
            // SAFETY: the actions are AppKit's own.
            unsafe { menu.addItemWithTitle_action_keyEquivalent(&NSString::from_str(name), Some(*action), &NSString::from_str(key)) };
        }
        holder.setSubmenu(Some(&menu));
        bar.addItem(&holder);
    };
    add("FastPencil", &[("Hide FastPencil", sel!(hide:), "h"), ("Quit FastPencil", sel!(terminate:), "q")]);
    // The search field finds its shortcuts here.
    add("Edit", &[("Undo", sel!(undo:), "z"), ("Redo", sel!(redo:), "Z"), ("Cut", sel!(cut:), "x"), ("Copy", sel!(copy:), "c"), ("Paste", sel!(paste:), "v"), ("Select All", sel!(selectAll:), "a")]);
    add("Window", &[("Minimize", sel!(performMiniaturize:), "m"), ("Close", sel!(performClose:), "w"), ("Enter Full Screen", sel!(toggleFullScreen:), "f")]);
    // ⌘F alone searches: this one is the system's ⌃⌘F.
    let full = bar.itemAtIndex(2).and_then(|window| window.submenu()).and_then(|window| window.itemAtIndex(2));
    if let Some(full) = full {
        full.setKeyEquivalentModifierMask(NSEventModifierFlags::Control | NSEventModifierFlags::Command);
    }
    bar
}

pub fn run(files: &[PathBuf], bench: Option<Bench>, started: Instant) -> Result<(), String> {
    let mtm = MainThreadMarker::new().ok_or("the window must open on the main thread")?;
    let app = NSApplication::sharedApplication(mtm);
    let measuring = bench.is_some();
    app.setActivationPolicy(if measuring { NSApplicationActivationPolicy::Accessory } else { NSApplicationActivationPolicy::Regular });
    let mut viewer = Viewer::new(Gpu::new()?);
    let screen = NSScreen::mainScreen(mtm).map_or(CGSize { width: 1440.0, height: 900.0 }, |screen| screen.visibleFrame().size);
    let size = if bench.is_some() { CGSize { width: 1440.0, height: 900.0 } } else { CGSize { width: (screen.width * 0.9).min(1680.0), height: (screen.height * 0.92).min(1050.0) } };
    viewer.resized(size.width, size.height, 2.0);
    if !measuring {
        viewer.tail = live::folder().map(|folder| Tail::new(folder.join("live")));
        viewer.calm = calm();
        viewer.list = fastpencil_core::highlight::path();
        viewer.links = fastpencil_core::online::folder().map(|folder| folder.join("links"));
        // As events name them: whole, with no links on the way.
        viewer.scratch = [std::env::temp_dir(), "/tmp".into(), "/var/folders".into()].iter().filter_map(|folder| folder.canonicalize().ok()).collect();
    }
    std::thread::spawn(crate::play::sweep);
    if bench.is_none() {
        Online::sync();
    }
    if !measuring {
        viewer.talk = Talk::new(|| {});
        viewer.talk.native = true;
    }
    files.iter().for_each(|file| viewer.open(file));
    let view = View::new(viewer, bench, started, mtm);
    let style = NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | NSWindowStyleMask::Miniaturizable | NSWindowStyleMask::Resizable | NSWindowStyleMask::FullSizeContentView;
    let frame = CGRect { origin: CGPoint { x: 0.0, y: 0.0 }, size };
    // SAFETY: the window is kept by the application until it closes, and is not released then.
    let window = unsafe {
        let window = NSWindow::initWithContentRect_styleMask_backing_defer(NSWindow::alloc(mtm), frame, style, NSBackingStoreType::Buffered, false);
        window.setReleasedWhenClosed(false);
        window
    };
    window.setTitlebarAppearsTransparent(true);
    window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
    window.setTitle(&NSString::from_str("FastPencil"));
    window.setMinSize(NSSize { width: 760.0, height: 480.0 });
    let [red, green, blue, alpha] = crate::ui::GROUND.map(f64::from);
    window.setBackgroundColor(Some(&NSColor::colorWithSRGBRed_green_blue_alpha(red, green, blue, alpha)));
    // SAFETY: the name is AppKit's own.
    window.setAppearance(NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua }).as_deref());
    // An empty toolbar makes the title bar as tall as ours, which centers the traffic lights.
    let toolbar = NSToolbar::new(mtm);
    window.setToolbar(Some(&toolbar));
    window.setToolbarStyle(NSWindowToolbarStyle::UnifiedCompact);
    window.setContentView(Some(&view));
    window.setAcceptsMouseMovedEvents(true);
    window.makeFirstResponder(Some(&view));
    let link = CAMetalDisplayLink::initWithMetalLayer(<CAMetalDisplayLink as objc2::AnyThread>::alloc(), &view.ivars().layer);
    link.setDelegate(Some(ProtocolObject::from_ref(&*view)));
    // SAFETY: the mode is Foundation's own, and the run loop is this thread's.
    unsafe { link.addToRunLoop_forMode(&NSRunLoop::mainRunLoop(), NSRunLoopCommonModes) };
    let _ = view.ivars().link.set(link);
    let delegate = Delegate::alloc(mtm).set_ivars(OnceCell::from(view.clone()));
    // SAFETY: NSObject's own initializer.
    let delegate: Retained<Delegate> = unsafe { msg_send![super(delegate), init] };
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    app.setMainMenu(Some(&menu(mtm)));
    // The workspaces are looked through on another thread: macOS holds up whoever reads a folder
    // of the person's until they allow it, and the window has to be there by then.
    view.with(Viewer::follow);
    window.center();
    if measuring {
        // A measurement never takes the keyboard from what the person is doing.
        // It floats, since a covered window is given no frames.
        window.setLevel(NSFloatingWindowLevel);
        window.orderFrontRegardless();
    } else {
        // For checks that run beside a person at work: in sight, without taking the keyboard.
        if std::env::var_os("FASTPENCIL_BACKGROUND").is_some() {
            window.setLevel(NSFloatingWindowLevel);
            window.orderFrontRegardless();
        } else {
            window.makeKeyAndOrderFront(None);
            #[allow(deprecated)]
            app.activateIgnoringOtherApps(true);
        }
    }
    app.run();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clipboard_gets_what_was_copied() {
        // A clipboard of its own, so the test leaves the person's alone.
        let board = NSPasteboard::pasteboardWithUniqueName();
        put(&Clip::Png(vec![1, 2, 3]), &board);
        // SAFETY: the types are AppKit's own names.
        let (png, string) = unsafe { (NSPasteboardTypePNG, NSPasteboardTypeString) };
        assert_eq!(board.dataForType(png).map(|data| data.to_vec()), Some(vec![1, 2, 3]));
        put(&Clip::Text("\"Button\" 1:2".into()), &board);
        assert_eq!(board.stringForType(string).map(|text| text.to_string()).as_deref(), Some("\"Button\" 1:2"));
        assert!(board.dataForType(png).is_none());
    }

    #[test]
    fn a_drag_or_the_clipboard_gives_the_best_there_is() {
        let board = NSPasteboard::pasteboardWithUniqueName();
        let from_web = |address: &str| vec![Source::Address(address.into())];
        put(&Clip::Text("https://a.b/c.png\nhttps://a.b/d.mp4".into()), &board);
        assert_eq!(offered(&board), [from_web("https://a.b/c.png"), from_web("https://a.b/d.mp4")]);
        put(&Clip::Text("just words".into()), &board);
        assert_eq!(offered(&board), Vec::<Item>::new());
        // A browser copies a still of what moves, and says in HTML where the whole of it is.
        // SAFETY: the type is AppKit's own name.
        let html = unsafe { NSPasteboardTypeHTML };
        for (address, first) in [("https://a.b/c.gif", true), ("https://a.b/c.png", false)] {
            put(&Clip::Png(vec![1, 2, 3]), &board);
            board.setString_forType(&NSString::from_str(&format!("<img src=\"{address}\">")), html);
            let (web, still) = (Source::Address(address.into()), Source::Data(vec![1, 2, 3]));
            assert_eq!(offered(&board), [if first { vec![web, still] } else { vec![still, web] }]);
        }
        board.clearContents();
        let url = NSURL::fileURLWithPath(&NSString::from_str("/tmp/a b.png"));
        assert!(board.writeObjects(&NSArray::from_retained_slice(&[ProtocolObject::from_retained(url)])));
        assert_eq!(offered(&board), [vec![Source::File("/tmp/a b.png".into())]]);
    }
}
