//! Design to code. A component and everything it uses is read into owned trees, its instance
//! overrides become props, and each component is then written on its own thread.

mod cascade;
mod element;
mod html;
mod layout;
mod motion;
mod names;
mod paints;
mod props;
mod react;
mod shaders;
mod style;
mod svg;
mod tailwind;
mod tree;
mod variants;

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroUsize;

use open_pencil_fig::index::{GuidMap, RecordFlags, RecordId};

use crate::components::{Component, PropType};
use crate::select::Outline;
use crate::{Error, FigFile, Result, page, tokens};

pub use names::pascal;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    /// Components with a CSS module each.
    React,
    /// The same components with Tailwind utilities.
    Tailwind,
    Html,
}

pub struct File {
    pub path: String,
    pub contents: Vec<u8>,
}

pub struct Generated {
    /// In a stable order: each component's files by name, then what they share.
    pub files: Vec<File>,
    pub components: usize,
    /// What a page cannot do as it is drawn, by layer.
    pub notes: BTreeSet<String>,
}

const RESET: &str = "*, *::before, *::after { box-sizing: border-box; }
body { margin: 0; }
h1, h2, h3, p, ul { margin: 0; padding: 0; }
h1, h2, h3 { font-weight: inherit; }
ul { list-style: none; }
img, svg { display: block; }
svg { overflow: visible; }
button { padding: 0; border: 0; background: none; color: inherit; font: inherit; text-align: inherit; cursor: pointer; }
";

/// One thing to generate: a component from the catalog, or any other layer asked for.
struct Source<'a> {
    record: RecordId,
    component: Option<&'a Component>,
    name: String,
    variants: Vec<(u64, Vec<String>)>,
}

struct Sources<'a> {
    outline: Outline<'a>,
    catalog: &'a [Component],
    names: Vec<String>,
    unique: names::Unique,
}

impl<'a> Sources<'a> {
    fn new(file: &'a FigFile, catalog: &'a [Component]) -> Self {
        // Named over the whole catalog, so a component keeps its name however it is asked for.
        let mut unique = names::Unique::default();
        let names = catalog.iter().map(|component| unique.take(&names::pascal(&component.name))).collect();
        Self { outline: Outline::new(file), catalog, names, unique }
    }

    /// The component a record belongs to: itself, its set, or the one it is an instance of.
    fn owner(&self, record: RecordId) -> Option<usize> {
        let index = &self.outline.file.doc.index;
        let entry = &index.records[record];
        let record = if entry.ty == index.ids.instance { index.find(entry.component)? } else { record };
        let set = self.outline.parent(record).filter(|&p| index.records[p].flags.contains(RecordFlags::STATE_GROUP));
        let owner = set.unwrap_or(record);
        self.catalog.iter().position(|component| component.record == owner)
    }

    fn component(&self, at: usize) -> Source<'a> {
        let component = &self.catalog[at];
        let variants = component.variants.iter().map(|v| (v.guid, v.values.clone())).collect();
        Source { record: component.record, component: Some(component), name: self.names[at].clone(), variants }
    }

    fn other(&mut self, record: RecordId) -> Source<'a> {
        let layer = self.outline.layer(record);
        let name = self.unique.take(&names::pascal(layer.facts.name));
        Source { record, component: None, name, variants: vec![(layer.guid, Vec::new())] }
    }

    /// Appends the targets and every component they use at any depth, each once.
    fn include(&mut self, targets: &[RecordId], sources: &mut Vec<Source<'a>>) {
        let mut seen: BTreeSet<u32> = sources.iter().map(|source| source.record.0).collect();
        let mut at = sources.len();
        for &target in targets {
            let source = match self.owner(target) {
                Some(at) => self.component(at),
                None => self.other(target),
            };
            if seen.insert(source.record.0) {
                sources.push(source);
            }
        }
        while at < sources.len() {
            let mut used = Vec::new();
            let file: &FigFile = self.outline.file;
            let index = &file.doc.index;
            self.outline.walk(sources[at].record, &mut |record, _| {
                if index.records[record].ty == index.ids.instance {
                    used.push(record);
                }
            });
            for instance in used {
                if let Some(owner) = self.owner(instance)
                    && seen.insert(self.catalog[owner].record.0)
                {
                    sources.push(self.component(owner));
                }
            }
            at += 1;
        }
    }

    /// Components that instances in the built trees show though no record names them: an
    /// override swapped them in.
    fn swapped(&self, sources: &[Source], trees: &GuidMap<u64, tree::Layer>) -> Vec<RecordId> {
        let mut shown = BTreeSet::new();
        trees.values().for_each(|layer| instanced(layer, &mut shown));
        let index = &self.outline.file.doc.index;
        let known: BTreeSet<u32> = sources.iter().map(|source| source.record.0).collect();
        let owners = shown.into_iter().filter_map(|guid| self.owner(index.find(guid)?)).map(|at| self.catalog[at].record);
        owners.filter(|record| !known.contains(&record.0)).collect()
    }
}

