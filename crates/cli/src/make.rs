//! The commands that produce: exports, shots, edits, and the viewer.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use fastpencil_core::code::{self, Generated, Language};
use fastpencil_core::components::{self, Component};
use fastpencil_core::edit::{Edited, Given, Made, run_with};
use fastpencil_core::file::{Lock, lock_folder};
use fastpencil_core::live::State;
use fastpencil_core::media;
use fastpencil_core::page;
use fastpencil_core::select::{self, Outline, RecordId, fold};
use fastpencil_core::{Error, FigFile, workspace};

use crate::args::Args;
use fastpencil_core::json::Json;
use crate::marked::Marks;
use crate::{load, see};

/// The components a query names in one file, the definition winning over its instances.
fn components_named<'a>(catalog: &'a [Component], query: &str) -> Vec<&'a Component> {
    let by = |test: &dyn Fn(&Component) -> bool| catalog.iter().filter(|c| test(c)).collect::<Vec<_>>();
    let id = select::parse_id(query);
    let exact = by(&|c| id.map_or(c.name == query, |guid| c.guid == guid || c.variants.iter().any(|v| v.guid == guid)));
    if !exact.is_empty() {
        return exact;
    }
    by(&|c| select::ends_path(&fold(&format!("{}/{}", c.page_name, c.name)), &fold(query)))
}

/// What to generate in one file: per query, the records it names there, with
/// their ids and where they are.
struct Wanted {
    catalog: Vec<Component>,
    named: Vec<Vec<(RecordId, String, String)>>,
}

fn wanted(file: &FigFile, queries: &[String]) -> fastpencil_core::Result<Wanted> {
    let catalog = components::list(file)?;
    let outline = Outline::new(file);
    let named = queries
        .iter()
        .map(|query| {
            let components = components_named(&catalog, query);
            if let Some(found) = inside(file, &outline, query) {
                vec![found]
            } else if components.is_empty() {
                // Any layer can be turned into a component's code.
                select::records(&outline, query).into_iter().map(|r| (r, outline.layer(r).id(), outline.path(r))).collect()
            } else {
                components.iter().map(|c| (c.record, c.id(), format!("{}/{}", c.page_name, c.name))).collect()
            }
        })
        .collect();
    Ok(Wanted { catalog, named })
}

/// A layer inside a copy, by the copy's id and the way to it: it is drawn as the copy has it, and
/// its code is that of the component's own layer.
fn inside(file: &FigFile, outline: &Outline, query: &str) -> Option<(RecordId, String, String)> {
    let (copy, _) = select::split_id(query)?;
    let at = outline.page_of(file.doc.index.find(select::parse_id(copy)?)?)?;
    let page = page::build(file, &page::variables(file), at).ok()?;
    let (_, node) = select::find(std::slice::from_ref(&page), query).ok()?;
    let record = file.doc.index.find(page.nodes[node as usize].guid)?;
    Some((record, page.address(node), format!("{}/{}", page.name, page.path(node))))
}

fn resolve(paths: &[PathBuf], queries: &[String], listed: &[Wanted]) -> Result<(), String> {
    for (at, query) in queries.iter().enumerate() {
        let hits: Vec<String> = paths.iter().zip(listed).flat_map(|(path, w)| w.named[at].iter().map(|(_, id, place)| format!("{id}  {place}  in {}", load::name(path)))).collect();
        match hits.len() {
            0 => {
                let names = listed.iter().flat_map(|w| &w.catalog).map(|c| c.name.as_str());
                return Err(select::unknown("component", query, names).to_string());
            }
            1 => {}
            _ => return Err(select::ambiguous(query, hits).to_string()),
        }
    }
    Ok(())
}

fn write_files(dir: &Path, generated: &Generated) -> Result<(), String> {
    for file in &generated.files {
        let path = dir.join(&file.path);
        let written = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&path, &file.contents));
        written.map_err(|error| format!("{}: {}", path.display(), fastpencil_core::said(&error)))?;
    }
    Ok(())
}

