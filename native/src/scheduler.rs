//! Runs routines: a timer loop that costs no tokens while waiting, watch checks without the
//! model, zero-token scripts, capsule agent turns, and recordings that compile a successful agent
//! run into a script.

use crate::engine::Engine;
use crate::routines::{self, Routine, State};
use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

/// How often the scheduler looks at the clock. Schedules fire within this of their time.
const TICK: Duration = Duration::from_secs(10);
/// A run missed while the runtime was off is made up if it was due within this long ago.
const CATCH_UP_MS: i64 = 12 * 3_600_000;
/// Agent runs that take longer than this are stopped.
const RUN_LIMIT: Duration = Duration::from_secs(3 * 3600);

fn quiet_reply(text: &str) -> bool {
    let t = text.trim().trim_end_matches('.').to_lowercase();
    t.is_empty() || t == "nothing to report"
}

fn local_time(ms: i64, tz: &jiff::tz::TimeZone) -> String {
    jiff::Timestamp::from_millisecond(ms)
        .map(|t| {
            let z = t.to_zoned_datetime(tz.clone());
            format!(
                "{} {:02}:{:02}",
                z.date(),
                z.datetime().hour(),
                z.datetime().minute()
            )
        })
        .unwrap_or_default()
}

impl Engine {
    fn tz_default(&self) -> Option<&str> {
        self.config.timezone.as_deref()
    }

    pub fn routine_state(&self, id: &str) -> State {
        self.journal
            .kv_get("routines", id)
            .ok()
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default()
    }

    fn save_state(&self, id: &str, st: &State) -> Result<()> {
        self.journal
            .kv_set("routines", id, &routines::state_json(st))
    }

    /// When a routine runs next (epoch ms), if ever.
    fn next_fire(&self, r: &Routine, st: &State, now: i64) -> Option<i64> {
        let when = r.when(self.tz_default(), now).ok()??;
        let base = st.last_fire.unwrap_or(if st.first_seen > 0 {
            st.first_seen
        } else {
            now
        });
        when.schedule.next_after(base, &r.tz(self.tz_default()))
    }

    /// A routine as Bridge and cells see it.
    pub fn routine_row(&self, r: &Routine) -> Result<Value> {
        let now = crate::journal::now();
        let st = self.routine_state(&r.id);
        let tz = r.tz(self.tz_default());
        let description = match r.when(self.tz_default(), now) {
            Ok(Some(w)) => w.description,
            Ok(None) => "When its webhook is called".into(),
            Err(e) => format!("Schedule error: {e}"),
        };
        let next = if r.enabled {
            self.next_fire(r, &st, now).map(|n| n.max(now))
        } else {
            None
        };
        let last = self.journal.runs(&r.id, 1)?.into_iter().next();
        let webhook = r.watch.as_ref().is_some_and(|w| w.webhook).then(|| {
            format!(
                "http://{}/hooks/{}?key={}",
                self.config.listen,
                r.id,
                st.webhook_key.clone().unwrap_or_default()
            )
        });
        Ok(json!({
            "id": r.id,
            "name": r.name,
            "agent": r.agent,
            "when": r.when,
            "description": description,
            "timezone": tz.iana_name(),
            "enabled": r.enabled,
            "prompt": r.prompt,
            "script": r.script,
            "watch": r.watch,
            "next": next,
            "nextLocal": next.map(|n| local_time(n, &tz)),
            "running": self.routines_running.lock().unwrap().contains(&r.id),
            "last": last,
            "recorded": st.recording.is_some(),
            "session": st.session,
            "webhook": webhook,
        }))
    }

    pub fn routine_rows(&self, agent: Option<&str>) -> Result<Vec<Value>> {
        self.routines
            .list()
            .iter()
            .filter(|r| agent.is_none_or(|a| r.agent == a))
            .map(|r| self.routine_row(r))
            .collect()
    }

    /// Reads a schedule back: description and the next three times.
    pub fn preview(&self, when: &str, timezone: Option<&str>) -> Result<Value> {
        let tz = crate::schedule::zone(timezone.or(self.tz_default()));
        let now = crate::journal::now();
        let w = crate::schedule::parse(when, &tz, now)?;
        let mut next = Vec::new();
        let mut at = now;
        for _ in 0..3 {
            match w.schedule.next_after(at, &tz) {
                Some(n) => {
                    next.push(local_time(n, &tz));
                    at = n;
                }
                None => break,
            }
        }
        Ok(json!({ "description": w.description, "next": next, "canonical": w.canonical }))
    }

