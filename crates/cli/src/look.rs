//! The commands that list: components, pages, tokens, find, and tree. None expands a page
//! unless the layer asked about only exists inside an instance.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::PathBuf;

use fastpencil_core::components::{self, Component};
use fastpencil_core::page::{self, Kind};
use fastpencil_core::select::{self, Outline, RecordId, fold};
use fastpencil_core::{FigFile, tokens, variants as versions};

use crate::args::Args;
use fastpencil_core::json::Json;
use crate::load;
use crate::ui::{Ui, clip, table};

fn number(value: f32) -> String {
    tokens::number(f64::from(value))
}

pub fn size((w, h): (f32, f32)) -> String {
    format!("{}×{}", number(w), number(h))
}

fn matches(query: Option<&str>, name: &str) -> bool {
    query.is_none_or(|query| fold(name).contains(&fold(query)))
}

fn variants_cell(component: &Component) -> String {
    let axes = component.axes.iter().map(|axis| format!("{}: {}", axis.name, axis.values.join("|")));
    axes.collect::<Vec<_>>().join(", ")
}

fn properties_cell(component: &Component) -> String {
    let properties = component.properties.iter().map(|p| format!("{}:{}", p.name, p.ty.label()));
    properties.collect::<Vec<_>>().join(", ")
}

fn uses_cell(uses: usize) -> String {
    match uses {
        1 => "1 use".into(),
        n => format!("{n} uses"),
    }
}

fn component_json(component: &Component) -> Json {
    let axis = |axis: &components::Axis| Json::Object(vec![("name", Json::text(&axis.name)), ("values", Json::list(&axis.values, Json::text))]);
    let property = |p: &components::Property| {
        let default = p.default.as_ref().map_or(Json::Null, Json::text);
        Json::Object(vec![("name", Json::text(&p.name)), ("type", Json::text(p.ty.label())), ("default", default)])
    };
    let variant = |v: &components::Variant| {
        let id = fastpencil_core::select::id(v.guid);
        Json::Object(vec![("id", Json::text(id)), ("values", Json::list(&v.values, Json::text))])
    };
    Json::Object(vec![
        ("id", Json::text(component.id())),
        ("name", Json::text(&component.name)),
        ("page", Json::text(&component.page_name)),
        ("width", Json::Number(f64::from(component.size.0))),
        ("height", Json::Number(f64::from(component.size.1))),
        ("set", Json::Bool(component.is_set)),
        ("axes", Json::list(&component.axes, axis)),
        ("properties", Json::list(&component.properties, property)),
        ("variants", Json::list(component.variants.iter().filter(|_| component.is_set), variant)),
        ("uses", Json::count(component.uses)),
        ("description", Json::text(&component.description)),
    ])
}

pub fn components(args: &Args, paths: &[PathBuf], ui: Ui, out: &mut String) -> Result<(), String> {
    let query = args.rest.first().map(String::as_str);
    let listed = load::each(paths, components::list)?;
    let kept: Vec<Vec<&Component>> = listed.iter().map(|list| list.iter().filter(|c| matches(query, &c.name)).collect()).collect();
    if let Some(query) = query
        && kept.iter().all(Vec::is_empty)
    {
        let names = listed.iter().flatten().map(|c| c.name.as_str());
        return Err(select::unknown("component", query, names).to_string());
    }
    if args.json {
        let files = paths.iter().zip(&kept).map(|(path, list)| {
            Json::Object(vec![("file", Json::text(path.display().to_string())), ("components", Json::list(list, |c| component_json(c)))])
        });
        Json::List(files.collect()).write(out);
        out.push('\n');
        return Ok(());
    }
    for (path, list) in paths.iter().zip(&kept) {
        let title = format!("{}  {} component{}", load::name(path), list.len(), if list.len() == 1 { "" } else { "s" });
        out.push_str(&ui.bold(&title));
        out.push('\n');
        grouped(list, ui, out);
    }
    Ok(())
}

fn component_row(component: &Component) -> Vec<String> {
    vec![
        // A library copy is kept for its instances and sits on no page.
        format!("{}{}", clip(component.group().1, 44), if component.page.is_none() { " (library)" } else { "" }),
        size(component.size),
        clip(&variants_cell(component), 40),
        clip(&properties_cell(component), 40),
        uses_cell(component.uses),
        component.id(),
    ]
}