fn print_files(generated: &Generated, out: &mut String) {
    for file in &generated.files {
        match std::str::from_utf8(&file.contents) {
            Ok(text) => out.push_str(&format!("// ==> {}\n{text}\n", file.path)),
            Err(_) => out.push_str(&format!("// ==> {} ({} bytes; write it with -o <dir>)\n", file.path, file.contents.len())),
        }
    }
}

pub fn export(args: &Args, paths: &[PathBuf], out: &mut String) -> Result<(), String> {
    let language = match args.to.as_deref() {
        None | Some("react") => Some(Language::React),
        Some("tailwind") => Some(Language::Tailwind),
        Some("html") => Some(Language::Html),
        Some("png") => None,
        Some(other) => return Err(format!("--to takes react, tailwind, html or png, not \"{other}\"")),
    };
    if args.all && !args.rest.is_empty() {
        return Err(format!("--all exports every component, and \"{}\" names one: use one or the other", args.rest[0]));
    }
    if !args.all && args.rest.is_empty() {
        return Err("name what to export, or pass --all: `fastpencil export <node>... | --all`".into());
    }
    let listed = load::each(paths, |file| wanted(file, &args.rest))?;
    resolve(paths, &args.rest, &listed)?;
    match language {
        Some(language) => code(args, paths, &listed, language, out),
        None => images(args, paths, &listed, out),
    }
}

/// A name as a file, distinct from those already `taken` whatever the case.
fn file_name(name: &str, taken: &mut Vec<String>) -> String {
    let clean: String = name.chars().map(|c| if c.is_alphanumeric() || " -_.,=()".contains(c) { c } else { '-' }).collect();
    let clean = match clean.trim_matches(['.', ' ']) {
        "" => "layer",
        clean => clean,
    };
    let mut names = std::iter::once(clean.to_owned()).chain((2..).map(|number| format!("{clean} {number}")));
    let name = names.find(|name| !taken.contains(&name.to_lowercase())).unwrap_or_default();
    taken.push(name.to_lowercase());
    name
}

/// Renders each layer to its own PNG: one renderer a file, all at once.
fn images(args: &Args, paths: &[PathBuf], listed: &[Wanted], out: &mut String) -> Result<(), String> {
    let dir = args.out.as_ref().ok_or("--to png needs a folder to write in: -o <dir>")?;
    std::fs::create_dir_all(dir).map_err(|error| format!("{}: {}", dir.display(), fastpencil_core::said(&error)))?;
    let app = app()?;
    let mut taken = Vec::new();
    let mut running = Vec::new();
    for (path, wanted) in paths.iter().zip(listed) {
        let layers: Vec<(String, String)> = match args.all {
            true => wanted.catalog.iter().map(|c| (c.id(), c.name.clone())).collect(),
            false => wanted.named.iter().flatten().map(|(_, id, place)| (id.clone(), place.rsplit('/').next().unwrap_or(place).to_owned())).collect(),
        };
        if layers.is_empty() {
            continue;
        }
        let mut command = Command::new(&app);
        command.arg("--shot").arg(path).arg(args.scale.unwrap_or(2.0).to_string());
        let mut made = Vec::new();
        for (id, name) in layers {
            let to = dir.join(format!("{}.png", file_name(&name, &mut taken)));
            command.arg(&id).arg(&to);
            made.push((id, to));
        }
        running.push((path, made, command.stderr(Stdio::piped()).spawn().map_err(|error| format!("the app did not start: {error}"))?));
    }
    if running.is_empty() {
        return Err("there are no components here; name a frame to export it".into());
    }
    let mut failed = Vec::new();
    for (path, made, child) in running {
        let drawn = child.wait_with_output().map_err(|error| error.to_string()).and_then(|done| finished(&done));
        if let Err(error) = drawn {
            failed.push(format!("{}: {error}", load::name(path)));
        } else {
            made.iter().for_each(|(id, to)| out.push_str(&format!("{id}  {}\n", to.display())));
        }
    }
    if failed.is_empty() { Ok(()) } else { Err(failed.join("\n  ")) }
}

