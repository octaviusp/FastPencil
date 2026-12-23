//! From a query to a layer: ids, names, paths and `@1`, within the area the script keeps to.

use kurbo::Affine;
use open_pencil_fig::index::{NO_GUID, RecordFlags, guid_string};
use open_pencil_fig::model::{NodeType, StackMode};
use open_pencil_scene_graph::bindings::Field;

use super::words::numbered;
use super::{Run, fail};
use crate::edit::Target;
use crate::page::{self, Kind, Page};
use crate::select::{self, Outline};
use crate::Result;

/// What an edit needs to know of a layer, from its record or from the instance it is in.
pub(super) struct Layer {
    pub target: Target,
    /// The address and the name of a layer inside a copy.
    pub seen: Option<(String, String)>,
    pub kind: Kind,
    pub column: Option<bool>,
    pub parent_column: Option<bool>,
    pub local: Affine,
    pub family: String,
    pub style: String,
    /// Properties a variable sets in the component this is a copy of, which an override has to
    /// clear by name.
    pub bound: Vec<&'static str>,
    /// The component it shows, when it is a copy.
    pub component: Option<u64>,
}

pub(super) fn column(mode: Option<&StackMode>) -> Option<bool> {
    match mode? {
        StackMode::Horizontal => Some(false),
        StackMode::Vertical => Some(true),
        _ => None,
    }
}

impl Run<'_, '_> {
    pub(super) fn built(&mut self) -> Result<()> {
        if self.edit.outdated(None) {
            self.write()?;
        }
        if self.pages.is_none() {
            let count = self.edit.file.doc.index.pages.len();
            let built: Result<Vec<Page>> = (0..count).map(|at| page::build(self.edit.file, &self.edit.variables, at)).collect();
            self.pages = Some(built?);
        }
        Ok(())
    }