/// Lists components under the slash prefix designers group them by.
fn grouped(list: &[&Component], ui: Ui, out: &mut String) {
    let mut groups: Vec<(&str, Vec<Vec<String>>)> = Vec::new();
    for component in list {
        let (group, row) = (component.group().0, component_row(component));
        match groups.iter_mut().find(|(name, _)| *name == group) {
            Some((_, members)) => members.push(row),
            None => groups.push((group, vec![row])),
        }
    }
    // What has no group comes first, or it would read as part of the one above it.
    groups.sort_by_key(|(group, _)| !group.is_empty());
    // One table for the whole file, so columns line up across groups.
    let mut all = String::new();
    table(&mut all, "    ", &groups.iter().flat_map(|(_, members)| members.iter().cloned()).collect::<Vec<_>>(), ui);
    let mut lines = all.lines();
    for (group, members) in &groups {
        if !group.is_empty() {
            out.push_str(&format!("  {}\n", ui.bold(group)));
        }
        for line in lines.by_ref().take(members.len()) {
            out.push_str(line);
            out.push('\n');
        }
    }
}

struct PageLine {
    id: String,
    name: String,
    layers: usize,
    components: usize,
}

fn page_lines(file: &FigFile) -> fastpencil_core::Result<Vec<PageLine>> {
    let outline = Outline::new(file);
    let index = &file.doc.index;
    let lines = outline.pages().map(|(_, record, name)| {
        let (mut layers, mut components) = (0, 0);
        outline.walk(record, &mut |child, _| {
            layers += 1;
            components += usize::from(index.records[child].ty == index.ids.symbol);
        });
        PageLine { id: outline.layer(record).id(), name: name.to_owned(), layers, components }
    });
    Ok(lines.collect())
}

pub fn pages(args: &Args, paths: &[PathBuf], ui: Ui, out: &mut String) -> Result<(), String> {
    let listed = load::each(paths, page_lines)?;
    if args.json {
        let page = |p: &PageLine| {
            let fields = vec![("id", Json::text(&p.id)), ("name", Json::text(&p.name)), ("layers", Json::count(p.layers)), ("components", Json::count(p.components))];
            Json::Object(fields)
        };
        let files = paths.iter().zip(&listed).map(|(path, list)| Json::Object(vec![("file", Json::text(path.display().to_string())), ("pages", Json::list(list, page))]));
        Json::List(files.collect()).write(out);
        out.push('\n');
        return Ok(());
    }
    for (path, list) in paths.iter().zip(&listed) {
        out.push_str(&ui.bold(&load::name(path)));
        out.push('\n');
        let rows: Vec<Vec<String>> = list
            .iter()
            .map(|p| vec![clip(&p.name, 60), format!("{} layers", p.layers), format!("{} components", p.components), p.id.clone()])
            .collect();
        table(out, "  ", &rows, ui);
    }
    Ok(())
}

struct Token {
    collection: String,
    name: String,
    values: Vec<(String, String)>,
}

fn file_tokens(file: &FigFile, query: Option<&str>, tailwind: bool) -> fastpencil_core::Result<(Vec<Token>, String)> {
    let variables = page::variables(file);
    let mut found = Vec::new();
    for (collection, own) in tokens::sorted(&variables) {
        for variable in own.into_iter().filter(|v| matches(query, &v.name) || matches(query, &collection.name)) {
            let values = collection.modes.iter().map(|mode| (mode.name.clone(), tokens::shown(&variables, variable, &mode.id))).collect();
            found.push(Token { collection: collection.name.clone(), name: variable.name.clone(), values });
        }
    }
    let sheet = if tailwind { tokens::Theme::new(&variables).css(&variables) } else { tokens::css(&variables) };
    Ok((found, sheet))
}

/// A sheet with only the custom properties whose names hold the query, or that name one that does.
fn filtered(css: &str, query: Option<&str>) -> String {
    let Some(query) = query.map(tokens::slug) else { return css.to_owned() };
    let named = |line: &str| line.split_once(':').is_some_and(|(name, value)| name.contains(&query) || (value.starts_with(" var(") && value.contains(&query)));
    css.lines().filter(|line| !line.starts_with("  --") || named(line)).map(|line| format!("{line}\n")).collect()
}

