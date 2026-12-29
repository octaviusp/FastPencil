//! What follows a token or a mode. Copies resolve their variables when they are read, but the
//! format saves the resolved value in a layer's own record, and sizes everywhere. So a script
//! notes what each bound layer shows before it changes a token or a mode, and at its end brings
//! up to date only those that show something else.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

use open_pencil_fig::expand::OccurrenceId;
use open_pencil_fig::index::{NO_GUID, RecordId, guid_string};
use open_pencil_fig::kiwi::{DefinitionKind, Reader, Schema};
use open_pencil_fig::model::{AssetRef, NodeChange, NodeType, VariableData};
use open_pencil_scene_graph::Variables;
use open_pencil_scene_graph::bindings::{self, Field, PaintList};
use open_pencil_scene_graph::variables::{Color, Literal, Memo, VariableType};

use super::{Run, Shelf};
use crate::edit::{Edit, Fields, Target, damaged, field, items, list_of};
use crate::kiwi::{Val, encode, patch};
use crate::{FigFile, Result};

/// What a variable sets on a layer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Slot {
    Paint(PaintList, usize),
    /// A color of a gradient.
    Stop(PaintList, usize, usize),
    /// A field, and whether it takes the value as it is or through an expression.
    Field(Field, bool),
}

/// What each binding of a layer gives it, in the modes it is in.
pub(super) type Shown = Vec<(Slot, Option<Literal>)>;

/// What every bound layer showed, with those in copies only when a size may change: a color in
/// a copy is resolved when it is read.
pub(super) struct Before {
    shown: HashMap<Target, Shown>,
    copies: bool,
}

struct Bound {
    target: Target,
    text: bool,
    shown: Shown,
}

/// Records by the key a library publishes them under, which files made in Figma name them by.
pub(super) struct Keys<'a>(HashMap<&'a [u8], u64>);

impl<'a> Keys<'a> {
    pub(super) fn of(file: &'a FigFile) -> Self {
        let doc = &file.doc;
        Self(doc.index.records.iter().filter_map(|record| Some((&doc.message[record.key?.range()], record.guid))).collect())
    }

    pub(super) fn find(&self, asset: Option<&AssetRef>) -> Option<u64> {
        self.0.get(asset?.key.as_deref()?.as_bytes()).copied()
    }

    fn variable(&self, data: Option<&VariableData>) -> Option<String> {
        let alias = data?.value.as_deref()?.alias.as_deref()?;
        let own = alias.guid.as_ref().map(|guid| guid.packed()).filter(|&guid| guid != NO_GUID);
        own.or_else(|| self.find(alias.asset_ref.as_deref())).map(guid_string)
    }

    /// The collections a record picks a mode of, and which.
    pub(super) fn modes(&self, record: &NodeChange) -> Vec<(Option<u64>, Option<u64>)> {
        let entries = record.variable_mode_by_set_map().and_then(|map| map.entries.as_ref()).into_iter().flatten();
        let read = entries.map(|entry| {
            let set = entry.variable_set_id.as_deref().and_then(|set| set.guid.as_ref().map(|guid| guid.packed()).or_else(|| self.find(set.asset_ref.as_deref())));
            (set, entry.variable_mode_id.as_ref().map(|mode| mode.packed()))
        });
        read.collect()
    }
}

/// The bound layers of some pages, by the page.
type Pages = Vec<(usize, Vec<Bound>)>;

/// Every layer of some pages bound to a variable, with what it shows.
fn all(file: &FigFile, variables: &Variables, pages: &[usize], copies: bool) -> Result<Vec<Bound>> {
    let next = AtomicUsize::new(0);
    let work = || {
        let mut found = Pages::new();
        while let Some(&at) = pages.get(next.fetch_add(1, Ordering::Relaxed)) {
            found.push((at, on_page(file, variables, at, copies)?));
        }
        Ok(found)
    };
    let threads = std::thread::available_parallelism().map_or(1, usize::from).min(pages.len());
    let parts: Vec<Result<Pages>> = std::thread::scope(|scope| {
        let workers: Vec<_> = (1..threads).map(|_| scope.spawn(work)).collect();
        let first = work();
        let rest = workers.into_iter().map(|worker| worker.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)));
        std::iter::once(first).chain(rest).collect()
    });
    let mut found = Vec::new();
    for part in parts {
        found.extend(part?);
    }
    found.sort_by_key(|(at, _)| *at);
    Ok(found.into_iter().flat_map(|(_, bound)| bound).collect())
}

