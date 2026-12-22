//! A component's variants as one rendering: variants with the same structure share a tree and
//! differ by `data-` attribute rules, state variants become pseudo classes, and only a change of
//! structure makes a second tree.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use super::element::{Element, Lowering};
use super::names::{Unique, camel};
use super::props::{Prop, Unit};
use super::react::is_state_axis;
use super::style::{Css, undone};
use crate::tokens::slug;

/// A choice the component takes as a prop.
#[derive(Debug, Clone)]
pub struct Choice {
    pub prop: String,
    pub attribute: String,
    /// Values as they appear in code.
    pub values: Vec<String>,
    pub default: String,
    pub boolean: bool,
}

pub struct Branch {
    /// The choices that pick this tree, one value per `Choice`.
    pub when: Vec<Vec<String>>,
    pub root: Element,
}

/// What must hold on a component's root for a rule to apply: the variant, and the state.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Qualifier {
    /// The attributes that pick the variant, with their values.
    pub when: Vec<(String, String)>,
    /// A pseudo class or an attribute selector; empty at rest.
    pub state: &'static str,
}

impl Qualifier {
    pub fn is_empty(&self) -> bool {
        self.when.is_empty() && self.state.is_empty()
    }

    /// As a selector. The attributes add no weight, so what a use of the component sets wins.
    fn selector(&self) -> String {
        let picked: String = self.when.iter().map(|(attribute, value)| format!("[{attribute}=\"{value}\"]")).collect();
        if picked.is_empty() { self.state.to_owned() } else { format!(":where({picked}){}", self.state) }
    }
}

/// One rule: a root class, what must hold on it, and the element under it.
#[derive(Debug)]
pub struct Rule {
    pub root: String,
    pub qualifier: Qualifier,
    pub child: Option<String>,
    pub part: Option<String>,
    pub css: Css,
}

pub struct Rendered {
    pub name: String,
    /// Whether a caller hooks this component's use, so its root must take `data-part`.
    pub hooked: bool,
    pub choices: Vec<Choice>,
    pub disabled: bool,
    pub props: Vec<Prop>,
    pub branches: Vec<Branch>,
    pub rules: Vec<Rule>,
}

fn state(value: &str) -> Option<&'static str> {
    match slug(value).as_str() {
        "default" | "rest" | "normal" | "enabled" | "idle" => Some(""),
        "hover" | "hovered" => Some(":hover"),
        "focus" | "focused" | "focus-visible" => Some(":focus-visible"),
        "pressed" | "active" => Some(":active"),
        "disabled" => Some("disabled"),
        _ => None,
    }
}

/// What must match for two elements to share markup: everything but their CSS.
fn signature(element: &Element, out: &mut String) {
    let _ = write!(out, "({} {:?}{:?}{:?}{:?}", element.tag, element.text, element.attributes, element.slot, element.when);
    if let Some(call) = &element.call {
        let _ = write!(out, "{} {:?}", call.unit, call.args);
    }
    if let Some(drawing) = &element.drawing {
        out.extend(drawing.paths.iter().map(String::as_str));
    }
    element.children.iter().for_each(|child| signature(child, out));
    out.push(')');
}

/// A declaration block, over what the component it reaches into declares there.
#[derive(Clone, Copy)]
struct Block<'a> {
    css: &'a Css,
    under: &'a Css,
}

impl<'a> Block<'a> {
    fn value(self, property: &str) -> Option<&'a str> {
        self.css.iter().chain(self.under).find(|d| d.0 == property).map(|d| d.1.as_str())
    }
}

/// Where a declaration block goes: an element, or a hook inside the component it calls.
struct Slot<'a> {
    css: &'a Css,
    element: usize,
    part: Option<&'a str>,
}

/// Every block of a tree, in a fixed order.
fn flatten<'a>(element: &'a Element, at: &mut usize, out: &mut Vec<Slot<'a>>) {
    let index = *at;
    *at += 1;
    out.push(Slot { css: &element.css, element: index, part: None });
    out.extend(element.parts.iter().map(|part| Slot { css: &part.css, element: index, part: Some(&part.selector) }));
    element.below().for_each(|child| flatten(child, at, out));
}

