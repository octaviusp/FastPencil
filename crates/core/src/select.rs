//! Naming a layer: ids, names, and slash paths, with the closest matches when nothing fits.

pub mod outline;

pub use open_pencil_fig::index::{RecordId, guid_string as id};

use crate::page::{Kind, Page};
use crate::{Error, Result};
pub use outline::Outline;

/// A `session:local` id as the number the file keys records by.
pub fn parse_id(query: &str) -> Option<u64> {
    let (session, local) = query.split_once(':')?;
    let number = |part: &str| part.bytes().all(|b| b.is_ascii_digit()).then(|| part.parse::<u32>().ok()).flatten();
    Some(u64::from(number(session)?) << 32 | u64::from(number(local)?))
}

/// The layer a path starts from when it starts with an id, and the rest: `1:32/Button/Label`.
pub fn split_id(query: &str) -> Option<(&str, &str)> {
    query.split_once('/').filter(|(head, rest)| parse_id(head).is_some() && !rest.is_empty())
}

/// The record a query's path starts from, or all of it: what tells which page to build.
pub fn holder(query: &str) -> &str {
    split_id(query).map_or(query, |(head, _)| head)
}

/// Whether `query` is the whole of `path` or its tail from a `/` on. Matching tails rather than
/// splitting segments keeps names that hold slashes, as `Button/Primary` does, addressable.
pub fn ends_path(path: &str, query: &str) -> bool {
    path.strip_suffix(query).is_some_and(|head| head.is_empty() || head.ends_with('/'))
}

/// Lower case without the accents of Latin scripts, so `navegacion` finds `Navegación`.
pub fn fold(text: &str) -> String {
    text.chars().flat_map(char::to_lowercase).map(plain).collect()
}

/// The ASCII letter an accented Latin letter is written over.
pub fn plain(letter: char) -> char {
    match letter {
        'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'ā' => 'a',
        'é' | 'è' | 'ê' | 'ë' | 'ē' | 'ę' => 'e',
        'í' | 'ì' | 'î' | 'ï' | 'ī' => 'i',
        'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' | 'ō' => 'o',
        'ú' | 'ù' | 'û' | 'ü' | 'ū' => 'u',
        'ñ' | 'ń' => 'n',
        'ç' | 'č' | 'ć' => 'c',
        'ý' | 'ÿ' => 'y',
        'š' | 'ś' => 's',
        'ž' | 'ź' | 'ż' => 'z',
        'ł' => 'l',
        other => other,
    }
}

fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut diagonal = std::mem::replace(&mut row[0], i + 1);
        for (j, &y) in b.iter().enumerate() {
            let cost = (diagonal + usize::from(x != y)).min(row[j] + 1).min(row[j + 1] + 1);
            diagonal = std::mem::replace(&mut row[j + 1], cost);
        }
    }
    row[b.len()]
}

/// The candidates nearest a mistyped word: those holding it first, then by edit distance.
pub fn closest<'a>(query: &str, candidates: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
    let query = fold(query);
    let limit = query.chars().count() / 2 + 1;
    let mut scored: Vec<(usize, &str)> = candidates
        .into_iter()
        .filter_map(|candidate| {
            let folded = fold(candidate);
            if !query.is_empty() && folded.contains(&query) {
                return Some((0, candidate));
            }
            let tail = folded.rsplit('/').next().unwrap_or_default();
            let score = distance(&query, &folded).min(distance(&query, tail));
            (score <= limit).then_some((score, candidate))
        })
        .collect();
    scored.sort_unstable();
    scored.dedup_by(|a, b| a.1 == b.1);
    scored.into_iter().take(3).map(|(_, candidate)| candidate).collect()
}

/// An error that says what was not found and what was probably meant.
pub fn unknown<'a>(what: &str, query: &str, candidates: impl IntoIterator<Item = &'a str>) -> Error {
    let candidates: Vec<&str> = candidates.into_iter().collect();
    let near = closest(query, candidates.iter().copied());
    let hint = match (near.is_empty(), candidates.len()) {
        (false, _) => format!("; did you mean \"{}\"?", near.join("\", \"")),
        // Few enough to choose from without another call.
        (true, 1..=8) => format!("; there is {}", candidates.join(", ")),
        _ => String::new(),
    };
    Error::Edit(format!("no {what} \"{query}\"{hint}"))
}

/// The error for a name several layers answer to, listing what would pick one.
pub fn ambiguous(query: &str, mut candidates: Vec<String>) -> Error {
    let total = candidates.len();
    candidates.truncate(12);
    let more = if total > 12 { format!("\n  … and {} more", total - 12) } else { String::new() };
    Error::Edit(format!("\"{query}\" names {total} layers; use an id or a longer path:\n  {}{more}", candidates.join("\n  ")))
}

type Hit = (usize, u32);

fn full_path(page: &Page, node: u32) -> String {
    format!("{}/{}", page.name, page.path(node))
}

fn matching(pages: &[Page], test: impl Fn(&Page, u32) -> bool) -> Vec<Hit> {
    let test = &test;
    pages.iter().enumerate().flat_map(|(at, page)| (0..page.nodes.len() as u32).filter(move |&n| test(page, n)).map(move |n| (at, n))).collect()
}

/// Narrows several matches as a person would mean them: layers of their own over those inside an
/// instance, then a component over the instances that share its name.
fn prefer(pages: &[Page], mut hits: Vec<Hit>) -> Vec<Hit> {
    let node = |&(page, at): &Hit| &pages[page].nodes[at as usize];
    if hits.iter().any(|hit| !node(hit).inside) {
        hits.retain(|hit| !node(hit).inside);
    }
    let definition = |hit: &Hit| matches!(node(hit).kind, Kind::Component | Kind::ComponentSet);
    if hits.iter().filter(|hit| definition(hit)).count() == 1 {
        hits.retain(definition);
    }
    hits
}

