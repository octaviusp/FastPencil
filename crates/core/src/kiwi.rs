//! Writes Kiwi values by field name, so an edit re-encodes the fields it sets and nothing else.

use open_pencil_fig::kiwi::{self, DefinitionKind, Reader, Schema};

use crate::{Error, Result};

/// A value to write, checked against the file's own schema as it is encoded.
#[derive(Debug, Clone, PartialEq)]
pub enum Val {
    Bool(bool),
    Int(i64),
    Num(f32),
    Str(String),
    /// An enum member by name.
    Enum(&'static str),
    Guid(u64),
    Bytes(Vec<u8>),
    /// A struct's or message's fields, by name.
    Msg(Vec<(&'static str, Self)>),
    List(Vec<Self>),
    /// Encoded bytes of this very type, copied as they are.
    Raw(Vec<u8>),
}

pub fn varuint(out: &mut Vec<u8>, mut value: u64) {
    while value > 0x7f {
        out.push((value & 0x7f) as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

/// Kiwi's float: its bits turned so the exponent comes first, and zero in one byte.
pub fn float(out: &mut Vec<u8>, value: f32) {
    let bits = value.to_bits();
    let turned = bits.rotate_left(9);
    if turned & 0xff == 0 {
        out.push(0);
    } else {
        out.extend_from_slice(&turned.to_le_bytes());
    }
}

fn mismatch(what: &str) -> Error {
    Error::Edit(format!("the file's schema does not take {what}"))
}

pub fn encode(schema: &Schema, ty: i32, is_array: bool, value: &Val, out: &mut Vec<u8>) -> Result<()> {
    if let Val::Raw(bytes) = value {
        out.extend_from_slice(bytes);
        return Ok(());
    }
    if is_array {
        return match value {
            Val::Bytes(bytes) if ty == kiwi::BYTE => {
                varuint(out, bytes.len() as u64);
                out.extend_from_slice(bytes);
                Ok(())
            }
            Val::List(items) => {
                varuint(out, items.len() as u64);
                items.iter().try_for_each(|item| encode(schema, ty, false, item, out))
            }
            _ => Err(mismatch("one value where it holds a list")),
        };
    }
    match (ty, value) {
        (kiwi::BOOL, Val::Bool(v)) => out.push(u8::from(*v)),
        (kiwi::INT, Val::Int(v)) => varuint(out, u64::from(((*v as i32) << 1 ^ (*v as i32) >> 31) as u32)),
        (kiwi::UINT, Val::Int(v)) => varuint(out, *v as u32 as u64),
        (kiwi::FLOAT, Val::Num(v)) => float(out, *v),
        (kiwi::STRING, Val::Str(v)) => {
            // Strings end at a zero byte, so one inside the text cannot be written.
            out.extend(v.bytes().filter(|&byte| byte != 0));
            out.push(0);
        }
        (ty, Val::Guid(guid)) if ty >= 0 && schema.definitions[ty as usize].name == "GUID" => {
            varuint(out, guid >> 32);
            varuint(out, guid & 0xffff_ffff);
        }
        (ty, value) if ty >= 0 => {
            let definition = &schema.definitions[ty as usize];
            match (definition.kind, value) {
                (DefinitionKind::Enum, Val::Enum(name)) => {
                    let member = schema.enum_value(Some(ty as usize), name);
                    varuint(out, u64::from(member.ok_or_else(|| mismatch(name))?));
                }
                (DefinitionKind::Struct, Val::Msg(fields)) => {
                    for field in &definition.fields {
                        let given = fields.iter().find(|(name, _)| *name == field.name);
                        let (_, value) = given.ok_or_else(|| mismatch(&field.name))?;
                        encode(schema, field.ty, field.is_array, value, out)?;
                    }
                }
                (DefinitionKind::Message, Val::Msg(fields)) => {
                    for (name, value) in fields {
                        encode_field(schema, ty as usize, name, value, out)?;
                    }
                    out.push(0);
                }
                _ => return Err(mismatch(&definition.name)),
            }
        }
        _ => return Err(mismatch("this kind of value")),
    }
    Ok(())
}

fn encode_field(schema: &Schema, definition: usize, name: &str, value: &Val, out: &mut Vec<u8>) -> Result<()> {
    let at = schema.field(Some(definition), name).ok_or_else(|| mismatch(name))?;
    let field = &schema.definitions[definition].fields[at];
    varuint(out, u64::from(field.id));
    encode(schema, field.ty, field.is_array, value, out)
}

/// A message's bytes with `set` fields replaced, `None` removing one; every other field is
/// copied byte for byte, also those this program knows nothing about.
pub fn patch(schema: &Schema, definition: usize, bytes: &[u8], set: &[(&'static str, Option<Val>)]) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(bytes.len() + 64);
    let mut reader = Reader::new(bytes);
    let fields = &schema.definitions[definition].fields;
    let damaged = |_| Error::Fig(open_pencil_fig::Error::Message);
    loop {
        let start = reader.position;
        let id = reader.varuint().map_err(damaged)?;
        if id == 0 {
            break;
        }
        let field = fields.iter().find(|field| field.id == id).ok_or(Error::Fig(open_pencil_fig::Error::Message))?;
        reader.skip_field(schema, field).map_err(damaged)?;
        if !set.iter().any(|(name, _)| *name == field.name) {
            out.extend_from_slice(&bytes[start..reader.position]);
        }
    }
    for (name, value) in set {
        if let Some(value) = value {
            encode_field(schema, definition, name, value, &mut out)?;
        }
    }
    out.push(0);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floats_and_integers_read_back() {
        for value in [0.0, 1.0, -1.5, 0.1, 1e-30, 12345.678, f32::MAX] {
            let mut out = Vec::new();
            float(&mut out, value);
            assert_eq!(Reader::new(&out).float().unwrap(), value);
        }
        for value in [0u64, 127, 128, 300, u64::from(u32::MAX)] {
            let mut out = Vec::new();
            varuint(&mut out, value);
            assert_eq!(u64::from(Reader::new(&out).varuint().unwrap()), value);
        }
    }
}
