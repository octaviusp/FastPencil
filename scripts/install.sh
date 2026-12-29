#!/bin/sh
# Builds FastPencil and installs the app, the `fastpencil` command and the skills, for this user only.
#
#   scripts/install.sh               install, or update after `git pull`
#   scripts/install.sh --no-skills   without the skills, for whoever has them from a plugin marketplace
#   scripts/install.sh --uninstall   remove only what this script made
#
# FASTPENCIL_APPS is the folder for FastPencil.app (default ~/Applications). The skills are links
# into this folder, so keep it. Nothing is changed until every check has passed.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd -P)
cli=Contents/MacOS/fastpencil
# Inside an app this script installed: the folder it was built from.
mark=Contents/Resources/installed-from

command=$HOME/.local/bin/fastpencil
claude=${CLAUDE_CONFIG_DIR:-$HOME/.claude}
claude_skill=$claude/skills/fastpencil
agents_skill=$HOME/.agents/skills/fastpencil

say() { printf '%s\n' "$*"; }
fail() { printf 'fastpencil: %s\n' "$*" >&2; exit 1; }
there() { [ -e "$1" ] || [ -L "$1" ]; }

# Without FASTPENCIL_APPS, an installed command tells where its app went.
if [ -z "${FASTPENCIL_APPS:-}" ] && [ -L "$command" ]; then
  linked=$(readlink "$command")
  linked=${linked%"/$cli"}
  [ ! -f "$linked/$mark" ] || FASTPENCIL_APPS=$(dirname "$linked")
fi
apps=${FASTPENCIL_APPS:-$HOME/Applications}
case $apps in /*) ;; *) apps=$PWD/$apps ;; esac
app=$apps/FastPencil.app

# Whether a link goes into some FastPencil, even one that was moved or deleted since.
ours() {
  [ -L "$1" ] || return 1
  case $(readlink "$1") in
    */FastPencil.app/"$cli" | */target/release/fastpencil | */plugin/fastpencil | */plugin/fastpencil/skills/fastpencil) ;;
    *) return 1 ;;
  esac
}

link() { # <target> <link>
  mkdir -p "$(dirname "$2")"
  if [ ! -L "$2" ]; then
    say "  linked     $2 -> $1"
  elif [ "$(readlink "$2")" = "$1" ]; then
    say "  unchanged  $2"
    return
  else
    say "  relinked   $2 -> $1 (was $(readlink "$2"))"
  fi
  ln -sfn "$1" "$2"
}

# Takes away the links to the skills that this script made.
unlink_skills() { # <folder it was built from>...
  for made; do
    set -- "$@" "$made/plugin/fastpencil" "$made/plugin/fastpencil/skills/fastpencil"
    shift
  done
  unlink_ours "$claude_skill" "$@"
  unlink_ours "$agents_skill" "$@"
}

unlink_ours() { # <link> <target>...
  path=$1
  shift
  there "$path" || return 0
  for target; do
    if [ -L "$path" ] && [ "$(readlink "$path")" = "$target" ]; then
      rm "$path"
      say "  removed    $path"
      return
    fi
  done
  say "  left       $path (this script did not make it)"
}

uninstall() {
  from=$root
  [ ! -f "$app/$mark" ] || from=$(cat "$app/$mark")
  say "Uninstalling FastPencil"
  unlink_ours "$command" "$app/$cli"
  unlink_skills "$root" "$from"
  if [ -f "$app/$mark" ]; then
    rm -rf "$app"
    say "  removed    $app"
  elif there "$app"; then
    say "  left       $app (this script did not make it)"
  fi
  say "Your designs and the list of workspaces in ~/.config/fastpencil stay."
}

