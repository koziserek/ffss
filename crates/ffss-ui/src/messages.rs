//! What the status line said, kept while the app is open.
//!
//! The status line shows one message, and the next one takes its place:
//! a message that came while the user looked elsewhere was lost. Every
//! message is kept here as well, with the time it came at, and the Issues
//! pane lists them (see [`crate::checks`]).
//!
//! They are kept for the session and not in the project: they say what
//! this copy of the app did, and are of no use to another one. The last
//! [`KEPT`] are kept. A message said again right after itself, such as a
//! key held down, is counted and not listed again.

use std::collections::VecDeque;

/// How many messages are kept; the oldest go first.
pub const KEPT: usize = 200;

/// One message of the status line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    /// When it came, or came last, as the time of day here: `21:06:12`.
    pub at: String,
    pub text: String,
    pub error: bool,
    /// How often it came in a row.
    pub times: usize,
}

impl Message {
    /// The message as a line of text, as it is copied.
    pub fn line(&self) -> String {
        let error = if self.error { "error: " } else { "" };
        let times = match self.times {
            1 => String::new(),
            n => format!(" (×{n})"),
        };
        format!("{} {error}{}{times}", self.at, self.text)
    }
}

/// The messages of this session, oldest first.
#[derive(Debug, Default)]
pub struct Messages {
    list: VecDeque<Message>,
}

impl Messages {
    /// Keeps a message that came now.
    pub fn add(&mut self, text: &str, error: bool) {
        let now = chrono::Local::now().format("%H:%M:%S").to_string();
        self.add_at(now, text, error);
    }

    fn add_at(&mut self, at: String, text: &str, error: bool) {
        match self.list.back_mut() {
            Some(last) if last.text == text && last.error == error => {
                last.times += 1;
                last.at = at;
            }
            _ => {
                self.list.push_back(Message {
                    at,
                    text: text.to_owned(),
                    error,
                    times: 1,
                });
                if self.list.len() > KEPT {
                    self.list.pop_front();
                }
            }
        }
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// The messages, the newest first.
    pub fn newest_first(&self) -> impl Iterator<Item = &Message> {
        self.list.iter().rev()
    }

    pub fn clear(&mut self) {
        self.list.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_said_again_is_counted_and_the_oldest_go() {
        let mut m = Messages::default();
        m.add_at("10:00:00".into(), "Zoom stays at 100 %", false);
        m.add_at("10:00:01".into(), "Zoom stays at 100 %", false);
        m.add_at("10:00:02".into(), "Zoom stays at 100 %", true);
        m.add_at("10:00:03".into(), "Saved", false);
        let lines: Vec<String> = m.newest_first().map(Message::line).collect();
        assert_eq!(
            lines,
            [
                "10:00:03 Saved",
                "10:00:02 error: Zoom stays at 100 %",
                "10:00:01 Zoom stays at 100 % (×2)",
            ]
        );
        for i in 0..KEPT + 5 {
            m.add_at("11:00:00".into(), &format!("message {i}"), false);
        }
        assert_eq!(m.len(), KEPT);
        assert_eq!(m.newest_first().last().unwrap().text, "message 5");
        m.clear();
        assert!(m.is_empty());
    }
}
