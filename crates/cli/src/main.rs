//! FastPencil's command line. Results are written once, whole, and the process ends without
//! freeing what the system takes back anyway.

mod args;
mod clash;
mod cloud;
mod load;
mod look;
mod make;
mod marked;
mod online;
mod see;
mod sync;
mod team;
mod ui;

use std::io::Write as _;

use args::{Args, Command};
use fastpencil_core::json::Json;
use fastpencil_core::workspace;

fn workspaces(args: &Args, out: &mut String) -> Result<(), String> {
    match args.rest.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => {
            let all = workspace::list()?;
            if args.json {
                let each = |w: &workspace::Workspace| Json::Object(vec![("name", Json::text(&w.name)), ("dir", Json::text(w.dir.display().to_string()))]);
                Json::list(&all, each).write(out);
                out.push('\n');
            } else if all.is_empty() {
                out.push_str("no workspaces: fastpencil ws new <name> [dir]\n");
            } else {
                let rows: Vec<Vec<String>> = all
                    .iter()
                    .map(|w| vec![w.name.clone(), format!("{} files", workspace::figs(&w.dir).len()), w.dir.display().to_string()])
                    .collect();
                ui::table(out, "", &rows, ui::Ui::new());
            }
            Ok(())
        }
        ["new", name] | ["new", name, _] => {
            let (made, files) = workspace::create(name, args.rest.get(2).map(String::as_str), args.from.as_deref())?;
            if let Some(first) = files.first() {
                args.tell(fastpencil_core::live::State::Designing, first, None, Vec::new());
            }
            out.push_str(&format!("{}  {}\n", made.name, made.dir.display()));
            if made.dir.join(fastpencil_core::project::NOTES).exists() {
                out.push_str("  AGENTS.md is what your agents learn of this project: say in it what the design is for\n");
            }
            files.iter().for_each(|file| out.push_str(&format!("  fastpencil -w {} -f {}\n", made.name, file.file_stem().unwrap_or_default().to_string_lossy())));
            Ok(())
        }
        ["add", ref named @ ..] if named.len() < 3 => {
            // `ws add` alone keeps the current folder under its own name.
            let dir = named.get(1).copied().unwrap_or(".");
            let own = std::fs::canonicalize(dir).ok().and_then(|dir| Some(dir.file_name()?.to_string_lossy().into_owned()));
            let name = named.first().map(|name| (*name).to_owned()).or(own).ok_or("name the workspace: fastpencil ws add <name> <dir>")?;
            let added = workspace::add(&name, dir)?;
            out.push_str(&format!("{}  {} files  {}\n", added.name, workspace::figs(&added.dir).len(), added.dir.display()));
            Ok(())
        }
        ["rm", name] => {
            workspace::remove(name)?;
            out.push_str(&format!("forgot {name}; its files stay\n"));
            Ok(())
        }
        _ => Err("usage: fastpencil ws [new <name> [dir] | add [name] [dir] | rm <name>]".into()),
    }
}

fn run(args: &Args, out: &mut String) -> Result<(), String> {
    let files = || workspace::files(&args.files, &args.workspaces).inspect(|files| load::tell_apart(files));
    let ui = ui::Ui::new();
    if args.highlight {
        return marked::run(args, ui, out);
    }
    match args.command {
        Command::Highlighted => marked::highlighted(args, ui, out),
        Command::Help => {
            out.push_str(include_str!("help.txt"));
            Ok(())
        }
        Command::Version => {
            out.push_str(concat!("fastpencil ", env!("CARGO_PKG_VERSION"), "\n"));
            Ok(())
        }
        Command::Components => look::components(args, &files()?, ui, out),
        Command::Pages => look::pages(args, &files()?, ui, out),
        Command::Tree => look::tree(args, &files()?, ui, out),
        Command::Find => look::find(args, &files()?, ui, out),
        Command::Show => see::show(args, &files()?, ui, out),
        Command::Tokens => look::tokens_list(args, &files()?, ui, out),
        Command::Variants => look::variants(args, &files()?, ui, out),
        Command::Export => make::export(args, &files()?, out),
        Command::Shot => make::shot(args, &files()?, out),
        Command::Edit => make::edit(args, &files()?, &Vec::new(), out),
        Command::Workspaces => workspaces(args, out),
        Command::Team => team::team(args, &files()?, out),
        Command::Brief => team::brief(args, &files()?, out),
        Command::Done => team::done(args, &files()?, out),
        Command::Fonts => look::fonts(args, out),
        Command::Shaders => make::shaders(args, ui, out),
        Command::Lint => see::lint(args, &files()?, ui, out),
        Command::New => make::new(args, out),
        Command::Open => make::open(args),
        Command::Setup => sync::setup(args, out),
        Command::Sync => sync::sync(args, out),
        Command::Login => online::login(args, out),
        Command::Logout => online::logout(args, out),
        Command::Push => online::push_all(args, out),
        Command::Pull => online::pull(args, out),
        Command::Live => online::live(args, &files()?, out),
        Command::Follow => online::follow(&files()?),
        Command::Share => online::share(args, &files()?, out),
        Command::Online => online::list(args, ui, out),
        Command::Keys => online::keys(args, ui, out),
    }
}

fn main() {
    // Whoever called reads one line on what to do, not a trace of ours. A design is replaced whole
    // or not at all, so it is sound whatever happens here.
    std::panic::set_hook(Box::new(|broke| {
        let at = broke.location().map(|at| format!(" ({}:{})", at.file(), at.line())).unwrap_or_default();
        eprintln!("fastpencil: this is a fault of FastPencil{at}, not of what you asked. The file is whole: look at it with tree, then send the ops in smaller groups");
    }));
    let mut out = String::new();
    let result = args::parse(std::env::args().skip(1)).and_then(|args| run(&args, &mut out));
    // A reader that stops early, as `head` does, is not an error.
    let mut stdout = std::io::stdout().lock();
    let _ = stdout.write_all(out.as_bytes()).and_then(|()| stdout.flush());
    if let Err(message) = result {
        eprintln!("fastpencil: {message}");
        std::process::exit(1);
    }
    std::process::exit(0);
}