fn code(args: &Args, paths: &[PathBuf], listed: &[Wanted], language: Language, out: &mut String) -> Result<(), String> {
    let stems: Vec<String> = paths.iter().map(|path| code::pascal(&path.file_stem().unwrap_or_default().to_string_lossy())).collect();
    let mut unique = 0;
    for ((path, wanted), stem) in paths.iter().zip(listed).zip(&stems) {
        let targets: Vec<RecordId> = if args.all {
            wanted.catalog.iter().map(|c| c.record).collect()
        } else {
            wanted.named.iter().flatten().map(|(record, ..)| *record).collect()
        };
        if targets.is_empty() {
            continue;
        }
        let file = FigFile::open(path).map_err(|error: Error| error.to_string())?;
        let generated = code::generate(&file, &wanted.catalog, &targets, language).map_err(|error| error.to_string())?;
        std::mem::forget(file);
        // Two files may hold components of one name: each gets its folder.
        let several = paths.len() > 1;
        match &args.out {
            Some(dir) => {
                let dir = if several { dir.join(stem) } else { dir.clone() };
                write_files(&dir, &generated)?;
                out.push_str(&format!("{}: {} components, {} files in {}\n", load::name(path), generated.components, generated.files.len(), dir.display()));
                if !generated.notes.is_empty() {
                    out.push_str("  not as drawn, for a page cannot do it alone; finish these by hand:\n");
                    generated.notes.iter().for_each(|note| out.push_str(&format!("  - {note}\n")));
                }
            }
            None => {
                if several {
                    out.push_str(&format!("// ### {}\n", load::name(path)));
                }
                print_files(&generated, out);
            }
        }
        unique += generated.components;
    }
    if unique == 0 {
        return Err("there are no components here; name a frame to generate it".into());
    }
    Ok(())
}

/// The app that renders and shows, installed beside this command or in Applications.
fn app() -> Result<PathBuf, String> {
    let beside = std::env::current_exe().and_then(|exe| exe.canonicalize()).ok().and_then(|exe| Some(exe.parent()?.join("fastpencil-app")));
    let installed = PathBuf::from("/Applications/FastPencil.app/Contents/MacOS/fastpencil-app");
    beside.filter(|path| path.is_file()).or_else(|| installed.is_file().then_some(installed)).ok_or_else(|| "the FastPencil app is not installed: build it, or put FastPencil.app in /Applications".into())
}

pub fn shot(args: &Args, paths: &[PathBuf], out: &mut String) -> Result<(), String> {
    let query = args.rest.first().ok_or("shot what? `fastpencil shot <node or page> -o <file.png>`")?;
    let target = args.out.as_ref().ok_or("shot needs somewhere to write: -o <file.png>")?;
    ready(target)?;
    let (path, id) = match see::one(paths, query) {
        Ok((path, found)) => (path, found.page.address(found.node)),
        // No layer answers to it: a page may, and is drawn whole.
        Err(error) => page(paths, query)?.ok_or(error)?,
    };
    let times = render(args, path, &id, 2.0, target)?;
    out.push_str(&format!("{}{times}\n", target.display()));
    Ok(())
}

/// A picture of layers named by their ids, joined by `+`, of one page.
pub fn picture(args: &Args, path: &Path, ids: &str, to: &Path) -> Result<(), String> {
    ready(to)?;
    render(args, path, ids, 2.0, to).map(drop)
}

/// The one page a query names, by id or name.
fn page<'a>(paths: &'a [PathBuf], query: &str) -> Result<Option<(&'a Path, String)>, String> {
    let found = load::each(paths, |file| {
        let outline = Outline::new(file);
        let ids = outline.pages().filter(|&(_, record, name)| name == query || outline.layer(record).id() == query).map(|(_, record, _)| outline.layer(record).id());
        Ok(ids.collect::<Vec<_>>())
    })?;
    let mut hits: Vec<(&Path, String)> = paths.iter().zip(found).flat_map(|(path, ids)| ids.into_iter().map(move |id| (path.as_path(), id))).collect();
    match hits.len() {
        0 | 1 => Ok(hits.pop()),
        _ => Err(select::ambiguous(query, hits.iter().map(|(path, id)| format!("{id}  in {}", load::name(path))).collect()).to_string()),
    }
}

