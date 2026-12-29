//! Changes to a file. An [`Edit`] gathers changes to records, writes them in one pass, then lays
//! out again only what they moved. Nothing reaches the disk until the caller saves.

pub(crate) mod fits;
mod merge;
mod ops;
mod settle;

use std::collections::{HashMap, HashSet};

use kurbo::Rect;
use open_pencil_fig::index::{NO_GUID, RecordFlags, RecordId};
use open_pencil_fig::kiwi::{self, Reader};
use open_pencil_fig::model::NodeChange;
use open_pencil_scene_graph::variables::Variables;

pub use merge::{Conflict, Side, later_wins, merge};
pub use ops::{Edited, Given, Made, fonts, hex, run, run_in, run_with, sources};
use settle::{resize, settle};

use crate::kiwi::{Val, patch, varuint};
use crate::page::{self, Kind, NONE, Page, Sizing};
use crate::{Error, FigFile, Result};

pub type Fields = Vec<(&'static str, Option<Val>)>;

/// A layer: its record, or the instance it is in and the keys that lead to it from there.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Target {
    pub guid: u64,
    pub inside: Vec<u64>,
}

impl From<u64> for Target {
    fn from(guid: u64) -> Self {
        Self { guid, inside: Vec::new() }
    }
}

impl Target {
    /// The target a layer of a built page is.
    pub fn of(file: &FigFile, page: &Page, node: u32) -> Self {
        let layer = &page.nodes[node as usize];
        if !layer.inside {
            return layer.guid.into();
        }
        let mut around = Vec::new();
        let mut at = layer.parent;
        while page.nodes[at as usize].inside {
            // Only instances on the way are named; the layers between them are not.
            if page.nodes[at as usize].kind == Kind::Instance {
                around.push(page.nodes[at as usize].guid);
            }
            at = page.nodes[at as usize].parent;
        }
        around.push(page.nodes[at as usize].guid);
        around.reverse();
        Self::within(file, &around, layer.guid)
    }

    /// A layer by its record and the instances around it, outermost first.
    fn within(file: &FigFile, around: &[u64], guid: u64) -> Self {
        let Some((&holder, inner)) = around.split_first() else { return guid.into() };
        Self { guid: holder, inside: inner.iter().copied().chain([guid]).map(|guid| override_key(file, guid)).collect() }
    }
}

/// What copies call a layer of their component.
fn override_key(file: &FigFile, guid: u64) -> u64 {
    let record = file.doc.index.find(guid).map(|record| file.doc.index.records[record].override_key);
    record.filter(|&key| key != NO_GUID).unwrap_or(guid)
}

fn damaged<E>(_: E) -> Error {
    Error::Fig(open_pencil_fig::Error::Message)
}

/// The layers whose size a round of settling changed: what it was, and what it is now.
type Grown = HashMap<u64, [[f32; 2]; 2]>;

/// Sets fields over ones already gathered; the last value of a field wins.
fn lay_over(into: &mut Fields, fields: Fields) {
    for (name, value) in fields {
        match into.iter_mut().find(|(known, _)| *known == name) {
            Some(known) => known.1 = value,
            None => into.push((name, value)),
        }
    }
}

/// A sort key between two others, as Figma orders siblings: printable ASCII, compared by byte.
pub fn between(before: &str, after: Option<&str>) -> String {
    const LOW: u8 = b' ';
    const HIGH: u8 = b'~';
    let (a, b) = (before.as_bytes(), after.map(str::as_bytes));
    let mut key = Vec::new();
    let mut bounded = b.is_some();
    for at in 0.. {
        let low = a.get(at).copied().unwrap_or(LOW);
        let high = if bounded { b.and_then(|b| b.get(at)).copied().unwrap_or(HIGH + 1) } else { HIGH + 1 };
        if high > low + 1 {
            // Appending takes the next key, so a long run of layers keeps short keys.
            let step = if bounded { (high - low) / 2 } else { 1 };
            key.push(low + step);
            break;
        }
        key.push(low);
        bounded = bounded && high == low;
    }
    String::from_utf8(key).expect("the keys are ASCII")
}

#[derive(Default)]
struct Draft {
    /// Records that exist, or will: the fields to set.
    changes: HashMap<u64, Fields>,
    /// New records and the bytes each starts from.
    added: Vec<(u64, Vec<u8>)>,
    removed: HashSet<u64>,
    /// Fields of layers inside instances: overrides, and the layout saved for them.
    overrides: HashMap<u64, Vec<(Vec<u64>, Fields)>>,
    derived: HashMap<u64, Vec<(Vec<u64>, Fields)>>,
}

impl Draft {
    fn is_empty(&self) -> bool {
        self.changes.is_empty() && self.added.is_empty() && self.removed.is_empty() && self.overrides.is_empty() && self.derived.is_empty()
    }
}

