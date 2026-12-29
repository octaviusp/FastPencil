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
    Variants,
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
    Lint,
    Highlighted,
    Shaders,
    Setup,
    Sync,
    Login,
    Logout,
    Push,
    Pull,
    Live,
    /// Not in the help: the viewer runs it.
    Follow,
    Share,
    Online,
    Keys,
    Version,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Args {
    pub command: Command,
    pub rest: Vec<String>,
    /// Each `-w` and `-f`, in order: a command runs on all of them at once.
    pub workspaces: Vec<String>,
    pub files: Vec<PathBuf>,
    pub from: Option<PathBuf>,
    pub json: bool,
    pub css: bool,
    pub tailwind: bool,
    pub all: bool,
    pub depth: Option<usize>,
    pub kind: Option<String>,
    pub to: Option<String>,
    pub out: Option<PathBuf>,
    pub scale: Option<f32>,
    /// The color a picture is drawn on, as `#RRGGBB`.
    pub bg: Option<String>,
    /// The moment of a picture: seconds in, what the pointer is over or presses, and how many
    /// frames to show of it.
    pub at: Option<f32>,
    pub hover: Option<String>,
    pub press: Option<String>,
    pub film: Option<usize>,
    pub area: Option<String>,
    /// The command is about what the person highlighted in the viewer.
    pub highlight: bool,
    /// The layers of a conflict that stay as they are here, and those that go as they are online:
    /// ids with commas, or `all`.
    pub mine: Option<String>,
    pub theirs: Option<String>,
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
        "l" | "lint" => Command::Lint,
        "h" | "highlighted" | "highlight" => Command::Highlighted,
        "g" | "shaders" | "shader" => Command::Shaders,
        "setup" => Command::Setup,
        "sync" => Command::Sync,
        "login" => Command::Login,
        "logout" => Command::Logout,
        "push" => Command::Push,
        "pull" => Command::Pull,
        "live" => Command::Live,
        "follow" => Command::Follow,
        "share" => Command::Share,
        "online" => Command::Online,
        "keys" | "key" => Command::Keys,
        "v" | "variants" | "variant" => Command::Variants,
        "help" => Command::Help,
        "version" => Command::Version,
        _ => return None,
    })
}

const COMMANDS: [&str; 31] = ["highlighted", "components", "variants", "pages", "tree", "find", "show", "tokens", "fonts", "shaders", "lint", "new", "export", "edit", "shot", "team", "brief", "done", "ws", "open", "setup", "sync", "login", "logout", "push", "pull", "live", "share", "online", "keys", "help"];

/// The error for a command there is not, with the one that was probably meant.
fn unknown(word: &str) -> String {
    let meant = match word.to_lowercase().trim_start_matches('-') {
        "render" | "screenshot" | "image" | "picture" | "png" | "preview" => "shot",
        "create" | "init" | "touch" => "new",
        "ls" | "list" | "layers" | "cat" | "read" | "get" => "tree",
        "search" | "grep" => "find",
        "check" | "validate" | "verify" | "review" => "lint",
        "variables" | "vars" => "tokens",
        "workspace" | "workspaces" => "ws",
        "view" | "watch" => "open",
        "marked" | "selection" | "selected" | "focus" => "highlighted",
        "finish" => "done",
        "upload" | "publish" | "deploy" | "commit" => "push",
        "download" | "clone" | "fetch" => "pull",
        "signin" | "auth" => "login",
        "whoami" | "name" | "config" => "setup",
        "merge" | "resolve" => "push",
        "cloud" | "remote" | "status" => "online",
        "effects" | "presets" | "glsl" => "shaders",
        "film" | "record" | "gif" | "video" | "animate" | "play" => return "to see what moves: fastpencil shot <node> --film 8 -o <file.png>, or press P in the viewer".into(),
        op @ ("set" | "use" | "mv" | "move" | "dup" | "vary" | "pick" | "rm" | "delete" | "remove" | "component" | "token" | "update" | "apply") => {
            return format!("unknown command \"{op}\"; what changes a design goes in edit: fastpencil edit 'set \"Title\" text=\"Hello\"'");
        }
        "undo" => return "there is no undo: set back what changed, or take the copy you made of the file".into(),
        other => match fastpencil_core::select::closest(other, COMMANDS).first() {
            Some(near) => near,
            None => return format!("unknown command \"{word}\"; there is {}", COMMANDS.join(", ")),
        },
    };
    format!("unknown command \"{word}\"; did you mean {meant}? `fastpencil help` lists them all")
}

/// What `--highlight` can be about.
const ON_MARKS: [Command; 6] = [Command::Edit, Command::Tree, Command::Show, Command::Shot, Command::Export, Command::Lint];

/// What makes a picture of one moment.
const DRAWS: [Command; 2] = [Command::Edit, Command::Shot];