/// Whether the app drew what it was asked to, or why not in its own words.
fn finished(done: &Output) -> Result<(), String> {
    if done.status.success() {
        return Ok(());
    }
    let told = String::from_utf8_lossy(&done.stderr);
    let told = told.trim();
    Err(if told.is_empty() { format!("the app stopped before it drew ({})", done.status) } else { told.strip_prefix("fastpencil: ").unwrap_or(told).to_owned() })
}

/// Makes sure a picture can be written where it was asked for, before anything else is done.
fn ready(to: &Path) -> Result<(), String> {
    if !to.extension().is_some_and(|end| end.eq_ignore_ascii_case("png")) {
        return Err(format!("pictures are PNG: write -o {}", to.with_extension("png").display()));
    }
    if to.is_dir() {
        return Err(format!("{} is a folder: name a file, as -o {}", to.display(), to.join("page.png").display()));
    }
    let folder = to.parent().filter(|folder| !folder.as_os_str().is_empty()).unwrap_or(Path::new("."));
    std::fs::create_dir_all(folder).map_err(|error| format!("{}: {}", folder.display(), fastpencil_core::said(&error)))
}

/// Draws layers of one file, at the moment the flags say. Says of a film when each frame is.
fn render(args: &Args, path: &Path, id: &str, scale: f32, to: &Path) -> Result<String, String> {
    let mut command = Command::new(app()?);
    command.arg("--shot").arg(path).arg(args.scale.unwrap_or(scale).to_string());
    if let Some(color) = &args.bg {
        command.args(["--bg", color]);
    }
    if let Some(at) = args.at {
        command.args(["--at", &at.to_string()]);
    }
    if let Some(frames) = args.film {
        command.args(["--film", &frames.to_string()]);
    }
    for (flag, over) in [("--hover", &args.hover), ("--press", &args.press)] {
        let Some(over) = over else { continue };
        let (_, found) = see::one(std::slice::from_ref(&path.to_owned()), over)?;
        command.args([flag, &found.page.address(found.node)]);
    }
    let done = command.arg(id).arg(to).output().map_err(|error| format!("the app did not start: {error}"))?;
    finished(&done)?;
    if !done.stderr.is_empty() {
        eprintln!("{}", String::from_utf8_lossy(&done.stderr).trim());
    }
    let times = String::from_utf8_lossy(&done.stdout);
    Ok(if times.trim().is_empty() { String::new() } else { format!("  row by row, at {} ms", times.trim().replace(' ', ", ")) })
}

/// Tries the programs an edit brings on the GPU, before they are in a design. Nothing is asked
/// of the app when it brings none.
fn try_programs(edited: &[Edited]) -> Result<(), String> {
    let mut texts: Vec<String> = edited.iter().flat_map(|edited| &edited.programs).map(|program| program.save("")).collect();
    texts.sort();
    texts.dedup();
    let Some(app) = app().ok().filter(|_| !texts.is_empty()) else { return Ok(()) };
    let started = Command::new(app).arg("--check").stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn();
    let done = started.and_then(|mut child| {
        use std::io::Write;
        child.stdin.take().map_or(Ok(()), |mut input| input.write_all(texts.join("\0").as_bytes()))?;
        child.wait_with_output()
    });
    finished(&done.map_err(|error| format!("the app did not start: {error}"))?)
}

