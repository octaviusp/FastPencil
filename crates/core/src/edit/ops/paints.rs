//! Gradients and shadows, written much as CSS does and saved as the format has them.

use open_pencil_fig::model::EffectType;

use super::find::Layer;
use super::{Run, fail};
use crate::{Error, Result};
use crate::edit::{Target, transform, vector};
use crate::gradient::{self, Fill, Gradient, Ink};
use crate::kiwi::Val;
use crate::page::{Blend, Effect, GradientKind, Kind, Rgba};

/// Fills some of which depend on the size of their layer, which may still change in this script.
pub(super) struct Slant {
    target: Target,
    field: &'static str,
    fills: Vec<Fill>,
}

fn enumerated(blend: Blend) -> Val {
    Val::Enum(blend.saved())
}

/// The paint a gradient is on a layer of some size.
fn graded(gradient: &Gradient, blend: Blend, (w, h): (f64, f64)) -> Val {
    let stop = |&(at, color): &(f32, Rgba)| Val::Msg(vec![("color", rgba(color)), ("position", Val::Num(at))]);
    Val::Msg(vec![
        (
            "type",
            Val::Enum(match gradient.kind {
                GradientKind::Linear => "GRADIENT_LINEAR",
                GradientKind::Radial => "GRADIENT_RADIAL",
                GradientKind::Angular => "GRADIENT_ANGULAR",
                GradientKind::Diamond => "GRADIENT_DIAMOND",
            }),
        ),
        ("opacity", Val::Num(1.0)),
        ("visible", Val::Bool(true)),
        ("blendMode", enumerated(blend)),
        ("stops", Val::List(gradient.stops.iter().map(stop).collect())),
        ("transform", transform(gradient.matrix(w, h))),
    ])
}

fn painted(fills: &[Fill], size: (f64, f64)) -> Val {
    let one = |fill: &Fill| match &fill.ink {
        Ink::Gradient(gradient) => graded(gradient, fill.blend, size),
        Ink::Color([r, g, b, a]) => Val::Msg(vec![
            ("type", Val::Enum("SOLID")),
            ("color", rgba([*r, *g, *b, 1.0])),
            ("opacity", Val::Num(*a)),
            ("visible", Val::Bool(true)),
            ("blendMode", enumerated(fill.blend)),
        ]),
    };
    Val::List(fills.iter().map(one).collect())
}

fn rgba([r, g, b, a]: Rgba) -> Val {
    Val::Msg(vec![("r", Val::Num(r)), ("g", Val::Num(g)), ("b", Val::Num(b)), ("a", Val::Num(a))])
}

const SHADED: &str = "is for frames, components and their copies, rects and ellipses, and this is";

fn shaded(kind: Kind) -> bool {
    matches!(kind, Kind::Frame | Kind::Component | Kind::ComponentSet | Kind::Instance | Kind::Rect | Kind::Ellipse)
}

/// The key an effect of the format goes by, or nothing where it has none here.
fn effect_key(effect: Option<&EffectType>) -> &'static str {
    match effect {
        Some(EffectType::DropShadow | EffectType::InnerShadow) => "shadow",
        Some(EffectType::ForegroundBlur) => "blur",
        Some(EffectType::BackgroundBlur) => "backdrop",
        _ => "",
    }
}

/// The effect as the format has it, of one a page shows.
fn saved(effect: &Effect) -> Val {
    match *effect {
        Effect::Shadow { inner, color, x, y, blur, spread } => cast(inner, color, [x, y], blur, spread),
        Effect::Blur { backdrop, radius } => blurred(backdrop, radius),
    }
}

fn blurred(backdrop: bool, radius: f32) -> Val {
    Val::Msg(vec![("type", Val::Enum(if backdrop { "BACKGROUND_BLUR" } else { "FOREGROUND_BLUR" })), ("radius", Val::Num(radius)), ("visible", Val::Bool(true))])
}

/// The effects one key of a script makes: `shadow`, `blur` or `backdrop`.
fn effects(key: &str, value: &str, kind: Kind) -> Result<Vec<Val>> {
    if value == "none" {
        return Ok(Vec::new());
    }
    match key {
        "shadow" => match shaded(kind) {
            true => value.split(',').map(shadow).collect(),
            false => fail(format!("shadow {SHADED} {}", kind.one())),
        },
        _ => {
            if key == "backdrop" && !shaded(kind) {
                return fail(format!("backdrop {SHADED} {}", kind.one()));
            }
            let Some(blur) = value.trim_end_matches("px").parse::<f32>().ok().filter(|blur| (0.0..=1000.0).contains(blur)) else {
                return fail(format!("{key}={value}: write how far it blurs, as {key}=16, or none"));
            };
            // As CSS counts it: the format's radius is twice the deviation.
            Ok(if blur == 0.0 { Vec::new() } else { vec![blurred(key == "backdrop", blur * 2.0)] })
        }
    }
}