pub struct Edit<'a> {
    pub file: &'a mut FigFile,
    pub variables: Variables,
    draft: Draft,
    /// Layers to lay out again once the draft is written.
    dirty: Vec<Target>,
    resizes: Vec<(Target, [Option<f32>; 2])>,
    /// Texts whose letters or type changed: instances saved glyphs of their own for them.
    retyped: HashSet<u64>,
    /// Texts this edit made or changed, and what is wrong with how some of them show.
    watched: HashSet<Target>,
    troubled: Vec<(Target, String)>,
    /// The highest local id per session, for new records.
    last: HashMap<u64, u64>,
    /// The last sort key given out under a parent by this edit.
    tails: HashMap<u64, String>,
}

impl<'a> Edit<'a> {
    pub fn new(file: &'a mut FigFile) -> Self {
        file.session = file.session.or_else(|| Some(crate::online::link(&file.path)?.session));
        let mut last = HashMap::new();
        for record in &file.doc.index.records {
            let local = last.entry(record.guid >> 32).or_insert(0);
            *local = (*local).max(record.guid & 0xffff_ffff);
        }
        let variables = page::variables(file);
        Self { file, variables, draft: Draft::default(), dirty: Vec::new(), resizes: Vec::new(), retyped: HashSet::new(), watched: HashSet::new(), troubled: Vec::new(), last, tails: HashMap::new() }
    }

    fn record(&self, guid: u64) -> Option<RecordId> {
        self.file.doc.index.find(guid).filter(|_| !self.draft.removed.contains(&guid))
    }

    fn base(&self, guid: u64) -> Result<&[u8]> {
        let gone = || Error::Edit(format!("there is no layer {}", open_pencil_fig::index::guid_string(guid)));
        if self.draft.removed.contains(&guid) {
            return Err(gone());
        }
        if let Some(record) = self.file.doc.index.find(guid) {
            return Ok(&self.file.doc.message[self.file.doc.index.records[record].span.range()]);
        }
        let added = self.draft.added.iter().find(|(added, _)| *added == guid);
        added.map(|(_, bytes)| &bytes[..]).ok_or_else(gone)
    }

    fn now_bytes(&self, guid: u64) -> Result<Vec<u8>> {
        let changes = self.draft.changes.get(&guid).map(Vec::as_slice).unwrap_or_default();
        patch(&self.file.doc.schema, self.file.doc.index.ids.node_change, self.base(guid)?, changes)
    }

    /// A record as it stands with the changes gathered so far.
    pub fn now(&self, guid: u64) -> Result<NodeChange> {
        kiwi::from_message(&self.file.doc.schema, &self.now_bytes(guid)?, 0, self.file.doc.index.ids.node_change).map_err(damaged)
    }

    /// The encoded items of a list field some levels down a record, for keeping all but one.
    fn list(&self, guid: u64, path: &[(&str, &str)]) -> Result<Vec<Vec<u8>>> {
        self.list_in(self.now_bytes(guid)?, path)
    }

    fn list_in(&self, mut bytes: Vec<u8>, path: &[(&str, &str)]) -> Result<Vec<Vec<u8>>> {
        let schema = &self.file.doc.schema;
        let mut definition = self.file.doc.index.ids.node_change;
        for (name, ty) in path {
            let Some(range) = field(schema, definition, &bytes, name)? else { return Ok(Vec::new()) };
            bytes = bytes[range].to_vec();
            definition = schema.definition(ty).ok_or(damaged(()))?;
        }
        items(schema, definition, &bytes)
    }

    /// As [`Edit::list`], of the overrides a copy has for a layer where that is what the target is.
    fn list_at(&self, target: &Target, path: &[(&str, &str)]) -> Result<Vec<Vec<u8>>> {
        if target.inside.is_empty() {
            return self.list(target.guid, path);
        }
        match self.overrides(target)? {
            Some(entry) => self.list_in(entry, path),
            None => Ok(Vec::new()),
        }
    }

    /// What a copy saved to override of a layer in it, encoded.
    fn overrides(&self, target: &Target) -> Result<Option<Vec<u8>>> {
        let index = &self.file.doc.index;
        let wanted = guid_path(&self.file.doc.schema, &target.inside)?;
        for item in self.list(target.guid, &[("symbolData", "SymbolData"), ("symbolOverrides", "NodeChange")])? {
            if field(&self.file.doc.schema, index.ids.node_change, &item, "guidPath")?.is_some_and(|range| item[range] == wanted) {
                return Ok(Some(item));
            }
        }
        Ok(None)
    }

    /// Where Figma keeps most of what a copy changes of itself: an override of the outermost layer
    /// of its component, which comes over the copy's own record.
    fn itself(&self, target: &Target, component: u64) -> Target {
        let mut inside = target.inside.clone();
        inside.push(override_key(self.file, component));
        Target { guid: target.guid, inside }
    }