/// The shaders there are, or the program of one, to start another from.
pub fn shaders(args: &Args, ui: crate::ui::Ui, out: &mut String) -> Result<(), String> {
    use fastpencil_core::shader;
    if let Some(name) = args.rest.first() {
        let source = shader::source(name).ok_or_else(|| select::unknown("shader", name, shader::ours().map(|(name, ..)| name)).to_string())?;
        out.push_str(source);
        return Ok(());
    }
    let numbers = |numbers: &[(String, f32)]| numbers.iter().map(|(name, value)| format!("{name}={value}")).collect::<Vec<_>>().join(" ");
    if args.json {
        let rows: Vec<_> = shader::ours().collect();
        Json::list(&rows, |(name, does, values)| Json::Object(vec![("name", Json::text(*name)), ("does", Json::text(*does)), ("numbers", Json::text(numbers(values)))])).write(out);
        out.push('\n');
        return Ok(());
    }
    out.push_str(include_str!("shaders.txt"));
    for (name, does, values) in shader::ours() {
        out.push_str(&format!("{}  {does}\n{:14}{}\n", ui.bold(&format!("{name:<12}")), "", ui.dim(&numbers(&values))));
    }
    Ok(())
}

/// The script an `edit` runs: its one argument, or standard input for `-`.
fn script(rest: &[String], input: impl std::io::Read) -> Result<String, String> {
    match rest {
        [dash] if dash == "-" => std::io::read_to_string(input).map_err(|error| format!("standard input: {error}")),
        [script] => Ok(script.clone()),
        _ => Err("edit takes one script: `fastpencil edit '<op>; <op>'`, or `-` to read it".into()),
    }
}

/// A line for each family a script names that is not on this Mac, where another is drawn in its
/// place without a word. Nothing is asked of the system when it names none.
fn missing_fonts(script: &str) -> Vec<String> {
    use fastpencil_core::coretext;
    let missing: Vec<String> = fastpencil_core::edit::fonts(script).into_iter().filter(|family| !coretext::installed(family)).collect();
    let families = if missing.is_empty() { Vec::new() } else { coretext::families() };
    let told = missing.iter().map(|family| {
        let near = select::closest(family, families.iter().map(String::as_str));
        let hint = if near.is_empty() { "see fastpencil fonts".to_owned() } else { format!("near it: {}", near.join(", ")) };
        format!("font \"{family}\" is not installed, so Inter is drawn in its place; {hint}")
    });
    told.collect()
}

/// More operations than this are counted after the first few, not listed.
const MANY: usize = 40;

fn report(changed: &[(&Path, Vec<Made>)], json: bool, out: &mut String) {
    let several = changed.len() > 1;
    if json {
        let rows: Vec<(&Path, &Made)> = changed.iter().flat_map(|(path, made)| made.iter().map(move |m| (*path, m))).collect();
        let each = |(path, m): &(&Path, &Made)| {
            let mut row = vec![("verb", Json::text(m.verb)), ("id", Json::text(&m.id)), ("name", Json::text(&m.name)), ("copies", Json::count(m.copies))];
            if several {
                row.push(("file", Json::text(path.display().to_string())));
            }
            Json::Object(row)
        };
        Json::list(&rows, each).write(out);
        out.push('\n');
        return;
    }
    for (path, made) in changed {
        if several {
            out.push_str(&format!("{}\n", load::name(path)));
        }
        // The ids of a long script are read by nobody, and cost whoever asked for them.
        let shown = if made.len() > MANY { MANY / 2 } else { made.len() };
        for m in &made[..shown] {
            let copies = match m.copies {
                0 => String::new(),
                1 => "  (1 copy follows)".into(),
                copies => format!("  ({copies} copies follow)"),
            };
            out.push_str(&format!("{:<9} {}  {}{copies}\n", m.verb, m.id, m.name));
        }
        if shown < made.len() {
            out.push_str(&format!("and {} more, all done; `fastpencil tree` lists them\n", made.len() - shown));
        }
    }
}

/// Locks the folders of some files, in one order, so two that want the same ones never wait for
/// each other.
fn lock_folders(paths: &[PathBuf]) -> Result<Vec<Lock>, String> {
    let mut folders = std::collections::BTreeSet::new();
    for path in paths {
        let whole = path.canonicalize().map_err(|error| format!("{}: {}", path.display(), fastpencil_core::said(&error)))?;
        folders.insert(whole.parent().unwrap_or(&whole).to_owned());
    }
    folders.iter().map(|folder| lock_folder(folder).map_err(|error| error.to_string())).collect()
}