/// `0 8 24 #00000033`, with a spread before the color and `inset` in front where wanted.
fn shadow(text: &str) -> Result<Val> {
    let mut words: Vec<&str> = text.split_whitespace().collect();
    let inner = words.first() == Some(&"inset");
    if inner {
        words.remove(0);
    }
    let read = words.split_last().and_then(|(color, lengths)| {
        let lengths: Option<Vec<f32>> = lengths.iter().map(|word| word.trim_end_matches("px").parse().ok().filter(|length: &f32| length.is_finite())).collect();
        let (x, y, blur, spread) = match lengths?[..] {
            [x, y, blur] => (x, y, blur, 0.0),
            [x, y, blur, spread] => (x, y, blur, spread),
            _ => return None,
        };
        Some((x, y, Some(blur).filter(|blur| *blur >= 0.0)?, spread, super::values::hex(color)?))
    });
    let Some((x, y, blur, spread, color)) = read else {
        return fail(format!("shadow=\"{}\": write it as \"0 8 24 #00000033\", which is x y blur color, with a spread before the color or inset in front if wanted; none takes it away", text.trim()));
    };
    Ok(cast(inner, color, [x, y], blur, spread))
}

fn cast(inner: bool, color: Rgba, [x, y]: [f32; 2], blur: f32, spread: f32) -> Val {
    Val::Msg(vec![
        ("type", Val::Enum(if inner { "INNER_SHADOW" } else { "DROP_SHADOW" })),
        ("color", rgba(color)),
        ("offset", vector(x, y)),
        ("radius", Val::Num(blur)),
        ("visible", Val::Bool(true)),
        ("blendMode", Val::Enum("NORMAL")),
        ("spread", Val::Num(spread)),
        ("showShadowBehindNode", Val::Bool(false)),
    ])
}

impl Run<'_, '_> {
    /// All the effects of a layer once the ones some keys give take the place of theirs.
    pub(super) fn effects(&mut self, layer: &Layer, given: &[(&str, &str)]) -> Result<Val> {
        let made: Vec<Val> = given.iter().map(|(key, value)| effects(key, value, layer.kind)).collect::<Result<Vec<_>>>()?.into_iter().flatten().collect();
        let goes = |key: &str| given.iter().any(|(given, _)| *given == key);
        let mut kept: Vec<Val> = Vec::new();
        if !["shadow", "blur", "backdrop"].into_iter().all(goes) {
            let own = self.edit.list_at(&layer.target, &[("effects", "Effect")])?;
            if own.is_empty() && self.shows_another(layer) {
                let theirs = self.shown(&layer.target)?.map(|node| node.effects.clone()).unwrap_or_default();
                let key = |effect: &Effect| match effect {
                    Effect::Shadow { .. } => "shadow",
                    Effect::Blur { backdrop, .. } => if *backdrop { "backdrop" } else { "blur" },
                };
                kept.extend(theirs.iter().filter(|effect| !goes(key(effect))).map(saved));
            } else {
                let schema = &self.edit.file.doc.schema;
                let definition = schema.definition("Effect").ok_or_else(|| Error::Edit("this file has no effects to add to".into()))?;
                for bytes in own {
                    let effect: open_pencil_fig::model::Effect = open_pencil_fig::kiwi::from_message(schema, &bytes, 0, definition).map_err(crate::edit::damaged)?;
                    if !goes(effect_key(effect.r#type.as_ref())) {
                        kept.push(Val::Raw(bytes));
                    }
                }
            }
        }
        kept.extend(made);
        Ok(Val::List(kept))
    }

    /// Whether what a layer shows comes from another where it says nothing itself.
    pub(super) fn shows_another(&self, layer: &Layer) -> bool {
        layer.kind == Kind::Instance || !layer.target.inside.is_empty()
    }

    /// A layer as its page shows it, with all this script did so far.
    pub(super) fn shown(&mut self, target: &Target) -> Result<Option<&crate::page::Node>> {
        self.built()?;
        let pages = self.pages.iter().flatten();
        Ok(pages.into_iter().find_map(|page| Some(&page.nodes[crate::edit::locate(self.edit.file, page, target)? as usize])))
    }

    /// The fills a value names. Those that depend on the size of their layer are written again by
    /// [`Run::slant`], once it has it.
    pub(super) fn inks(&mut self, target: &Target, field: &'static str, fills: Vec<Fill>) -> Val {
        let paint = painted(&fills, (1.0, 1.0));
        if fills.iter().any(gradient::Fill::slants) {
            self.slants.push(Slant { target: target.clone(), field, fills });
        }
        paint
    }

    /// Forgets the slanted fill of a layer that takes another.
    pub(super) fn straighten(&mut self, target: &Target, field: &str) {
        self.slants.retain(|slant| slant.target != *target || slant.field != field);
    }

    /// Turns the slanted gradients of this script to their angle on the size their layers now have.
    pub(super) fn slant(&mut self) -> Result<()> {
        if self.slants.is_empty() {
            return Ok(());
        }
        self.write()?;
        for Slant { target, field, fills } in std::mem::take(&mut self.slants) {
            let size = if target.inside.is_empty() {
                // One that was removed since has no size.
                self.edit.now(target.guid).ok().and_then(|record| record.size().map(|size| (size.x, size.y)))
            } else {
                self.shown(&target)?.map(|node| (node.w.into(), node.h.into()))
            };
            if let Some(size) = size {
                self.edit.set(&target, vec![(field, Some(painted(&fills, size)))]);
            }
        }
        self.write()
    }
}
