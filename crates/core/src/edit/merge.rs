//! Two versions of a design made from the same one, as one: what each changed, layer by layer and
//! property by property. Where both changed the very same property, or one removed what the other
//! changed, there is a conflict: whoever asked for the merge says which of the two stays.

use std::borrow::Cow;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};

use open_pencil_fig::index::NO_GUID;
use open_pencil_fig::kiwi::{self, DefinitionKind, Reader, Schema};
use open_pencil_fig::model::NodeChange;

use super::settle::same;
use super::{Edit, damaged, field, items, list_of, ops};
use crate::kiwi::{Val, varuint};
use crate::variants::{KEY, Mark};
use crate::page::{self, Kind, NONE, Sizing};
use crate::{Error, FigFile, Result};

type Records<'a> = HashMap<u64, &'a [u8]>;

fn records(file: &FigFile) -> (Vec<u64>, Records<'_>) {
    let records = &file.doc.index.records;
    let order = records.iter().map(|record| record.guid).collect();
    (order, records.iter().map(|record| (record.guid, &file.doc.message[record.span.range()])).collect())
}

/// What tells the items of a list apart, where they have something that does.
const KEYS: [&[&str]; 3] = [&["guidPath"], &["pluginID", "key"], &["modeID"]];

/// Which of two stays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Mine,
    Theirs,
}

/// Something both changed, each in another way.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Conflict {
    pub layer: u64,
    /// For something a copy changes of a layer in it: what leads there from the copy.
    pub inside: Vec<u64>,
    /// The property as the file calls it, or [`Conflict::REMOVED_HERE`] or [`Conflict::REMOVED_THERE`].
    pub what: String,
    /// What they made of it, to know it by.
    pub theirs: String,
}

impl Conflict {
    pub const REMOVED_HERE: &str = "removed here";
    pub const REMOVED_THERE: &str = "removed there";
    /// How it begins when each shows another version of the same thing; the two follow.
    pub const SHOWN: &str = "which variant shows";
}

/// Where a layer lies in one version, and what of that nobody gave it.
struct Lies {
    size: [f32; 2],
    /// The sides that follow from what it holds or what it is in.
    worked_out: [bool; 2],
    /// Whether auto layout puts it where it is.
    placed: bool,
    component: u64,
}

type Laid = HashMap<u64, Lies>;

fn laid(file: &FigFile) -> Result<Laid> {
    let variables = page::variables(file);
    let mut found = Laid::new();
    for at in 0..file.doc.index.pages.len() {
        let page = page::build(file, &variables, at)?;
        for node in page.nodes.iter().filter(|node| !node.inside) {
            let hugs = node.text.as_ref().map_or([false; 2], |text| [text.hug_width, text.hug_height]);
            let worked_out = [0, 1].map(|axis| node.kind == Kind::Group || node.sizing[axis] != Sizing::Fixed || hugs[axis]);
            let placed = !node.absolute && node.parent != NONE && page.nodes[node.parent as usize].layout.is_some();
            found.insert(node.guid, Lies { size: [node.w, node.h], worked_out, placed, component: node.component });
        }
    }
    Ok(found)
}

/// Whether a copy is as long as its component on a side: the format has no other word for one that
/// was given no size of its own.
fn as_component(laid: &Laid, lies: &Lies, axis: usize) -> bool {
    lies.component != NO_GUID && laid.get(&lies.component).is_some_and(|component| same(component.size[axis], lies.size[axis]))
}

/// What of a layer's box one version changed by hand.
#[derive(Clone, Copy)]
struct Hand {
    size: [bool; 2],
    place: bool,
}

struct Merge<'a> {
    schema: &'a Schema,
    node_change: usize,
    decide: &'a dyn Fn(&Conflict) -> Option<Side>,
    /// The base, mine and theirs, for what only a page laid out tells. It is, when first asked.
    files: [&'a FigFile; 3],
    laid: OnceCell<[Laid; 3]>,
    /// The layer that is looked into, and the one in it that a copy changes.
    layer: Cell<u64>,
    inside: RefCell<Vec<u64>>,
    /// Conflicts nobody decided.
    open: RefCell<Vec<Conflict>>,
}

/// A message as its fields: the number of each and its value, encoded.
type Fields<'a> = Vec<(usize, &'a [u8])>;

/// A struct as its fields: the name of each and its value, encoded.
type Parts<'a, 'b> = Vec<(&'a str, &'b [u8])>;

/// What is worked out of the rest of a layer, and worked out again after a merge.
fn worked_out(name: &str) -> bool {
    name.starts_with("derived") || matches!(name, "fillGeometry" | "strokeGeometry" | "editInfo")
}

/// What is looked into when nothing in it is worth a conflict: it is all ours.
const OURS: &str = "derived";

impl<'a> Merge<'a> {
    fn new(files: [&'a FigFile; 3], decide: &'a dyn Fn(&Conflict) -> Option<Side>) -> Self {
        let doc = &files[2].doc;
        Self { schema: &doc.schema, node_change: doc.index.ids.node_change, decide, files, laid: OnceCell::new(), layer: 0.into(), inside: RefCell::default(), open: RefCell::default() }
    }

    fn laid(&self) -> Result<&[Laid; 3]> {
        if self.laid.get().is_none() {
            let [base, mine, theirs] = self.files;
            let _ = self.laid.set([laid(base)?, laid(mine)?, laid(theirs)?]);
        }
        self.laid.get().ok_or(damaged(()))
    }

    /// What mine and theirs did by hand to the box of the layer looked into.
    fn hands(&self) -> Result<[Hand; 2]> {
        let [base, mine, theirs] = self.laid()?;
        let layer = self.layer.get();
        Ok([mine, theirs].map(|laid| {
            let (Some(was), Some(now)) = (base.get(&layer), laid.get(&layer)) else { return Hand { size: [true; 2], place: true } };
            let follows = |axis: usize| as_component(base, was, axis) && as_component(laid, now, axis);
            Hand { size: [0, 1].map(|axis| !same(was.size[axis], now.size[axis]) && !now.worked_out[axis] && !follows(axis)), place: !now.placed }
        }))
    }

    /// The side that stays of something both changed, if it is decided. Else it is noted.
    fn ask(&self, what: &str, theirs: &[u8]) -> Option<Side> {
        let theirs = crate::media::sha256(theirs)[..16].to_owned();
        let conflict = Conflict { layer: self.layer.get(), inside: self.inside.borrow().clone(), what: what.to_owned(), theirs };
        let side = (self.decide)(&conflict);
        if side.is_none() {
            self.open.borrow_mut().push(conflict);
        }
        side
    }

    /// As [`Merge::ask`]; undecided it is mine for now.
    fn side(&self, what: &str, theirs: Option<&[u8]>) -> Side {
        self.ask(what, theirs.unwrap_or_default()).unwrap_or(Side::Mine)
    }

    /// A struct's fields by name, if that is what the type is.
    fn parts<'b>(&self, ty: i32, bytes: &'b [u8]) -> Result<Option<Parts<'a, 'b>>> {
        let Some(of) = usize::try_from(ty).ok().map(|ty| &self.schema.definitions[ty]).filter(|of| of.kind == DefinitionKind::Struct) else { return Ok(None) };
        let mut reader = Reader::new(bytes);
        let mut found = Vec::new();
        for field in &of.fields {
            let start = reader.position;
            reader.skip_typed(self.schema, field.ty, field.is_array).map_err(damaged)?;
            found.push((&*field.name, &bytes[start..reader.position]));
        }
        Ok(Some(found))
    }

