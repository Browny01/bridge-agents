//! Approvals and staged sends: a cell waits here until you answer in Bridge.
//!
//! The waiting cell runs on its own thread, so it simply blocks. The request and its outcome
//! are both journaled (`approval.request`, `approval.settled`), which is how Bridge shows the
//! card on every device and removes it everywhere once answered. Time spent waiting does not
//! count against the cell's time limit.

use crate::journal::Journal;
use anyhow::{Result, bail};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::watch;

/// A waiting request: the answers it accepts and where to deliver one.
type Pending = (Vec<String>, Sender<String>);

#[derive(Default)]
pub struct Approvals {
    pending: Mutex<HashMap<String, Pending>>,
}

pub struct Wait<'a> {
    pub journal: &'a Arc<Journal>,
    pub session: &'a str,
    /// Shown in Bridge: `title`, `description`, `target`, `effect`.
    pub card: Value,
    pub choices: &'a [&'a str],
    pub timeout: Duration,
    /// The answer when nobody responds in time (`deny` for approvals, `send` for staged sends).
    pub on_timeout: &'a str,
    pub cancel: &'a watch::Receiver<bool>,
    /// Milliseconds excluded from the cell's time limit.
    pub paused: &'a AtomicU64,
}

impl Approvals {
    /// Journals a request and blocks until it is answered, times out or the turn is cancelled.
    /// Returns the chosen option (`cancelled` if the turn was stopped).
    pub fn wait(&self, w: Wait<'_>) -> Result<String> {
        self.wait_or(w, &|| None)
    }

    /// Like `wait`, but `settle` can answer on the user's behalf (for example when they hand
    /// the screen back instead of tapping a button).
    pub fn wait_or(&self, w: Wait<'_>, settle: &dyn Fn() -> Option<String>) -> Result<String> {
        let id = uuid::Uuid::new_v4().simple().to_string()[..12].to_string();
        let (tx, rx) = channel();
        self.pending.lock().unwrap().insert(
            id.clone(),
            (w.choices.iter().map(|c| c.to_string()).collect(), tx),
        );
        let started = Instant::now();
        let mut card = w.card;
        card["id"] = json!(id);
        card["choices"] = json!(w.choices);
        card["expires"] = json!(crate::journal::now() + w.timeout.as_millis() as i64);
        card["onTimeout"] = json!(w.on_timeout);
        let appended = w.journal.append(w.session, "approval.request", card);
        let (choice, by) = match appended {
            Err(e) => {
                self.pending.lock().unwrap().remove(&id);
                return Err(e);
            }
            Ok(_) => loop {
                if *w.cancel.borrow() {
                    break ("cancelled".to_string(), "cancel");
                }
                if let Some(c) = settle() {
                    break (c, "you");
                }
                match rx.recv_timeout(Duration::from_millis(150)) {
                    Ok(c) => break (c, "you"),
                    Err(_) if started.elapsed() >= w.timeout => {
                        break (w.on_timeout.to_string(), "timeout");
                    }
                    Err(_) => {}
                }
            },
        };
        self.pending.lock().unwrap().remove(&id);
        w.paused
            .fetch_add(started.elapsed().as_millis() as u64, Ordering::SeqCst);
        w.journal.append(
            w.session,
            "approval.settled",
            json!({ "id": id, "choice": choice, "by": by }),
        )?;
        Ok(choice)
    }

    /// Delivers your answer to the waiting cell.
    pub fn answer(&self, id: &str, choice: &str) -> Result<()> {
        let pending = self.pending.lock().unwrap();
        let Some((choices, tx)) = pending.get(id) else {
            bail!("this request has already been answered or has expired");
        };
        if !choices.iter().any(|c| c == choice) {
            bail!("`{choice}` is not one of {}", choices.join(", "));
        }
        let _ = tx.send(choice.to_string());
        Ok(())
    }

    pub fn is_pending(&self, id: &str) -> bool {
        self.pending.lock().unwrap().contains_key(id)
    }
}

/// Requests that were waiting when the runtime stopped; settled as expired on startup.
pub fn dangling(events: &[crate::journal::Event]) -> Vec<String> {
    let settled: Vec<&str> = events
        .iter()
        .filter(|e| e.kind == "approval.settled")
        .filter_map(|e| e.data["id"].as_str())
        .collect();
    events
        .iter()
        .filter(|e| e.kind == "approval.request")
        .filter_map(|e| e.data["id"].as_str())
        .filter(|id| !settled.contains(id))
        .map(String::from)
        .collect()
}
