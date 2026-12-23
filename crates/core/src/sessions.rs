//! Session observations. A thread-list snapshot knows less than a verified turn.
//! In particular, an idle or unloaded thread has no implied completion event.
use crate::recovery::Turn;
use serde_json::Value;

pub const MANUAL_LIMIT: usize = 12;
pub const PAGE_SIZE: usize = 50;

/// Ordering is used by the desktop flyout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Status {
    Waiting,
    Failed,
    Running,
    Unknown,
    Done,
    Stopped,
}

impl From<Turn> for Status {
    fn from(turn: Turn) -> Self {
        match turn {
            Turn::Waiting => Self::Waiting,
            Turn::Running => Self::Running,
            Turn::Completed => Self::Done,
            Turn::Cancelled | Turn::Interrupted => Self::Stopped,
            Turn::Failed | Turn::Quota => Self::Failed,
            Turn::Unknown | Turn::Missing => Self::Unknown,
        }
    }
}

impl Status {
    pub fn active(self) -> bool {
        matches!(self, Self::Running | Self::Waiting)
    }

    /// Manual resume is an interactive terminal. Unknown index rows are never
    /// treated as idle, and waiting for approval still counts as active.
    pub fn can_resume(self) -> bool {
        matches!(self, Self::Done | Self::Stopped | Self::Failed)
    }

    pub fn in_tab(self, tab: usize) -> bool {
        match tab {
            0 => true,
            1 => self == Self::Running,
            2 => self == Self::Waiting,
            3 => self == Self::Done,
            4 => matches!(self, Self::Stopped | Self::Failed | Self::Unknown),
            _ => false,
        }
    }

    pub fn unobserved(self) -> Self {
        if self.active() {
            Self::Unknown
        } else {
            self
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(C)]
pub enum Snapshot {
    Unknown,
    Waiting,
    Running,
    Error,
    Idle,
    Unloaded,
    Completed,
}

impl Snapshot {
    pub fn from_wire(status: Option<&str>, waiting: bool) -> Self {
        match status {
            Some("active") if waiting => Self::Waiting,
            Some("active") => Self::Running,
            Some("systemError") => Self::Error,
            Some("idle") => Self::Idle,
            Some("notLoaded") => Self::Unloaded,
            Some("completed") if !waiting => Self::Completed,
            _ => Self::Unknown,
        }
    }

    pub fn flags(status: &Value) -> bool {
        status["activeFlags"]
            .as_array()
            .is_some_and(|a| !a.is_empty())
    }

    pub fn read(status: &Value) -> Self {
        Self::from_wire(status["type"].as_str(), Self::flags(status))
    }

    pub fn active(self) -> bool {
        match self {
            Self::Waiting => Status::Waiting,
            Self::Running => Status::Running,
            Self::Error => Status::Failed,
            Self::Completed => Status::Done,
            Self::Unknown | Self::Idle | Self::Unloaded => Status::Unknown,
        }
        .active()
    }

    pub fn idle(self) -> bool {
        matches!(self, Self::Idle | Self::Unloaded | Self::Error)
    }
}

/// A short local transcript for explicit, read-only inspection. Only display
/// user-facing events. Never infer dialogue from tool calls or internal items.
#[derive(Debug, PartialEq, Eq)]
pub struct Excerpt {
    pub assistant: bool,
    pub text: String,
}

pub fn recent_dialogue(complete_lines: &[u8]) -> Vec<Excerpt> {
    complete_lines
        .split(|b| *b == b'\n')
        .rev()
        .filter_map(|line| {
            let entry: Value = serde_json::from_slice(line).ok()?;
            if entry["type"] != "event_msg" {
                return None;
            }
            let payload = &entry["payload"];
            let assistant = match payload["type"].as_str()? {
                "user_message" => false,
                "agent_message"
                    if payload["phase"].is_null() || payload["phase"] == "final_answer" =>
                {
                    true
                }
                _ => return None,
            };
            let text = payload["message"].as_str()?.trim();
            if text.is_empty() {
                return None;
            }
            let mut snippet: String = text.chars().take(1000).collect();
            if text.len() > snippet.len() {
                snippet.push('…');
            }
            Some(Excerpt {
                assistant,
                text: snippet,
            })
        })
        .take(8)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_recent_displayed_conversation_is_exposed() {
        let input = r#"{"type":"event_msg","payload":{"type":"user_message","message":"hi"}}
{"type":"response_item","payload":{"type":"user_message","message":"hidden"}}
{"type":"event_msg","payload":{"type":"agent_reasoning","message":"hidden"}}
{"type":"event_msg","payload":{"type":"agent_message","phase":"commentary","message":"hidden"}}
{"type":"event_msg","payload":{"type":"tool_call","message":"hidden"}}
{"type":"event_msg","payload":{"type":"agent_message","message":"你好"}}"#;
        let visible = recent_dialogue(input.as_bytes());
        assert_eq!(visible.len(), 2);
        assert!(!visible[0].assistant && visible[0].text == "hi");
        assert!(visible[1].assistant && visible[1].text == "你好");
        assert_eq!(
            recent_dialogue(format!("{input}\n").repeat(8).as_bytes()).len(),
            8
        );
    }
    #[test]
    fn overview_tabs_are_disjoint_and_unobserved_turns_cannot_resume() {
        for status in [
            Status::Waiting,
            Status::Running,
            Status::Unknown,
            Status::Done,
            Status::Failed,
            Status::Stopped,
        ] {
            assert!(status.in_tab(0));
            assert_eq!((1..=4).filter(|&i| status.in_tab(i)).count(), 1);
            assert_eq!(
                status.can_resume(),
                !status.active() && status != Status::Unknown
            );
        }
    }
    #[test]
    fn missing_observation_never_undoes_a_later_turn() {
        assert_eq!(Status::from(Turn::Running).unobserved(), Status::Unknown);
        assert_eq!(Status::from(Turn::Waiting).unobserved(), Status::Unknown);
        assert_eq!(Status::from(Turn::Quota).unobserved(), Status::Failed);
        assert_eq!(
            Status::from(Turn::Interrupted).unobserved(),
            Status::Stopped
        );
        assert_eq!(Status::from(Turn::Completed).unobserved(), Status::Done);
        assert!(Status::Waiting < Status::Failed && Status::Failed < Status::Running);
    }

    #[test]
    fn list_and_turn_agree_on_activity_without_assuming_completion() {
        for (waiting, turn) in [(true, Turn::Waiting), (false, Turn::Running)] {
            let snapshot = Snapshot::from_wire(Some("active"), waiting);
            assert_eq!(snapshot.active(), Status::from(turn).active());
            assert!(!snapshot.idle());
        }
        for status in ["idle", "notLoaded", "systemError"] {
            let snapshot = Snapshot::from_wire(Some(status), true);
            assert!(snapshot.idle() && !snapshot.active());
        }
        assert!(!Snapshot::from_wire(None, false).idle());
        // A completion label is display-only. It must not bypass recovery's
        // separate idle-state and turn checks.
        let done = Snapshot::from_wire(Some("completed"), false);
        assert_eq!(done, Snapshot::Completed);
        assert!(!done.idle() && !done.active());
        for state in ["idle", "notLoaded", "systemError"] {
            assert_ne!(Snapshot::from_wire(Some(state), false), done);
        }
    }
}
