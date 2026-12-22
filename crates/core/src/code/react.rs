//! A rendered component as a `.tsx` module.

use std::collections::BTreeSet;

use super::cascade::Look;
use super::element::{Arg, Content, Element};
use super::names::quoted;
use super::props::Field;
use super::shaders;
use super::variants::{Branch, Choice, Rendered, all_states};
use crate::components::Axis;

pub fn is_state_axis(axis: &Axis) -> bool {
    let named = matches!(crate::select::fold(&axis.name).as_str(), "state" | "estado" | "status" | "interaction");
    named && all_states(&axis.values)
}

struct Writer<'a> {
    units: &'a [Rendered],
    /// The utilities of each class; none where a CSS module has them.
    look: Option<&'a Look>,
    hooked: bool,
    /// Props and components the module ends up naming: only those are declared.
    used: BTreeSet<String>,
    imports: BTreeSet<String>,
    /// What it takes of `shader.ts`, and whether it does of `tilt.ts`.
    shaders: BTreeSet<String>,
    tilts: bool,
}

/// An identifier, or a string where the name is not one.
fn expression(content: &Content) -> String {
    match content {
        Content::Literal(text) => quoted(text),
        Content::Prop { name, fallback: None } => name.clone(),
        Content::Prop { name, fallback: Some(text) } => format!("{name} ?? {}", quoted(text)),
    }
}

/// Text between tags, as written where JSX reads it back the same.
fn jsx_text(text: &str) -> String {
    let special = text.chars().any(|c| "{}<>&\n\t\\".contains(c) || c.is_control());
    if special || text.trim() != text || text.contains("  ") || text.is_empty() { format!("{{{}}}", quoted(text)) } else { text.to_owned() }
}

fn attribute(name: &str, value: &str) -> String {
    let plain = !value.chars().any(|c| "\"{}&\\\n".contains(c) || c.is_control());
    if plain { format!("{name}=\"{value}\"") } else { format!("{name}={{{}}}", quoted(value)) }
}

/// Utilities as JavaScript, each exactly as the class is: Tailwind reads the source, not its value.
fn utilities(list: &str) -> String {
    if list.contains('\\') { format!("String.raw`{list}`") } else { format!("\"{list}\"") }
}

fn flag(content: &Content) -> String {
    match content {
        Content::Literal(value) => value.clone(),
        Content::Prop { name, fallback: None } => name.clone(),
        Content::Prop { name, fallback: Some(value) } => format!("({name} ?? {value})"),
    }
}

