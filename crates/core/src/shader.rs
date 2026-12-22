//! Shaders: programs in GLSL that give each pixel of a layer its color. Those made here go by name;
//! any other is kept whole in the design, so it looks the same on every Mac.
//!
//! GLSL is what agents write best and what browsers run. For the window it is turned into Metal
//! word by word: the program becomes a struct, which gives it the globals Metal has not.

use std::sync::Arc;

use crate::edit::hex;
use crate::page::Rgba;
use crate::{Error, Result};

/// What a shader asks for besides its own numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Uses {
    /// The layer as it is without it: the shader draws that again.
    pub content: bool,
    /// What lies under the layer.
    pub behind: bool,
    pub time: bool,
    pub pointer: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Shader {
    /// The name of one of ours, or of the file it came from.
    pub name: String,
    pub colors: Vec<Rgba>,
    /// The numbers it takes, in the order it declares them.
    pub values: Vec<(String, f32)>,
    pub speed: f32,
    pub source: Arc<str>,
    pub uses: Uses,
    /// Whether it is one of ours, which a design keeps by its name.
    ours: bool,
}

/// Most colors a shader takes.
pub const COLORS: usize = 8;
/// A program longer than this is no shader for a layer.
const LONGEST: usize = 64 * 1024;

/// Ours: a line that says what each does, then its program.
const OURS: &[(&str, &str)] = &include!("shaders/list.rs");

/// The name, what it does, and the numbers it takes, of each of ours.
pub fn ours() -> impl Iterator<Item = (&'static str, &'static str, Vec<(String, f32)>)> {
    OURS.iter().map(|(name, source)| (*name, source.lines().next().unwrap_or_default().trim_start_matches("//").trim(), numbers(source).unwrap_or_default()))
}

/// The program of one of ours.
pub fn source(name: &str) -> Option<&'static str> {
    OURS.iter().find(|(own, _)| *own == name).map(|(_, source)| *source)
}

fn fail<T>(message: impl Into<String>) -> Result<T> {
    Err(Error::Edit(message.into()))
}

/// What says which shader, a name, a file or a whole program, and the colors and numbers after it.
pub fn parted(value: &str) -> (&str, &str) {
    let value = value.trim();
    let Some(end) = value.rfind('}') else { return value.split_once(char::is_whitespace).map_or((value, ""), |(name, rest)| (name, rest.trim())) };
    let (program, rest) = value.split_at(end + 1);
    let given = rest.split_whitespace().all(|word| word.starts_with(['#', '$']) || word.contains('='));
    if given { (program, rest.trim()) } else { (value, "") }
}

impl Shader {
    /// Reads what a script gives `shader`: the name of one of ours or a `.glsl` file, then colors
    /// and numbers, as `aurora #7C3AED #06B6D4 speed=0.5`; or a program itself in place of the name.
    pub fn written(value: &str) -> Result<Self> {
        let (name, rest) = parted(value);
        if name.contains('{') {
            return Self::new("custom", name, rest, false);
        }
        if let Some(source) = source(name) {
            return Self::new(name, source, rest, true);
        }
        if !name.contains(['/', '.']) {
            return Err(crate::select::unknown("shader", name, OURS.iter().map(|(name, _)| *name)));
        }
        let path = std::path::Path::new(name);
        let source = std::fs::read_to_string(path).map_err(|error| Error::Edit(format!("shader {name}: {}", crate::said(&error))))?;
        let stem = path.file_stem().map_or_else(|| "custom".into(), |stem| stem.to_string_lossy().replace(char::is_whitespace, "-"));
        // One of theirs may have the name of one of ours.
        Self::new(&stem, &source, rest, false)
    }

    /// Reads what [`Self::save`] wrote in a design.
    pub fn saved(text: &str) -> Result<Self> {
        let (head, source) = text.split_once('\n').unwrap_or((text, ""));
        let (name, rest) = head.split_once(' ').unwrap_or((head, ""));
        match (source, self::source(name)) {
            ("", Some(ours)) => Self::new(name, ours, rest, true),
            ("", None) => fail(format!("this FastPencil has no shader {name}")),
            _ => Self::new(name, source, rest, false),
        }
    }

