//! A component's variants as one rendering: variants with the same structure share a tree and
//! differ by `data-` attribute rules, state variants become pseudo classes, and only a change of
//! structure makes a second tree.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use super::element::{Element, Lowering};
use super::motion;
use super::names::{Unique, camel};
use super::props::{Prop, Unit};
use super::react::is_state_axis;
use super::style::{Css, RESET_BY_BACKGROUND, moot, undone};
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

    /// The variant as attribute selectors.
    fn picked(&self) -> String {
        self.when.iter().map(|(attribute, value)| format!("[{attribute}=\"{value}\"]")).collect()
    }

    /// As a selector. The attributes add no weight, so what a use of the component sets wins.
    fn selector(&self) -> String {
        let picked = self.picked();
        if picked.is_empty() { self.state.to_owned() } else { format!(":where({picked}){}", self.state) }
    }
}

/// Whose state an act answers to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Host {
    Own,
    /// An element around it, by its class.
    Class(String),
    /// A layer inside the component used, by the way there from the use; empty for the use itself,
    /// and `*` for any that holds it.
    Way(String),
}

/// The state in which a rule of an act applies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cue {
    pub state: &'static str,
    pub host: Host,
    /// The class that its other state goes along with: the two must weigh the same.
    beside: Option<String>,
}

/// One rule: a root class, what must hold on it, and the element under it.
#[derive(Debug)]
pub struct Rule {
    pub root: String,
    pub qualifier: Qualifier,
    pub child: Option<String>,
    pub part: Option<String>,
    pub cue: Option<Cue>,
    /// `before:` or `after:`, where it is about that and not the element.
    pub pseudo: &'static str,
    pub css: Css,
}

