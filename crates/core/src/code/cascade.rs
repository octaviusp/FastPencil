//! Which class wins. In a style sheet a later rule beats an earlier one; Tailwind orders its
//! classes its own way, whatever order they are written in. So each layer gets classes that agree
//! with the sheet by weight alone: a variant or a state outweighs what it changes, and where the
//! use of a component restyles it, the class is important only if one inside it would win.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::element::Element;
use super::names::words;
use super::tailwind::{COLORS, atoms, classes, initial, over_reset};
use super::variants::{Cue, Host, Qualifier, Rendered, Rule};
use crate::tokens::Theme;

/// The utilities of each class of a component, by the name the class has in a style sheet.
pub type Look = HashMap<String, String>;

/// One longhand one class sets on a layer.
#[derive(Debug, Clone)]
struct Voice {
    /// The element that carries the class, by its name in the style sheet.
    class: String,
    /// The hooks from that element to the layer, when the layer is inside another component.
    hooks: Vec<String>,
    qualifier: Qualifier,
    /// Whether what must hold is on the element itself, and not on the root around it.
    own: bool,
    /// The state of an act, and `before:` or `after:` where it is not about the layer itself.
    cue: Option<Cue>,
    pseudo: &'static str,
    atom: &'static str,
    value: String,
    important: bool,
    /// Times its last condition is repeated, for the weight that adds.
    lift: usize,
}

impl Voice {
    fn at_rest(&self) -> bool {
        self.qualifier.is_empty() && self.cue.is_none()
    }

    /// Whether it shows only in a state, of a variant or of an act.
    fn is_state(&self) -> bool {
        !self.qualifier.state.is_empty() || self.cue.is_some()
    }

    fn state(&self) -> &'static str {
        self.cue.as_ref().map_or("", |cue| cue.state)
    }

    fn plain(&self) -> bool {
        self.at_rest() && self.hooks.is_empty()
    }

    /// Each condition and each hook weighs as much as a class.
    fn weight(&self) -> usize {
        self.hooks.len() + self.qualifier.when.len() + usize::from(!self.qualifier.state.is_empty()) + usize::from(self.cue.is_some()) + self.lift
    }

    /// Whether it wins over another whatever order Tailwind gives the two.
    fn beats(&self, other: &Self) -> bool {
        let axes = |voice: &Self| voice.qualifier.when.iter().map(|(attribute, _)| attribute.clone()).collect::<Vec<_>>();
        let host = |voice: &Self| voice.cue.as_ref().map_or(Host::Own, |cue| cue.host.clone());
        // Tailwind sorts hover, focus, active, and disabled as they are sorted here.
        let later = || self.class == other.class && self.hooks == other.hooks && self.own == other.own && axes(self) == axes(other) && host(self) == host(other) && (order(self.qualifier.state), order(self.state())) > (order(other.qualifier.state), order(other.state()));
        match (self.important, other.important) {
            (true, false) => true,
            (false, true) => false,
            _ => self.weight() > other.weight() || (self.weight() == other.weight() && later()),
        }
    }

    /// Whether both can hold at once and say different things. Two variants of one property never
    /// do: each is the value of its own combinations.
    fn meets(&self, other: &Self) -> bool {
        let (ours, theirs) = (&self.qualifier, &other.qualifier);
        let apart = ours.when.iter().any(|(attribute, value)| theirs.when.iter().any(|(same, against)| same == attribute && against != value));
        !apart && (ours.state != theirs.state || self.state() != other.state() || self.at_rest() != other.at_rest())
    }
}

fn order(state: &str) -> usize {
    ["", ":hover", ":focus-visible", ":active", ":disabled", "[data-disabled]"].iter().position(|known| *known == state).unwrap_or(0)
}

/// Where the classes of a rendered component are.
struct Map<'a> {
    unit: &'a Rendered,
    /// The first element of each class: those that share one are alike.
    elements: BTreeMap<&'a str, &'a Element>,
    /// The elements behind each hook, one for each tree that has it.
    hooked: HashMap<&'a str, Vec<&'a Element>>,
    calls: BTreeSet<usize>,
}

