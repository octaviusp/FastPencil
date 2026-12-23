//! The keys of `set`: what each changes in a layer's record.

use kurbo::{Affine, Vec2};
use open_pencil_fig::model::TextAutoResize;

use super::bind::{Binding, member};
use super::find::Layer;
use super::values::{FARTHEST, picture, positive, style_of, text_data, within};
use super::{Made, Run, Word, fail, meant};
use crate::edit::{Fields, field, transform};
use crate::kiwi::Val;
use crate::acts::{self, Act, KEPT, On};
use crate::gradient;
use crate::page::{self, Blend, Kind};
use crate::shader::Shader;
use crate::select;
use crate::Result;

/// The keys that only change how a layer looks, and move nothing.
const LOOKS: [&str; 19] = ["fill", "src", "fit", "shadow", "blur", "backdrop", "blend", "shader", "hover", "press", "enter", "loop", "stroke", "strokeWidth", "radius", "opacity", "clip", "name", "mode"];

/// What the pairs of one op come to for a layer, gathered key by key and then written at once.
struct Change<'a> {
    layer: &'a Layer,
    pairs: &'a [&'a Word],
    /// Whether this op is making the layer.
    new: bool,
    /// The direction of its auto layout with this op applied.
    column: Option<bool>,
    fields: Fields,
    bindings: Vec<Binding>,
    /// The width and height it is given.
    sides: [Option<f32>; 2],
    moved: Affine,
    /// Whether its letters or their type change, which leaves the saved glyphs behind.
    retyped: bool,
    /// The shadow, blur and backdrop it is given, which are one list.
    effects: Vec<(&'a str, &'a str)>,
    /// What it does and its shader, or that it has none.
    kept: Vec<(&'static str, Option<String>)>,
}

impl<'a> Change<'a> {
    fn new(layer: &'a Layer, pairs: &'a [&'a Word], new: bool) -> Self {
        Self { layer, pairs, new, column: layer.column, fields: Fields::new(), bindings: Vec::new(), sides: [None; 2], moved: layer.local, retyped: false, effects: Vec::new(), kept: Vec::new() }
    }

    /// The value this op gives a key.
    fn given(&self, key: &str) -> Option<&'a str> {
        self.pairs.iter().find(|word| word.key.as_deref() == Some(key)).map(|word| word.value.as_str())
    }

    fn set(&mut self, field: &'static str, value: Val) {
        self.fields.push((field, Some(value)));
    }

    fn unset(&mut self, field: &'static str) {
        self.fields.push((field, None));
    }

    /// Reads `layout`, before the other keys: what `w` and `h` mean depends on it.
    fn turn(&mut self) -> Result<()> {
        let Some(value) = self.given("layout") else { return Ok(()) };
        if !self.layer.kind.holds_children() {
            return fail(format!("layout is for frames, and this is {}", self.layer.kind.one()));
        }
        self.column = match value {
            "row" => Some(false),
            "column" => Some(true),
            "none" => None,
            _ => return Err(meant::choice("layout", value, &["row", "column", "none"])),
        };
        self.fields.push(("stackMode", self.column.map(|column| Val::Enum(if column { "VERTICAL" } else { "HORIZONTAL" }))));
        if self.column.is_some() && self.layer.column.is_none() {
            for field in ["stackPrimarySizing", "stackCounterSizing"] {
                self.set(field, Val::Enum("RESIZE_TO_FIT_WITH_IMPLICIT_SIZE"));
            }
        }
        Ok(())
    }

    /// Lets go of the variables a key's fields follow: a plain value takes their place.
    fn untie(&mut self, key: &str) {
        self.bindings.extend(properties(key).iter().map(|&own| (member(own), own, None)));
    }

    fn switch(&mut self, key: &str, value: &str) -> Result<()> {
        let on = match value {
            "true" | "yes" | "on" => true,
            "false" | "no" | "off" => false,
            _ => return fail(format!("{key} is true or false, not {value}")),
        };
        let (field, on) = if key == "visible" { ("visible", on) } else { ("frameMaskDisabled", !on) };
        self.set(field, Val::Bool(on));
        Ok(())
    }

    fn align_text(&mut self, value: &str) -> Result<()> {
        let align = match value {
            "left" => "LEFT",
            "center" => "CENTER",
            "right" => "RIGHT",
            _ => return Err(meant::choice("textAlign", value, &["left", "center", "right"])),
        };
        self.set("textAlignHorizontal", Val::Enum(align));
        Ok(())
    }

