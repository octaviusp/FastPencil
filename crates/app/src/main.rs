//! FastPencil's window. `fastpencil-app [file.fig]…` opens it; the flags below run parts of it
//! without a person: `--shot` for the CLI, `--ui` for checks, `--bench` for measurements.

mod agent;
mod away;
mod bell;
mod bench;
mod carry;
mod crew;
mod doc;
mod gpu;
mod hero;
mod home;
mod icons;
mod images;
mod intake;
mod motion;
mod online;
mod over;
mod paint;
mod palette;
mod panels;
mod play;
mod reader;
mod script;
mod shot;
mod stage;
mod start;
mod thumbs;
mod variants;
mod ui;
mod viewer;
mod window;
mod work;

use std::path::PathBuf;
use std::time::Instant;

fn main() {
    let started = Instant::now();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match args[..] {
        ["--shot", file, scale, ref wanted @ ..] => shot::run(file.as_ref(), scale.parse().unwrap_or(1.0), wanted),
        ["--check"] => std::io::read_to_string(std::io::stdin()).map_err(|error| error.to_string()).and_then(|text| shot::check(&text)),
        ["--ui", file, to, steps] => script::run(file.as_ref(), to.as_ref(), steps),
        ["--bench", file, ref rest @ ..] => {
            let seconds = rest.first().and_then(|text| text.parse().ok()).unwrap_or(10.0);
            window::run(&[file.into()], Some(bench::Bench::new(seconds)), started)
        }
        _ => {
            let files: Vec<PathBuf> = args.iter().filter(|arg| !arg.starts_with('-')).map(PathBuf::from).collect();
            window::run(&files, None, started)
        }
    };
    if let Err(error) = done {
        eprintln!("fastpencil: {error}");
        std::process::exit(1);
    }
}
