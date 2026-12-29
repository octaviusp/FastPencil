//! What was probably meant by a word this language does not have. Agents come with the words of
//! CSS, Figma and other tools: the reply says ours, so the next try is right.

use crate::select;
use crate::Error;

const KEYS: &str = "x y w h fill src fit stroke strokeWidth radius opacity visible clip shadow blur backdrop blend shader hover press enter loop name text font fontSize fontWeight lineHeight letterSpacing textAlign layout gap padding align justify mode";

/// Other names for our keys, without case, dashes or underscores.
const KEY: [(&str, &str); 31] = [
    ("fill", "color background backgroundcolor bg bgcolor textcolor fills foreground"),
    ("fontSize", "size textsize"),
    ("w", "width"),
    ("h", "height"),
    ("x", "left posx"),
    ("y", "top posy"),
    ("radius", "borderradius cornerradius rounded corner corners"),
    ("stroke", "border bordercolor strokecolor outline outlinecolor"),
    ("strokeWidth", "borderwidth strokeweight outlinewidth"),
    ("fontWeight", "weight bold"),
    ("font", "fontfamily family typeface"),
    ("lineHeight", "leading"),
    ("letterSpacing", "tracking"),
    ("layout", "direction flexdirection flex display autolayout layoutmode"),
    ("gap", "spacing itemspacing rowgap columngap"),
    ("align", "alignitems counteralign crossalign"),
    ("justify", "justifycontent primaryalign mainalign"),
    ("shadow", "boxshadow dropshadow effect effects elevation"),
    ("text", "content characters label value chars"),
    ("visible", "hidden visibility show"),
    ("clip", "overflow clipscontent clipcontent"),
    ("mode", "theme variablemode"),
    ("blur", "filter layerblur"),
    ("backdrop", "backdropfilter backdropblur backgroundblur glass"),
    ("blend", "blendmode mixblendmode"),
    ("hover", "onhover whilehover"),
    ("press", "active pressed tap whiletap click"),
    ("enter", "initial appear entrance animatein"),
    ("loop", "animate animation keyframes infinite"),
    ("shader", "glsl program"),
    ("name", "title id"),
];

const VERB: [(&str, &str); 10] = [
    ("set", "update change edit modify style"),
    ("new", "add create make insert frame rect ellipse text page"),
    ("use", "instance place instantiate"),
    ("mv", "move reparent reorder"),
    ("dup", "copy duplicate clone cp"),
    ("vary", "variant variants variation alternative version option"),
    ("pick", "switch choose select"),
    ("component", "componentize"),
    ("token", "variable var tokens"),
    ("rm", "delete remove del"),
];

const SHAPE: [(&str, &str); 5] = [
    ("image", "img picture photo video gif movie media"),
    ("frame", "div box group section container view stack card row column autolayout"),
    ("rect", "rectangle square line divider"),
    ("ellipse", "circle oval"),
    ("text", "label span p heading paragraph"),
];

fn plain(word: &str) -> String {
    word.chars().filter(|c| !matches!(c, '-' | '_')).flat_map(char::to_lowercase).collect()
}