pub fn tokens_list(args: &Args, paths: &[PathBuf], ui: Ui, out: &mut String) -> Result<(), String> {
    let query = args.rest.first().map(String::as_str);
    let listed = load::each(paths, |file| file_tokens(file, query, args.tailwind))?;
    if let Some(query) = query
        && listed.iter().all(|(found, _)| found.is_empty())
    {
        let all = load::each(paths, |file| file_tokens(file, None, false))?;
        return Err(select::unknown("variable", query, all.iter().flat_map(|(t, _)| t).map(|t| t.name.as_str())).to_string());
    }
    if args.json {
        let token = |t: &Token| {
            let values = t.values.iter().map(|(mode, value)| Json::Object(vec![("mode", Json::text(mode)), ("value", Json::text(value))]));
            Json::Object(vec![("collection", Json::text(&t.collection)), ("name", Json::text(&t.name)), ("values", Json::List(values.collect()))])
        };
        let files = paths.iter().zip(&listed).map(|(path, (list, _))| Json::Object(vec![("file", Json::text(path.display().to_string())), ("tokens", Json::list(list, token))]));
        Json::List(files.collect()).write(out);
        out.push('\n');
        return Ok(());
    }
    for (path, (list, css)) in paths.iter().zip(&listed) {
        if args.css || args.tailwind {
            if paths.len() > 1 {
                out.push_str(&format!("/* {} */\n", load::name(path)));
            }
            out.push_str(&filtered(css, query));
            continue;
        }
        out.push_str(&ui.bold(&format!("{}  {} variables", load::name(path), list.len())));
        out.push('\n');
        for group in list.chunk_by(|a, b| a.collection == b.collection) {
            let modes: Vec<String> = group[0].values.iter().map(|(mode, _)| mode.clone()).collect();
            let header = std::iter::once(group[0].collection.clone()).chain(modes).chain([String::new()]);
            let rows: Vec<Vec<String>> = std::iter::once(header.collect())
                .chain(group.iter().map(|t| {
                    std::iter::once(format!("  {}", t.name)).chain(t.values.iter().map(|(_, v)| clip(v, 32))).chain([String::new()]).collect()
                }))
                .collect();
            table(out, "  ", &rows, ui);
        }
    }
    Ok(())
}

/// The font families a design can use on this Mac.
pub fn fonts(args: &Args, out: &mut String) -> Result<(), String> {
    let query = args.rest.first().map(String::as_str);
    let families = fastpencil_core::coretext::families();
    let found: Vec<&String> = families.iter().filter(|name| matches(query, name)).collect();
    if let (Some(query), true) = (query, found.is_empty()) {
        return Err(select::unknown("installed font", query, families.iter().map(String::as_str)).to_string());
    }
    if args.json {
        Json::list(found, Json::text).write(out);
        out.push('\n');
    } else {
        found.iter().for_each(|name| out.push_str(&format!("{name}\n")));
    }
    Ok(())
}

/// The type names `--type` takes, as the listing prints them and as Figma spells them.
fn kind_of(name: &str) -> Option<Kind> {
    Some(match name.to_ascii_lowercase().replace(['_', '-'], "").as_str() {
        "frame" => Kind::Frame,
        "group" => Kind::Group,
        "section" => Kind::Section,
        "component" | "symbol" => Kind::Component,
        "variants" | "componentset" | "set" => Kind::ComponentSet,
        "instance" => Kind::Instance,
        "rect" | "rectangle" => Kind::Rect,
        "ellipse" => Kind::Ellipse,
        "vector" => Kind::Vector,
        "text" => Kind::Text,
        _ => return None,
    })
}

struct Hit {
    id: String,
    kind: Kind,
    path: String,
    size: (f32, f32),
    text: Option<String>,
}

