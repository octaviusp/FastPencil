//! The document as its records, read without expanding a page. Listing, search, and trees need a
//! layer's name, type, size, and text, so this walks each record once and skips every other field:
//! the work a full decode and an instance expansion would do is simply not done.

use open_pencil_fig::index::{NO_GUID, RecordFlags, RecordId, guid_string};
use open_pencil_fig::kiwi::{Reader, Span};

use crate::FigFile;
use crate::page::Kind;

/// The fields of a record this reads, by their position in the file's own schema.
struct Wanted {
    node_change: usize,
    name: Option<usize>,
    size: Option<usize>,
    visible: Option<usize>,
    resize_to_fit: Option<usize>,
    internal_only: Option<usize>,
    font_size: Option<usize>,
    text_data: Option<usize>,
    text_definition: Option<usize>,
    characters: Option<usize>,
    symbol_data: Option<usize>,
    symbol_definition: Option<usize>,
    overrides: Option<usize>,
}

impl Wanted {
    fn of(file: &FigFile) -> Self {
        let schema = &file.doc.schema;
        let node_change = file.doc.index.ids.node_change;
        let field = |definition: Option<usize>, name| schema.field(definition, name);
        let text_definition = schema.definition("TextData");
        let symbol_definition = schema.definition("SymbolData");
        let own = Some(node_change);
        Self {
            node_change,
            name: field(own, "name"),
            size: field(own, "size"),
            visible: field(own, "visible"),
            resize_to_fit: field(own, "resizeToFit"),
            internal_only: field(own, "internalOnly"),
            font_size: field(own, "fontSize"),
            text_data: field(own, "textData"),
            text_definition,
            characters: field(text_definition, "characters"),
            symbol_data: field(own, "symbolData"),
            symbol_definition,
            overrides: field(symbol_definition, "symbolOverrides"),
        }
    }
}

/// What one record says of itself.
#[derive(Default)]
pub struct Facts<'a> {
    pub name: &'a str,
    pub text: Option<&'a str>,
    pub size: (f32, f32),
    pub font_size: f32,
    pub hidden: bool,
    group: bool,
    pub internal: bool,
}

pub struct Outline<'a> {
    pub file: &'a FigFile,
    wanted: Wanted,
    /// Raw `NodeType` values by the kind they show.
    kinds: Vec<(u32, Kind)>,
}

/// A layer's record with what was read of it.
pub struct Layer<'a> {
    pub record: RecordId,
    pub guid: u64,
    pub kind: Kind,
    pub facts: Facts<'a>,
}

impl Layer<'_> {
    pub fn id(&self) -> String {
        guid_string(self.guid)
    }
}

const TYPES: [(&str, Kind); 14] = [
    ("FRAME", Kind::Frame),
    ("GROUP", Kind::Group),
    ("SECTION", Kind::Section),
    ("SYMBOL", Kind::Component),
    ("INSTANCE", Kind::Instance),
    ("RECTANGLE", Kind::Rect),
    ("ROUNDED_RECTANGLE", Kind::Rect),
    ("ELLIPSE", Kind::Ellipse),
    ("TEXT", Kind::Text),
    ("VECTOR", Kind::Vector),
    ("STAR", Kind::Vector),
    ("REGULAR_POLYGON", Kind::Vector),
    ("LINE", Kind::Vector),
    ("BOOLEAN_OPERATION", Kind::Vector),
];

fn string<'a>(reader: &mut Reader<'a>, message: &'a [u8], span: Option<&mut Option<&'a str>>) -> open_pencil_fig::kiwi::Result<()> {
    let found: Span = reader.span()?;
    if let Some(slot) = span {
        *slot = std::str::from_utf8(&message[found.range()]).ok();
    }
    Ok(())
}

impl<'a> Outline<'a> {
    pub fn new(file: &'a FigFile) -> Self {
        let schema = &file.doc.schema;
        let node_type = schema.definition("NodeType");
        let kinds = TYPES.iter().filter_map(|&(name, kind)| Some((schema.enum_value(node_type, name)?, kind))).collect();
        Self { file, wanted: Wanted::of(file), kinds }
    }