    /// Starts the background loop. It only reads files and the clock while waiting.
    pub fn spawn_scheduler(self: &Arc<Self>) {
        let _ = self.journal.close_stale_runs();
        let engine = self.clone();
        tokio::spawn(async move {
            loop {
                engine.tick().await;
                tokio::time::sleep(TICK).await;
            }
        });
    }

    /// One pass over every routine (the loop calls this every few seconds).
    pub async fn tick(self: &Arc<Self>) {
        let now = crate::journal::now();
        self.learner_tick(now);
        for r in self.routines.list() {
            if !r.enabled || self.routines_running.lock().unwrap().contains(&r.id) {
                continue;
            }
            let mut st = self.routine_state(&r.id);
            if st.first_seen == 0 {
                st.first_seen = now;
            }
            if r.watch.as_ref().is_some_and(|w| w.webhook) && st.webhook_key.is_none() {
                st.webhook_key = Some(uuid::Uuid::new_v4().simple().to_string());
            }
            // Watchers take their baseline straight away, so the first change is caught.
            let target = r.watch.as_ref().map(|w| format!("{:?}", w));
            if matches!(
                r.watch.as_ref().map(|w| w.kind()),
                Some("url") | Some("file")
            ) && (st.watch.is_none() || st.watch_target != target)
            {
                st.watch_target = target;
                let _ = self.save_state(&r.id, &st);
                let engine = self.clone();
                let r2 = r.clone();
                tokio::spawn(async move {
                    let _ = engine.watch_change(&r2, true).await;
                });
                continue;
            }
            let Some(due) = self.next_fire(&r, &st, now) else {
                let _ = self.save_state(&r.id, &st);
                continue;
            };
            if due > now {
                let _ = self.save_state(&r.id, &st);
                continue;
            }
            st.last_fire = Some(now);
            let _ = self.save_state(&r.id, &st);
            let is_interval = matches!(
                r.when(self.tz_default(), now)
                    .ok()
                    .flatten()
                    .map(|w| w.schedule),
                Some(crate::schedule::Schedule::Every { .. })
            );
            if !is_interval && now - due > CATCH_UP_MS {
                continue; // long missed while off; wait for the next time
            }
            self.trigger(&r.id, json!({ "kind": "schedule", "due": due }));
        }
    }

    /// Runs a routine in the background.
    pub fn trigger(self: &Arc<Self>, id: &str, trigger: Value) {
        let engine = self.clone();
        let id = id.to_string();
        tokio::spawn(async move {
            if let Err(e) = engine.fire(&id, trigger).await {
                eprintln!("routine {id}: {e:#}");
            }
        });
    }

    /// The conversation a routine's results go to (one per routine; each run is a capsule).
    fn routine_session(&self, r: &Routine, st: &mut State) -> Result<String> {
        if let Some(s) = &st.session
            && self.journal.session(s).is_ok()
        {
            self.journal
                .kv_set(s, "capsule.origin", &json!("routine"))?;
            return Ok(s.clone());
        }
        self.journal.agent(&r.agent)?;
        let s = self.journal.create_session(&r.agent)?;
        self.journal
            .kv_set(&s.id, "capsule.origin", &json!("routine"))?;
        self.journal.set_title(&s.id, &format!("⏰ {}", r.name))?;
        st.session = Some(s.id.clone());
        self.save_state(&r.id, st)?;
        Ok(s.id)
    }

