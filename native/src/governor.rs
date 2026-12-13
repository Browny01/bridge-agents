//! The compute governor (version 1): picks the model and reasoning effort for each step.
//!
//! An agent has a ladder of rungs, cheapest first: its cheaper tiers, then its own model, then
//! that model at higher effort. Each step starts where the agent's dial says and climbs one rung
//! for each sign of trouble observed in the current turn:
//!
//! - two failed steps in a row
//! - a failed check (an `expect`, a test run, a verification)
//! - the same step repeated, or a screen action refused as a loop
//! - you stepped in mid-turn, or your message corrects the last answer
//! - the task running much longer than a routine one
//! - the plan growing well past its first estimate (`plan::grew_past_estimate`)
//!
//! Escalation lasts until the turn ends; the next turn starts cheap again. Every change is
//! journaled with a one-line reason, so routing is explainable. The learned, per-user routing
//! (a contextual bandit) and consult-at-checkpoints come after 1.0.

use crate::journal::Event;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::LazyLock;

/// How the agent trades cost for quality.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Dial {
    /// Cheapest tier at low effort; climbs only when something goes wrong.
    Cheap,
    /// Cheapest tier at the provider's usual effort (the default).
    #[default]
    Balanced,
    /// The agent's own model at high effort, every step.
    Best,
}

impl Dial {
    pub fn parse(s: &str) -> Option<Dial> {
        match s.trim().to_lowercase().as_str() {
            "cheap" | "low" | "economy" => Some(Dial::Cheap),
            "balanced" | "auto" | "default" => Some(Dial::Balanced),
            "best" | "high" | "max" | "quality" => Some(Dial::Best),
            _ => None,
        }
    }
}

/// An agent's compute settings: cheaper models to try first, and the dial.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Policy {
    /// `provider/model` refs, cheapest first. The agent's own model is the top tier.
    #[serde(default)]
    pub tiers: Vec<String>,
    #[serde(default)]
    pub dial: Dial,
}

impl Policy {
    /// From an agent's `meta.compute` (set in runtime.toml or by Bridge).
    pub fn from_meta(meta: &Value) -> Policy {
        let c = &meta["compute"];
        Policy {
            tiers: c["tiers"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|t| t.as_str())
                        .filter(|t| !t.trim().is_empty())
                        .map(String::from)
                        .collect()
                })
                .unwrap_or_default(),
            dial: c["dial"].as_str().and_then(Dial::parse).unwrap_or_default(),
        }
    }
}

/// One step's choice.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Route {
    /// `provider/model`.
    pub model: String,
    /// Reasoning effort, for providers that take one.
    pub effort: Option<String>,
    /// Position on the ladder (0 = cheapest) and its length.
    pub rung: usize,
    pub rungs: usize,
    /// Why this rung, in plain English.
    pub reason: String,
}

impl Route {
    pub fn describe(&self) -> String {
        let model = self
            .model
            .split_once('/')
            .map(|x| x.1)
            .unwrap_or(&self.model);
        match &self.effort {
            Some(e) => format!("{model} ({e} effort): {}", self.reason),
            None => format!("{model}: {}", self.reason),
        }
    }
}

const EFFORTS: [&str; 3] = ["low", "medium", "high"];

/// The rungs for an agent: (model, effort), cheapest first.
pub fn ladder(
    policy: &Policy,
    model: &str,
    base_effort: Option<&str>,
    takes_effort: bool,
) -> Vec<(String, Option<String>)> {
    let mut models: Vec<String> = policy
        .tiers
        .iter()
        .filter(|t| t.as_str() != model)
        .cloned()
        .collect();
    models.dedup();
    let base = base_effort
        .filter(|e| EFFORTS.contains(e))
        .unwrap_or("medium");
    let start_effort = match policy.dial {
        Dial::Cheap => "low",
        Dial::Balanced => base,
        Dial::Best => "high",
    };
    let effort = |e: &str| takes_effort.then(|| e.to_string());
    let mut rungs: Vec<(String, Option<String>)> = Vec::new();
    if policy.dial != Dial::Best {
        for m in &models {
            rungs.push((m.clone(), effort(start_effort)));
        }
    }
    let first = EFFORTS.iter().position(|e| *e == start_effort).unwrap_or(1);
    if takes_effort {
        for e in &EFFORTS[first..] {
            rungs.push((model.to_string(), effort(e)));
        }
    } else {
        rungs.push((model.to_string(), None));
    }
    rungs
}

static CORRECTION: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"(?i)^\s*(no\b|nope|wrong|that'?s (not|wrong)|not (right|what)|didn'?t work|doesn'?t work|still (broken|wrong|failing|not)|try again|you (missed|forgot|broke))").unwrap()
});

static FAILED_CHECK: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r#"(?m)(✗ expected|"error":"expected |test result: FAILED|^FAILED |\d+ failed|AssertionError|assertion .* failed|Tests:\s+\d+ failed)"#).unwrap()
});

const LOOPED: [&str; 2] = [
    "tried twice on this same screen",
    "was already done on this screen",
];

/// Steps in a turn before it counts as long for a routine (cheap) rung.
const LONG_TURN: usize = 10;