    /// The component an instance shows, one made in this script included.
    fn component_of(&self, guid: u64) -> Option<u64> {
        let index = &self.file.doc.index;
        let saved = index.find(guid).map(|at| index.records[at].component).filter(|&component| component != NO_GUID);
        saved.or_else(|| Some(self.now(guid).ok()?.symbol_data()?.symbol_id.as_ref()?.packed()))
    }

    /// Whether anything waits to be written.
    fn pending(&self) -> bool {
        !self.draft.is_empty() || !self.dirty.is_empty()
    }

    /// Whether pages built from the file would show a layer other than as this edit left it.
    fn outdated(&self, target: Option<&Target>) -> bool {
        let overridden = |target: &Target| [&self.draft.overrides, &self.draft.derived].iter().any(|lists| lists.get(&target.guid).is_some_and(|list| list.iter().any(|(path, _)| *path == target.inside)));
        match target {
            Some(target) => overridden(target),
            None => !self.draft.changes.is_empty() || !self.draft.added.is_empty() || !self.draft.removed.is_empty(),
        }
    }

    /// Whether names or places in the file differ from what it says until the draft is written.
    fn unsettled(&self) -> bool {
        let renamed = |fields: &Fields| fields.iter().any(|(name, _)| matches!(*name, "name" | "parentIndex" | "type"));
        !self.draft.added.is_empty() || !self.draft.removed.is_empty() || self.draft.changes.values().any(renamed)
    }

    /// Whether the file's components differ from those it lists until the draft is written.
    fn components_unsettled(&self) -> bool {
        let named = |(guid, fields): (&u64, &Fields)| {
            let known = self.file.doc.index.find(*guid).is_some_and(|record| {
                let index = &self.file.doc.index;
                index.records[record].ty == index.ids.symbol || index.records[record].flags.contains(RecordFlags::STATE_GROUP)
            });
            fields.iter().any(|(name, value)| *value == Some(Val::Enum("SYMBOL")) || *name == "name" && known)
        };
        let copied = self.draft.added.iter().any(|(_, bytes)| bytes.len() > 1);
        copied || !self.draft.removed.is_empty() || self.draft.changes.iter().any(named)
    }

    /// Gives a layer a new size; what is in it follows its layout or its constraints.
    pub fn resize(&mut self, target: &Target, sides: [Option<f32>; 2]) {
        self.resizes.push((target.clone(), sides));
        self.touch(target.clone());
    }

    pub fn new_guid(&mut self, near: u64) -> u64 {
        // Session 0 holds the document's own records. One that others change elsewhere numbers its
        // layers where they do not.
        let session = self.file.session.map_or((near >> 32).max(1), u64::from);
        let local = self.last.entry(session).or_insert(0);
        *local += 1;
        session << 32 | *local
    }

    /// Sets a layer's fields: on its record, or as overrides where it is inside an instance.
    pub fn set(&mut self, target: &Target, fields: Fields) {
        if target.inside.is_empty() {
            lay_over(self.draft.changes.entry(target.guid).or_default(), fields);
        } else {
            put(self.draft.overrides.entry(target.guid).or_default(), &target.inside, fields);
        }
    }

    /// Forgets the glyphs a file saved for a text whose letters or type changed.
    pub fn forget_glyphs(&mut self, target: &Target) {
        if target.inside.is_empty() {
            self.set(target, vec![("derivedTextData", None)]);
            self.retyped.insert(target.guid);
        } else {
            self.derive(target, vec![("derivedTextData", None)]);
        }
    }

    /// Sets what a file saves of the layout of a layer inside an instance.
    fn derive(&mut self, target: &Target, fields: Fields) {
        put(self.draft.derived.entry(target.guid).or_default(), &target.inside, fields);
    }

    /// Lays the layer and those around it out again when the draft is written.
    pub fn touch(&mut self, target: impl Into<Target>) {
        let target = target.into();
        if !self.dirty.contains(&target) {
            self.dirty.push(target);
        }
    }

    /// Says in the end if this text, once laid out, does not show whole.
    pub fn watch(&mut self, target: &Target) {
        self.watched.insert(target.clone());
    }

    /// What is wrong with how the watched texts show, in the order they were changed.
    pub fn troubles(&mut self) -> Vec<String> {
        let told = std::mem::take(&mut self.troubled);
        told.into_iter().filter(|(target, _)| self.record(target.guid).is_some()).map(|(_, told)| told).collect()
    }

    pub fn add(&mut self, guid: u64, bytes: Vec<u8>, fields: Fields) {
        self.draft.added.push((guid, bytes));
        lay_over(self.draft.changes.entry(guid).or_default(), fields);
    }

    fn position(&self, record: RecordId) -> String {
        let span = self.file.doc.index.records[record].position;
        String::from_utf8_lossy(&self.file.doc.message[span.range()]).trim_end_matches('\0').to_owned()
    }

