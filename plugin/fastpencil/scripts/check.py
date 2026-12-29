#!/usr/bin/env python3
"""Check the plugin: frontmatter, links, fastpencil commands, licenses, manifests.

The command grammar is read from FastPencil's help.txt, so the contract has one source.
Usage: python3 -I scripts/check.py [--help-file PATH]
"""
import argparse
import json
import re
import shlex
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
HELP = ROOT.parent.parent / "crates/cli/src/help.txt"
MOMENT = ("--at", "--hover", "--press", "--film")
THIRD_PARTY = re.compile(r"^(better-.*|interface-review)$")


def grammar(text):
    """Commands, their flags and arity, edit ops and keys, as help.txt states them."""
    commands, alias, flags, usage = {}, {}, set(), []
    section = current = ""
    for line in text.splitlines():
        if line and not line.startswith(" "):
            section, current = line.strip(), ""
            continue
        if section not in ("LOOK", "HIGHLIGHTED", "MAKE", "TOGETHER", "MANAGE", "ONLINE"):
            continue
        head = re.match(r"  (\w)  (\w+)(.*?)(?:\s{2,}|$)", line)
        if section == "ONLINE":  # these have no letter
            head = re.match(r"  (?=(\w+))(\w+)(.*?)(?:\s{2,}|$)", line)
        sub = re.match(r"\s{5}((?:ws|keys) \w+)(.*?)(?:\s{2,}|$)", line)
        if head:
            short, current, rest = head.groups()
            alias[short] = alias[current] = current
            commands[current] = {"usage": rest, "flags": set()}
        elif sub:
            current, rest = sub.groups()
            commands[current] = {"usage": rest, "flags": set()}
        if current:  # flags in the usage, in [brackets], or leading a continuation line
            found = re.findall(r"\[(--?[a-z]+)|^\s+(--?[a-z]+)", line)
            found += [(f,) for f in re.findall(r"(?<!\S)(--?[a-z]+)", rest if head or sub else "")]
            commands[current]["flags"] |= {f for group in found for f in group if f}
    ops_block = text.split("EDIT OPS", 1)[1].split("\nNODES", 1)[0]
    ops = set(re.findall(r"^  (set|new|use|component|mv|dup|vary|pick|token|rm)\b", ops_block, re.M))
    types = set(re.search(r"new <([\w|]+)>", ops_block).group(1).split("|")) | set(re.findall(r"^  new (image)\b", ops_block, re.M))
    for name in re.search(r"--highlight\s+with ([\w, ]+):", text).group(1).replace(" and ", ", ").split(", "):
        commands[name]["flags"].add("--highlight")
    commands["edit"]["flags"] |= set(MOMENT)  # said of shot, "these go with edit -o too"
    keys, values = set(), {}
    for word in re.split(r"\n +w h  ", ops_block.split("keys:", 1)[1])[0].split():
        name, _, choices = word.partition("=")
        keys.add(name)
        if choices and "$" not in choices:  # `fill=$Name` is an example, not a list
            values[name] = set(choices.split("|"))
    for name in re.findall(r"--(\w+)", text.split("work as flags too", 1)[0].rsplit("\n\n", 1)[-1]):
        alias["--" + name] = name
    commands["help"], alias["help"] = {"usage": "", "flags": set()}, "help"
    globals_ = set(re.findall(r"(-[wf]|--json)\b", text.split("USAGE", 1)[1].split("\n\n", 1)[0]))
    return {"commands": commands, "alias": alias, "globals": globals_,
            "ops": ops, "types": types, "keys": keys, "values": values}


def split_ops(script):
    """Split an edit script on ';' and line ends outside double quotes."""
    return [op.strip() for op in re.findall(r'(?:"(?:\\.|[^"\\])*"|[^;\n"])+', script) if op.strip()]