/// Chooses the rung for the next step from the events of the current turn.
pub fn route(rungs: &[(String, Option<String>)], turn: &[Event]) -> Route {
    let last = rungs.len().saturating_sub(1);
    let mut rung = 0usize;
    let mut reason = String::from("routine step");
    let climb = |rung: &mut usize, why: &str, reason: &mut String| {
        if *rung < last {
            *rung += 1;
            *reason = why.to_string();
        }
    };
    let mut errors_in_row = 0;
    let mut steps = 0;
    let mut long_counted = false;
    let mut plan_counted = false;
    let mut last_code: Option<String> = None;
    let mut seen_reply = false;
    for (i, e) in turn.iter().enumerate() {
        match e.kind.as_str() {
            "user.message" => {
                let text = e.data["text"].as_str().unwrap_or("");
                if seen_reply {
                    climb(&mut rung, "you stepped in", &mut reason);
                } else if i == 0 && CORRECTION.is_match(text) {
                    climb(&mut rung, "you corrected the last answer", &mut reason);
                }
            }
            "assistant.message" => {
                seen_reply = true;
                steps += 1;
                // What the calls do, not their ids (every call gets a new id).
                let code = e.data["calls"]
                    .as_array()
                    .map(|c| {
                        c.iter()
                            .map(|c| format!("{}\u{1f}{}", c["name"], c["args"]))
                            .collect::<Vec<_>>()
                            .join("\u{1e}")
                    })
                    .unwrap_or_default();
                if e.data["calls"].as_array().is_some_and(|c| !c.is_empty()) {
                    if last_code.as_deref() == Some(code.as_str()) {
                        climb(&mut rung, "it repeated the same step", &mut reason);
                    }
                    last_code = Some(code);
                }
                if steps >= LONG_TURN && !long_counted {
                    long_counted = true;
                    climb(
                        &mut rung,
                        "the task is taking longer than a routine one",
                        &mut reason,
                    );
                }
            }
            "plan.updated" if !plan_counted && crate::plan::grew_past_estimate(&e.data) => {
                plan_counted = true;
                climb(&mut rung, "the plan grew past its estimate", &mut reason);
            }
            "cell.result" => {
                let content = e.data["content"].as_str().unwrap_or("");
                if LOOPED.iter().any(|l| content.contains(l)) {
                    climb(&mut rung, "an action was going in circles", &mut reason);
                    errors_in_row = 0;
                } else if FAILED_CHECK.is_match(content) {
                    climb(&mut rung, "a check failed", &mut reason);
                    errors_in_row = 0;
                } else if e.data["ok"] == false {
                    errors_in_row += 1;
                    if errors_in_row >= 2 {
                        climb(&mut rung, "two steps failed in a row", &mut reason);
                        errors_in_row = 0;
                    }
                } else {
                    errors_in_row = 0;
                }
            }
            _ => {}
        }
    }
    let (model, effort) = rungs.get(rung).cloned().unwrap_or_default();
    if rung == 0 && rungs.len() == 1 {
        reason = "the agent's model".into();
    }
    Route {
        model,
        effort,
        rung,
        rungs: rungs.len(),
        reason,
    }
}

/// The events of the turn in progress (after the last finished turn).
pub fn current_turn(events: &[Event]) -> &[Event] {
    let start = events
        .iter()
        .rposition(|e| {
            matches!(
                e.kind.as_str(),
                "turn.done" | "turn.error" | "turn.cancelled"
            )
        })
        .map(|i| i + 1)
        .unwrap_or(0);
    // A routine run is a capsule of its own.
    let start = events[start..]
        .iter()
        .rposition(|e| e.kind == "routine.run")
        .map(|i| start + i)
        .unwrap_or(start);
    &events[start..]
}