/// The flags, and the commands each is for where it is not for all.
const FLAGS: [(&str, &[Command]); 26] = [
    ("--highlight", &ON_MARKS),
    ("--highlighted", &ON_MARKS),
    ("-w", &[]),
    ("-f", &[]),
    ("--json", &[]),
    ("--as", &[]),
    ("-d", &[Command::Tree]),
    ("--from", &[Command::New, Command::Workspaces]),
    ("--in", &[Command::Edit, Command::Team, Command::Tree, Command::Show, Command::Shot, Command::Brief, Command::Done, Command::Lint]),
    ("--type", &[Command::Find]),
    ("--to", &[Command::Export]),
    ("-o", &[Command::Export, Command::Edit, Command::Shot]),
    ("--scale", &[Command::Export, Command::Edit, Command::Shot]),
    ("--bg", &[Command::Edit, Command::Shot]),
    ("--at", &DRAWS),
    ("--hover", &DRAWS),
    ("--press", &DRAWS),
    ("--film", &DRAWS),
    ("--css", &[Command::Tokens]),
    ("--tailwind", &[Command::Tokens]),
    ("--all", &[Command::Export, Command::Edit]),
    ("--mine", &[Command::Push, Command::Pull]),
    ("--theirs", &[Command::Push, Command::Pull]),
    ("--help", &[]),
    ("--version", &[]),
    ("--out", &[Command::Export, Command::Edit, Command::Shot]),
];

fn unknown_flag(flag: &str, command: Command) -> String {
    let fits = FLAGS.iter().filter(|(_, commands)| commands.is_empty() || commands.contains(&command)).map(|(flag, _)| *flag);
    let near: Vec<&str> = fastpencil_core::select::closest(flag.trim_start_matches('-'), fits.map(|flag| flag.trim_start_matches('-')));
    let hint = near.first().map_or_else(|| "run `fastpencil help`".to_owned(), |near| format!("did you mean {}{near}?", if near.len() == 1 { "-" } else { "--" }));
    format!("unknown flag {flag}; {hint}")
}

/// `300ms` or `1.2s`, in seconds.
fn moment(text: &str) -> Result<f32, String> {
    let number = |text: &str| text.trim().parse::<f32>().ok();
    let seconds = match text.strip_suffix("ms") {
        Some(ms) => number(ms).map(|ms| ms / 1e3),
        None => number(text.strip_suffix('s').unwrap_or(text)),
    };
    seconds.filter(|seconds| (0.0..=3600.0).contains(seconds)).ok_or_else(|| format!("--at takes a time, as 300ms or 1.2s, not \"{text}\""))
}

pub fn parse(words: impl IntoIterator<Item = String>) -> Result<Args, String> {
    let mut args = Args::default();
    let mut chosen = false;
    let mut given: Vec<&'static str> = Vec::new();
    // `--scale=2` is `--scale 2`.
    let mut words = words.into_iter().flat_map(|word| match word.split_once('=') {
        Some((flag, value)) if FLAGS.iter().any(|(known, _)| known.len() > 2 && *known == flag) => vec![flag.to_owned(), value.to_owned()],
        _ => vec![word],
    });
    while let Some(word) = words.next() {
        given.extend(FLAGS.iter().find(|(flag, _)| *flag == word).map(|(flag, _)| *flag));
        let mut value = |flag: &str| match words.next() {
            Some(value) if value.starts_with('-') => Err(format!("{flag} needs a value, and what follows is {value}")),
            Some(value) => Ok(value),
            None => Err(format!("{flag} needs a value")),
        };
        match word.as_str() {
            "-w" | "--workspace" => args.workspaces.push(value("-w")?),
            "-f" | "--file" => args.files.push(value("-f")?.into()),
            "-d" | "--depth" => args.depth = Some(value("-d")?.parse().map_err(|_| "-d takes a whole number")?),
            "--from" => args.from = Some(value("--from")?.into()),
            "--in" => args.area = Some(value("--in")?),
            "--as" => args.who = Some(value("--as")?),
            "--mine" => args.mine = Some(value("--mine")?),
            "--theirs" => args.theirs = Some(value("--theirs")?),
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
            "--at" => args.at = Some(moment(&value("--at")?)?),
            "--hover" => args.hover = Some(value("--hover")?),
            "--press" => args.press = Some(value("--press")?),
            "--film" => args.film = Some(value("--film")?.parse().ok().filter(|frames| (2..=24).contains(frames)).ok_or("--film takes how many frames to show, from 2 to 24")?),
            "--highlight" | "--highlighted" => args.highlight = true,
            "--json" => args.json = true,
            "--css" => args.css = true,
            "--tailwind" => args.tailwind = true,
            "--all" => args.all = true,
            "-h" | "--help" => return Ok(Args::default()),
            "-V" | "--version" => return Ok(Args { command: Command::Version, ..Args::default() }),
            // `--components`, `--pages`, and the other commands work as flags too.
            flag if !chosen && flag.strip_prefix("--").is_some_and(|name| command(name).is_some()) => {
                args.command = command(&flag[2..]).unwrap_or_default();
                chosen = true;
            }
            // A lone `-` is `edit` reading standard input.
            flag if flag.len() > 1 && flag.starts_with('-') => return Err(unknown_flag(flag, args.command)),
            _ if !chosen => {
                args.command = command(&word).ok_or_else(|| unknown(&word))?;
                chosen = true;
            }
            _ => args.rest.push(word),
        }
    }
    if args.bg.is_some() && !(args.command == Command::Shot || args.command == Command::Edit && args.out.is_some()) {
        return Err("--bg goes with shot, and with edit -o".into());
    }
    let timed = [("--at", args.at.is_some()), ("--hover", args.hover.is_some()), ("--press", args.press.is_some()), ("--film", args.film.is_some())];
    if let Some((flag, _)) = timed.iter().find(|(_, given)| *given && args.command == Command::Edit && args.out.is_none()) {
        return Err(format!("{flag} is about the picture: add -o <file.png>"));
    }
    if args.css && args.tailwind {
        return Err("tokens writes one sheet: --css for custom properties, or --tailwind for a Tailwind theme".into());
    }
    // A flag that would do nothing is a mistake about what the command does.
    if let Some((flag, commands)) = FLAGS.iter().find(|(flag, commands)| given.contains(flag) && !commands.is_empty() && !commands.contains(&args.command)) {
        let named: Vec<&str> = COMMANDS.into_iter().filter(|name| command(name).is_some_and(|command| commands.contains(&command))).collect();
        if (args.command, *flag) == (Command::Export, "--tailwind") {
            return Err("in export, --tailwind is --to tailwind".into());
        }
        return Err(format!("{flag} goes with {}", named.join(", ")));
    }
    let one = matches!(args.command, Command::Tree | Command::Show | Command::Shot | Command::Brief | Command::Done | Command::Lint | Command::Find | Command::Components | Command::Tokens | Command::Variants | Command::Fonts | Command::New | Command::Shaders);
    if one && args.rest.len() > 1 {
        return Err(format!("this takes one name and got {}: put quotes around one that has spaces, as \"{}\"", args.rest.len(), args.rest.join(" ")));
    }
    match args.command {
        Command::Edit | Command::Team => {}
        // An agent looks at its own area unless it names something else.
        Command::Tree | Command::Show | Command::Shot | Command::Brief | Command::Done | Command::Lint if args.rest.is_empty() => args.rest.extend(args.area.take()),
        _ => args.area = None,
    }
    Ok(args)
}

