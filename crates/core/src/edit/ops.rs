//! The edit language of `fastpencil edit`: `set`, `new`, `use`, `mv`, `dup`, `component`, `token`,
//! `rm`. Here a script is run op by op; each module below does one kind of thing with a file.

mod bind;
mod components;
mod find;
mod follow;
mod looks;
mod pages;
mod paints;
mod tokens;
mod tree;
mod values;
mod words;

use std::collections::HashSet;

use open_pencil_fig::index::guid_string;

#[cfg(test)]
pub(super) use follow::out_of_date;
pub use values::hex;
pub use words::fonts;
use words::{Word, numbered, words};

use super::{Edit, Target};
use crate::page::Page;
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
}

const VERBS: [&str; 8] = ["set", "new", "use", "mv", "dup", "component", "token", "rm"];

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
    /// Layers this script bound to a token.
    bound: HashSet<u64>,
    /// What every bound layer showed before a token, a mode or a place in one changed.
    before: Option<follow::Before>,
}

/// Runs a script of ops. The file changes in memory only, and an error leaves the caller to drop it.
pub fn run(file: &mut FigFile, script: &str) -> Result<Vec<Made>> {
    Ok(run_in(file, script, None)?.made)
}

/// As [`run`], for an agent that owns one layer: names mean the layers in it, components may come
/// from anywhere, and an op on anything else fails. Agents side by side cannot undo each other.
pub fn run_in(file: &mut FigFile, script: &str, area: Option<&str>) -> Result<Edited> {
    let ops = words(script)?;
    if ops.is_empty() {
        return fail("nothing to do: an edit is ops separated by “;”, as in set \"Title\" text=\"Hello\"");
    }
    let mut edit = Edit::new(file);
    let ties = ops.iter().any(|op| matches!(op[0].value.as_str(), "use" | "mv" | "component" | "dup") || op.iter().any(|word| word.prop));
    let before = if ties { edit.knots() } else { HashSet::new() };
    let mut run = Run {
        edit: &mut edit,
        made: Vec::new(),
        ids: Vec::new(),
        literal: area.map(str::to_owned).into_iter().collect(),
        fresh: Vec::new(),
        stirred: false,
        numerals: None,
        pages: None,
        area: None,
        first_page: None,
        slants: Vec::new(),
        bound: HashSet::new(),
        before: None,
    };
    if let Some(area) = area {
        run.area = Some(run.own(area)?.target.guid);
    }
    for (at, op) in ops.iter().enumerate() {
        run.op(op).map_err(|error| match error {
            Error::Edit(message) => Error::Edit(format!("op {}: {message}", at + 1)),
            other => other,
        })?;
    }
    run.follow()?;
    run.slant()?;
    let (mut made, area) = (run.made, run.area.map(guid_string));
    edit.commit()?;
    if ties {
        refuse_knots(&edit, &before)?;
    }
    let layers: Vec<u64> = made.iter().map(|made| select::parse_id(&made.id).unwrap_or_default()).collect();
    for (made, copies) in made.iter_mut().zip(components::copies(&edit, &layers)) {
        made.copies = copies;
    }
    let troubles = edit.troubles();
    Ok(Edited { made, area, troubles })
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
    fn op(&mut self, op: &[Word]) -> Result<()> {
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
            ("component", [node]) => self.define(node),
            ("token", [name]) => self.token_op(name, None, &pairs),
            ("token", [name, value]) => self.token_op(name, Some(value), &pairs),
            ("rm", [node]) => self.remove(node),
            _ => misused(verb, plain.first() == Some(&"page")),
        }
    }

    /// Notes for the reply what an op did.
    fn done(&mut self, verb: &'static str, guid: u64, name: String) {
        if matches!(verb, "new" | "use" | "dup") {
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
fn misused(verb: &str, page: bool) -> Result<()> {
    let form = match verb {
        "set" => "set <node> key=value ...",
        "new" if page => "new page \"<name>\"",
        "new" => "new <frame|rect|ellipse|text> \"<name>\" in <node> key=value ...",
        "use" => "use <component> in <node> key=value ... \"Prop\"=\"value\"",
        "mv" => "mv <node> in <node> [at=0], or mv <page> at=0",
        "dup" => "dup <node> key=value ...",
        "component" => "component <node>",
        "token" => "token \"<name>\" <value> [<mode>=<value> ...]",
        "rm" => "rm <node>",
        _ => return Err(select::unknown("op", verb, VERBS)),
    };
    fail(format!("write it as: {form}  (quote names that have spaces)"))
}
