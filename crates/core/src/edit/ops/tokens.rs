//! Tokens: the variables of a file, the collections they are in and the modes they take values in.

use std::collections::{BTreeSet, HashSet};

use open_pencil_fig::index::{NO_GUID, guid_string};
use open_pencil_scene_graph::variables::{Collection, Variable, VariableType};

use super::follow::Keys;
use super::tree::base;
use super::values::{alias, hex};
use super::{Run, Word, fail};
use crate::edit::{Fields, Target, encoded, list_of, without};
use crate::kiwi::Val;
use crate::page;
use crate::select::{self, Outline};
use crate::Result;

/// A mode as the file knows it, and as a person does.
type Mode = (u64, String);

impl Run<'_, '_> {
    /// The canvas nobody sees, where files keep their variables.
    fn cellar(&mut self) -> Result<u64> {
        let index = &self.edit.file.doc.index;
        let outline = Outline::new(self.edit.file);
        if let Some(&record) = index.pages.iter().find(|&&record| outline.facts(record).internal) {
            return Ok(index.records[record].guid);
        }
        let Some(document) = index.records.iter().find(|record| record.ty == index.ids.document).map(|record| record.guid) else { return fail("the file has lost its document") };
        let guid = self.edit.new_guid(document);
        let place = self.edit.place(document, None);
        let mut fields = base(guid, place, "CANVAS", "Internal Only Canvas");
        fields.push(("internalOnly", Some(Val::Bool(true))));
        self.edit.add(guid, vec![0], fields);
        self.write()?;
        Ok(guid)
    }

    /// The collection a new token goes in, made with one mode when the file has none. Of several
    /// it is the one with the modes it names, then the one that holds most tokens like it.
    fn collection(&mut self, name: &str, named: &[&str], first_mode: &str) -> Result<(u64, Vec<Mode>)> {
        let variables = &self.edit.variables;
        let group = name.split('/').next().unwrap_or(name);
        let rank = |collection: &&Collection| {
            let has = |mode: &&&str| collection.modes.iter().any(|known| select::fold(&known.name) == select::fold(mode));
            let own = || variables.variables().filter(|variable| !variable.deleted && variable.collection_id == collection.id);
            let alike = own().filter(|variable| name.contains('/') && variable.name.split('/').next() == Some(group)).count();
            (named.iter().filter(has).count(), alike, own().count(), std::cmp::Reverse(select::parse_id(&collection.id)))
        };
        if let Some(known) = variables.collections().filter(|collection| !collection.deleted && select::parse_id(&collection.id).is_some()).max_by_key(rank) {
            return modes_of(known);
        }
        let cellar = self.cellar()?;
        let guid = self.edit.new_guid(1 << 32);
        let mode = self.edit.new_guid(1 << 32);
        let place = self.edit.place(cellar, None);
        self.edit.add(
            guid,
            vec![0],
            vec![
                ("guid", Some(Val::Guid(guid))),
                ("phase", Some(Val::Enum("CREATED"))),
                ("parentIndex", Some(place)),
                ("type", Some(Val::Enum("VARIABLE_SET"))),
                ("name", Some(Val::Str("Theme".into()))),
                ("variableSetModes", Some(Val::List(vec![mode_value(mode, first_mode, "!".into())]))),
            ],
        );
        self.write()?;
        Ok((guid, vec![(mode, first_mode.to_owned())]))
    }