def check_ops(script, g):
    if script.count('"') % 2:
        yield f"unbalanced double quote in edit script: {script[:60]!r}"
        return
    for op in split_ops(script):
        words = re.findall(r'(?:"(?:\\.|[^"\\])*"|[^\s"])+', op)
        verb, rest = words[0], words[1:]
        if verb not in g["ops"]:
            yield f"unknown edit op {verb!r}"
            continue
        if verb == "new" and rest[:1] == ["page"]:
            if len(rest) != 2:
                yield f'expected: new page "<name>", got {op!r}'
            continue
        if verb == "new":
            if len(rest) < 4 or rest[0] not in g["types"] or not rest[1].startswith('"') or rest[2] != "in":
                yield f'expected: new <type> "<name>" in <node>, got {op!r}'
                continue
            pairs = rest[4:]
        elif verb == "token":
            pairs = rest[1:] if len(rest) > 1 and "=" in rest[1] else rest[2:]
            if len(rest) < 2 or not all(re.fullmatch(r'("[^"]+"|\w+)=\S+', pair) for pair in pairs):
                yield f'expected: token "<name>" <value> <mode>=<value>, got {op!r}'
            continue
        elif verb == "mv" and len(rest) == 2 and re.fullmatch(r"at=\d+", rest[1]):
            continue  # a page, moved among the pages
        elif verb in ("use", "mv"):
            if len(rest) < 3 or rest[1] != "in":
                yield f"expected: {verb} <node> in <node>, got {op!r}"
                continue
            pairs = rest[3:]
            if verb == "mv" and any(not pair.startswith("at=") for pair in pairs):
                yield f"mv takes only at=: {op!r}"
            if verb == "mv":
                continue
        else:
            if not rest:
                yield f"{verb} needs a node: {op!r}"
                continue
            pairs = rest[1:]
            if verb in ("vary", "pick") and pairs and "=" not in re.sub(r'"[^"]*"', "", pairs[0]):
                pairs = pairs[1:]  # what the version is called
            if verb == "vary":
                pairs = [pair for pair in pairs if pair.split("=")[0] not in ("title", "note", "now")]
            if verb in ("component", "pick", "rm") and pairs:
                yield f"{verb} takes no properties: {op!r}"
        for pair in pairs:
            match = re.fullmatch(r'("[^"]+"|[A-Za-z]+)=(.*)', pair, re.S)
            if not match:
                yield f"expected key=value, got {pair!r} in {op!r}"
                continue
            key, value = match.groups()
            if key.startswith('"'):
                if verb != "use":
                    yield f'component property {key} is only valid on "use"'
            elif key not in g["keys"]:
                yield f"unknown edit key {key!r}"
            elif key in g["values"] and value not in g["values"][key]:
                yield f"{key} must be one of {sorted(g['values'][key])}, got {value!r}"


def check_command(args, stdin, g):
    """Errors in one `fastpencil ...` invocation (args exclude the program name)."""
    args = list(args)
    while args and args[0] in g["globals"]:
        flag = args.pop(0)
        if flag != "--json":
            if not args:
                yield f"{flag} needs a value"
                return
            args.pop(0)
    if not args:
        yield "no command"
        return
    word = args.pop(0)
    name = g["alias"].get(word)
    if not name:
        yield f"unknown command {word!r}"
        return
    if name in ("ws", "keys") and args and f"{name} {args[0]}" in g["commands"]:
        name = f"{name} {args.pop(0)}"
    spec = g["commands"][name]
    valued = {"-d", "--type", "--to", "-o", "--scale", "--in", "--from", "--bg", "--as", "--mine", "--theirs", *MOMENT}
    positional, seen = [], {}
    while args:
        arg = args.pop(0)
        if arg.startswith("-") and len(arg) > 1:
            if arg == "--json":
                continue
            if arg not in spec["flags"]:
                yield f"unknown flag {arg!r} for {name!r}"
                continue
            seen[arg] = args.pop(0) if arg in valued and args else None
            if arg in valued and seen[arg] is None:
                yield f"{arg} needs a value"
        else:
            positional.append(arg)
    usage = spec["usage"]
    if "--to" in seen and seen["--to"] not in ("react", "tailwind", "html", "png"):
        yield f"--to must be react, tailwind, html or png, got {seen['--to']!r}"
    if "--bg" in seen and not re.fullmatch(r"#?(?:[0-9A-Fa-f]{3}){1,2}", seen["--bg"] or ""):
        yield f"--bg takes a color as '#FFFFFF', got {seen['--bg']!r}"
    if "--bg" in seen and "-o" not in seen:
        yield "--bg needs a picture: -o <file.png>"
    if name == "edit" and "-o" not in seen and any(flag in seen for flag in MOMENT):
        yield "--at, --hover, --press and --film need a picture: -o <file.png>"
    if name == "shot" and "-o" not in seen:
        yield "shot needs -o <file.png>"
    if name == "edit":
        script = stdin if positional == ["-"] else positional[0] if len(positional) == 1 else None
        if script is None:
            yield "edit takes one script, or - with a heredoc"
        else:
            # On what is highlighted, keys alone are for each of it.
            bare = "--highlight" in seen and re.match(r"[A-Za-z]+=", script)
            yield from check_ops(f"set * {script}" if bare else script, g)
        return
    required = len(re.findall(r"<[\w.]+>", re.sub(r"\[[^\]]*\]|-o <[^>]+>", "", usage)))
    most = required + len(re.findall(r"\[(?!-)", usage))
    if "--all" in seen or "--highlight" in seen:
        required = most = 0
    elif "..." in usage:
        most = None
    if len(positional) < required:
        yield f"{name!r} needs {required} argument(s), got {len(positional)}"
    if most is not None and len(positional) > most:
        yield f"{name!r} takes at most {most} argument(s), got {positional}"