    /// What a design keeps of `value`, which [`Self::written`] made this of. Its tokens stay names.
    pub fn save(&self, value: &str) -> String {
        let head = format!("{} {}", self.name, parted(value).1);
        if self.ours { head } else { format!("{head}\n{}", self.source) }
    }

    pub fn is_ours(&self) -> bool {
        self.ours
    }

    fn new(name: &str, source: &str, given: &str, ours: bool) -> Result<Self> {
        if source.len() > LONGEST {
            return fail(format!("shader {name} is {} KB long: {} KB is the most", source.len() / 1024, LONGEST / 1024));
        }
        let mut shader = Self { name: name.into(), colors: Vec::new(), values: numbers(source)?, speed: 1.0, source: source.into(), uses: uses(source), ours };
        for word in given.split([' ', ',', '\n']).filter(|word| !word.is_empty()) {
            if let Some((key, value)) = word.split_once('=') {
                let Some(number) = value.parse::<f32>().ok().filter(|number| number.is_finite()) else { return fail(format!("shader {name}: {word} is no number")) };
                if key == "speed" {
                    shader.speed = number;
                } else if let Some((_, known)) = shader.values.iter_mut().find(|(known, _)| known == key) {
                    *known = number;
                } else {
                    let names = shader.values.iter().map(|(name, _)| name.as_str()).chain(["speed"]);
                    return Err(crate::select::unknown(&format!("number in shader {name}"), key, names));
                }
            } else if let Some(color) = hex(word) {
                shader.colors.push(color);
            } else {
                return fail(format!("shader {name}: {word} is neither a color nor a number, as in shader=\"{name} #7C3AED #06B6D4 speed=0.5\""));
            }
        }
        if shader.colors.len() > COLORS {
            return fail(format!("shader {name}: {COLORS} colors are the most"));
        }
        if shader.colors.is_empty() {
            shader.colors = ["#7C3AED", "#06B6D4", "#F472B6", "#FDE68A"].into_iter().filter_map(hex).collect();
        }
        Ok(shader)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Is {
    Word,
    Number,
    Mark,
    /// Spaces and lines, which stay so that an error names the right one.
    Space,
    /// A line for the preprocessor, up to its name.
    Hash,
}

#[derive(Debug, Clone, PartialEq)]
struct Token {
    is: Is,
    text: String,
}

/// The words of a program, its notes left out but for the lines they take.
fn tokens(source: &str) -> Vec<Token> {
    let mut made: Vec<Token> = Vec::new();
    let mut rest = source;
    while let Some(next) = rest.chars().next() {
        let (is, end) = if rest.starts_with("//") {
            rest = &rest[rest.find('\n').unwrap_or(rest.len())..];
            continue;
        } else if rest.starts_with("/*") {
            let end = rest[2..].find("*/").map_or(rest.len(), |end| end + 4);
            let lines = rest[..end].matches('\n').count();
            made.push(Token { is: Is::Space, text: if lines == 0 { " ".into() } else { "\n".repeat(lines) } });
            rest = &rest[end..];
            continue;
        } else if next.is_whitespace() {
            (Is::Space, rest.find(|c: char| !c.is_whitespace()))
        } else if next.is_ascii_alphabetic() || next == '_' {
            (Is::Word, rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '_'))
        } else if next.is_ascii_digit() || next == '.' && rest[1..].starts_with(|c: char| c.is_ascii_digit()) {
            let mut before = ' ';
            let end = rest.find(|c: char| {
                let goes_on = c.is_ascii_alphanumeric() || c == '.' || matches!(c, '+' | '-') && matches!(before, 'e' | 'E');
                before = c;
                !goes_on
            });
            (Is::Number, end)
        } else if next == '#' {
            let name = rest[1..].len() - rest[1..].trim_start_matches([' ', '\t']).len() + 1;
            (Is::Hash, rest[name..].find(|c: char| !c.is_ascii_alphabetic()).map(|end| end + name))
        } else {
            (Is::Mark, Some(next.len_utf8()))
        };
        let end = end.unwrap_or(rest.len());
        made.push(Token { is, text: rest[..end].into() });
        rest = &rest[end..];
    }
    made
}

/// The next token that is no space, from `at` on.
fn after(tokens: &[Token], at: usize) -> Option<(usize, &str)> {
    tokens.iter().enumerate().skip(at).find(|(_, token)| token.is != Is::Space).map(|(at, token)| (at, token.text.as_str()))
}

fn calls(tokens: &[Token], name: &str) -> bool {
    (0..tokens.len()).any(|at| tokens[at].is == Is::Word && tokens[at].text == name && after(tokens, at + 1).is_some_and(|(_, next)| next == "("))
}

fn uses(source: &str) -> Uses {
    let tokens = tokens(source);
    let says = |names: &[&str]| tokens.iter().any(|token| token.is == Is::Word && names.contains(&token.text.as_str()));
    Uses { content: calls(&tokens, "content"), behind: calls(&tokens, "behind"), time: says(&["time", "iTime", "iFrame", "iTimeDelta"]), pointer: says(&["mouse", "iMouse", "hover", "press"]) }
}

/// The numbers a program declares, as `uniform float density = 3.0;`.
pub fn numbers(source: &str) -> Result<Vec<(String, f32)>> {
    let tokens = tokens(source);
    let mut made = Vec::new();
    for at in (0..tokens.len()).filter(|&at| tokens[at].text == "uniform") {
        let end = tokens[at..].iter().position(|token| token.text == ";").map_or(tokens.len(), |end| at + end);
        let words: Vec<&str> = tokens[at + 1..end].iter().filter(|token| token.is != Is::Space && !PRECISION.contains(&token.text.as_str())).map(|token| token.text.as_str()).collect();
        let (name, value) = match words[..] {
            ["float", name] => (name, Some(0.0)),
            ["float", name, "=", ref value @ ..] => (name, value.concat().trim_end_matches('f').parse().ok()),
            _ => return fail(format!("a uniform is one float with its usual value, as uniform float density = 3.0; and not {}", words.join(" "))),
        };
        let Some(value) = value else { return fail(format!("uniform {name} needs a plain number: uniform float {name} = 3.0;")) };
        made.push((name.to_owned(), value));
    }
    Ok(made)
}

const PRECISION: [&str; 3] = ["highp", "mediump", "lowp"];
const TYPES: [&str; 17] = ["float", "int", "uint", "bool", "vec2", "vec3", "vec4", "ivec2", "ivec3", "ivec4", "uvec2", "uvec3", "uvec4", "bvec2", "mat2", "mat3", "mat4"];

/// Words of Metal and C++ that a program may well use as names.
const TAKEN: &str = "device constant thread threadgroup threadgroup_imageblock vertex fragment kernel visible texture sampler half half2 half3 half4 float2 float3 float4 float2x2 float3x3 float4x4 int2 int3 int4 uint2 uint3 uint4 bool2 bool3 bool4 short ushort char uchar long ulong double signed unsigned auto class template typename new delete this operator namespace using public private protected virtual friend static extern register volatile mutable explicit load shade goto try catch throw union enum typedef sizeof alignof alignas decltype constexpr nullptr and or not xor bitand bitor compl and_eq or_eq xor_eq not_eq asm export inline metal simd array ptr ref nil access read write sample size_t ptrdiff_t Program Stage words level bias gradient2d clear_edge near_edge";

/// The part of a program between the bracket at `open` and the one that closes it.
fn within(tokens: &[Token], open: usize) -> Option<usize> {
    let mut depth = 0;
    tokens.iter().enumerate().skip(open).find_map(|(at, token)| {
        depth += match token.text.as_str() {
            "(" | "[" | "{" => 1,
            ")" | "]" | "}" => -1,
            _ => 0,
        };
        (depth == 0).then_some(at)
    })
}

/// How many things are listed between two brackets.
fn listed(tokens: &[Token]) -> usize {
    let mut depth = 0;
    let commas = tokens.iter().filter(|token| {
        depth += match token.text.as_str() {
            "(" | "[" | "{" => 1,
            ")" | "]" | "}" => -1,
            _ => 0,
        };
        depth == 0 && token.text == ","
    });
    commas.count() + 1
}

fn renamed(word: &str) -> String {
    if TAKEN.split(' ').any(|taken| taken == word) { format!("{word}_") } else { word.to_owned() }
}

/// The program as the members of a Metal struct that has all it may name.
pub fn metal(source: &str) -> Result<String> {
    let tokens = tokens(source);
    if !calls(&tokens, "paint") && !calls(&tokens, "mainImage") {
        return fail("a shader is a function: vec4 paint(vec2 uv) { return vec4(uv, 0.5, 1.0); }, or a mainImage of Shadertoy");
    }
    metal_of(source)
}

fn metal_of(source: &str) -> Result<String> {
    let mut tokens = tokens(source);
    let shapes: Vec<String> = (0..tokens.len()).filter(|&at| tokens[at].text == "struct").filter_map(|at| Some(after(&tokens, at + 1)?.1.to_owned())).collect();
    let mut out = String::with_capacity(source.len() + source.len() / 4);
    let mut depth = 0i32;
    let mut at = 0;
    while at < tokens.len() {
        let Token { is, text } = tokens[at].clone();
        let next = after(&tokens, at + 1).map(|(at, text)| (at, text.to_owned()));
        let next_is = |wanted: &str| next.as_ref().is_some_and(|(_, text)| text == wanted);
        let line = || tokens[..at].iter().map(|token| token.text.matches('\n').count()).sum::<usize>() + 1;
        // To the end of what is said, its lines kept.
        let skip = |to: &str| tokens[at..].iter().position(|token| if to == "\n" { token.text.contains('\n') } else { token.text == to }).map_or(tokens.len(), |end| at + end + usize::from(to != "\n"));
        match (is, text.as_str()) {
            (Is::Hash, hash) => match hash.trim_start_matches(['#', ' ', '\t']) {
                "version" | "extension" => {
                    at = skip("\n");
                    continue;
                }
                "define" | "undef" | "if" | "ifdef" | "ifndef" | "else" | "elif" | "endif" => out.push_str(hash),
                other => return fail(format!("line {}: #{other} is not for a shader here", line())),
            },
            (Is::Word, "precision") => {
                at = skip(";");
                continue;
            }
            (Is::Word, "uniform") => {
                // Its value is given to the member when the program is about to run.
                let end = skip(";");
                let name = tokens[at..end].iter().filter(|token| token.is == Is::Word).map(|token| token.text.as_str()).find(|word| *word != "uniform" && *word != "float" && !PRECISION.contains(word));
                out.push_str(&format!("float {};", renamed(name.unwrap_or_default())));
                at = end;
                continue;
            }
            (Is::Word, word) if PRECISION.contains(&word) => {}
            (Is::Word, "in") => {}
            (Is::Word, "out" | "inout") => {
                let Some((ty, _)) = next.filter(|(at, _)| tokens[*at].is == Is::Word) else { return fail(format!("line {}: {text} goes before a type", line())) };
                let ty = if PRECISION.contains(&tokens[ty].text.as_str()) { after(&tokens, ty + 1).map_or(ty, |(at, _)| at) } else { ty };
                out.push_str(&format!("thread {} &", tokens[ty].text));
                at = ty + 1;
                continue;
            }
            (Is::Word, "texture" | "texture2D" | "textureLod" | "texelFetch") if next_is("(") => return fail(format!("line {}: there is no {text} here: content(uv) is the layer itself, behind(uv) what is under it", line())),
            (Is::Word, "void") if next_is("main") => return fail(format!("line {}: write vec4 paint(vec2 uv) {{ ... }} in place of main", line())),
            (Is::Word, "const") if depth == 0 && next_is("int") => {
                // A number that may say how long an array is.
                out.push_str("enum : int { ");
                let end = skip(";");
                let rest: String = tokens[at + 1..end - 1].iter().map(|token| if token.text == "int" { "" } else { token.text.as_str() }).collect();
                out.push_str(rest.trim());
                out.push_str(" };");
                at = end;
                continue;
            }
            (Is::Word, word) if TYPES.contains(&word) => {
                if next_is("*") {
                    return fail(format!("line {}: there are no pointers in GLSL", line()));
                }
                out.push_str(word);
                if let Some((open, _)) = next.filter(|(_, text)| text == "[") {
                    let close = within(&tokens, open).unwrap_or(open);
                    match after(&tokens, close + 1).map(|(at, _)| at) {
                        // `vec3[2](a, b)` is a list.
                        Some(list) if tokens[list].text == "(" => {
                            let end = within(&tokens, list).unwrap_or(list);
                            (tokens[list].text, tokens[end].text) = ("{".into(), "}".into());
                            out.truncate(out.len() - word.len());
                            // It closes what it opens, so the count of brackets stays even.
                            at = list;
                            continue;
                        }
                        // `vec3[2] name` has its size after the name.
                        Some(name) if tokens[name].is == Is::Word => {
                            let size: Vec<Token> = tokens.drain(open..=close).collect();
                            let name = name - size.len();
                            tokens.splice(name + 1..name + 1, size);
                        }
                        _ => {}
                    }
                }
            }
            // `Ray(from, to)` makes one of theirs, which Metal writes between braces.
            (Is::Word, word) if next_is("(") && shapes.iter().any(|shape| shape == word) => {
                out.push_str(&renamed(word));
                let open = next.map_or(at, |(open, _)| open);
                if let Some(end) = within(&tokens, open) {
                    (tokens[open].text, tokens[end].text) = ("{".into(), "}".into());
                }
            }
            (Is::Word, word) => {
                let member = at > 0 && tokens[at - 1].text == ".";
                if member && word.len() <= 4 && word.chars().all(|c| "stpq".contains(c)) {
                    out.extend(word.chars().map(|c| ['x', 'y', 'z', 'w']["stpq".find(c).unwrap_or(0)]));
                } else {
                    out.push_str(&renamed(word));
                }
                // `name[] = vec3[](a, b)` is as long as its list.
                if let Some((open, _)) = next.filter(|(_, text)| text == "[")
                    && let Some((close, "]")) = after(&tokens, open + 1)
                    && let Some((equals, "=")) = after(&tokens, close + 1)
                    && let Some(list) = (equals..tokens.len()).find(|&at| matches!(tokens[at].text.as_str(), "(" | ";")).filter(|&at| tokens[at].text == "(")
                {
                    let end = within(&tokens, list).unwrap_or(list);
                    let count = listed(&tokens[list + 1..end]);
                    out.push_str(&format!("[{count}]"));
                    at = close + 1;
                    continue;
                }
            }
            (Is::Mark, mark) => {
                depth += match mark {
                    "{" => 1,
                    "}" => -1,
                    _ => 0,
                };
                if depth < 0 {
                    return fail(format!("line {}: this }} closes nothing", line()));
                }
                let doubled = tokens.get(at + 1).is_some_and(|next| next.text == mark);
                if matches!(mark, "@" | "$" | "`" | "\\" | "\"" | "'") || matches!(mark, ":" | "[") && doubled {
                    return fail(format!("line {}: {mark} has no place in a shader", line()));
                }
                out.push_str(mark);
            }
            (_, text) => out.push_str(text),
        }
        at += 1;
    }
    if depth != 0 {
        return fail("the shader ends before its last } closes");
    }
    Ok(out)
}

/// Where a primitive's words have the numbers a program declares, after what every one is told.
pub const NUMBERS: usize = 29;

/// Functions every program may call, in GLSL too. One it has itself takes the place of ours.
pub const HELPERS: &str = include_str!("shaders/helpers.glsl");

/// What a function is known by: its name and the types it takes.
fn signature(tokens: &[Token], name: usize) -> Option<String> {
    let (open, _) = after(tokens, name + 1).filter(|(_, next)| *next == "(")?;
    let close = within(tokens, open)?;
    let types = tokens[open..close].iter().filter(|token| TYPES.contains(&token.text.as_str()));
    after(tokens, close + 1).filter(|(_, next)| *next == "{")?;
    Some(format!("{}({})", tokens[name].text, types.map(|token| token.text.as_str()).collect::<Vec<_>>().join(",")))
}

fn functions(source: &str) -> Vec<String> {
    let tokens = tokens(source);
    (0..tokens.len()).filter(|&at| tokens[at].is == Is::Word).filter_map(|at| signature(&tokens, at)).collect()
}

/// The helpers a program does not have itself.
pub fn helpers(source: &str) -> impl Iterator<Item = &'static str> {
    let own = functions(source);
    HELPERS.split("\n\n").filter(move |helper| functions(helper).first().is_none_or(|name| !own.contains(name)))
}