    /// A `size` or `transform` both changed, side by side and way by way: what layout did gives way
    /// to what a hand did, and only two hands are a conflict.
    fn boxed(&self, at: usize, base: &[u8], mine: &[u8], theirs: &[u8]) -> Result<Vec<u8>> {
        let field = &self.schema.definitions[self.node_change].fields[at];
        let whole = OnceCell::new();
        let side = || *whole.get_or_init(|| self.side(&field.name, Some(theirs)));
        let [Some(was), Some(here), Some(there)] = [self.parts(field.ty, base)?, self.parts(field.ty, mine)?, self.parts(field.ty, theirs)?] else {
            return Ok(if side() == Side::Mine { mine.to_vec() } else { theirs.to_vec() });
        };
        let hands = self.hands()?;
        let mut out = Vec::with_capacity(mine.len());
        for ((&(name, was), (_, here)), (_, there)) in was.iter().zip(here).zip(there) {
            let [by_me, by_them] = hands.map(|hand| match (&*field.name, name) {
                ("size", "x") => hand.size[0],
                ("size", _) => hand.size[1],
                (_, "m02" | "m12") => hand.place,
                // No layout turns a layer.
                _ => true,
            });
            out.extend_from_slice(match (by_me, by_them) {
                _ if here == was => there,
                _ if there == was || here == there => here,
                (true, true) if side() == Side::Theirs => there,
                (false, true) => there,
                _ => here,
            });
        }
        Ok(out)
    }

    fn fields<'b>(&self, definition: usize, bytes: &'b [u8]) -> Result<Fields<'b>> {
        let mut found = Vec::new();
        let mut reader = Reader::new(bytes);
        let read = reader.message(self.schema, definition, |reader, at| {
            let start = reader.position;
            let field = &self.schema.definitions[definition].fields[at];
            reader.skip_typed(self.schema, field.ty, field.is_array)?;
            found.push((at, &bytes[start..reader.position]));
            Ok(true)
        });
        read.map_err(damaged)?;
        Ok(found)
    }

    /// One message out of three: theirs, with what mine changed of the base. `top` for a layer's own
    /// record, and `within` is the field of it that this is in.
    fn message(&self, definition: usize, base: &[u8], mine: &[u8], theirs: &[u8], top: bool, within: &str) -> Result<Vec<u8>> {
        let records = [mine, theirs];
        let [base, mine, theirs] = [self.fields(definition, base)?, self.fields(definition, mine)?, self.fields(definition, theirs)?];
        let of = |fields: &Fields<'_>, at: usize| fields.iter().find(|(known, _)| *known == at).map(|(_, value)| *value).map(<[u8]>::to_vec);
        let added = mine.iter().filter(|(at, _)| theirs.iter().all(|(known, _)| known != at));
        let mut out = Vec::new();
        for (at, _) in theirs.iter().chain(added) {
            let (was, here, there) = (of(&base, *at), of(&mine, *at), of(&theirs, *at));
            let name = self.schema.definitions[definition].fields[*at].name.as_str();
            let kept = match (&was, &here, &there) {
                _ if here == was => there,
                _ if there == was || here == there => here,
                (Some(was), Some(here), Some(there)) if top && matches!(name, "size" | "transform") => Some(self.boxed(*at, was, here, there)?),
                (_, Some(here), Some(there)) => {
                    // What is saved of a token is brought up to date once the token is settled.
                    let quiet = worked_out(within) || worked_out(name) || top && ops::same_token(self.schema, definition, name, records)?;
                    Some(self.value(definition, *at, was.as_deref(), here, there, if quiet { None } else { Some(if within.is_empty() { name } else { within }) })?)
                }
                // One changed it and the other took it away.
                _ if worked_out(name) => None,
                _ if worked_out(within) => here.or(there),
                _ => match self.side(if within.is_empty() { name } else { within }, there.as_deref()) {
                    Side::Mine => here,
                    Side::Theirs => there,
                },
            };
            if let Some(value) = kept {
                varuint(&mut out, self.schema.definitions[definition].fields[*at].id.into());
                out.extend(value);
            }
        }
        out.push(0);
        Ok(out)
    }

    /// A field both changed. Lists and messages are looked into, and anything else is a conflict
    /// about `what`, or with none is not worth one and mine stays.
    fn value(&self, definition: usize, at: usize, base: Option<&[u8]>, mine: &[u8], theirs: &[u8], what: Option<&str>) -> Result<Vec<u8>> {
        let field = &self.schema.definitions[definition].fields[at];
        let whole = || match what.map(|what| self.side(what, Some(theirs))) {
            Some(Side::Theirs) => theirs.to_vec(),
            _ => mine.to_vec(),
        };
        let below = what.unwrap_or(OURS);
        let Some(inner) = usize::try_from(field.ty).ok().filter(|&inner| self.schema.definitions[inner].kind == DefinitionKind::Message) else { return Ok(whole()) };
        if !field.is_array {
            return self.message(inner, base.unwrap_or(&[0]), mine, theirs, false, below);
        }
        let read = |list: Option<&[u8]>| list.map_or_else(|| Ok(Vec::new()), |list| items(self.schema, inner, list));
        let lists = [read(base)?, read(Some(mine))?, read(Some(theirs))?];
        let Some([base, mine_items, theirs]) = self.keyed(inner, lists)? else { return Ok(whole()) };
        let of = |list: &[(Vec<u8>, Vec<u8>)], key: &[u8]| list.iter().find(|(known, _)| known == key).map(|(_, item)| item.clone());
        let added = mine_items.iter().filter(|(key, _)| of(&theirs, key).is_none());
        let mut out = Vec::new();
        // What a copy changes of the layers in it is told layer by layer, each by its own fields.
        let copied = what.is_some() && self.schema.field(Some(inner), "guidPath").is_some();
        for (key, item) in theirs.iter().chain(added) {
            let (was, here, there) = (of(&base, key), of(&mine_items, key), of(&theirs, key));
            if copied {
                self.inside.replace(self.path(inner, item)?);
            }
            let within = if copied { "" } else { below };
            out.extend(match (here, there) {
                (here, there) if here == was => there,
                (here, there) if there == was || here == there => here,
                (Some(here), Some(there)) => Some(self.message(inner, was.as_deref().unwrap_or(&[0]), &here, &there, false, within)?),
                (here, there) if what.is_none() => here.or(there),
                (here, there) => match self.side(below, there.as_deref()) {
                    Side::Mine => here,
                    Side::Theirs => there,
                },
            });
        }
        if copied {
            self.inside.take();
        }
        Ok(list_of(&out))
    }

    /// What leads to the layer an override is about.
    fn path(&self, definition: usize, item: &[u8]) -> Result<Vec<u64>> {
        let Some(range) = field(self.schema, definition, item, "guidPath")? else { return Ok(Vec::new()) };
        let path = self.schema.definition("GUIDPath").ok_or(damaged(()))?;
        let Some(guids) = field(self.schema, path, &item[range.clone()], "guids")? else { return Ok(Vec::new()) };
        let guid = self.schema.definition("GUID").ok_or(damaged(()))?;
        let found = items(self.schema, guid, &item[range][guids])?.iter().map(|one| self.guid(guid, one, &[])).collect::<Result<Vec<_>>>()?;
        Ok(found.into_iter().flatten().collect())
    }

    /// Lists with the key of each item, if the items have one and no two the same.
    #[allow(clippy::type_complexity)]
    fn keyed(&self, definition: usize, lists: [Vec<Vec<u8>>; 3]) -> Result<Option<[Vec<(Vec<u8>, Vec<u8>)>; 3]>> {
        let known = |names: &&&[&str]| names.iter().all(|name| self.schema.field(Some(definition), name).is_some());
        let Some(names) = KEYS.iter().find(known) else { return Ok(None) };
        let mut out = [Vec::new(), Vec::new(), Vec::new()];
        for (list, out) in lists.into_iter().zip(&mut out) {
            let mut met = HashSet::new();
            for item in list {
                let mut key = Vec::new();
                for name in *names {
                    key.extend(field(self.schema, definition, &item, name)?.map_or(&[][..], |range| &item[range]));
                    key.push(0xff);
                }
                if !met.insert(key.clone()) {
                    return Ok(None);
                }
                out.push((key, item));
            }
        }
        Ok(Some(out))
    }

    /// Whether one version made something else of the layer looked into. Where layout put it, or how
    /// large it made it, is not its doing.
    fn says_other(&self, was: &[u8], now: &[u8], whose: Side) -> Result<bool> {
        let (was, now) = (self.fields(self.node_change, was)?, self.fields(self.node_change, now)?);
        let name = |at: usize| self.schema.definitions[self.node_change].fields[at].name.as_str();
        let differ: HashSet<&str> = [(&was, &now), (&now, &was)].into_iter().flat_map(|(a, b)| a.iter().filter(|field| !b.contains(field))).map(|(at, _)| name(*at)).filter(|name| !worked_out(name)).collect();
        if differ.iter().any(|name| !matches!(*name, "size" | "transform")) {
            return Ok(true);
        }
        if differ.is_empty() {
            return Ok(false);
        }
        let [mine, theirs] = self.hands()?;
        let hand = if whose == Side::Mine { mine } else { theirs };
        Ok(differ.contains("size") && hand.size != [false; 2] || differ.contains("transform") && hand.place)
    }

    /// A copy both changed, as long as its component ended up on the sides where it was so in both.
    fn as_its_component(&self, guid: u64, made: &HashMap<u64, Cow<'_, [u8]>>) -> Result<Option<Vec<u8>>> {
        // Nobody asked for it, so no size was changed by both.
        let Some([base, mine, theirs]) = self.laid.get() else { return Ok(None) };
        let (Some(was), Some(here), Some(there)) = (base.get(&guid), mine.get(&guid), theirs.get(&guid)) else { return Ok(None) };
        if here.component != there.component {
            return Ok(None);
        }
        let follows = [0, 1].map(|axis| !here.worked_out[axis] && !there.worked_out[axis] && as_component(base, was, axis) && as_component(mine, here, axis) && as_component(theirs, there, axis));
        let (Some(own), Some(component)) = (made.get(&guid), made.get(&here.component)) else { return Ok(None) };
        let Some(at) = self.schema.field(Some(self.node_change), "size").filter(|_| follows != [false; 2]) else { return Ok(None) };
        let ty = self.schema.definitions[self.node_change].fields[at].ty;
        let (Some(mine), Some(its)) = (field(self.schema, self.node_change, own, "size")?, field(self.schema, self.node_change, component, "size")?) else { return Ok(None) };
        let (Some(mine), Some(its)) = (self.parts(ty, &own[mine])?, self.parts(ty, &component[its])?) else { return Ok(None) };
        let size: Vec<u8> = mine.iter().zip(its).zip(follows).flat_map(|(((_, own), (_, its)), follows)| if follows { its } else { own }).copied().collect();
        let put = crate::kiwi::patch(self.schema, self.node_change, own, &[("size", Some(crate::kiwi::Val::Raw(size)))])?;
        Ok((*put != **own).then_some(put))
    }

    fn guid(&self, definition: usize, bytes: &[u8], path: &[&str]) -> Result<Option<u64>> {
        let [name, rest @ ..] = path else {
            let mut reader = Reader::new(bytes);
            let (session, local) = (reader.varuint().map_err(damaged)?, reader.varuint().map_err(damaged)?);
            return Ok(Some(u64::from(session) << 32 | u64::from(local)));
        };
        let Some(range) = field_of(self.schema, definition, bytes, name)? else { return Ok(None) };
        let inner = self.schema.field(Some(definition), name).map_or(-1, |at| self.schema.definitions[definition].fields[at].ty);
        self.guid(usize::try_from(inner).unwrap_or_default(), &bytes[range], rest)
    }

    fn parent(&self, record: &[u8]) -> Result<Option<u64>> {
        self.guid(self.node_change, record, &["parentIndex", "guid"])
    }

    /// What a record needs to be there: what it is in, and the components it shows, its own and
    /// those swapped in inside it.
    fn needs(&self, record: &[u8]) -> Result<Vec<u64>> {
        let mut found: Vec<u64> = self.parent(record)?.into_iter().collect();
        for name in ["symbolData", "componentPropAssignments", "componentPropDefs"] {
            if let (Some(at), Some(range)) = (self.schema.field(Some(self.node_change), name), field(self.schema, self.node_change, record, name)?) {
                self.shown(self.node_change, at, &record[range], &mut found)?;
            }
        }
        Ok(found)
    }

    /// The components a field's value names, however deep.
    fn shown(&self, definition: usize, at: usize, value: &[u8], found: &mut Vec<u64>) -> Result<()> {
        let field = &self.schema.definitions[definition].fields[at];
        if !field.is_array && matches!(field.name.as_str(), "symbolID" | "overriddenSymbolID" | "guidValue") {
            found.extend(self.guid(0, value, &[])?);
            return Ok(());
        }
        let Some(inner) = usize::try_from(field.ty).ok().filter(|&inner| self.schema.definitions[inner].kind == DefinitionKind::Message && !field.name.starts_with("derived")) else { return Ok(()) };
        let each = if field.is_array { items(self.schema, inner, value)? } else { vec![value.to_vec()] };
        for item in &each {
            for (at, value) in self.fields(inner, item)? {
                self.shown(inner, at, value, found)?;
            }
        }
        Ok(())
    }
}