fn search(file: &FigFile, query: &str, kind: Option<Kind>) -> fastpencil_core::Result<Vec<Hit>> {
    let outline = Outline::new(file);
    let wanted = fold(query);
    let holds = |text: &str| fold(text).contains(&wanted);
    let found = load::pages(file, &outline, |page_record, page_name| {
        let mut hits = Vec::new();
        let mut names: Vec<&str> = vec![page_name];
        outline.walk(page_record, &mut |record, depth| {
            let layer = outline.layer(record);
            names.truncate(depth + 1);
            names.push(layer.facts.name);
            if kind.is_some_and(|kind| kind != layer.kind) {
                return;
            }
            // A text an instance puts over its component's is found at the instance.
            let text = layer.facts.text.filter(|text| holds(text)).or_else(|| outline.overridden(record).into_iter().find(|text| holds(text)));
            if holds(layer.facts.name) || text.is_some() {
                let text = text.or(layer.facts.text).map(str::to_owned);
                hits.push(Hit { id: layer.id(), kind: layer.kind, path: names.join("/"), size: layer.facts.size, text });
            }
        });
        hits
    });
    Ok(found.into_iter().flatten().collect())
}

pub fn find(args: &Args, paths: &[PathBuf], ui: Ui, out: &mut String) -> Result<(), String> {
    let query = args.rest.first().ok_or("find what? `fastpencil find <query> [--type TEXT]`")?;
    let kind = match &args.kind {
        Some(name) => Some(kind_of(name).ok_or_else(|| select::unknown("type", name, ["frame", "group", "section", "component", "variants", "instance", "rect", "ellipse", "vector", "text"]).to_string())?),
        None => None,
    };
    let found = load::each(paths, |file| search(file, query, kind))?;
    if found.iter().all(Vec::is_empty) {
        return Err(format!("nothing is named or says \"{query}\""));
    }
    if args.json {
        let hit = |h: &Hit| {
            let fields = vec![
                ("id", Json::text(&h.id)),
                ("type", Json::text(h.kind.label())),
                ("path", Json::text(&h.path)),
                ("width", Json::Number(f64::from(h.size.0))),
                ("height", Json::Number(f64::from(h.size.1))),
                ("text", h.text.as_ref().map_or(Json::Null, Json::text)),
            ];
            Json::Object(fields)
        };
        let files = paths.iter().zip(&found).map(|(path, list)| Json::Object(vec![("file", Json::text(path.display().to_string())), ("matches", Json::list(list, hit))]));
        Json::List(files.collect()).write(out);
        out.push('\n');
        return Ok(());
    }
    for (path, hits) in paths.iter().zip(&found).filter(|(_, hits)| !hits.is_empty()) {
        out.push_str(&ui.bold(&format!("{}  {} matches", load::name(path), hits.len())));
        out.push('\n');
        let rows: Vec<Vec<String>> = hits
            .iter()
            .map(|h| {
                let text = h.text.as_ref().map_or_else(String::new, |t| format!("\"{}\"", clip(t, 40)));
                vec![h.id.clone(), h.kind.label().to_owned(), clip(&h.path, 70), size(h.size), text]
            })
            .collect();
        table(out, "  ", &rows, ui);
    }
    Ok(())
}

struct Branch {
    depth: usize,
    id: String,
    kind: Kind,
    name: String,
    size: (f32, f32),
    detail: Option<String>,
    hidden: bool,
}

/// Component names by component, so a file of thousands of instances reads each once.
type Names<'a> = HashMap<u64, Option<&'a str>>;

fn branch<'a>(outline: &Outline<'a>, record: RecordId, depth: usize, names: &mut Names<'a>) -> Branch {
    let layer = outline.layer(record);
    let detail = match layer.kind {
        Kind::Text => layer.facts.text.map(|t| format!("\"{}\"", clip(t, 48))),
        Kind::Instance => {
            let component = outline.file.doc.index.records[record].component;
            let name = names.entry(component).or_insert_with(|| outline.component_name(record));
            name.map(|name| format!("→ {name}"))
        }
        _ => None,
    };
    Branch { depth, id: layer.id(), kind: layer.kind, name: layer.facts.name.to_owned(), size: layer.facts.size, detail, hidden: layer.facts.hidden }
}

/// A record and the records below it, `depth` levels down.
fn subtree<'a>(outline: &Outline<'a>, root: RecordId, depth: usize, names: &mut Names<'a>) -> Vec<Branch> {
    let mut out = vec![branch(outline, root, 0, names)];
    outline.walk(root, &mut |record, level| {
        if level < depth {
            out.push(branch(outline, record, level + 1, names));
        }
    });
    out
}