impl<'a> Map<'a> {
    fn new(unit: &'a Rendered) -> Self {
        let mut map = Self { unit, elements: BTreeMap::new(), hooked: HashMap::new(), calls: BTreeSet::new() };
        unit.branches.iter().for_each(|branch| map.add(&branch.root));
        map
    }

    fn add(&mut self, element: &'a Element) {
        if let Some(class) = &element.class {
            self.elements.entry(class).or_insert(element);
        }
        for (_, hook) in element.attributes.iter().filter(|(name, _)| *name == "data-part") {
            self.hooked.entry(hook).or_default().push(element);
        }
        self.calls.extend(element.call.as_ref().map(|call| call.unit));
        element.below().for_each(|child| self.add(child));
    }

    fn roots(&self) -> impl Iterator<Item = &'a str> {
        self.unit.branches.iter().filter_map(|branch| branch.root.class.as_deref())
    }

    /// The combinations of choices that show the tree a class is the root of.
    fn combinations(&self, root: &str) -> Vec<Vec<(String, String)>> {
        let branch = self.unit.branches.iter().find(|branch| branch.root.class.as_deref() == Some(root));
        let named = |values: &Vec<String>| self.unit.choices.iter().map(|choice| choice.attribute.clone()).zip(values.iter().cloned()).collect();
        branch.map_or_else(Vec::new, |branch| branch.when.iter().map(named).collect())
    }
}

/// `[data-part="a"] [data-part="b"]` as `a` and `b`.
fn hooks(selector: &str) -> Vec<String> {
    selector.split('"').skip(1).step_by(2).map(str::to_owned).collect()
}

struct Cascade<'a> {
    maps: Vec<Map<'a>>,
    /// The voices of each component settled so far.
    settled: Vec<Option<Vec<Voice>>>,
}

impl<'a> Cascade<'a> {
    /// What a component and those inside it say about its root, or the layer behind some hooks.
    fn inside(&self, unit: usize, chain: &[String], out: &mut Vec<Voice>) {
        let (map, Some(voices)) = (&self.maps[unit], &self.settled[unit]) else { return };
        let mut add = |class: &str, rest: &[String]| out.extend(voices.iter().filter(|voice| voice.class == class && voice.hooks == rest).cloned());
        let Some((first, rest)) = chain.split_first() else {
            return map.roots().for_each(|root| add(root, &[]));
        };
        let elements = map.hooked.get(first.as_str()).into_iter().flatten();
        elements.clone().filter_map(|element| element.class.as_deref()).collect::<BTreeSet<_>>().into_iter().for_each(|class| add(class, rest));
        for called in elements.filter_map(|element| element.call.as_ref()).map(|call| call.unit).collect::<BTreeSet<_>>() {
            self.inside(called, rest, out);
        }
    }

    /// Settles a component after those it uses.
    fn settle(&mut self, at: usize) {
        if self.settled[at].is_some() {
            return;
        }
        // Marked before its uses are followed, so a loop could not go on forever.
        self.settled[at] = Some(Vec::new());
        self.maps[at].calls.clone().into_iter().for_each(|unit| self.settle(unit));
        let rules = &self.maps[at].unit.rules;
        let mut targets: Vec<(&str, &str)> = Vec::new();
        for rule in rules {
            let target = target(rule);
            if !targets.contains(&target) {
                targets.push(target);
            }
        }
        let settled = targets.into_iter().flat_map(|(class, part)| self.layer(at, class, part)).collect();
        self.settled[at] = Some(settled);
    }

