//! The edit language of `fastpencil edit`: `set`, `new`, `use`, `mv`, `dup`, `component`, `token`,
//! `rm`. Here a script is run op by op; each module below does one kind of thing with a file.

mod bind;
mod components;
mod find;
mod follow;
mod looks;
mod meant;
mod pages;
mod paints;
mod tokens;
mod tree;
mod values;
mod variants;
mod words;

use std::collections::HashSet;

use open_pencil_fig::index::guid_string;

#[cfg(test)]
pub(super) use follow::out_of_date;
pub(super) use follow::{Noted, catch_up, same_token};
pub use values::hex;
pub use words::{fonts, sources};
use words::{Op, Word, numbered, ops, starred};

use super::{Edit, Target};
use crate::page::{self, Page};
use crate::media::Shelf;
use crate::select;
use crate::{Error, FigFile, Result};

/// What one op did, for the reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Made {
    pub verb: &'static str,
    pub id: String,
    pub name: String,
    /// The instances that follow this change, when it is in a component.
    pub copies: usize,
}

/// What a script did for an agent that owns an area.
#[derive(Debug)]
pub struct Edited {
    pub made: Vec<Made>,
    /// The id of the area, however it was named.
    pub area: Option<String>,
    /// The texts it made or changed that do not show whole, and why.
    pub troubles: Vec<String>,
    /// The shaders it brings that are not ours, which only a GPU can tell are right.
    pub programs: Vec<crate::shader::Shader>,
}

const VERBS: [&str; 10] = ["set", "new", "use", "mv", "dup", "vary", "pick", "component", "token", "rm"];

#[cfg(test)]
thread_local! {
    /// How often a script wrote the file in memory before its end, which lays out what changed.
    pub(super) static WRITES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn fail<T>(message: impl Into<String>) -> Result<T> {
    Err(Error::Edit(message.into()))
}

struct Run<'e, 'f> {
    edit: &'e mut Edit<'f>,
    made: Vec<Made>,
    /// The layers and pages made, in order: `@1` is the first.
    ids: Vec<u64>,
    /// Names as `@1` that this op has in quotes and a layer goes by: not the first layer made.
    literal: Vec<String>,
    /// The layers made since the file in memory was last written, which it does not list yet, and
    /// their names.
    fresh: Vec<(u64, String)>,
    /// Whether names or places changed since then in a way other than by making those.
    stirred: bool,
    /// The file's own names of that kind, read when an op first has one in quotes.
    numerals: Option<Vec<String>>,
    /// Built when a name is not that of a record, and only until the file changes.
    pages: Option<Vec<Page>>,
    /// The layer this script must stay in, when it is one of several agents at work.
    area: Option<u64>,
    /// What the empty "Page 1" of a new file is called since this script made its first page.
    first_page: Option<String>,
    /// Gradients to turn once their layers have the size this script leaves them.
    slants: Vec<paints::Slant>,
    /// Programs this script brings, for whoever has a GPU to try them.
    programs: Vec<crate::shader::Shader>,
    /// Layers this script bound to a token.
    bound: HashSet<u64>,
    /// What every bound layer showed before a token, a mode or a place in one changed.
    before: Option<follow::Before>,
    shelf: &'e Shelf,
}

impl<'e, 'f> Run<'e, 'f> {
    fn new(edit: &'e mut Edit<'f>, shelf: &'e Shelf) -> Self {
        Self {
            edit,
            made: Vec::new(),
            ids: Vec::new(),
            literal: Vec::new(),
            fresh: Vec::new(),
            stirred: false,
            numerals: None,
            pages: None,
            area: None,
            first_page: None,
            slants: Vec::new(),
            programs: Vec::new(),
            bound: HashSet::new(),
            before: None,
            shelf,
        }
    }
}

/// Runs a script of ops. The file changes in memory only, and an error leaves the caller to drop it.
pub fn run(file: &mut FigFile, script: &str) -> Result<Vec<Made>> {
    Ok(run_in(file, script, None)?.made)
}

/// As [`run`], for an agent that owns one layer.
pub fn run_in(file: &mut FigFile, script: &str, area: Option<&str>) -> Result<Edited> {
    run_with(file, script, &Given { area, ..Given::default() })
}

/// What a script comes with.
#[derive(Default)]
pub struct Given<'a> {
    /// The one layer an agent owns: names mean the layers in it, components may come from
    /// anywhere, and an op on anything else fails. Agents side by side cannot undo each other.
    pub area: Option<&'a str>,
    /// The layers the person highlighted, which `*` stands for.
    pub marked: &'a [String],
    /// What `src=` names, read before; what is not here is read as it is met.
    pub shelf: Shelf,
}