    /// Checks a url or file watch. Returns what changed (or `None`). With `baseline`, only
    /// records the current state.
    async fn watch_change(&self, r: &Routine, baseline: bool) -> Result<Option<Value>> {
        let Some(w) = &r.watch else { return Ok(None) };
        let mut st = self.routine_state(&r.id);
        let current = if let Some(url) = &w.url {
            // The same rules as an agent's own fetch, with no one there to approve.
            let resp = crate::host::unattended_client(&self.config.home, &r.agent, url)?
                .get(url)
                .send()
                .await?;
            let body = resp.text().await?;
            let text = if body.trim_start().starts_with('<') {
                crate::host::html_to_text(&body).1
            } else {
                body
            };
            json!(text.chars().take(200_000).collect::<String>())
        } else if let Some(path) = &w.file {
            let path = match path.strip_prefix("~/") {
                Some(rest) => dirs::home_dir().unwrap_or_default().join(rest),
                None => std::path::PathBuf::from(path),
            };
            let mut map = serde_json::Map::new();
            if path.is_file() {
                let m = std::fs::metadata(&path)?;
                map.insert(
                    path.display().to_string(),
                    json!(format!("{:?}:{}", m.modified().ok(), m.len())),
                );
            } else {
                for e in ignore::WalkBuilder::new(&path).build().flatten().take(5000) {
                    if e.file_type().is_some_and(|t| t.is_file())
                        && let Ok(m) = e.metadata()
                    {
                        map.insert(
                            e.path().display().to_string(),
                            json!(format!("{:?}:{}", m.modified().ok(), m.len())),
                        );
                    }
                }
            }
            Value::Object(map)
        } else {
            return Ok(None);
        };
        let previous = st.watch.replace(current.clone());
        self.save_state(&r.id, &st)?;
        if baseline {
            return Ok(None);
        }
        let Some(previous) = previous else {
            return Ok(None);
        };
        if previous == current {
            return Ok(None);
        }
        Ok(Some(match (&previous, &current) {
            (Value::String(a), Value::String(b)) => json!({
                "url": w.url,
                "changes": routines::line_diff(a, b, 80),
            }),
            (Value::Object(a), Value::Object(b)) => {
                let changed: Vec<&String> = b.keys().filter(|k| a.get(*k) != b.get(*k)).collect();
                let removed: Vec<&String> = a.keys().filter(|k| !b.contains_key(*k)).collect();
                json!({ "changed": changed.into_iter().take(100).collect::<Vec<_>>(), "removed": removed.into_iter().take(100).collect::<Vec<_>>() })
            }
            _ => current,
        }))
    }

    /// Runs code for a routine and returns (ok, output text).
    async fn routine_code(
        self: &Arc<Self>,
        session: &str,
        r: &Routine,
        call: &str,
        code: &str,
        input: &Value,
    ) -> Result<(bool, String, Value)> {
        let _lease = self
            .journal
            .try_session_lock(session)?
            .context("the routine conversation is still working")?;
        // Trusted applies to the user's own script and check, never to agent turns.
        let agent = self.agent(&r.agent)?;
        let (_tx, cancel) = tokio::sync::watch::channel(false);
        let prelude = format!("const trigger = {};\n", serde_json::to_string(input)?);
        let crate::engine::CellOutput {
            result, printed, ..
        } = self
            .run_code(
                session,
                &agent,
                call,
                format!("{prelude}{code}"),
                &cancel,
                r.trusted,
            )
            .await?;
        let value: Value = result
            .value
            .as_deref()
            .and_then(|v| serde_json::from_str(v).ok())
            .unwrap_or(Value::Null);
        let mut out = printed;
        match &value {
            Value::Null => {}
            Value::String(s) => {
                if !out.is_empty() && !s.is_empty() {
                    out.push('\n');
                }
                out.push_str(s);
            }
            other => {
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(&serde_json::to_string_pretty(other)?);
            }
        }
        match result.error {
            Some(e) => Ok((false, e, value)),
            None => Ok((true, out, value)),
        }
    }

    /// One run: check the watch, then run the script and/or the agent.
    pub async fn fire(self: &Arc<Self>, id: &str, mut trigger: Value) -> Result<i64> {
        let r = self.routines.get(id)?;
        if !self.routines_running.lock().unwrap().insert(r.id.clone()) {
            return Ok(0); // already running
        }
        let result = self.fire_inner(&r, &mut trigger).await;
        self.routines_running.lock().unwrap().remove(&r.id);
        result
    }

