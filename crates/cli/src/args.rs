//! The command line, parsed by hand: flags may come before or after their command.

use std::path::PathBuf;

use fastpencil_core::live::{Event, State};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    #[default]
    Help,
    Components,
    Pages,
    Tree,
    Find,
    Show,
    Tokens,
    Export,
    Edit,
    Shot,
    Workspaces,
    Open,
    New,
    Team,
    Brief,
    Done,
    Fonts,
    Version,
}

#[derive(Debug, Default, PartialEq)]
pub struct Args {
    pub command: Command,
    pub rest: Vec<String>,
    /// Each `-w` and `-f`, in order: a command runs on all of them at once.
    pub workspaces: Vec<String>,
    pub files: Vec<PathBuf>,
    pub from: Option<PathBuf>,
    pub json: bool,
    pub css: bool,
    pub all: bool,
    pub depth: Option<usize>,
    pub kind: Option<String>,
    pub to: Option<String>,
    pub out: Option<PathBuf>,
    pub scale: Option<f32>,
    /// The color a picture is drawn on, as `#RRGGBB`.
    pub bg: Option<String>,
    pub area: Option<String>,
    /// What the agent goes by in the viewer.
    pub who: Option<String>,
}

fn command(word: &str) -> Option<Command> {
    Some(match word {
        "c" | "components" => Command::Components,
        "p" | "pages" => Command::Pages,
        "t" | "tree" => Command::Tree,
        "f" | "find" => Command::Find,
        "s" | "show" => Command::Show,
        "k" | "tokens" => Command::Tokens,
        "x" | "export" | "code" => Command::Export,
        "e" | "edit" => Command::Edit,
        "i" | "shot" => Command::Shot,
        "w" | "ws" => Command::Workspaces,
        "n" | "new" => Command::New,
        "o" | "open" => Command::Open,
        "m" | "team" => Command::Team,
        "b" | "brief" => Command::Brief,
        "d" | "done" => Command::Done,
        "y" | "fonts" => Command::Fonts,
        "help" => Command::Help,
        "version" => Command::Version,
        _ => return None,
    })
}

pub fn parse(words: impl IntoIterator<Item = String>) -> Result<Args, String> {
    let mut args = Args::default();
    let mut chosen = false;
    let mut words = words.into_iter();
    while let Some(word) = words.next() {
        let mut value = |flag: &str| words.next().ok_or(format!("{flag} needs a value"));
        match word.as_str() {
            "-w" | "--workspace" => args.workspaces.push(value("-w")?),
            "-f" | "--file" => args.files.push(value("-f")?.into()),
            "-d" | "--depth" => args.depth = Some(value("-d")?.parse().map_err(|_| "-d takes a whole number")?),
            "--from" => args.from = Some(value("--from")?.into()),
            "--in" => args.area = Some(value("--in")?),
            "--as" => args.who = Some(value("--as")?),
            "--type" => args.kind = Some(value("--type")?),
            "--to" => args.to = Some(value("--to")?),
            "-o" | "--out" => args.out = Some(value("-o")?.into()),
            "--scale" => args.scale = Some(value("--scale")?.parse().ok().filter(|s: &f32| *s > 0.0 && *s <= 16.0).ok_or("--scale takes a number up to 16")?),
            "--bg" => {
                let color = value("--bg")?;
                let digits = color.trim_start_matches('#');
                if !matches!(digits.len(), 3 | 6) || fastpencil_core::edit::hex(digits).is_none() {
                    return Err(format!("--bg takes a color as '#FFFFFF', not \"{color}\""));
                }
                args.bg = Some(format!("#{digits}"));
            }
            "--json" => args.json = true,
            "--css" => args.css = true,
            "--all" => args.all = true,
            "-h" | "--help" => return Ok(Args::default()),
            "-V" | "--version" => return Ok(Args { command: Command::Version, ..Args::default() }),
            // `--components`, `--pages`, and the other commands work as flags too.
            flag if !chosen && flag.strip_prefix("--").is_some_and(|name| command(name).is_some()) => {
                args.command = command(&flag[2..]).unwrap_or_default();
                chosen = true;
            }
            // A lone `-` is `edit` reading standard input.
            flag if flag.len() > 1 && flag.starts_with('-') && args.command != Command::Edit => {
                return Err(format!("unknown flag {flag}; run `fastpencil help`"));
            }
            _ if !chosen => {
                args.command = command(&word).ok_or(format!("unknown command \"{word}\"; run `fastpencil help`"))?;
                chosen = true;
            }
            _ => args.rest.push(word),
        }
    }
    if args.bg.is_some() && !(args.command == Command::Shot || args.command == Command::Edit && args.out.is_some()) {
        return Err("--bg goes with shot, and with edit -o".into());
    }
    match args.command {
        Command::Edit | Command::Team => {}
        // An agent looks at its own area unless it names something else.
        Command::Tree | Command::Show | Command::Shot | Command::Brief | Command::Done if args.rest.is_empty() => args.rest.extend(args.area.take()),
        Command::Tree | Command::Show | Command::Shot | Command::Brief | Command::Done => args.area = None,
        _ if args.area.is_some() => return Err("--in goes with edit, team, tree, show, shot, brief and done".into()),
        _ => {}
    }
    Ok(args)
}