impl Args {
    /// What whoever runs this goes by: as told, or the program it runs in.
    pub fn goes_by(&self) -> String {
        let named = || std::env::var("FASTPENCIL_AS").ok();
        let said = |name: &String| !name.trim().is_empty();
        self.who.clone().filter(said).or_else(|| named().filter(said)).unwrap_or_else(|| fastpencil_core::live::host().to_owned())
    }

    /// Tells a viewer that this agent was at a design, and which layers it touched.
    pub fn tell(&self, state: State, file: &std::path::Path, area: Option<&str>, layers: Vec<String>) {
        // The tests of this crate work on files of their own, which are no news to a viewer.
        if cfg!(test) {
            return;
        }
        let file = file.canonicalize().unwrap_or_else(|_| file.to_owned());
        Event::new(state, file, self.goes_by(), area.map(str::to_owned), layers).tell();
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
        assert!(parsed("tokens --tailwind").unwrap().tailwind);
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
    fn a_picture_can_be_of_a_moment() {
        let args = parsed("shot Card --hover Card/Title --at 300ms -o a.png").unwrap();
        assert_eq!((args.at, args.hover.as_deref()), (Some(0.3), Some("Card/Title")));
        assert_eq!(parsed("shot Card --at 6000ms -o a.png").unwrap().at, Some(6.0));
        assert!(parsed("shot Card --at 3601s -o a.png").is_err());
        assert_eq!(parsed("shot Card --film 6 -o a.png").unwrap().film, Some(6));
        for (line, says) in [("shot A --at soon", "300ms"), ("shot A --film 99", "2 to 24"), ("edit x --hover A", "-o <file.png>"), ("tree --film 3", "goes with"), ("animate A", "--film")] {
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
        for (line, says) in [
            ("edti x", "did you mean edit?"),
            ("render Home", "did you mean shot?"),
            ("set Home gap=4", "goes in edit"),
            ("undo", "no undo"),
            ("pages --highlight", "--highlight goes with"),
            ("marked", "did you mean highlighted?"),
            ("tree --dept 2", "unknown flag --dept"),
            ("edit x --inn 1:2", "did you mean --in?"),
            ("tree --css", "--css goes with tokens"),
            ("export Home --tailwind", "--tailwind is --to tailwind"),
            ("tokens --css --tailwind", "one sheet"),
            ("shot Sign in -o a.png", "\"Sign in\""),
            ("shot Home -o -", "-o needs a value"),
            ("shot Home -o --scale 2", "-o needs a value, and what follows is --scale"),
        ] {
            let error = parsed(line).unwrap_err();
            assert!(error.contains(says), "{line}: {error}");
        }
        assert_eq!(parsed("shot Home -o a.png --scale=2").unwrap().scale, Some(2.0));
        assert_eq!(parsed("edit gap=4").unwrap().rest, ["gap=4"]);
        assert_eq!(parsed("tree --in 1:2").unwrap().rest, ["1:2"]);
        assert_eq!(parsed("--in 1:2 edit -").unwrap().area.as_deref(), Some("1:2"));
    }
}