    /// The `parentIndex` that puts a layer under a parent: right above a sibling, or on top.
    pub fn place(&mut self, parent: u64, above: Option<u64>) -> Val {
        let index = &self.file.doc.index;
        let mut keys: Vec<(String, u64)> = Vec::new();
        if let Some(record) = index.find(parent) {
            keys.extend(index.children(record).iter().map(|&child| (self.position(child), index.records[child].guid)));
        }
        keys.sort();
        let position = match above.and_then(|above| keys.iter().position(|(_, guid)| *guid == above)) {
            Some(at) => between(&keys[at].0, keys.get(at + 1).map(|(key, _)| key.as_str())),
            None => {
                let saved = keys.last().map(|(key, _)| key.clone()).unwrap_or_default();
                let tail = self.tails.get(&parent).cloned().unwrap_or_default().max(saved);
                let key = between(&tail, None);
                self.tails.insert(parent, key.clone());
                key
            }
        };
        parent_index(parent, position)
    }

    /// The same `parentIndex` one step below every sibling.
    pub fn place_first(&self, parent: u64) -> Val {
        let index = &self.file.doc.index;
        let first = index.find(parent).and_then(|record| index.children(record).iter().map(|&child| self.position(child)).min());
        parent_index(parent, between("", first.as_deref()))
    }

    /// A record and all under it, parents first.
    pub fn subtree(&self, guid: u64) -> Vec<RecordId> {
        let index = &self.file.doc.index;
        let mut found: Vec<RecordId> = index.find(guid).into_iter().collect();
        let mut at = 0;
        while at < found.len() {
            found.extend(index.children(found[at]));
            at += 1;
        }
        found
    }

    pub fn remove(&mut self, guid: u64) -> Result<()> {
        let tree = self.subtree(guid);
        let index = &self.file.doc.index;
        let gone: HashSet<u64> = tree.iter().map(|&record| index.records[record].guid).collect();
        let users = index.records.iter().filter(|user| gone.contains(&user.component) && !gone.contains(&user.guid) && user.component != NO_GUID);
        let count = users.count();
        if count > 0 {
            return Err(Error::Edit(format!("{count} instances use this component; delete or swap them first")));
        }
        // An instance can also show a component through a swap, which only its built page tells.
        if tree.iter().any(|&record| index.records[record].ty == index.ids.symbol) {
            for at in 0..index.pages.len() {
                let page = page::build(self.file, &self.variables, at)?;
                let shows = |&node: &u32| gone.contains(&page.nodes[node as usize].component);
                let kept = |&node: &u32| page.ancestry(node).iter().all(|&above| page.nodes[above as usize].inside || !gone.contains(&page.nodes[above as usize].guid));
                if let Some(node) = (0..page.nodes.len() as u32).filter(shows).find(kept) {
                    let user = &page.nodes[owner(&page, node) as usize];
                    return Err(Error::Edit(format!("\"{}\" {} shows this component through a swap; change that first", user.name, user.id())));
                }
            }
        }
        if let Some(record) = index.find(guid) {
            let parent = index.records[record].parent;
            self.touch(parent);
        }
        self.draft.removed.extend(gone);
        Ok(())
    }

    /// Copies a record and all under it; the copy's guid.
    pub fn duplicate(&mut self, guid: u64) -> Result<u64> {
        let tree = self.subtree(guid);
        let mut copies: HashMap<u64, u64> = HashMap::new();
        for &record in &tree {
            let old = self.file.doc.index.records[record].guid;
            let new = self.new_guid(old);
            copies.insert(old, new);
        }
        for &record in &tree {
            let entry = &self.file.doc.index.records[record];
            let (old, parent, bytes) = (entry.guid, entry.parent, self.file.doc.message[entry.span.range()].to_vec());
            let place = match copies.get(&parent) {
                Some(&parent) if old != guid => parent_index(parent, self.position(record)),
                _ => self.place(parent, Some(guid)),
            };
            self.add(copies[&old], bytes, vec![("guid", Some(Val::Guid(copies[&old]))), ("parentIndex", Some(place))]);
        }
        self.touch(copies[&guid]);
        Ok(copies[&guid])
    }