impl Writer<'_> {
    fn name(&mut self, content: &Content) {
        if let Content::Prop { name, .. } = content {
            self.used.insert(name.clone());
        }
    }

    /// What a canvas shows, as an object.
    fn look(&mut self, look: &shaders::Look) -> String {
        self.shaders.insert(look.program.clone());
        look.object()
    }

    fn argument(&mut self, name: &str, arg: &Arg, unit: usize, depth: usize) -> String {
        match arg {
            Arg::Text(Content::Literal(text)) => attribute(name, text),
            Arg::Text(content) => {
                self.name(content);
                format!("{name}={{{}}}", expression(content))
            }
            Arg::Flag(Content::Literal(value)) if value == "true" => name.to_owned(),
            Arg::Flag(content) => {
                self.name(content);
                match content {
                    Content::Prop { name: prop, fallback: Some(value) } => format!("{name}={{{prop} ?? {value}}}"),
                    other => format!("{name}={{{}}}", flag(other)),
                }
            }
            Arg::Choice(value) => {
                let value = crate::tokens::slug(value);
                let boolean = self.units[unit].choices.iter().any(|c| c.prop == name && c.boolean);
                if boolean { format!("{name}={{{value}}}") } else { attribute(name, &value) }
            }
            Arg::Node(element) => format!("{name}={{\n{}{}}}", self.tag(element, depth + 2, None), "  ".repeat(depth + 1)),
            Arg::Look { look, prop } => {
                let look = look.as_ref().map_or_else(|| "false".to_owned(), |look| self.look(look));
                self.used.extend(prop.clone());
                let passed = prop.as_ref().map_or_else(String::new, |prop| format!("{prop} ?? "));
                format!("{name}={{{passed}{look}}}")
            }
            Arg::Pass(prop) => {
                self.used.insert(prop.clone());
                format!("{name}={{{prop}}}")
            }
        }
    }

    fn open_tag(&mut self, element: &Element, depth: usize, root: Option<&[String]>) -> (String, Vec<String>) {
        let mut attributes: Vec<String> = element.note.iter().map(|note| format!("/* {} */", note.replace("*/", "* /"))).collect();
        let name = match &element.call {
            Some(call) => {
                let name = self.units[call.unit].name.clone();
                self.imports.insert(name.clone());
                attributes.extend(call.args.iter().map(|(arg, value)| self.argument(arg, value, call.unit, depth)));
                name
            }
            None if element.tag == "canvas" => "Shader".to_owned(),
            None => element.tag.to_owned(),
        };
        // What the element's class is, as an expression and as an attribute.
        let class = element.class.as_deref().and_then(|class| match self.look {
            None => Some((format!("styles.{class}"), format!("className={{styles.{class}}}"))),
            Some(look) => look.get(class).filter(|list| !list.is_empty()).map(|list| (utilities(list), format!("className=\"{list}\""))),
        });
        match (root, class) {
            (Some(_), Some((class, _))) => {
                self.used.insert("className".into());
                attributes.push(format!("className={{[{class}, className].filter(Boolean).join(' ')}}"));
            }
            (Some(_), None) => {
                self.used.insert("className".into());
                attributes.push("className={className}".into());
            }
            (None, Some((_, attribute))) => attributes.push(attribute),
            (None, None) => {}
        }
        if element.tag == "canvas" {
            self.shaders.insert("Shader".to_owned());
        }
        match (&element.given, &element.shader) {
            (Some(prop), Some(shader)) => attributes.push(format!("{{...({prop} ?? {})}}", self.look(shader))),
            (Some(prop), None) => attributes.push(format!("{{...{prop}}}")),
            (None, Some(shader)) => {
                self.shaders.insert(shader.program.clone());
                attributes.extend(shader.attributes());
            }
            (None, None) => {}
        }
        if element.tilts && element.call.is_none() {
            self.tilts = true;
            attributes.push("onPointerMove={tilt}".into());
        }
        for (key, value) in &element.attributes {
            // The root carries the hook its caller passes, or its own.
            if root.is_some() && *key == "data-part" && element.call.is_none() {
                continue;
            }
            if *key == "src" {
                attributes.push(format!("src={{new URL('./{value}', import.meta.url).href}}"));
            } else if value.is_empty() && element.tag == "video" {
                attributes.push((*key).to_owned());
            } else {
                attributes.push(attribute(key, value));
            }
        }
        if let Some(extra) = root.filter(|_| element.call.is_none()) {
            attributes.extend_from_slice(extra);
            let own = element.attributes.iter().find(|a| a.0 == "data-part");
            match (self.hooked, own) {
                (true, own) => {
                    self.used.insert("'data-part': part".into());
                    let fallback = own.map_or_else(String::new, |(_, value)| format!(" ?? {}", quoted(value)));
                    attributes.push(format!("data-part={{part{fallback}}}"));
                }
                (false, Some((key, value))) => attributes.push(attribute(key, value)),
                (false, None) => {}
            }
        }
        if let Some(drawing) = &element.drawing {
            attributes.push(format!("viewBox=\"{}\"", drawing.view_box));
            attributes.push("fill=\"none\"".into());
            attributes.push("aria-hidden=\"true\"".into());
        }
        (name, attributes)
    }

    /// The returns of a component. The first branch holds the default variant, so it is what
    /// remains once the others have been tested.
    fn body(&mut self, unit: &Rendered) -> String {
        let mut body = String::new();
        for (position, branch) in unit.branches.iter().enumerate().skip(1).chain(unit.branches.iter().enumerate().take(1)) {
            let mut extra = Vec::new();
            for choice in &unit.choices {
                self.used.insert(choice.prop.clone());
                extra.push(format!("{}={{{}}}", choice.attribute, choice.prop));
            }
            if unit.disabled {
                self.used.insert("disabled".into());
                let attribute = if branch.root.tag == "button" { "disabled={disabled}" } else { "data-disabled={disabled || undefined}" };
                extra.push(attribute.into());
            }
            let returned = format!("return (\n{}", self.tag(&branch.root, if position == 0 { 2 } else { 3 }, Some(&extra)));
            if position == 0 {
                body.push_str(&format!("  {returned}  )\n"));
            } else {
                body.push_str(&format!("  if ({}) {{\n    {returned}    )\n  }}\n", condition(&unit.choices, &unit.branches, position, &mut self.used)));
            }
        }
        body
    }

    /// The element itself, without the condition or slot around it.
    fn tag(&mut self, element: &Element, depth: usize, root: Option<&[String]>) -> String {
        let indent = "  ".repeat(depth);
        let (name, attributes) = self.open_tag(element, depth, root);
        let mut head = format!("{indent}<{name}");
        let long = head.len() + attributes.iter().map(|a| a.len() + 1).sum::<usize>() > 100;
        for attribute in &attributes {
            if long {
                head.push_str(&format!("\n{indent}  {attribute}"));
            } else {
                head.push_str(&format!(" {attribute}"));
            }
        }
        let close = if long { format!("\n{indent}") } else { String::new() };
        let mut inside = String::new();
        if let Some(text) = &element.text {
            let text = match text {
                Content::Literal(text) => jsx_text(text),
                prop => {
                    self.name(prop);
                    format!("{{{}}}", expression(prop))
                }
            };
            if element.children.is_empty() {
                return format!("{head}{close}>{text}</{name}>\n");
            }
            inside.push_str(&format!("{indent}  {text}\n"));
        }
        if let Some(drawing) = &element.drawing {
            drawing.paths.iter().for_each(|path| inside.push_str(&format!("{indent}  {path}\n")));
        }
        // Styled runs sit on one line: a break between spans would add a space to the text.
        if !element.children.is_empty() && element.children.iter().all(|c| c.tag == "span" && c.text.is_some() && c.when.is_none()) && element.tag != "button" && element.text.is_none() && element.css.iter().any(|d| d.0 == "font-family") {
            let spans: String = element.children.iter().map(|c| self.tag(c, 0, None).trim_end().to_owned()).collect();
            return format!("{head}{close}>{spans}</{name}>\n");
        }
        for child in &element.children {
            inside.push_str(&self.node(child, depth + 1));
        }
        if inside.is_empty() {
            let close = if long { close } else { " ".into() };
            format!("{head}{close}/>\n")
        } else {
            format!("{head}{close}>\n{inside}{indent}</{name}>\n")
        }
    }

    /// An element where it sits among children: behind its condition and slot, after its note.
    fn node(&mut self, element: &Element, depth: usize) -> String {
        let indent = "  ".repeat(depth);
        let body = self.tag(element, depth + 1, None);
        let slot = element.slot.as_ref().inspect(|slot| {
            self.used.insert((*slot).clone());
        });
        let condition = element.when.as_ref().inspect(|when| self.name(when)).map(flag);
        // A use may take the shader away, or be the only one that has any.
        let condition = condition.or_else(|| {
            let prop = element.given.as_ref()?;
            self.used.insert(prop.clone());
            Some(if element.shader.is_some() { format!("{prop} !== false") } else { prop.clone() })
        });
        match (condition, slot) {
            (None, None) => self.tag(element, depth, None),
            (None, Some(slot)) => format!("{indent}{{{slot} ?? (\n{body}{indent})}}\n"),
            (Some(when), None) => format!("{indent}{{{when} && (\n{body}{indent})}}\n"),
            (Some(when), Some(slot)) => format!("{indent}{{{when} && ({slot} ?? (\n{body}{indent}))}}\n"),
        }
    }
}

