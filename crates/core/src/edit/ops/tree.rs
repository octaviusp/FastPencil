//! Layers made, moved, copied and removed.

use kurbo::Affine;
use open_pencil_fig::model::NodeType;

use super::find::Layer;
use super::values::{solid, text_data};
use super::{Run, Word, fail};
use crate::edit::{Fields, transform, vector};
use crate::kiwi::Val;
use crate::page::Kind;
use crate::select;
use crate::Result;

impl Run<'_, '_> {
    pub(super) fn create(&mut self, shape: &str, name: &str, parent: &str, pairs: &[&Word]) -> Result<()> {
        let parent = self.container(parent)?;
        let guid = self.edit.new_guid(parent);
        let place = self.edit.place(parent, None);
        let (ty, kind) = match shape {
            "frame" => ("FRAME", Kind::Frame),
            "rect" => ("ROUNDED_RECTANGLE", Kind::Rect),
            "ellipse" => ("ELLIPSE", Kind::Ellipse),
            "text" => ("TEXT", Kind::Text),
            _ => return Err(select::unknown("shape", shape, ["frame", "rect", "ellipse", "text", "page"])),
        };
        let mut fields = base(guid, place, ty, name);
        fields.push(("size", Some(vector(100.0, 100.0))));
        fields.push(("transform", Some(transform(Affine::IDENTITY))));
        match kind {
            Kind::Text => fields.extend(text_defaults(name)),
            Kind::Frame => {
                fields.push(("fillPaints", Some(Val::List(Vec::new()))));
                fields.push(("frameMaskDisabled", Some(Val::Bool(!self.holds_screens(parent)?))));
            }
            _ => fields.push(("fillPaints", Some(Val::List(vec![solid([0.85, 0.85, 0.85, 1.0], None)])))),
        }
        self.edit.add(guid, vec![0], fields);
        let layer = self.record(guid)?;
        self.apply(&Layer { kind, ..layer }, pairs, true)?;
        self.edit.touch(guid);
        let name = self.name(&guid.into())?;
        self.done("new", guid, name);
        Ok(())
    }

    /// Whether what is made in a layer is a screen, which hides what passes its edge. A frame in
    /// another does not, or it would cut the shadows of what it holds.
    fn holds_screens(&self, parent: u64) -> Result<bool> {
        Ok(matches!(self.edit.now(parent)?.r#type(), Some(NodeType::Canvas | NodeType::Section)))
    }

    pub(super) fn move_layer(&mut self, node: &str, parent: &str, pairs: &[&Word]) -> Result<()> {
        if self.whole_page(node)?.is_some() {
            return fail(format!("{node} is a page, which goes in nothing: put it elsewhere among the pages with mv \"{node}\" at=0"));
        }
        let layer = self.inner(node)?;
        let parent = self.container(parent)?;
        if self.edit.subtree(layer.target.guid).iter().any(|&record| self.edit.file.doc.index.records[record].guid == parent) {
            return fail("a layer cannot go inside itself");
        }
        let from = self.edit.now(layer.target.guid)?.parent_index().map(|index| index.guid.packed());
        let place = self.place_among(parent, layer.target.guid, pairs)?;
        if self.has_modes() {
            self.remember(self.modes_resize())?;
        }
        self.edit.set(&layer.target, vec![("parentIndex", Some(place))]);
        from.into_iter().for_each(|from| self.edit.touch(from));
        self.edit.touch(layer.target.clone());
        let name = self.name(&layer.target)?;
        self.done("mv", layer.target.guid, name);
        Ok(())
    }

    /// The place `at=` gives a layer among those already in a parent, or the last one.
    fn place_among(&mut self, parent: u64, layer: u64, pairs: &[&Word]) -> Result<Val> {
        let at = match pairs {
            [] => return Ok(self.edit.place(parent, None)),
            [at] if at.key.as_deref() == Some("at") => at.value.parse::<usize>(),
            _ => return fail("mv takes only at=, the place among the new siblings"),
        };
        let Ok(at) = at else { return fail("at= is a place among the siblings, from 0") };
        self.settled()?;
        if at == 0 {
            return Ok(self.edit.place_first(parent));
        }
        let index = &self.edit.file.doc.index;
        let siblings = index.find(parent).map(|record| index.children(record)).unwrap_or_default();
        let above = siblings.iter().map(|&child| index.records[child].guid).filter(|&guid| guid != layer).nth(at - 1);
        Ok(self.edit.place(parent, above))
    }

    pub(super) fn duplicate(&mut self, node: &str, pairs: &[&Word]) -> Result<()> {
        // The copy is of the layer as this edit left it.
        self.slant()?;
        if self.edit.pending() {
            self.write()?;
        }
        let layer = self.inner(node)?;
        let record = self.edit.now(layer.target.guid)?;
        let copy = self.edit.duplicate(layer.target.guid)?;
        let copied = Layer { target: copy.into(), ..layer };
        if copied.parent_column.is_none() && !pairs.iter().any(|word| matches!(word.key.as_deref(), Some("x" | "y"))) {
            let right = record.size().map_or(0.0, |size| size.x) + 40.0;
            self.edit.set(&copied.target, vec![("transform", Some(transform(Affine::translate((right, 0.0)) * copied.local)))]);
        }
        self.apply(&copied, pairs, false)?;
        let name = self.name(&copied.target)?;
        self.done("dup", copy, name);
        Ok(())
    }

    /// Deletes a layer, or a page and all in it.
    pub(super) fn remove(&mut self, node: &str) -> Result<()> {
        if let Some(page) = self.whole_page(node)? {
            return self.remove_page(page);
        }
        self.settled()?;
        let layer = self.inner(node)?;
        let name = self.name(&layer.target)?;
        self.edit.remove(layer.target.guid)?;
        self.pages = None;
        self.done("rm", layer.target.guid, name);
        Ok(())
    }
}

/// What every new record says.
pub(super) fn base(guid: u64, place: Val, ty: &'static str, name: &str) -> Fields {
    vec![
        ("guid", Some(Val::Guid(guid))),
        ("phase", Some(Val::Enum("CREATED"))),
        ("parentIndex", Some(place)),
        ("type", Some(Val::Enum(ty))),
        ("name", Some(Val::Str(name.into()))),
        ("visible", Some(Val::Bool(true))),
        ("opacity", Some(Val::Num(1.0))),
    ]
}

fn text_defaults(chars: &str) -> Fields {
    let unit = |value: f32, units| Val::Msg(vec![("value", Val::Num(value)), ("units", Val::Enum(units))]);
    vec![
        ("textData", Some(text_data(chars))),
        ("fontSize", Some(Val::Num(16.0))),
        ("fontName", Some(Val::Msg(vec![("family", Val::Str("Inter".into())), ("style", Val::Str("Regular".into())), ("postscript", Val::Str(String::new()))]))),
        ("lineHeight", Some(unit(100.0, "PERCENT"))),
        ("letterSpacing", Some(unit(0.0, "PERCENT"))),
        ("textAlignVertical", Some(Val::Enum("TOP"))),
        ("textAutoResize", Some(Val::Enum("WIDTH_AND_HEIGHT"))),
        ("fillPaints", Some(Val::List(vec![solid([0.0, 0.0, 0.0, 1.0], None)]))),
    ]
}