    /// Everything a component says about one layer.
    fn layer(&self, at: usize, class: &str, part: &str) -> Vec<Voice> {
        let map = &self.maps[at];
        let Some(element) = map.elements.get(class) else { return Vec::new() };
        let hooks = hooks(part);
        let mut under = Vec::new();
        if let Some(call) = &element.call {
            self.inside(call.unit, &hooks, &mut under);
        }
        let rules: Vec<&Rule> = map.unit.rules.iter().filter(|rule| target(rule) == (class, part)).collect();
        let mut voices: Vec<Voice> = Vec::new();
        for rule in &rules {
            let mut css = rule.css.clone();
            // A styled stretch takes back what its text says by being like the text around it.
            if element.tag == "span" && element.guid == 0 {
                css.iter_mut().filter(|(_, value)| value == "unset").for_each(|(_, value)| "inherit".clone_into(value));
            }
            let voice = |(atom, value)| Voice { class: class.to_owned(), hooks: hooks.clone(), qualifier: rule.qualifier.clone(), own: rule.child.is_none(), cue: rule.cue.clone(), pseudo: rule.pseudo, atom, value, important: false, lift: 0 };
            voices.extend(atoms(&css).into_iter().map(voice));
        }
        fill_borders(&mut voices, &under);

        let first = voices.first().cloned();
        let mut said: Vec<(&'static str, &'static str)> = Vec::new();
        voices.iter().for_each(|voice| if !said.contains(&(voice.pseudo, voice.atom)) { said.push((voice.pseudo, voice.atom)) });
        let combinations = rules.first().map_or_else(Vec::new, |rule| map.combinations(&rule.root));
        let mut out: Vec<Voice> = said
            .into_iter()
            .flat_map(|said| {
                let of = |voices: &[Voice]| voices.iter().filter(|voice| (voice.pseudo, voice.atom) == said).cloned().collect::<Vec<_>>();
                longhand(of(&voices), &of(&under), &combinations)
            })
            .collect();
        // What Tailwind resets and the design does not is said too, under everything else.
        if hooks.is_empty() && element.call.is_none() && let Some(first) = first {
            let text = element.guid != 0 && voices.iter().any(|voice| voice.atom == "font-size");
            for (atom, value) in over_reset(element.tag, text) {
                if !voices.iter().any(|voice| voice.atom == atom && voice.at_rest()) {
                    out.push(Voice { qualifier: Qualifier::default(), cue: None, pseudo: "", atom, value, important: false, lift: 0, ..first.clone() });
                }
            }
        }
        out
    }
}

/// The element that carries a rule's class, and the hooks it goes through.
fn target(rule: &Rule) -> (&str, &str) {
    (rule.child.as_deref().unwrap_or(&rule.root), rule.part.as_deref().unwrap_or_default())
}

/// A side with no border may have the color of the others, so that all have one: nobody sees it.
fn fill_borders(voices: &mut Vec<Voice>, under: &[Voice]) {
    let colors: BTreeSet<&str> = voices.iter().chain(under).filter(|voice| COLORS.contains(&voice.atom)).map(|voice| voice.atom).collect();
    let free: Vec<&'static str> = COLORS.into_iter().filter(|side| !colors.contains(side)).collect();
    let mut groups: Vec<Vec<Voice>> = Vec::new();
    for voice in voices.iter().filter(|voice| COLORS.contains(&voice.atom)) {
        match groups.iter_mut().find(|group| (&group[0].qualifier, &group[0].cue) == (&voice.qualifier, &voice.cue)) {
            Some(group) => group.push(voice.clone()),
            None => groups.push(vec![voice.clone()]),
        }
    }
    for group in groups.iter().filter(|group| group.iter().all(|voice| voice.value == group[0].value)) {
        voices.extend(free.iter().map(|&atom| Voice { atom, ..group[0].clone() }));
    }
}

fn holds(when: &[(String, String)], combination: &[(String, String)]) -> bool {
    when.iter().all(|condition| combination.contains(condition))
}