fn instanced(layer: &tree::Layer, into: &mut BTreeSet<u64>) {
    if layer.kind == page::Kind::Instance {
        into.insert(layer.component);
    }
    layer.children.iter().for_each(|child| instanced(child, into));
}

/// The layer trees of every variant, building each page they are on once, in parallel.
fn trees(file: &FigFile, outline: &Outline, sources: &[&Source]) -> Result<GuidMap<u64, tree::Layer>> {
    let mut pages: BTreeMap<usize, Vec<u64>> = BTreeMap::new();
    for source in sources {
        let at = outline.page_of(source.record).ok_or_else(|| Error::Edit(format!("{} is on no page", source.name)))?;
        pages.entry(at).or_default().extend(source.variants.iter().map(|(guid, _)| *guid));
    }
    let variables = page::variables(file);
    let tokens = tree::Tokens::new(&variables);
    let build = |(&at, wanted): (&usize, &Vec<u64>)| page::build(file, &variables, at).map(|page| tree::detach(&page, wanted, &tokens));
    let built: Vec<Result<Vec<(u64, tree::Layer)>>> = std::thread::scope(|scope| {
        let workers: Vec<_> = pages.iter().map(|page| scope.spawn(move || build(page))).collect();
        workers.into_iter().map(|worker| worker.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))).collect()
    });
    let mut found = GuidMap::default();
    for page in built {
        found.extend(page?);
    }
    Ok(found)
}

fn unit(outline: &Outline, source: &Source, trees: &mut GuidMap<u64, tree::Layer>) -> Option<props::Unit> {
    let mut variants: Vec<props::Variant> = source
        .variants
        .iter()
        .filter_map(|(guid, values)| Some(props::Variant { guid: *guid, values: values.clone(), root: trees.remove(guid)? }))
        .collect();
    // Figma's default variant is the one at the top left of its set.
    variants.sort_by(|a, b| (a.root.y, a.root.x).partial_cmp(&(b.root.y, b.root.x)).unwrap_or(std::cmp::Ordering::Equal));
    if variants.is_empty() {
        return None;
    }
    let axes = source.component.map_or_else(Vec::new, |c| c.axes.clone());
    let mut unit = props::Unit::new(source.name.clone(), axes, variants);
    let declared = source.component.into_iter().flat_map(|c| &c.properties);
    unit.declared = declared.map(|p| (p.id, if p.ty == PropType::Bool { format!("show {}", p.name.trim_start_matches("Show ")) } else { p.name.clone() })).collect();
    let index = &outline.file.doc.index;
    let mut records = vec![source.record];
    outline.walk(source.record, &mut |record, _| records.push(record));
    // A variant refers to its own copy of its set's definition, which names the original.
    for &record in &records {
        for definition in &index.definitions[index.records[record].definitions.range()] {
            if let Some(name) = unit.declared.get(&definition.parent).cloned() {
                unit.declared.entry(definition.id).or_insert(name);
            }
        }
    }
    for record in records {
        let entry = &index.records[record];
        for reference in &index.references[entry.references.range()] {
            let field = if reference.field == index.ids.field_text {
                props::Field::Text
            } else if reference.field == index.ids.field_visible {
                props::Field::Visible
            } else {
                props::Field::Component
            };
            unit.refs.entry(entry.guid).or_default().push((field, reference.definition));
        }
    }
    Some(unit)
}

