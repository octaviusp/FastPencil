//! Shaders in a browser: each is a canvas under what its layer holds, and one small runtime that
//! comes along only where a design has any draws them all.

use std::collections::{BTreeMap, BTreeSet};

use super::element::Element;
use super::motion::hold_under;
use super::names::{Unique, camel, quoted};
use super::style::{Sheet, px};
use super::tree::Layer;
use crate::page::Paint;
use crate::shader::{Shader, needed};
use crate::tokens::number;

const RUNTIME: &str = include_str!("runtime.js");
const TILT: &str = include_str!("tilt.js");

/// The programs of a design, each with the name it has in the code.
#[derive(Default)]
pub struct Programs(BTreeMap<String, String>);

/// What a canvas shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    pub program: String,
    pub colors: Vec<String>,
    /// The numbers it has otherwise than the program says.
    pub numbers: Vec<(String, String)>,
    pub speed: f32,
    /// Whether it shows only through the letters of a text.
    pub letters: bool,
}

fn painted(layer: &Layer) -> Option<&Shader> {
    layer.fills.iter().rev().find_map(|paint| if let Paint::Shader(shader) = paint.plain() { Some(&**shader) } else { None })
}

/// Whether a layer takes a canvas: a browser gives a program neither the layer nor what is under it.
pub fn runs(layer: &Layer) -> bool {
    painted(layer).is_some_and(|shader| !shader.uses.behind && !shader.uses.content)
}

/// The shader that a layer has a canvas for.
pub fn shown(layer: &Layer) -> Option<&Shader> {
    painted(layer).filter(|_| layer.filter.is_none() && runs(layer))
}

impl Programs {
    pub fn new<'a>(roots: impl Iterator<Item = &'a Layer>) -> Self {
        fn collect<'a>(layer: &'a Layer, into: &mut BTreeSet<(&'a str, &'a str)>) {
            into.extend(painted(layer).filter(|_| runs(layer)).map(|shader| (shader.name.as_str(), &*shader.source)));
            layer.children.iter().for_each(|child| collect(child, into));
        }
        let mut found = BTreeSet::new();
        roots.for_each(|root| collect(root, &mut found));
        let mut unique = Unique::default();
        // What the runtime exports besides.
        ["shader", "tilt"].into_iter().for_each(|name| drop(unique.take(name)));
        let mut names = BTreeMap::new();
        for (name, source) in found {
            names.entry(source.to_owned()).or_insert_with(|| unique.take(&camel(name, "program")));
        }
        Self(names)
    }

    /// The programs named, as constants of a module: what FastPencil lends a program goes before it.
    fn constants(&self, wanted: &dyn Fn(&str) -> bool, export: &str) -> String {
        let mut own: Vec<(&String, &String)> = self.0.iter().filter(|(_, name)| wanted(name)).map(|(source, name)| (name, source)).collect();
        own.sort();
        let lent: BTreeSet<&str> = own.iter().flat_map(|(_, source)| needed(source)).map(|(name, _)| name).collect();
        let mut out = String::new();
        if !lent.is_empty() {
            out.push_str("/** Functions that the programs share. */\nconst glsl = {\n");
            for (name, text) in crate::shader::lent().filter(|(name, _)| lent.contains(name)) {
                out.push_str(&format!("  {name}: `{}`,\n", template(text)));
            }
            out.push_str("}\n\n");
        }
        for (name, source) in own {
            let uses: String = needed(source).iter().map(|(name, _)| format!("${{glsl.{name}}}\n")).collect();
            out.push_str(&format!("{export}const {name} = `{uses}{}`\n\n", template(&plain(source))));
        }
        out
    }

    /// `shader.ts`: the programs, the runtime and the component that shows them.
    pub fn module(&self) -> Option<String> {
        if self.0.is_empty() {
            return None;
        }
        let (types, code) = RUNTIME.split_once("//---\n")?;
        let programs = self.constants(&|_| true, "export ");
        Some(format!("'use client'\n\nimport {{ createElement, useEffect, useRef }} from 'react'\n\n{}\n{programs}{}\n{COMPONENT}", typed(types), typed(code)))
    }

    /// The same as the script of a page that shows some of them.
    pub fn script(&self, body: &str) -> Option<String> {
        let shown = |name: &str| body.contains(&format!("&quot;program&quot;:&quot;{name}&quot;"));
        let names: Vec<&str> = self.0.values().map(String::as_str).filter(|name| shown(name)).collect();
        let (_, code) = RUNTIME.split_once("//---\n").filter(|_| !names.is_empty())?;
        let programs = self.constants(&shown, "");
        let start = format!(
            "const programs = {{ {} }}\nfor (const canvas of document.querySelectorAll('canvas[data-shader]')) {{\n  const look = JSON.parse(canvas.dataset.shader)\n  paint(canvas, {{ ...look, program: programs[look.program] }})\n}}\n",
            names.join(", ")
        );
        Some(format!("{programs}{}\n{start}", untyped(code)).replace("</", "<\\/"))
    }
}