/// Runs a script on one file, or with `--all` on each. A file is written once, after every op
/// applied, and none is until the script has run on them all.
/// `marks` are the layers `*` stands for in each, with `--highlight`.
pub fn edit(args: &Args, paths: &[PathBuf], marks: &Marks, out: &mut String) -> Result<(), String> {
    let script = script(&args.rest, std::io::stdin().lock())?;
    if paths.len() > 1 && !args.all && args.highlight {
        return Err(format!("what is highlighted is in {} files: name one with -f, or change all with --all\n  {}", paths.len(), paths.iter().map(|path| path.display().to_string()).collect::<Vec<_>>().join("\n  ")));
    }
    if paths.len() > 1 && !args.all {
        return Err(format!("edit changes one file and there are {}: name it with -f <file>, or change them all with --all", paths.len()));
    }
    let several = paths.len() > 1;
    if several && args.out.is_some() {
        return Err("-o draws one file: leave it out, or name the file with -f".into());
    }
    args.out.as_deref().map_or(Ok(()), ready)?;
    // Read and downloaded first: nobody else waits for that.
    let shelf = media::gather(&script);
    // Held from the read to the write, so agents that edit one file at once take turns.
    let turns = lock_folders(paths)?;
    let change = |path: &PathBuf| {
        let mut file = FigFile::open_to_edit(path)?;
        let marked = marks.iter().find(|(known, _)| known == path).map_or(&[][..], |(_, ids)| ids);
        let edited = run_with(&mut file, &script, &Given { area: args.area.as_deref(), marked, shelf: shelf.clone() })?;
        Ok((file, edited))
    };
    let mut ready = Vec::new();
    let mut failed = Vec::new();
    for (path, done) in paths.iter().zip(load::at_once(paths, change)) {
        match done {
            Ok(done) => ready.push((path, done)),
            Err(error) if several => failed.push(format!("{}: {error}", load::name(path))),
            Err(error) => failed.push(load::describe(path, error)),
        }
    }
    if !failed.is_empty() {
        if several {
            return Err(format!("no file was changed; {} of {} cannot take this:\n  {}", failed.len(), paths.len(), failed.join("\n  ")));
        }
        return Err(format!("{}\nnothing was changed: fix it and send the whole script again", failed[0]));
    }
    let (mut files, edited): (Vec<(&Path, FigFile)>, Vec<Edited>) = ready.into_iter().map(|(path, (file, edited))| ((path.as_path(), file), edited)).unzip();
    try_programs(&edited).map_err(|error| format!("{error}\nnothing was changed: fix it and send the whole script again"))?;
    FigFile::save_all(&mut files).map_err(|error| if several { format!("no file was changed: {error}") } else { error.to_string() })?;
    let mut told: Vec<String> = edited.iter().flat_map(|edited| edited.troubles.iter().cloned()).collect();
    let (areas, made): (Vec<Option<String>>, Vec<Vec<Made>>) = edited.into_iter().map(|edited| (edited.area, edited.made)).unzip();
    let changed: Vec<(&Path, Vec<Made>)> = files.iter().map(|(path, _)| *path).zip(made).collect();
    std::mem::forget(files);
    drop(turns);
    // By its id, as `team`, `brief` and `done` tell it, so one agent is not taken for two.
    for ((path, made), area) in changed.iter().zip(&areas) {
        args.tell(State::Designing, path, area.as_deref(), made.iter().filter(|m| m.verb != "rm").map(|m| m.id.clone()).collect());
    }
    report(&changed, args.json, out);
    told.extend(missing_fonts(&script));
    told.extend(crate::online::after_edit(args, paths));
    for told in told {
        if args.json { eprintln!("{told}") } else { out.push_str(&format!("{told}\n")) }
    }
    if let (Some(to), [(path, made)], [area]) = (&args.out, &changed[..], &areas[..]) {
        // The edit is saved, so a picture that fails is told without failing it.
        let drawn = pictured(path, area.as_deref(), made).and_then(|(id, left)| render(args, path, &id, 1.0, to).map(|times| (left, times)));
        let told = match drawn {
            Ok((0, times)) => format!("{}{times}", to.display()),
            Ok((left, times)) => format!("{}{times}  ({left} more changed on other pages)", to.display()),
            Err(error) => format!("saved, but not drawn: {error}"),
        };
        if args.json { eprintln!("{told}") } else { out.push_str(&format!("{told}\n")) }
    }
    Ok(())
}

