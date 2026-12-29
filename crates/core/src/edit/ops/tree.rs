//! Layers made, moved, copied and removed.

use kurbo::Affine;
use open_pencil_fig::model::NodeType;

use super::find::{Layer, column};
use super::values::{solid, text_data};
use super::{Run, Word, fail, meant};
use crate::edit::{Fields, transform, vector};
use crate::kiwi::Val;
use crate::page::Kind;
use crate::shader::{Shader, parted};
use crate::Result;

/// Whether a shape is glass, or painted by a shader: the gray one starts with would hide what is
/// behind it. A shader that is a filter needs something to work on, and keeps it.
fn is_seen_through(pairs: &[&Word]) -> bool {
    pairs.iter().filter(|word| word.value != "none").any(|word| match word.key.as_deref() {
        Some("backdrop") => word.value != "0",
        Some("shader") => !Shader::written(parted(&word.value).0).is_ok_and(|shader| shader.uses.content),
        _ => false,
    })
}

impl Run<'_, '_> {
    pub(super) fn create(&mut self, shape: &str, name: &str, parent: &str, pairs: &[&Word]) -> Result<()> {
        let parent = self.container(parent)?;
        let sides = if shape == "image" { self.natural(parent, pairs)? } else { Vec::new() };
        let guid = self.edit.new_guid(parent);
        let place = self.edit.place(parent, None);
        let (ty, kind) = match shape {
            "frame" => ("FRAME", Kind::Frame),
            "rect" => ("ROUNDED_RECTANGLE", Kind::Rect),
            "ellipse" => ("ELLIPSE", Kind::Ellipse),
            "text" => ("TEXT", Kind::Text),
            "image" => ("ROUNDED_RECTANGLE", Kind::Rect),
            _ => return Err(meant::shape(shape)),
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
            _ => fields.push(("fillPaints", Some(Val::List(if is_seen_through(pairs) { Vec::new() } else { vec![solid([0.85, 0.85, 0.85, 1.0], None)] })))),
        }
        self.edit.add(guid, vec![0], fields);
        let layer = self.record(guid)?;
        let pairs: Vec<&Word> = pairs.iter().copied().chain(&sides).collect();
        self.apply(&Layer { kind, ..layer }, &pairs, true)?;
        self.edit.touch(guid);
        let name = self.name(&guid.into())?;
        self.done("new", guid, name);
        Ok(())
    }

    /// The sides an image has where the script does not say: its own, or less to fit in its frame,
    /// and always in proportion.
    fn natural(&mut self, parent: u64, pairs: &[&Word]) -> Result<Vec<Word>> {
        let given = |key: &str| pairs.iter().find(|word| word.key.as_deref() == Some(key)).map(|word| word.value.as_str());
        let Some(from) = given("src") else { return fail("an image needs its file: src=\"/path/photo.png\", or an https address") };
        let size = self.media(from)?.size;
        let (wide, tall) = (size.0 as f32, size.1 as f32);
        if [given("w"), given("h")].iter().all(|side| side.is_none_or(|side| side == "fill")) {
            // The frame may have been made or resized in this very script.
            self.write()?;
        }
        let above = self.edit.now(parent)?;
        let laid_out = column(above.stack_mode()).is_some();
        let room = above.size().map(|size| (size.x as f32, size.y as f32));
        let sides = match (given("w"), given("h")) {
            (Some(_), Some(_)) => (None, None),
            // The room it will fill is known once all is laid out: this is what it is now.
            (Some("fill"), None) => (None, Some(room.map_or(wide, |room| room.0) * tall / wide)),
            (None, Some("fill")) => (Some(room.map_or(tall, |room| room.1) * wide / tall), None),
            (Some(w), None) => (None, Some(self.plain_number("w", w)? * tall / wide)),
            (None, Some(h)) => (Some(self.plain_number("h", h)? * wide / tall), None),
            (None, None) => {
                // A frame that hugs what is in it has no size of its own to fit in.
                let fit = room.filter(|_| !laid_out).map_or(1.0, |room| (room.0 / wide).min(room.1 / tall).min(1.0));
                let fit = if fit > 0.0 { fit } else { 1.0 };
                (Some(wide * fit), Some(tall * fit))
            }
        };
        let side = |key: &str, side: Option<f32>| side.map(|side| Word { key: Some(key.into()), prop: false, quoted: false, value: format!("{}", (side * 100.0).round() / 100.0) });
        Ok(side("w", sides.0).into_iter().chain(side("h", sides.1)).collect())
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
        if from != Some(parent) {
            self.part(layer.target.guid)?;
        }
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
        // A copy is a layer of its own, not one more version of what it was copied from.
        self.write_mark(copy, None)?;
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
        self.leave(layer.target.guid)?;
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