def shell_commands(block):
    """Yield (line_offset, command, heredoc_body) from a shell code block."""
    lines = block.split("\n")
    i = 0
    while i < len(lines):
        start, buffer, quote, pending = i, "", "", []
        while i < len(lines):
            line, i, j = lines[i], i + 1, 0
            while j < len(line):
                char = line[j]
                if quote:
                    if char == "\\" and quote == '"':
                        buffer, j = buffer + line[j:j + 2], j + 2
                        continue
                    quote = "" if char == quote else quote
                elif char in "'\"":
                    quote = char
                elif char == "#" and (j == 0 or line[j - 1].isspace()):
                    break
                elif heredoc := re.match(r"<<-?\s*(['\"]?)(\w+)\1", line[j:]):
                    pending.append(heredoc.group(2))
                    j += heredoc.end()
                    continue
                elif sep := re.match(r"&&|\|\||[;|]", line[j:]):
                    buffer, j = buffer + "\0", j + sep.end()
                    continue
                buffer, j = buffer + char, j + 1
            if quote:
                buffer += "\n"
            elif buffer.endswith("\\"):
                buffer = buffer[:-1] + " "
            else:
                break
        body = []
        for end in pending:
            while i < len(lines) and lines[i].strip() != end:
                body.append(lines[i])
                i += 1
            i += 1
        for command in buffer.split("\0"):
            if command.strip():
                yield start, command.strip(), "\n".join(body)


FENCE = re.compile(r"^([ \t]*)(```+|~~~+)([^\n]*)\n(.*?)^[ \t]*\2[ \t]*$", re.M | re.S)


def check_markdown(path, root, g, stats):
    text = path.read_text(encoding="utf-8")
    where = path.relative_to(root)
    for fence in FENCE.finditer(text):
        first = text.count("\n", 0, fence.start(4)) + 1
        shell = fence.group(3).strip() in ("bash", "sh", "shell", "zsh", "console")
        for offset, command, body in shell_commands(fence.group(4)):
            at = f"{where}:{first + offset}"
            if not re.search(r"(^|[\s(])fastpencil(\s|$)", command):
                continue
            try:
                words = shlex.split(re.sub(r"\s\d?>>?\s*\S+$", "", command))
            except ValueError as error:
                yield f"{at}: cannot parse command: {error}"
                continue
            while words and (words[0] in ("$", "do", "then", "time") or re.match(r"\w+=", words[0])):
                words.pop(0)
            if not words or words[0] != "fastpencil":
                # Outside shell blocks (diagrams, snippets) the word is just text.
                if shell:
                    yield f"{at}: fastpencil is not the command here, so it was not checked: {command[:60]!r}"
                continue
            stats["commands"] += 1
            yield from (f"{at}: {e}" for e in check_command(words[1:], body, g))

    prose = FENCE.sub(lambda m: "\n" * m.group(0).count("\n"), text)
    for number, line in enumerate(prose.split("\n"), 1):
        for span in re.findall(r"`(fastpencil [^`]+)`", line):
            stats["commands"] += 1
            yield from (f"{where}:{number}: {e}" for e in check_command(shlex.split(span)[1:], "", g))
        for target in re.findall(r"\]\(\s*<?([^)\s>]+)", re.sub(r"`[^`]*`", "", line)):
            if re.match(r"[a-z][a-z+.-]*:", target):
                continue
            stats["links"] += 1
            file, _, anchor = target.partition("#")
            resolved = (path.parent / file).resolve() if file else path
            if not resolved.exists():
                yield f"{where}:{number}: broken link {target!r}"
            elif not resolved.is_relative_to(root):
                yield f"{where}:{number}: link leaves the plugin {target!r}"
            elif anchor and resolved.suffix == ".md":
                headings = re.findall(r"^#+\s+(.+)$", resolved.read_text(encoding="utf-8"), re.M)
                if anchor not in {re.sub(r"[^\w\- ]", "", h.lower()).strip().replace(" ", "-") for h in headings}:
                    yield f"{where}:{number}: missing anchor {target!r}"