/// The helpers by their names, each before those that call it.
pub fn lent() -> impl Iterator<Item = (&'static str, &'static str)> {
    HELPERS.split("\n\n").filter_map(|helper| Some((helper.split_once('(')?.0.rsplit(' ').next()?, helper.trim())))
}

/// The helpers a program calls and does not have, and those that these call.
pub fn needed(source: &str) -> Vec<(&'static str, &'static str)> {
    let without: Vec<&str> = helpers(source).map(str::trim).collect();
    let mut calling = tokens(source);
    let mut made: Vec<_> = lent().filter(|(_, helper)| without.contains(helper)).collect();
    made.reverse();
    made.retain(|(name, helper)| {
        let called = calls(&calling, name);
        if called {
            calling.extend(tokens(helper));
        }
        called
    });
    made.reverse();
    made
}

/// The program as a Metal struct called `Program`: `load` gives it its numbers, `shade` is the
/// color of a place in the unit square. What it is told of the frame is set by whoever runs it.
pub fn program(source: &str) -> Result<String> {
    let body = metal(source)?;
    let mut made = String::from("struct Program {\nfloat time; float2 size; float4 corners; float2 mouse; float hover; float press; int count; float4 colors[8];\nfloat3 iResolution; float iTime; float4 iMouse; int iFrame; float iTimeDelta;\nPROGRAM_SEES\n");
    for helper in helpers(source) {
        made.push_str(&metal_of(helper)?);
        made.push('\n');
    }
    made.push_str("#line 1 \"shader\"\n");
    made.push_str(&body);
    made.push_str("\n#line 1 \"end\"\n");
    let shade = if is_toy(source) { "float4 made = float4(0.0); mainImage(made, float2(uv.x, 1.0 - uv.y) * size); return float4(made.rgb, 1.0);" } else { "return paint(uv);" };
    made.push_str(&format!("float4 shade(float2 uv) {{ {shade} }}\nvoid load(device const uint *words) {{\n"));
    for (at, (name, _)) in numbers(source)?.iter().enumerate() {
        made.push_str(&format!("{} = as_type<float>(words[{}]);\n", renamed(name), NUMBERS + at));
    }
    made.push_str("}\n};\n");
    // Its shorthands end with it.
    let tokens = tokens(source);
    let defined = tokens.iter().enumerate().filter(|(_, token)| token.is == Is::Hash && token.text.ends_with("define"));
    for name in defined.filter_map(|(at, _)| after(&tokens, at + 1)) {
        made.push_str(&format!("#undef {}\n", name.1));
    }
    Ok(made)
}