/// The sizes headings are set in across the file, largest first.
fn headings(outline: &Outline) -> Vec<f32> {
    let index = &outline.file.doc.index;
    let mut sizes = Vec::new();
    for (_, page, _) in outline.pages() {
        outline.walk(page, &mut |record, _| {
            if index.records[record].ty != index.ids.instance {
                let size = outline.facts(record).font_size;
                if size >= 20.0 {
                    sizes.push(size);
                }
            }
        });
    }
    sizes.sort_by(|a, b| b.total_cmp(a));
    sizes.dedup_by(|a, b| (*a - *b).abs() < 0.5);
    sizes
}

/// Runs `work` over `0..count` on as many threads as help, keeping the order.
fn parallel<T: Send>(count: usize, work: impl Fn(usize) -> T + Sync) -> Vec<T> {
    // A thread costs more than a few small components.
    let threads = std::thread::available_parallelism().map_or(1, NonZeroUsize::get).min(count / 8).max(1);
    if threads == 1 {
        return (0..count).map(work).collect();
    }
    let size = count.div_ceil(threads);
    let work = &work;
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..count).step_by(size).map(|from| scope.spawn(move || (from..count.min(from + size)).map(work).collect::<Vec<T>>())).collect();
        workers.into_iter().flat_map(|worker| worker.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))).collect()
    })
}

fn image_extension(bytes: &[u8]) -> &'static str {
    match bytes {
        [0x89, b'P', ..] => "png",
        [0xff, 0xd8, ..] => "jpg",
        [b'G', b'I', b'F', ..] => "gif",
        [b'R', b'I', b'F', b'F', ..] => "webp",
        [_, _, _, _, b'f', b't', b'y', b'p', b'q', b't', ..] | [_, _, _, _, b'm' | b'w', ..] => "mov",
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => "mp4",
        _ => "bin",
    }
}

/// Writes the images the code points at, naming each by what it is.
fn assets(file: &FigFile, hashes: &BTreeSet<String>, files: &mut Vec<File>) {
    for hash in hashes {
        let Some(bytes) = file.image(hash) else { continue };
        let plain = style::asset(hash);
        let path = format!("{plain}.{}", image_extension(&bytes));
        for output in files.iter_mut() {
            if let Ok(text) = std::str::from_utf8(&output.contents)
                && text.contains(&plain)
            {
                output.contents = text.replace(&plain, &path).into_bytes();
            }
        }
        files.push(File { path, contents: bytes.into_owned() });
    }
}

fn image_hashes(layer: &tree::Layer, into: &mut BTreeSet<String>) {
    into.extend(layer.fills.iter().filter_map(|paint| match paint.plain() {
        page::Paint::Image { hash, .. } => Some(hash.clone()),
        _ => None,
    }));
    layer.children.iter().for_each(|child| image_hashes(child, into));
}

fn text_file(path: String, contents: String) -> File {
    File { path, contents: contents.into_bytes() }
}

/// A block after an empty line, or nothing.
fn spaced(block: String) -> String {
    if block.is_empty() { block } else { format!("\n{block}") }
}

