//! A rendered component as an HTML page. HTML has no imports, so other components are written
//! out in place, under their own classes and style rules.

use std::collections::{BTreeMap, BTreeSet};

use super::element::{Arg, Content, Element};
use super::motion::{Named, keyframes};
use super::names::escaped;
use super::props::Field;
use super::shaders::{self, Look, Programs};
use super::variants::{Branch, Rendered, stylesheet};
use crate::tokens::slug;

/// The values a component's props take at one place it is used.
#[derive(Default)]
struct Given {
    values: BTreeMap<String, String>,
    nodes: BTreeMap<String, String>,
    /// What canvases show; none for one taken away.
    looks: BTreeMap<String, Option<Look>>,
}

struct Writer<'a> {
    units: &'a [Rendered],
    /// The components written, each after the ones it uses: a user's rules must load later to
    /// win where both place the same element.
    used: Vec<usize>,
    depth_left: usize,
}

fn class(unit: &Rendered, class: &str) -> String {
    format!("{}__{class}", slug(&unit.name))
}

impl Writer<'_> {
    fn resolve(&self, unit: usize, content: &Content, given: &Given) -> String {
        match content {
            Content::Literal(text) => text.clone(),
            Content::Prop { name, fallback } => {
                let default = || self.units[unit].props.iter().find(|p| p.name == *name).and_then(|p| p.default.clone());
                given.values.get(name).cloned().or_else(|| fallback.clone()).or_else(default).unwrap_or_default()
            }
        }
    }

    /// The tree a set of choices picks.
    fn branch<'a>(&self, unit: &'a Rendered, given: &Given) -> &'a Branch {
        let wanted: Vec<&String> = unit.choices.iter().map(|c| given.values.get(&c.prop).unwrap_or(&c.default)).collect();
        unit.branches.iter().find(|b| b.when.iter().any(|combo| combo.iter().eq(wanted.iter().copied()))).unwrap_or(&unit.branches[0])
    }

    fn component(&mut self, at: usize, given: &Given, extra: Option<&str>, depth: usize) -> String {
        let unit = &self.units[at];
        let branch = self.branch(unit, given);
        let mut attributes = String::new();
        for choice in &unit.choices {
            let value = given.values.get(&choice.prop).unwrap_or(&choice.default);
            attributes.push_str(&format!(" {}=\"{}\"", choice.attribute, escaped(value)));
        }
        if unit.disabled && given.values.get("disabled").is_some_and(|v| v == "true") {
            attributes.push_str(if branch.root.tag == "button" { " disabled" } else { " data-disabled" });
        }
        let mut root = branch.root.clone();
        if let Some(part) = given.values.get("data-part") {
            root.attributes.retain(|a| a.0 != "data-part");
            root.attributes.push(("data-part", part.clone()));
        }
        let html = self.element(at, &root, given, extra, &attributes, depth);
        if !self.used.contains(&at) {
            self.used.push(at);
        }
        html
    }

    fn call(&mut self, unit: usize, element: &Element, given: &Given, extra: Option<&str>, depth: usize) -> String {
        let Some(call) = &element.call else { return String::new() };
        let mut inner = Given::default();
        for (name, arg) in &call.args {
            match arg {
                Arg::Text(content) | Arg::Flag(content) => {
                    inner.values.insert(name.clone(), self.resolve(unit, content, given));
                }
                Arg::Choice(value) => {
                    inner.values.insert(name.clone(), slug(value));
                }
                Arg::Node(node) => {
                    inner.nodes.insert(name.clone(), self.element(unit, node, given, None, "", depth));
                }
                Arg::Look { look, prop } => {
                    let passed = prop.as_ref().and_then(|prop| given.looks.get(prop));
                    inner.looks.insert(name.clone(), passed.unwrap_or(look).clone());
                }
                Arg::Pass(prop) => {
                    if let Some(look) = given.looks.get(prop) {
                        inner.looks.insert(name.clone(), look.clone());
                    }
                    if let Some(html) = given.nodes.get(prop) {
                        inner.nodes.insert(name.clone(), html.clone());
                    }
                }
            }
        }
        let own = element.class.as_deref().map(|c| class(&self.units[unit], c));
        let classes = [own.as_deref(), extra].into_iter().flatten().collect::<Vec<_>>().join(" ");
        if let Some((_, part)) = element.attributes.iter().find(|a| a.0 == "data-part") {
            inner.values.insert("data-part".into(), part.clone());
        }
        if self.depth_left == 0 {
            return String::new();
        }
        self.depth_left -= 1;
        let out = self.component(call.unit, &inner, Some(&classes).filter(|c| !c.is_empty()).map(String::as_str), depth);
        self.depth_left += 1;
        out
    }

    fn element(&mut self, unit: usize, element: &Element, given: &Given, extra: Option<&str>, more: &str, depth: usize) -> String {
        if element.when.as_ref().is_some_and(|when| self.resolve(unit, when, given) == "false") {
            return String::new();
        }
        if let Some(html) = element.slot.as_ref().and_then(|slot| given.nodes.get(slot)) {
            return html.clone();
        }
        if element.call.is_some() {
            return self.call(unit, element, given, extra, depth);
        }
        let shader = element.given.as_ref().and_then(|prop| given.looks.get(prop)).map_or(element.shader.as_ref(), Option::as_ref);
        if element.tag == "canvas" && shader.is_none() {
            return String::new();
        }
        let indent = "  ".repeat(depth);
        let tag = element.tag;
        let own = element.class.as_deref().map(|c| class(&self.units[unit], c));
        let classes = [own.as_deref(), extra].into_iter().flatten().collect::<Vec<_>>().join(" ");
        let note: String = element.note.iter().map(|note| format!("{indent}<!-- {} -->\n", note.replace("--", "- -"))).collect();
        let mut head = format!("{note}{indent}<{tag}");
        if !classes.is_empty() {
            head.push_str(&format!(" class=\"{classes}\""));
        }
        for (name, value) in &element.attributes {
            match value.as_str() {
                "" if element.tag == "video" => head.push_str(&format!(" {}", name.to_lowercase())),
                value => head.push_str(&format!(" {name}=\"{}\"", escaped(value))),
            }
        }
        if let Some(shader) = shader {
            head.push_str(&format!(" data-shader=\"{}\" aria-hidden=\"true\"", escaped(&shader.json())));
        }
        if element.tilts {
            head.push_str(" data-tilt");
        }
        head.push_str(more);
        if let Some(drawing) = &element.drawing {
            let paths: String = drawing.paths.iter().map(|path| format!("{indent}  {}\n", jsx_to_html(path))).collect();
            return format!("{head} viewBox=\"{}\" fill=\"none\" aria-hidden=\"true\">\n{paths}{indent}</{tag}>\n", drawing.view_box);
        }
        if tag == "img" {
            return format!("{head}>\n");
        }
        if let Some(text) = &element.text {
            let text = escaped(&self.resolve(unit, text, given));
            let inside: String = element.children.iter().map(|child| self.element(unit, child, given, None, "", 0).trim_end().to_owned()).collect();
            return format!("{head}>{text}{inside}</{tag}>\n");
        }
        let inside: String = element.children.iter().map(|child| self.element(unit, child, given, None, "", depth + 1)).collect();
        if inside.is_empty() { format!("{head}></{tag}>\n") } else { format!("{head}>\n{inside}{indent}</{tag}>\n") }
    }
}