/// As [`run`], with all that a script can come with.
pub fn run_with(file: &mut FigFile, script: &str, given: &Given) -> Result<Edited> {
    let area = given.area;
    let ops = ops(script)?;
    if ops.is_empty() {
        return fail("nothing to do: an edit is ops separated by “;”, as in set \"Title\" text=\"Hello\"");
    }
    let mut edit = Edit::new(file);
    let named = |op: &Op| op.words[0].key.is_some() || op.words.iter().any(|word| word.key.is_none() && !word.quoted && word.value.starts_with('*'));
    if !given.marked.is_empty() && !ops.iter().any(named) {
        return fail("say * for each highlighted layer, as in set * radius=8, or give only the keys: radius=8");
    }
    let ties = ops.iter().any(|op| matches!(op.words[0].value.as_str(), "use" | "mv" | "component" | "dup" | "vary") || op.words.iter().any(|word| word.prop));
    let before = if ties { edit.knots() } else { HashSet::new() };
    let mut run = Run::new(&mut edit, &given.shelf);
    run.literal.extend(area.map(str::to_owned));
    if let Some(area) = area {
        run.area = Some(run.own(area)?.target.guid);
    }
    let mut wrong = Wrong::default();
    for (at, op) in ops.iter().enumerate() {
        let made = run.ids.len();
        if wrong.waits(&op.words) {
            wrong.lose(&op.words, made);
            wrong.waiting += 1;
            continue;
        }
        match run.each(&op.words, given.marked) {
            Ok(()) => {}
            Err(Error::Edit(message)) => {
                wrong.told.push(format!("op {}: {message}\n    {}", at + 1, op.short()));
                wrong.lose(&op.words, made);
                if wrong.told.len() == MOST {
                    break;
                }
            }
            // The file itself is at fault. What was found before says more.
            Err(other) if wrong.told.is_empty() => return Err(other),
            Err(_) => break,
        }
    }
    wrong.end()?;
    run.follow()?;
    run.slant()?;
    let (mut made, area, programs) = (run.made, run.area.map(guid_string), run.programs);
    edit.commit()?;
    if ties {
        refuse_knots(&edit, &before)?;
    }
    let layers: Vec<u64> = made.iter().map(|made| select::parse_id(&made.id).unwrap_or_default()).collect();
    for (made, copies) in made.iter_mut().zip(components::copies(&edit, &layers)) {
        made.copies = copies;
    }
    let mut troubles = edit.troubles();
    troubles.extend(overlooked(&edit, &made)?);
    Ok(Edited { made, area, troubles, programs })
}

/// What else is plainly wrong with the layers a script made or changed, page by page.
fn overlooked(edit: &Edit, made: &[Made]) -> Result<Vec<String>> {
    let changed: HashSet<u64> = made.iter().filter(|made| !matches!(made.verb, "rm" | "token")).filter_map(|made| select::parse_id(&made.id)).collect();
    let pages: HashSet<usize> = changed.iter().filter_map(|&guid| edit.page_of(guid)).collect();
    let mut pages: Vec<usize> = pages.into_iter().collect();
    pages.sort_unstable();
    let mut told = Vec::new();
    for at in pages {
        let page = page::build(edit.file, &edit.variables, at)?;
        let nodes: Vec<u32> = (0..page.nodes.len() as u32).filter(|&node| !page.nodes[node as usize].inside && changed.contains(&page.nodes[node as usize].guid)).collect();
        told.extend(crate::lint::layers(&page, &nodes).into_iter().map(|problem| problem.says));
    }
    Ok(told)
}

/// Fails when a component has come to hold another or itself.
fn refuse_knots(edit: &Edit, before: &HashSet<(u64, u64)>) -> Result<()> {
    let knots = edit.knots();
    let Some(&(outer, inner)) = knots.difference(before).min() else { return Ok(()) };
    if outer == inner {
        return fail(format!("component {} would show itself", guid_string(outer)));
    }
    fail(format!("component {} would be inside component {}: put it outside and place an instance with use", guid_string(inner), guid_string(outer)))
}

