//! Drives the viewer without a window and saves what it would show: `--ui <file> <out.png>
//! "<steps>"`. Steps are what a person does: `click x y`, `add x y` (with ⇧),
//! `double x y`, `drag x y x y`, `pan x y x y`, `export folder`,
//! `hold x y file-or-address` and `drop` (as `hold`) for what is dragged in, `paste text`,
//! `press x y`, `pull x y` and `release` for a drag that stops on the way,
//! `wheel dx dy`, `pinch f x y`, `move x y`, `key cmd+k`, `type words`, `shot path`. To see edits
//! come in, `wait ms` follows what agents do meanwhile and `snap path` saves that very moment,
//! `film folder seconds` all of them, and
//! `answer` waits for the agents of the panel. `size w h scale` is the window's.

use std::path::Path;
use std::time::{Duration, Instant};

use fastpencil_core::live::Tail;
use objc2_metal::{MTLCommandBuffer, MTLCommandQueue, MTLStorageMode, MTLTextureUsage};

use crate::gpu::{self, Gpu};
use crate::images::Pixels;
use crate::online::Online;
use crate::paint::{Loader, Painter};
use crate::reader::Reader;
use crate::viewer::{Key, Mods, Talk, Viewer};

struct Stage {
    viewer: Viewer,
    painter: Painter,
    loader: Loader,
}

impl Stage {
    fn frame(&mut self) -> Result<Pixels, String> {
        let (w, h) = ((self.viewer.size.0 * self.viewer.scale) as usize, (self.viewer.size.1 * self.viewer.scale) as usize);
        let usage = MTLTextureUsage::RenderTarget;
        let target = gpu::texture(&self.viewer.gpu.device, w, h, false, usage, MTLStorageMode::Shared)?;
        let commands = self.viewer.gpu.queue.commandBuffer().ok_or("Metal gave no command buffer")?;
        self.painter.paint(&mut self.viewer, &self.loader, &commands, &target);
        commands.commit();
        commands.waitUntilCompleted();
        Ok(crate::shot::pixels(&target, w, h))
    }

    /// Shows what others do for a while, as the window would.
    fn play(&mut self, time: Duration) -> Result<(), String> {
        let start = Instant::now();
        while start.elapsed() < time {
            self.loader.take(&mut self.viewer);
            self.viewer.follow();
            self.viewer.animate();
            std::thread::sleep(Duration::from_millis(4));
        }
        Ok(())
    }