    /// `align` across the layout, `justify` along it.
    fn align(&mut self, key: &str, value: &str) -> Result<()> {
        let place = match (key, value) {
            (_, "start") => "MIN",
            (_, "center") => "CENTER",
            (_, "end") => "MAX",
            ("align", "baseline") if self.column == Some(true) => return fail("align=baseline is for layout=row, whose texts can stand on one line: in a column write start, center or end"),
            ("align", "baseline") => "BASELINE",
            ("justify", "between") => "SPACE_EVENLY",
            ("align", _) => return Err(meant::choice("align", value, &["start", "center", "end", "baseline"])),
            _ => return Err(meant::choice("justify", value, &["start", "center", "end", "between"])),
        };
        self.set(if key == "align" { "stackCounterAlignItems" } else { "stackPrimaryAlignItems" }, Val::Enum(place));
        Ok(())
    }
}

/// OpenPencil's names for the properties a key sets.
fn properties(key: &str) -> &'static [&'static str] {
    match key {
        "radius" => &["cornerRadius", "topLeftRadius", "topRightRadius", "bottomRightRadius", "bottomLeftRadius"],
        "padding" => &["paddingTop", "paddingRight", "paddingBottom", "paddingLeft"],
        "gap" => &["itemSpacing"],
        "strokeWidth" => &["strokeWeight"],
        "font" => &["fontFamily"],
        "w" => &["width"],
        "h" => &["height"],
        "text" => &["text"],
        "x" => &["x"],
        "y" => &["y"],
        "fontSize" => &["fontSize"],
        "fontWeight" => &["fontWeight"],
        "lineHeight" => &["lineHeight"],
        "letterSpacing" => &["letterSpacing"],
        "opacity" => &["opacity"],
        "visible" => &["visible"],
        _ => &[],
    }
}

impl Run<'_, '_> {
    /// `set <node> key=value ...`, where the node may be a page to rename.
    pub(super) fn set(&mut self, node: &str, pairs: &[&Word]) -> Result<()> {
        if pairs.is_empty() {
            return fail(format!("set {node} to what? write set \"{node}\" key=value ..."));
        }
        let page = self.whole_page(node)?;
        if let Some(page) = page.filter(|_| pairs.iter().all(|word| word.key.as_deref() == Some("name"))) {
            return self.rename_page(page, pairs);
        }
        let layer = match (self.layer(node), page) {
            (Err(_), Some(page)) => return self.rename_page(page, pairs),
            (layer, _) => layer?,
        };
        if self.area == Some(layer.target.guid) && pairs.iter().any(|word| matches!(word.key.as_deref(), Some("x" | "y"))) {
            return fail("your area stays where it was put: set x and y only on the layers in it");
        }
        self.apply(&layer, pairs, false)?;
        let name = self.name(&layer.target)?;
        match layer.seen {
            Some((id, name)) => self.made.push(Made { verb: "set", id, name, copies: 0 }),
            None => self.done("set", layer.target.guid, name),
        }
        Ok(())
    }

    /// Sets every pair of an op on a layer: component properties, then our own keys, then the texts
    /// of an instance named in quotes.
    pub(super) fn apply(&mut self, layer: &Layer, pairs: &[&Word], new: bool) -> Result<()> {
        // One of the two would be lost without a word.
        if let Some(twice) = (1..pairs.len()).find(|&at| pairs[..at].iter().any(|word| word.key == pairs[at].key && word.prop == pairs[at].prop)) {
            return fail(format!("{} is given twice: leave one", pairs[twice].key.as_deref().unwrap_or_default()));
        }
        let (props, plain): (Vec<&Word>, Vec<&Word>) = pairs.iter().partition(|word| word.prop);
        let mut texts = Vec::new();
        for word in props {
            if !self.property(layer, word.key.as_deref().unwrap_or_default(), &word.value)? {
                texts.push(word);
            }
        }
        self.style(layer, &plain, new)?;
        // What is no property of the component can still be a text in it: "Label"="Buy now".
        for word in texts {
            let name = word.key.as_deref().unwrap_or_default();
            let area = self.area.replace(layer.target.guid);
            let found = self.layer(name);
            self.area = area;
            let found = found.ok().filter(|found| found.kind == Kind::Text);
            let Some(text) = found else {
                self.built()?;
                let nodes = self.pages.iter().flatten().filter_map(|page| Some((page, page.nodes.iter().position(|node| node.guid == layer.target.guid && !node.inside)?)));
                let texts = nodes.flat_map(|(page, at)| &page.nodes[at..page.nodes[at].end as usize]).filter(|node| node.text.is_some());
                return Err(select::unknown("property or text layer in the component is", name, texts.map(|node| node.name.as_str())));
            };
            let word = Word { key: Some("text".into()), prop: false, quoted: true, value: word.value.clone() };
            self.style(&text, &[&word], false)?;
        }
        Ok(())
    }