    async fn fire_inner(self: &Arc<Self>, r: &Routine, trigger: &mut Value) -> Result<i64> {
        let mut st = self.routine_state(&r.id);
        let scheduled = trigger["kind"] == "schedule";
        // Watches: decide whether there's anything to do, without the model.
        if scheduled && let Some(w) = &r.watch {
            let change = match w.kind() {
                "url" | "file" => self.watch_change(r, false).await,
                "check" => {
                    let session = self.routine_session(r, &mut st)?;
                    let code = w.check.clone().unwrap_or_default();
                    match self
                        .routine_code(
                            &session,
                            r,
                            &format!("check-{}", crate::journal::now()),
                            &code,
                            &Value::Null,
                        )
                        .await
                    {
                        Ok((true, _, v)) if routines::truthy(&v) => Ok(Some(v)),
                        // A check that prints instead of returning fires on printed output.
                        Ok((true, out, v)) if v.is_null() && !out.trim().is_empty() => {
                            Ok(Some(json!(out)))
                        }
                        Ok((true, _, _)) => Ok(None),
                        Ok((false, e, _)) => Err(anyhow!("check failed: {e}")),
                        Err(e) => Err(e),
                    }
                }
                _ => Ok(None),
            };
            match change {
                Ok(None) => {
                    if st.last_error.take().is_some() {
                        self.save_state(&r.id, &st)?;
                    }
                    return Ok(0);
                }
                Ok(Some(data)) => {
                    trigger["kind"] = json!(w.kind());
                    trigger["data"] = data;
                }
                Err(e) => {
                    // Report a failing watch once, not on every check.
                    let msg = format!("{e:#}");
                    if st.last_error.as_deref() == Some(&msg) {
                        return Ok(0);
                    }
                    st.last_error = Some(msg.clone());
                    self.save_state(&r.id, &st)?;
                    let run = self
                        .journal
                        .run_start(&r.id, "watch", &trigger.to_string())?;
                    self.journal
                        .run_finish(run, "failed", "watch", &msg, 0, 0.0)?;
                    return Ok(run);
                }
            }
        }
        let description = r
            .when(self.tz_default(), crate::journal::now())
            .ok()
            .flatten()
            .map(|w| w.description)
            .unwrap_or_else(|| "on webhook".into());
        let mode = if r.script.is_empty() {
            "agent"
        } else {
            "script"
        };
        let run = self
            .journal
            .run_start(&r.id, mode, trigger["kind"].as_str().unwrap_or(""))?;
        let session = self.routine_session(r, &mut st)?;
        let mut note = String::new();
        if !r.script.is_empty() {
            let outcome = self
                .routine_code(
                    &session,
                    r,
                    &format!("routine-{run}"),
                    &r.script,
                    &trigger["data"],
                )
                .await;
            match outcome {
                Ok((true, out, value)) => {
                    if out.trim().is_empty() {
                        self.journal
                            .run_finish(run, "quiet", "script", "", 0, 0.0)?;
                    } else {
                        self.journal.append(&session, "routine.run", json!({ "routine": r.id, "name": r.name, "run": run, "trigger": trigger, "mode": "script" }))?;
                        self.journal.append(
                            &session,
                            "routine.output",
                            json!({ "routine": r.id, "run": run, "text": out, "ok": true }),
                        )?;
                        // The returned value summarises best; otherwise the first line printed.
                        let summary: String = match &value {
                            Value::String(v) if !v.trim().is_empty() => v.clone(),
                            _ => out.lines().next().unwrap_or("").to_string(),
                        }
                        .chars()
                        .take(200)
                        .collect();
                        self.journal
                            .run_finish(run, "ok", "script", &summary, 0, 0.0)?;
                    }
                    return Ok(run);
                }
                other => {
                    let err = match other {
                        Ok((_, e, _)) => e,
                        Err(e) => format!("{e:#}"),
                    };
                    if r.prompt.trim().is_empty() {
                        self.journal.append(&session, "routine.run", json!({ "routine": r.id, "name": r.name, "run": run, "trigger": trigger, "mode": "script" }))?;
                        self.journal.append(&session, "routine.output", json!({ "routine": r.id, "run": run, "text": format!("The routine's script failed: {err}"), "ok": false }))?;
                        self.journal
                            .run_finish(run, "failed", "script", &err, 0, 0.0)?;
                        return Ok(run);
                    }
                    note = format!(
                        "Its recorded steps failed this time ({err}), so do it step by step."
                    );
                }
            }
        }
        // The agent does it, in a capsule: only this run's context.
        let mode = if r.script.is_empty() {
            "agent"
        } else {
            "script → agent"
        };
        let mut rx = self.journal.subscribe();
        let marker = self.journal.append(&session, "routine.run", json!({ "routine": r.id, "name": r.name, "run": run, "trigger": trigger, "mode": mode }))?;
        self.submit(
            &session,
            &routines::capsule(r, &description, trigger, &note),
        )?;
        let ended = tokio::time::timeout(RUN_LIMIT, async {
            loop {
                match rx.recv().await {
                    Ok(e)
                        if e.session == session
                            && matches!(
                                e.kind.as_str(),
                                "turn.done" | "turn.error" | "turn.cancelled"
                            ) =>
                    {
                        break e.kind;
                    }
                    Ok(_) => {}
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                    Err(_) => break "turn.error".to_string(),
                }
            }
        })
        .await;
        if ended.is_err() {
            self.cancel(&session);
        }
        let status = match ended.as_deref() {
            Ok("turn.done") => "ok",
            _ => "failed",
        };
        let events: Vec<_> = self
            .journal
            .session_events(&session)?
            .into_iter()
            .filter(|e| e.seq > marker.seq)
            .collect();
        let (mut tokens, mut cost) = (0i64, 0.0f64);
        for e in events
            .iter()
            .filter(|e| matches!(e.kind.as_str(), "assistant.message" | "llm.call"))
        {
            let u = &e.data["usage"];
            tokens += ["input", "output", "cache_read", "cache_write"]
                .iter()
                .map(|k| u[k].as_i64().unwrap_or(0))
                .sum::<i64>();
            cost += e.data["cost"].as_f64().unwrap_or(0.0);
        }
        let reply = events
            .iter()
            .rev()
            .find(|e| e.kind == "assistant.message")
            .and_then(|e| e.data["text"].as_str())
            .unwrap_or("")
            .to_string();
        let error = events
            .iter()
            .rev()
            .find(|e| e.kind == "turn.error")
            .and_then(|e| e.data["message"].as_str())
            .map(String::from);
        let status = if status == "ok" && quiet_reply(&reply) {
            "quiet"
        } else {
            status
        };
        let summary: String = error
            .unwrap_or(reply)
            .lines()
            .next()
            .unwrap_or("")
            .chars()
            .take(200)
            .collect();
        self.journal
            .run_finish(run, status, mode, &summary, tokens, cost)?;
        if status != "failed" {
            st = self.routine_state(&r.id);
            st.recording = recording(&events);
            self.save_state(&r.id, &st)?;
        }
        Ok(run)
    }