check_system() {
  [ "$(uname -s)" = Darwin ] || fail "needs macOS; this is $(uname -s). The viewer draws with Metal."
  [ "$(sysctl -n hw.optional.arm64 2>/dev/null || true)" = 1 ] || fail "needs a Mac with Apple silicon; this one is Intel."
  version=$(sw_vers -productVersion)
  [ "${version%%.*}" -ge 14 ] || fail "needs macOS 14 or later; this is $version."
  # Asked first, as xcrun without the tools opens a window and waits for a person.
  xcode-select -p >/dev/null 2>&1 && command -v xcrun >/dev/null || fail "the Xcode command line tools are missing. Install them with: xcode-select --install"
  problem=$(xcrun cc --version 2>&1) || fail "the Xcode command line tools do not work: $problem"
  # Where rustup puts cargo, for a shell started before it was installed.
  command -v cargo >/dev/null || PATH=$PATH:${CARGO_HOME:-$HOME/.cargo}/bin
  command -v cargo >/dev/null || fail "Rust is missing: there is no cargo on PATH. Install it from https://rustup.rs"
  # With rustup this also downloads the version of Rust that rust-toolchain.toml names.
  rust=$(cd "$root" && cargo --version) || fail "cargo does not work here; its message is above."
  wanted=$(sed -n 's/^channel = "\(.*\)"/\1/p' "$root/rust-toolchain.toml")
  case $rust in
    "cargo $wanted "*) ;;
    *) say "Note: this is $rust and FastPencil is built with $wanted. If the build fails, install Rust from https://rustup.rs" ;;
  esac
}

check_places() {
  ! there "$app" || [ -f "$app/$mark" ] || fail "$app is there and this script did not make it. Move it away, or set FASTPENCIL_APPS to another folder. Nothing was changed."
  set -- "$command"
  [ "$skills" = no ] || set -- "$@" "$claude_skill" "$agents_skill"
  for path; do
    ! there "$path" || ours "$path" || fail "$path is there and is not a link to FastPencil. Move it away and run this again. Nothing was changed."
  done
}

# Takes away the unfinished build and, if the new app did not get to its place, puts the old one back.
clean() {
  if [ -d "$stage/old" ] && [ ! -e "$app" ]; then mv "$stage/old" "$app"; fi
  rm -rf "$stage"
}

install_app() {
  mkdir -p "$apps"
  # Built beside its place, so that putting it there is a rename and never leaves half an app.
  stage=$(mktemp -d "$apps/.fastpencil.XXXXXX")
  trap clean EXIT
  trap 'exit 1' HUP INT TERM
  "$root/scripts/bundle.sh" "$stage" || fail "the build failed; its message is above. Nothing was changed."
  printf '%s\n' "$root" >"$stage/FastPencil.app/$mark"
  codesign --force --sign - "$stage/FastPencil.app"
  "$stage/FastPencil.app/$cli" help >/dev/null || fail "the command was built but does not run. Nothing was changed."
  did=installed
  if [ -d "$app" ]; then
    did="updated  "
    mv "$app" "$stage/old"
  fi
  mv "$stage/FastPencil.app" "$app" || fail "could not write $app"
}

install() {
  check_system
  check_places
  say "Building FastPencil. The first time takes a few minutes."
  install_app
  say ""
  say "Installed FastPencil"
  say "  $did  $app"
  link "$app/$cli" "$command"
  if [ "$skills" = no ]; then unlink_skills "$root"; else link_skills; fi
  say ""
  found=$(command -v fastpencil || true)
  if [ -z "$found" ]; then
    say "WARNING: ~/.local/bin is not on PATH. Add this line to ~/.zshrc and open a new terminal:"
    say "  export PATH=\"\$HOME/.local/bin:\$PATH\""
    say "Until then the command is $command"
  elif ! [ "$found" -ef "$command" ]; then
    say "WARNING: another fastpencil comes first on PATH: $found"
  fi
  say "Keep $root: updates are built from it$([ "$skills" = no ] || echo ", and the skills are links into it")."
  say "Next: fastpencil help, then /fastpencil in a new session of Claude Code, or \$fastpencil in Codex."
}

link_skills() {
  mkdir -p "$(dirname "$agents_skill")"
  if [ ! -d "$claude" ]; then
    say "  skipped    skills for Claude Code (there is no $claude)"
  elif mkdir -p "$claude/skills" && [ "$claude/skills" -ef "$HOME/.agents/skills" ]; then
    say "  shared     $claude/skills is ~/.agents/skills: one link serves both"
  else
    link "$root/plugin/fastpencil" "$claude_skill"
  fi
  link "$root/plugin/fastpencil/skills/fastpencil" "$agents_skill"
}

skills=yes
case ${1:-} in
  "") install ;;
  --no-skills) skills=no; install ;;
  --uninstall) shift; uninstall ;;
  *) fail "usage: scripts/install.sh [--no-skills | --uninstall]" ;;
esac