/// The journal entry for a route change.
pub fn record(route: &Route) -> Value {
    json!({
        "model": route.model,
        "effort": route.effort,
        "rung": route.rung,
        "rungs": route.rungs,
        "reason": route.reason,
        "text": route.describe(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(kind: &str, data: Value) -> Event {
        Event {
            seq: 1,
            session: "s".into(),
            kind: kind.into(),
            data,
            at: 0,
        }
    }

    fn rungs() -> Vec<(String, Option<String>)> {
        ladder(
            &Policy {
                tiers: vec!["cheap/mini".into()],
                dial: Dial::Balanced,
            },
            "big/model",
            Some("medium"),
            true,
        )
    }

    #[test]
    fn ladders_follow_the_dial() {
        let r = rungs();
        assert_eq!(
            r,
            vec![
                ("cheap/mini".into(), Some("medium".into())),
                ("big/model".into(), Some("medium".into())),
                ("big/model".into(), Some("high".into())),
            ]
        );
        let best = ladder(
            &Policy {
                tiers: vec!["cheap/mini".into()],
                dial: Dial::Best,
            },
            "big/model",
            Some("medium"),
            true,
        );
        assert_eq!(best, vec![("big/model".into(), Some("high".into()))]);
        let cheap = ladder(
            &Policy {
                tiers: vec![],
                dial: Dial::Cheap,
            },
            "big/model",
            None,
            true,
        );
        assert_eq!(cheap.len(), 3);
        assert_eq!(cheap[0].1.as_deref(), Some("low"));
        let plain = ladder(&Policy::default(), "local/llama", None, false);
        assert_eq!(plain, vec![("local/llama".into(), None)]);
        let p = Policy::from_meta(&json!({"compute": {"tiers": ["a/b", ""], "dial": "best"}}));
        assert_eq!(p.tiers, vec!["a/b"]);
        assert_eq!(p.dial, Dial::Best);
    }

    #[test]
    fn trouble_climbs_the_ladder_with_reasons() {
        let r = rungs();
        let start = vec![ev("user.message", json!({"text": "fix the build"}))];
        let first = route(&r, &start);
        assert_eq!((first.rung, first.model.as_str()), (0, "cheap/mini"));
        assert_eq!(first.reason, "routine step");

        let mut t = start.clone();
        let call = |code: &str| {
            ev(
                "assistant.message",
                json!({"calls": [{"id": "x", "name": "run", "args": code}]}),
            )
        };
        t.push(call("a"));
        t.push(ev(
            "cell.result",
            json!({"ok": false, "content": "[error] boom"}),
        ));
        assert_eq!(route(&r, &t).rung, 0, "one failure is normal");
        t.push(call("b"));
        t.push(ev(
            "cell.result",
            json!({"ok": false, "content": "[error] boom again"}),
        ));
        let up = route(&r, &t);
        assert_eq!((up.rung, up.model.as_str()), (1, "big/model"));
        assert_eq!(up.reason, "two steps failed in a row");
        assert_eq!(
            up.describe(),
            "model (medium effort): two steps failed in a row"
        );

        t.push(call("c"));
        t.push(ev(
            "cell.result",
            json!({"ok": true, "content": "test result: FAILED. 3 passed; 1 failed"}),
        ));
        let top = route(&r, &t);
        assert_eq!((top.rung, top.effort.as_deref()), (2, Some("high")));
        assert_eq!(top.reason, "a check failed");
        // It never goes past the top.
        t.push(call("c"));
        assert_eq!(route(&r, &t).rung, 2);
    }

    #[test]
    fn a_plan_that_grows_past_its_estimate_escalates_once() {
        let r = rungs();
        let plan = |n: usize| {
            ev(
                "plan.updated",
                json!({"steps": vec![json!({"text": "x"}); n], "v": n, "estimate": 2}),
            )
        };
        let mut t = vec![ev("user.message", json!({"text": "go"})), plan(2), plan(4)];
        assert_eq!(route(&r, &t).rung, 0, "two more steps is normal");
        t.push(plan(5));
        let up = route(&r, &t);
        assert_eq!(
            (up.rung, up.reason.as_str()),
            (1, "the plan grew past its estimate")
        );
        t.push(plan(6));
        assert_eq!(route(&r, &t).rung, 1, "it counts once per turn");
    }

    #[test]
    fn corrections_steers_loops_and_long_turns_escalate() {
        let r = rungs();
        let corrected = vec![ev(
            "user.message",
            json!({"text": "No, that's wrong — use the other file"}),
        )];
        assert_eq!(
            route(&r, &corrected).reason,
            "you corrected the last answer"
        );
        // Providers give every call a new id; the same code is still the same step.
        let call = |id: &str| {
            ev(
                "assistant.message",
                json!({"calls": [{"id": id, "name": "run", "args": "same"}]}),
            )
        };
        let repeated = vec![
            ev("user.message", json!({"text": "go"})),
            call("call_a1"),
            ev("cell.result", json!({"ok": true, "content": "ok"})),
            call("call_b2"),
        ];
        assert_eq!(route(&r, &repeated).reason, "it repeated the same step");
        let steered = vec![
            ev("user.message", json!({"text": "go"})),
            ev(
                "assistant.message",
                json!({"calls": [{"id": "1", "name": "run", "args": "a"}]}),
            ),
            ev("user.message", json!({"text": "actually use metric units"})),
        ];
        assert_eq!(route(&r, &steered).reason, "you stepped in");
        let looped = vec![
            ev("user.message", json!({"text": "go"})),
            ev(
                "cell.result",
                json!({"ok": false, "content": "click \"Next\" was tried twice on this same screen"}),
            ),
        ];
        assert_eq!(route(&r, &looped).reason, "an action was going in circles");
        let mut long = vec![ev("user.message", json!({"text": "go"}))];
        for i in 0..10 {
            long.push(ev(
                "assistant.message",
                json!({"calls": [{"id": "1", "name": "run", "args": i.to_string()}]}),
            ));
            long.push(ev("cell.result", json!({"ok": true, "content": "fine"})));
        }
        assert_eq!(
            route(&r, &long).reason,
            "the task is taking longer than a routine one"
        );
        // A new turn starts cheap again.
        let mut next = long.clone();
        next.push(ev("turn.done", json!({})));
        next.push(ev(
            "user.message",
            json!({"text": "thanks, now the next one"}),
        ));
        assert_eq!(route(&r, current_turn(&next)).rung, 0);
    }
}
