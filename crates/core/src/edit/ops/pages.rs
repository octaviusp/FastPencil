//! Pages made, renamed, moved and removed.

use std::collections::HashSet;

use open_pencil_fig::index::{NO_GUID, guid_string};

use super::tree::base;
use super::{Run, Word, fail};
use crate::edit::transform;
use crate::kiwi::Val;
use crate::select::{self, Outline};
use crate::{Error, Result};

/// The page a new file starts with.
const FIRST: &str = "Page 1";

impl Run<'_, '_> {
    /// The page a query names: by name, by id, or as one this script made.
    pub(super) fn page(&self, query: &str) -> Option<u64> {
        let id = self.made_as(query).or_else(|| select::parse_id(query));
        let index = &self.edit.file.doc.index;
        let outline = Outline::new(self.edit.file);
        let find = |test: &dyn Fn(u64, &str) -> bool| outline.pages().map(|(_, record, name)| (index.records[record].guid, name)).find(|&(guid, name)| test(guid, name)).map(|(guid, _)| guid);
        if id.is_some() {
            return find(&|guid, _| Some(guid) == id);
        }
        let folded = select::fold(query);
        find(&|_, name| name == query).or_else(|| find(&|_, name| select::fold(name.trim()) == folded))
    }

    /// The page an op on a node means. A layer that goes by the same name comes first, so a page
    /// and all it holds never go in the place of one layer.
    pub(super) fn whole_page(&mut self, query: &str) -> Result<Option<u64>> {
        let Some(page) = self.page(query) else { return Ok(None) };
        if self.made_as(query).is_some() || select::parse_id(query).is_some() {
            return Ok(Some(page));
        }
        self.settled()?;
        let outline = Outline::new(self.edit.file);
        let index = &self.edit.file.doc.index;
        let exact = self.area.is_none() && outline.pages().any(|(_, record, name)| index.records[record].guid == page && name == query);
        let layer = select::records(&outline, query).into_iter().any(|record| !exact || outline.facts(record).name == query);
        Ok((!layer).then_some(page))
    }

    /// Refuses what every agent on the file would feel to one that owns an area.
    pub(super) fn shared(&self, what: &str) -> Result<()> {
        match self.area {
            Some(_) => fail(format!("{what} belong to the whole file, not to your area: ask for it in your report")),
            None => Ok(()),
        }
    }

    /// The error for an op that still says "Page 1" after this script's first page became it. It
    /// is not taken to mean the new page: `rm "Page 1"` would remove what was just made.
    pub(super) fn taken_over(&self, query: &str) -> Option<Error> {
        let name = self.first_page.as_ref()?;
        let page = query.split('/').next().unwrap_or(query);
        let named = self.made.iter().any(|made| select::fold(&made.name) == select::fold(FIRST));
        let says = format!("\"{FIRST}\" was empty, so it became \"{name}\", the first page this script made: write \"{name}\", or make another page");
        (!named && select::fold(page.trim()) == select::fold(FIRST)).then_some(Error::Edit(says))
    }

    pub(super) fn new_page(&mut self, name: &str) -> Result<()> {
        self.shared("pages")?;
        if name.trim().is_empty() {
            return fail("a page needs a name");
        }
        if self.page(name).is_some() {
            return fail(format!("there is a page \"{name}\" already"));
        }
        self.settled()?;
        let index = &self.edit.file.doc.index;
        // The page a new file starts with is there to be the first one asked for.
        let pages: Vec<_> = Outline::new(self.edit.file).pages().map(|(_, record, name)| (record, name == FIRST)).collect();
        if let [(only, true)] = pages[..]
            && index.children(only).is_empty()
        {
            let guid = index.records[only].guid;
            self.edit.set(&guid.into(), vec![("name", Some(Val::Str(name.into())))]);
            self.write()?;
            self.first_page = Some(name.to_owned());
            self.done("new", guid, name.to_owned());
            return Ok(());
        }
        let Some(document) = index.records.iter().find(|record| record.ty == index.ids.document).map(|record| record.guid) else { return fail("the file has lost its document") };
        let like = Outline::new(self.edit.file).pages().next().map(|(_, record, _)| index.records[record].guid);
        let guid = self.edit.new_guid(document);
        let place = self.edit.place(document, None);
        let mut fields = base(guid, place, "CANVAS", name);
        fields.push(("transform", Some(transform(kurbo::Affine::IDENTITY))));
        // Pages of one file share the color behind them.
        if let Some(color) = like.and_then(|like| self.edit.now(like).ok()?.background_color().cloned()) {
            let parts = [("r", color.r), ("g", color.g), ("b", color.b), ("a", color.a)];
            fields.push(("backgroundColor", Some(Val::Msg(parts.map(|(name, part)| (name, Val::Num(part as f32))).to_vec()))));
            fields.push(("backgroundOpacity", Some(Val::Num(1.0))));
            fields.push(("backgroundEnabled", Some(Val::Bool(true))));
        }
        self.edit.add(guid, vec![0], fields);
        self.write()?;
        self.done("new", guid, name.to_owned());
        Ok(())
    }