/// A layer of a built page and those below it: how what is inside a copy is seen.
fn expanded(page: &page::Page, root: u32, depth: usize) -> Vec<Branch> {
    let base = page.nodes[root as usize].depth;
    let nodes = (root..page.nodes[root as usize].end).map(|at| (at, &page.nodes[at as usize])).filter(|(_, node)| usize::from(node.depth - base) <= depth);
    let read = nodes.map(|(at, node)| Branch {
        depth: usize::from(node.depth - base),
        id: page.address(at),
        kind: node.kind,
        name: node.name.clone(),
        size: (node.w, node.h),
        detail: node.text.as_ref().map(|t| format!("\"{}\"", clip(&t.chars, 48))),
        hidden: !node.visible,
    });
    read.collect()
}

fn tree_of(file: &FigFile, query: Option<&str>, depth: usize) -> fastpencil_core::Result<Vec<Vec<Branch>>> {
    let outline = Outline::new(file);
    let Some(query) = query else {
        return Ok(load::pages(file, &outline, |record, _| subtree(&outline, record, depth, &mut Names::new())));
    };
    let inside = |query: &str| crate::see::locate(file, query).map(|found| found.map_or_else(Vec::new, |found| expanded(&found.page, found.node, depth)));
    if select::split_id(query).is_some() {
        return Ok(vec![inside(query)?].into_iter().filter(|tree| !tree.is_empty()).collect());
    }
    let mut names = Names::new();
    let pages: Vec<RecordId> = outline.pages().filter(|&(.., name)| name == query).map(|(_, record, _)| record).collect();
    let records = if pages.is_empty() { select::records(&outline, query) } else { pages };
    let instance = |record: RecordId| file.doc.index.records[record].ty == file.doc.index.ids.instance;
    let one = |record: RecordId| if instance(record) { inside(&outline.layer(record).id()) } else { Ok(subtree(&outline, record, depth, &mut names)) };
    records.into_iter().map(one).collect()
}

/// One layer as a line of the tree. `facts` is room to write in, kept from line to line.
fn line(b: &Branch, ui: Ui, facts: &mut String, out: &mut String) {
    (0..=b.depth).for_each(|_| out.push_str("  "));
    out.push_str(&clip(&b.name, 60));
    if let Some(detail) = b.detail.as_ref().filter(|d| d.trim_matches('"') != b.name) {
        out.push_str("  ");
        out.push_str(detail);
    }
    out.push_str("  ");
    facts.clear();
    // Writing to a string cannot fail.
    let _ = match b.depth == 0 && b.size == (0.0, 0.0) {
        true => write!(facts, "{}", b.id),
        false => write!(facts, "{}  {}  {}", b.kind.label(), size(b.size), b.id),
    };
    ui.dim_onto(facts, out);
    out.push_str(if b.hidden { "  (hidden)\n" } else { "\n" });
}

/// Every layer of a file as lines. Threads take equal runs of layers, not of pages: one page
/// often holds half the file.
fn lines(file: &FigFile, depth: usize, ui: Ui) -> String {
    let outline = Outline::new(file);
    let mut layers: Vec<(RecordId, usize)> = Vec::with_capacity(file.doc.index.records.len());
    for (_, page, _) in outline.pages() {
        layers.push((page, 0));
        outline.walk(page, &mut |record, level| {
            if level < depth {
                layers.push((record, level + 1));
            }
        });
    }
    let write = |layers: &[(RecordId, usize)]| {
        let (mut names, mut facts, mut out) = (Names::new(), String::new(), String::with_capacity(layers.len() * 64));
        for &(record, depth) in layers {
            line(&branch(&outline, record, depth, &mut names), ui, &mut facts, &mut out);
        }
        out
    };
    load::spread(&layers, write).concat()
}

