//! What Codex prints with `exec --json`: a line when something it does begins, and one when it ends.

use serde_json::Value;

use super::{Deed, Reads, Said, State, Todo, file_name, first_line, told};

pub const ARGUMENTS: &[&str] = &["--json", "--skip-git-repo-check", "--dangerously-bypass-approvals-and-sandbox"];

#[derive(Default)]
pub struct Codex {
    /// The last trouble it told of. Most are of its own setup and stop nothing.
    trouble: String,
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

/// The command itself, without the shell it is run by.
fn command(whole: &str) -> &str {
    let inner = whole.split_once(" -lc ").map_or(whole, |(_, inner)| inner);
    let quoted = |quote: char| inner.strip_prefix(quote).and_then(|inner| inner.strip_suffix(quote));
    quoted('\'').or_else(|| quoted('"')).unwrap_or(inner)
}

fn deed(item: &Value) -> Option<Deed> {
    let (says, detail) = match text(item, "type") {
        "command_execution" => {
            let command = command(text(item, "command"));
            (told(command, None), first_line(command))
        }
        "file_change" => {
            let files: Vec<String> = item["changes"].as_array().into_iter().flatten().map(|change| file_name(text(change, "path"))).collect();
            (format!("Writing {}", files.join(", ")), String::new())
        }
        "mcp_tool_call" => (format!("{}: {}", text(item, "server"), text(item, "tool").replace('_', " ")), String::new()),
        "web_search" => ("Searching the web".into(), first_line(text(item, "query"))),
        "collab_tool_call" => ("Working with another agent".into(), String::new()),
        _ => return None,
    };
    Some(Deed { id: text(item, "id").into(), says, detail, state: State::Doing })
}

impl Codex {
    fn item(&mut self, item: &Value, begins: bool, ends: bool) -> Vec<Said> {
        match text(item, "type") {
            "agent_message" if ends => vec![Said::Speaks, Said::Text(text(item, "text").into())],
            "reasoning" if ends => vec![Said::Thinks(text(item, "text").into())],
            "todo_list" => {
                let mut todos: Vec<Todo> = item["items"].as_array().into_iter().flatten().map(|todo| Todo { text: text(todo, "text").into(), state: if todo["completed"] == true { State::Done } else { State::Waiting } }).collect();
                if let Some(next) = todos.iter_mut().find(|todo| todo.state == State::Waiting) {
                    next.state = State::Doing;
                }
                vec![Said::Plans(todos)]
            }
            "error" => {
                self.trouble = text(item, "message").into();
                Vec::new()
            }
            _ => {
                let Some(deed) = deed(item) else { return Vec::new() };
                let id = deed.id.clone();
                let mut said = Vec::new();
                // Some are told only once they are over.
                if begins || text(item, "type") == "web_search" {
                    said.push(Said::Does(deed));
                }
                if ends {
                    said.push(Said::Did(id, !matches!(text(item, "status"), "failed" | "declined")));
                }
                said
            }
        }
    }
}

impl Reads for Codex {
    fn read(&mut self, line: &Value) -> Vec<Said> {
        match text(line, "type") {
            "thread.started" => vec![Said::Session(text(line, "thread_id").into())],
            "turn.started" => vec![Said::Thinks(String::new())],
            "item.started" => self.item(&line["item"], true, false),
            "item.updated" => self.item(&line["item"], false, false),
            "item.completed" => self.item(&line["item"], false, true),
            "turn.completed" => vec![Said::Ends(Ok(()))],
            "turn.failed" => {
                let why = text(&line["error"], "message");
                vec![Said::Ends(Err(if why.is_empty() { std::mem::take(&mut self.trouble) } else { why.into() }))]
            }
            "error" => {
                self.trouble = text(line, "message").into();
                Vec::new()
            }
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::Host;
    use crate::agent::tests::{heard, spoken};

    #[test]
    fn a_recorded_turn_is_heard_once_and_whole() {
        let said = heard(Host::Codex, include_str!("streams/codex.jsonl"));
        assert_eq!(said[0], Said::Session("01a2c38b-5b1e-70d2-9e95-37d6326b4a0a".into()));
        assert_eq!(said.last(), Some(&Said::Ends(Ok(()))));
        assert_eq!(spoken(&said).last().unwrap(), "Created and verified `made.txt` successfully.");
        let deeds: Vec<(&str, &str)> = said.iter().filter_map(|said| if let Said::Does(deed) = said { Some((deed.says.as_str(), deed.detail.as_str())) } else { None }).collect();
        assert_eq!(deeds[..2], [("Running a command", "test ! -e made.txt && test ! -L made.txt"), ("Writing made.txt", "")]);
        assert_eq!(said.iter().filter(|said| matches!(said, Said::Did(_, true))).count(), deeds.len());
    }

    #[test]
    fn a_turn_that_fails_says_why() {
        let lines = "{\"type\":\"error\",\"message\":\"stream lost\"}\n{\"type\":\"turn.failed\",\"error\":{}}";
        assert_eq!(heard(Host::Codex, lines), [Said::Ends(Err("stream lost".into()))]);
    }

    #[test]
    fn its_plan_is_at_the_first_step_left() {
        let line = r#"{"type":"item.updated","item":{"id":"i","type":"todo_list","items":[{"text":"A","completed":true},{"text":"B","completed":false},{"text":"C","completed":false}]}}"#;
        let Said::Plans(todos) = &heard(Host::Codex, line)[0] else { panic!("no plan") };
        assert_eq!(todos.iter().map(|todo| todo.state).collect::<Vec<_>>(), [State::Done, State::Doing, State::Waiting]);
    }
}