    pub(super) fn rename_page(&mut self, guid: u64, pairs: &[&Word]) -> Result<()> {
        self.shared("pages")?;
        let [name] = pairs else { return fail("a page takes layers, and only its name can be set") };
        if name.key.as_deref() != Some("name") || name.prop || name.value.trim().is_empty() {
            return fail("a page takes layers, and only its name can be set");
        }
        if self.page(&name.value).is_some_and(|other| other != guid) {
            return fail(format!("there is a page \"{}\" already", name.value));
        }
        self.edit.set(&guid.into(), vec![("name", Some(Val::Str(name.value.clone())))]);
        self.write()?;
        self.done("set", guid, name.value.clone());
        Ok(())
    }

    /// Puts a page elsewhere among the pages, from 0.
    pub(super) fn move_page(&mut self, page: &str, pairs: &[&Word]) -> Result<()> {
        let Some(guid) = self.whole_page(page)? else {
            return match self.taken_over(page) {
                Some(error) => Err(error),
                None => fail(format!("say where: mv {page} in <node> at=0; only a page moves with at= alone")),
            };
        };
        self.shared("pages")?;
        let at = match pairs {
            [at] if at.key.as_deref() == Some("at") && !at.prop => at.value.parse::<usize>().ok(),
            _ => None,
        };
        let Some(at) = at else { return fail("a page moves with at= alone, its place among the pages, from 0") };
        self.settled()?;
        let index = &self.edit.file.doc.index;
        let others: Vec<u64> = Outline::new(self.edit.file).pages().map(|(_, record, _)| index.records[record].guid).filter(|&other| other != guid).collect();
        let document = index.find(guid).map_or(NO_GUID, |record| index.records[record].parent);
        let place = match at.min(others.len()) {
            0 => self.edit.place_first(document),
            at => self.edit.place(document, Some(others[at - 1])),
        };
        self.edit.set(&guid.into(), vec![("parentIndex", Some(place))]);
        self.write()?;
        let name = self.name(&guid.into())?;
        self.done("mv", guid, name);
        Ok(())
    }

    /// Deletes a page and all it holds, unless something outside it would be lost with it.
    pub(super) fn remove_page(&mut self, guid: u64) -> Result<()> {
        self.shared("pages")?;
        self.settled()?;
        let name = self.name(&guid.into())?;
        if Outline::new(self.edit.file).pages().count() < 2 {
            return fail(format!("\"{name}\" is the only page, and a file needs one: make another first, or rename it with set"));
        }
        let tree = self.edit.subtree(guid);
        let index = &self.edit.file.doc.index;
        let schema = &self.edit.file.doc.schema;
        let kept = ["VARIABLE", "VARIABLE_SET"].map(|ty| schema.enum_value(schema.definition("NodeType"), ty));
        if tree.iter().any(|&record| kept.contains(&Some(index.records[record].ty))) {
            return fail(format!("\"{name}\" holds tokens of this file: remove the layers in it instead"));
        }
        // Said by name here: on a page of many components, a count alone would not tell which.
        let inside: HashSet<u64> = tree.iter().map(|&record| index.records[record].guid).collect();
        let mut used: Vec<u64> = index.records.iter().filter(|user| inside.contains(&user.component) && !inside.contains(&user.guid)).map(|user| user.component).collect();
        let copies = used.len();
        used.sort_unstable();
        used.dedup();
        if !used.is_empty() {
            let outline = Outline::new(self.edit.file);
            let names: Vec<String> = used.iter().take(4).filter_map(|&guid| Some(format!("\"{}\" {}", outline.facts(index.find(guid)?).name, guid_string(guid)))).collect();
            let more = if used.len() > 4 { ", …" } else { "" };
            return fail(format!("\"{name}\" holds components with copies on other pages ({copies}): {}{more}. Remove those copies, or move the components with mv", names.join(", ")));
        }
        self.edit.remove(guid)?;
        self.write()?;
        self.done("rm", guid, name);
        Ok(())
    }
}