    fn apply_draft(&mut self) -> Result<()> {
        let mut draft = std::mem::take(&mut self.draft);
        self.tails.clear();
        if draft.is_empty() {
            return Ok(());
        }
        let doc = &self.file.doc;
        let (schema, definition) = (&doc.schema, doc.index.ids.node_change);
        let mut touched: HashSet<u64> = draft.changes.keys().copied().collect();
        touched.extend(draft.overrides.keys().chain(draft.derived.keys()));
        touched.extend(&draft.removed);
        let mut added: HashMap<u64, Vec<u8>> = draft.added.iter().cloned().collect();
        let mut records = Vec::new();
        for guid in touched {
            let record = doc.index.find(guid).map(|record| doc.index.records[record].span);
            if draft.removed.contains(&guid) {
                added.remove(&guid);
                records.extend(record.map(|span| (span, None)));
                continue;
            }
            let base = match (record, added.get(&guid)) {
                (Some(span), _) => &doc.message[span.range()],
                (None, Some(bytes)) => &bytes[..],
                (None, None) => return Err(damaged(())),
            };
            let mut bytes = patch(schema, definition, base, &draft.changes.remove(&guid).unwrap_or_default())?;
            if let Some(list) = draft.overrides.remove(&guid) {
                let symbol = schema.definition("SymbolData").ok_or(damaged(()))?;
                let data = field(schema, definition, &bytes, "symbolData")?.map_or_else(|| vec![0], |range| bytes[range].to_vec());
                let merged = entries(schema, definition, field(schema, symbol, &data, "symbolOverrides")?.map(|range| &data[range]), list)?;
                let data = patch(schema, symbol, &data, &[("symbolOverrides", Some(Val::Raw(merged)))])?;
                bytes = patch(schema, definition, &bytes, &[("symbolData", Some(Val::Raw(data)))])?;
            }
            if let Some(list) = draft.derived.remove(&guid) {
                let saved = field(schema, definition, &bytes, "derivedSymbolData")?;
                let merged = entries(schema, definition, saved.map(|range| &bytes[range]), list)?;
                bytes = patch(schema, definition, &bytes, &[("derivedSymbolData", Some(Val::Raw(merged)))])?;
            }
            match record {
                Some(span) => records.push((span, Some(bytes))),
                None => _ = added.insert(guid, bytes),
            }
        }
        let new: Vec<Vec<u8>> = draft.added.iter().filter_map(|(guid, _)| added.remove(guid)).collect();
        let message = self.file.splice(records, &new)?;
        self.file.replace_message(message)
    }

    fn page_of(&self, guid: u64) -> Option<usize> {
        let index = &self.file.doc.index;
        let mut at = index.find(guid)?;
        // A parent chain longer than the file has records is a loop.
        for _ in 0..index.records.len() {
            if index.records[at].ty == index.ids.canvas {
                return index.pages.iter().position(|&page| page == at);
            }
            at = index.find(index.records[at].parent)?;
        }
        None
    }

    /// Whether a pending change may alter how a layer lays out: one to it or to a layer under it.
    fn touches(&self, guid: u64) -> bool {
        let mut pending = self.draft.changes.keys().copied().chain(self.dirty.iter().map(|target| target.guid));
        pending.any(|layer| self.above(layer).contains(&guid))
    }

    /// A layer and those above it, as the draft has them.
    fn above(&self, guid: u64) -> Vec<u64> {
        let mut chain = vec![guid];
        while let Some(parent) = self.now(chain[chain.len() - 1]).ok().and_then(|record| record.parent_index().map(|index| index.guid.packed())) {
            if chain.contains(&parent) {
                break;
            }
            chain.push(parent);
        }
        chain
    }

    /// What the groups around the pending changes hold in the file, where those changes are not
    /// yet: a group's box moves by the difference.
    fn held(&self) -> Result<HashMap<Target, Rect>> {
        let mut pages = HashSet::new();
        for target in &self.dirty {
            let chain = self.above(target.guid);
            let grouped = !target.inside.is_empty() || chain.iter().any(|&guid| self.now(guid).is_ok_and(|record| record.resize_to_fit() == Some(true)));
            if grouped {
                pages.extend(chain.iter().filter_map(|&guid| self.page_of(guid)));
            }
        }
        let mut held = HashMap::new();
        for at in pages {
            let page = page::build(self.file, &self.variables, at)?;
            let groups = (0..page.nodes.len() as u32).filter(|&node| page.nodes[node as usize].kind == Kind::Group);
            held.extend(groups.filter_map(|node| Some((Target::of(self.file, &page, node), settle::union(&page, node)?))));
        }
        Ok(held)
    }

    /// Components that hold a component, and those that show themselves: neither can be drawn,
    /// and Figma makes neither.
    fn knots(&self) -> HashSet<(u64, u64)> {
        let index = &self.file.doc.index;
        let mut knots = HashSet::new();
        let mut shows: HashMap<u64, Vec<u64>> = HashMap::new();
        for record in &index.records {
            let symbol = record.ty == index.ids.symbol;
            if !symbol && record.component == NO_GUID {
                continue;
            }
            let mut at = record.parent;
            for _ in 0..index.records.len() {
                let Some(above) = index.find(at).map(|above| &index.records[above]) else { break };
                if above.ty == index.ids.symbol {
                    if symbol {
                        knots.insert((above.guid, record.guid));
                    } else {
                        shows.entry(above.guid).or_default().push(record.component);
                    }
                }
                at = above.parent;
            }
        }
        for (&component, used) in &shows {
            let (mut next, mut seen) = (used.clone(), HashSet::new());
            while let Some(used) = next.pop() {
                if used == component {
                    knots.insert((component, component));
                } else if seen.insert(used) {
                    next.extend(shows.get(&used).into_iter().flatten());
                }
            }
        }
        knots
    }

