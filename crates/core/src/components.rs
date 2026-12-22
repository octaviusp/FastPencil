//! The reusable components of a file, read from its index and their own records: no page is
//! built to list them.

use open_pencil_fig::index::{GuidMap, NO_GUID, RecordFlags, RecordId, Value, guid_string};
use open_pencil_fig::model::{ComponentPropDef, ComponentPropType, NodeChange};

use crate::select::Outline;
use crate::{FigFile, Result};

/// One choice a variant set offers, and the values its components give it.
#[derive(Debug, Clone, PartialEq)]
pub struct Axis {
    pub name: String,
    pub values: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PropType {
    Text,
    Bool,
    Swap,
    Slot,
}

impl PropType {
    pub fn label(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Bool => "bool",
            Self::Swap => "swap",
            Self::Slot => "slot",
        }
    }
}

/// A component property other than a variant.
#[derive(Debug, Clone)]
pub struct Property {
    pub id: u64,
    pub name: String,
    pub ty: PropType,
    pub default: Option<String>,
}

/// One component of a set, or the component itself where it is in none.
#[derive(Debug, Clone)]
pub struct Variant {
    pub record: RecordId,
    pub guid: u64,
    /// One value per axis, in the axes' order.
    pub values: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Component {
    pub record: RecordId,
    pub guid: u64,
    pub name: String,
    /// The page it is on; `None` for a library copy the file keeps for its instances.
    pub page: Option<usize>,
    pub page_name: String,
    pub size: (f32, f32),
    pub is_set: bool,
    pub axes: Vec<Axis>,
    pub properties: Vec<Property>,
    pub variants: Vec<Variant>,
    pub uses: usize,
    pub description: String,
}

impl Component {
    pub fn id(&self) -> String {
        guid_string(self.guid)
    }

    /// The slash prefix designers group components by, and the name under it.
    pub fn group(&self) -> (&str, &str) {
        self.name.rsplit_once('/').map_or(("", &self.name), |(group, name)| (group.trim(), name.trim()))
    }
}

/// How many instance records place each component.
fn uses(file: &FigFile) -> GuidMap<u64, usize> {
    let index = &file.doc.index;
    let mut uses = GuidMap::default();
    for record in index.records.iter().filter(|record| record.ty == index.ids.instance && record.component != NO_GUID) {
        *uses.entry(record.component).or_insert(0) += 1;
    }
    uses
}

fn prop_type(def: &ComponentPropDef) -> Option<PropType> {
    match def.r#type.as_ref()? {
        ComponentPropType::Text => Some(PropType::Text),
        ComponentPropType::Bool => Some(PropType::Bool),
        ComponentPropType::InstanceSwap => Some(PropType::Swap),
        ComponentPropType::Slot => Some(PropType::Slot),
        _ => None,
    }
}

fn default_of(file: &FigFile, ty: PropType, value: &Value) -> Option<String> {
    match ty {
        PropType::Bool => value.boolean.map(|on| on.to_string()),
        PropType::Text => value.text.map(|span| String::from_utf8_lossy(&file.doc.message[span.range()]).into_owned()),
        PropType::Swap => (value.component != NO_GUID).then(|| guid_string(value.component)),
        PropType::Slot => None,
    }
}

fn properties(file: &FigFile, record: RecordId, decoded: &NodeChange) -> Vec<Property> {
    let index = &file.doc.index;
    let definitions = &index.definitions[index.records[record].definitions.range()];
    let read = |def: &ComponentPropDef| {
        let id = def.id.as_ref()?.packed();
        let ty = prop_type(def)?;
        let initial = definitions.iter().find(|definition| definition.id == id).and_then(|definition| definition.initial);
        let default = initial.and_then(|value| default_of(file, ty, &value));
        (def.is_deleted != Some(true)).then(|| Property { id, name: def.name.clone().unwrap_or_default(), ty, default })
    };
    decoded.component_prop_defs().into_iter().flatten().filter_map(read).collect()
}

/// `Size=Small, State=Hover` as Figma names the components of a set.
fn named_values(name: &str) -> Vec<(&str, &str)> {
    name.split(',').filter_map(|part| part.split_once('=')).map(|(axis, value)| (axis.trim(), value.trim())).collect()
}

