//! Ties between a layer's fields and the variables they follow.

use open_pencil_fig::index::guid_string;
use open_pencil_fig::model::PluginData;

use super::find::Layer;
use super::values::alias;
use super::Run;
use crate::edit::{Fields, Target, encoded, field, list_of};
use crate::kiwi::{Val, varuint};
use crate::Result;

/// The format's name for a field (none for a color, whose paint holds its variable), OpenPencil's
/// name for it, and the variable it follows from now on, if any.
pub(super) type Binding = (&'static str, &'static str, Option<u64>);

/// The format's name for a property a variable can drive.
pub(super) fn member(property: &str) -> &'static str {
    match property {
        "text" => "TEXT_DATA",
        "opacity" => "OPACITY",
        "visible" => "VISIBLE",
        "width" => "WIDTH",
        "height" => "HEIGHT",
        "x" => "X_POSITION",
        "y" => "Y_POSITION",
        "fontFamily" => "FONT_FAMILY",
        "fontWeight" => "FONT_STYLE",
        "lineHeight" => "LINE_HEIGHT",
        "letterSpacing" => "LETTER_SPACING",
        // The keys that take a variable name theirs along with it.
        _ => "",
    }
}

impl Run<'_, '_> {
    /// Ties fields to variables, or unties them: in the maps Figma reads and in OpenPencil's own.
    pub(super) fn bind(&self, layer: &Layer, bindings: &[Binding]) -> Result<Fields> {
        let mut fields = self.bind_maps(&layer.target, &layer.bound, bindings)?;
        if layer.target.inside.is_empty() {
            fields.extend(self.bind_names(layer.target.guid, bindings)?);
        }
        Ok(fields)
    }

    /// The maps from a field to its variable, with other fields' entries copied. In a copy an
    /// entry without a variable is what undoes the component's, as Figma writes it.
    pub(super) fn bind_maps(&self, target: &Target, bound: &[&str], bindings: &[Binding]) -> Result<Fields> {
        const ENTRY: &str = "VariableDataMapEntry";
        let mut fields = Fields::new();
        let doc = &self.edit.file.doc;
        let schema = &doc.schema;
        let numbers: Vec<_> = bindings.iter().filter(|(member, ..)| !member.is_empty()).collect();
        let Some(entry) = schema.definition(ENTRY).filter(|_| !numbers.is_empty()) else { return Ok(fields) };
        let code = |member: &str| {
            let mut code = Vec::new();
            varuint(&mut code, schema.enum_value(schema.definition("VariableField"), member)?.into());
            Some(code)
        };
        let named: Vec<Vec<u8>> = numbers.iter().filter_map(|(member, ..)| code(member)).collect();
        for map in ["variableConsumptionMap", "parameterConsumptionMap"] {
            if schema.field(Some(doc.index.ids.node_change), map).is_none() {
                continue;
            }
            let saved = self.edit.list_at(target, &[(map, "VariableDataMap"), ("entries", ENTRY)])?;
            let mut kept = Vec::new();
            for item in &saved {
                let of = field(schema, entry, item, "variableField")?.map(|range| &item[range]);
                if !named.iter().any(|code| of == Some(code)) {
                    kept.push(item.clone());
                }
            }
            for (member, own, variable) in &numbers {
                if let Some(variable) = variable {
                    kept.push(encoded(schema, ENTRY, &Val::Msg(vec![("variableData", alias(*variable, "FLOAT")), ("variableField", Val::Enum(member))]))?);
                } else if bound.contains(own) {
                    kept.push(encoded(schema, ENTRY, &Val::Msg(vec![("variableField", Val::Enum(member))]))?);
                }
            }
            if kept != saved {
                fields.push((map, (!kept.is_empty()).then(|| Val::Msg(vec![("entries", Val::Raw(list_of(&kept)))]))));
            }
        }
        Ok(fields)
    }

    /// The names OpenPencil keeps in its plugin data: `{"itemSpacing":"1:2"}`.
    fn bind_names(&self, guid: u64, bindings: &[Binding]) -> Result<Fields> {
        let saved = self.edit.now(guid)?.plugin_data().cloned().unwrap_or_default();
        let is_ours = |data: &PluginData| data.plugin_id.as_deref() == Some("open-pencil") && data.key.as_deref() == Some("boundVariables");
        let old = saved.iter().find(|data| is_ours(data)).and_then(|data| data.value.clone()).unwrap_or_default();
        // A flat object of strings: every other piece between quotes is a key, then its value.
        let quoted: Vec<&str> = old.split('"').skip(1).step_by(2).collect();
        let mut pairs: Vec<(String, String)> = quoted.as_chunks().0.iter().map(|&[key, value]| (key.into(), value.into())).collect();
        pairs.retain(|(key, _)| !bindings.iter().any(|(_, own, _)| key == own || own.strip_suffix('*').is_some_and(|prefix| key.starts_with(prefix))));
        for (_, own, variable) in bindings {
            if let Some(variable) = variable {
                pairs.push((own.replace('*', "0/color"), guid_string(*variable)));
            }
        }
        let listed: Vec<String> = pairs.iter().map(|(key, value)| format!("\"{key}\":\"{value}\"")).collect();
        let new = if listed.is_empty() { String::new() } else { format!("{{{}}}", listed.join(",")) };
        if new == old {
            return Ok(Fields::new());
        }
        let data = |id: &str, key: &str, value: &str| Val::Msg(vec![("pluginID", Val::Str(id.into())), ("value", Val::Str(value.into())), ("key", Val::Str(key.into()))]);
        let text = |value: &Option<String>| value.clone().unwrap_or_default();
        let mut list: Vec<Val> = saved.iter().filter(|data| !is_ours(data)).map(|d| data(&text(&d.plugin_id), &text(&d.key), &text(&d.value))).collect();
        if !new.is_empty() {
            list.push(data("open-pencil", "boundVariables", &new));
        }
        Ok(vec![("pluginData", Some(Val::List(list)))])
    }
}