/// The blocks of another tree laid over a base one; a tree of another shape still matches as far
/// as positions and tags go.
fn aligned<'a>(base: &Element, other: Option<&'a Element>, out: &mut Vec<Option<Block<'a>>>) {
    let other = other.filter(|other| other.tag == base.tag);
    out.push(other.map(|o| Block { css: &o.css, under: &o.under }));
    let part = |name: &str| other?.parts.iter().find(|p| p.selector == name).map(|p| Block { css: &p.css, under: &p.under });
    out.extend(base.parts.iter().map(|p| part(&p.selector)));
    for (position, child) in base.below().enumerate() {
        aligned(child, other.and_then(|o| o.below().nth(position)), out);
    }
}

/// The fewest axes, `required` among them, whose values decide each row's outcome.
fn deciding<T: PartialEq>(rows: &[(&[String], T)], required: u32) -> u32 {
    let axes = rows.first().map_or(0, |row| row.0.len().min(16));
    let mut masks: Vec<u32> = (0..1u32 << axes).filter(|mask| mask & required == required).collect();
    masks.sort_by_key(|mask| (mask.count_ones(), *mask));
    let decides = |mask: u32| {
        rows.iter().enumerate().all(|(at, row)| rows[..at].iter().all(|other| !same(row.0, other.0, mask) || other.1 == row.1))
    };
    masks.into_iter().find(|&mask| decides(mask)).unwrap_or((1 << axes) - 1)
}

/// Whether two rows agree on the axes of `mask`.
fn same(a: &[String], b: &[String], mask: u32) -> bool {
    a.iter().zip(b).enumerate().all(|(axis, (x, y))| mask & (1 << axis) == 0 || x == y)
}

/// The attributes that pick a variant, on the axes of `mask`.
fn attributes(choices: &[(usize, Choice)], values: &[String], mask: u32) -> Vec<(String, String)> {
    let pairs = choices.iter().zip(values).enumerate().filter(|(axis, _)| mask & (1 << axis) != 0);
    pairs.map(|(_, ((_, choice), value))| (choice.attribute.clone(), value.clone())).collect()
}

const PSEUDO: [&str; 4] = [":hover", ":focus-visible", ":active", "disabled"];

/// What the variants of one tree change, as `(pseudo order, qualifier, block, declaration)`.
/// Each property is selected by only the axes that decide it, and a state's selector is never
/// weaker than the rest rule it has to win over.
fn restyles(choices: &[(usize, Choice)], variants: &[Variant], members: &[usize], button: bool) -> Vec<(usize, Qualifier, usize, (&'static str, String))> {
    let base = &variants[members[0]].root;
    fn over<'a>(base: &Element, variant: &'a Variant) -> Vec<Option<Block<'a>>> {
        let mut out = Vec::new();
        aligned(base, Some(&variant.root), &mut out);
        out
    }
    // What one state changes, by the row of the rest variant it belongs to.
    type State<'a> = Vec<(usize, Vec<Option<Block<'a>>>)>;
    let rest: Vec<(&[String], Vec<Option<Block>>)> = members.iter().map(|&m| (&variants[m].choices[..], over(base, &variants[m]))).collect();
    let states: Vec<State> = PSEUDO
        .iter()
        .map(|pseudo| {
            let found = members.iter().enumerate().filter_map(|(row, &m)| {
                let state = variants.iter().find(|v| v.pseudo == *pseudo && v.choices == variants[m].choices)?;
                Some((row, over(base, state)))
            });
            found.collect()
        })
        .collect();
    let mut out = Vec::new();
    let blocks = rest.first().map_or(0, |row| row.1.len());
    for block in 0..blocks {
        let mut properties: Vec<&'static str> = Vec::new();
        for (_, row) in rest.iter().map(|(c, r)| (c, r)).chain(states.iter().flatten().map(|(n, r)| (&rest[*n].0, r))) {
            for (property, _) in row[block].into_iter().flat_map(|b| b.css) {
                if !properties.contains(property) {
                    properties.push(property);
                }
            }
        }
        for property in properties {
            let at_rest: Vec<(&[String], Option<&str>)> = rest.iter().map(|(c, row)| (*c, row[block].and_then(|b| b.value(property)))).collect();
            let mask = deciding(&at_rest, 0);
            let written = |value: Option<&str>| (property, value.map_or_else(|| undone(property), str::to_owned));
            for (values, found) in &at_rest {
                if *found != at_rest[0].1 {
                    out.push((0, Qualifier { when: attributes(choices, values, mask), state: "" }, block, written(*found)));
                }
            }
            for (order, state) in states.iter().enumerate() {
                let rows: Vec<(&[String], Option<&str>)> = state.iter().map(|(n, row)| (rest[*n].0, row[block].and_then(|b| b.value(property)))).collect();
                let changes: Vec<bool> = state.iter().zip(&rows).map(|((n, _), row)| row.1 != at_rest[*n].1).collect();
                if !changes.contains(&true) {
                    continue;
                }
                let mask = deciding(&rows, mask);
                let state = match (PSEUDO[order], button) {
                    ("disabled", true) => ":disabled",
                    ("disabled", false) => "[data-disabled]",
                    (pseudo, _) => pseudo,
                };
                for (row, _) in rows.iter().zip(&changes).filter(|(_, changed)| **changed) {
                    out.push((order + 1, Qualifier { when: attributes(choices, row.0, mask), state }, block, written(row.1)));
                }
            }
        }
    }
    let mut seen = BTreeSet::new();
    out.retain(|entry| seen.insert((entry.0, entry.1.selector(), entry.2, entry.3.clone())));
    // Pseudo classes of equal weight are ordered so that pressing beats hovering.
    out.sort_by_cached_key(|entry| (entry.0, entry.1.selector(), entry.2));
    out
}