const COMPONENT: &str = "/** A canvas that a program paints, sized and placed by its class. */
export function Shader({ className, ...look }: Look & { className?: string }) {
  const canvas = useRef<HTMLCanvasElement>(null)
  const said = JSON.stringify(look)
  useEffect(() => paint(canvas.current!, JSON.parse(said)), [said])
  return createElement('canvas', { ref: canvas, className, 'aria-hidden': true })
}
";

/// `tilt.ts`, for what leans to the pointer.
pub fn tilt() -> String {
    typed(TILT).replacen("\nfunction", "\nexport function", 1)
}

pub fn tilt_script() -> String {
    format!("{}\nfor (const element of document.querySelectorAll('[data-tilt]')) element.addEventListener('pointermove', tilt)\n", untyped(TILT))
}

/// The runtime is JavaScript whose types are notes: `/*: T*/` after a name, `/*as T*/` after a
/// value, `/*!*/` and `/*?*/`. `with` says what each becomes.
fn noted(code: &str, with: impl Fn(&str) -> String) -> String {
    let (mut out, mut rest) = (String::with_capacity(code.len()), code);
    while let Some(at) = rest.find("/*") {
        let Some(end) = rest[at..].find("*/").map(|end| at + end) else { break };
        let note = &rest[at + 2..end];
        out.push_str(&rest[..at]);
        if note.starts_with('*') {
            out.push_str(&rest[at..end + 2])
        } else {
            out.push_str(&with(note))
        }
        rest = &rest[end + 2..];
    }
    out + rest
}

fn typed(code: &str) -> String {
    noted(code, |note| if note.starts_with("as ") { format!(" {note}") } else { note.replacen(":<", "<", 1) })
}

fn untyped(code: &str) -> String {
    noted(code, |_| String::new())
}

/// A program without the lines that its head says already.
fn plain(source: &str) -> String {
    let said = |line: &&str| !["#version", "#extension", "precision "].iter().any(|start| line.trim_start().starts_with(start));
    source.lines().filter(said).collect::<Vec<_>>().join("\n").trim().to_owned() + "\n"
}

/// Text between backticks.
fn template(text: &str) -> String {
    text.replace('\\', "\\\\").replace('`', "\\`").replace("${", "\\${")
}

/// How far a program blurs what is under its layer.
fn blur(shader: &Shader) -> f32 {
    let Some((_, call)) = shader.source.split_once("behind(") else { return 0.0 };
    let mut depth = 0;
    let end = call.find(|letter: char| {
        depth += i32::from(letter == '(') - i32::from(letter == ')');
        depth < 0
    });
    let by = call[..end.unwrap_or(call.len())].rsplit(',').next().unwrap_or_default().trim();
    let named = || shader.values.iter().find(|(name, _)| by.split(|letter: char| !letter.is_alphanumeric() && letter != '_').any(|word| word == name)).map(|(_, value)| *value);
    by.parse().ok().or_else(named).unwrap_or(0.0)
}

/// What the runtime needs to know to show the shader of a layer.
pub fn look(sheet: &Sheet, layer: &Layer) -> Option<Look> {
    let shader = shown(layer)?;
    let usual = crate::shader::numbers(&shader.source).unwrap_or_default();
    let numbers = shader.values.iter().filter(|value| !usual.contains(value)).map(|(name, value)| (name.clone(), value.to_string())).collect();
    let program = sheet.programs.0.get(&*shader.source).cloned().unwrap_or_default();
    Some(Look { program, colors: shader.colors.iter().map(|color| sheet.hex(*color)).collect(), numbers, speed: shader.speed, letters: layer.text.is_some() })
}

/// Puts the canvas of a layer's shader under what its element holds, or what comes nearest to it.
/// With a prop, by its name, there is a canvas for what a use gives, though the layer has none.
pub fn add(sheet: &Sheet, layer: &Layer, given: Option<&str>, element: &mut Element) {
    note(layer, element);
    let shader = look(sheet, layer);
    if (shader.is_some() || given.is_some()) && !matches!(element.tag, "svg" | "img" | "video") {
        canvas(shader, given, element);
    }
}