    /// `token "color/accent" #4F46E5 Dark=#818CF8`: makes a token or changes it, for its first
    /// mode and any named one. Whatever is bound to it follows.
    pub(super) fn token_op(&mut self, name: &str, value: Option<&str>, pairs: &[&Word]) -> Result<()> {
        self.shared("tokens")?;
        let name = name.strip_prefix('$').unwrap_or(name);
        if name.trim().is_empty() || value.is_none() && pairs.is_empty() {
            return fail("write it as: token \"color/accent\" #4F46E5 Dark=#818CF8");
        }
        let known = self.known_token(name)?;
        if let Some(variable) = &known {
            self.remember(variable.ty != VariableType::Color)?;
        }
        let (set, mut modes) = match &known {
            Some(variable) => match self.edit.variables.collection(&variable.collection_id) {
                Some(collection) => modes_of(collection)?,
                None => return fail(format!("{name} has lost its collection")),
            },
            None => {
                let first = pairs.first().filter(|_| value.is_none()).and_then(|word| word.key.as_deref());
                let named: Vec<&str> = pairs.iter().filter_map(|word| word.key.as_deref()).collect();
                self.collection(name, &named, first.unwrap_or("Light"))?
            }
        };
        let given = self.by_mode(name, set, &mut modes, value, pairs)?;
        let (values, kind) = self.token_values(name, known.as_ref(), &given)?;
        let guid = match &known {
            Some(variable) => {
                let guid = select::parse_id(&variable.id).unwrap_or(NO_GUID);
                self.edit.set(&guid.into(), vec![("variableDataValues", Some(values))]);
                guid
            }
            None if !given.iter().any(|(mode, _)| *mode == modes[0].0) => {
                return fail(format!("{name} is new: give its {} value too, as in token \"{name}\" <value> {}=<value>", modes[0].1, modes[modes.len() - 1].1));
            }
            None => self.new_token(name, set, kind, values)?,
        };
        self.write()?;
        self.edit.variables = page::variables(self.edit.file);
        if known.is_some() && self.follows_itself(&guid_string(guid)) {
            return fail(format!("{name} would follow itself"));
        }
        self.done("token", guid, name.to_owned());
        Ok(())
    }

    /// The token a name is, to be changed.
    fn known_token(&self, name: &str) -> Result<Option<Variable>> {
        let known: Vec<&Variable> = self.edit.variables.variables().filter(|variable| variable.name == name && !variable.deleted).collect();
        match known[..] {
            [] => Ok(None),
            [one] => Ok(Some(one.clone())),
            _ => Err(select::ambiguous(name, known.iter().map(|variable| format!("{}  {}", variable.id, variable.name)).collect())),
        }
    }

    /// The values given, each with its mode; the modes the collection lacks are added to it.
    fn by_mode<'w>(&mut self, name: &str, set: u64, modes: &mut Vec<Mode>, value: Option<&'w str>, pairs: &[&'w Word]) -> Result<Vec<(u64, &'w str)>> {
        let mut given: Vec<(u64, &str)> = value.iter().map(|&value| (modes[0].0, value)).collect();
        let before = modes.len();
        for word in pairs {
            let mode = word.key.as_deref().unwrap_or_default();
            let at = modes.iter().position(|(_, known)| select::fold(known) == select::fold(mode)).unwrap_or_else(|| {
                modes.push((self.edit.new_guid(1 << 32), mode.to_owned()));
                modes.len() - 1
            });
            if given.iter().any(|(known, _)| *known == modes[at].0) {
                return fail(format!("{name} is given two values for {}", modes[at].1));
            }
            given.push((modes[at].0, &word.value));
        }
        if modes.len() > before {
            // The modes that were there keep their bytes and their order.
            let mut list = self.edit.list(set, &[("variableSetModes", "VariableSetMode")])?;
            for (at, (id, mode)) in modes.iter().enumerate().skip(before) {
                list.push(encoded(&self.edit.file.doc.schema, "VariableSetMode", &mode_value(*id, mode, "~".repeat(at)))?);
            }
            self.edit.set(&set.into(), vec![("variableSetModes", Some(Val::Raw(list_of(&list))))]);
        }
        Ok(given)
    }