/// Where a field's value lies, in a message or in a struct, whose fields are all there in order.
fn field_of(schema: &Schema, definition: usize, bytes: &[u8], name: &str) -> Result<Option<std::ops::Range<usize>>> {
    if schema.definitions[definition].kind == DefinitionKind::Message {
        return field(schema, definition, bytes, name);
    }
    let mut reader = Reader::new(bytes);
    for field in &schema.definitions[definition].fields {
        let start = reader.position;
        reader.skip_typed(schema, field.ty, field.is_array).map_err(damaged)?;
        if field.name == name {
            return Ok(Some(start..reader.position));
        }
    }
    Ok(None)
}

/// A layer that ended up inside itself, put back where theirs has it.
fn untied(work: &Merge<'_>, made: &HashMap<u64, Cow<'_, [u8]>>, there: &Records<'_>, guid: u64) -> Result<Option<Vec<u8>>> {
    let (mut at, mut steps) = (guid, 0);
    while let Some(above) = made.get(&at).map(|record| work.parent(record)).transpose()?.flatten() {
        (at, steps) = (above, steps + 1);
        if at == guid || steps > made.len() {
            break;
        }
    }
    let (true, Some(there)) = (at == guid && steps > 0, there.get(&guid)) else { return Ok(None) };
    let Some(range) = field(work.schema, work.node_change, there, "parentIndex")? else { return Ok(None) };
    let place = crate::kiwi::Val::Raw(there[range].to_vec());
    let put = crate::kiwi::patch(work.schema, work.node_change, &made[&guid], &[("parentIndex", Some(place))])?;
    Ok((*put != *made[&guid]).then_some(put))
}

