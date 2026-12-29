//! What Claude Code prints with `--output-format stream-json`: whole messages, and the pieces of
//! each as they come.

use serde_json::Value;

use super::{Deed, Reads, Said, State, Todo, file_name, first_line, told};

pub const ARGUMENTS: &[&str] = &["-p", "--verbose", "--output-format", "stream-json", "--include-partial-messages", "--dangerously-skip-permissions"];

#[derive(Default)]
pub struct Claude {
    /// The message under way was heard piece by piece, so its whole says nothing new.
    pieces: bool,
    /// The plan, by the id of each step, for the tools that change one at a time.
    tasks: Vec<(String, Todo)>,
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

fn state(name: &str) -> State {
    match name {
        "completed" => State::Done,
        "in_progress" => State::Doing,
        _ => State::Waiting,
    }
}

impl Claude {
    fn piece(&mut self, event: &Value) -> Option<Said> {
        match text(event, "type") {
            "message_start" => self.pieces = false,
            "content_block_start" if text(&event["content_block"], "type") == "text" => {
                self.pieces = true;
                return Some(Said::Speaks);
            }
            "content_block_start" if text(&event["content_block"], "type") == "thinking" => return Some(Said::Thinks(String::new())),
            "content_block_delta" => match text(&event["delta"], "type") {
                "text_delta" => return Some(Said::Text(text(&event["delta"], "text").into())),
                "thinking_delta" => return Some(Said::Thinks(text(&event["delta"], "thinking").into())),
                _ => {}
            },
            _ => {}
        }
        None
    }

    fn uses(&mut self, tool: &Value) -> Vec<Said> {
        let (name, input) = (text(tool, "name"), &tool["input"]);
        match name {
            "TodoWrite" => {
                let todos = input["todos"].as_array().into_iter().flatten().map(|todo| Todo { text: text(todo, "content").into(), state: state(text(todo, "status")) });
                return vec![Said::Plans(todos.collect())];
            }
            "TaskCreate" => {
                // They are numbered as they are made.
                let id = (self.tasks.len() + 1).to_string();
                self.tasks.push((id, Todo { text: text(input, "subject").into(), state: State::Waiting }));
                return vec![self.plan()];
            }
            "TaskUpdate" => {
                if text(input, "status") == "deleted" {
                    self.tasks.iter_mut().filter(|(id, _)| *id == text(input, "taskId")).for_each(|(_, task)| task.text.clear());
                } else if let (Some((_, task)), Some(now)) = (self.tasks.iter_mut().find(|(id, _)| *id == text(input, "taskId")), input["status"].as_str()) {
                    task.state = state(now);
                }
                return vec![self.plan()];
            }
            _ => {}
        }
        let file = || file_name(input["file_path"].as_str().or(input["notebook_path"].as_str()).unwrap_or_default());
        let (says, detail) = match name {
            "Bash" => (told(text(input, "command"), input["description"].as_str()), first_line(text(input, "command"))),
            "Read" => (format!("Reading {}", file()), String::new()),
            "Edit" | "Write" | "NotebookEdit" => (format!("Writing {}", file()), String::new()),
            "Glob" | "Grep" => ("Searching files".into(), first_line(text(input, "pattern"))),
            "WebSearch" => ("Searching the web".into(), first_line(text(input, "query"))),
            "WebFetch" => ("Reading a page".into(), first_line(text(input, "url"))),
            "Skill" => (format!("Using the skill {}", text(input, "skill")), String::new()),
            "Agent" | "Task" => ("Starting an agent".into(), first_line(text(input, "description"))),
            "ToolSearch" => ("Looking for a tool".into(), String::new()),
            other => (other.trim_start_matches("mcp__").replace("__", ": ").replace('_', " "), String::new()),
        };
        vec![Said::Does(Deed { id: text(tool, "id").into(), says, detail, state: State::Doing })]
    }