fn union(choice: &Choice) -> String {
    if choice.boolean { "boolean".into() } else { choice.values.iter().map(|v| quoted(v)).collect::<Vec<_>>().join(" | ") }
}

/// The test for one branch, on the fewest axes that tell it from the other branches.
fn condition(choices: &[Choice], branches: &[Branch], at: usize, used: &mut BTreeSet<String>) -> String {
    let axes = choices.len().min(16);
    let mut masks: Vec<u32> = (0..1u32 << axes).collect();
    masks.sort_by_key(|mask| (mask.count_ones(), *mask));
    let project = |combo: &[String], mask: u32| -> Vec<(usize, String)> {
        combo.iter().enumerate().filter(|(axis, _)| mask & (1 << axis) != 0).map(|(axis, v)| (axis, v.clone())).collect()
    };
    let own = &branches[at].when;
    let apart = |mask: u32| {
        let others = branches.iter().enumerate().filter(|(n, _)| *n != at).flat_map(|(_, b)| &b.when);
        others.into_iter().all(|other| own.iter().all(|combo| project(combo, mask) != project(other, mask)))
    };
    let mask = masks.into_iter().find(|&mask| apart(mask)).unwrap_or((1 << axes) - 1);
    let mut seen = BTreeSet::new();
    let combos: Vec<Vec<(usize, String)>> = own.iter().map(|combo| project(combo, mask)).filter(|c| seen.insert(c.clone())).collect();
    let all: Vec<String> = combos
        .iter()
        .map(|combo| {
            let tests = combo.iter().map(|(axis, value)| {
                let choice = &choices[*axis];
                used.insert(choice.prop.clone());
                match (choice.boolean, value.as_str()) {
                    (true, "true") => choice.prop.clone(),
                    (true, _) => format!("!{}", choice.prop),
                    _ => format!("{} === {}", choice.prop, quoted(value)),
                }
            });
            tests.collect::<Vec<_>>().join(" && ")
        })
        .collect();
    if all.len() == 1 { all.join("") } else { all.iter().map(|c| format!("({c})")).collect::<Vec<_>>().join(" || ") }
}

