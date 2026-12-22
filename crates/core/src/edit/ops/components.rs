//! Components placed as instances, their variants and properties, and how many copies follow one.

use std::collections::HashMap;

use kurbo::Affine;
use open_pencil_fig::index::{NO_GUID, guid_string};

use super::find::{Layer, column};
use super::tree::base;
use super::values::text_data;
use super::{Run, Word, fail};
use crate::components::{self, PropType};
use crate::edit::{Edit, encoded, field, list_of, transform, vector, without};
use crate::kiwi::{Val, patch};
use crate::page::Kind;
use crate::select;
use crate::Result;

const ASSIGNMENT: &str = "ComponentPropAssignment";

impl Run<'_, '_> {
    /// Turns a frame into a component.
    pub(super) fn define(&mut self, node: &str) -> Result<()> {
        let layer = self.own(node)?;
        if layer.kind != Kind::Frame {
            return fail(format!("only a frame becomes a component; {node} is {}", layer.kind.one()));
        }
        self.edit.set(&layer.target, vec![("type", Some(Val::Enum("SYMBOL"))), ("isSymbolPublishable", Some(Val::Bool(true)))]);
        let name = self.name(&layer.target)?;
        self.done("component", layer.target.guid, name);
        Ok(())
    }

    /// Places an instance of a component.
    pub(super) fn place(&mut self, query: &str, parent: &str, pairs: &[&Word]) -> Result<()> {
        let parent = self.container(parent)?;
        if self.edit.components_unsettled() {
            self.settled()?;
        }
        let (component, name) = self.component(query, pairs)?;
        let guid = self.edit.new_guid(parent);
        if self.edit.touches(component) {
            self.write()?;
        }
        let place = self.edit.place(parent, None);
        let size = self.edit.now(component)?.size().map_or((0.0, 0.0), |size| (size.x as f32, size.y as f32));
        let mut fields = base(guid, place, "INSTANCE", &name);
        fields.push(("size", Some(vector(size.0, size.1))));
        fields.push(("transform", Some(transform(Affine::IDENTITY))));
        fields.push(("symbolData", Some(Val::Msg(vec![("symbolID", Val::Guid(component))]))));
        self.edit.add(guid, vec![0], fields);
        let column = column(self.edit.now(component)?.stack_mode());
        let layer = Layer { column, ..self.record(guid)? };
        let axes = self.axes(component)?;
        let rest: Vec<&Word> = pairs.iter().filter(|word| !axes.contains(word.key.as_ref().unwrap_or(&word.value))).copied().collect();
        self.apply(&layer, &rest, false)?;
        self.edit.touch(guid);
        let named = self.name(&layer.target)?;
        self.done("use", guid, named);
        Ok(())
    }

    /// The names of the variant choices a component is one answer to.
    fn axes(&self, component: u64) -> Result<Vec<String>> {
        let set = components::list(self.edit.file)?.into_iter().find(|set| set.variants.iter().any(|variant| variant.guid == component));
        Ok(set.map_or_else(Vec::new, |set| set.axes.into_iter().map(|axis| axis.name).collect()))
    }

    /// The component a query names, alone or after its page, its variant chosen by the pairs that name an axis.
    fn component(&self, query: &str, pairs: &[&Word]) -> Result<(u64, String)> {
        let list = components::list(self.edit.file)?;
        let id = select::parse_id(query).or_else(|| self.made_as(query));
        let folded = select::fold(query);
        let mut found: Vec<&components::Component> = list.iter().filter(|c| Some(c.guid) == id || c.name == query).collect();
        if found.is_empty() {
            found = list.iter().filter(|c| select::fold(&c.name) == folded || c.variants.iter().any(|variant| Some(variant.guid) == id)).collect();
        }
        if found.is_empty() {
            found = list.iter().filter(|c| select::ends_path(&select::fold(&format!("{}/{}", c.page_name, c.name)), &folded)).collect();
        }
        let component = match found[..] {
            [one] => one,
            [] => return Err(select::unknown("component", query, list.iter().map(|c| c.name.as_str()))),
            _ => return Err(select::ambiguous(query, found.iter().map(|c| format!("{}  {}", c.id(), c.name)).collect())),
        };
        if !component.is_set {
            return Ok((component.guid, component.name.clone()));
        }
        let start = component.variants.iter().position(|variant| Some(variant.guid) == id).unwrap_or(0);
        let Some(first) = component.variants.get(start) else { return fail(format!("{query} has no variants")) };
        let mut wanted = first.values.clone();
        for word in pairs {
            let key = word.key.as_deref().unwrap_or_default();
            if let Some(at) = component.axes.iter().position(|axis| axis.name == key) {
                let values = &component.axes[at].values;
                let value = values.iter().find(|value| select::fold(value) == select::fold(&word.value));
                wanted[at] = value.ok_or_else(|| select::unknown(key, &word.value, values.iter().map(String::as_str)))?.clone();
            }
        }
        match component.variants.iter().find(|variant| variant.values == wanted) {
            Some(variant) => Ok((variant.guid, component.name.clone())),
            None => {
                let pairs: Vec<String> = component.axes.iter().zip(&wanted).map(|(axis, value)| format!("{}={value}", axis.name)).collect();
                fail(format!("{} has no variant {}", component.name, pairs.join(", ")))
            }
        }
    }