/// Says what a browser cannot do of a layer's shader, and does what comes nearest.
fn note(layer: &Layer, element: &mut Element) {
    if let Some(shader) = &layer.filter {
        element.note.push(format!("{}: its shader ({}) works on the pixels of the layer, which a browser does not give it. The layer is here without that effect.", layer.name, shader.name));
        return;
    }
    let Some(shader) = painted(layer) else { return };
    if !runs(layer) {
        let blur = blur(shader);
        if blur > 0.0 && !element.css.iter().any(|(name, _)| *name == "backdrop-filter") {
            element.css.push(("backdrop-filter", format!("blur({})", px(blur))));
        }
        element.note.push(format!("{}: its shader ({}) bends what is under the layer, which a browser does not give it. Here that is only blurred.", layer.name, shader.name));
    } else if matches!(element.tag, "svg" | "img" | "video") {
        element.note.push(format!("{}: its shader ({}) fills a drawing, which has its first color here.", layer.name, shader.name));
    }
}

fn canvas(shader: Option<Look>, given: Option<&str>, element: &mut Element) {
    // A canvas fills the inside of a border, and the layer has its shader under it too.
    let border = element.css.iter().find(|(name, _)| *name == "border").and_then(|(_, line)| line.split_once("px")?.0.parse::<f32>().ok()).unwrap_or(0.0);
    let side = if border > 0.0 { format!("calc(100% + {})", px(border * 2.0)) } else { "100%".into() };
    // It would be over the border, which has corners of its own inside.
    let radius = element.css.iter().find(|(name, _)| *name == "border-radius").map_or("0px", |(_, radius)| radius.as_str());
    let corners = if border > 0.0 { ("clip-path", format!("inset({} round calc({radius} - {}))", px(border), px(border))) } else { ("border-radius", "inherit".into()) };
    let css = vec![
        ("position", "absolute".into()),
        ("top", px(-border)),
        ("left", px(-border)),
        ("z-index", "-1".into()),
        ("width", side.clone()),
        ("height", side),
        corners,
        ("pointer-events", "none".into()),
    ];
    element.children.push(Element { tag: "canvas", label: "canvas".into(), css, shader, given: given.map(str::to_owned), ..Element::default() });
    hold_under(&mut element.css);
}

impl Look {
    /// As the attributes of `<Shader>`.
    pub fn attributes(&self) -> Vec<String> {
        self.fields().into_iter().map(|(name, value)| if value == "true" { name.to_owned() } else { format!("{name}={{{value}}}") }).collect()
    }

    /// As an object of a module.
    pub fn object(&self) -> String {
        format!("{{ {} }}", self.fields().into_iter().map(|(name, value)| format!("{name}: {value}")).collect::<Vec<_>>().join(", "))
    }

    /// What it says, each as an expression.
    fn fields(&self) -> Vec<(&'static str, String)> {
        let colors: Vec<String> = self.colors.iter().map(|color| quoted(color)).collect();
        let mut out = vec![("program", self.program.clone()), ("colors", format!("[{}]", colors.join(", ")))];
        if !self.numbers.is_empty() {
            out.push(("numbers", format!("{{ {} }}", self.numbers.iter().map(|(name, value)| format!("{name}: {value}")).collect::<Vec<_>>().join(", "))));
        }
        if (self.speed - 1.0).abs() > f32::EPSILON {
            out.push(("speed", number(self.speed.into())));
        }
        out.extend(self.letters.then(|| ("letters", "true".to_owned())));
        out
    }

    /// As the JSON of a canvas in a page.
    pub fn json(&self) -> String {
        let colors: Vec<String> = self.colors.iter().map(|color| format!("\"{color}\"")).collect();
        let mut out = format!("{{\"program\":\"{}\",\"colors\":[{}]", self.program, colors.join(","));
        if !self.numbers.is_empty() {
            out.push_str(&format!(",\"numbers\":{{{}}}", self.numbers.iter().map(|(name, value)| format!("\"{name}\":{value}")).collect::<Vec<_>>().join(",")));
        }
        if (self.speed - 1.0).abs() > f32::EPSILON {
            out.push_str(&format!(",\"speed\":{}", number(self.speed.into())));
        }
        if self.letters {
            out.push_str(",\"letters\":true");
        }
        out + "}"
    }
}