/// The one layer `query` names: an id, a name, or a slash path whose first segment may be the
/// page. Exact matches win over ones that differ in case or accents.
pub fn find(pages: &[Page], query: &str) -> Result<(usize, u32)> {
    find_in(pages, query, None)
}

/// As [`find`], among only the layers of one `area` when there is one: itself and those below it.
pub fn find_in(pages: &[Page], query: &str, area: Option<u64>) -> Result<(usize, u32)> {
    if let Some((head, rest)) = split_id(query) {
        let (at, from) = find_in(pages, head, area)?;
        return below(&pages[at], from, rest).map(|node| (at, node));
    }
    let within = |page: &Page, n: u32| area.is_none_or(|area| page.ancestry(n).iter().any(|&at| page.nodes[at as usize].guid == area));
    let matching = |pages: &[Page], test: &dyn Fn(&Page, u32) -> bool| matching(pages, |page, n| test(page, n) && within(page, n));
    let hits = match parse_id(query) {
        Some(guid) => {
            let mut hits = prefer(pages, matching(pages, &|page, n| page.nodes[n as usize].guid == guid));
            // Copies of one record share its id; the first is the record itself.
            hits.truncate(1);
            hits
        }
        None => {
            let named = |page: &Page, n: u32| page.nodes[n as usize].name == query;
            let pathed = |page: &Page, n: u32| query.contains('/') && ends_path(&full_path(page, n), query);
            let folded = fold(query);
            let loose = |page: &Page, n: u32| ends_path(&fold(&full_path(page, n)), &folded);
            let mut hits = matching(pages, &named);
            if hits.is_empty() {
                hits = matching(pages, &pathed);
            }
            if hits.is_empty() {
                hits = matching(pages, &loose);
            }
            prefer(pages, hits)
        }
    };
    match hits[..] {
        [hit] => Ok(hit),
        [] => Err(unknown("layer", query, matching(pages, &|_, _| true).iter().map(|&(page, n)| pages[page].nodes[n as usize].name.as_str()))),
        _ => {
            let line = |&(page, at): &Hit| format!("{}  {}", pages[page].address(at), full_path(&pages[page], at));
            Err(ambiguous(query, hits.iter().map(line).collect()))
        }
    }
}

/// The one layer under `from` that `rest` names: ids to go through, then a name or a path.
fn below(page: &Page, from: u32, rest: &str) -> Result<u32> {
    let under = from + 1..page.nodes[from as usize].end;
    let (head, deeper) = split_id(rest).map_or((rest, None), |(head, deeper)| (head, Some(deeper)));
    let hits: Vec<u32> = if let Some(guid) = parse_id(head) {
        under.clone().find(|&n| page.nodes[n as usize].guid == guid).into_iter().collect()
    } else {
        let skipped = page.path(from).len() + 1;
        let path = |n: u32| page.path(n)[skipped..].to_owned();
        let folded = fold(rest);
        // The whole way from there first, then any layer below by the end of its path.
        let tests: [&dyn Fn(u32) -> bool; 3] = [&|n| path(n) == rest, &|n| ends_path(&path(n), rest), &|n| ends_path(&fold(&path(n)), &folded)];
        tests.iter().map(|test| under.clone().filter(|&n| test(n)).collect::<Vec<_>>()).find(|hits| !hits.is_empty()).unwrap_or_default()
    };
    match (&hits[..], deeper) {
        (&[hit], Some(deeper)) => below(page, hit, deeper),
        (&[hit], None) => Ok(hit),
        ([], _) => Err(unknown(&format!("layer in {}", page.address(from)), rest, under.map(|n| page.nodes[n as usize].name.as_str()))),
        _ => Err(ambiguous(rest, hits.iter().map(|&n| format!("{}  {}", page.address(n), full_path(page, n))).collect())),
    }
}

/// How well a query names a layer: by its name, by the end of its path, or by either in another
/// case. Exact comes first, and the path is only asked for when it could decide.
pub fn rank(query: &str, folded: &str, name: &str, path: impl FnOnce() -> String) -> Option<usize> {
    if name == query {
        return Some(0);
    }
    // A path can only match a layer whose name it ends with.
    if !folded.ends_with(&fold(name)) {
        return None;
    }
    let path = path();
    if query.contains('/') && ends_path(&path, query) {
        return Some(1);
    }
    ends_path(&fold(&path), folded).then_some(2)
}

/// The records `query` could name, found without building any page: how a command learns which
/// page to build. Layers that exist only inside instances are not records.
pub fn records(outline: &Outline, query: &str) -> Vec<RecordId> {
    ranked(outline, query).into_iter().find(|list| !list.is_empty()).unwrap_or_default()
}

/// As [`records`], with all that match apart by [`rank`].
pub fn ranked(outline: &Outline, query: &str) -> [Vec<RecordId>; 3] {
    let index = &outline.file.doc.index;
    let mut ranks = [Vec::new(), Vec::new(), Vec::new()];
    if let Some(guid) = parse_id(query) {
        ranks[0].extend(index.find(guid));
        return ranks;
    }
    let folded = fold(query);
    for (_, page, page_name) in outline.pages() {
        outline.walk(page, &mut |record, _| {
            let path = || format!("{page_name}/{}", outline.path(record));
            if let Some(rank) = rank(query, &folded, outline.facts(record).name, path) {
                ranks[rank].push(record);
            }
        });
    }
    ranks
}

#[cfg(test)]
mod tests;