impl Run<'_, '_> {
    /// Runs an op, once for each highlighted layer when it says so.
    fn each(&mut self, op: &[Word], marked: &[String]) -> Result<()> {
        let each = starred(op, marked)?;
        if let [one] = &each[..] {
            return self.op(one);
        }
        // What is in another that goes is gone with it.
        let ids: HashSet<u64> = marked.iter().filter_map(|id| select::parse_id(id)).collect();
        let within = |guid: u64| self.edit.above(guid).iter().any(|above| *above != guid && ids.contains(above));
        let goes: Vec<bool> = marked.iter().map(|id| op[0].value == "rm" && select::parse_id(id).is_some_and(within)).collect();
        for ((words, id), _) in each.iter().zip(marked).zip(goes).filter(|(_, goes)| !goes) {
            self.op(words).map_err(|error| if let Error::Edit(message) = error { Error::Edit(format!("on {id}: {message}")) } else { error })?;
        }
        Ok(())
    }

    fn op(&mut self, op: &[Word]) -> Result<()> {
        if let Some(key) = &op[0].key {
            return fail(format!("{key}={0} is no op by itself: write set <node> {key}={0}", op[0].value));
        }
        let verb = op[0].value.as_str();
        let plain: Vec<&str> = op[1..].iter().filter(|word| word.key.is_none()).map(|word| word.value.as_str()).collect();
        let pairs: Vec<&Word> = op[1..].iter().filter(|word| word.key.is_some()).collect();
        self.literal.clear();
        for word in op[1..].iter().filter(|word| word.key.is_none() && word.quoted && numbered(&word.value).is_some()) {
            if word.value.starts_with('@') && self.goes_by(&word.value) {
                self.literal.push(word.value.clone());
            }
        }
        let only_adds = matches!(verb, "new" | "use") && plain.first() != Some(&"page");
        self.stirred |= !only_adds && (verb != "set" || pairs.iter().any(|word| word.key.as_deref() == Some("name")));
        match (verb, &plain[..]) {
            ("set", [node]) => self.set(node, &pairs),
            ("new", ["page", name]) if pairs.is_empty() => self.new_page(name),
            ("new", [shape, name, "in", parent]) if *shape != "page" => self.create(shape, name, parent, &pairs),
            ("use", [component, "in", parent]) => self.place(component, parent, &pairs),
            ("mv", [page]) if !pairs.is_empty() => self.move_page(page, &pairs),
            ("mv", [node, "in", parent]) => self.move_layer(node, parent, &pairs),
            ("dup", [node]) => self.duplicate(node, &pairs),
            ("vary", [node]) if !pairs.is_empty() => self.vary(node, None, &pairs),
            ("vary", [node, option]) => self.vary(node, Some(option), &pairs),
            ("pick", [node]) if pairs.is_empty() => self.pick(node, None),
            ("pick", [node, option]) if pairs.is_empty() => self.pick(node, Some(option)),
            ("component", [node]) => self.define(node),
            ("token", [name]) => self.token_op(name, None, &pairs),
            ("token", [name, value]) => self.token_op(name, Some(value), &pairs),
            ("rm", [node]) => self.remove(node),
            _ => misused(verb, &op[1..]),
        }
    }

    /// Notes for the reply what an op did.
    fn done(&mut self, verb: &'static str, guid: u64, name: String) {
        if matches!(verb, "new" | "use" | "dup" | "vary") {
            self.ids.push(guid);
            self.fresh.push((guid, name.clone()));
        }
        self.made.push(Made { verb, id: guid_string(guid), name, copies: 0 });
    }

    fn name(&self, target: &Target) -> Result<String> {
        Ok(self.edit.now(target.guid)?.name().cloned().unwrap_or_default())
    }

    /// Writes what is pending into the file in memory.
    fn write(&mut self) -> Result<()> {
        #[cfg(test)]
        WRITES.set(WRITES.get() + 1);
        self.edit.commit()?;
        self.pages = None;
        self.fresh.clear();
        self.stirred = false;
        Ok(())
    }

    /// Writes what is pending when later names could depend on it.
    fn settled(&mut self) -> Result<()> {
        if self.edit.unsettled() { self.write() } else { Ok(()) }
    }
}