/// The same outcome on fewer conditions: one is left out where every combination without it still
/// says the same, so `style=ghost` need not be said once for each color.
fn shortened(voices: &[Voice], combinations: &[Vec<(String, String)>]) -> Vec<Voice> {
    let agrees = |when: &[(String, String)], value: &str| {
        let mut matching = combinations.iter().filter(|combination| holds(when, combination));
        matching.all(|combination| voices.iter().any(|voice| voice.value == value && holds(&voice.qualifier.when, combination)))
    };
    let mut out: Vec<Voice> = Vec::new();
    for voice in voices {
        let mut short = voice.clone();
        let mut at = 0;
        while at < short.qualifier.when.len() {
            let mut fewer = short.qualifier.when.clone();
            fewer.remove(at);
            if agrees(&fewer, &short.value) {
                short.qualifier.when = fewer;
            } else {
                at += 1;
            }
        }
        if !out.iter().any(|other| other.qualifier == short.qualifier) {
            out.push(short);
        }
    }
    out
}

/// Gives each voice the weight to win where the style sheet has it win. `voices` come in the
/// order of the sheet; `under` is what the component used there says itself.
fn longhand(mut voices: Vec<Voice>, under: &[Voice], combinations: &[Vec<(String, String)>]) -> Vec<Voice> {
    let Some(first) = voices.first() else { return Vec::new() };
    let usual = initial(first.atom);
    // Nothing to say where all that is ever said is what would show anyway.
    let value = first.value.clone();
    if voices.iter().chain(under).all(|voice| voice.value == value) && (value == usual || under.iter().any(Voice::plain)) {
        return Vec::new();
    }
    if voices.iter().any(Voice::at_rest) && voices.iter().chain(under).all(|voice| voice.value == value) {
        voices.retain(Voice::at_rest);
    }

    let mut out: Vec<Voice> = Vec::new();
    // At rest, then each variant, then each state: a state is never said before what it changes.
    let mut from = 0;
    while from < voices.len() {
        let alike = |voice: &Voice| voice.qualifier.state == voices[from].qualifier.state && voice.cue == voices[from].cue && voice.at_rest() == voices[from].at_rest();
        let to = from + voices[from..].iter().take_while(|voice| alike(voice)).count();
        let group = &voices[from..to];
        let quiet = |group: &[Voice]| group.iter().all(|voice| loses_to(voice, &out, under).is_empty());
        let short = shortened(group, combinations);
        let kept = if quiet(&short) || !quiet(group) { short } else { group.to_vec() };
        for mut voice in kept {
            voice.important = !loses_to(&voice, &out, under).is_empty();
            while voice.weight() > 0 && !loses_to(&voice, &out, under).is_empty() {
                voice.lift += 1;
            }
            let important = voice.important;
            let restated = important && voice.plain();
            let (class, hooks) = (voice.class.clone(), voice.hooks.clone());
            out.push(voice);
            if restated {
                // The component's own hover still shows over the look its use gives it.
                let said = |inner: &Voice| inner.cue.is_some() && voices.iter().any(|own| own.qualifier.is_empty() && own.state() == inner.state());
                let states = under.iter().filter(|inner| inner.is_state() && !said(inner));
                out.extend(states.map(|inner| Voice { class: class.clone(), hooks: hooks.clone(), own: true, important, ..inner.clone() }));
            }
        }
        from = to;
    }
    out
}

/// Those that would win over a voice and must not. In the sheet the plain class of a use is
/// weaker than a state of the component's root, and anything else on it is not.
fn loses_to<'v>(voice: &Voice, before: &'v [Voice], under: &'v [Voice]) -> Vec<&'v Voice> {
    let own = before.iter().filter(|other| voice.meets(other));
    // The use says an act again where it could be hidden.
    let inner = under.iter().filter(|other| !(voice.plain() && other.is_state() || voice.at_rest() && other.cue.is_some()));
    own.chain(inner).filter(|other| !voice.beats(other)).collect()
}