/// The errors of a compiler, by the lines of the program, for whoever wrote it.
pub fn complaint(told: &str) -> String {
    let lines = told.lines().filter_map(|line| line.trim().strip_prefix("shader:")).filter_map(|line| {
        let (line, rest) = line.split_once(':')?;
        let (_, message) = rest.split_once("error: ")?;
        Some(format!("line {line}: {message}"))
    });
    let mut made: Vec<String> = lines.collect();
    made.dedup();
    made.truncate(4);
    if made.is_empty() { told.lines().next().unwrap_or("it does not compile").to_owned() } else { made.join("\n    ") }
}

/// Whether the program is one of Shadertoy, whose pixels are counted from the bottom left.
pub fn is_toy(source: &str) -> bool {
    !calls(&tokens(source), "paint")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glsl_turns_into_metal_line_by_line() {
        let source = "#version 300 es\nprecision highp float;\nuniform float density = 3.0; // how many\nconst int N = 2;\nconst vec3 dots[] = vec3[](vec3(1), vec3(0.5, 1., 2.));\nvoid turn(inout vec2 p, in float by, out float half) { p.st *= by; half = by; }\n/* two\nlines */ vec4 paint(vec2 uv) { float[2] a = float[2](1.0, 2.0); return vec4(uv, a[1], 1); }";
        let made = metal(source).unwrap();
        let lines: Vec<&str> = made.lines().collect();
        assert_eq!(lines[2].trim(), "float density;");
        assert_eq!(lines[3], "enum : int { N = 2 };");
        assert_eq!(lines[4], "const vec3 dots[2] = {vec3(1), vec3(0.5, 1., 2.)};");
        assert_eq!(lines[5].replace("  ", " "), "void turn(thread vec2 & p, float by, thread float & half_) { p.xy *= by; half_ = by; }");
        assert!(lines[7].contains("float a[2] = {1.0, 2.0};"), "{}", lines[7]);
        assert_eq!(numbers(source).unwrap(), [("density".to_owned(), 3.0)]);
    }

    #[test]
    fn what_a_shader_may_not_do_is_told_by_its_line() {
        for (source, told) in [
            ("vec3 other() { return vec3(1); }", "vec4 paint(vec2 uv)"),
            ("\n#include <x>\nvec4 paint(vec2 uv) {}", "line 2: #include"),
            ("vec4 paint(vec2 uv) {} }\nstruct Other {", "closes nothing"),
            ("vec4 paint(vec2 uv) { return texture(iChannel0, uv); }", "content(uv)"),
            ("vec4 paint(vec2 uv) { float *p; }", "no pointers"),
            ("vec4 paint(vec2 uv) { metal::sin(1.0); }", "no place"),
            ("vec4 paint(vec2 uv) { ", "ends before"),
        ] {
            let error = metal(source).unwrap_err().to_string();
            assert!(error.contains(told), "{source}: {error}");
        }
        assert!(Shader::written("uniform vec2 a; vec4 paint(vec2 uv) { return vec4(a, 0, 1); }").unwrap_err().to_string().contains("one float"));
    }

    #[test]
    fn a_broken_program_is_an_error_and_never_a_panic() {
        let mut seed = 7_u32;
        let mut any = |below: usize| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as usize % below.max(1)
        };
        let bits = ["{", "}", "(", ")", "[", "]", ";", ",", "=", "#", "#define", "uniform", "float", "vec3", "void", "inout", "/*", "//", "\n", "é", "1e", ".", "mainImage", "paint"];
        for source in ours().filter_map(|(name, ..)| source(name)) {
            for _ in 0..150 {
                let mut broken: Vec<char> = source.chars().collect();
                for _ in 0..=any(4) {
                    let from = any(broken.len());
                    let to = (from + any(12)).min(broken.len());
                    broken.splice(from..to, bits[any(bits.len())].chars());
                }
                let broken: String = broken.into_iter().collect();
                if let (Ok(shader), Ok(_)) = (Shader::written(&broken), metal(&broken)) {
                    assert_eq!(Shader::saved(&shader.save(&broken)).unwrap(), shader);
                }
            }
        }
    }

    #[test]
    fn a_shader_is_kept_by_its_name_or_whole() {
        for (name, says, _) in ours() {
            let shader = Shader::written(&format!("{name} #FF0000 $a speed=2").replace("$a", "#00FF00")).unwrap();
            assert!(metal(&shader.source).is_ok() && !says.is_empty(), "{name}");
            assert_eq!(Shader::saved(&shader.save(&format!("{name} #FF0000 #00FF00 speed=2"))).unwrap(), shader);
        }
        let own = "uniform float much = 2.0;\nvec4 paint(vec2 uv) { return content(uv + sin(time) * much * hover); }";
        let shader = Shader::written(own).unwrap();
        assert_eq!(shader.uses, Uses { content: true, behind: false, time: true, pointer: true });
        assert_eq!(Shader::saved(&shader.save(own)).unwrap(), shader);
        let given = format!("{own} #FF0000 #00FF00 much=3 speed=2");
        let shader = Shader::written(&given).unwrap();
        assert_eq!((&*shader.source, shader.colors.len(), shader.values[0].1, shader.speed), (own, 2, 3.0, 2.0));
        assert_eq!(Shader::saved(&shader.save(&given)).unwrap(), shader);
        let error = |value: &str| Shader::written(value).unwrap_err().to_string();
        assert!(error("aurroa").contains("aurora") && error("aurora sped=2").contains("speed") && error("aurora red").contains("neither"));
        assert!(error("/nowhere/a.glsl").contains("no such file"));
    }
}