    /// As [`numbered`], unless the op means a layer that has this very name.
    pub(super) fn numbered<'q>(&self, query: &'q str) -> Option<(usize, Option<&'q str>)> {
        numbered(query).filter(|_| !self.literal.iter().any(|name| name == query))
    }

    /// Whether a layer is called `@1`, or the `@1` that `@1/Label` starts from.
    pub(super) fn goes_by(&mut self, query: &str) -> bool {
        let file = &*self.edit.file;
        let names = self.numerals.get_or_insert_with(|| {
            let outline = Outline::new(file);
            let names = file.doc.index.records.iter().filter_map(|record| Some(outline.facts(file.doc.index.find(record.guid)?).name));
            names.filter(|name| name.starts_with('@') && numbered(name).is_some()).map(str::to_owned).collect()
        });
        let head = query.split('/').next().unwrap_or(query);
        names.iter().map(String::as_str).chain(self.made.iter().map(|made| made.name.as_str())).any(|name| name == query || name == head)
    }

    /// The layer or page `@1` stands for, when this call has made it.
    pub(super) fn made_as(&self, query: &str) -> Option<u64> {
        match self.numbered(query)? {
            (number, None) => self.ids.get(number.checked_sub(1)?).copied(),
            _ => None,
        }
    }

    pub(super) fn find(&mut self, query: &str) -> Result<(Target, Option<(usize, u32)>)> {
        let made = self.numbered(query);
        if let Some((_, None)) = made {
            return match self.made_as(query) {
                Some(guid) => Ok((guid.into(), None)),
                None => fail(format!("{query} is not made yet: this call has made {} so far, and set makes none", self.ids.len())),
            };
        }
        // `@1/Label` is the layer Label in the first one made, `1:32/Label` the one in that layer.
        if let Some((from, rest)) = query.split_once('/').filter(|(from, _)| made.is_some() || select::parse_id(from).is_some()) {
            let (whole, _) = self.find(from)?;
            // What is inside a copy has no record of its own, so only the built page has it.
            if self.record(whole.guid).is_ok_and(|layer| layer.kind == Kind::Instance) {
                self.built()?;
                let pages = self.pages.as_deref().unwrap_or_default();
                let (page, node) = select::find_in(pages, &format!("{}/{rest}", guid_string(whole.guid)), None)?;
                return Ok((Target::of(self.edit.file, &pages[page], node), Some((page, node))));
            }
            let area = self.area.replace(whole.guid);
            let found = self.find(rest);
            self.area = area;
            return found;
        }
        if let Some(guid) = select::parse_id(query)
            && self.edit.record(guid).is_some()
        {
            if !self.within(guid) {
                return fail(format!("{query} is outside your area"));
            }
            return Ok((guid.into(), None));
        }
        if let Some(guid) = self.unwritten(query) {
            return Ok((guid.into(), None));
        }
        self.settled()?;
        let outline = Outline::new(self.edit.file);
        let index = &self.edit.file.doc.index;
        let mut records = select::records(&outline, query);
        records.retain(|&record| self.within(index.records[record].guid));
        // A component comes before the instances that share its name.
        let mut defined = records.iter().filter(|&&record| index.records[record].ty == index.ids.symbol || index.records[record].flags.contains(RecordFlags::STATE_GROUP));
        let one = match (&records[..], defined.next(), defined.next()) {
            ([record], ..) | (_, Some(record), None) => Some(*record),
            _ => None,
        };
        if let Some(record) = one {
            return Ok((index.records[record].guid.into(), None));
        }
        self.built()?;
        let pages = self.pages.as_deref().unwrap_or_default();
        let (page, node) = select::find_in(pages, query, self.area).map_err(|error| match self.taken_over(query) {
            Some(told) => told,
            None if error.to_string().starts_with("no layer") && self.page(query).is_some() => crate::Error::Edit(format!("{query} is a page: name a layer in it")),
            None => error,
        })?;
        Ok((Target::of(self.edit.file, &pages[page], node), Some((page, node))))
    }

    /// The one layer a name means, counting those this script made that the file does not list yet.
    /// Writing them first would lay out the page again for every op that says a name.
    fn unwritten(&self, query: &str) -> Option<u64> {
        if self.fresh.is_empty() || self.stirred {
            return None;
        }
        let index = &self.edit.file.doc.index;
        let ranks = select::ranked(&Outline::new(self.edit.file), query);
        let mut ranks = ranks.map(|records| records.into_iter().map(|record| index.records[record].guid).collect::<Vec<u64>>());
        let folded = select::fold(query);
        for (guid, name) in &self.fresh {
            let path = || {
                // The document, last of those above, is in no path.
                let above = self.edit.above(*guid).into_iter().rev().skip(1);
                above.filter_map(|guid| self.name(&guid.into()).ok()).collect::<Vec<_>>().join("/")
            };
            if let Some(rank) = select::rank(query, &folded, name, path) {
                ranks[rank].push(*guid);
            }
        }
        let mut best = ranks.into_iter().find(|list| !list.is_empty()).unwrap_or_default();
        best.retain(|&guid| self.within(guid));
        // What several layers answer to is for the whole file to tell.
        match best[..] {
            [guid] => Some(guid),
            _ => None,
        }
    }

    pub(super) fn layer(&mut self, query: &str) -> Result<Layer> {
        let (mut target, mut built) = self.find(query)?;
        if !target.inside.is_empty() && self.edit.outdated(Some(&target)) {
            self.write()?;
            (target, built) = self.find(query)?;
        }
        if let (false, Some((page, node))) = (target.inside.is_empty(), built) {
            let page = &self.pages.as_deref().unwrap_or_default()[page];
            let at = node;
            let node = &page.nodes[node as usize];
            let above = page.nodes.get(node.parent as usize);
            let style = node.text.as_ref().map(|text| &text.style);
            return Ok(Layer {
                target,
                seen: Some((page.address(at), node.name.clone())),
                kind: node.kind,
                column: node.layout.as_ref().map(|layout| layout.column),
                parent_column: above.and_then(|above| above.layout.as_ref()).map(|layout| layout.column),
                local: node.local,
                family: style.map_or_else(String::new, |style| style.family.clone()),
                style: style.map_or_else(String::new, |style| style.style.clone()),
                bound: node.vars.iter().map(|(property, _)| *property).collect(),
                component: Some(node.component).filter(|&component| component != NO_GUID),
            });
        }
        self.record(target.guid)
    }

    pub(super) fn record(&self, guid: u64) -> Result<Layer> {
        let record = self.edit.now(guid)?;
        let kind = match record.r#type() {
            Some(NodeType::Canvas) => return fail("a page takes layers but has no properties to edit"),
            // The document, variables and other records that are not drawn have no size.
            _ if record.size().is_none() => return fail(format!("{} is not a layer", guid_string(guid))),
            Some(NodeType::Symbol) => Kind::Component,
            Some(NodeType::Instance) => Kind::Instance,
            Some(NodeType::Text) => Kind::Text,
            Some(NodeType::Frame) if record.is_state_group() == Some(true) => Kind::ComponentSet,
            Some(NodeType::Frame) if record.resize_to_fit() == Some(true) => Kind::Group,
            Some(NodeType::Frame) => Kind::Frame,
            Some(NodeType::Ellipse) => Kind::Ellipse,
            Some(NodeType::Rectangle | NodeType::RoundedRectangle) => Kind::Rect,
            _ => Kind::Vector,
        };
        let parent = record.parent_index().map(|index| index.guid.packed());
        let above = parent.and_then(|parent| self.edit.now(parent).ok());
        let component = if kind == Kind::Instance { self.edit.component_of(guid) } else { None };
        // An instance runs as its component does unless it says otherwise.
        let mut own = column(record.stack_mode());
        if kind == Kind::Instance && own.is_none() {
            own = component.and_then(|component| self.edit.now(component).ok()).and_then(|component| column(component.stack_mode()));
        }
        let font = record.font_name();
        Ok(Layer {
            target: guid.into(),
            seen: None,
            kind,
            column: own,
            parent_column: above.and_then(|above| column(above.stack_mode())),
            local: record.transform().map_or(Affine::IDENTITY, |m| Affine::new([m.m00, m.m10, m.m01, m.m11, m.m02, m.m12])),
            family: font.map_or_else(|| "Inter".into(), |font| font.family.clone()),
            style: font.map_or_else(|| "Regular".into(), |font| font.style.clone()),
            bound: component.map_or_else(Vec::new, |component| self.bound_in(component)),
            component,
        })
    }

    /// The properties a variable sets in a component.
    fn bound_in(&self, component: u64) -> Vec<&'static str> {
        let Ok(component) = self.edit.now(component) else { return Vec::new() };
        // Also those of a library's variables, which a record names by a key and not by an id.
        let maps = [component.variable_consumption_map(), component.parameter_consumption_map()];
        let entries = maps.into_iter().flatten().flat_map(|map| map.entries.iter().flatten());
        entries.filter_map(|entry| Some(Field::from_kiwi(entry.variable_field.as_ref()?)?.name())).collect()
    }

    /// A layer with a record of its own, for what cannot happen inside an instance.
    pub(super) fn own(&mut self, query: &str) -> Result<Layer> {
        let layer = self.layer(query)?;
        if !layer.target.inside.is_empty() {
            return fail(format!("{query} is inside an instance: edit its component, or hide it with set {query} visible=false"));
        }
        Ok(layer)
    }

    /// Whether a layer is in the area this script must stay in.
    pub(super) fn within(&self, guid: u64) -> bool {
        self.area.is_none_or(|area| self.edit.above(guid).contains(&area))
    }

    /// A layer to move, copy or remove, which the area itself is not.
    pub(super) fn inner(&mut self, query: &str) -> Result<Layer> {
        let layer = self.own(query)?;
        if self.area == Some(layer.target.guid) {
            return fail("your area stays: change the layers in it");
        }
        Ok(layer)
    }

    /// The page or layer that new layers go in.
    pub(super) fn container(&mut self, query: &str) -> Result<u64> {
        if self.area.is_none()
            && let Some(page) = self.page(query)
        {
            return Ok(page);
        }
        let layer = self.own(query)?;
        match layer.kind {
            Kind::Instance => fail(format!("{query} is an instance: put the layer in its component")),
            kind if kind.holds_children() => Ok(layer.target.guid),
            kind => fail(format!("{query} is {}, which holds no layers", kind.one())),
        }
    }
}