    fn style(&mut self, layer: &Layer, pairs: &[&Word], new: bool) -> Result<()> {
        let mut change = Change::new(layer, pairs, new);
        change.turn()?;
        for word in pairs {
            let key = word.key.as_deref().unwrap_or_default();
            change.untie(key);
            self.key(&mut change, key, &word.value)?;
        }
        self.put(change)
    }

    fn key<'a>(&mut self, change: &mut Change<'a>, key: &'a str, value: &'a str) -> Result<()> {
        match key {
            // Read before the rest.
            "layout" => {}
            "mode" => change.fields.extend(self.mode(&change.layer.target, value, change.new)?),
            "x" | "y" => {
                if change.layer.parent_column.is_some() {
                    return fail(format!("{key} is set by the parent's auto layout: change its gap, padding or align"));
                }
                let at = change.moved.translation();
                // A layer that already lies too far can be moved, there too.
                let far = at.x.abs().max(at.y.abs()) > FARTHEST.into();
                let to = match value.parse::<f32>() {
                    Ok(to) if far && to.is_finite() => to,
                    _ => self.plain_number(key, value)?,
                };
                change.moved = change.moved.with_translation(if key == "x" { Vec2::new(to.into(), at.y) } else { Vec2::new(at.x, to.into()) });
                change.set("transform", transform(change.moved));
            }
            "w" => self.side(change, 0, value)?,
            "h" => self.side(change, 1, value)?,
            "fill" => {
                let (paint, variable) = self.paints(change, "fillPaints", value)?;
                change.set("fillPaints", paint);
                change.unset("styleIdForFill");
                change.bindings.push(("", "fills/*", variable));
            }
            "src" => {
                if matches!(change.layer.kind, Kind::Text | Kind::Group) {
                    return fail(format!("src is for frames, rects and ellipses, and this is {}", change.layer.kind.one()));
                }
                if change.given("fill").is_some() {
                    return fail("src and fill are the same place: give one");
                }
                let fit = match change.given("fit").unwrap_or("cover") {
                    "cover" => "FILL",
                    "contain" => "FIT",
                    "stretch" => "STRETCH",
                    "tile" => "TILE",
                    other => return Err(select::unknown("fit", other, ["cover", "contain", "stretch", "tile"])),
                };
                let media = self.media(value)?.into_owned();
                self.straighten(&change.layer.target, "fillPaints");
                self.edit.file.add_media(&media)?;
                change.set("fillPaints", Val::List(vec![picture(&media, fit)]));
                change.unset("styleIdForFill");
                change.bindings.push(("", "fills/*", None));
            }
            "fit" if change.given("src").is_some() => {}
            "fit" => return fail("fit goes with src: src=\"/path/photo.png\" fit=contain"),
            "stroke" => self.stroke(change, value)?,
            "shadow" | "blur" | "backdrop" => change.effects.push((key, value)),
            "blend" => match Blend::named(value) {
                Some(blend) => change.set("blendMode", Val::Enum(if blend == Blend::Normal { "PASS_THROUGH" } else { blend.saved() })),
                None => return Err(select::unknown("blend", value, Blend::names())),
            },
            "hover" | "press" | "enter" | "loop" => {
                let on = On::named(key).unwrap_or(On::Hover);
                let text = if value == "none" { None } else { Some(self.tied(value)?) };
                if let Some(text) = &text {
                    Act::read(on, &acts::colored(text, |_| None))?;
                }
                change.kept.push((on.key(), text));
            }
            "shader" => {
                let text = if value == "none" { None } else { Some(self.shader(value)?) };
                change.kept.push(("shader", text));
            }
            "strokeWidth" => self.stroke_width(change, key, value)?,
            "radius" => self.radius(change, key, value)?,
            "opacity" => change.set("opacity", Val::Num(within(key, value, self.plain_number(key, value)?, 0.0..=1.0)?)),
            "visible" | "clip" => change.switch(key, value)?,
            "name" => change.set("name", Val::Str(value.into())),
            "text" | "fontSize" | "fontWeight" | "font" | "lineHeight" | "letterSpacing" | "textAlign" => self.text(change, key, value)?,
            "gap" | "padding" | "align" | "justify" if change.column.is_none() => {
                return fail(format!("{key} needs auto layout: add layout=row or layout=column"));
            }
            "gap" => {
                let (gap, variable) = self.number(key, value)?;
                change.set("stackSpacing", Val::Num(gap));
                change.bindings.push(("STACK_SPACING", "itemSpacing", variable));
            }
            "padding" => self.padding(change, key, value)?,
            "align" | "justify" => change.align(key, value)?,
            _ => return Err(meant::key(key)),
        }
        Ok(())
    }

    /// The paints a value names for a list of them, and the variable they follow.
    fn paints(&mut self, change: &Change, field: &'static str, value: &str) -> Result<(Val, Option<u64>)> {
        let target = &change.layer.target;
        self.straighten(target, field);
        match gradient::fills(value)? {
            Some(fills) => Ok((self.inks(target, field, fills), None)),
            None => self.paint(value),
        }
    }

    /// What the design keeps of a shader, which is read here first.
    fn shader(&mut self, value: &str) -> Result<String> {
        let (which, given) = crate::shader::parted(value);
        let tied = format!("{which} {}", self.tied(given)?);
        let shader = Shader::written(&acts::colored(&tied, |_| None))?;
        crate::shader::metal(&shader.source)?;
        if !shader.is_ours() && !self.programs.iter().any(|known| known.source == shader.source) {
            self.programs.push(shader.clone());
        }
        Ok(shader.save(&tied))
    }

    /// Writes what the keys came to.
    fn put(&mut self, mut change: Change) -> Result<()> {
        if !change.effects.is_empty() {
            let effects = self.effects(change.layer, &change.effects)?;
            change.set("effects", effects);
            change.unset("styleIdForEffect");
            change.bindings.push(("", "effects/*", None));
        }
        if !change.bindings.is_empty() {
            change.fields.extend(self.bind(change.layer, &change.bindings)?);
        }
        let resized = change.sides != [None; 2];
        if change.fields.is_empty() && !resized && change.kept.is_empty() {
            return Ok(());
        }
        let target = &change.layer.target;
        self.set_itself(&change)?;
        self.edit.set(target, change.fields);
        if !change.kept.is_empty() {
            self.keep(change.layer, &change.kept)?;
        }
        if change.retyped {
            self.edit.forget_glyphs(target);
        }
        if resized {
            self.edit.resize(target, change.sides);
            if change.layer.kind == Kind::Group {
                // It scales what it holds now, not what later ops put in it.
                return self.write();
            }
        }
        if change.pairs.iter().any(|word| word.value.starts_with('$') && !KEPT.contains(&word.key.as_deref().unwrap_or_default())) {
            self.bound.insert(target.guid);
        }
        if change.new || change.pairs.iter().any(|word| !LOOKS.contains(&word.key.as_deref().unwrap_or_default())) {
            self.edit.touch(target.clone());
            if change.layer.kind == Kind::Text {
                self.edit.watch(target);
            }
        }
        Ok(())
    }

    /// Changes what a copy overrides of its component's outermost layer along with its own record,
    /// which that would hide. Only the fields the override has: the rest show from the record.
    fn set_itself(&mut self, change: &Change) -> Result<()> {
        let layer = change.layer;
        let Some(itself) = layer.component.map(|component| self.edit.itself(&layer.target, component)) else { return Ok(()) };
        let Some(saved) = self.edit.overrides(&itself)? else { return Ok(()) };
        let doc = &self.edit.file.doc;
        // Lists of several owners' entries: each place has its own, and they are read together.
        const SHARED: [&str; 4] = ["variableConsumptionMap", "parameterConsumptionMap", "variableModeBySetMap", "pluginData"];
        let mut fields = self.bind_maps(&itself, &layer.bound, &change.bindings)?;
        fields.extend(change.fields.iter().filter(|(name, _)| !SHARED.contains(name)).cloned());
        let mut hidden = Fields::new();
        for (name, value) in fields {
            if field(&doc.schema, doc.index.ids.node_change, &saved, name)?.is_some() {
                hidden.push((name, value));
            }
        }
        if !hidden.is_empty() {
            self.edit.set(&itself, hidden);
        }
        Ok(())
    }

    fn stroke(&mut self, change: &mut Change, value: &str) -> Result<()> {
        let (paint, variable) = self.paints(change, "strokePaints", value)?;
        change.set("strokePaints", paint);
        change.unset("styleIdForStrokeFill");
        change.bindings.push(("", "strokes/*", variable));
        let target = &change.layer.target;
        let bare = target.inside.is_empty() && self.edit.now(target.guid)?.stroke_weight().is_none_or(|weight| weight == 0.0);
        if bare && change.given("strokeWidth").is_none() {
            change.set("strokeWeight", Val::Num(1.0));
        }
        if change.new {
            change.set("strokeAlign", Val::Enum("INSIDE"));
        }
        Ok(())
    }

    fn stroke_width(&self, change: &mut Change, key: &str, value: &str) -> Result<()> {
        let (width, variable) = self.number(key, value)?;
        change.set("strokeWeight", Val::Num(positive(key, value, width, variable)?));
        if change.layer.kind == Kind::Vector {
            // The saved outline is of the old width; the line it follows remains.
            let target = &change.layer.target;
            let line = self.edit.now(target.guid)?.vector_data().and_then(|data| data.vector_network_blob);
            if target.inside.is_empty() && line.is_none() {
                return fail("this vector's file keeps only the outline of its stroke, so its width cannot change");
            }
            change.unset("strokeGeometry");
        }
        change.unset("borderStrokeWeightsIndependent");
        change.bindings.push(("STROKE_WEIGHT", "strokeWeight", variable));
        Ok(())
    }

    fn radius(&self, change: &mut Change, key: &str, value: &str) -> Result<()> {
        let (radius, variable) = self.number(key, value)?;
        let radius = positive(key, value, radius, variable)?;
        for field in ["cornerRadius", "rectangleTopLeftCornerRadius", "rectangleTopRightCornerRadius", "rectangleBottomLeftCornerRadius", "rectangleBottomRightCornerRadius"] {
            change.set(field, Val::Num(radius));
        }
        change.bindings.push(("CORNER_RADIUS", "cornerRadius", variable));
        change.bindings.extend([
            ("RECTANGLE_TOP_LEFT_CORNER_RADIUS", "topLeftRadius", None),
            ("RECTANGLE_TOP_RIGHT_CORNER_RADIUS", "topRightRadius", None),
            ("RECTANGLE_BOTTOM_LEFT_CORNER_RADIUS", "bottomLeftRadius", None),
            ("RECTANGLE_BOTTOM_RIGHT_CORNER_RADIUS", "bottomRightRadius", None),
        ]);
        Ok(())
    }

    fn padding(&self, change: &mut Change, key: &str, value: &str) -> Result<()> {
        let parts: Result<Vec<_>> = value.split([',', ' ']).filter(|part| !part.is_empty()).map(|part| self.number(key, part)).collect();
        let sides = match parts?[..] {
            [all] => [all; 4],
            [y, x] => [y, x, y, x],
            [top, right, bottom, left] => [top, right, bottom, left],
            _ => return fail("padding is 16, \"8,16\" (vertical, horizontal) or \"8,16,8,16\" (top, right, bottom, left)"),
        };
        change.unset("stackPadding");
        let names = [
            ("stackVerticalPadding", "STACK_PADDING_TOP", "paddingTop"),
            ("stackPaddingRight", "STACK_PADDING_RIGHT", "paddingRight"),
            ("stackPaddingBottom", "STACK_PADDING_BOTTOM", "paddingBottom"),
            ("stackHorizontalPadding", "STACK_PADDING_LEFT", "paddingLeft"),
        ];
        for ((field, member, own), (side, variable)) in names.into_iter().zip(sides) {
            change.set(field, Val::Num(positive(key, value, side, variable)?));
            change.bindings.push((member, own, variable));
        }
        Ok(())
    }

    /// The keys of text layers: the letters and their type.
    fn text(&self, change: &mut Change, key: &str, value: &str) -> Result<()> {
        if change.layer.kind != Kind::Text {
            return fail(format!("{key} is for text layers, and this is {}", change.layer.kind.one()));
        }
        match key {
            "text" => {
                change.set("textData", text_data(value));
                change.unset("textUserLayoutVersion");
            }
            "fontSize" => {
                let (size, variable) = self.number(key, value)?;
                let size = if variable.is_some() { size.max(1.0) } else { within(key, value, size, 1.0..=f32::MAX)? };
                change.set("fontSize", Val::Num(size));
                change.bindings.push(("FONT_SIZE", "fontSize", variable));
            }
            "font" | "fontWeight" => self.font(change)?,
            "textAlign" => change.align_text(value)?,
            _ => self.spacing(change, key, value)?,
        }
        change.retyped = true;
        Ok(())
    }

    /// The family and the weight are one field, whichever of the two is given.
    fn font(&self, change: &mut Change) -> Result<()> {
        let layer = change.layer;
        let family = change.given("font").unwrap_or(&layer.family);
        if family.starts_with('$') {
            return fail("font cannot follow a variable here: write a family's name");
        }
        let weight = match change.given("fontWeight") {
            Some(weight) => within("fontWeight", weight, self.plain_number("fontWeight", weight)?, 100.0..=900.0)? as u16,
            None => page::weight_of(&layer.style),
        };
        let style = style_of(weight, layer.style.to_lowercase().contains("italic"));
        change.set("fontName", Val::Msg(vec![("family", Val::Str(family.into())), ("style", Val::Str(style)), ("postscript", Val::Str(String::new()))]));
        change.unset("styleIdForText");
        Ok(())
    }

    /// `lineHeight` and `letterSpacing`, each with the units it takes.
    fn spacing(&self, change: &mut Change, key: &str, value: &str) -> Result<()> {
        let field = if key == "lineHeight" { "lineHeight" } else { "letterSpacing" };
        let (number, unit) = match (field, value.strip_suffix("px"), value.strip_suffix('%')) {
            (_, Some(pixels), _) => (pixels, "PIXELS"),
            ("letterSpacing", _, percent) => (percent.unwrap_or(value), "PERCENT"),
            // A bare number is times the font size, as in CSS.
            _ => (value, "RAW"),
        };
        let number = self.plain_number(key, number)?;
        if field == "lineHeight" && (number <= 0.0 || unit == "RAW" && number > 5.0) {
            return fail(format!("lineHeight={value}: write 1.4 for times the font size, or 24px"));
        }
        change.set(field, Val::Msg(vec![("value", Val::Num(number)), ("units", Val::Enum(unit))]));
        Ok(())
    }

    /// `w` (axis 0) or `h` (axis 1): a length, `fill` or `hug`.
    fn side(&self, change: &mut Change, axis: usize, value: &str) -> Result<()> {
        let layer = change.layer;
        let key = ["w", "h"][axis];
        let is_main = |column: bool| usize::from(column) == axis;
        let own = change.column.map(|column| if is_main(column) { "stackPrimarySizing" } else { "stackCounterSizing" });
        let text = layer.kind == Kind::Text;
        if value != "fill"
            && let Some(parent) = layer.parent_column
        {
            change.fields.push(if is_main(parent) { ("stackChildPrimaryGrow", Some(Val::Num(0.0))) } else { ("stackChildAlignSelf", Some(Val::Enum("AUTO"))) });
        }
        match value {
            "fill" => {
                let Some(parent) = layer.parent_column else { return fail(format!("{key}=fill needs a parent with auto layout")) };
                change.fields.push(if is_main(parent) { ("stackChildPrimaryGrow", Some(Val::Num(1.0))) } else { ("stackChildAlignSelf", Some(Val::Enum("STRETCH"))) });
                change.fields.extend(own.map(|own| (own, Some(Val::Enum("FIXED")))));
                if text && axis == 0 {
                    change.fields.push(("textAutoResize", Some(Val::Enum("HEIGHT"))));
                }
            }
            "hug" => match own {
                Some(own) => change.set(own, Val::Enum("RESIZE_TO_FIT_WITH_IMPLICIT_SIZE")),
                None if text => change.fields.push(("textAutoResize", Some(Val::Enum(if axis == 0 { "WIDTH_AND_HEIGHT" } else { "HEIGHT" })))),
                None => return fail(format!("{key}=hug needs auto layout: add layout=row or layout=column")),
            },
            _ => {
                let length = positive(key, value, self.plain_number(key, value)?, None)?;
                change.sides[axis] = Some(length);
                change.fields.extend(own.map(|own| (own, Some(Val::Enum("FIXED")))));
                if text {
                    let hugging = layer.target.inside.is_empty() && self.edit.now(layer.target.guid)?.text_auto_resize() != Some(&TextAutoResize::None);
                    let mode = if axis == 0 && hugging { "HEIGHT" } else { "NONE" };
                    change.fields.push(("textAutoResize", Some(Val::Enum(mode))));
                }
            }
        }
        Ok(())
    }
}