    /// Sets a component property on an instance: a variant, a text, a switch or a swap. False
    /// when the component has none by that name.
    pub(super) fn property(&mut self, layer: &Layer, name: &str, value: &str) -> Result<bool> {
        if layer.kind != Kind::Instance || !layer.target.inside.is_empty() {
            return fail(format!("\"{name}\" would be a component property, and this is no instance of its own"));
        }
        let guid = layer.target.guid;
        let data = self.edit.now(guid)?;
        let Some(symbol) = data.symbol_data().and_then(|data| data.symbol_id.as_ref()).map(|id| id.packed()) else { return fail("the instance has lost its component") };
        let list = components::list(self.edit.file)?;
        let Some(component) = list.iter().find(|c| c.guid == symbol || c.variants.iter().any(|variant| variant.guid == symbol)) else {
            return fail("the instance's component is not in this file");
        };
        if component.axes.iter().any(|axis| axis.name == name) {
            self.choose(layer, symbol, name, value)?;
            return Ok(true);
        }
        let plain = |name: &str| select::fold(name.split('#').next().unwrap_or(name));
        let Some(property) = component.properties.iter().find(|property| property.name == name || plain(&property.name) == plain(name)) else {
            return Ok(false);
        };
        let assigned = match property.ty {
            PropType::Text => ("textValue", text_data(value)),
            PropType::Bool => ("boolValue", Val::Bool(matches!(value, "true" | "yes" | "on"))),
            PropType::Swap => ("guidValue", Val::Guid(self.component(value, &[])?.0)),
            _ => return fail(format!("\"{name}\" cannot be set from here")),
        };
        let schema = &self.edit.file.doc.schema;
        let saved = self.edit.list(guid, &[("componentPropAssignments", ASSIGNMENT)])?;
        let mut kept = without(schema, ASSIGNMENT, saved, "defID", &encoded(schema, "GUID", &Val::Guid(property.id))?)?;
        kept.push(encoded(schema, ASSIGNMENT, &Val::Msg(vec![("defID", Val::Guid(property.id)), ("value", Val::Msg(vec![assigned]))]))?);
        self.edit.set(&layer.target, vec![("componentPropAssignments", Some(Val::Raw(list_of(&kept))))]);
        self.edit.touch(layer.target.clone());
        Ok(true)
    }

    /// Swaps an instance's variant for the one that differs from it in one axis.
    fn choose(&mut self, layer: &Layer, now: u64, axis: &str, value: &str) -> Result<()> {
        let word = Word { key: Some(axis.into()), prop: true, quoted: true, value: value.into() };
        let (variant, _) = self.component(&guid_string(now), &[&word])?;
        let doc = &self.edit.file.doc;
        let bytes = self.edit.now_bytes(layer.target.guid)?;
        let definition = doc.schema.definition("SymbolData").unwrap_or_default();
        let saved = field(&doc.schema, doc.index.ids.node_change, &bytes, "symbolData")?.map_or_else(|| vec![0], |range| bytes[range].to_vec());
        let swapped = patch(&doc.schema, definition, &saved, &[("symbolID", Some(Val::Guid(variant)))])?;
        self.edit.set(&layer.target, vec![("symbolData", Some(Val::Raw(swapped))), ("derivedSymbolData", None)]);
        self.edit.touch(layer.target.clone());
        Ok(())
    }
}

/// How many instances show each layer's component, through other components too: what an edit to
/// it reaches. Layers in no component count none.
pub(super) fn copies(edit: &Edit, layers: &[u64]) -> Vec<usize> {
    let index = &edit.file.doc.index;
    let component = |guid: u64| {
        let mut at = index.find(guid);
        for _ in 0..256 {
            let record = &index.records[at?];
            if record.ty == index.ids.symbol {
                return Some(record.guid);
            }
            at = index.find(record.parent);
        }
        None
    };
    let homes: Vec<Option<u64>> = layers.iter().map(|&layer| component(layer)).collect();
    if homes.iter().all(Option::is_none) {
        return vec![0; layers.len()];
    }
    let mut users: HashMap<u64, Vec<Option<u64>>> = HashMap::new();
    for record in index.records.iter().filter(|record| record.ty == index.ids.instance && record.component != NO_GUID) {
        users.entry(record.component).or_default().push(component(record.guid));
    }
    fn count(component: u64, users: &HashMap<u64, Vec<Option<u64>>>, known: &mut HashMap<u64, usize>) -> usize {
        if let Some(&known) = known.get(&component) {
            return known;
        }
        // A damaged file's loop counts once.
        known.insert(component, 0);
        let total = users.get(&component).into_iter().flatten().fold(0usize, |sum, home| sum.saturating_add(1).saturating_add(home.map_or(0, |home| count(home, users, known))));
        known.insert(component, total);
        total
    }
    let mut known = HashMap::new();
    homes.into_iter().map(|home| home.map_or(0, |home| count(home, &users, &mut known))).collect()
}