    /// Writes the draft into the message and lays out again what it moved, instances of an
    /// edited component included.
    pub fn commit(&mut self) -> Result<()> {
        let mut held = self.held()?;
        self.apply_draft()?;
        let mut resizes = std::mem::take(&mut self.resizes);
        let mut grown = Grown::new();
        // Each round settles the components the last one changed, one level of nesting further.
        for _ in 0..8 {
            let dirty = std::mem::take(&mut self.dirty);
            if dirty.is_empty() {
                break;
            }
            let mut pages: HashMap<usize, Vec<Target>> = HashMap::new();
            for target in dirty {
                if let Some(page) = self.page_of(target.guid) {
                    pages.entry(page).or_default().push(target);
                }
            }
            let mut components = HashSet::new();
            let old = std::mem::take(&mut grown);
            for (at, targets) in pages {
                components.extend(self.settle_page(at, &targets, &resizes, &held, &old, &mut grown)?);
            }
            let index = &self.file.doc.index;
            let users = index.records.iter().filter(|user| user.component != NO_GUID && components.contains(&user.component));
            self.dirty = users.map(|user| user.guid.into()).collect();
            self.apply_draft()?;
            // Sizes are given once, and what groups held is in the file from here on, but for
            // those around copies that now take the size of their component.
            resizes.clear();
            held = self.take_sizes(&mut grown)?;
        }
        self.dirty.clear();
        self.retyped.clear();
        Ok(())
    }

    /// Gives the copies about to be settled the size their component now has, along each side that
    /// was as long as the component's. The format saves a size in every copy and no word on whose
    /// it is: one that differs was given to the copy. What the groups around them held before.
    fn take_sizes(&mut self, grown: &mut Grown) -> Result<HashMap<Target, Rect>> {
        let mut taking = Vec::new();
        for user in &self.dirty {
            let Some(record) = self.file.doc.index.find(user.guid).map(|at| &self.file.doc.index.records[at]) else { continue };
            let Some(&[was, now]) = grown.get(&record.component) else { continue };
            let scale = if record.scale.is_finite() && record.scale > 0.0 { record.scale } else { 1.0 };
            let saved = self.now(user.guid)?;
            let Some(size) = saved.size().map(|size| [size.x as f32, size.y as f32]) else { continue };
            let above = saved.parent_index().and_then(|index| self.now(index.guid.packed()).ok());
            let filled = page::fills(&saved, above.as_ref());
            let follows = |axis: usize| !filled[axis] && settle::same(size[axis], was[axis] * scale);
            let to = [0, 1].map(|axis| if follows(axis) { now[axis] * scale } else { size[axis] });
            if to != size {
                taking.push((user.clone(), size, to));
            }
        }
        if taking.is_empty() {
            return Ok(HashMap::new());
        }
        let held = self.held()?;
        for (user, size, to) in taking {
            self.set(&user, vec![("size", Some(vector(to[0], to[1])))]);
            grown.insert(user.guid, [size, to]);
        }
        self.apply_draft()?;
        Ok(held)
    }

    /// Lays out again what changes to some layers of a page moved, into the draft. The components
    /// those layers are in, whose instances come next. `old` is what the last round resized, which
    /// copies saved sizes of their own for, and `grown` what this one does.
    fn settle_page(&mut self, at: usize, targets: &[Target], resizes: &[(Target, [Option<f32>; 2])], held: &HashMap<Target, Rect>, old: &Grown, grown: &mut Grown) -> Result<Vec<u64>> {
        let mut page = page::build(self.file, &self.variables, at)?;
        let before = settle::sizes(&page);
        let groups = (0..page.nodes.len() as u32).filter(|&node| page.nodes[node as usize].kind == Kind::Group);
        let known = |node: u32| held.get(&Target::of(self.file, &page, node)).copied();
        let mut groups: HashMap<u32, Rect> = groups.filter_map(|node| Some((node, known(node).or_else(|| settle::union(&page, node))?))).collect();
        let mut components = Vec::new();
        for target in targets {
            let Some(node) = locate(self.file, &page, target) else { continue };
            let mut resized = false;
            for (_, sides) in resizes.iter().filter(|(resized, _)| resized == target) {
                resized = true;
                for (axis, side) in sides.iter().enumerate() {
                    side.iter().for_each(|&side| resize(&mut page, node, axis, side));
                }
            }
            if resized
                && page.nodes[node as usize].kind == Kind::Group
                && let Some(now) = settle::union(&page, node)
            {
                // Its children were scaled along with it.
                groups.insert(node, now);
            }
            self.forget_copied_glyphs(&mut page, node);
            grow_inside(&mut page, node, old);
            settle(&mut page, node, &mut groups);
            let owner = page.ancestry(node).into_iter().find(|&above| page.nodes[above as usize].kind == Kind::Component);
            components.extend(owner.map(|owner| page.nodes[owner as usize].guid));
        }
        for (node, moved) in settle::changed(&page, &before) {
            let target = Target::of(self.file, &page, node);
            if target.inside.is_empty() {
                let layer = &page.nodes[node as usize];
                let (_, w, h) = before[node as usize];
                // A copy that took its component's size was another before that.
                let was = old.get(&layer.guid).map_or([w, h], |[was, _]| *was);
                grown.insert(layer.guid, [was, [layer.w, layer.h]]);
                self.set(&target, moved);
            } else {
                self.derive(&target, moved);
            }
        }
        self.look_over(&page, targets);
        Ok(components)
    }