    /// A token's values, those of the modes not given copied, and what they are.
    fn token_values(&self, name: &str, known: Option<&Variable>, given: &[(u64, &str)]) -> Result<(Val, Option<VariableType>)> {
        const ENTRY: &str = "VariableDataValuesEntry";
        let mut kind = known.map(|variable| variable.ty);
        let mut entries = match known {
            Some(variable) => {
                let guid = select::parse_id(&variable.id).ok_or_else(|| crate::Error::Edit(format!("{name} is from a library: change it there")))?;
                self.edit.list(guid, &[("variableDataValues", "VariableDataValues"), ("entries", ENTRY)])?
            }
            None => Vec::new(),
        };
        let schema = &self.edit.file.doc.schema;
        for &(mode, value) in given {
            let data = self.token_value(name, value, &mut kind)?;
            entries = without(schema, ENTRY, entries, "modeID", &encoded(schema, "GUID", &Val::Guid(mode))?)?;
            entries.push(encoded(schema, ENTRY, &Val::Msg(vec![("modeID", Val::Guid(mode)), ("variableData", data)]))?);
        }
        Ok((Val::Msg(vec![("entries", Val::Raw(list_of(&entries)))]), kind))
    }

    fn new_token(&mut self, name: &str, set: u64, kind: Option<VariableType>, values: Val) -> Result<u64> {
        let cellar = self.cellar()?;
        let guid = self.edit.new_guid(1 << 32);
        let place = self.edit.place(cellar, None);
        let ty = if kind == Some(VariableType::Color) { "COLOR" } else { "FLOAT" };
        let fields = vec![
            ("guid", Some(Val::Guid(guid))),
            ("phase", Some(Val::Enum("CREATED"))),
            ("parentIndex", Some(place)),
            ("type", Some(Val::Enum("VARIABLE"))),
            ("name", Some(Val::Str(name.into()))),
            ("isPublishable", Some(Val::Bool(true))),
            ("variableSetID", Some(Val::Msg(vec![("guid", Val::Guid(set))]))),
            ("variableResolvedType", Some(Val::Enum(ty))),
            ("variableDataValues", Some(values)),
            ("variableScopes", Some(Val::List(vec![Val::Enum("ALL_SCOPES")]))),
        ];
        self.edit.add(guid, vec![0], fields);
        Ok(guid)
    }

    /// Whether a token leads back to itself, through others and in any mode: a layer may be in
    /// any of them.
    fn follows_itself(&self, id: &str) -> bool {
        let mut ahead = vec![id.to_owned()];
        let mut seen = HashSet::new();
        while let Some(at) = ahead.pop() {
            let next = self.edit.variables.variable(&at).into_iter().flat_map(|variable| &variable.values_by_mode).flat_map(|(_, value)| value.references());
            for other in next {
                if other == id {
                    return true;
                }
                if seen.insert(other.clone()) {
                    ahead.push(other);
                }
            }
        }
        false
    }

    /// A token's value as the file writes it: a color, a number, or another token.
    fn token_value(&self, name: &str, value: &str, kind: &mut Option<VariableType>) -> Result<Val> {
        let found = match (value.strip_prefix('$'), hex(value).filter(|_| value.starts_with('#')), value.trim_end_matches("px").parse::<f32>()) {
            (Some(other), ..) => {
                let of = |ty| self.token(value, ty).ok().flatten();
                let Some(other) = of(VariableType::Color).or_else(|| of(VariableType::Float)) else {
                    let known = self.edit.variables.variables().filter(|variable| !variable.deleted);
                    return Err(select::unknown("token", other, known.map(|variable| variable.name.as_str())));
                };
                let Some(id) = select::parse_id(&other.id) else { return fail(format!("{value} is from a library and cannot be followed here")) };
                (other.ty, alias(id, if other.ty == VariableType::Color { "COLOR" } else { "FLOAT" }))
            }
            (_, Some([r, g, b, a]), _) => {
                let color = Val::Msg(vec![("r", Val::Num(r)), ("g", Val::Num(g)), ("b", Val::Num(b)), ("a", Val::Num(a))]);
                (VariableType::Color, literal("colorValue", color, "COLOR"))
            }
            (_, _, Ok(number)) if number.is_finite() => (VariableType::Float, literal("floatValue", Val::Num(number), "FLOAT")),
            _ => return fail(format!("{name}={value}: a token is a color as #4F46E5, a number, or another token as $color/accent")),
        };
        if kind.is_some_and(|kind| kind != found.0) {
            return fail(format!("{name} cannot take {value}: a token stays a color or a number in every mode"));
        }
        *kind = Some(found.0);
        Ok(found.1)
    }

