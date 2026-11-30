use std::collections::HashMap;

/// Tracks per-session `waiting` transitions so desktop notifications fire
/// strictly once when an agent enters `waiting` (false -> true), never on
/// initial population or repeated polls while still waiting.
#[derive(Debug, Default)]
pub struct WaitingTracker {
    initialized: bool,
    last_waiting: HashMap<String, bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitingEvent {
    pub session_id: String,
    pub server_host: String,
    pub title: String,
    pub agent: String,
}

impl WaitingTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn update<'a, I>(&mut self, server_host: &str, sessions: I) -> Vec<WaitingEvent>
    where
        I: IntoIterator<Item = (&'a str, &'a str, &'a str, bool, bool)>,
    {
        let mut events = Vec::new();
        let mut next_state = HashMap::new();

        for (id, title, agent, waiting, exited) in sessions {
            let key = format!("{server_host}:{id}");
            let is_waiting = waiting && !exited;
            let was_waiting = self.last_waiting.get(&key).copied().unwrap_or(false);
            if self.initialized && is_waiting && !was_waiting {
                events.push(WaitingEvent {
                    session_id: id.to_string(),
                    server_host: server_host.to_string(),
                    title: title.to_string(),
                    agent: agent.to_string(),
                });
            }
            next_state.insert(key, is_waiting);
        }

        // Preserve other servers' keys while replacing this server's snapshot.
        let prefix = format!("{server_host}:");
        self.last_waiting.retain(|k, _| !k.starts_with(&prefix));
        self.last_waiting.extend(next_state);
        self.initialized = true;
        events
    }
}

pub fn send_desktop_notification(ev: &WaitingEvent) {
    let summary = format!("SRV · {} waiting", ev.server_host);
    let body = if ev.title.is_empty() {
        format!("{} is waiting for input", ev.agent)
    } else {
        format!("{} ({}) is waiting for input", ev.title, ev.agent)
    };
    std::thread::spawn(move || {
        let _ = notify_rust::Notification::new()
            .summary(&summary)
            .body(&body)
            .appname("SRV Desktop")
            .timeout(notify_rust::Timeout::Milliseconds(5000))
            .show();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fires_only_on_false_to_true_transition() {
        let mut tracker = WaitingTracker::new();

        // Initial load: even if waiting=true, should NOT fire storm of alerts.
        let first = tracker.update("srv1", [("s1", "API", "claude", true, false)]);
        assert!(first.is_empty());

        // Still waiting: no duplicate notification.
        let second = tracker.update("srv1", [("s1", "API", "claude", true, false)]);
        assert!(second.is_empty());

        // Drops to running, then transitions back to waiting -> fires once.
        assert!(tracker
            .update("srv1", [("s1", "API", "claude", false, false)])
            .is_empty());
        let fired = tracker.update("srv1", [("s1", "API", "claude", true, false)]);
        assert_eq!(fired.len(), 1);
        assert_eq!(fired[0].session_id, "s1");
        assert_eq!(fired[0].title, "API");

        // Exited sessions never trigger waiting notifications.
        let exited = tracker.update("srv1", [("s2", "Done", "codex", true, true)]);
        assert!(exited.is_empty());
    }
}