/// Names each styled element's class. The items of a list, which are all alike, share one.
fn name_classes(element: &mut Element, styled: &[bool], at: &mut usize, unique: &mut Unique) {
    let index = *at;
    *at += 1;
    element.class = styled[index].then(|| unique.take(&camel(&element.label, "box")));
    let mut item: Option<(Css, Option<String>)> = None;
    for child in element.below_mut() {
        let alike = item.as_ref().filter(|(css, _)| child.tag == "li" && child.css == *css).map(|(_, class)| class.clone());
        name_classes(child, styled, at, unique);
        match alike {
            Some(class) => child.class = class,
            None if child.tag == "li" => item = Some((child.css.clone(), child.class.clone())),
            None => {}
        }
    }
}

fn classes(element: &Element, out: &mut Vec<Option<String>>) {
    out.push(element.class.clone());
    element.below().for_each(|child| classes(child, out));
}

struct Variant {
    choices: Vec<String>,
    pseudo: &'static str,
    root: Element,
}

fn choices(unit: &Unit, state_axis: Option<usize>) -> Vec<(usize, Choice)> {
    let mut choices = Vec::new();
    for (at, axis) in unit.axes.iter().enumerate().filter(|&(at, _)| Some(at) != state_axis) {
        let boolean = axis.values.iter().all(|v| matches!(slug(v).as_str(), "true" | "false"));
        let values: Vec<String> = axis.values.iter().map(|v| slug(v)).collect();
        let default = unit.variants.first().map_or_else(String::new, |v| slug(&v.values[at]));
        let prop = camel(&axis.name, "variant");
        let attribute = format!("data-{}", slug(&prop));
        choices.push((at, Choice { prop, attribute, values, default, boolean }));
    }
    choices
}