/// The error for an op with words it does not take, or for one there is not.
fn misused(verb: &str, words: &[Word]) -> Result<()> {
    let form = match verb {
        "set" => "set <node> key=value ...",
        "new" if words.first().is_some_and(|word| word.key.is_none() && word.value == "page") => "new page \"<name>\"",
        "new" => "new <frame|rect|ellipse|text|image> \"<name>\" in <node> key=value ...",
        "use" => "use <component> in <node> key=value ... \"Prop\"=\"value\"",
        "mv" => "mv <node> in <node> [at=0], or mv <page> at=0",
        "dup" => "dup <node> key=value ...",
        "vary" => "vary <node> \"<variant>\" [title=\"...\"] [note=\"...\"] key=value ...",
        "pick" => "pick <node> \"<variant>\"",
        "component" => "component <node>",
        "token" => "token \"<name>\" <value> [<mode>=<value> ...]",
        "rm" => "rm <node>",
        _ => return Err(meant::verb(verb)),
    };
    // `gap: 8`, `gap 8` and `gap = 8` are the usual reasons.
    let bare = words.iter().filter(|word| word.key.is_none() && !word.quoted).map(|word| word.value.trim_end_matches([':', ',']));
    let hint = match bare.skip(1).find(|word| meant::is_key(word)) {
        Some(key) => format!("{key} takes its value with = and no spaces: {key}=8"),
        None => "quote names that have spaces".into(),
    };
    fail(format!("write it as: {form}  ({hint})"))
}

/// More errors than this are not told at once: they have one cause, or a call to the help.
const MOST: usize = 8;

/// What went wrong in a script. The ops after an error are still tried, so that one reply tells
/// all there is to fix, but for those that need what never came to be: they are not at fault.
#[derive(Default)]
struct Wrong {
    told: Vec<String>,
    /// Names of what failed ops would have made, moved or renamed, folded.
    lost: Vec<String>,
    /// How many layers there were when one was not made: `@4` is of nothing if this is 3.
    from: Option<usize>,
    waiting: usize,
}

impl Wrong {
    fn lose(&mut self, words: &[Word], made: usize) {
        let verb = words[0].value.as_str();
        if !matches!(verb, "set" | "mv" | "pick" | "component" | "token" | "rm") {
            self.from.get_or_insert(made);
        }
        let named = words[1..].iter().filter(|word| match &word.key {
            Some(key) => key == "name" && !word.prop,
            None => !matches!(verb, "set" | "rm"),
        });
        let last = |word: &Word| select::fold(word.value.rsplit('/').next().unwrap_or_default());
        // The place something goes in is after `in`, and is there.
        let place = words.iter().position(|word| word.key.is_none() && !word.quoted && word.value == "in").and_then(|at| words.get(at + 1));
        self.lost.extend(named.filter(|word| Some(*word) != place).map(last));
        if verb == "token" {
            self.lost.extend(words.get(1).map(|word| select::fold(&word.value)));
        }
    }

    /// Whether an op says something that is not there because of an earlier one.
    fn waits(&self, words: &[Word]) -> bool {
        let lost = |name: &str| self.lost.iter().any(|lost| *lost == select::fold(name));
        !self.told.is_empty()
            && words[1..].iter().any(|word| match &word.key {
                Some(_) => word.value.strip_prefix('$').is_some_and(|name| lost(name) || name.rsplit('/').next().is_some_and(lost)),
                None => match numbered(&word.value).filter(|_| !word.quoted) {
                    Some((number, _)) => self.from.is_some_and(|from| number > from),
                    None => word.value.split('/').any(lost),
                },
            })
    }

    fn end(self) -> Result<()> {
        if self.told.is_empty() {
            return Ok(());
        }
        let waiting = match self.waiting {
            0 => String::new(),
            1 => "\n1 more op needs what these make, and was not tried".into(),
            count => format!("\n{count} more ops need what these make, and were not tried"),
        };
        fail(format!("{}{waiting}", self.told.join("\n")))
    }
}

impl Op<'_> {
    /// The op as it was written, on one line that is not too long.
    fn short(&self) -> String {
        const ROOM: usize = 120;
        let line = self.line.replace('\n', "\\n");
        if line.chars().count() <= ROOM { line } else { line.chars().take(ROOM).chain(['…']).collect() }
    }
}
