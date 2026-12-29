//! `show`: one layer, found across the files, drawn and described.

use std::path::{Path, PathBuf};

use fastpencil_core::lint::Problem;
use fastpencil_core::page::{self, Page};
use fastpencil_core::select::{self, Outline};
use fastpencil_core::{FigFile, ascii};

use crate::args::Args;
use fastpencil_core::json::Json;
use crate::load;
use crate::ui::{Ui, clip, table};

/// The layer a query names in one file, with the page that holds it.
pub struct Found {
    pub page: Page,
    pub node: u32,
}

/// Builds only the pages that can hold `query`, and every page when it names a layer that
/// exists only inside instances.
pub fn locate(file: &FigFile, query: &str) -> fastpencil_core::Result<Option<Found>> {
    let outline = Outline::new(file);
    let mut wanted: Vec<usize> = select::records(&outline, select::holder(query)).into_iter().filter_map(|record| outline.page_of(record)).collect();
    wanted.sort_unstable();
    wanted.dedup();
    if wanted.is_empty() {
        wanted = outline.pages().map(|(at, ..)| at).collect();
    }
    let variables = page::variables(file);
    let mut pages = wanted.into_iter().map(|at| page::build(file, &variables, at)).collect::<fastpencil_core::Result<Vec<_>>>()?;
    match select::find(&pages, query) {
        Ok((at, node)) => Ok(Some(Found { page: pages.swap_remove(at), node })),
        // Not being in this file is no error until no file has it.
        Err(fastpencil_core::Error::Edit(message)) if message.starts_with("no layer") => Ok(None),
        Err(error) => Err(error),
    }
}

pub fn not_found(paths: &[PathBuf], query: &str) -> String {
    let names = load::each(paths, |file| {
        let outline = Outline::new(file);
        let mut names = Vec::new();
        for (_, page, _) in outline.pages() {
            outline.walk(page, &mut |record, _| names.push(outline.facts(record).name.to_owned()));
        }
        Ok(names)
    });
    let names = names.unwrap_or_default();
    select::unknown("layer", query, names.iter().flatten().map(String::as_str)).to_string()
}

/// The one file and layer `query` names across `paths`.
pub fn one<'a>(paths: &'a [PathBuf], query: &str) -> Result<(&'a Path, Found), String> {
    // A page's `Rc` names keep it on its thread, so files are searched in turn and only the
    // search for which of them hold the query runs in parallel.
    let holding: Vec<bool> = if paths.len() == 1 {
        vec![true]
    } else {
        load::each(paths, |file| Ok(!select::records(&Outline::new(file), select::holder(query)).is_empty()))?
    };
    let mut hits = Vec::new();
    for (path, holds) in paths.iter().zip(&holding) {
        if !holds && holding.iter().any(|&h| h) {
            continue;
        }
        let file = FigFile::open(path).map_err(|error| load::describe(path, error))?;
        let found = locate(&file, query).map_err(|error| load::describe(path, error))?;
        std::mem::forget(file);
        hits.extend(found.map(|found| (path.as_path(), found)));
    }
    if hits.len() > 1 {
        let line = |(path, found): &(&Path, Found)| format!("{}  {}  in {}", found.page.address(found.node), found.page.path(found.node), load::name(path));
        return Err(select::ambiguous(query, hits.iter().map(line).collect()).to_string());
    }
    hits.pop().ok_or_else(|| not_found(paths, query))
}

