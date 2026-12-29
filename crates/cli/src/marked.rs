//! What the person highlighted in the viewer: the list of it, and `--highlight`, which runs a
//! command on those layers without anyone naming them.

use std::path::{Path, PathBuf};

use fastpencil_core::highlight;
use fastpencil_core::page::{self, Page};
use fastpencil_core::select::{self, Outline};
use fastpencil_core::{FigFile, workspace};

use crate::args::{Args, Command};
use fastpencil_core::json::Json;
use crate::ui::{Ui, clip, table};
use crate::{load, look, make, see};

/// A file and the layers highlighted in it, in the order they were.
pub type Marks = Vec<(PathBuf, Vec<String>)>;

const NONE: &str = "nothing is highlighted: the person does it in the viewer, with Highlight or the H key on what is picked";

/// What is highlighted in the files named or, with none named, in all. Layers that are gone are
/// left out.
fn find(args: &Args) -> Result<Marks, String> {
    let list = highlight::path().ok_or("set HOME or XDG_CONFIG_HOME")?;
    let only = if args.files.is_empty() && args.workspaces.is_empty() { None } else { Some(workspace::files(&args.files, &args.workspaces)?) };
    let whole = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_owned());
    let only: Option<Vec<PathBuf>> = only.map(|files| files.iter().map(|file| whole(file)).collect());
    let mut marks: Marks = Vec::new();
    for mark in highlight::read(&list) {
        if !mark.file.exists() || only.as_ref().is_some_and(|only| !only.contains(&mark.file)) {
            continue;
        }
        match marks.iter_mut().find(|(file, _)| *file == mark.file) {
            Some((_, ids)) => ids.push(mark.id),
            None => marks.push((mark.file, vec![mark.id])),
        }
    }
    for (path, ids) in &mut marks {
        let file = FigFile::open(path).map_err(|error| load::describe(path, error))?;
        ids.retain(|id| select::parse_id(select::holder(id)).is_some_and(|guid| file.doc.index.find(guid).is_some()));
    }
    marks.retain(|(_, ids)| !ids.is_empty());
    if marks.is_empty() { Err(NONE.into()) } else { Ok(marks) }
}

/// Runs a command on what is highlighted.
pub fn run(args: &Args, ui: Ui, out: &mut String) -> Result<(), String> {
    let marks = find(args)?;
    let on = |rest: Vec<String>, area: Option<String>| Args { rest, area, ..args.clone() };
    let paths: Vec<PathBuf> = marks.iter().map(|(path, _)| path.clone()).collect();
    load::tell_apart(&paths);
    if args.command == Command::Edit {
        return make::edit(args, &paths, &marks, out);
    }
    if let Some(named) = args.rest.first() {
        return Err(format!("--highlight says which layers: leave \"{named}\" out, or leave --highlight out"));
    }
    if args.command == Command::Shot {
        return shots(args, &marks, out);
    }
    for (path, ids) in &marks {
        let path = std::slice::from_ref(path);
        if args.command == Command::Export {
            make::export(&on(ids.clone(), None), path, out)?;
            continue;
        }
        for id in ids {
            let one = on(vec![id.clone()], None);
            match args.command {
                Command::Tree => look::tree(&one, path, ui, out)?,
                Command::Show => see::show(&one, path, ui, out)?,
                _ => see::lint(&one, path, ui, out)?,
            }
        }
    }
    Ok(())
}

/// Layers of one page, by the id they were asked for.
type Spots<'a> = Vec<(&'a str, u32)>;

/// The pages of a file that hold some layers, each with those on it.
fn by_page<'a>(path: &Path, ids: &'a [String]) -> Result<Vec<(Page, Spots<'a>)>, String> {
    let file = FigFile::open(path).map_err(|error| load::describe(path, error))?;
    let outline = Outline::new(&file);
    let variables = page::variables(&file);
    let mut pages: Vec<(usize, Page, Spots)> = Vec::new();
    for id in ids {
        let holder = select::parse_id(select::holder(id)).and_then(|guid| file.doc.index.find(guid));
        let Some(at) = holder.and_then(|record| outline.page_of(record)) else { continue };
        if !pages.iter().any(|(known, ..)| *known == at) {
            pages.push((at, page::build(&file, &variables, at).map_err(|error| load::describe(path, error))?, Vec::new()));
        }
        let Some((_, page, found)) = pages.iter_mut().find(|(known, ..)| *known == at) else { continue };
        // One inside a copy goes when the component loses it.
        found.extend(select::find(std::slice::from_ref(page), id).ok().map(|(_, node)| (id.as_str(), node)));
    }
    Ok(pages.into_iter().map(|(_, page, found)| (page, found)).filter(|(_, found)| !found.is_empty()).collect())
}

