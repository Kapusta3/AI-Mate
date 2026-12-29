use super::Data;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct BoardAction {
    pub kind: String,
    pub index: Option<usize>,
    pub before: Option<String>,
    pub value: Option<String>,
    pub at: i64,
}

impl Data {
    pub fn entries(&self, kind: &str) -> Vec<String> {
        match kind {
            "notes" => self.notes.clone(),
            "tasks" => self
                .tasks
                .iter()
                .map(|(name, done)| format!("{} {name}", if *done { "✓" } else { "○" }))
                .collect(),
            "events" => self
                .events
                .iter()
                .map(|(day, name)| format!("{day} {name}"))
                .collect(),
            "reminders" => self
                .alarms
                .iter()
                .enumerate()
                .map(|(i, (at, name))| {
                    format!(
                        "{at} {name}{}{}",
                        if self.daily.get(i) == Some(&true) {
                            " · ежедневно"
                        } else {
                            ""
                        },
                        if self.off.get(i) == Some(&true) {
                            " · выключено"
                        } else {
                            ""
                        }
                    )
                })
                .collect(),
            "timers" => self.timers.iter().map(ToString::to_string).collect(),
            _ => vec![],
        }
    }
    #[cfg(any(test, target_arch = "wasm32"))]
    pub fn apply_action(&mut self, cmd: BoardAction) -> bool {
        let kind = cmd.kind.as_str();
        if let Some(i) = cmd.index {
            if cmd.before.is_none() || self.entries(kind).get(i) != cmd.before.as_ref() {
                return false;
            }
            if cmd.value.is_none() {
                match kind {
                    "notes" => {
                        self.notes.remove(i);
                    }
                    "tasks" => {
                        self.groups.resize(self.tasks.len(), 0);
                        self.tasks.remove(i);
                        self.groups.remove(i);
                    }
                    "events" => {
                        self.events.remove(i);
                    }
                    "reminders" => {
                        self.daily.resize(self.alarms.len(), false);
                        self.off.resize(self.alarms.len(), false);
                        self.alarms.remove(i);
                        self.off.remove(i);
                        self.daily.remove(i);
                    }
                    "timers" => {
                        self.timers.remove(i);
                    }
                    _ => return false,
                }
                return true;
            }
        }
        let Some(s) = cmd.value else { return false };
        match (kind, cmd.index) {
            ("notes", Some(i)) => self.notes[i] = s,
            ("notes", None) => self.notes.push(s),
            ("tasks", Some(i)) => match s.as_str() {
                "done" => self.tasks[i].1 = true,
                "todo" => self.tasks[i].1 = false,
                _ => self.tasks[i].0 = s,
            },
            ("tasks", None) => {
                self.groups.resize(self.tasks.len(), 0);
                self.tasks.push((s, false));
                self.groups.push(0)
            }
            ("events", idx) => {
                let Some((date, text)) = s.split_once(' ') else {
                    return false;
                };
                let e = (date.into(), text.into());
                if let Some(i) = idx {
                    self.events[i] = e
                } else {
                    self.events.push(e)
                }
            }
            ("reminders", Some(i)) => self.alarms[i] = (cmd.at, s),
            _ => return false,
        }
        true
    }
}
#[test]
fn edits_guard_against_a_stale_row() {
    let mut d = Data::default();
    d.tasks.push(("A".into(), false));
    let mut op = BoardAction {
        kind: "tasks".into(),
        index: Some(0),
        before: Some("○ A".into()),
        value: Some("done".into()),
        at: 0,
    };
    assert!(d.apply_action(op.clone()));
    op.value = None;
    assert!(!d.apply_action(op.clone()));
    op.before = Some("✓ A".into());
    assert!(d.apply_action(op));
    assert!(d.tasks.is_empty() && d.groups.is_empty())
}