    /// Saves what the window shows, thirty times a second, as `0001.png` and on in a folder.
    fn film(&mut self, folder: &Path, seconds: f64) -> Result<(), String> {
        const EVERY: Duration = Duration::from_millis(33);
        std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
        let start = Instant::now();
        std::thread::scope(|scope| {
            let mut work = Vec::new();
            for number in 1u32.. {
                let due = EVERY * number;
                if due.as_secs_f64() > seconds {
                    break;
                }
                self.play(due.saturating_sub(start.elapsed()))?;
                let mut pixels = self.frame()?;
                let to = folder.join(format!("{number:04}.png"));
                work.push(scope.spawn(move || crate::shot::write(&mut pixels, &to)));
            }
            work.into_iter().try_for_each(|one| one.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
        })
    }

    fn save(&mut self, to: &Path) -> Result<(), String> {
        crate::shot::write(&mut self.frame()?, to)
    }

    /// Lets motion finish and images arrive.
    fn settle(&mut self) -> Result<(), String> {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(400) {
            self.loader.take(&mut self.viewer);
            // The start screen is found on another thread, and what is dropped is put there by one.
            if self.viewer.active.is_none() || !self.viewer.carries.is_empty() || self.viewer.talk.works() || self.viewer.option_age() < 1.0 {
                self.viewer.follow();
            }
            self.viewer.animate();
            self.frame()?;
            std::thread::sleep(Duration::from_millis(8));
        }
        Ok(())
    }
}

fn key(name: &str) -> (Key, Mods) {
    let mut mods = Mods::default();
    let mut key = Key::Escape;
    for part in name.split('+') {
        match part {
            "cmd" => mods.command = true,
            "shift" => mods.shift = true,
            "alt" => mods.option = true,
            "esc" => key = Key::Escape,
            "enter" => key = Key::Enter,
            "up" => key = Key::Up,
            "down" => key = Key::Down,
            other => key = Key::Char(other.chars().next().unwrap_or(' ')),
        }
    }
    (key, mods)
}

pub fn run(file: &Path, to: &Path, steps: &str) -> Result<(), String> {
    let mut viewer = Viewer::new(Gpu::new()?);
    viewer.resized(1440.0, 900.0, 2.0);
    viewer.reader = Some(Reader::new(|| {}));
    viewer.online = Some(Online::new(|| {}));
    viewer.talk = Talk::new(|| {});
    viewer.calm = std::env::var_os("FASTPENCIL_CALM").is_some();
    viewer.list = fastpencil_core::highlight::path();
    viewer.tail = fastpencil_core::live::folder().map(|folder| Tail::new(folder.join("live")));
    if file.as_os_str() != "-" {
        viewer.open(file);
    }
    let mut stage = Stage { viewer, painter: Painter::default(), loader: Loader::new(|| {}) };
    stage.settle()?;
    for step in steps.split(';').map(str::trim).filter(|step| !step.is_empty()) {
        let (verb, rest) = step.split_once(' ').unwrap_or((step, ""));
        let numbers: Vec<f64> = rest.split_whitespace().filter_map(|word| word.parse().ok()).collect();
        let viewer = &mut stage.viewer;
        match (verb, &numbers[..]) {
            ("click" | "double" | "add", &[x, y]) => {
                viewer.mouse_moved(x, y);
                for clicks in 1..=if verb == "double" { 2 } else { 1 } {
                    viewer.mouse_down(x, y, clicks, Mods { shift: verb == "add", ..Mods::default() });
                    viewer.mouse_up();
                }
            }
            // Holds a button down, until it is let go.
            ("press", &[x, y]) => {
                viewer.mouse_moved(x, y);
                viewer.mouse_down(x, y, 1, Mods::default());
            }
            ("pull", &[x, y]) => viewer.mouse_dragged(x, y),
            ("release", _) => viewer.mouse_up(),
            ("move", &[x, y]) => viewer.mouse_moved(x, y),
            ("drag" | "pan", &[x, y, to_x, to_y]) => {
                viewer.mouse_moved(x, y);
                viewer.space = verb == "pan";
                viewer.mouse_down(x, y, 1, Mods::default());
                for part in 1..=8 {
                    let t = f64::from(part) / 8.0;
                    viewer.mouse_dragged(x + (to_x - x) * t, y + (to_y - y) * t);
                }
                viewer.mouse_up();
                viewer.space = false;
            }
            ("hold" | "drop", &[x, y, ..]) => {
                let what = rest.splitn(3, ' ').nth(2).unwrap_or_default();
                let items = crate::intake::named(&what.replace('|', "\n"));
                // It is held over the way there, as by a hand.
                viewer.held(items.clone(), x - 40.0, y - 20.0, Mods::default());
                viewer.held(items.clone(), x, y, Mods::default());
                if verb == "drop" {
                    viewer.dropped(items, x, y, Mods::default());
                    continue;
                }
            }
            ("paste", _) => {
                viewer.paste(crate::intake::named(&rest.replace('|', "\n")));
                continue;
            }
            ("export", _) => viewer.export(rest.as_ref()),
            ("wheel", &[dx, dy]) => viewer.wheel(dx, dy, false),
            ("pinch", &[factor, x, y]) => {
                viewer.mouse_moved(x, y);
                viewer.pinch(factor);
            }
            ("key", _) => {
                let (key, mods) = key(rest);
                let writes = viewer.palette.is_none() && viewer.talks() && viewer.talk.typing && !mods.command;
                if !(writes && viewer.write_key(key, mods)) && !writes {
                    viewer.key(key, mods);
                }
            }
            // In the search or, with none, to the agent; `|` begins another line.
            ("type", _) if viewer.palette.is_none() && viewer.talks() => {
                let words = rest.replace('|', "\n");
                viewer.written(&words, words.encode_utf16().count());
            }
            ("type", _) => viewer.typed(rest),
            // Until every agent of the panel is done, a minute and a half at most.
            ("answer", _) => {
                let start = Instant::now();
                while stage.viewer.talk.works() && start.elapsed() < Duration::from_secs(90) {
                    stage.play(Duration::from_millis(50))?;
                }
            }
            ("wait", &[ms]) => {
                stage.play(Duration::from_secs_f64(ms / 1000.0))?;
                continue;
            }
            ("size", &[w, h, scale]) => viewer.resized(w, h, scale),
            ("film", &[.., seconds]) => {
                let folder = rest.rsplit_once(' ').map_or(rest, |(folder, _)| folder);
                stage.film(folder.as_ref(), seconds)?;
                continue;
            }
            ("snap", _) => {
                stage.viewer.animate();
                stage.save(rest.as_ref())?;
                continue;
            }
            ("shot", _) => {
                stage.settle()?;
                stage.save(rest.as_ref())?;
                continue;
            }
            _ => return Err(format!("no such step: {step}")),
        }
        stage.settle()?;
    }
    stage.save(to)
}