    /// Notes which of the watched texts among some targets do not show whole on a settled page.
    fn look_over(&mut self, page: &Page, targets: &[Target]) {
        if self.watched.is_empty() {
            return;
        }
        let known: Vec<Target> = self.troubled.iter().map(|(target, _)| target.clone()).filter(|known| !targets.contains(known)).collect();
        for target in targets.iter().filter(|target| self.watched.contains(target)).chain(&known) {
            let Some(node) = locate(self.file, page, target) else { continue };
            self.troubled.retain(|(known, _)| known != target);
            self.troubled.extend(fits::trouble(page, node).map(|told| (target.clone(), told)));
        }
    }

    /// Forgets the glyphs copies under a layer saved for texts that changed in their component.
    fn forget_copied_glyphs(&mut self, page: &mut Page, node: u32) {
        for at in node + 1..page.nodes[node as usize].end {
            let layer = &mut page.nodes[at as usize];
            let stale = layer.inside && self.retyped.contains(&layer.guid);
            if let Some(text) = layer.text.as_mut().filter(|text| stale && !text.saved.is_empty()) {
                text.saved.clear();
                let target = Target::of(self.file, page, at);
                self.derive(&target, vec![("derivedTextData", None)]);
            }
        }
    }
}

/// Resizes the layers of a copy that were as large as their component had them, and that it saved
/// a size for, to what the component has now. Outer layers first: they move what is in them.
fn grow_inside(page: &mut Page, node: u32, grown: &Grown) {
    if grown.is_empty() {
        return;
    }
    for at in node + 1..page.nodes[node as usize].end {
        let layer = &page.nodes[at as usize];
        let Some(&[was, now]) = grown.get(&layer.guid).filter(|_| layer.inside) else { continue };
        let (sizing, size) = (layer.sizing, [layer.w, layer.h]);
        for axis in 0..2 {
            if sizing[axis] == Sizing::Fixed && settle::same(size[axis], was[axis]) {
                resize(page, at, axis, now[axis]);
            }
        }
    }
}

/// Where a target is on a built page.
pub fn locate(file: &FigFile, page: &Page, target: &Target) -> Option<u32> {
    if target.inside.is_empty() {
        return page.nodes.iter().position(|node| node.guid == target.guid && !node.inside).map(|at| at as u32);
    }
    let start = locate(file, page, &target.guid.into())?;
    (start + 1..page.nodes[start as usize].end).find(|&node| Target::of(file, page, node) == *target)
}

pub fn parent_index(parent: u64, position: String) -> Val {
    Val::Msg(vec![("guid", Val::Guid(parent)), ("position", Val::Str(position))])
}

pub fn vector(x: f32, y: f32) -> Val {
    Val::Msg(vec![("x", Val::Num(x)), ("y", Val::Num(y))])
}

pub fn transform(m: kurbo::Affine) -> Val {
    let [m00, m10, m01, m11, m02, m12] = m.as_coeffs().map(|value| Val::Num(value as f32));
    Val::Msg(vec![("m00", m00), ("m01", m01), ("m02", m02), ("m10", m10), ("m11", m11), ("m12", m12)])
}

fn put(list: &mut Vec<(Vec<u64>, Fields)>, path: &[u64], fields: Fields) {
    match list.iter_mut().find(|(known, _)| known == path) {
        Some((_, known)) => lay_over(known, fields),
        None => list.push((path.to_vec(), fields)),
    }
}

/// Where a field's value lies in a message's bytes.
/// A layer's record as it is in the file.
pub fn record(file: &FigFile, guid: u64) -> Option<Vec<u8>> {
    let index = &file.doc.index;
    Some(file.doc.message[index.records[index.find(guid)?].span.range()].to_vec())
}