fn on_page(file: &FigFile, variables: &Variables, at: usize, copies: bool) -> Result<Vec<Bound>> {
    let doc = &file.doc;
    let keys = Keys::of(file);
    let expansion = doc.expand_page(at).ok_or(open_pencil_fig::Error::NoOccurrence)?;
    let values = doc.properties(&expansion)?;
    let mut found = Vec::new();
    // The modes each layer is in, shared with those that set none, and what is resolved in them.
    type Modes = Rc<HashMap<String, String>>;
    let mut modes: Vec<Modes> = Vec::with_capacity(expansion.occurrences.len());
    let mut memos: HashMap<*const HashMap<String, String>, Memo> = HashMap::new();
    let is_instance = |record: RecordId| doc.index.records[record].ty == doc.index.ids.instance;
    // The instances each layer is in, outermost first.
    let mut within: Vec<Rc<Vec<u64>>> = Vec::with_capacity(expansion.occurrences.len());
    for (occurrence, place) in expansion.occurrences.iter_enumerated() {
        let parent = (place.parent != OccurrenceId::NONE).then_some(place.parent.0 as usize);
        let around = match parent {
            Some(parent) if is_instance(expansion.occurrences[place.parent].record) => {
                let holder = doc.index.records[expansion.occurrences[place.parent].record].guid;
                Rc::new(within[parent].iter().copied().chain([holder]).collect())
            }
            Some(parent) => Rc::clone(&within[parent]),
            None => Rc::default(),
        };
        within.push(Rc::clone(&around));
        let above = parent.map_or_else(Modes::default, |parent| Rc::clone(&modes[parent]));
        if !copies && !around.is_empty() {
            modes.push(above);
            continue;
        }
        let record = values.of(occurrence)?;
        let set: Vec<(String, String)> = keys.modes(&record).into_iter().filter_map(|(set, mode)| Some((guid_string(set?), guid_string(mode?)))).collect();
        let here = if set.is_empty() { above } else { Rc::new(above.iter().map(|(set, mode)| (set.clone(), mode.clone())).chain(set).collect()) };
        modes.push(Rc::clone(&here));
        let mut slots: Vec<(Slot, String)> = Vec::new();
        for binding in &bindings::bindings(&record) {
            let slot = match binding.target {
                bindings::Target::Paint { list, index } => Slot::Paint(list, index),
                bindings::Target::Field(field) => Slot::Field(field, binding.multiplier == 1.0),
                bindings::Target::Effect { .. } => continue,
            };
            slots.push((slot, binding.variable.clone()));
        }
        for list in PaintList::ALL {
            for (index, paint) in list.of(&record).into_iter().flatten().enumerate() {
                let stops = paint.stops_var.iter().flatten().enumerate();
                slots.extend(stops.filter_map(|(stop, value)| Some((Slot::Stop(list, index, stop), keys.variable(value.color_var.as_deref())?))));
            }
        }
        if slots.is_empty() || place.record == doc.index.pages[at] {
            continue;
        }
        let memo = memos.entry(Rc::as_ptr(&here)).or_default();
        let pick = |collection: &str| here.get(collection).cloned().unwrap_or_else(|| variables.default_mode(collection).to_owned());
        let shown = slots.into_iter().map(|(slot, variable)| (slot, variables.resolve_in(&variable, &pick, memo))).collect();
        let target = Target::within(file, &around, doc.index.records[place.record].guid);
        found.push(Bound { target, text: record.r#type() == Some(&NodeType::Text), shown });
    }
    Ok(found)
}

/// An encoded item with another `color`. A stop is a struct, which holds every field in order,
/// or a message, as the one with its variable is.
fn recolored(schema: &Schema, definition: usize, item: &[u8], color: Val) -> Result<Vec<u8>> {
    let of = &schema.definitions[definition];
    if of.kind != DefinitionKind::Struct {
        return patch(schema, definition, item, &[("color", Some(color))]);
    }
    let mut reader = Reader::new(item);
    let mut out = Vec::with_capacity(item.len());
    for field in &of.fields {
        let start = reader.position;
        reader.skip_typed(schema, field.ty, field.is_array).map_err(|_| open_pencil_fig::Error::Message)?;
        match &*field.name {
            "color" => encode(schema, field.ty, false, &color, &mut out)?,
            _ => out.extend_from_slice(&item[start..reader.position]),
        }
    }
    Ok(out)
}

/// The fields [`saved`] knows.
const ALL_SAVED: [Field; 14] = [
    Field::CornerRadius,
    Field::TopLeftRadius,
    Field::TopRightRadius,
    Field::BottomLeftRadius,
    Field::BottomRightRadius,
    Field::StrokeWeight,
    Field::ItemSpacing,
    Field::CounterAxisSpacing,
    Field::PaddingTop,
    Field::PaddingRight,
    Field::PaddingBottom,
    Field::PaddingLeft,
    Field::FontSize,
    Field::Opacity,
];

/// The field a number is saved in.
fn saved(field: Field) -> Option<&'static str> {
    Some(match field {
        Field::CornerRadius => "cornerRadius",
        Field::TopLeftRadius => "rectangleTopLeftCornerRadius",
        Field::TopRightRadius => "rectangleTopRightCornerRadius",
        Field::BottomLeftRadius => "rectangleBottomLeftCornerRadius",
        Field::BottomRightRadius => "rectangleBottomRightCornerRadius",
        Field::StrokeWeight => "strokeWeight",
        Field::ItemSpacing => "stackSpacing",
        Field::CounterAxisSpacing => "stackCounterSpacing",
        Field::PaddingTop => "stackVerticalPadding",
        Field::PaddingRight => "stackPaddingRight",
        Field::PaddingBottom => "stackPaddingBottom",
        Field::PaddingLeft => "stackHorizontalPadding",
        Field::FontSize => "fontSize",
        Field::Opacity => "opacity",
        _ => return None,
    })
}

const CORNERS: [&str; 4] = ["rectangleTopLeftCornerRadius", "rectangleTopRightCornerRadius", "rectangleBottomLeftCornerRadius", "rectangleBottomRightCornerRadius"];

/// Whether a field only changes how a layer looks.
fn is_look(field: Field) -> bool {
    use Field as F;
    matches!(field, F::CornerRadius | F::TopLeftRadius | F::TopRightRadius | F::BottomLeftRadius | F::BottomRightRadius | F::StrokeWeight | F::Opacity)
}

fn is_type(field: Field) -> bool {
    matches!(field, Field::Text | Field::FontSize | Field::LineHeight | Field::LetterSpacing | Field::FontFamily | Field::FontWeight)
}

fn color_value(color: Color, alpha: f64) -> Val {
    let parts = [("r", color.r), ("g", color.g), ("b", color.b), ("a", alpha)];
    Val::Msg(parts.into_iter().map(|(name, part)| (name, Val::Num(part as f32))).collect())
}

impl Run<'_, '_> {
    /// Notes what every bound layer shows, once, before the first change that others may follow.
    pub(super) fn remember(&mut self, sizes: bool) -> Result<()> {
        if self.before.as_ref().is_some_and(|before| before.copies || !sizes) {
            return Ok(());
        }
        self.write()?;
        let shown = all(self.edit.file, &self.edit.variables, &self.every_page(), sizes)?.into_iter().map(|bound| (bound.target, bound.shown));
        // Only colors changed since an earlier note, which knows them as they were.
        let mut noted: HashMap<Target, Shown> = shown.collect();
        noted.extend(self.before.take().into_iter().flat_map(|before| before.shown));
        self.before = Some(Before { shown: noted, copies: sizes });
        Ok(())
    }

    /// Whether another mode can change a size: a number or a text that is not the same in all.
    pub(super) fn modes_resize(&self) -> bool {
        self.edit.variables.variables().filter(|variable| variable.ty != VariableType::Color).any(|variable| variable.values_by_mode.windows(2).any(|pair| pair[0].1 != pair[1].1))
    }

    fn every_page(&self) -> Vec<usize> {
        (0..self.edit.file.doc.index.pages.len()).collect()
    }

    /// Whether any token has more than one value to be shown with.
    pub(super) fn has_modes(&self) -> bool {
        self.edit.variables.collections().any(|collection| collection.modes.len() > 1)
    }

    /// Brings up to date the layers this script bound, and those that show another value than
    /// before it.
    pub(super) fn follow(&mut self) -> Result<()> {
        let (before, mut own) = (self.before.take(), std::mem::take(&mut self.bound));
        // A layer just bound is written as the first mode has it, which is right unless it, or
        // one it is in, sets a mode.
        if before.is_none() {
            let modal = self.has_modes();
            own.retain(|&guid| modal && self.edit.above(guid).iter().any(|&above| self.edit.now(above).is_ok_and(|record| record.variable_mode_by_set_map().is_some())));
            if own.is_empty() {
                return Ok(());
            }
        }
        self.write()?;
        let pages = match before {
            Some(_) => self.every_page(),
            None => {
                let mut pages: Vec<usize> = own.iter().filter_map(|&guid| self.edit.page_of(guid)).collect();
                pages.sort_unstable();
                pages.dedup();
                pages
            }
        };
        for Bound { target, text, shown } in all(self.edit.file, &self.edit.variables, &pages, before.as_ref().is_some_and(|before| before.copies))? {
            let inside = !target.inside.is_empty();
            let fresh = !inside && own.contains(&target.guid);
            let old = before.as_ref().map(|before| before.shown.get(&target));
            // Without a note there is nothing else to compare; a layer it lacks is new.
            if !fresh && old.is_none() || inside && old == Some(None) {
                continue;
            }
            let was = |slot: Slot| old.flatten().and_then(|old| old.iter().find(|(known, _)| *known == slot)).map(|(_, value)| value);
            let moved: Vec<(Slot, Literal, Option<Literal>)> = shown
                .into_iter()
                .filter(|(slot, value)| fresh || was(*slot) != Some(value))
                .filter_map(|(slot, value)| Some((slot, value?, was(slot).cloned().flatten())))
                .collect();
            if moved.is_empty() {
                continue;
            }
            if !inside {
                self.resave(target.guid, &moved)?;
            }
            // Of a layer just bound only what differs from the first mode moves anything.
            let differs = |slot: Slot, value: &Literal| match slot {
                Slot::Field(..) if fresh && old.flatten().is_none() => !self.is_default(target.guid, slot, value),
                _ => true,
            };
            let fields: Vec<Field> = moved.iter().filter(|(slot, value, _)| differs(*slot, value)).filter_map(|(slot, ..)| if let Slot::Field(field, _) = slot { Some(*field) } else { None }).collect();
            if text && fields.iter().any(|&field| is_type(field)) {
                self.edit.forget_glyphs(&target);
            }
            if fields.iter().any(|&field| !is_look(field)) {
                self.edit.touch(target);
            }
        }
        self.write()
    }

    /// Whether a layer already was laid out with a value: the one its variable has at first.
    fn is_default(&self, guid: u64, slot: Slot, value: &Literal) -> bool {
        let Ok(record) = self.edit.now(guid) else { return false };
        let bound = bindings::bindings(&record);
        let mut same = bound.iter().filter(|binding| matches!((binding.target, slot), (bindings::Target::Field(a), Slot::Field(b, _)) if a == b));
        let pick = |collection: &str| self.edit.variables.default_mode(collection).to_owned();
        same.next().is_some_and(|binding| self.edit.variables.resolve_in(&binding.variable, &pick, &mut Memo::default()).as_ref() == Some(value))
    }

    /// Saves in a layer's own record the values its variables have for it now.
    fn resave(&mut self, guid: u64, moved: &[(Slot, Literal, Option<Literal>)]) -> Result<()> {
        let schema = &self.edit.file.doc.schema;
        let change = self.edit.file.doc.index.ids.node_change;
        let bytes = self.edit.now_bytes(guid)?;
        let mut fields = Fields::new();
        for (list, name) in [(PaintList::Fills, "fillPaints"), (PaintList::Strokes, "strokePaints")] {
            let Some(paint) = schema.definition("Paint") else { continue };
            let mut paints = self.edit.list(guid, &[(name, "Paint")])?;
            let mut changed = false;
            for (slot, value, old) in moved {
                let Literal::Color(color) = value else { continue };
                match *slot {
                    Slot::Paint(of, index) if of == list && index < paints.len() => {
                        // A paint fainter than its token stays so while the token is as solid.
                        let mut set = vec![("color", Some(color_value(*color, 1.0)))];
                        if !matches!(old, Some(Literal::Color(old)) if old.a == color.a) {
                            set.push(("opacity", Some(Val::Num(color.a as f32))));
                        }
                        paints[index] = patch(schema, paint, &paints[index], &set)?;
                        changed = true;
                    }
                    Slot::Stop(of, index, stop) if of == list && index < paints.len() => {
                        // The colors drawn, and those kept beside the variables.
                        for (name, ty) in [("stops", "ColorStop"), ("stopsVar", "ColorStopVar")] {
                            let (Some(range), Some(definition)) = (field(schema, paint, &paints[index], name)?, schema.definition(ty)) else { continue };
                            let mut stops = items(schema, definition, &paints[index][range])?;
                            if let Some(item) = stops.get_mut(stop) {
                                *item = recolored(schema, definition, item, color_value(*color, color.a))?;
                                paints[index] = patch(schema, paint, &paints[index], &[(name, Some(Val::Raw(list_of(&stops))))])?;
                                changed = true;
                            }
                        }
                    }
                    _ => {}
                }
            }
            if changed {
                fields.push((name, Some(Val::Raw(list_of(&paints)))));
            }
        }
        for (slot, value, _) in moved {
            let (Slot::Field(of, true), Literal::Number(number)) = (slot, value) else { continue };
            let number = Val::Num(if *of == Field::Opacity { (number * 0.01).clamp(0.0, 1.0) } else { *number } as f32);
            let Some(name) = saved(*of) else { continue };
            let Some(was) = field(schema, change, &bytes, name)? else { continue };
            if *of == Field::CornerRadius {
                // The corners that were as round as the rest stay so.
                for corner in CORNERS {
                    if field(schema, change, &bytes, corner)?.is_some_and(|corner| bytes[corner] == bytes[was.clone()]) {
                        fields.push((corner, Some(number.clone())));
                    }
                }
            }
            fields.push((name, Some(number)));
        }
        if !fields.is_empty() {
            self.edit.set(&guid.into(), fields);
        }
        Ok(())
    }
}

/// What every bound layer of a version shows.
pub(in crate::edit) struct Noted(HashMap<Target, Shown>);

fn every_page(file: &FigFile) -> Vec<usize> {
    (0..file.doc.index.pages.len()).collect()
}

impl Noted {
    pub(in crate::edit) fn of(file: &FigFile) -> Result<Self> {
        let variables = crate::page::variables(file);
        if variables.variables().next().is_none() {
            return Ok(Self(HashMap::new()));
        }
        Ok(Self(all(file, &variables, &every_page(file), true)?.into_iter().map(|bound| (bound.target, bound.shown)).collect()))
    }
}

/// Brings up to date the bound layers of a design made of two versions, where a token or a mode of
/// one met a layer of the other.
pub(in crate::edit) fn catch_up(edit: &mut Edit<'_>, versions: &[Noted; 2]) -> Result<()> {
    if edit.variables.variables().next().is_none() {
        return Ok(());
    }
    let mut shown = HashMap::new();
    for bound in all(edit.file, &edit.variables, &every_page(edit.file), true)? {
        let target = &bound.target;
        let was = |slot: Slot| versions.iter().filter_map(move |version| version.0.get(target)?.iter().find(|(known, _)| *known == slot)).map(|(_, value)| value);
        // Its record is that of either version: if one showed something else, it may hold that.
        let old: Shown = bound.shown.iter().map(|(slot, now)| (*slot, was(*slot).find(|was| *was != now).unwrap_or(now).clone())).collect();
        shown.insert(bound.target, old);
    }
    let shelf = Shelf::default();
    let mut run = Run::new(edit, &shelf);
    run.before = Some(Before { shown, copies: true });
    run.follow()
}

/// Whether a field of two versions of a record is the same but for what a token they both are bound
/// to came to in each.
pub(in crate::edit) fn same_token(schema: &Schema, definition: usize, name: &str, records: [&[u8]; 2]) -> Result<bool> {
    let list = match name {
        "fillPaints" => Some(PaintList::Fills),
        "strokePaints" => Some(PaintList::Strokes),
        _ => None,
    };
    let known = |field: Field| saved(field) == Some(name) || field == Field::CornerRadius && CORNERS.contains(&name);
    if list.is_none() && !ALL_SAVED.iter().any(|&field| known(field)) {
        return Ok(false);
    }
    let read = |bytes: &[u8]| -> Result<NodeChange> { open_pencil_fig::kiwi::from_message(schema, bytes, 0, definition).map_err(damaged) };
    let bound = |record: &NodeChange| -> Vec<(Option<usize>, String)> {
        let of = bindings::bindings(record);
        of.iter()
            .filter_map(|binding| match binding.target {
                bindings::Target::Paint { list: of, index } if list == Some(of) => Some((Some(index), binding.variable.clone())),
                bindings::Target::Field(field) if known(field) && binding.multiplier == 1.0 => Some((None, binding.variable.clone())),
                _ => None,
            })
            .collect()
    };
    let [mine, theirs] = [bound(&read(records[0])?), bound(&read(records[1])?)];
    if mine.is_empty() || mine != theirs {
        return Ok(false);
    }
    let (Some(_), Some(paint)) = (list, schema.definition("Paint")) else { return Ok(list.is_none()) };
    let bare = |record: &[u8]| -> Result<Vec<Vec<u8>>> {
        let Some(range) = field(schema, definition, record, name)? else { return Ok(Vec::new()) };
        let paints = items(schema, paint, &record[range])?.into_iter().enumerate();
        paints.map(|(at, one)| if mine.iter().any(|(index, _)| *index == Some(at)) { patch(schema, paint, &one, &[("color", None)]) } else { Ok(one) }).collect()
    };
    Ok(bare(records[0])? == bare(records[1])?)
}

/// The colors saved in layers' own records that are not what their variables say.
#[cfg(test)]
pub(in crate::edit) fn out_of_date(file: &FigFile, variables: &Variables) -> Result<Vec<String>> {
    let mut found = Vec::new();
    for Bound { target, shown, .. } in all(file, variables, &(0..file.doc.index.pages.len()).collect::<Vec<_>>(), false)?.into_iter().filter(|bound| bound.target.inside.is_empty()) {
        let Some(record) = file.doc.index.find(target.guid) else { continue };
        let span = &file.doc.index.records[record].span;
        let record: NodeChange = open_pencil_fig::kiwi::from_message(&file.doc.schema, &file.doc.message, span.start as usize, file.doc.index.ids.node_change).map_err(|_| open_pencil_fig::Error::Message)?;
        for (slot, value) in shown {
            let Some(Literal::Color(wanted)) = value else { continue };
            let (Slot::Paint(list, index) | Slot::Stop(list, index, _)) = slot else { continue };
            let Some(paint) = list.of(&record).and_then(|paints| paints.get(index)) else { continue };
            let saved = match slot {
                Slot::Stop(_, _, stop) => paint.stops.as_ref().and_then(|stops| Some(stops.get(stop)?.color.clone())),
                _ => paint.color.clone().map(|color| open_pencil_fig::model::Color { a: color.a * paint.opacity.unwrap_or(1.0), ..color }),
            };
            let same = saved.is_none_or(|saved| [(saved.r, wanted.r), (saved.g, wanted.g), (saved.b, wanted.b), (saved.a, wanted.a)].iter().all(|(a, b)| (a - b).abs() < 2e-3));
            if !same {
                found.push(format!("{} {slot:?}", guid_string(target.guid)));
            }
        }
    }
    Ok(found)
}