/// Code for `targets` (components or any other layers) and the components they use.
pub fn generate(file: &FigFile, catalog: &[Component], targets: &[RecordId], language: Language) -> Result<Generated> {
    let mut sources = Sources::new(file, catalog);
    let mut list = Vec::new();
    sources.include(targets, &mut list);
    let mut built = GuidMap::default();
    let mut ready = 0;
    while ready < list.len() {
        let fresh: Vec<&Source> = list[ready..].iter().collect();
        built.extend(trees(file, &sources.outline, &fresh)?);
        ready = list.len();
        let swapped = sources.swapped(&list, &built);
        sources.include(&swapped, &mut list);
    }
    let mut trees = built;
    let mut hashes = BTreeSet::new();
    trees.values().for_each(|layer| image_hashes(layer, &mut hashes));
    let programs = shaders::Programs::new(trees.values());

    let mut units = props::Units { list: Vec::new(), by_variant: GuidMap::default() };
    for source in &list {
        let Some(unit) = unit(&sources.outline, source, &mut trees) else { continue };
        if source.component.is_some() {
            let at = units.list.len();
            units.by_variant.extend(unit.variants.iter().enumerate().map(|(variant, v)| (v.guid, (at, variant))));
        }
        units.list.push(unit);
    }
    units.resolve();

    let variables = page::variables(file);
    let theme = match language {
        Language::Tailwind => tokens::Theme::new(&variables),
        _ => tokens::Theme::default(),
    };
    let names = if language == Language::Tailwind { theme.names.clone() } else { tokens::css_names(&variables) };
    let sheet = style::Sheet::new(&variables, &names, programs);
    let headings = headings(&sources.outline);
    // What the uses of a component change inside it needs hooks there, before any is written.
    let restyled = parallel(units.list.len(), |at| element::Lowering::new(&units, at, &sheet, &headings).restyled());
    let restyled: BTreeSet<(usize, props::Key)> = restyled.into_iter().flatten().collect();
    restyled.iter().for_each(|(unit, key)| units.hook(*unit, key, 0));

    let mut rendered = parallel(units.list.len(), |at| {
        let mut lowering = element::Lowering::new(&units, at, &sheet, &headings);
        variants::render(&mut lowering, &units.list[at])
    });

    // A hook on a use of another component is an attribute that component must pass to its root.
    for (at, unit) in units.list.iter().enumerate() {
        for key in unit.parts.keys() {
            if let Some((target, _)) = unit.layer(key).and_then(|layer| units.target(layer)).filter(|&(target, _)| target != at) {
                rendered[target].hooked = true;
            }
        }
    }

    let frames = sheet.frames.name(rendered.iter_mut().flat_map(|unit| &mut unit.rules));
    let looks = if language == Language::Tailwind { cascade::looks(&rendered, &theme) } else { Vec::new() };
    let written = parallel(rendered.len(), |at| {
        let name = &rendered[at].name;
        match language {
            Language::React => {
                let css = variants::stylesheet(&rendered[at].rules, &str::to_owned) + &spaced(motion::keyframes(rendered[at].rules.iter(), &frames));
                let mut files = vec![text_file(format!("{name}.tsx"), react::module(&rendered, at, None))];
                if !css.is_empty() {
                    files.push(text_file(format!("{name}.module.css"), css));
                }
                files
            }
            Language::Tailwind => vec![text_file(format!("{name}.tsx"), react::module(&rendered, at, Some(&looks[at])))],
            Language::Html => {
                let (html, css) = html::page(&rendered, at, &frames, &sheet.programs);
                vec![text_file(format!("{name}.html"), html), text_file(format!("{name}.css"), css)]
            }
        }
    });
    let mut files: Vec<File> = written.into_iter().flatten().collect();
    if language == Language::Tailwind {
        files.push(text_file("theme.css".into(), format!("/* The style sheet of the app: import it once. Tailwind compiles it with the classes it finds. */\n{}{}", theme.css(&variables), spaced(motion::keyframes(rendered.iter().flat_map(|unit| &unit.rules), &frames)))));
    } else {
        let tokens = tokens::css(&variables);
        let gap = if tokens.is_empty() { "" } else { "\n" };
        files.push(text_file("tokens.css".into(), format!("/* Import once, before any component. */\n{tokens}{gap}{RESET}")));
    }
    if language == Language::React {
        let declarations = "declare module '*.module.css' {\n  const classes: Record<string, string>\n  export default classes\n}\n";
        files.push(text_file("css.d.ts".into(), declarations.into()));
    }
    if language != Language::Html {
        files.extend(sheet.programs.module().map(|code| text_file("shader.ts".into(), code)));
        if rendered.iter().flat_map(|unit| &unit.branches).any(|branch| branch.root.leans()) {
            files.push(text_file("tilt.ts".into(), shaders::tilt()));
        }
    }
    assets(file, &hashes, &mut files);
    // An image no output points at is not written.
    let referenced = |path: &str, files: &[File]| files.iter().any(|f| !f.path.starts_with("assets/") && String::from_utf8_lossy(&f.contents).contains(path));
    let unused: BTreeSet<String> = files.iter().filter(|f| f.path.starts_with("assets/") && !referenced(&f.path, &files)).map(|f| f.path.clone()).collect();
    files.retain(|f| !unused.contains(&f.path));

    let mut notes = BTreeSet::new();
    rendered.iter().flat_map(|unit| &unit.branches).for_each(|branch| branch.root.notes(&mut notes));
    Ok(Generated { files, components: rendered.len(), notes })
}

#[cfg(test)]
mod tests;