/// What a layer that went away was in, if that went away too.
fn above(work: &Merge<'_>, gone: &HashMap<u64, &[u8]>, guid: u64) -> Result<Option<u64>> {
    Ok(gone.get(&guid).map(|record| work.parent(record)).transpose()?.flatten().filter(|above| gone.contains_key(above)))
}

/// Sees to layers of one side that are in, or show, what the other removed: a conflict about what
/// was removed. If it is to stay removed, those layers are as they are for who removed it.
fn needed<'a>(work: &Merge<'_>, made: &mut HashMap<u64, Cow<'a, [u8]>>, gone: &HashMap<u64, &'a [u8]>, [here, there]: [&Records<'a>; 2], wanted: &mut Vec<u64>, changed: &mut Vec<u64>) -> Result<()> {
    let root = |mut guid: u64| -> Result<u64> {
        while let Some(above) = above(work, gone, guid)? {
            guid = above;
        }
        Ok(guid)
    };
    let mut coming: HashSet<u64> = wanted.iter().map(|&guid| root(guid)).collect::<Result<_>>()?;
    // New layers that go with what they were in, and whether it was removed here.
    let mut dropped: HashMap<u64, bool> = HashMap::new();
    let mut reverted: HashSet<u64> = HashSet::new();
    loop {
        // By what is missing, those that need it.
        let mut users: BTreeMap<u64, Vec<(u64, u64)>> = BTreeMap::new();
        for (&guid, record) in made.iter() {
            for need in work.needs(record)? {
                if gone.contains_key(&need) {
                    users.entry(root(need)?).or_default().push((guid, need));
                } else if dropped.contains_key(&need) {
                    users.entry(need).or_default().push((guid, need));
                }
            }
        }
        users.retain(|root, _| !coming.contains(root));
        if users.is_empty() {
            return Ok(());
        }
        for (root, mut by) in users {
            by.sort_unstable();
            let removed_here = match dropped.get(&root) {
                Some(&here) => here,
                None => {
                    let removed_here = !here.contains_key(&root);
                    work.layer.set(root);
                    // Whoever decides has seen these layers, and is asked again if there are others.
                    let seen: Vec<u8> = by.iter().filter_map(|(guid, _)| made.get(guid)).flat_map(|record| record.iter().copied()).collect();
                    let (what, gone_for_good) = if removed_here { (Conflict::REMOVED_HERE, Side::Mine) } else { (Conflict::REMOVED_THERE, Side::Theirs) };
                    if work.ask(what, if removed_here { &seen } else { &[] }) != Some(gone_for_good) {
                        coming.insert(root);
                        wanted.extend(by.iter().map(|(_, need)| need));
                        continue;
                    }
                    removed_here
                }
            };
            for (guid, _) in by {
                if !reverted.insert(guid) {
                    return Err(Error::Edit("the two versions moved the same layers in and out of what the other removed: pull the one online into a new file, and bring over what is missing with dup or edit".into()));
                }
                match (if removed_here { here } else { there }).get(&guid) {
                    Some(&record) => {
                        made.insert(guid, record.into());
                        changed.push(guid);
                    }
                    None => {
                        made.remove(&guid);
                        dropped.insert(guid, removed_here);
                    }
                }
            }
        }
    }
}

/// One version of something: its layer, what it is called and whether it is seen.
type Version = (u64, String, bool);

/// The versions of each thing that has some, by the layer they are in and their title.
fn versions(file: &FigFile) -> Result<BTreeMap<(u64, String), Vec<Version>>> {
    let mut found: BTreeMap<_, Vec<Version>> = BTreeMap::new();
    let (records, message) = (&file.doc.index.records, &file.doc.message);
    for record in records {
        // Few layers have the mark, and to decode one takes long.
        if !message[record.span.range()].windows(KEY.len()).any(|bytes| bytes == KEY.as_bytes()) {
            continue;
        }
        let layer: NodeChange = kiwi::from_message(&file.doc.schema, message, record.span.range().start, file.doc.index.ids.node_change).map_err(damaged)?;
        if let Some(mark) = page::kept(&layer, KEY).and_then(Mark::read) {
            found.entry((record.parent, mark.title)).or_default().push((record.guid, mark.option, layer.visible() != Some(false)));
        }
    }
    Ok(found)
}

/// Which version of each thing shows after the merge. To show another hides one layer and shows
/// a second, so two who each chose their own changed no property in common, and both would be seen.
fn chosen(work: &Merge<'_>) -> Result<Vec<((u64, String), u64)>> {
    let [base, mine, theirs] = work.files;
    let [was, here, there] = [versions(base)?, versions(mine)?, versions(theirs)?];
    let shown = |versions: &[Version]| versions.iter().find(|version| version.2).map(|(guid, option, _)| (*guid, option.clone()));
    let mut chosen = Vec::new();
    for (group, mine) in here {
        let Some(theirs) = there.get(&group) else { continue };
        let (Some(my), Some(their)) = (shown(&mine), shown(theirs)) else { continue };
        // What had no versions yet showed itself.
        let first = || mine.iter().map(|version| version.0).find(|guid| base.doc.index.find(*guid).is_some());
        let before = was.get(&group).and_then(|versions| shown(versions)).map(|(guid, _)| guid).or_else(first);
        let stays = if my.0 == their.0 || before == Some(my.0) {
            their.0
        } else if before == Some(their.0) {
            my.0
        } else {
            let both = mine.iter().map(|version| version.0).find(|guid| theirs.iter().any(|version| version.0 == *guid));
            work.layer.set(both.unwrap_or(my.0));
            let what = format!("{}: \"{}\" here, \"{}\" there", Conflict::SHOWN, my.1, their.1);
            if work.side(&what, Some(&their.0.to_le_bytes())) == Side::Mine { my.0 } else { their.0 }
        };
        chosen.push((group, stays));
    }
    Ok(chosen)
}

/// For who works live, where nobody stops to decide: the one who comes later wins, and what one
/// removed and the other changed stays.
pub fn later_wins(conflict: &Conflict) -> Option<Side> {
    Some(if conflict.what == Conflict::REMOVED_HERE { Side::Theirs } else { Side::Mine })
}