def check_frontmatter(skill):
    name = skill.parent.name
    match = re.match(r"---\n(.*?)\n---\n", skill.read_text(encoding="utf-8"), re.S)
    if not match:
        yield f"{name}: no frontmatter"
        return
    fields = {}
    key = None
    for line in match.group(1).split("\n"):
        if field := re.match(r"([\w-]+):\s*(.*)$", line):
            key, value = field.groups()
            if key in fields:
                yield f"{name}: duplicate key {key!r}"
            fields[key] = value
        elif key and line.startswith(" "):
            fields[key] += " " + line.strip()
        else:
            yield f"{name}: bad frontmatter line {line!r}"
    for key, value in fields.items():
        if value[:1] in (">", "|"):
            fields[key] = value.lstrip(">|-+ ")
        elif value[:1] == '"':
            if not re.fullmatch(r'"(?:\\.|[^"\\])*"', value):
                yield f"{name}: {key} has a broken double-quoted value"
            fields[key] = value[1:-1]
        elif ": " in value or " #" in value:
            yield f"{name}: {key} is invalid YAML unquoted (contains ': ' or ' #')"
    if fields.get("name") != name:
        yield f"{name}: name is {fields.get('name')!r}, expected the folder name"
    length = len(fields.get("description", ""))
    if not 0 < length < 1024:
        yield f"{name}: description has {length} characters, need 1 to 1023"


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--help-file", type=Path, default=HELP, help="FastPencil help.txt")
    options = parser.parse_args()
    if not options.help_file.is_file():
        sys.exit(f"check: {options.help_file} not found; pass --help-file")
    g = grammar(options.help_file.read_text(encoding="utf-8"))
    errors, stats = [], {"commands": 0, "links": 0}

    folders = sorted(p for p in (ROOT / "skills").iterdir() if p.is_dir())
    for folder in folders:
        if not (folder / "SKILL.md").is_file():
            errors.append(f"{folder.name}: no SKILL.md")
            continue
        errors += check_frontmatter(folder / "SKILL.md")
        if THIRD_PARTY.match(folder.name):
            for required in ("LICENSE", "ATTRIBUTION.md"):
                file = folder / required
                if not file.is_file() or not file.stat().st_size:
                    errors.append(f"{folder.name}: missing {required}")
    for path in sorted(ROOT.rglob("*.md")):
        errors += check_markdown(path, ROOT, g, stats)
    versions = set()
    for manifest in ("plugin.json", ".claude-plugin/plugin.json"):
        try:
            data = json.loads((ROOT / manifest).read_text(encoding="utf-8"))
            versions.add((data["name"], data["version"]))
        except (OSError, ValueError, KeyError) as error:
            errors.append(f"{manifest}: {error!r}")
    if len(versions) > 1:
        errors.append(f"manifests disagree: {sorted(versions)}")
    if not folders or not stats["commands"]:
        errors.append("nothing was checked: no skills or no fastpencil commands found")

    for error in errors:
        print(f"FAIL {error}")
    print(f"{len(folders)} skills, {stats['commands']} fastpencil commands, {stats['links']} local links, {len(errors)} errors")
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