    /// A record's facts. A damaged record reads as far as it can.
    pub fn facts(&self, record: RecordId) -> Facts<'a> {
        let doc = &self.file.doc;
        let (schema, message, wanted) = (&doc.schema, &doc.message[..], &self.wanted);
        let mut facts = Facts::default();
        let span = doc.index.records[record].span;
        let _ = Reader::at(message, span.start as usize).message(schema, wanted.node_change, |reader, field| {
            let field = Some(field);
            if field == wanted.name {
                let mut name = None;
                string(reader, message, Some(&mut name))?;
                facts.name = name.unwrap_or_default();
            } else if field == wanted.size {
                facts.size = (reader.float()?, reader.float()?);
            } else if field == wanted.visible {
                facts.hidden = !reader.bool()?;
            } else if field == wanted.resize_to_fit {
                facts.group = reader.bool()?;
            } else if field == wanted.internal_only {
                facts.internal = reader.bool()?;
            } else if field == wanted.font_size {
                facts.font_size = reader.float()?;
            } else if field == wanted.text_data {
                facts.text = self.characters(reader)?;
            } else {
                return Ok(false);
            }
            Ok(true)
        });
        facts
    }

    fn characters(&self, reader: &mut Reader<'a>) -> open_pencil_fig::kiwi::Result<Option<&'a str>> {
        let doc = &self.file.doc;
        let mut found = None;
        let Some(definition) = self.wanted.text_definition else { return Ok(None) };
        reader.message(&doc.schema, definition, |reader, field| {
            if Some(field) != self.wanted.characters {
                return Ok(false);
            }
            string(reader, &doc.message, Some(&mut found))?;
            Ok(true)
        })?;
        Ok(found)
    }

    /// The texts an instance puts over its component's own. They are not records, and reading
    /// them costs a walk of the overrides, so only a search asks.
    pub fn overridden(&self, record: RecordId) -> Vec<&'a str> {
        let doc = &self.file.doc;
        let (message, wanted) = (&doc.message[..], &self.wanted);
        let mut texts = Vec::new();
        let entry = &doc.index.records[record];
        let (Some(definition), true) = (wanted.symbol_definition, entry.ty == doc.index.ids.instance) else { return texts };
        let _ = Reader::at(message, entry.span.start as usize).message(&doc.schema, wanted.node_change, |reader, field| {
            if Some(field) != wanted.symbol_data {
                return Ok(false);
            }
            reader.message(&doc.schema, definition, |reader, field| {
                if Some(field) != wanted.overrides {
                    return Ok(false);
                }
                reader.array(|reader| {
                    reader.message(&doc.schema, wanted.node_change, |reader, field| {
                        if Some(field) != wanted.text_data {
                            return Ok(false);
                        }
                        texts.extend(self.characters(reader)?);
                        Ok(true)
                    })
                })?;
                Ok(true)
            })?;
            Ok(true)
        });
        texts
    }

    pub fn kind(&self, record: RecordId, facts: &Facts) -> Kind {
        let entry = &self.file.doc.index.records[record];
        let kind = self.kinds.iter().find(|(ty, _)| *ty == entry.ty).map_or(Kind::Other, |&(_, kind)| kind);
        match kind {
            Kind::Frame if entry.flags.contains(RecordFlags::STATE_GROUP) => Kind::ComponentSet,
            Kind::Frame if facts.group => Kind::Group,
            kind => kind,
        }
    }

    pub fn layer(&self, record: RecordId) -> Layer<'a> {
        let facts = self.facts(record);
        Layer { record, guid: self.file.doc.index.records[record].guid, kind: self.kind(record, &facts), facts }
    }

    /// The layers directly inside a record, styles left out: they are no layers.
    pub fn children(&self, record: RecordId) -> impl Iterator<Item = RecordId> + '_ {
        let index = &self.file.doc.index;
        let hidden = RecordFlags::DELETED_STYLE | RecordFlags::STYLE;
        index.children(record).iter().copied().filter(move |&child| !index.records[child].flags.intersects(hidden))
    }

    /// Every layer under a record in tree order, with its depth below it.
    pub fn walk(&self, under: RecordId, each: &mut impl FnMut(RecordId, usize)) {
        let mut stack: Vec<(RecordId, usize)> = self.children(under).map(|child| (child, 0)).collect();
        stack.reverse();
        while let Some((record, depth)) = stack.pop() {
            each(record, depth);
            let from = stack.len();
            stack.extend(self.children(record).map(|child| (child, depth + 1)));
            stack[from..].reverse();
        }
    }

    /// The pages a person sees, as `(position in the file, record, name)`. Figma's internal
    /// canvas holds library copies and variables, so it is not one of them.
    pub fn pages(&self) -> impl Iterator<Item = (usize, RecordId, &'a str)> + '_ {
        let pages = self.file.doc.index.pages.iter().enumerate();
        pages.filter_map(|(at, &record)| {
            let facts = self.facts(record);
            (!facts.internal).then_some((at, record, facts.name))
        })
    }

    pub fn parent(&self, record: RecordId) -> Option<RecordId> {
        let index = &self.file.doc.index;
        index.find(index.records[record].parent).filter(|&parent| index.records[parent].ty != index.ids.document)
    }

    /// The page a record is on, by its position in the file.
    pub fn page_of(&self, record: RecordId) -> Option<usize> {
        let mut at = record;
        // Bounded so a damaged file whose parents loop cannot hang a command.
        for _ in 0..256 {
            if let Some(page) = self.file.doc.index.pages.iter().position(|&page| page == at) {
                return Some(page);
            }
            at = self.parent(at)?;
        }
        None
    }

    /// Names from the page down to this record, joined by `/`.
    pub fn path(&self, record: RecordId) -> String {
        let mut names = vec![self.facts(record).name];
        let mut at = record;
        while let Some(parent) = self.parent(at).filter(|_| names.len() < 256) {
            names.push(self.facts(parent).name);
            at = parent;
        }
        names.reverse();
        names.join("/")
    }

    /// The name of the component an instance places.
    pub fn component_name(&self, record: RecordId) -> Option<&'a str> {
        let index = &self.file.doc.index;
        let guid = index.records[record].component;
        if guid == NO_GUID {
            return None;
        }
        let symbol = index.find(guid)?;
        let set = self.parent(symbol).filter(|&parent| index.records[parent].flags.contains(RecordFlags::STATE_GROUP));
        Some(self.facts(set.unwrap_or(symbol)).name)
    }
}
