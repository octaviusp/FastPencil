//! What two people changed at once, each in another way: said layer by layer with both values, and
//! decided by whoever pushes. Nothing is changed, here or online, until all of it is.

use std::path::{Path, PathBuf};

use fastpencil_core::edit::{Conflict, Side, Target};
use fastpencil_core::{FigFile, ascii, page, tokens};
use fastpencil_core::online::Link;

use crate::args::Args;
use crate::load;

/// How many layers are told of at once.
const MOST: usize = 30;

/// What whoever pushes decided, and which conflicts they were shown before that.
pub struct Decided {
    mine: Vec<String>,
    theirs: Vec<String>,
    shown: String,
}

fn id(layer: u64) -> String {
    format!("{}:{}", layer >> 32, layer & 0xffff_ffff)
}

/// What a conflict is about, as every command names a layer: inside a copy, the copy comes first.
fn about(conflict: &Conflict) -> Target {
    Target { guid: conflict.layer, inside: conflict.inside.clone() }
}

fn address(target: &Target) -> String {
    std::iter::once(&target.guid).chain(&target.inside).map(|&layer| id(layer)).collect::<Vec<_>>().join("/")
}

fn line(conflict: &Conflict) -> String {
    format!("{}\t{}\t{}", address(&about(conflict)), conflict.what, conflict.theirs)
}

/// Where the conflicts shown are noted, for when they are decided.
fn note(link: &Link) -> Option<PathBuf> {
    Some(link.base()?.with_extension("conflicts"))
}

impl Decided {
    pub fn new(args: &Args, link: &Link) -> Self {
        let list = |given: &Option<String>| given.iter().flat_map(|ids| ids.split([',', ' '])).filter(|id| !id.is_empty()).map(str::to_owned).collect();
        Self { mine: list(&args.mine), theirs: list(&args.theirs), shown: note(link).and_then(|note| std::fs::read_to_string(note).ok()).unwrap_or_default() }
    }

    /// The side a conflict ends on. One that was never shown is not decided, whichever way: it
    /// would undo what nobody here has seen.
    pub fn side(&self, conflict: &Conflict) -> Option<Side> {
        let (id, copy) = (address(&about(conflict)), id(conflict.layer));
        let named = |list: &[String], name: &str| list.iter().any(|one| one == name);
        let side = match () {
            () if named(&self.mine, &id) => Side::Mine,
            () if named(&self.theirs, &id) => Side::Theirs,
            // A copy stands for all that is in it.
            () if named(&self.mine, &copy) => Side::Mine,
            () if named(&self.theirs, &copy) => Side::Theirs,
            () if named(&self.mine, "all") => Side::Mine,
            () if named(&self.theirs, "all") => Side::Theirs,
            () => return None,
        };
        self.shown.lines().any(|known| known == line(conflict)).then_some(side)
    }
}

/// Forgets what was shown, once it is settled.
pub fn settled(link: &Link) {
    let _ = note(link).map(std::fs::remove_file);
}

/// A layer as one version has it: its path, and its properties in the words of `show`.
type Seen = Option<(String, Vec<(String, String)>)>;

fn look(file: &FigFile, wanted: &[Target]) -> Vec<Seen> {
    let mut found: Vec<Seen> = wanted.iter().map(|_| None).collect();
    let variables = page::variables(file);
    for token in variables.variables() {
        if let Some(place) = wanted.iter().position(|target| target.inside.is_empty() && id(target.guid) == token.id) {
            let modes = variables.collections().filter(|set| set.id == token.collection_id).flat_map(|set| &set.modes);
            found[place] = Some((format!("${}", token.name), modes.map(|mode| (mode.name.clone(), tokens::shown(&variables, token, &mode.id))).collect()));
        }
    }
    for at in 0..file.doc.index.pages.len() {
        let Ok(page) = page::build(file, &variables, at) else { continue };
        for node in 0..page.nodes.len() as u32 {
            let layer = &page.nodes[node as usize];
            // Few are wanted, and a layer in a copy is costly to name.
            if !wanted.iter().any(|target| if layer.inside { !target.inside.is_empty() } else { target.guid == layer.guid }) {
                continue;
            }
            let target = Target::of(file, &page, node);
            if let Some(place) = wanted.iter().position(|wanted| *wanted == target) {
                found[place] = Some((page.path(node), ascii::properties(layer).into_iter().map(|(key, value)| (key.to_owned(), value)).collect()));
            }
        }
    }
    found
}