/// What a picture of an edit shows: the agent's area, or the outermost layers around all that
/// changed on the page where most did. With it, how many of those are on other pages.
fn pictured(path: &Path, area: Option<&str>, made: &[Made]) -> Result<(String, usize), String> {
    let file = FigFile::open(path).map_err(|error| error.to_string())?;
    let outline = Outline::new(&file);
    let index = &file.doc.index;
    if let Some(area) = area {
        let found = see::locate(&file, area).map_err(|error| error.to_string())?.ok_or("the area is gone")?;
        return Ok((found.page.address(found.node), 0));
    }
    let changed = made.iter().filter(|m| !matches!(m.verb, "rm" | "token")).filter_map(|m| index.find(select::parse_id(select::holder(&m.id))?));
    let mut pages: Vec<(usize, Vec<String>)> = Vec::new();
    for mut layer in changed {
        if index.records[layer].ty == index.ids.canvas {
            continue;
        }
        while let Some(above) = outline.parent(layer).filter(|&above| index.records[above].ty != index.ids.canvas) {
            layer = above;
        }
        let (Some(page), id) = (outline.page_of(layer), outline.layer(layer).id()) else { continue };
        match pages.iter_mut().find(|(known, _)| *known == page) {
            Some((_, layers)) if layers.contains(&id) => {}
            Some((_, layers)) => layers.push(id),
            None => pages.push((page, vec![id])),
        }
    }
    let total: usize = pages.iter().map(|(_, layers)| layers.len()).sum();
    // The first of those that tie.
    let most = pages.into_iter().rev().max_by_key(|(_, layers)| layers.len()).ok_or("no layer changed; draw one with `fastpencil shot`")?.1;
    Ok((most.join("+"), total - most.len()))
}

/// Makes a file with one empty page, called "Page 1", or a copy of one that holds the components
/// and tokens to start from.
pub fn new(args: &Args, out: &mut String) -> Result<(), String> {
    let path = args.rest.first().map(PathBuf::from).or_else(|| args.files.first().cloned()).ok_or("new needs a name: `fastpencil new <file.fig>`")?;
    let path = match &args.workspaces[..] {
        [] => path,
        [name] => workspace::named(name)?.dir.join(path),
        _ => return Err("new makes one file: name one workspace".into()),
    };
    let path = if path.extension().is_some_and(|end| end == "fig") { path } else { PathBuf::from(format!("{}.fig", path.display())) };
    // One that begins with a dot is hidden, from the lists here too.
    match path.file_name().map(|name| name.to_string_lossy()) {
        Some(name) if !name.starts_with('.') => {}
        Some(name) if name != ".fig" && name != ".fig.fig" => return Err(format!("{name} would be hidden: write a name that does not begin with a dot")),
        _ => return Err("new needs a name: `fastpencil new <file.fig>`".into()),
    }
    workspace::start(&path, args.from.as_deref(), &args.workspaces)?;
    args.tell(State::Designing, &path, None, Vec::new());
    out.push_str(&format!("{}\n", path.display()));
    Ok(())
}

/// The viewer as a process of its own: silent, and alive after the terminal closes. The one in
/// an app bundle opens through the system, which adds tabs to a window already open.
fn viewer(app: &Path, files: &[PathBuf]) -> Command {
    let bundle = app.ancestors().find(|folder| folder.extension().is_some_and(|end| end == "app"));
    let mut command = Command::new(if bundle.is_some() { Path::new("/usr/bin/open") } else { app });
    if let Some(bundle) = bundle {
        command.arg("-a").arg(bundle);
    }
    command.args(files).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    command
}

