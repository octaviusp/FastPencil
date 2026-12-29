//! Several agents on one design: `team` gives each an area of its own, `brief` tells it all it
//! needs, and `edit --in` keeps it there.

use std::path::{Path, PathBuf};

use fastpencil_core::live::State;
use fastpencil_core::page::{self, Page};
use fastpencil_core::select::{self, Outline, fold};
use fastpencil_core::{FigFile, edit, file};

use crate::args::Args;
use fastpencil_core::json::Json;
use crate::ui::{Ui, table};
use crate::{load, look, see};

/// The room between areas, so one can grow a little without reaching the next.
const GAP: f32 = 120.0;
/// Lines of components, and of tokens, a brief holds before it says how to list the rest.
const LISTED: usize = 60;

/// An area as it is asked for: `Navbar`, or `Navbar=1440x72`.
#[derive(Debug, PartialEq)]
struct Ask<'a> {
    name: &'a str,
    w: &'a str,
    h: &'a str,
}

fn ask(word: &str) -> Result<Ask<'_>, String> {
    let (name, size) = word.rsplit_once('=').unwrap_or((word, "1440x900"));
    let side = |text: &str| matches!(text, "fill" | "hug") || text.parse::<f32>().is_ok_and(|side| side.is_finite() && side > 0.0);
    match size.split_once('x') {
        Some((w, h)) if side(w) && side(h) && !name.is_empty() => Ok(Ask { name, w, h }),
        _ => Err(format!("write an area as \"Name=1440x900\", not \"{word}\"")),
    }
}

/// Text between quotes, as the edit language reads it.
fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n"))
}