fn ours(table: &[(&'static str, &str)], word: &str) -> Option<&'static str> {
    let word = plain(word);
    table.iter().find(|(own, others)| plain(own) == word || others.split(' ').any(|other| other == word)).map(|(own, _)| *own)
}

pub(super) fn is_key(word: &str) -> bool {
    KEYS.split(' ').any(|key| key == word)
}

/// The error for a key there is not.
pub(super) fn key(word: &str) -> Error {
    let told = match plain(word).as_str() {
        side if side.starts_with("padding") => "padding takes all sides: padding=16, \"8 16\" (vertical, horizontal) or \"8 16 8 16\" (top right bottom left)".into(),
        side if side.starts_with("margin") => "there are no margins: use the parent's gap and padding".into(),
        "minwidth" | "maxwidth" | "minheight" | "maxheight" => "sizes have no limits: w and h take a number, hug or fill".into(),
        "zindex" | "order" => "order is that of the layers: mv <node> in <parent> at=0 puts it first, below the rest".into(),
        "image" | "backgroundimage" | "url" | "href" | "path" | "file" => "a picture or a video is src=\"/path/photo.png\", or an https address".into(),
        "icon" => "there are no icons to name: give a picture with src=".into(),
        "objectfit" | "scalemode" => "it is fit here: cover, contain, stretch or tile".into(),
        "rotation" | "rotate" | "transform" | "scale" => "layers are drawn straight; what turns or grows does so in hover, press, enter or loop, as loop=\"rotate=360 8s linear\"".into(),
        "transition" | "duration" | "easing" => "the time and the curve go with what moves: hover=\"y=-4 200ms spring\"".into(),
        "gradient" => "a gradient is a fill: fill=\"linear 135 #4F46E5 #EC4899\"".into(),
        "" => "a key comes before the =, with no space between: gap=8".into(),
        _ => match ours(&KEY, word) {
            Some(own) => format!("it is {own} here"),
            None => return select::unknown("key", word, KEYS.split(' ')),
        },
    };
    Error::Edit(format!("no key \"{word}\": {told}"))
}

/// The error for an op there is not.
pub(super) fn verb(word: &str) -> Error {
    match ours(&VERB, word) {
        Some("new") => Error::Edit(format!("no op \"{word}\": write new <frame|rect|ellipse|text|image> \"<name>\" in <node> key=value ...")),
        Some(own) => Error::Edit(format!("no op \"{word}\": it is {own} here")),
        None if plain(word) == "undo" => Error::Edit("there is no undo: set back what changed, or take the copy you made of the file".into()),
        None => select::unknown("op", word, super::VERBS),
    }
}

/// The error for a shape there is not.
pub(super) fn shape(word: &str) -> Error {
    match ours(&SHAPE, word) {
        Some(own) => Error::Edit(format!("no shape \"{word}\": it is {own} here")),
        None if matches!(plain(word).as_str(), "icon" | "vector" | "svg" | "path") => {
            Error::Edit(format!("no shape \"{word}\": vectors are not made here; there is frame, rect, ellipse, text, image, page"))
        }
        None if matches!(plain(word).as_str(), "component" | "button") => Error::Edit(format!("no shape \"{word}\": make a frame, then component \"<name>\"; copies of it are placed with use")),
        None => select::unknown("shape", word, ["frame", "rect", "ellipse", "text", "image", "page"]),
    }
}

/// What to write in place of a value of other tools, for a key that has a few of its own.
pub(super) fn choice(key: &str, value: &str, own: &[&str]) -> Error {
    let meant = match (key, plain(value).as_str()) {
        ("layout", "horizontal" | "flex" | "h") => Some("row"),
        ("layout", "vertical" | "col" | "stack" | "v") => Some("column"),
        ("layout", "absolute" | "free") => Some("none"),
        ("layout", "grid") => return Error::Edit("no layout \"grid\": make a column of rows, each a frame with layout=row and w=fill".into()),
        ("align" | "justify", "flexstart" | "left" | "top" | "min") => Some("start"),
        ("align" | "justify", "flexend" | "right" | "bottom" | "max") => Some("end"),
        ("align" | "justify", "middle") | ("textAlign", "middle") => Some("center"),
        ("justify", "spacebetween" | "spacearound" | "spaceevenly" | "stretch") => Some("between"),
        ("align", "stretch") => return Error::Edit("no align \"stretch\": give the layers in it w=fill, or h=fill in a row".into()),
        ("textAlign", "start") => Some("left"),
        ("textAlign", "end") => Some("right"),
        _ => None,
    };
    match meant.filter(|meant| own.contains(meant)) {
        Some(meant) => Error::Edit(format!("no {key} \"{value}\": it is {meant} here")),
        None => select::unknown(key, value, own.iter().copied()),
    }
}

/// Why a value is no number, and what to write.
pub(super) fn number(key: &str, value: &str) -> Error {
    let side = matches!(key, "w" | "h");
    let told = match value {
        _ if value.ends_with(',') => ": no comma goes between keys".to_owned(),
        _ if side && (value == "100%" || matches!(value, "full" | "stretch" | "100vw" | "100vh")) => format!(": write {key}=fill, for the room its parent has"),
        _ if side && matches!(value, "auto" | "fit" | "fit-content" | "content") => format!(": write {key}=hug, for the size of what is in it"),
        _ if value.ends_with("rem") || value.ends_with("em") || value.ends_with('%') || value.ends_with("vw") || value.ends_with("vh") => ": write pixels, as 16".to_owned(),
        _ if side => ": write a number, hug or fill".to_owned(),
        _ => String::new(),
    };
    Error::Edit(format!("{key}={value} is not a number{told}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_our_word_for_that_of_other_tools() {
        for (word, own) in [("color", "fill"), ("background-color", "fill"), ("border_radius", "radius"), ("size", "fontSize"), ("font-size", "fontSize"), ("Width", "w"), ("justifyContent", "justify")] {
            assert_eq!(key(word).to_string(), format!("no key \"{word}\": it is {own} here"));
        }
        assert!(key("gpa").to_string().contains("did you mean \"gap\""));
        assert!(key("paddingLeft").to_string().contains("top right bottom left"));
        assert!(verb("delete").to_string().ends_with("it is rm here") && verb("sett").to_string().contains("\"set\""));
        assert!(shape("div").to_string().ends_with("it is frame here") && shape("video").to_string().ends_with("it is image here"));
        assert!(choice("layout", "horizontal", &["row", "column", "none"]).to_string().ends_with("it is row here"));
        assert!(choice("textAlign", "justify", &["left", "center", "right"]).to_string().contains("there is left, center, right"));
        assert!(number("w", "100%").to_string().contains("w=fill") && number("gap", "4,").to_string().contains("no comma"));
        // Nothing here may say a word that is ours already.
        for (own, others) in KEY {
            assert!(is_key(own) && !others.split(' ').any(is_key), "{own}");
        }
    }
}