pub fn open(args: &Args) -> Result<(), String> {
    let files = match &args.rest[..] {
        // A workspace of several files opens on the start screen, where they are listed.
        [] => workspace::files(&args.files, &args.workspaces).ok().filter(|files| files.len() == 1).unwrap_or_default(),
        named => named.iter().map(|name| Ok(workspace::files(&[name.into()], &args.workspaces)?.remove(0))).collect::<Result<_, String>>()?,
    };
    viewer(&app()?, &files).spawn().map(drop).map_err(|error| format!("the app did not start: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_the_viewer_on_the_files() {
        let words = |command: &Command| command.get_args().map(|word| word.to_string_lossy().into_owned()).collect::<Vec<_>>();
        let files = ["/designs/a b.fig".into(), "/designs/c.fig".into()];
        let bare = viewer(Path::new("/build/fastpencil-app"), &files);
        assert_eq!((bare.get_program().to_str(), words(&bare)), (Some("/build/fastpencil-app"), vec!["/designs/a b.fig".to_owned(), "/designs/c.fig".to_owned()]));
        let bundled = viewer(Path::new("/Applications/FastPencil.app/Contents/MacOS/fastpencil-app"), &files[1..]);
        assert_eq!((bundled.get_program().to_str(), words(&bundled)), (Some("/usr/bin/open"), ["-a", "/Applications/FastPencil.app", "/designs/c.fig"].map(str::to_owned).to_vec()));
    }

    #[test]
    fn a_font_that_is_not_installed_is_told_once() {
        assert!(missing_fonts("set A font=Menlo; set B font=Inter; set C text=\"font=Nope\"").is_empty());
        let told = missing_fonts("set A font=Helvetca; set B font=\"No Such Family At All\" ; set C font=helvetca");
        assert_eq!(told.len(), 2, "{told:?}");
        assert!(told[0].contains("\"Helvetca\" is not installed") && told[0].contains("Helvetica"), "{}", told[0]);
        assert!(told[1].contains("fastpencil fonts"), "{}", told[1]);
    }

    #[test]
    fn a_long_script_gets_a_short_reply() {
        let made = |count: usize| -> Vec<Made> { (0..count).map(|at| Made { verb: "new", id: format!("1:{at}"), name: format!("R{at}"), copies: 0 }).collect() };
        let reply = |count: usize| {
            let mut out = String::new();
            report(&[(Path::new("a.fig"), made(count))], false, &mut out);
            (out.lines().count(), out.lines().last().unwrap().to_owned())
        };
        assert_eq!(reply(MANY), (MANY, "new       1:39  R39".into()));
        assert_eq!(reply(250), (MANY / 2 + 1, "and 230 more, all done; `fastpencil tree` lists them".into()));
    }

    #[test]
    fn a_new_file_needs_a_name_that_shows() {
        for (name, told) in [("", "new needs a name"), (".fig", "new needs a name"), (".hidden", ".hidden.fig would be hidden")] {
            let args = Args { rest: vec![name.into()], ..Args::default() };
            assert!(new(&args, &mut String::new()).unwrap_err().starts_with(told), "{name:?}");
        }
    }

    #[test]
    fn files_get_names_a_folder_can_hold() {
        let mut taken = Vec::new();
        let names: Vec<String> = ["Button", "button", "Nav/Item", "..", "Añadir"].iter().map(|name| file_name(name, &mut taken)).collect();
        assert_eq!(names, ["Button", "button 2", "Nav-Item", "layer", "Añadir"]);
    }

    #[test]
    fn reads_the_script_from_its_argument_or_standard_input() {
        let words = |list: &[&str]| list.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
        assert_eq!(script(&words(&["rm 1:2"]), std::io::empty()).unwrap(), "rm 1:2");
        assert_eq!(script(&words(&["-"]), "rm 3:4\n".as_bytes()).unwrap(), "rm 3:4\n");
        assert!(script(&words(&["rm", "1:2"]), std::io::empty()).is_err());
    }
}