impl Args {
    /// Tells a viewer that this agent was at a design, and which layers it touched.
    pub fn tell(&self, state: State, file: &std::path::Path, area: Option<&str>, layers: Vec<String>) {
        let file = file.canonicalize().unwrap_or_else(|_| file.to_owned());
        let named = || std::env::var("FASTPENCIL_AS").ok();
        let said = |name: &String| !name.trim().is_empty();
        let who = self.who.clone().filter(said).or_else(|| named().filter(said)).unwrap_or_else(|| fastpencil_core::live::host().to_owned());
        Event::new(state, file, who, area.map(str::to_owned), layers).tell();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(line: &str) -> Result<Args, String> {
        parse(line.split_whitespace().map(str::to_owned))
    }

    #[test]
    fn reads_flags_on_either_side_of_the_command() {
        let args = parsed("-w acme c button --json -w shop").unwrap();
        assert_eq!((args.command, args.workspaces, args.rest, args.json), (Command::Components, vec!["acme".into(), "shop".into()], vec!["button".into()], true));
        let args = parsed("tree 1:2 -d 3").unwrap();
        assert_eq!((args.command, args.depth, args.rest), (Command::Tree, Some(3), vec!["1:2".into()]));
    }

    #[test]
    fn takes_commands_written_as_flags() {
        let args = parsed("-w acme --components button").unwrap();
        assert_eq!((args.command, args.rest), (Command::Components, vec!["button".into()]));
        assert!(parsed("--tokens --css").unwrap().css);
    }

    #[test]
    fn a_picture_can_be_given_a_color_to_be_drawn_on() {
        assert_eq!(parsed("shot Kit -o a.png --bg #FFFFFF").unwrap().bg.as_deref(), Some("#FFFFFF"));
        // A shell takes a bare # for a comment, so it may be left out.
        assert_eq!(parsed("--bg fff edit x -o a.png").unwrap().bg.as_deref(), Some("#fff"));
        for (line, says) in [("shot Kit --bg white", "#FFFFFF"), ("shot Kit --bg #FFFFFF80", "#FFFFFF"), ("shot Kit --bg", "needs a value"), ("edit x --bg #fff", "edit -o"), ("tree --bg #fff", "shot")] {
            assert!(parsed(line).unwrap_err().contains(says), "{line}");
        }
    }

    #[test]
    fn tells_its_version() {
        for line in ["--version", "-V", "version", "-w acme --version"] {
            assert_eq!(parsed(line).unwrap().command, Command::Version, "{line}");
        }
    }

    #[test]
    fn refuses_what_it_does_not_know() {
        assert!(parsed("frobnicate").unwrap_err().contains("frobnicate"));
        assert!(parsed("c --nope").unwrap_err().contains("--nope"));
        assert!(parsed("t -d x").is_err());
        assert!(parsed("c -w").is_err());
        assert!(parsed("pages --in 1:2").is_err());
        assert_eq!(parsed("tree --in 1:2").unwrap().rest, ["1:2"]);
        assert_eq!(parsed("--in 1:2 edit -").unwrap().area.as_deref(), Some("1:2"));
    }
}