pub fn tree(args: &Args, paths: &[PathBuf], ui: Ui, out: &mut String) -> Result<(), String> {
    let query = args.rest.first().map(String::as_str);
    let depth = args.depth.unwrap_or(usize::MAX);
    if query.is_none() && !args.json {
        for (path, lines) in paths.iter().zip(load::each(paths, |file| Ok(lines(file, depth, ui)))?) {
            out.push_str(&ui.bold(&load::name(path)));
            out.push('\n');
            out.push_str(&lines);
        }
        return Ok(());
    }
    let found = load::each(paths, |file| tree_of(file, query, depth))?;
    if let Some(query) = query {
        let count: usize = found.iter().map(Vec::len).sum();
        if count == 0 {
            return Err(crate::see::not_found(paths, query));
        }
        if count > 1 {
            let line = |(path, trees): (&PathBuf, &Vec<Vec<Branch>>)| {
                trees.iter().map(|t| format!("{}  {}  {}", t[0].id, t[0].name, load::name(path))).collect::<Vec<_>>()
            };
            return Err(select::ambiguous(query, paths.iter().zip(&found).flat_map(line).collect()).to_string());
        }
    }
    if args.json {
        let layer = |b: &Branch| {
            let fields = vec![
                ("id", Json::text(&b.id)),
                ("depth", Json::count(b.depth)),
                ("type", Json::text(b.kind.label())),
                ("name", Json::text(&b.name)),
                ("width", Json::Number(f64::from(b.size.0))),
                ("height", Json::Number(f64::from(b.size.1))),
                ("detail", b.detail.as_ref().map_or(Json::Null, Json::text)),
                ("hidden", Json::Bool(b.hidden)),
            ];
            Json::Object(fields)
        };
        let files = paths.iter().zip(&found).map(|(path, trees)| {
            Json::Object(vec![("file", Json::text(path.display().to_string())), ("layers", Json::list(trees.iter().flatten(), layer))])
        });
        Json::List(files.collect()).write(out);
        out.push('\n');
        return Ok(());
    }
    for (path, trees) in paths.iter().zip(&found).filter(|(_, trees)| !trees.is_empty()) {
        out.push_str(&ui.bold(&load::name(path)));
        out.push('\n');
        let mut facts = String::new();
        for b in trees.iter().flatten() {
            line(b, ui, &mut facts, out);
        }
    }
    Ok(())
}

/// Every group of variants whose title or place has the query in it: what there is to pick, and
/// what is shown.
pub fn variants(args: &Args, paths: &[PathBuf], ui: Ui, out: &mut String) -> Result<(), String> {
    struct Shown {
        place: String,
        group: versions::Group,
    }
    let query = args.rest.first().map(String::as_str);
    let of = |file: &FigFile| {
        let variables = page::variables(file);
        let mut all = Vec::new();
        for at in 0..file.doc.index.pages.len() {
            let page = page::build(file, &variables, at)?;
            all.extend(versions::groups(&page).into_iter().map(|group| Shown { place: versions::place(&page, &group), group }));
        }
        all.retain(|shown| matches(query, &format!("{}/{}", shown.place, shown.group.title)));
        Ok(all)
    };
    let found = load::each(paths, of)?;
    if args.json {
        let choice = |group: &versions::Group, at: usize| {
            let choice = &group.choices[at];
            Json::Object(vec![("id", Json::text(select::id(choice.guid))), ("name", Json::text(&choice.option)), ("note", Json::text(&choice.note)), ("shown", Json::Bool(at == group.shown))])
        };
        let group = |shown: &Shown| {
            let choices = (0..shown.group.choices.len()).map(|at| choice(&shown.group, at)).collect();
            Json::Object(vec![("title", Json::text(&shown.group.title)), ("in", Json::text(&shown.place)), ("variants", Json::List(choices))])
        };
        let files = paths.iter().zip(&found).map(|(path, groups)| Json::Object(vec![("file", Json::text(path.display().to_string())), ("groups", Json::list(groups, group))]));
        Json::List(files.collect()).write(out);
        out.push('\n');
        return Ok(());
    }
    if found.iter().all(Vec::is_empty) {
        out.push_str("no variants: make one with edit 'vary \"<node>\" \"<its name>\" key=value'\n");
        return Ok(());
    }
    for (path, groups) in paths.iter().zip(&found).filter(|(_, groups)| !groups.is_empty()) {
        out.push_str(&ui.bold(&load::name(path)));
        out.push('\n');
        for Shown { place, group } in groups {
            let _ = write!(out, "  {}", group.title);
            ui.dim_onto(&format!("  in {place}\n"), out);
            let rows: Vec<Vec<String>> = group.choices.iter().enumerate().map(|(at, choice)| vec![if at == group.shown { "*" } else { " " }.into(), choice.option.clone(), select::id(choice.guid), choice.note.clone()]).collect();
            table(out, "    ", &rows, ui);
        }
    }
    Ok(())
}
