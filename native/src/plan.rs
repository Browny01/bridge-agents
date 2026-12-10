//! Plan mode and the task list.
//!
//! `/plan <task>` (typed by the user in Bridge or `bridge chat`, never sent by another agent)
//! puts a conversation in plan mode: the agent may only look (an explicit list of inspection
//! functions) and write its plan with `plan.set`. Everything else is refused, including `sh`,
//! `py`, sub-agents, routines, the browser and the desktop. The mode is derived from durable
//! journal events, so it holds through steers, stops and restarts, and nothing a cell does can
//! turn it off. `/approve` ends it: it records which plan version the user approved, and the
//! next message tells the agent to carry that plan out.
//!
//! The task list (`plan.set/add/done/get`) works in every mode. Each change is a durable
//! `plan.updated {steps: [{text, done}], v, estimate}` event; `estimate` is the size of the
//! first plan, which the governor compares against (a plan that grows well past its estimate
//! is a sign of trouble).

use crate::journal::{Event, Journal};
use anyhow::{Result, bail};
use serde_json::{Value, json};

/// Functions a cell may call in plan mode: they only read (or write the plan).
const ALLOWED: &[&str] = &[
    "print",
    "help",
    "expand",
    "load",
    "fs.read",
    "fs.list",
    "fs.find",
    "fs.grep",
    "fs.view",
    "web.fetch",
    "web.search",
    "memory.search",
    "memory.read",
    "skills.search",
    "skills.list",
    "skills.read",
    "mcp.servers",
    "history.search",
    "history.read",
    "plan.set",
    "plan.add",
    "plan.done",
    "plan.get",
];

/// Whether a cell in plan mode may call `name` with these arguments.
pub fn allowed(name: &str, args: &[Value]) -> bool {
    // memory.profile() reads; memory.profile(text) replaces user.md.
    (name == "memory.profile" && args.first().is_none_or(Value::is_null)) || ALLOWED.contains(&name)
}

/// The refusal a cell gets for anything else.
pub fn refusal(name: &str) -> String {
    format!(
        "plan mode: `{name}` isn't available until the user approves the plan; only look now, and add this step to the plan with plan.add instead"
    )
}

/// The note that leads a message sent in plan mode (on the message, so the cached prefix stays).
pub const MODE_NOTE: &str = "[Plan mode: only look. Reading files, web.fetch/search and memory, skills and history reads work; writes, sh, py, sub-agents and other changes are refused. Save your plan with plan.set([...steps]) and explain it; the user approves it with /approve.]";

/// Kinds that switch plan mode on (`plan.mode {on: true}`) or off (`plan.mode {on: false}`,
/// `plan.approved`).
const SWITCHES: &[&str] = &["plan.mode", "plan.approved"];

/// Whether plan mode is on after these events (a whole session, oldest first).
pub fn active(events: &[Event]) -> bool {
    events
        .iter()
        .rev()
        .find(|e| SWITCHES.contains(&e.kind.as_str()))
        .is_some_and(|e| e.kind == "plan.mode" && e.data["on"] == true)
}

/// `active` for a stored session (reads only the switch events).
pub fn active_in(journal: &Journal, session: &str) -> Result<bool> {
    Ok(journal
        .last_of(session, SWITCHES)?
        .is_some_and(|e| e.kind == "plan.mode" && e.data["on"] == true))
}

/// The newest `plan.updated` data in these events.
pub fn latest(events: &[Event]) -> Option<&Value> {
    events
        .iter()
        .rev()
        .find(|e| e.kind == "plan.updated")
        .map(|e| &e.data)
}

/// The plan as a checklist: `Plan (v3):` then `[x] 1. text` per step.
pub fn checklist(plan: &Value) -> String {
    let steps = plan["steps"].as_array().cloned().unwrap_or_default();
    if steps.is_empty() {
        return "The plan is empty.".into();
    }
    let mut s = format!("Plan (v{}):", plan["v"].as_u64().unwrap_or(1));
    for (i, step) in steps.iter().enumerate() {
        s.push_str(&format!(
            "\n[{}] {}. {}",
            if step["done"] == true { "x" } else { " " },
            i + 1,
            step["text"].as_str().unwrap_or("")
        ));
    }
    s
}

fn step_text(v: &Value) -> Result<String> {
    let t = match v {
        Value::String(s) => s.clone(),
        v => v["text"].as_str().unwrap_or("").to_string(),
    };
    let t: String = t.trim().chars().take(300).collect();
    if t.is_empty() {
        bail!("a plan step needs text");
    }
    Ok(t)
}