    /// The field that shows a layer, and what is in it, in a mode such as Dark.
    pub(super) fn mode(&mut self, target: &Target, wanted: &str, new: bool) -> Result<Fields> {
        if !target.inside.is_empty() {
            return fail("a mode is set on the instance or a frame above it, not inside an instance");
        }
        let folded = select::fold(wanted);
        let live = || self.edit.variables.collections().filter(|collection| !collection.deleted);
        let mut chosen: Vec<(u64, u64)> = Vec::new();
        for collection in live() {
            let mode = collection.modes.iter().find(|mode| select::fold(&mode.name) == folded);
            chosen.extend(mode.and_then(|mode| Some((select::parse_id(&collection.id)?, select::parse_id(&mode.id)?))));
        }
        if chosen.is_empty() && wanted != "none" {
            // Collections share names for their modes, and come in no order of their own.
            let names: BTreeSet<&str> = live().flat_map(|collection| &collection.modes).map(|mode| mode.name.as_str()).collect();
            return Err(select::unknown("mode", wanted, names));
        }
        chosen.sort_unstable();
        // A layer being made holds nothing yet that could change with it.
        if !new {
            self.remember(self.modes_resize())?;
        }
        if wanted == "none" {
            return Ok(vec![("variableModeBySetMap", None)]);
        }
        // The other collections keep their modes, as they were written.
        let set = Keys::of(self.edit.file).modes(&self.edit.now(target.guid)?);
        let saved = self.edit.list(target.guid, &[("variableModeBySetMap", "VariableModeBySetMap"), ("entries", "VariableModeBySetMapEntry")])?;
        let kept = saved.into_iter().zip(set).filter(|(_, (set, _))| !chosen.iter().any(|(other, _)| Some(*other) == *set)).map(|(item, _)| item);
        let mut entries: Vec<Vec<u8>> = kept.collect();
        for &(set, mode) in &chosen {
            let entry = Val::Msg(vec![("variableSetID", Val::Msg(vec![("guid", Val::Guid(set))])), ("variableModeID", Val::Guid(mode))]);
            entries.push(encoded(&self.edit.file.doc.schema, "VariableModeBySetMapEntry", &entry)?);
        }
        Ok(vec![("variableModeBySetMap", Some(Val::Msg(vec![("entries", Val::Raw(list_of(&entries)))])))])
    }
}

fn literal(field: &'static str, value: Val, ty: &'static str) -> Val {
    Val::Msg(vec![("value", Val::Msg(vec![(field, value)])), ("dataType", Val::Enum(ty)), ("resolvedDataType", Val::Enum(ty))])
}

fn mode_value(id: u64, name: &str, position: String) -> Val {
    Val::Msg(vec![("id", Val::Guid(id)), ("name", Val::Str(name.into())), ("sortPosition", Val::Str(position))])
}

fn modes_of(collection: &Collection) -> Result<(u64, Vec<Mode>)> {
    let modes: Option<Vec<Mode>> = collection.modes.iter().map(|mode| Some((select::parse_id(&mode.id)?, mode.name.clone()))).collect();
    match (select::parse_id(&collection.id), modes) {
        (Some(guid), Some(modes)) if !modes.is_empty() => Ok((guid, modes)),
        _ => fail(format!("the collection {} is from a library: change it there", collection.name)),
    }
}