impl Rule {
    /// As one rule for each state and pseudo element that its declarations name.
    fn split(self, hosts: &[Host; 2]) -> Vec<Self> {
        let place = |name: &'static str| {
            let (cue, name) = motion::parted(name);
            let (pseudo, name) = motion::pseudo(name).unwrap_or(("", name));
            ((cue, pseudo), name)
        };
        let mut groups: Vec<((Option<usize>, &'static str), Css)> = Vec::new();
        for (name, value) in &self.css {
            let (at, name) = place(name);
            match groups.iter_mut().find(|(known, _)| *known == at) {
                Some((_, css)) => css.push((name, value.clone())),
                None => groups.push((at, vec![(name, value.clone())])),
            }
        }
        let cue = |at: usize| {
            let beside = if let (Host::Own, Host::Class(class)) = (&hosts[at], &hosts[1 - at]) { Some(class.clone()) } else { None };
            Cue { state: motion::STATES[at], host: hosts[at].clone(), beside }
        };
        let one = |((at, pseudo), css): ((Option<usize>, &'static str), Css)| Self { root: self.root.clone(), qualifier: self.qualifier.clone(), child: self.child.clone(), part: self.part.clone(), cue: at.map(cue), pseudo, css };
        groups.into_iter().map(one).collect()
    }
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
    if let Some(shader) = &element.shader {
        let _ = write!(out, "{shader:?}");
    }
    if let Some(given) = &element.given {
        let _ = write!(out, "{given}");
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
    /// For a hook: what the states of its acts go along with.
    hosts: [Host; 2],
}

/// Every block of a tree, in a fixed order.
fn flatten<'a>(element: &'a Element, at: &mut usize, out: &mut Vec<Slot<'a>>) {
    let index = *at;
    *at += 1;
    out.push(Slot { css: &element.css, element: index, part: None, hosts: [Host::Own, Host::Own] });
    out.extend(element.parts.iter().map(|part| Slot { css: &part.css, element: index, part: Some(&part.selector), hosts: part.hosts.clone().map(|way| way.map_or(Host::Own, Host::Way)) }));
    element.below().for_each(|child| flatten(child, at, out));
}

/// For each element of a tree, in the order of [`flatten`], those around it that its states go
/// along with, by their places in that order.
fn hosts(element: &Element, around: &mut Vec<(u64, usize)>, out: &mut Vec<[Option<usize>; 2]>) {
    let index = out.len();
    out.push(element.hosts.map(|host| around.iter().rev().find(|(guid, _)| Some(*guid) == host).map(|(_, at)| *at)));
    around.push((element.guid, index));
    element.below().for_each(|child| hosts(child, around, out));
    around.pop();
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
            let written = |value: Option<&str>, row: Option<Block>| (property, value.map_or_else(|| undone(property, |held| row?.value(held)), str::to_owned));
            let again = |row: Option<Block>| RESET_BY_BACKGROUND.into_iter().filter(|_| property == "background").filter_map(|name| Some((name, row?.value(name)?.to_owned()))).collect::<Css>();
            let gone = |value: Option<&str>, row: Option<Block>| value.is_none() && moot(property, |head| row.is_some_and(|row| row.value(head).is_some()));
            for ((values, found), (_, row)) in at_rest.iter().zip(&rest) {
                if *found != at_rest[0].1 && !gone(*found, row[block]) {
                    let qualifier = Qualifier { when: attributes(choices, values, mask), state: "" };
                    out.push((0, qualifier.clone(), block, written(*found, row[block])));
                    out.extend(again(row[block]).into_iter().map(|declared| (0, qualifier.clone(), block, declared)));
                }
            }
            for (order, state) in states.iter().enumerate() {
                let rows: Vec<(&[String], Option<&str>)> = state.iter().map(|(n, row)| (rest[*n].0, row[block].and_then(|b| b.value(property)))).collect();
                let stays = |before: Option<&str>, now: Option<&str>| now.is_none() && before.is_some_and(|before| motion::is_act(property, before));
                let changes: Vec<bool> = state.iter().zip(&rows).map(|((n, _), row)| row.1 != at_rest[*n].1 && !stays(at_rest[*n].1, row.1)).collect();
                if !changes.contains(&true) {
                    continue;
                }
                let mask = deciding(&rows, mask);
                let state_rows = state;
                let state = match (PSEUDO[order], button) {
                    ("disabled", true) => ":disabled",
                    ("disabled", false) => "[data-disabled]",
                    (pseudo, _) => pseudo,
                };
                for ((row, (_, whole)), _) in rows.iter().zip(state_rows).zip(&changes).filter(|(((_, value), (_, whole)), changed)| **changed && !gone(*value, whole[block])) {
                    let qualifier = Qualifier { when: attributes(choices, row.0, mask), state };
                    out.push((order + 1, qualifier.clone(), block, written(row.1, whole[block])));
                    out.extend(again(whole[block]).into_iter().map(|declared| (order + 1, qualifier.clone(), block, declared)));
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
        // What a state goes along with is an element of the same place in every variant.
        let mut around: Vec<[Option<usize>; 2]> = vec![[None; 2]; elements];
        for &member in &members {
            let mut found = Vec::new();
            hosts(&variants[member].root, &mut Vec::new(), &mut found);
            for (known, found) in around.iter_mut().zip(found) {
                known.iter_mut().zip(found).for_each(|(known, found)| *known = known.or(found));
            }
        }
        around.iter().flatten().flatten().for_each(|&host| styled[host] = true);
        // A rule under a root with no styles of its own still needs the root's class.
        let reaches_down = !restyled.is_empty() || slots.iter().any(|s| s.part.is_some() && !s.css.is_empty());
        styled[0] |= reaches_down;
        let mut root = base.clone();
        name_classes(&mut root, &styled, &mut 0, &mut unique);

        let mut names = Vec::new();
        classes(&root, &mut names);
        let root_class = names[0].clone().unwrap_or_default();
        let rule = |qualifier: Qualifier, slot: &Slot, css: Css| {
            let (child, part) = ((slot.element > 0).then(|| names[slot.element].clone()).flatten(), slot.part.map(str::to_owned));
            let own = || around[slot.element].map(|host| host.and_then(|at| names[at].clone()).map_or(Host::Own, Host::Class));
            let hosts = if part.is_some() { slot.hosts.clone() } else { own() };
            Rule { root: root_class.clone(), qualifier, child, part, cue: None, pseudo: "", css }.split(&hosts)
        };
        let mut shared = BTreeSet::new();
        let first = |slot: &&Slot| slot.part.is_some() || names[slot.element].as_ref().is_none_or(|class| shared.insert(class.clone()));
        rules.extend(slots.iter().filter(|slot| !slot.css.is_empty()).filter(first).flat_map(|slot| rule(Qualifier::default(), slot, slot.css.clone())));
        for group in restyled.chunk_by(|a, b| (a.0, &a.1, a.2) == (b.0, &b.1, b.2)) {
            let css = group.iter().map(|entry| entry.3.clone()).collect();
            rules.extend(rule(group[0].1.clone(), &slots[group[0].2], css));
        }
        branches.push(Branch { when: members.iter().map(|&m| variants[m].choices.clone()).collect(), root });
    }

    // An act is over every look at rest, and a press over a hover.
    rules.sort_by_key(|rule| rule.cue.as_ref().map_or(0, |cue| 1 + usize::from(cue.state == motion::STATES[1])));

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
    let spelled = |name: &str| format!(".{}", class(name));
    let mut root = format!("{}{}", spelled(&rule.root), rule.qualifier.selector());
    let (state, host) = rule.cue.as_ref().map_or(("", &Host::Own), |cue| (cue.state, &cue.host));
    let mut way = String::new();
    match host {
        Host::Own => {}
        Host::Class(name) if *name == rule.root && !rule.qualifier.is_empty() => root.push_str(state),
        Host::Class(name) => way = format!("{}{state} ", spelled(name)),
        Host::Way(_) => {}
    }
    if let Some(beside) = rule.cue.as_ref().and_then(|cue| cue.beside.as_ref()) {
        way = format!("{} ", spelled(beside));
    }
    // An element at rest is its own class; variants, states, and hooks reach it through the root.
    let mut selector = match &rule.child {
        Some(child) if rule.qualifier.is_empty() && (rule.part.is_none() || rule.cue.is_some()) => format!("{way}{}", spelled(child)),
        // Which variant it is adds no weight, or its hover would beat a press.
        Some(child) if rule.cue.is_some() && rule.qualifier.state.is_empty() && !root.ends_with(state) => format!(":where({}{}) {way}{}", spelled(&rule.root), rule.qualifier.picked(), spelled(child)),
        Some(child) => format!("{root} {way}{}", spelled(child)),
        None => root,
    };
    if let Some(part) = &rule.part {
        let _ = match host {
            Host::Way(way) if way == "*" => write!(selector, " {state} {part}"),
            Host::Way(way) if way.is_empty() => write!(selector, "{state} {part}"),
            Host::Way(way) => write!(selector, " {way}{state} {}", part.strip_prefix(way.as_str()).unwrap_or(part).trim_start()),
            _ => write!(selector, " {part}"),
        };
    }
    if *host == Host::Own {
        selector.push_str(state);
    }
    if !rule.pseudo.is_empty() {
        let _ = write!(selector, "::{}", rule.pseudo.trim_end_matches(':'));
    }
    selector
}

/// Takes all motion back for who asks for less.
fn still(rules: &[Rule], class: &dyn Fn(&str) -> String) -> String {
    let mut blocks: Vec<([bool; 2], Vec<String>)> = Vec::new();
    for rule in rules.iter().filter(|rule| rule.cue.is_none()) {
        let says = |names: [&str; 2]| rule.css.iter().any(|(name, value)| names.contains(name) && value != "none");
        let moves = [says(["animation"; 2]), says(["transition", "transition-property"])];
        match blocks.iter_mut().find(|(known, _)| *known == moves) {
            _ if moves == [false; 2] => {}
            Some((_, selectors)) => selectors.push(selector(rule, class)),
            None => blocks.push((moves, vec![selector(rule, class)])),
        }
    }
    if blocks.is_empty() {
        return String::new();
    }
    let block = |([played, eased], selectors): &([bool; 2], Vec<String>)| {
        let lines = [(played, "animation"), (eased, "transition")].into_iter().filter(|(says, _)| **says).map(|(_, name)| format!("    {name}: none;\n"));
        format!("  {} {{\n{}  }}\n", selectors.join(",\n  "), lines.collect::<String>())
    };
    format!("\n@media (prefers-reduced-motion: reduce) {{\n{}}}\n", blocks.iter().map(block).collect::<Vec<_>>().join("\n"))
}

/// The rules as a style sheet; `class` spells a class name. Variants of one root that declare the
/// same thing share one block, among rules of the same state: any other would go before the rule
/// it is laid over.
pub fn stylesheet(rules: &[Rule], class: &dyn Fn(&str) -> String) -> String {
    let state = |rule: &Rule| PSEUDO.iter().position(|p| rule.qualifier.selector().ends_with(p)).map_or(0, |at| at + 1);
    // When a block applies and to which root, its declarations, and all it is for.
    type Block<'a> = ((usize, &'a str, &'a str), Option<&'a str>, &'a Css, Vec<String>);
    let mut blocks: Vec<Block> = Vec::new();
    for rule in rules {
        let (state, root) = ((state(rule), rule.cue.as_ref().map_or("", |cue| cue.state), rule.pseudo), (!rule.qualifier.is_empty()).then_some(rule.root.as_str()));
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
    out + &still(rules, class)
}

/// Whether an axis holds interaction states, which CSS drives rather than a prop.
pub fn all_states(values: &[String]) -> bool {
    values.iter().all(|v| state(v).is_some()) && values.iter().any(|v| state(v).is_some_and(|s| !s.is_empty()))
}