/// Where a layer lies in what it is in, as `x` and `y` say it.
pub fn position(file: &mut FigFile, guid: u64) -> Option<(f64, f64)> {
    let record = Edit::new(file).now(guid).ok()?;
    record.transform().map(|at| (at.m02, at.m12))
}

/// Puts a layer back as it was, unless somebody changed it since it became `after`.
pub fn put_back(file: &mut FigFile, guid: u64, after: &[u8], before: &[u8]) -> Result<()> {
    let index = &file.doc.index;
    let span = index.find(guid).map(|at| index.records[at].span);
    let span = span.filter(|span| file.doc.message[span.range()] == *after).ok_or_else(|| Error::Edit("it changed since".into()))?;
    let message = file.splice(vec![(span, Some(before.to_vec()))], &[])?;
    file.replace_message(message)
}

fn field(schema: &kiwi::Schema, definition: usize, bytes: &[u8], name: &str) -> Result<Option<std::ops::Range<usize>>> {
    let wanted = schema.field(Some(definition), name);
    let mut found = None;
    let mut reader = Reader::new(bytes);
    let read = reader.message(schema, definition, |reader, at| {
        if Some(at) != wanted {
            return Ok(false);
        }
        let start = reader.position;
        let field = &schema.definitions[definition].fields[at];
        reader.skip_typed(schema, field.ty, field.is_array)?;
        found = Some(start..reader.position);
        Ok(true)
    });
    read.map_err(damaged)?;
    Ok(found)
}

/// A list of `guidPath` entries with some changed and the rest copied.
fn entries(schema: &kiwi::Schema, definition: usize, saved: Option<&[u8]>, mut changes: Vec<(Vec<u64>, Fields)>) -> Result<Vec<u8>> {
    let mut items = saved.map_or_else(|| Ok(Vec::new()), |saved| items(schema, definition, saved))?;
    for item in &mut items {
        let Some(range) = field(schema, definition, item, "guidPath")? else { continue };
        for at in 0..changes.len() {
            if item[range.clone()] == guid_path(schema, &changes[at].0)? {
                *item = patch(schema, definition, item, &changes.swap_remove(at).1)?;
                break;
            }
        }
    }
    for (path, fields) in changes {
        // An entry that would only take fields away has nothing to take them from.
        if fields.iter().all(|(_, value)| value.is_none()) {
            continue;
        }
        let item = patch(schema, definition, &[0], &[("guidPath", Some(Val::Raw(guid_path(schema, &path)?)))])?;
        items.push(patch(schema, definition, &item, &fields)?);
    }
    Ok(list_of(&items))
}

/// The keys that lead to a layer inside a copy, encoded.
fn guid_path(schema: &kiwi::Schema, path: &[u64]) -> Result<Vec<u8>> {
    encoded(schema, "GUIDPath", &Val::Msg(vec![("guids", Val::List(path.iter().map(|&guid| Val::Guid(guid)).collect()))]))
}

/// The encoded items of an encoded list.
fn items(schema: &kiwi::Schema, definition: usize, list: &[u8]) -> Result<Vec<Vec<u8>>> {
    let mut reader = Reader::new(list);
    let mut found = Vec::new();
    for _ in 0..reader.varuint().map_err(damaged)? {
        let start = reader.position;
        reader.skip_typed(schema, definition as i32, false).map_err(damaged)?;
        found.push(list[start..reader.position].to_vec());
    }
    Ok(found)
}

/// A value alone, encoded as the format's type of that name.
fn encoded(schema: &kiwi::Schema, ty: &str, value: &Val) -> Result<Vec<u8>> {
    let Some(definition) = schema.definition(ty) else { return Err(Error::Edit(format!("this file's version of the format has no {ty}"))) };
    let mut out = Vec::new();
    crate::kiwi::encode(schema, definition as i32, false, value, &mut out)?;
    Ok(out)
}

/// Encoded items of a type but for the one whose field holds this encoded value.
fn without(schema: &kiwi::Schema, ty: &str, items: Vec<Vec<u8>>, name: &str, value: &[u8]) -> Result<Vec<Vec<u8>>> {
    let definition = schema.definition(ty).ok_or(damaged(()))?;
    let mut kept = Vec::with_capacity(items.len());
    for item in items {
        if field(schema, definition, &item, name)?.is_none_or(|range| item[range] != *value) {
            kept.push(item);
        }
    }
    Ok(kept)
}

fn list_of(items: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    varuint(&mut out, items.len() as u64);
    items.iter().for_each(|item| out.extend_from_slice(item));
    out
}

/// The topmost layer that is not inside an instance, from a node up.
pub fn owner(page: &Page, mut node: u32) -> u32 {
    while page.nodes[node as usize].inside && page.nodes[node as usize].parent != NONE {
        node = page.nodes[node as usize].parent;
    }
    node
}

#[cfg(test)]
mod tests;
