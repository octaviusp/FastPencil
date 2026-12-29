//! Makes of designs what the CLI sends a server, in a folder `tests/serve.py` serves:
//! `cargo run -p fastpencil-web --example pack -- <folder> <file.fig>...`
//!
//! `blobs/<sha256>` are the blobs, and `designs/<name>/<version>.json` the manifests, a new
//! version each time a design is not as it was.

use std::error::Error;
use std::path::Path;

use fastpencil_core::json::Json;
use fastpencil_core::{FigFile, media, pack};

fn main() -> Result<(), Box<dyn Error>> {
    let mut given = std::env::args().skip(1);
    let folder = given.next().ok_or("pack <folder> <file.fig>...")?;
    for file in given {
        println!("{}", design(folder.as_ref(), file.as_ref())?);
    }
    Ok(())
}

/// Keeps a blob, and says its hash and its size as a manifest does.
fn blob(folder: &Path, bytes: &[u8]) -> std::io::Result<[(&'static str, Json); 2]> {
    let hash = media::sha256(bytes);
    std::fs::create_dir_all(folder.join("blobs"))?;
    std::fs::write(folder.join("blobs").join(&hash), bytes)?;
    Ok([("hash", Json::text(hash)), ("size", Json::count(bytes.len()))])
}

fn design(folder: &Path, path: &Path) -> Result<String, Box<dyn Error>> {
    let file = FigFile::open(path)?;
    let (mut pages, mut shown) = (Vec::new(), Vec::new());
    for (id, name, packed) in pack::pages(&file)? {
        let [(_, hash), size] = blob(folder, &packed.bytes)?;
        pages.push(Json::Object(vec![("id", Json::text(id)), ("name", Json::text(name)), ("pack", hash), size, ("layers", Json::count(packed.layers))]));
        shown.extend(packed.media);
    }
    shown.sort();
    shown.dedup();
    let mut pictures = Vec::new();
    for name in shown {
        let Some(bytes) = file.image(&name) else { continue };
        let Ok((kind, _)) = media::head(&bytes) else { continue };
        let [hash, size] = blob(folder, &bytes)?;
        let place = if kind == media::Kind::Video { "videos" } else { "images" };
        pictures.push(Json::Object(vec![("name", Json::text(format!("{place}/{name}"))), hash, size, ("type", Json::text(kind.mime()))]));
    }
    let fig = blob(folder, &std::fs::read(path)?)?;
    let mut manifest = String::new();
    Json::Object(vec![("fig", Json::Object(fig.into())), ("media", Json::List(pictures)), ("pages", Json::List(pages))]).write(&mut manifest);

    let own = folder.join("designs").join(path.file_stem().ok_or("a design has a name")?);
    std::fs::create_dir_all(&own)?;
    let last = std::fs::read_dir(&own)?.filter_map(|entry| entry.ok()?.path().file_stem()?.to_str()?.parse::<u32>().ok()).max().unwrap_or(0);
    let known = |version: u32| own.join(format!("{version}.json"));
    if std::fs::read_to_string(known(last)).is_ok_and(|before| before == manifest) {
        return Ok(format!("{} is as version {last}", path.display()));
    }
    std::fs::write(known(last + 1), manifest)?;
    Ok(format!("{} is version {}", path.display(), last + 1))
}