/// Drawings are written once, as JSX; HTML spells their attributes with dashes, and links an
/// image by its path.
fn jsx_to_html(path: &str) -> String {
    [
        (" strokeWidth=", " stroke-width="),
        (" strokeLinecap=", " stroke-linecap="),
        (" strokeLinejoin=", " stroke-linejoin="),
        (" fillRule=", " fill-rule="),
        (" stopColor=", " stop-color="),
        ("{new URL('./", "\""),
        ("', import.meta.url).href}", "\""),
    ]
    .iter()
    .fold(path.to_owned(), |path, (react, html)| path.replace(react, html))
}

/// The page and its style sheet: every variant of the component, one after another.
pub fn page(units: &[Rendered], at: usize, frames: &Named, programs: &Programs) -> (String, String) {
    let unit = &units[at];
    let mut writer = Writer { units, used: Vec::new(), depth_left: 16 };
    let mut body = String::new();
    let mut seen = BTreeSet::new();
    for combo in unit.branches.iter().flat_map(|b| &b.when) {
        if seen.insert(combo.clone()) {
            let mut given = Given::default();
            given.values.extend(unit.choices.iter().zip(combo).map(|(c, v)| (c.prop.clone(), v.clone())));
            given.values.extend(unit.props.iter().filter(|p| p.field != Field::Component).filter_map(|p| Some((p.name.clone(), p.default.clone()?))));
            body.push_str(&writer.component(at, &given, None, 2));
        }
    }
    let mut css: Vec<String> = writer.used.iter().map(|&used| stylesheet(&units[used].rules, &|c| class(&units[used], c))).collect();
    css.extend(Some(keyframes(writer.used.iter().flat_map(|&used| &units[used].rules), frames)).filter(|frames| !frames.is_empty()));
    let scripts = [programs.script(&body), body.contains(" data-tilt").then(shaders::tilt_script)];
    let scripts: String = scripts.into_iter().flatten().map(|script| format!("    <script type=\"module\">\n{script}    </script>\n")).collect();
    let name = &unit.name;
    let html = format!(
        "<!doctype html>\n<html>\n  <head>\n    <meta charset=\"utf-8\">\n    <title>{name}</title>\n    <link rel=\"stylesheet\" href=\"tokens.css\">\n    <link rel=\"stylesheet\" href=\"{name}.css\">\n  </head>\n  <body>\n{body}{scripts}  </body>\n</html>\n"
    );
    (html, css.join("\n"))
}