    /// Turns the last successful agent run into the routine's script (muscle memory). Later runs
    /// replay it with no model calls unless it fails, when the agent takes over.
    pub fn compile_routine(&self, id: &str) -> Result<Routine> {
        let mut r = self.routines.get(id)?;
        let st = self.routine_state(&r.id);
        let Some(script) = st.recording else {
            bail!("run the routine successfully once first; its steps become the script");
        };
        r.script = script;
        self.routines.save(r, "recorded steps")
    }

    /// `POST /hooks/<id>?key=…`: runs a webhook routine with the request body.
    pub fn webhook(self: &Arc<Self>, id: &str, key: &str, body: &str) -> Result<()> {
        let r = self.routines.get(id).context("no such routine")?;
        let st = self.routine_state(&r.id);
        let ok = r.enabled
            && r.watch.as_ref().is_some_and(|w| w.webhook)
            && st
                .webhook_key
                .as_deref()
                .is_some_and(|k| !k.is_empty() && crate::server::ct_eq(k, key));
        if !ok {
            bail!("unknown routine or wrong key");
        }
        let data: Value = serde_json::from_str(body)
            .unwrap_or_else(|_| json!(body.chars().take(20_000).collect::<String>()));
        self.trigger(&r.id, json!({ "kind": "webhook", "data": data }));
        Ok(())
    }
}

/// The steps of a successful agent run as one script: each cell in order, the last value returned.
fn recording(events: &[crate::journal::Event]) -> Option<String> {
    let mut steps = Vec::new();
    for e in events.iter().filter(|e| e.kind == "assistant.message") {
        for call in e.data["calls"].as_array().cloned().unwrap_or_default() {
            let id = call["id"].as_str().unwrap_or("");
            let ok = events
                .iter()
                .any(|r| r.kind == "cell.result" && r.data["call"] == id && r.data["ok"] == true);
            let code = serde_json::from_str::<Value>(call["args"].as_str().unwrap_or("{}"))
                .ok()
                .and_then(|v| v["code"].as_str().map(String::from));
            if let (true, Some(code)) = (ok, code) {
                steps.push(code);
            }
        }
    }
    if steps.is_empty() {
        return None;
    }
    let mut s = format!(
        "// Recorded from a successful run on {}. Each block is one step the agent ran.\nlet result;\n",
        crate::context::civil_date(crate::journal::now())
    );
    for step in steps {
        s.push_str(&format!(
            "result = await (async () => {{\n{}\n}})();\n",
            step.trim()
        ));
    }
    s.push_str("return result;\n");
    Some(s)
}