/// Lowers every variant of a unit and folds them together.
pub fn render(lowering: &mut Lowering, unit: &Unit) -> Rendered {
    let state_axis = unit.axes.iter().position(is_state_axis);
    let choices = choices(unit, state_axis);
    let variants: Vec<Variant> = unit
        .variants
        .iter()
        .map(|variant| Variant {
            choices: choices.iter().map(|(at, _)| slug(&variant.values[*at])).collect(),
            pseudo: state_axis.and_then(|at| state(&variant.values[at])).unwrap_or(""),
            root: lowering.root(&variant.root),
        })
        .collect();

    // Variants at rest decide the markup; a state only restyles it.
    let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
    for (at, variant) in variants.iter().enumerate().filter(|(_, v)| v.pseudo.is_empty()) {
        let mut key = String::new();
        signature(&variant.root, &mut key);
        match groups.iter_mut().find(|(other, _)| *other == key) {
            Some((_, members)) => members.push(at),
            None => groups.push((key, vec![at])),
        }
    }
    if groups.is_empty() {
        groups.push((String::new(), vec![0]));
    }

    let disabled = variants.iter().any(|v| v.pseudo == "disabled");
    let mut unique = Unique::default();
    let (mut branches, mut rules) = (Vec::new(), Vec::new());
    for (_, members) in groups {
        let base = &variants[members[0]].root;
        let restyled = restyles(&choices, &variants, &members, base.tag == "button");

        let mut slots = Vec::new();
        flatten(base, &mut 0, &mut slots);
        let elements = slots.last().map_or(0, |_| slots.iter().map(|s| s.element).max().unwrap_or(0) + 1);
        let mut styled = vec![false; elements];
        for (block, slot) in slots.iter().enumerate() {
            styled[slot.element] |= !slot.css.is_empty() || restyled.iter().any(|r| r.2 == block);
        }
        // A rule under a root with no styles of its own still needs the root's class.
        let reaches_down = !restyled.is_empty() || slots.iter().any(|s| s.part.is_some() && !s.css.is_empty());
        styled[0] |= reaches_down;
        let mut root = base.clone();
        name_classes(&mut root, &styled, &mut 0, &mut unique);

        let mut names = Vec::new();
        classes(&root, &mut names);
        let root_class = names[0].clone().unwrap_or_default();
        let rule = |qualifier: Qualifier, slot: &Slot, css: Css| Rule {
            root: root_class.clone(),
            qualifier,
            child: (slot.element > 0).then(|| names[slot.element].clone()).flatten(),
            part: slot.part.map(str::to_owned),
            css,
        };
        let mut shared = BTreeSet::new();
        let first = |slot: &&Slot| slot.part.is_some() || names[slot.element].as_ref().is_none_or(|class| shared.insert(class.clone()));
        rules.extend(slots.iter().filter(|slot| !slot.css.is_empty()).filter(first).map(|slot| rule(Qualifier::default(), slot, slot.css.clone())));
        for group in restyled.chunk_by(|a, b| (a.0, &a.1, a.2) == (b.0, &b.1, b.2)) {
            let css = group.iter().map(|entry| entry.3.clone()).collect();
            rules.push(rule(group[0].1.clone(), &slots[group[0].2], css));
        }
        branches.push(Branch { when: members.iter().map(|&m| variants[m].choices.clone()).collect(), root });
    }

    Rendered {
        name: unit.name.clone(),
        hooked: false,
        choices: choices.into_iter().map(|(_, choice)| choice).collect(),
        disabled,
        props: unit.props.clone(),
        branches,
        rules,
    }
}

fn selector(rule: &Rule, class: &dyn Fn(&str) -> String) -> String {
    let root = format!(".{}{}", class(&rule.root), rule.qualifier.selector());
    // An element at rest is its own class; variants, states, and hooks reach it through the root.
    let mut selector = match &rule.child {
        Some(child) if rule.qualifier.is_empty() && rule.part.is_none() => format!(".{}", class(child)),
        Some(child) => format!("{root} .{}", class(child)),
        None => root,
    };
    if let Some(part) = &rule.part {
        let _ = write!(selector, " {part}");
    }
    selector
}

/// The rules as a style sheet; `class` spells a class name. Variants of one root that declare the
/// same thing share one block, among rules of the same state: any other would go before the rule
/// it is laid over.
pub fn stylesheet(rules: &[Rule], class: &dyn Fn(&str) -> String) -> String {
    let state = |rule: &Rule| PSEUDO.iter().position(|p| rule.qualifier.selector().ends_with(p)).map_or(0, |at| at + 1);
    let mut blocks: Vec<(usize, Option<&str>, &Css, Vec<String>)> = Vec::new();
    for rule in rules {
        let (state, root) = (state(rule), (!rule.qualifier.is_empty()).then_some(rule.root.as_str()));
        match blocks.iter_mut().find(|b| root.is_some() && b.1 == root && b.0 == state && *b.2 == rule.css) {
            Some(block) => block.3.push(selector(rule, class)),
            None => blocks.push((state, root, &rule.css, vec![selector(rule, class)])),
        }
    }
    let mut out = String::new();
    for (.., css, selectors) in blocks {
        if !out.is_empty() {
            out.push('\n');
        }
        let _ = writeln!(out, "{} {{", selectors.join(",\n"));
        for (property, value) in css {
            let _ = writeln!(out, "  {property}: {value};");
        }
        out.push_str("}\n");
    }
    out
}

/// Whether an axis holds interaction states, which CSS drives rather than a prop.
pub fn all_states(values: &[String]) -> bool {
    values.iter().all(|v| state(v).is_some()) && values.iter().any(|v| state(v).is_some_and(|s| !s.is_empty()))
}