/// The next `plan.updated` data for a `plan.*` call on top of `prev` (None = no plan yet), or
/// None for `plan.get`.
pub fn apply(op: &str, args: &[Value], prev: Option<&Value>) -> Result<Option<Value>> {
    let mut steps: Vec<Value> = prev
        .and_then(|p| p["steps"].as_array().cloned())
        .unwrap_or_default();
    match op {
        "plan.get" => return Ok(None),
        "plan.set" => {
            let list = args
                .first()
                .and_then(Value::as_array)
                .ok_or_else(|| anyhow::anyhow!("plan.set([steps]): a list of step texts"))?;
            if list.len() > 50 {
                bail!("a plan has at most 50 steps");
            }
            steps = list
                .iter()
                .map(|v| {
                    Ok(json!({ "text": step_text(v)?, "done": v.get("done").and_then(Value::as_bool).unwrap_or(false) }))
                })
                .collect::<Result<_>>()?;
        }
        "plan.add" => {
            if steps.len() >= 50 {
                bail!("a plan has at most 50 steps");
            }
            let text = step_text(args.first().unwrap_or(&Value::Null))?;
            steps.push(json!({ "text": text, "done": false }));
        }
        "plan.done" => {
            let which = args.first().unwrap_or(&Value::Null);
            let i = match which {
                Value::Number(n) => n
                    .as_u64()
                    .filter(|n| *n >= 1 && (*n as usize) <= steps.len())
                    .map(|n| n as usize - 1),
                Value::String(t) => {
                    let t = t.to_lowercase();
                    steps.iter().position(|s| {
                        s["text"]
                            .as_str()
                            .is_some_and(|x| x.to_lowercase().contains(&t))
                    })
                }
                _ => None,
            };
            let Some(i) = i else {
                bail!("plan.done(n | text): no step {which} in the plan");
            };
            steps[i]["done"] = json!(true);
        }
        other => bail!(
            "unknown function `{other}`; the plan functions are plan.set, plan.add, plan.done and plan.get"
        ),
    }
    let v = prev.and_then(|p| p["v"].as_u64()).unwrap_or(0) + 1;
    // The size of the first plan is its estimate; a fresh plan.set starts a new one.
    let estimate = match (op, prev) {
        ("plan.set", _) | (_, None) => steps.len() as u64,
        (_, Some(p)) => p["estimate"].as_u64().unwrap_or(steps.len() as u64),
    };
    Ok(Some(
        json!({ "steps": steps, "v": v, "estimate": estimate }),
    ))
}

/// Whether a plan grew past its estimate: more than 1.5× the steps of its first version and at
/// least 3 more (architecture §4.4).
pub fn grew_past_estimate(plan: &Value) -> bool {
    let n = plan["steps"].as_array().map_or(0, Vec::len) as u64;
    let est = plan["estimate"].as_u64().unwrap_or(n);
    n * 2 > est * 3 && n >= est + 3
}

/// A plan-mode command typed by the user.
#[derive(Debug, PartialEq)]
pub enum Command {
    /// `/plan <task>`
    Plan(String),
    /// `/approve [message]`
    Approve(String),
}

/// Reads `/plan …` or `/approve …` at the start of a message.
pub fn command(text: &str) -> Option<Command> {
    let t = text.trim_start();
    let word = |name: &str| -> Option<String> {
        let rest = t.strip_prefix(name)?;
        if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
            return None;
        }
        Some(rest.trim().to_string())
    };
    word("/plan")
        .map(Command::Plan)
        .or_else(|| word("/approve").map(Command::Approve))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(kind: &str, data: Value) -> Event {
        Event {
            seq: 0,
            session: "s".into(),
            kind: kind.into(),
            data,
            at: 0,
        }
    }

    #[test]
    fn the_mode_follows_the_last_switch() {
        let mut e = vec![ev("user.message", json!({"text": "hi"}))];
        assert!(!active(&e));
        e.push(ev("plan.mode", json!({"on": true})));
        e.push(ev("plan.updated", json!({"steps": [], "v": 1})));
        e.push(ev("turn.cancelled", json!({})));
        assert!(active(&e), "a stop doesn't end plan mode");
        e.push(ev("plan.approved", json!({"v": 1})));
        assert!(!active(&e));
    }

    #[test]
    fn plan_operations_version_and_check_off() {
        let p = apply(
            "plan.set",
            &[json!(["read code", {"text": "fix bug"}])],
            None,
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            (p["v"].as_u64(), p["estimate"].as_u64()),
            (Some(1), Some(2))
        );
        let p2 = apply("plan.add", &[json!("run tests")], Some(&p))
            .unwrap()
            .unwrap();
        let p3 = apply("plan.done", &[json!(1)], Some(&p2)).unwrap().unwrap();
        let p4 = apply("plan.done", &[json!("TESTS")], Some(&p3))
            .unwrap()
            .unwrap();
        assert_eq!(p4["v"], 4);
        assert_eq!(p4["estimate"], 2);
        assert_eq!(
            checklist(&p4),
            "Plan (v4):\n[x] 1. read code\n[ ] 2. fix bug\n[x] 3. run tests"
        );
        assert!(apply("plan.done", &[json!(9)], Some(&p4)).is_err());
        assert!(apply("plan.add", &[json!("  ")], Some(&p4)).is_err());
        assert!(apply("plan.get", &[], Some(&p4)).unwrap().is_none());
    }

    #[test]
    fn growth_past_the_estimate_needs_half_again_and_three_more() {
        let plan =
            |n: usize, est: u64| json!({ "steps": vec![json!({"text": "x"}); n], "estimate": est });
        assert!(!grew_past_estimate(&plan(4, 2)), "only 2 more");
        assert!(grew_past_estimate(&plan(5, 2)));
        assert!(!grew_past_estimate(&plan(13, 10)), "not 1.5×");
        assert!(grew_past_estimate(&plan(16, 10)));
    }

    #[test]
    fn commands_and_the_allow_list() {
        assert_eq!(
            command("/plan fix it"),
            Some(Command::Plan("fix it".into()))
        );
        assert_eq!(command("/approve"), Some(Command::Approve(String::new())));
        assert_eq!(command("/planet"), None);
        assert_eq!(command("/etc/hosts is broken"), None);
        assert!(allowed("fs.read", &[]));
        assert!(allowed("memory.profile", &[]));
        assert!(!allowed("memory.profile", &[json!("new text")]));
        for denied in [
            "fs.write",
            "fs.edit",
            "sh",
            "py",
            "store",
            "agent.spawn",
            "routines.run",
            "desktop.native",
            "browser.open",
            "web.request",
            "mcp.call",
            "llm",
            "skills.code",
        ] {
            assert!(!allowed(denied, &[]), "{denied}");
        }
    }
}