/// Says each conflict, and how to end them. Notes them, so that a decision is about these.
pub fn told(path: &Path, link: &Link, who: &str, open: &[Conflict], [base, mine, theirs]: [&FigFile; 3]) -> String {
    let mut layers: Vec<Target> = open.iter().map(about).collect();
    layers.dedup();
    let shown = &layers[..layers.len().min(MOST)];
    // Those said here, beside those said before, which may be decided together with these.
    let _ = note(link).map(|note| {
        let before = std::fs::read_to_string(&note).unwrap_or_default();
        let new: String = open.iter().filter(|conflict| shown.contains(&about(conflict))).map(|conflict| line(conflict) + "\n").filter(|line| !before.contains(line.as_str())).collect();
        std::fs::write(note, before + &new)
    });
    let [base, mine, theirs] = [base, mine, theirs].map(|file| look(file, shown));
    let mut out = format!(
        "{} in {}: {who} changed the same too. Nothing was changed, here or online\n",
        if layers.len() == 1 { "a conflict".to_owned() } else { format!("{} conflicts", layers.len()) },
        load::name(path)
    );
    let short = |value: &str| {
        let first = value.lines().next().unwrap_or_default();
        let cut: String = first.chars().take(120).collect();
        if cut.len() < value.len() { cut + " …" } else { cut }
    };
    for (at, layer) in shown.iter().enumerate() {
        let name = [&mine[at], &theirs[at], &base[at]].into_iter().flatten().next().map(|(path, _)| path.clone()).unwrap_or_default();
        out.push_str(&format!("  {}  \"{name}\"\n", address(layer)));
        let about: Vec<&str> = open.iter().filter(|conflict| about(conflict) == *layer).map(|conflict| conflict.what.as_str()).collect();
        let of = |seen: &Seen, key: &str| seen.iter().flat_map(|(_, rows)| rows).filter(|(known, _)| known == key).map(|(_, value)| value.clone()).collect::<Vec<_>>().join(", ");
        let mut keys: Vec<&str> = [&mine[at], &theirs[at], &base[at]].into_iter().flatten().flat_map(|(_, rows)| rows.iter().map(|(key, _)| key.as_str())).collect();
        let mut met = std::collections::HashSet::new();
        keys.retain(|key| met.insert(*key));
        let differs = |key: &&&str| {
            let [was, here, there] = [&base[at], &mine[at], &theirs[at]].map(|seen| of(seen, key));
            // Where layout put it, or how large it came out, is nobody's change.
            let laid = matches!(**key, "at") && !about.contains(&"transform") || **key == "size" && !about.contains(&"size");
            !laid && here != there && here != was && there != was
        };
        if about.contains(&Conflict::REMOVED_HERE) || about.contains(&Conflict::REMOVED_THERE) {
            let here = about.contains(&Conflict::REMOVED_HERE);
            let kept = if here { &theirs[at] } else { &mine[at] };
            // With auto layout it is as large as what is in it.
            let grew = |key: &str| matches!(key, "size" | "at") && !of(kept, "layout").is_empty();
            let changes: Vec<String> = keys.iter().filter(|key| !grew(key) && of(kept, key) != of(&base[at], key)).take(6).map(|key| format!("{key} {}", short(&of(kept, key)))).collect();
            let changes = if changes.is_empty() { "changed, or what is in it was".to_owned() } else { format!("changed: {}", changes.join(", ")) };
            let (yours, others) = if here { ("removed", changes.as_str()) } else { (changes.as_str(), "removed") };
            out.push_str(&format!("      mine    {yours}\n      theirs  {others}\n"));
            continue;
        }
        let differing: Vec<&&str> = keys.iter().filter(differs).collect();
        for shown in about.iter().filter(|what| what.starts_with(Conflict::SHOWN)) {
            out.push_str(&format!("      {shown}\n"));
        }
        let about: Vec<&str> = about.into_iter().filter(|what| !what.starts_with(Conflict::SHOWN)).collect();
        if differing.is_empty() && !about.is_empty() {
            out.push_str(&format!("      both changed {}\n", about.join(", ")));
        }
        for key in differing {
            let none = |value: String| if value.is_empty() { "none".to_owned() } else { short(&value) };
            out.push_str(&format!("      {key}\n        mine    {}\n        theirs  {}\n", none(of(&mine[at], key)), none(of(&theirs[at], key))));
        }
    }
    if layers.len() > shown.len() {
        out.push_str(&format!("  … and {} more, said once these are decided\n", layers.len() - shown.len()));
    }
    let file = path.display().to_string().replace('\'', "'\\''");
    let example = match &layers[..] {
        [one, two, ..] => format!("--mine {} --theirs {}", address(one), address(two)),
        [one] => format!("--mine {}", address(one)),
        [] => String::new(),
    };
    out.push_str(&format!(
        "Say which stays for each layer, and the rest of both is brought together and sent:\n  fastpencil -f '{file}' push {example}\nIDs go with commas, or all for every other one. For something of both, edit the layer here to what it should be, then push --mine it"
    ));
    out
}