/// The variants in front of a voice's utility: its variant, its state, and the way to its layer.
fn prefix(voice: &Voice, group: &str) -> String {
    let mut steps: Vec<String> = Vec::new();
    let mut on = |condition: &str| steps.push(if voice.own { format!("{condition}:") } else { format!("group-{condition}/{group}:") });
    for (attribute, value) in &voice.qualifier.when {
        on(&format!("data-[{}={value}]", attribute.trim_start_matches("data-")));
    }
    match voice.qualifier.state {
        "" => {}
        "[data-disabled]" => on("data-disabled"),
        state => on(state.trim_start_matches(':')),
    }
    let state = voice.cue.as_ref().map(|cue| (format!("{}:", cue.state.trim_start_matches(':')), &cue.host));
    // Repeating a condition adds its weight and changes nothing else.
    if voice.hooks.is_empty() {
        steps.extend(state.map(|(state, host)| if let Host::Class(host) = host { format!("group-{}/{host}:", state.trim_end_matches(':')) } else { state }));
        steps.extend(steps.last().cloned().into_iter().flat_map(|last| std::iter::repeat_n(last, voice.lift)));
        return steps.concat() + voice.pseudo;
    }
    // The state goes after the hook of whose it is.
    let way = if let Some((_, Host::Way(way))) = &state { Some(way.as_str()) } else { None };
    let around = way.map(hooks).unwrap_or_default();
    let shared = voice.hooks.starts_with(&around);
    if !shared {
        steps.extend(around.iter().map(|hook| format!("**:data-[part={hook}]:")));
    } else if way == Some("*") {
        steps.push("**:".into());
    }
    let place = way.map(|_| if shared { around.len() } else { 0 });
    for (at, hook) in voice.hooks.iter().enumerate() {
        steps.extend(state.iter().filter(|_| place == Some(at)).map(|(state, _)| state.clone()));
        let times = if at + 1 == voice.hooks.len() { voice.lift + 1 } else { 1 };
        steps.push(format!("**:{}", format!("data-[part={hook}]:").repeat(times)));
    }
    steps.extend(state.iter().filter(|_| place.is_none()).map(|(state, _)| state.clone()));
    steps.concat() + voice.pseudo
}

/// The utilities of one element's class.
fn utilities(voices: &[&Voice], called: bool, group: &str, theme: &Theme) -> Vec<String> {
    let mut blocks: Vec<(String, bool, Vec<&Voice>)> = Vec::new();
    for voice in voices {
        let prefix = prefix(voice, group);
        match blocks.iter_mut().find(|block| block.0 == prefix && block.1 == voice.important) {
            Some(block) => block.2.push(voice),
            None => blocks.push((prefix, voice.important, vec![voice])),
        }
    }
    // Plain classes come first, as Tailwind's formatter has them, then states, then other layers.
    let place = |voices: &[&Voice]| (voices[0].hooks.len(), order(voices[0].qualifier.state), order(voices[0].state()));
    blocks.sort_by_key(|(prefix, _, voices)| (!prefix.is_empty(), place(voices)));
    let mut out = Vec::new();
    for (prefix, important, voices) in blocks {
        let atoms = voices.iter().map(|voice| (voice.atom, voice.value.clone())).collect();
        let alone = prefix.is_empty() && !important && !called;
        out.extend(classes(atoms, &prefix, important, alone, theme));
    }
    out
}