/// A picture for each page with something highlighted, of those layers as they lie on it.
fn shots(args: &Args, marks: &Marks, out: &mut String) -> Result<(), String> {
    let target = args.out.as_ref().ok_or("shot needs somewhere to write: -o <file.png>")?;
    let mut wanted = Vec::new();
    for (path, ids) in marks {
        wanted.extend(by_page(path, ids)?.into_iter().map(|(_, found)| (path, found.iter().map(|(id, _)| *id).collect::<Vec<_>>().join("+"))));
    }
    for (at, (path, ids)) in wanted.iter().enumerate() {
        let stem = target.file_stem().unwrap_or_default().to_string_lossy();
        let to = if at == 0 { target.clone() } else { target.with_file_name(format!("{stem}-{}.png", at + 1)) };
        make::picture(args, path, ids, &to)?;
        out.push_str(&format!("{}\n", to.display()));
    }
    Ok(())
}

/// `highlighted`: each layer by the name `*1` that a script can call it, and `clear`.
pub fn highlighted(args: &Args, ui: Ui, out: &mut String) -> Result<(), String> {
    match args.rest.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => {}
        ["clear"] => {
            let list = highlight::path().ok_or("set HOME or XDG_CONFIG_HOME")?;
            for (path, ids) in find(args)? {
                highlight::change(&list, &path, Vec::clear)?;
                out.push_str(&format!("{}: {} no longer highlighted\n", load::name(&path), ids.len()));
            }
            return Ok(());
        }
        _ => return Err("usage: fastpencil highlighted [clear]".into()),
    }
    let marks = find(args)?;
    let mut rows = Vec::new();
    for (path, ids) in &marks {
        let pages = by_page(path, ids)?;
        let mut mine: Vec<(usize, Vec<(&'static str, String)>)> = Vec::new();
        for (page, found) in &pages {
            for &(id, node) in found {
                let (star, layer) = (ids.iter().position(|known| known == id).unwrap_or_default() + 1, &page.nodes[node as usize]);
                let whole = format!("{}/{}", page.name, page.path(node));
                mine.push((star, vec![("star", format!("*{star}")), ("id", id.to_owned()), ("type", layer.kind.label().to_owned()), ("path", whole), ("size", look::size((layer.w, layer.h)))]));
            }
        }
        mine.sort_by_key(|(star, _)| *star);
        if args.json {
            rows.extend(mine.into_iter().map(|(_, cells)| Json::Object(std::iter::once(("file", Json::text(path.display().to_string()))).chain(cells.into_iter().map(|(name, value)| (name, Json::text(value)))).collect())));
            continue;
        }
        out.push_str(&format!("{}\n", ui.bold(&path.display().to_string())));
        let cells: Vec<Vec<String>> = mine.into_iter().map(|(_, cells)| cells.into_iter().map(|(_, value)| clip(&value, 72)).collect()).collect();
        table(out, "  ", &cells, ui);
    }
    if args.json {
        Json::List(rows).write(out);
        out.push('\n');
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layer_in_a_copy_is_found_and_exported_as_any_other() {
        let path = std::env::temp_dir().join(format!("fastpencil-marked-{}.fig", std::process::id()));
        let _ = std::fs::remove_file(&path);
        FigFile::create(&path).unwrap();
        let mut file = FigFile::open(&path).unwrap();
        let script = "new page Kit; new frame Btn in Kit w=80 h=30; new text Label in Btn text=Go; component Btn; new page Home; use Btn in Home";
        let made = fastpencil_core::edit::run(&mut file, script).unwrap();
        file.save(&path).unwrap();
        let named = |name: &str| made.iter().rfind(|made| made.name == name).unwrap().id.clone();
        let label = format!("{}/{}", named("Btn"), named("Label"));
        // The one that is gone from the file is left out, and the pages are told apart.
        let ids = [label.clone(), named("Label"), "99:99".into()];
        let pages = by_page(&path, &ids).unwrap();
        let found: Vec<_> = pages.iter().map(|(page, found)| (page.name.as_str(), found.iter().map(|(id, _)| *id).collect::<Vec<_>>())).collect();
        assert_eq!(found, [("Home", vec![label.as_str()]), ("Kit", vec![named("Label").as_str()])]);
        for (query, code) in [(label.clone(), true), (format!("{}/Label", named("Btn")), true), (format!("{}/Nope", named("Btn")), false)] {
            let args = Args { command: Command::Export, rest: vec![query.clone()], ..Args::default() };
            let mut out = String::new();
            assert_eq!(make::export(&args, std::slice::from_ref(&path), &mut out).is_ok() && out.contains("Go"), code, "{query}: {out}");
        }
        std::fs::remove_file(path).unwrap();
    }
}