struct Reading<'a> {
    outline: Outline<'a>,
    uses: GuidMap<u64, usize>,
}

impl Reading<'_> {
    /// A set's axes and the value each of its components gives them.
    fn variants(&self, set: RecordId, decoded: &NodeChange) -> Result<(Vec<Axis>, Vec<Variant>)> {
        let file = self.outline.file;
        let index = &file.doc.index;
        let mut axes: Vec<(u64, Axis)> = decoded
            .component_prop_defs()
            .into_iter()
            .flatten()
            .filter(|def| def.r#type == Some(ComponentPropType::Variant) && def.is_deleted != Some(true))
            .filter_map(|def| Some((def.id.as_ref()?.packed(), Axis { name: def.name.clone()?, values: Vec::new() })))
            .collect();
        let mut found = Vec::new();
        for child in self.outline.children(set).filter(|&child| index.records[child].ty == index.ids.symbol) {
            let symbol = file.doc.record(child)?;
            let name = symbol.name().map_or("", String::as_str);
            let by_name = named_values(name);
            if axes.is_empty() {
                axes = by_name.iter().map(|(axis, _)| (NO_GUID, Axis { name: (*axis).to_owned(), values: Vec::new() })).collect();
            }
            let specs = symbol.variant_prop_specs();
            let values = axes
                .iter()
                .map(|(id, axis)| {
                    let spec = specs.into_iter().flatten().find(|spec| spec.prop_def_id.as_ref().is_some_and(|g| g.packed() == *id));
                    let named = by_name.iter().find(|(name, _)| *name == axis.name).map(|(_, value)| (*value).to_owned());
                    spec.and_then(|spec| spec.value.clone()).or(named).unwrap_or_default()
                })
                .collect::<Vec<_>>();
            found.push(Variant { record: child, guid: index.records[child].guid, values });
        }
        let mut axes: Vec<Axis> = axes.into_iter().map(|(_, axis)| axis).collect();
        for (at, axis) in axes.iter_mut().enumerate() {
            for variant in &found {
                if !axis.values.contains(&variant.values[at]) {
                    axis.values.push(variant.values[at].clone());
                }
            }
        }
        Ok((axes, found))
    }

    fn component(&self, record: RecordId, is_set: bool) -> Result<Component> {
        let file = self.outline.file;
        let guid = file.doc.index.records[record].guid;
        let decoded = file.doc.record(record)?;
        let facts = self.outline.facts(record);
        let (axes, variants) = if is_set {
            self.variants(record, &decoded)?
        } else {
            (Vec::new(), vec![Variant { record, guid, values: Vec::new() }])
        };
        let used = |guid: u64| self.uses.get(&guid).copied().unwrap_or(0);
        let page = self.outline.page_of(record);
        let visible = page.and_then(|at| self.outline.pages().find(|&(n, ..)| n == at));
        Ok(Component {
            record,
            guid,
            name: facts.name.to_owned(),
            page: visible.map(|(at, ..)| at),
            page_name: visible.map_or_else(String::new, |(.., name)| name.to_owned()),
            size: facts.size,
            is_set,
            properties: properties(file, record, &decoded),
            uses: variants.iter().map(|variant| used(variant.guid)).sum(),
            axes,
            variants,
            description: decoded.symbol_description().cloned().unwrap_or_default(),
        })
    }
}

/// Every component and variant set, in page and name order. Library copies nothing places are
/// left out.
pub fn list(file: &FigFile) -> Result<Vec<Component>> {
    let index = &file.doc.index;
    let reading = Reading { outline: Outline::new(file), uses: uses(file) };
    let is_set = |record: RecordId| index.records[record].flags.contains(RecordFlags::STATE_GROUP);
    let mut found = Vec::new();
    for (record, entry) in index.records.iter_enumerated() {
        let set = is_set(record);
        let single = entry.ty == index.ids.symbol && !reading.outline.parent(record).is_some_and(is_set);
        if !set && !single {
            continue;
        }
        let component = reading.component(record, set)?;
        if component.page.is_some() || component.uses > 0 {
            found.push(component);
        }
    }
    found.sort_by(|a, b| (a.page, &a.name, a.guid).cmp(&(b.page, &b.name, b.guid)));
    Ok(found)
}