    fn plan(&self) -> Said {
        Said::Plans(self.tasks.iter().map(|(_, task)| task.clone()).filter(|task| !task.text.is_empty()).collect())
    }
}

impl Reads for Claude {
    fn read(&mut self, line: &Value) -> Vec<Said> {
        // What an agent of its own says is not for the person.
        if line["parent_tool_use_id"].is_string() {
            return Vec::new();
        }
        let parts = || line["message"]["content"].as_array().into_iter().flatten();
        match text(line, "type") {
            "system" if text(line, "subtype") == "init" => vec![Said::Session(text(line, "session_id").into())],
            "stream_event" => self.piece(&line["event"]).into_iter().collect(),
            "assistant" => {
                let mut said = Vec::new();
                for part in parts() {
                    match text(part, "type") {
                        "tool_use" => said.extend(self.uses(part)),
                        "text" if !self.pieces => said.extend([Said::Speaks, Said::Text(text(part, "text").into())]),
                        _ => {}
                    }
                }
                said
            }
            "user" => parts().filter(|part| text(part, "type") == "tool_result").map(|part| Said::Did(text(part, "tool_use_id").into(), part["is_error"] != true)).collect(),
            "result" => {
                let failed = line["is_error"] == true || text(line, "subtype") != "success";
                let why = || line["result"].as_str().or_else(|| line["errors"][0].as_str()).unwrap_or_default().to_owned();
                vec![Said::Ends(if failed { Err(why()) } else { Ok(()) })]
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
        let said = heard(Host::Claude, include_str!("streams/claude.jsonl"));
        assert_eq!(said[0], Said::Session("9e2c3518-7e0e-4d66-a3b8-592f9b531e12".into()));
        assert_eq!(said.last(), Some(&Said::Ends(Ok(()))));
        let texts = spoken(&said);
        assert_eq!(texts.len(), 2, "{texts:?}");
        assert!(texts[1].starts_with("Both items are done") && texts[1].contains("- [x] Run `echo hi`"));
        let deeds: Vec<&Deed> = said.iter().filter_map(|said| if let Said::Does(deed) = said { Some(deed) } else { None }).collect();
        assert_eq!((deeds.last().unwrap().says.as_str(), deeds.last().unwrap().detail.as_str()), ("Print hi", "echo hi"));
        assert!(deeds.iter().all(|deed| said.contains(&Said::Did(deed.id.clone(), true))));
    }

    #[test]
    fn plans_come_whole_or_a_step_at_a_time() {
        let tool = |name: &str, input: &str| format!(r#"{{"type":"assistant","message":{{"content":[{{"type":"tool_use","id":"t","name":"{name}","input":{input}}}]}}}}"#);
        let lines = [tool("TaskCreate", r#"{"subject":"Header"}"#), tool("TaskCreate", r#"{"subject":"Cards"}"#), tool("TaskUpdate", r#"{"taskId":"1","status":"completed"}"#), tool("TaskUpdate", r#"{"taskId":"2","status":"in_progress"}"#)];
        let step = |text: &str, state| Todo { text: text.into(), state };
        assert_eq!(heard(Host::Claude, &lines.join("\n")).last(), Some(&Said::Plans(vec![step("Header", State::Done), step("Cards", State::Doing)])));
        let whole = tool("TodoWrite", r#"{"todos":[{"content":"A","status":"pending"}]}"#);
        assert_eq!(heard(Host::Claude, &whole), [Said::Plans(vec![step("A", State::Waiting)])]);
    }

    #[test]
    fn what_fails_and_what_others_say_is_told_apart() {
        assert_eq!(heard(Host::Claude, r#"{"type":"result","subtype":"error_during_execution","is_error":true,"errors":["No conversation found"]}"#), [Said::Ends(Err("No conversation found".into()))]);
        assert!(heard(Host::Claude, r#"{"type":"assistant","parent_tool_use_id":"x","message":{"content":[{"type":"text","text":"inner"}]}}"#).is_empty());
        assert!(heard(Host::Claude, "{\"type\":\"new_thing\"}\n[]\n3").is_empty());
    }
}