/// Text as one word of a shell.
fn word(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// How another agent's shell calls this program on this file.
fn call(path: &Path) -> String {
    let own = std::env::current_exe().and_then(|exe| exe.canonicalize()).unwrap_or_else(|_| "fastpencil".into());
    let found = std::env::var_os("PATH").and_then(|dirs| std::env::split_paths(&dirs).map(|dir| dir.join("fastpencil")).find(|exe| exe.is_file()));
    let program = match found.and_then(|exe| exe.canonicalize().ok()) {
        Some(exe) if exe == own => "fastpencil".to_owned(),
        _ => word(&own.to_string_lossy()),
    };
    let path = path.canonicalize().unwrap_or_else(|_| path.to_owned());
    format!("{program} -f {}", word(&path.to_string_lossy()))
}

fn one_file(paths: &[PathBuf]) -> Result<&Path, String> {
    match paths {
        [path] => Ok(path),
        _ => Err(format!("a team works on one file and there are {}: name it with -f <file.fig>", paths.len())),
    }
}

/// Where the areas go: the parent's id, the layers already in it by name, and, unless its layout
/// places them, the free spot to start from.
struct Ground {
    parent: String,
    name: String,
    taken: Vec<(String, String)>,
    spot: Option<(f32, f32)>,
}

fn ground(file: &FigFile, wanted: Option<&str>) -> fastpencil_core::Result<Ground> {
    let outline = Outline::new(file);
    let named = |name: &str| wanted.is_none_or(|wanted| fold(wanted.trim()) == fold(name.trim()));
    let chosen = outline.pages().find(|&(.., name)| named(name)).map(|(at, record, name)| (at, file.doc.index.records[record].guid, name.to_owned()));
    let taken = |page: &Page, nodes: &[u32]| nodes.iter().map(|&at| &page.nodes[at as usize]).map(|node| (node.name.clone(), node.id())).collect();
    let spot = |page: &Page, nodes: &[u32]| {
        let boxes = || nodes.iter().map(|&at| page.nodes[at as usize].bounds());
        let right = boxes().map(|area| area.x1).reduce(f64::max).map_or(0.0, |right| right.ceil() as f32 + GAP);
        (right, boxes().map(|area| area.y0).reduce(f64::min).unwrap_or(0.0).floor() as f32)
    };
    if let Some((at, guid, name)) = chosen {
        let page = page::build(file, &page::variables(file), at)?;
        let top: Vec<u32> = (0..page.nodes.len() as u32).filter(|&node| page.nodes[node as usize].depth == 0).collect();
        return Ok(Ground { parent: select::id(guid), name, taken: taken(&page, &top), spot: Some(spot(&page, &top)) });
    }
    let query = wanted.unwrap_or_default();
    let found = see::locate(file, query)?;
    let Some(see::Found { page, node }) = found else {
        return Err(select::unknown("page or frame", query, outline.pages().map(|(.., name)| name)));
    };
    let children: Vec<u32> = page.children(node).collect();
    let parent = &page.nodes[node as usize];
    let spot = parent.layout.is_none().then(|| if children.is_empty() { (0.0, 0.0) } else { spot(&page, &children) });
    Ok(Ground { parent: parent.id(), name: parent.name.clone(), taken: taken(&page, &children), spot })
}

/// Makes the areas that are not there yet, in one save, and prints how to start an agent on each.
pub fn team(args: &Args, paths: &[PathBuf], out: &mut String) -> Result<(), String> {
    let path = one_file(paths)?;
    let asks = args.rest.iter().map(|word| ask(word)).collect::<Result<Vec<_>, _>>()?;
    if asks.is_empty() {
        return Err("name an area for each agent: fastpencil team \"Navbar=1440x72\" \"Sign in=1440x900\"".into());
    }
    if let Some((at, twice)) = asks.iter().enumerate().find(|(at, ask)| asks[..*at].iter().any(|other| other.name == ask.name)) {
        return Err(format!("area {} repeats the name \"{}\"", at + 1, twice.name));
    }
    let _turn = file::lock(path).map_err(|error| error.to_string())?;
    let mut file = FigFile::open_to_edit(path).map_err(|error| error.to_string())?;
    let Ground { parent, name: place, taken, spot } = ground(&file, args.area.as_deref()).map_err(|error| error.to_string())?;
    let mut spot = spot;
    let mut script = String::new();
    let there = |ask: &Ask| taken.iter().find(|(name, _)| name == ask.name).map(|(_, id)| id.clone());
    for ask in asks.iter().filter(|ask| there(ask).is_none()) {
        script.push_str(&format!("new frame {} in {parent} w={} h={} layout=column fill=#FFFFFF", quoted(ask.name), ask.w, ask.h));
        if let Some((x, y)) = &mut spot {
            script.push_str(&format!(" x={x} y={y}"));
            *x += ask.w.parse::<f32>().map_err(|_| format!("\"{}\" needs a width in numbers: only an auto layout frame has room to fill", ask.name))? + GAP;
        }
        script.push('\n');
    }
    let mut made = Vec::new();
    if !script.is_empty() {
        made = edit::run(&mut file, &script).map_err(|error| error.to_string())?;
        file.save(path).map_err(|error| error.to_string())?;
        args.tell(State::Designing, path, None, made.iter().map(|m| m.id.clone()).collect());
    }
    let mut made = made.into_iter();
    let areas: Vec<(&str, String, bool)> = asks
        .iter()
        .filter_map(|ask| match there(ask) {
            Some(id) => Some((ask.name, id, false)),
            None => made.next().map(|made| (ask.name, made.id, true)),
        })
        .collect();
    // Shown at once as places that wait for their agent.
    areas.iter().for_each(|(_, id, _)| args.tell(State::Waiting, path, Some(id), Vec::new()));
    let call = call(path);
    if args.json {
        let area = |(name, id, new): &(&str, String, bool)| {
            Json::Object(vec![("id", Json::text(id)), ("name", Json::text(*name)), ("new", Json::Bool(*new)), ("brief", Json::text(format!("{call} brief {id}")))])
        };
        Json::list(&areas, area).write(out);
        out.push('\n');
        return Ok(());
    }
    out.push_str(&format!("{} areas in {}, {place}\n", areas.len(), load::name(path)));
    let rows: Vec<Vec<String>> = areas.iter().map(|(name, id, new)| vec![id.clone(), (*name).to_owned(), if *new { "new" } else { "was there" }.to_owned()]).collect();
    table(out, "  ", &rows, Ui::new());
    out.push_str("\nStart one subagent per area, all at once. Give each its line, and what you want there:\n");
    for (name, id, _) in &areas {
        out.push_str(&format!("  Design \"{name}\". Run this first and follow it: {call} brief {id}\n"));
    }
    Ok(())
}

/// Says that an area is finished, for the person who watches. The file stays as it is.
pub fn done(args: &Args, paths: &[PathBuf], out: &mut String) -> Result<(), String> {
    let query = args.rest.first().ok_or("done with what? `fastpencil done <area>`")?;
    let (path, see::Found { page, node }) = see::one(paths, query)?;
    let area = &page.nodes[node as usize];
    args.tell(State::Done, path, Some(&area.id()), Vec::new());
    out.push_str(&format!("done      {}  {}\n", area.id(), area.name));
    let file = FigFile::open(path).map_err(|error| error.to_string())?;
    let left = fastpencil_core::lint::page(&page, Some(node), &page::variables(&file));
    if !left.is_empty() {
        out.push_str("but look at this first, and say done again:\n");
        see::told(&left, 8, out);
    }
    Ok(())
}

/// The first lines of a listing, and how to see the rest.
fn cut(listing: &str, more: &str, out: &mut String) {
    let lines: Vec<&str> = listing.lines().collect();
    for line in lines.iter().take(LISTED) {
        out.push_str(&format!("  {line}\n"));
    }
    if lines.len() > LISTED {
        out.push_str(&format!("  … {} more lines: {more}\n", lines.len() - LISTED));
    }
}

/// Where an agent draws its area. Designs that began as copies share ids, and often a name, so
/// the folder tells two workspaces apart.
fn picture(path: &Path, id: &str) -> PathBuf {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut folder = DefaultHasher::new();
    path.canonicalize().unwrap_or_else(|_| path.to_owned()).hash(&mut folder);
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    std::env::temp_dir().join(format!("{stem}-{}-{:08x}.png", id.replace(':', "-"), folder.finish() as u32))
}

/// Everything one agent needs to design its area, in one read.
pub fn brief(args: &Args, paths: &[PathBuf], out: &mut String) -> Result<(), String> {
    let query = args.rest.first().ok_or("brief on what? `fastpencil brief <area>`")?;
    let (path, see::Found { page, node }) = see::one(paths, query)?;
    let area = &page.nodes[node as usize];
    let (id, call) = (area.id(), call(path));
    args.tell(State::Starting, path, Some(&id), Vec::new());
    let picture = word(&picture(path, &id).to_string_lossy());
    out.push_str(&format!("You own \"{}\" ({id}), {}, in {}. Other agents are on the rest of this file now.\n\n", area.name, look::size((area.w, area.h)), page.name));
    out.push_str(&format!(
        "EDIT AND SEE  many ops in one call; all apply or none does. Then open the picture and fix what is off\n  {call} --in {id} edit -o {picture} - <<'END'\n  \
         new frame \"Actions\" in {id} layout=row gap=12 padding=16 align=center w=fill h=hug\n  \
         new text \"Title\" in @1 text=\"Hello\" fontSize=24 fontWeight=600\n  END\n\
         MORE  {call} help\n\n\
         RULES\n  \
         - Always pass --in {id} to edit: names then mean your layers, and nobody else's can change.\n  \
         - @1 is the first layer made by new, use or dup in that call, @2 the second; set does not count.\n    \
         In a long script use names instead, which work at once: new text \"Total\" in \"Summary\". Later calls use the ids printed,\n    \
         or those of: {call} tree {id}\n  \
         - Lay out with layout, gap, padding, fill and hug, not x and y: padding=\"8 16\",\n    align=start|center|end, justify=start|center|end|between, lineHeight=1.4. If your content is taller, set {id} h=hug.\n  \
         - Place a component below, with the texts of that copy: use \"Button\" in <node> \"Label\"=\"Buy now\"\n    \
         Later: set <its id>/Label text=\"Buy\". Do not redraw one, nor edit the shared one:\n    \
         if one or a token is missing or wrong, say so in your report.\n  \
         - Bind tokens where one fits: fill=$<name>.\n  \
         - When the last picture is right, run: {call} done {id}\n  \
         - Report what you made, what the last picture showed, and what is missing. Nothing else.\n"
    ));
    let siblings: Vec<String> = match area.depth {
        0 => page.nodes.iter().filter(|other| other.depth == 0 && other.guid != area.guid).map(|other| other.name.clone()).collect(),
        _ => page.children(area.parent).map(|at| &page.nodes[at as usize]).filter(|other| other.guid != area.guid).map(|other| other.name.clone()).collect(),
    };
    if !siblings.is_empty() {
        let more = if siblings.len() > 20 { format!(", and {} more", siblings.len() - 20) } else { String::new() };
        out.push_str(&format!("\nBESIDE YOU  {}{more}\n", siblings[..siblings.len().min(20)].join(", ")));
    }
    let (plain, one) = (Args::default(), [path.to_owned()]);
    let ui = Ui { color: false, width: 100 };
    let mut listing = String::new();
    look::components(&plain, &one, ui, &mut listing)?;
    out.push_str("\nCOMPONENTS\n");
    cut(&listing, &format!("{call} components <word>"), out);
    let texts = texts(path).map_err(|error| error.to_string())?;
    if !texts.is_empty() {
        out.push_str("\nTEXTS IN THEM  as in use \"Button\" in <node> \"Label\"=\"Buy now\"\n");
        cut(&texts, &format!("{call} tree <component>"), out);
    }
    listing.clear();
    look::tokens_list(&plain, &one, ui, &mut listing)?;
    out.push_str("\nTOKENS\n");
    cut(&listing, &format!("{call} tokens <word>"), out);
    // The language itself, so nobody spends a turn on asking for it.
    let help = include_str!("help.txt");
    let ops = help.split_once("EDIT OPS\n").and_then(|(_, rest)| rest.split_once("\nNODES")).map_or("", |(ops, _)| ops);
    out.push_str(&format!("\nALL OPS AND KEYS  pages and tokens are the lead's\n{ops}"));
    Ok(())
}

/// The text layers of each component by the path a copy's are changed with, a line each.
fn texts(path: &Path) -> fastpencil_core::Result<String> {
    let file = FigFile::open(path)?;
    let list = fastpencil_core::components::list(&file)?;
    let variables = page::variables(&file);
    let mut pages: Vec<usize> = list.iter().filter_map(|component| component.page).collect();
    pages.sort_unstable();
    pages.dedup();
    let mut out = String::new();
    for at in pages {
        let page = page::build(&file, &variables, at)?;
        for component in list.iter().filter(|component| component.page == Some(at) && !component.is_set) {
            let Some(node) = page.nodes.iter().position(|node| node.guid == component.guid && !node.inside) else { continue };
            let mut found = Vec::new();
            for under in node + 1..page.nodes[node].end as usize {
                let Some(text) = &page.nodes[under].text else { continue };
                let way = page.ancestry(under as u32);
                let names: Vec<&str> = way.iter().skip_while(|&&above| above as usize != node).skip(1).map(|&above| page.nodes[above as usize].name.as_str()).collect();
                let shown: String = text.chars.chars().take(24).collect();
                found.push(format!("{} \"{}\"", names.join("/"), shown.replace('\n', " ")));
            }
            if !found.is_empty() {
                out.push_str(&format!("    {}: {}\n", component.name, found.join(", ")));
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_an_area_with_or_without_its_size() {
        assert_eq!(ask("Sign in").unwrap(), Ask { name: "Sign in", w: "1440", h: "900" });
        assert_eq!(ask("Navbar=fillx72").unwrap(), Ask { name: "Navbar", w: "fill", h: "72" });
        for wrong in ["Navbar=wide", "=10x10", "Navbar=0x10", "Navbar=10x"] {
            assert!(ask(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn the_brief_names_the_layers_of_a_components_texts() {
        let path = std::env::temp_dir().join(format!("fastpencil-texts-{}.fig", std::process::id()));
        let _ = std::fs::remove_file(&path);
        FigFile::create(&path).unwrap();
        let mut file = FigFile::open_to_edit(&path).unwrap();
        let script = r#"new frame Row in "Page 1" layout=row; new frame Who in $1 layout=row; new text Label in $2 text="Ana"; component $1"#;
        fastpencil_core::edit::run(&mut file, script).unwrap();
        file.save(&path).unwrap();
        let told = texts(&path);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(told.unwrap(), "    Row: Who/Label \"Ana\"\n");
    }

    #[test]
    fn two_workspaces_never_share_a_picture() {
        let (a, b) = (picture(Path::new("/a/app.fig"), "1:2"), picture(Path::new("/b/app.fig"), "1:2"));
        assert!(a != b && a == picture(Path::new("/a/app.fig"), "1:2"));
    }

    #[test]
    fn names_and_paths_survive_their_quotes() {
        assert_eq!(quoted("a \"b\" \\"), r#""a \"b\" \\""#);
        assert_eq!(word("/it's here"), r"'/it'\''s here'");
    }

    #[test]
    fn a_team_gets_areas_apart_and_keeps_them_when_asked_again() {
        let path = std::env::temp_dir().join(format!("fastpencil-team-{}.fig", std::process::id()));
        let _ = std::fs::remove_file(&path);
        FigFile::create(&path).unwrap();
        let args = |words: &[&str], area: Option<&str>| Args { rest: words.iter().map(|w| (*w).to_owned()).collect(), area: area.map(str::to_owned), ..Args::default() };
        let paths = [path.clone()];
        let mut out = String::new();
        team(&args(&["Navbar=1440x72", "Sidebar=260x900"], None), &paths, &mut out).unwrap();
        team(&args(&["Navbar=1440x72", "Sign \"in\""], None), &paths, &mut out).unwrap();
        assert!(out.contains("was there"));
        let file = FigFile::open(&path).unwrap();
        let page = page::build(&file, &page::variables(&file), 0).unwrap();
        let spans: Vec<(f64, f32)> = page.nodes.iter().map(|node| (node.local.translation().x, node.w)).collect();
        assert_eq!(spans, [(0.0, 1440.0), (1560.0, 260.0), (1940.0, 1440.0)]);
        // In a frame with auto layout, its layout places them.
        let sidebar = page.nodes[1].id();
        team(&args(&["Top=fillx80", "Rest=fillxfill"], Some(&sidebar)), &paths, &mut out).unwrap();
        let file = FigFile::open(&path).unwrap();
        let page = page::build(&file, &page::variables(&file), 0).unwrap();
        let rest = page.nodes.iter().find(|node| node.name == "Rest").unwrap();
        assert_eq!((rest.w, rest.h, rest.local.translation().y), (260.0, 820.0, 80.0));
        let mut told = String::new();
        brief(&args(&[&sidebar], None), &paths, &mut told).unwrap();
        assert!(told.contains(&format!("--in {sidebar} edit -o")) && told.contains("Navbar"));
        std::fs::remove_file(path).unwrap();
    }
}