/// What a component takes: the fields of its type, and the parameters its body reads.
struct Props {
    fields: Vec<String>,
    parameters: Vec<String>,
}

fn props(unit: &Rendered, used: &BTreeSet<String>) -> Props {
    let mut fields = Vec::new();
    let mut parameters = Vec::new();
    let mut declare = |name: &str, ty: String, default: Option<String>, read: bool| {
        fields.push(format!("  {name}?: {ty}\n"));
        if read {
            parameters.push(default.map_or_else(|| name.to_owned(), |value| format!("{name} = {value}")));
        }
    };
    for choice in &unit.choices {
        let default = if choice.boolean { choice.default.clone() } else { quoted(&choice.default) };
        declare(&choice.prop, union(choice), Some(default), used.contains(&choice.prop));
    }
    for prop in &unit.props {
        let read = used.contains(&prop.name);
        let (ty, default) = match prop.field {
            Field::Text => ("string", prop.default.as_deref().map(quoted)),
            Field::Visible => ("boolean", prop.default.clone()),
            Field::Component => ("ReactNode", None),
            Field::Shader => ("Look | false", None),
        };
        declare(&prop.name, ty.into(), default, read);
    }
    if unit.disabled {
        declare("disabled", "boolean".into(), Some("false".into()), used.contains("disabled"));
    }
    declare("className", "string".into(), None, used.contains("className"));
    if unit.hooked {
        fields.push("  'data-part'?: string\n".into());
        if used.contains("'data-part': part") {
            parameters.push("'data-part': part".into());
        }
    }
    Props { fields, parameters }
}

/// The module for one component, with its utilities or beside a CSS module.
pub fn module(units: &[Rendered], at: usize, look: Option<&Look>) -> String {
    let unit = &units[at];
    let mut writer = Writer { units, look, hooked: unit.hooked, used: BTreeSet::new(), imports: BTreeSet::new(), shaders: BTreeSet::new(), tilts: false };
    let body = writer.body(unit);
    let props = props(unit, &writer.used);

    let mut out = String::new();
    if unit.props.iter().any(|prop| prop.field == Field::Component) {
        out.push_str("import type { ReactNode } from 'react'\n");
    }
    // Components first, so their style sheets load before this one and placement here wins.
    for import in writer.imports.iter().filter(|name| **name != unit.name) {
        out.push_str(&format!("import {{ {import} }} from './{import}'\n"));
    }
    if unit.props.iter().any(|prop| prop.field == Field::Shader) {
        writer.shaders.insert("type Look".into());
    }
    if !writer.shaders.is_empty() {
        out.push_str(&format!("import {{ {} }} from './shader'\n", writer.shaders.iter().cloned().collect::<Vec<_>>().join(", ")));
    }
    if writer.tilts {
        out.push_str("import { tilt } from './tilt'\n");
    }
    if look.is_none() && body.contains("styles.") {
        out.push_str(&format!("import styles from './{}.module.css'\n", unit.name));
    }
    if !out.is_empty() {
        out.push('\n');
    }
    // Only a component of the browser may listen to the pointer.
    if writer.tilts {
        out.insert_str(0, "'use client'\n\n");
    }
    let name = &unit.name;
    out.push_str(&format!("export interface {name}Props {{\n{}}}\n\n", props.fields.concat()));
    let signature = props.parameters.join(", ");
    let parameters = if signature.len() > 80 { format!("\n  {},\n", props.parameters.join(",\n  ")) } else { format!(" {signature} ") };
    out.push_str(&format!("export function {name}({{{parameters}}}: {name}Props) {{\n{body}}}\n"));
    out
}