pub fn show(args: &Args, paths: &[PathBuf], ui: Ui, out: &mut String) -> Result<(), String> {
    let query = args.rest.first().ok_or("show what? `fastpencil show <node>`")?;
    let (path, Found { page, node }) = one(paths, query)?;
    let layer = &page.nodes[node as usize];
    let properties = ascii::properties(layer);
    let children: Vec<u32> = page.children(node).collect();
    if args.json {
        let child = |&at: &u32| {
            let child = &page.nodes[at as usize];
            let fields = vec![("id", Json::text(page.address(at))), ("type", Json::text(child.kind.label())), ("name", Json::text(&child.name)), ("hidden", Json::Bool(!child.visible))];
            Json::Object(fields)
        };
        let fields = vec![
            ("file", Json::text(path.display().to_string())),
            ("id", Json::text(page.address(node))),
            ("type", Json::text(layer.kind.label())),
            ("name", Json::text(&layer.name)),
            ("path", Json::text(format!("{}/{}", page.name, page.path(node)))),
            ("properties", Json::Object(properties.into_iter().map(|(name, value)| (name, Json::Text(value))).collect())),
            ("children", Json::list(&children, child)),
            ("wireframe", Json::text(ascii::wireframe(&page, node, ui.width))),
        ];
        Json::Object(fields).write(out);
        out.push('\n');
        return Ok(());
    }
    out.push_str(&format!("{}  {}  {}\n", ui.bold(&layer.name), layer.kind.label(), ui.dim(&page.address(node))));
    out.push_str(&ui.dim(&format!("{}  {}/{}\n", load::name(path), page.name, page.path(node))));
    out.push_str(&ascii::wireframe(&page, node, ui.width));
    let width = properties.iter().map(|(name, _)| name.len()).max().unwrap_or(0);
    for (name, value) in &properties {
        // A program goes by its first line, which has its name, colors and numbers.
        let whole = value.split_once('\n').map(|(head, program)| format!("{}  ({} lines of GLSL, whole with --json)", head.trim(), program.lines().count()));
        let value = whole.as_ref().unwrap_or(value);
        out.push_str(&format!("  {name:width$}  {}\n", clip(value, ui.width.saturating_sub(width + 4).max(40))));
    }
    if !children.is_empty() {
        out.push_str(&ui.bold("layers"));
        out.push('\n');
        let rows: Vec<Vec<String>> = children
            .iter()
            .take(40)
            .map(|&at| {
                let child = &page.nodes[at as usize];
                let size = crate::look::size((child.w, child.h));
                vec![clip(&child.name, 44), child.kind.label().to_owned(), size, format!("{}{}", page.address(at), if child.visible { "" } else { "  (hidden)" })]
            })
            .collect();
        table(out, "  ", &rows, ui);
        if children.len() > 40 {
            out.push_str(&format!("  … and {} more: fastpencil tree {} -d 1\n", children.len() - 40, page.address(node)));
        }
    }
    Ok(())
}

/// What is wrong in each file, or in one layer or page of them.
pub fn lint(args: &Args, paths: &[PathBuf], ui: Ui, out: &mut String) -> Result<(), String> {
    let query = args.rest.first();
    let found: Vec<(&Path, Vec<Problem>)> = match query {
        None => paths.iter().map(PathBuf::as_path).zip(load::each(paths, |file| problems(file, None))?).collect(),
        Some(query) => {
            // A page goes by its name too, as in the ops of an edit.
            let named = load::each(paths, |file| {
                let outline = Outline::new(file);
                let page = outline.pages().find(|&(_, record, name)| name == query || outline.layer(record).id() == *query).map(|(at, ..)| at);
                page.map(|at| problems(file, Some(at))).transpose()
            })?;
            let mut pages: Vec<(&Path, Vec<Problem>)> = paths.iter().zip(named).filter_map(|(path, found)| Some((path.as_path(), found?))).collect();
            if pages.is_empty() {
                let (path, Found { page, node }) = one(paths, query)?;
                let file = FigFile::open(path).map_err(|error| load::describe(path, error))?;
                pages.push((path, fastpencil_core::lint::page(&page, Some(node), &page::variables(&file))));
            }
            pages
        }
    };
    if args.json {
        let rows: Vec<(&Path, &Problem)> = found.iter().flat_map(|(path, list)| list.iter().map(move |problem| (*path, problem))).collect();
        let row = |(path, problem): &(&Path, &Problem)| {
            Json::Object(vec![("file", Json::text(path.display().to_string())), ("id", Json::text(&problem.id)), ("what", Json::text(problem.what)), ("says", Json::text(&problem.says))])
        };
        Json::list(&rows, row).write(out);
        out.push('\n');
        return Ok(());
    }
    for (path, list) in &found {
        let count = match list.len() {
            0 => "nothing to fix".into(),
            1 => "1 thing to fix".into(),
            count => format!("{count} things to fix"),
        };
        out.push_str(&format!("{}  {count}\n", ui.bold(&load::name(path))));
        told(list, 40, out);
    }
    Ok(())
}

/// The first of some problems, a line each.
pub fn told(list: &[Problem], most: usize, out: &mut String) {
    list.iter().take(most).for_each(|problem| out.push_str(&format!("  {}\n", problem.says)));
    if list.len() > most {
        out.push_str(&format!("  … and {} more: fix these, then `fastpencil lint` again\n", list.len() - most));
    }
}

/// The problems of one page, or of all.
fn problems(file: &FigFile, only: Option<usize>) -> fastpencil_core::Result<Vec<Problem>> {
    let variables = page::variables(file);
    let mut found = Vec::new();
    for (at, ..) in Outline::new(file).pages().filter(|(at, ..)| only.is_none_or(|only| only == *at)) {
        found.extend(fastpencil_core::lint::page(&page::build(file, &variables, at)?, None, &variables));
    }
    Ok(found)
}