/// Brings what `mine` changed since `base` into `theirs`, which was made of `base` too. It is laid
/// out again where it has to be, and not saved. `decide` says which side of a conflict stays: if it
/// leaves any open those are returned, and `theirs` is as it was.
pub fn merge(base: &FigFile, mine: &FigFile, theirs: &mut FigFile, decide: &dyn Fn(&Conflict) -> Option<Side>) -> Result<Vec<Conflict>> {
    let apart = || Error::Edit("the two versions are of different formats, as when another program saved one of them: pull the one online into a new file, and bring over what is missing with dup or edit".into());
    if !mine.is_like(theirs) || !base.is_like(theirs) {
        return Err(apart());
    }
    // What surrounds the layers, which holds drawn paths, is taken whole from who changed it.
    let [was, here, there] = [base.around()?, mine.around()?, theirs.around()?];
    let carrier = match () {
        () if here == was || here == there => there,
        () if there == was => here,
        () => return Err(apart()),
    };
    let tokens = [ops::Noted::of(mine)?, ops::Noted::of(theirs)?];
    let work = Merge::new([base, mine, theirs], decide);
    let ((_, was), (my_order, here), (order, there)) = (records(base), records(mine), records(theirs));

    let mut made: HashMap<u64, Cow<'_, [u8]>> = HashMap::with_capacity(there.len());
    // Records one of the two removed, as the other has them, and those of them the other changed.
    let mut gone: HashMap<u64, &[u8]> = HashMap::new();
    let mut wanted: Vec<u64> = Vec::new();
    let mut changed: Vec<u64> = Vec::new();
    // Those whose removal was decided, though the other changed them.
    let mut refused: HashSet<u64> = HashSet::new();
    for (&guid, &there) in &there {
        let (was, here) = (was.get(&guid).copied(), here.get(&guid).copied());
        work.layer.set(guid);
        let record = match (was, here) {
            (Some(was), None) => {
                gone.insert(guid, there);
                if there != was && work.says_other(was, there, Side::Theirs)? {
                    match work.ask(Conflict::REMOVED_HERE, there) {
                        Some(Side::Mine) => _ = refused.insert(guid),
                        _ => wanted.push(guid),
                    }
                }
                continue;
            }
            (_, Some(here)) if Some(here) == was || here == there => there.into(),
            (Some(was), Some(here)) => {
                changed.push(guid);
                if there == was {
                    here.into()
                } else {
                    work.message(work.node_change, was, here, there, true, "")?.into()
                }
            }
            (None, None) => there.into(),
            // Files that go online number their new layers each in a range of its own, so it is one
            // layer: it went up from here, and the answer that said so was lost.
            (None, Some(here)) => {
                changed.push(guid);
                work.message(work.node_change, &[0], here, there, false, OURS)?.into()
            }
        };
        made.insert(guid, record);
    }
    for (&guid, &here) in here.iter().filter(|(guid, _)| !there.contains_key(guid)) {
        match was.get(&guid) {
            None => {
                changed.push(guid);
                made.insert(guid, here.into());
            }
            Some(&was) => {
                gone.insert(guid, here);
                work.layer.set(guid);
                if here != was && work.says_other(was, here, Side::Mine)? {
                    match work.ask(Conflict::REMOVED_THERE, &[]) {
                        Some(Side::Theirs) => _ = refused.insert(guid),
                        _ => wanted.push(guid),
                    }
                }
            }
        }
    }
    needed(&work, &mut made, &gone, [&here, &there], &mut wanted, &mut changed)?;
    let chosen = chosen(&work)?;
    let mut open = work.open.take();
    if !open.is_empty() {
        let mut met = HashSet::new();
        open.retain(|conflict| met.insert(conflict.clone()));
        open.sort_by(|a, b| (a.layer, &a.inside, &a.what).cmp(&(b.layer, &b.inside, &b.what)));
        return Ok(open);
    }
    // What stays needs what it is in and the component it shows, and each of those comes back
    // with all that went away with it.
    let mut looked: HashSet<u64> = HashSet::new();
    let mut next: Vec<u64> = made.keys().copied().collect();
    let mut inside: HashMap<u64, Vec<u64>> = HashMap::new();
    for (&guid, record) in &gone {
        if let Some(parent) = work.parent(record)? {
            inside.entry(parent).or_default().push(guid);
        }
    }
    loop {
        // Each may have put a layer in one the other put in it: theirs was there first.
        if next.is_empty() && wanted.is_empty() {
            for &guid in &changed {
                if let Some(put) = untied(&work, &made, &there, guid)? {
                    made.insert(guid, put.into());
                    looked.remove(&guid);
                    next.push(guid);
                }
            }
            if next.is_empty() {
                break;
            }
        }
        while let Some(guid) = next.pop() {
            if looked.insert(guid)
                && let Some(record) = made.get(&guid)
            {
                wanted.extend(work.needs(record)?.into_iter().filter(|need| gone.contains_key(need)));
            }
        }
        let Some(mut root) = wanted.pop() else { continue };
        refused.remove(&root);
        while let Some(above) = above(&work, &gone, root)? {
            root = above;
            refused.remove(&root);
        }
        let mut back = vec![root];
        while let Some(guid) = back.pop() {
            if refused.contains(&guid) {
                continue;
            }
            if let Some(record) = gone.remove(&guid) {
                made.insert(guid, record.into());
                changed.push(guid);
                next.push(guid);
                back.extend(inside.get(&guid).into_iter().flatten());
            }
        }
    }
    changed.retain(|guid| made.contains_key(guid));
    for &guid in &changed {
        if let Some(put) = work.as_its_component(guid, &made)? {
            made.insert(guid, put.into());
        }
    }
    let mut met = HashSet::new();
    let order: Vec<u64> = order.into_iter().chain(my_order).filter(|guid| made.contains_key(guid) && met.insert(*guid)).collect();
    let (before, after) = carrier;
    let mut message = before;
    varuint(&mut message, order.len() as u64);
    order.iter().for_each(|guid| message.extend_from_slice(&made[guid]));
    message.extend_from_slice(&after);
    theirs.replace_message(message)?;
    for (name, bytes) in mine.media() {
        theirs.keep(name, &bytes);
    }

    let mut edit = Edit::new(theirs);
    if let Some((component, _)) = edit.knots().into_iter().next() {
        return Err(Error::Edit(format!("together the two versions would leave component {} inside itself: pull the one online into a new file, and bring over what is missing with dup or edit", open_pencil_fig::index::guid_string(component))));
    }
    if !chosen.is_empty() {
        let together = versions(edit.file)?;
        for (group, stays) in chosen {
            let all = together.get(&group).map(Vec::as_slice).unwrap_or_default();
            // One that is not there any more leaves it to what the rest say.
            if all.iter().any(|version| version.0 == stays) {
                for &(guid, _, seen) in all.iter().filter(|version| version.2 != (version.0 == stays)) {
                    edit.set(&guid.into(), vec![("visible", Some(Val::Bool(!seen)))]);
                    edit.touch(guid);
                }
            }
        }
    }
    changed.into_iter().for_each(|guid| edit.touch(guid));
    edit.commit()?;
    ops::catch_up(&mut edit, &tokens)?;
    Ok(Vec::new())
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;
    use crate::edit::run;
    use crate::page;

    struct Three {
        folder: PathBuf,
        base: FigFile,
    }

    impl Three {
        fn new(name: &str, script: &str) -> Self {
            let folder = std::env::temp_dir().join(format!("fastpencil-merge-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&folder);
            std::fs::create_dir_all(&folder).unwrap();
            let path = folder.join("base.fig");
            FigFile::create(&path).unwrap();
            let mut base = FigFile::open(&path).unwrap();
            run(&mut base, script).unwrap();
            base.save(&path).unwrap();
            Self { folder, base: FigFile::open(&path).unwrap() }
        }

        /// The base with a script run on it, whose new layers have numbers of their own.
        fn with(&self, session: u32, script: &str) -> FigFile {
            let mut file = FigFile::open(&self.folder.join("base.fig")).unwrap();
            file.session = Some(session);
            run(&mut file, script).unwrap();
            file
        }

        fn merged(&self, mine: &str, theirs: &str) -> FigFile {
            let (mine, mut theirs) = (self.with(1001, mine), self.with(1002, theirs));
            assert_eq!(merge(&self.base, &mine, &mut theirs, &later_wins).unwrap(), []);
            let to = self.folder.join("made.fig");
            theirs.save(&to).unwrap();
            FigFile::open(&to).unwrap()
        }
    }

    impl Drop for Three {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }

    /// The layers as a tree of names, with the box, fill and letters of each.
    fn told(file: &FigFile) -> String {
        let page = page::build(file, &page::variables(file), 0).unwrap();
        let line = |node: &page::Node| {
            let color = node.color().map(crate::ascii::hex).unwrap_or_default();
            let text = node.text.as_ref().map(|text| format!(" \"{}\"", text.chars)).unwrap_or_default();
            format!("{}{} {},{} {}x{} {color}{text}\n", "  ".repeat(node.depth.into()), node.name, node.x(), node.y(), node.w, node.h)
        };
        page.nodes.iter().map(line).collect()
    }

    const CARD: &str = "new frame \"Card\" in \"Page 1\" x=0 y=0 w=200 layout=column gap=10 padding=10 fill=#FFFFFF\nnew text \"Title\" in @1 text=\"One\" fontSize=20\nnew rect \"Dot\" in @1 w=20 h=20 fill=#FF0000";

    #[test]
    fn each_keeps_what_it_changed() {
        let three = Three::new("both", CARD);
        let made = told(&three.merged("set Card fill=#000000 x=40\nnew rect \"Mine\" in Card w=30 h=30 fill=#00FF00", "set Card radius=8\nset Title text=\"Two\"\nset Dot fill=#0000FF\nnew rect \"Theirs\" in Card w=40 h=40 fill=#FFFF00"));
        for said in ["Card 40,0 200x", "#000000", "\"Two\"", "Dot", "#0000ff", "Mine", "Theirs"] {
            assert!(made.contains(said), "{said} in\n{made}");
        }
        // The column took both new layers, one under the other.
        let y = |name: &str| made.lines().find(|line| line.trim().starts_with(name)).unwrap().split([' ', ',']).filter_map(|part| part.parse::<f32>().ok()).nth(1).unwrap();
        assert!((y("Mine") - y("Theirs")).abs() >= 30.0, "{made}");
    }

    #[test]
    fn of_the_same_property_the_last_one_stays() {
        let three = Three::new("same", CARD);
        assert!(told(&three.merged("set Dot fill=#111111", "set Dot fill=#222222 w=50")).contains("50x20 #111111"));
    }

    /// The conflicts between two scripts, as the name of the layer and what it is about.
    fn conflicts(three: &Three, mine: &str, theirs: &str) -> Vec<(String, String)> {
        let (mine, mut theirs) = (three.with(1001, mine), three.with(1002, theirs));
        let before = theirs.doc.message.clone();
        let open = merge(&three.base, &mine, &mut theirs, &|_| None).unwrap();
        assert!(open.is_empty() || theirs.doc.message == before, "left as it was");
        let page = page::build(&three.base, &page::variables(&three.base), 0).unwrap();
        let name = |guid: u64| page.nodes.iter().find(|node| node.id() == open_pencil_fig::index::guid_string(guid)).map(|node| node.name.to_string()).unwrap_or_default();
        open.into_iter().map(|conflict| (name(conflict.layer), conflict.what)).collect()
    }

    #[test]
    fn only_what_both_changed_is_a_conflict() {
        let three = Three::new("conflicts", &format!("{CARD}\nnew frame \"Free\" in \"Page 1\" x=400 w=50 h=50\nnew rect \"In\" in Free w=9 h=9"));
        let of = |mine: &str, theirs: &str| conflicts(&three, mine, theirs).into_iter().map(|(name, what)| format!("{name} {what}")).collect::<Vec<_>>();
        assert_eq!(of("set Dot fill=#111111", "set Dot fill=#222222"), ["Dot fillPaints"]);
        assert_eq!(of("set Title text=\"Mine\"", "set Title text=\"Theirs, longer\""), ["Title textData"]);
        assert_eq!(of("set Free x=1", "set Free x=2"), ["Free transform"]);
        assert_eq!(of("set In w=1", "set In w=2"), ["In size"]);
        assert_eq!(of("rm Dot", "set Dot fill=#222222"), [format!("Dot {}", Conflict::REMOVED_HERE)]);
        assert_eq!(of("set Dot fill=#222222", "rm Dot"), [format!("Dot {}", Conflict::REMOVED_THERE)]);
        // The same change, other properties, other layers, and what layout did: no conflict.
        for (mine, theirs) in [
            ("set Dot fill=#111111", "set Dot fill=#111111"),
            ("set Dot fill=#111111", "set Dot opacity=0.5"),
            ("set Title text=\"Mine\"", "set Title fontSize=40"),
            ("set Title fontSize=40", "set Dot h=70"),
            ("new rect \"A\" in Card w=9 h=9", "new rect \"B\" in Card w=9 h=30"),
            ("rm Dot", "set Title text=\"Two\""),
            ("rm Card", "rm Card"),
        ] {
            assert_eq!(of(mine, theirs), [""; 0], "{mine} and {theirs}");
        }
    }

    /// What a hand gave a layer is never dropped unsaid, whatever layout does around it.
    #[test]
    fn a_size_or_place_given_by_hand_is_a_conflict_under_auto_layout_too() {
        let three = Three::new("hands", &format!("{CARD}\nnew frame \"Free\" in \"Page 1\" x=400 w=50 h=50\nnew rect \"R\" in \"Page 1\" x=600 w=9 h=9"));
        let of = |mine: &str, theirs: &str| conflicts(&three, mine, theirs).into_iter().map(|(name, what)| format!("{name} {what}")).collect::<Vec<_>>();
        assert_eq!(of("set Card w=300", "set Card w=400"), ["Card size"]);
        assert_eq!(of("set Dot w=50 h=50", "set Dot w=90 h=90"), ["Dot size"]);
        assert_eq!(of("set Title w=200", "set Title w=300"), ["Title size"]);
        assert_eq!(of("rm R", "set R x=200 w=90"), [format!("R {}", Conflict::REMOVED_HERE)]);
        assert_eq!(of("set R x=200", "rm R"), [format!("R {}", Conflict::REMOVED_THERE)]);
        assert_eq!(of("rm Card", "new rect \"New\" in Card w=5 h=5"), [format!("Card {}", Conflict::REMOVED_HERE)]);
        assert_eq!(of("mv R in Free", "rm Free"), [format!("Free {}", Conflict::REMOVED_THERE)]);
        for (mine, theirs) in [("set Dot w=50", "set Dot h=90"), ("set R x=1", "set R y=2"), ("rm Dot", "set Title fontSize=50"), ("set Card w=300", "set Title fontSize=50")] {
            assert_eq!(of(mine, theirs), [""; 0], "{mine} and {theirs}");
        }
        let made = told(&three.merged("set Dot w=50\nset R x=1", "set Dot h=90\nset R y=2"));
        assert!(made.contains("50x90") && made.contains("R 1,2 "), "{made}");
    }

    #[test]
    fn a_component_two_work_on_makes_no_conflict_in_its_copies() {
        let three = Three::new("copies", &format!("{CARD}\ncomponent Card\nuse Card in \"Page 1\" x=400 name=\"Copy\"\nuse Card in \"Page 1\" x=800 name=\"Own\"\nset Own w=250"));
        for (mine, theirs) in [
            ("set Card layout=row", "new rect \"R\" in Card w=30 h=30"),
            ("set Card/Title fontSize=30", "set Copy w=333"),
            ("new rect \"A\" in Card w=9 h=9", "new rect \"B\" in Card w=9 h=30"),
            ("set Card w=300", "set Title fontSize=30"),
        ] {
            assert_eq!(conflicts(&three, mine, theirs), [], "{mine} and {theirs}");
        }
        assert_eq!(conflicts(&three, "set Card w=300", "set Card w=350"), [("Card".to_owned(), "size".to_owned())]);
        for (side, w) in [(Side::Mine, 300.0), (Side::Theirs, 350.0)] {
            let (mine, mut theirs) = (three.with(1001, "set Card w=300"), three.with(1002, "set Card w=350"));
            merge(&three.base, &mine, &mut theirs, &|_| Some(side)).unwrap();
            let page = page::build(&theirs, &page::variables(&theirs), 0).unwrap();
            let width = |name: &str| page.nodes.iter().find(|node| node.name == name).unwrap().w;
            assert_eq!([width("Card"), width("Copy"), width("Own")], [w, w, 250.0]);
        }
    }

    #[test]
    fn conflicts_in_a_copy_are_each_about_a_layer_in_it() {
        let three = Three::new("inside", &format!("{CARD}\ncomponent Card\nuse Card in \"Page 1\" x=400 name=\"Copy\""));
        let (mine, mut theirs) = (three.with(1001, "set Copy/Title text=\"A\"\nset Copy/Dot fill=#111111"), three.with(1002, "set Copy/Title text=\"B\"\nset Copy/Dot fill=#222222"));
        let open = merge(&three.base, &mine, &mut theirs, &|_| None).unwrap();
        assert_eq!(open.iter().map(|conflict| (conflict.inside.len(), &*conflict.what)).collect::<Vec<_>>(), [(1, "textData"), (1, "fillPaints")]);
        let title = open[0].inside.clone();
        assert_eq!(merge(&three.base, &mine, &mut theirs, &|conflict| Some(if conflict.inside == title { Side::Mine } else { Side::Theirs })).unwrap(), []);
        let made = told(&theirs);
        assert!(made.contains("\"A\"") && made.contains("#222222"), "{made}");
    }

    #[test]
    fn a_token_both_changed_is_one_conflict_and_its_layers_follow() {
        let three = Three::new("token", &format!("{CARD}\ntoken \"Ink\" #111111\nset Card fill=$Ink\nset Dot fill=$Ink\ntoken \"Gap\" 10\nset Card gap=$Gap"));
        let (mine, theirs) = ("token \"Ink\" #222222\ntoken \"Gap\" 20", "token \"Ink\" #333333\ntoken \"Gap\" 30");
        assert_eq!(conflicts(&three, mine, theirs).len(), 2);
        for (side, color) in [(Side::Mine, "#222222"), (Side::Theirs, "#333333")] {
            let (mine, mut theirs) = (three.with(1001, mine), three.with(1002, &format!("{theirs}\nnew rect \"New\" in Card w=5 h=5 fill=$Ink")));
            merge(&three.base, &mine, &mut theirs, &|_| Some(side)).unwrap();
            assert_eq!(told(&theirs).matches(color).count(), 3, "{}", told(&theirs));
            assert_eq!(ops::out_of_date(&theirs, &page::variables(&theirs)).unwrap(), [""; 0]);
        }
    }

    #[test]
    fn what_is_decided_to_go_goes_with_what_the_other_put_in_it() {
        let three = Three::new("goes", &format!("{CARD}\nnew rect \"Loose\" in \"Page 1\" x=500 w=9 h=9"));
        let (mine, mut theirs) = (three.with(1001, "rm Card"), three.with(1002, "new frame \"New\" in Card w=5 h=5\nnew rect \"Deep\" in New w=2 h=2\nmv Loose in Card"));
        assert_eq!(merge(&three.base, &mine, &mut theirs, &|_| Some(Side::Mine)).unwrap(), []);
        // What was there before is where it was for who removed the rest.
        let made = told(&theirs);
        assert!(made.starts_with("Loose 500,0") && made.lines().count() == 1, "{made}");
    }

    /// Which versions are seen after a merge where the later one wins.
    fn seen(three: &Three, mine: &str, theirs: &str) -> Vec<String> {
        let file = three.merged(mine, theirs);
        let all = versions(&file).unwrap().into_values().flatten().filter(|version| version.2);
        all.map(|version| version.1).collect()
    }

    #[test]
    fn two_who_show_other_versions_leave_one_seen() {
        let three = Three::new("versions", &format!("{CARD}; vary Dot A; vary Dot B; pick Dot Now"));
        assert_eq!(seen(&three, "pick Dot A", "pick Dot B"), ["A"]);
        assert_eq!(seen(&three, "pick Dot A", "set Title text=Two"), ["A"]);
        assert_eq!(seen(&three, "set Title text=Two", "pick Dot B"), ["B"]);
        assert_eq!(seen(&three, "pick Dot A", "vary Dot C"), ["A"]);
        let open = conflicts(&three, "pick Dot A", "pick Dot B");
        assert_eq!(open, [("Dot".to_owned(), format!("{}: \"A\" here, \"B\" there", Conflict::SHOWN))]);
        // Of what had none yet too.
        let three = Three::new("versions-new", CARD);
        assert_eq!(seen(&three, "vary Dot X", "vary Dot Y"), ["X"]);
        assert_eq!(conflicts(&three, "vary Dot X", "vary Dot Y").len(), 1);
    }

    #[test]
    fn a_conflict_ends_as_decided() {
        let three = Three::new("decided", CARD);
        for (side, dot, title) in [(Side::Mine, "#111111", "Mine"), (Side::Theirs, "#222222", "Theirs")] {
            let (mine, mut theirs) = (three.with(1001, "set Dot fill=#111111 opacity=0.5\nset Title text=\"Mine\""), three.with(1002, "set Dot fill=#222222\nset Title text=\"Theirs\"\nset Card radius=9"));
            assert_eq!(merge(&three.base, &mine, &mut theirs, &|_| Some(side)).unwrap(), []);
            let made = told(&theirs);
            assert!(made.contains(dot) && made.contains(title), "{side:?} {made}");
        }
        for (side, stays) in [(Side::Mine, false), (Side::Theirs, true)] {
            let (mine, mut theirs) = (three.with(1001, "rm Dot"), three.with(1002, "set Dot fill=#222222"));
            merge(&three.base, &mine, &mut theirs, &|_| Some(side)).unwrap();
            assert_eq!(told(&theirs).contains("Dot"), stays, "{side:?}");
        }
    }

    #[test]
    fn what_one_removed_and_the_other_changed_stays_whole() {
        let three = Three::new("gone", CARD);
        for (mine, theirs) in [("rm Card", "set Title text=\"Kept\""), ("set Title text=\"Kept\"", "rm Card"), ("rm Card", "new rect \"Kept\" in Card w=5 h=5")] {
            let made = told(&three.merged(mine, theirs));
            assert!(made.contains("Card") && made.contains("Dot") && made.contains("Kept"), "{made}");
        }
        assert_eq!(told(&three.merged("rm Dot", "rm Card")), "");
        assert!(!told(&three.merged("rm Dot", "set Title text=\"Two\"")).contains("Dot"));
    }

    #[test]
    fn a_copy_of_a_component_the_other_removed_brings_it_back() {
        let three = Three::new("component", &format!("{CARD}\ncomponent Card"));
        let made = told(&three.merged("use Card in \"Page 1\" x=400", "rm Card"));
        assert_eq!(made.matches("Title").count(), 2, "{made}");
    }

    #[test]
    fn two_change_other_layers_of_one_copy() {
        let three = Three::new("copy", &format!("{CARD}\ncomponent Card\nuse Card in \"Page 1\" x=400 name=\"Copy\""));
        let made = told(&three.merged("set Copy/Title text=\"Mine\"", "set Copy/Dot fill=#0000FF"));
        assert!(made.contains("\"Mine\"") && made.contains("#0000ff") && made.contains("\"One\"") && made.contains("#ff0000"), "{made}");
    }

    #[test]
    fn layers_put_in_each_other_do_not_vanish() {
        let three = Three::new("knot", "new frame \"A\" in \"Page 1\" w=50 h=50\nnew frame \"B\" in \"Page 1\" x=100 w=50 h=50");
        let made = told(&three.merged("mv A in B", "mv B in A"));
        assert!(made.contains("A ") && made.contains("  B "), "{made}");
    }

    #[test]
    fn a_layer_put_back_brings_back_what_it_was_in() {
        let three = Three::new("knot-gone", "new frame \"P\" in \"Page 1\" w=50 h=50\nnew frame \"X\" in P w=20 h=20\nnew frame \"Y\" in \"Page 1\" x=100 w=50 h=50");
        let made = told(&three.merged("mv X in Y; rm P", "mv Y in X"));
        assert!(["P ", "X ", "Y "].iter().all(|name| made.contains(name)), "{made}");
    }

    /// It went up and the answer was lost, so the base does not have it, and then it changed again.
    #[test]
    fn a_layer_both_have_and_the_base_has_not_is_one() {
        let three = Three::new("lost", CARD);
        let new = "new rect \"N\" in Card w=30 h=30 fill=#00FF00";
        let (mine, mut theirs) = (three.with(1001, &format!("{new}\nset N fill=#0000FF")), three.with(1001, new));
        merge(&three.base, &mine, &mut theirs, &|_| None).unwrap();
        let made = told(&theirs);
        assert!(made.matches("N ").count() == 1 && made.contains("30x30 #0000ff"), "{made}");
    }

    #[test]
    fn a_component_swapped_in_by_the_other_stays() {
        // A property that swaps cannot be made from here, so what names the component is read off
        // an override, as another program writes it.
        let three = Three::new("swap", "new frame \"Icon\" in \"Page 1\" w=9 h=9\ncomponent Icon\nnew frame \"Other\" in \"Page 1\" x=50 w=9 h=9\ncomponent Other\nnew frame \"Box\" in \"Page 1\" x=100 w=50 h=50\nuse Icon in Box\ncomponent Box\nuse Box in \"Page 1\" x=200 name=\"Copy\"");
        let guid = |name: &str| three.base.doc.index.records.iter().map(|record| record.guid).find(|&guid| crate::edit::record(&three.base, guid).unwrap().windows(name.len()).any(|part| part == name.as_bytes())).unwrap();
        let (other, copy) = (guid("Other"), guid("Copy"));
        let schema = &three.base.doc.schema;
        let work = Merge::new([&three.base; 3], &later_wins);
        let record = crate::edit::record(&three.base, copy).unwrap();
        let value = crate::kiwi::Val::Msg(vec![("defID", crate::kiwi::Val::Guid(1)), ("value", crate::kiwi::Val::Msg(vec![("guidValue", crate::kiwi::Val::Guid(other))]))]);
        let inner = super::super::encoded(schema, "ComponentPropAssignment", &value).unwrap();
        let swapped = crate::kiwi::patch(schema, work.node_change, &record, &[("componentPropAssignments", Some(crate::kiwi::Val::Raw(list_of(&[inner]))))]).unwrap();
        assert!(!work.needs(&record).unwrap().contains(&other));
        assert!(work.needs(&swapped).unwrap().contains(&other));
    }

    #[test]
    fn a_picture_of_mine_comes_along() {
        let three = Three::new("picture", CARD);
        let mut mine = three.with(1001, "set Card x=5");
        let media = crate::media::Media::new(crate::media::tests::a_png(4, 4)).unwrap();
        mine.add_media(&media).unwrap();
        let mut theirs = three.with(1002, "set Card y=5");
        merge(&three.base, &mine, &mut theirs, &later_wins).unwrap();
        assert!(theirs.media().any(|(name, _)| name == media.name()));
    }

    #[test]
    fn alone_it_changes_nothing_and_in_any_design() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
        for name in ["slots.fig", "variable-override-precedence.fig", "circle-text.fig"] {
            let open = || FigFile::open(&folder.join(name)).unwrap();
            let (base, mut theirs) = (open(), open());
            merge(&base, &open(), &mut theirs, &|_| None).unwrap();
            assert!(theirs.doc.message == base.doc.message, "{name}");
            // Mine alone is mine, but for the order of the records.
            let page = page::build(&base, &page::variables(&base), 0).unwrap();
            let layer = (0..page.nodes.len() as u32).find(|&at| !page.nodes[at as usize].inside && page.nodes[at as usize].parent == page::NONE).unwrap();
            let mut mine = open();
            run(&mut mine, &format!("set {} x=77", page.address(layer))).unwrap();
            merge(&base, &mine, &mut theirs, &|_| None).unwrap();
            assert_eq!(told(&theirs), told(&mine), "{name}");
        }
    }

    /// Two that work at random, merged either way: each design is sound, and says the same but
    /// for what both changed.
    #[test]
    fn any_two_come_together() {
        let start = "new frame \"P\" in \"Page 1\" w=400 layout=column gap=4\nnew frame \"Q\" in \"Page 1\" x=500 w=300 h=300\nnew text \"T\" in P text=\"t\"\nnew rect \"R\" in P w=9 h=9\nnew rect \"S\" in Q w=9 h=9\ncomponent P\nuse P in \"Page 1\" y=600 name=\"C\"";
        let three = Three::new("random", start);
        let mut seed = 7u32;
        let mut pick = move |most: usize| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) as usize % most
        };
        let ops = ["set R fill=#123456", "rm S", "mv S in P", "set T text=\"longer text\"", "new rect \"N\" in Q w=7 h=7", "set C/T text=\"copy\"", "set Q layout=row gap=3", "mv Q at=0", "dup Q x=900", "set P w=320", "set S w=30", "rm C", "rm Q", "mv Q in P", "mv R in Q", "mv P in Q", "use P in Q", "token \"Ink\" #111111 Dark=#EEEEEE", "set C/R fill=#00FF00"];
        let mut knots = 0;
        for round in 0..240 {
            let mut script = |session: u32| {
                let mut file = FigFile::open(&three.folder.join("base.fig")).unwrap();
                file.session = Some(session);
                for _ in 0..=pick(4) {
                    // Some cannot follow others, as a change to what is gone.
                    let _ = run(&mut file, ops[pick(ops.len())]);
                }
                file
            };
            let (mine, mut theirs) = (script(1001), script(1002));
            // One put Q in the component P and the other a copy of P in Q: nothing can hold both.
            let way = [later_wins, |_: &Conflict| Some(Side::Mine), |_: &Conflict| Some(Side::Theirs)][round % 3];
            match merge(&three.base, &mine, &mut theirs, &way) {
                Err(Error::Edit(told)) if told.contains("inside itself") || told.contains("in and out") => {
                    knots += 1;
                    continue;
                }
                merged => assert_eq!(merged.unwrap(), []),
            }
            let path = three.folder.join("random.fig");
            theirs.save(&path).unwrap();
            let made = FigFile::open(&path).unwrap();
            let index = &made.doc.index;
            for record in &index.records {
                let there = |guid: u64| guid == open_pencil_fig::index::NO_GUID || index.find(guid).is_some();
                assert!(there(record.parent) && there(record.component), "{}", open_pencil_fig::index::guid_string(record.guid));
            }
            assert!(!told(&made).is_empty());
        }
        assert!(knots < 24, "{knots}");
    }
}