/// The utilities of every class of every component.
pub fn looks(units: &[Rendered], theme: &Theme) -> Vec<Look> {
    let mut cascade = Cascade { maps: units.iter().map(Map::new).collect(), settled: vec![None; units.len()] };
    (0..units.len()).for_each(|at| cascade.settle(at));
    let look = |(map, voices): (&Map, &Option<Vec<Voice>>)| {
        let voices = voices.as_deref().unwrap_or_default();
        let group = words(&map.unit.name).join("-");
        // An element that others go along with is a group: the root, by the name of the component.
        let named = |class: &str| if map.roots().any(|root| root == class) { group.clone() } else { words(class).join("-") };
        let along = |voice: &Voice| if let Some(Cue { host: Host::Class(class), .. }) = &voice.cue { Some(class.clone()) } else { None };
        let mut hosts: BTreeSet<String> = voices.iter().filter_map(along).collect();
        if voices.iter().any(|voice| !voice.own && !voice.qualifier.is_empty()) {
            hosts.extend(map.roots().map(str::to_owned));
        }
        let voices: Vec<Voice> = voices.iter().cloned().map(|mut voice| {
            if let Some(Cue { host: Host::Class(class), .. }) = &mut voice.cue {
                *class = named(class);
            }
            voice
        }).collect();
        let mut look = Look::new();
        for (class, element) in &map.elements {
            let own: Vec<&Voice> = voices.iter().filter(|voice| voice.class == *class).collect();
            let mut list = utilities(&own, element.call.is_some(), &group, theme);
            if hosts.contains(*class) {
                list.insert(0, format!("group/{}", named(class)));
            }
            look.insert((*class).to_owned(), list.join(" "));
        }
        look
    };
    cascade.maps.iter().zip(&cascade.settled).map(look).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voice(when: &[(&str, &str)], state: &'static str, value: &str) -> Voice {
        let when = when.iter().map(|(name, value)| (format!("data-{name}"), (*value).to_owned())).collect();
        Voice { class: "root".into(), hooks: Vec::new(), qualifier: Qualifier { when, state }, own: true, cue: None, pseudo: "", atom: "width", value: value.into(), important: false, lift: 0 }
    }

    fn written(voices: &[Voice]) -> String {
        utilities(&voices.iter().collect::<Vec<_>>(), true, "card", &Theme::default()).join(" ")
    }

    fn combinations(axes: [&[&str]; 2]) -> Vec<Vec<(String, String)>> {
        let named = |a: &str, b: &str| vec![("data-tone".to_owned(), a.to_owned()), ("data-size".to_owned(), b.to_owned())];
        axes[0].iter().flat_map(|a| axes[1].iter().map(move |b| named(a, b))).collect()
    }

    #[test]
    fn a_use_is_important_only_over_what_the_component_says() {
        let inside = [voice(&[], "", "40px")];
        assert_eq!(written(&longhand(vec![voice(&[], "", "80px")], &inside, &[])), "w-20!");
        assert_eq!(written(&longhand(vec![voice(&[], "", "80px")], &[], &[])), "w-20");
        assert_eq!(written(&longhand(vec![voice(&[], "", "40px")], &inside, &[])), "");
    }

    #[test]
    fn the_hover_of_a_component_still_shows_where_its_use_says_otherwise() {
        let inside = [voice(&[], "", "40px"), voice(&[], ":hover", "44px")];
        assert_eq!(written(&longhand(vec![voice(&[], "", "80px")], &inside, &[])), "w-20! hover:w-11!");
        // Nothing to say again where the hover is heavier as it is.
        assert_eq!(written(&longhand(vec![voice(&[], "", "80px")], &inside[1..], &[])), "w-20");
    }

    #[test]
    fn a_look_shared_by_every_color_is_said_once() {
        let all = combinations([&["red", "blue"], &["sm", "lg"]]);
        let large = |tone| voice(&[("tone", tone), ("size", "lg")], "", "80px");
        assert_eq!(written(&longhand(vec![voice(&[], "", "40px"), large("red"), large("blue")], &[], &all)), "w-10 data-[size=lg]:w-20");
        assert_eq!(written(&longhand(vec![voice(&[], "", "40px"), large("red")], &[], &all)), "w-10 data-[tone=red]:data-[size=lg]:w-20");
    }

    #[test]
    fn a_state_with_fewer_conditions_than_another_still_wins_over_it() {
        let all = combinations([&["red", "blue"], &["sm", "lg"]]);
        let voices = vec![voice(&[], "", "40px"), voice(&[("tone", "red"), ("size", "lg")], ":hover", "44px"), voice(&[], ":active", "36px")];
        assert_eq!(written(&longhand(voices, &[], &all)), "w-10 data-[tone=red]:data-[size=lg]:hover:w-11 active:w-9!");
    }
}
