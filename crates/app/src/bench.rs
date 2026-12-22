//! `--bench <file> [seconds]`: pans and zooms a real window at the display's own rate and says
//! what each frame cost. The path is the same on every run.

use std::time::Duration;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_metal::MTLCommandBuffer;

use crate::viewer::Viewer;

pub struct Bench {
    seconds: f64,
    start: Option<f64>,
    last: f64,
    gaps: Vec<f64>,
    cpu: Vec<f64>,
    buffers: Vec<Retained<ProtocolObject<dyn MTLCommandBuffer>>>,
    gpu: Vec<f64>,
    refused: usize,
    why: Option<String>,
}

fn at(sorted: &[f64], share: f64) -> f64 {
    let last = sorted.len().saturating_sub(1);
    sorted.get((last as f64 * share).round() as usize).copied().unwrap_or(0.0)
}

fn told(name: &str, values: &mut [f64]) {
    values.sort_by(f64::total_cmp);
    println!("{name:<12} median {:>7.3} ms   p95 {:>7.3}   p99 {:>7.3}   max {:>7.3}   n={}", at(values, 0.5), at(values, 0.95), at(values, 0.99), at(values, 1.0), values.len());
}

impl Bench {
    pub fn new(seconds: f64) -> Self {
        Self { seconds, start: None, last: 0.0, gaps: Vec::new(), cpu: Vec::new(), buffers: Vec::new(), gpu: Vec::new(), refused: 0, why: None }
    }

    pub fn step(&mut self, viewer: &mut Viewer, now: f64) {
        let start = *self.start.get_or_insert(now);
        let step = if self.last > 0.0 { (now - self.last).min(0.05) } else { 0.0 };
        let t = now - start;
        // The first second is for the window to settle and the images to arrive.
        if t > 1.0 {
            self.gaps.push((now - self.last) * 1e3);
        } else {
            self.cpu.clear();
            self.gpu.clear();
        }
        self.last = now;
        self.collect(false);
        if t > self.seconds + 1.0 {
            self.collect(true);
            self.report();
            std::process::exit(0);
        }
        viewer.mouse = (720.0, 450.0);
        // One second panning there and back, one zooming in and out. Speeds are per second, so
        // the path is the same at any frame rate and what is drawn never leaves the screen.
        let turn = (t * std::f64::consts::TAU).cos();
        if (t as u64).is_multiple_of(2) {
            viewer.wheel(turn * 1600.0 * step, turn * 800.0 * step, false);
        } else {
            viewer.pinch((turn * 2.0 * step).exp());
        }
    }

    pub fn drew(&mut self, cpu: Duration, commands: &Retained<ProtocolObject<dyn MTLCommandBuffer>>) {
        self.cpu.push(cpu.as_secs_f64() * 1e3);
        self.buffers.push(commands.clone());
    }

    /// Reads the GPU's time from the frames it has finished.
    fn collect(&mut self, wait: bool) {
        let done = if wait { self.buffers.len() } else { self.buffers.len().saturating_sub(4) };
        for buffer in self.buffers.drain(..done) {
            buffer.waitUntilCompleted();
            // A frame the GPU refused takes no time, and would pass for a fast one.
            if let Some(error) = buffer.error() {
                self.refused += 1;
                self.why = Some(error.to_string());
                continue;
            }
            self.gpu.push((buffer.GPUEndTime() - buffer.GPUStartTime()) * 1e3);
        }
    }

    fn report(&mut self) {
        let mean = self.gaps.iter().sum::<f64>() / self.gaps.len().max(1) as f64;
        let mut sorted = self.gaps.clone();
        sorted.sort_by(f64::total_cmp);
        let usual = at(&sorted, 0.5);
        let missed = self.gaps.iter().filter(|gap| **gap > usual * 1.5).count();
        println!("frames       {:.1} fps   late {missed} of {}", 1e3 / mean, self.gaps.len());
        told("between", &mut self.gaps);
        told("cpu", &mut self.cpu);
        told("gpu", &mut self.gpu);
        if let Some(why) = &self.why {
            println!("refused      {} frames, not counted: {why}", self.refused);
        }
    }
}
