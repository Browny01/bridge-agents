//! Settings → Usage: the tokens Bridge counted per provider and model, and the limits each
//! provider really reports. Nothing is estimated: a provider that reports no limit gets
//! `limits: null` and a note saying so.
//!
//! What providers expose (checked against their CLIs and APIs, December 2026):
//! - Codex: `codex app-server` answers `account/rateLimits/read` with the 5-hour (300 min) and
//!   weekly (10080 min) windows: percent used and reset time, plus plan and credits.
//! - Claude Code: `rate_limit_event` lines in its stream-json output, during a reply. Bridge
//!   keeps the latest per window, so they appear after Claude Code has answered in Bridge.
//! - OpenRouter: `GET /api/v1/key` reports the key's credit limit, what is used and left, its
//!   reset period, and spend today, this week and this month (USD).
//! - OpenAI, Anthropic and xAI API keys, Grok Build and OpenCode: no usage or limit read with
//!   the credentials Bridge holds (organization usage APIs need admin keys).
use super::*;
use crate::{engine::Engine, journal::Journal};

const DAY: i64 = 86_400_000;
/// Days of counted usage in the report.
pub const DAYS: i64 = 30;
pub const NOT_REPORTED: &str = "Not reported by provider";

fn window_label(minutes: i64) -> String {
    match minutes {
        300 => "5-hour".into(),
        10080 => "Weekly".into(),
        1440 => "Daily".into(),
        m if m > 0 && m % 1440 == 0 => format!("{}-day", m / 1440),
        m if m > 0 && m % 60 == 0 => format!("{}-hour", m / 60),
        m if m > 0 => format!("{m}-minute"),
        _ => "Usage window".into(),
    }
}

/// Codex's `account/rateLimits/read` result as report windows.
pub fn codex_limits(result: &Value) -> Value {
    let snapshot = &result["rateLimits"];
    let windows: Vec<Value> = ["primary", "secondary"]
        .iter()
        .filter_map(|k| snapshot[*k].as_object())
        .map(|w| {
            let minutes = w
                .get("windowDurationMins")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            json!({
                "label": window_label(minutes),
                "windowMinutes": (minutes > 0).then_some(minutes),
                "usedPercent": w.get("usedPercent").and_then(Value::as_f64),
                "resetsAt": w.get("resetsAt").and_then(Value::as_i64).map(|s| s * 1000),
            })
        })
        .collect();
    let credits = &snapshot["credits"];
    json!({
        "source": "Codex account",
        "asOf": crate::journal::now(),
        "plan": snapshot["planType"].as_str(),
        "windows": windows,
        "credits": if credits["hasCredits"] == true || credits["unlimited"] == true {
            json!({
                "unlimited": credits["unlimited"] == true,
                "remaining": credits["balance"].as_str().and_then(|b| b.parse::<f64>().ok()),
                "unit": "credits",
            })
        } else {
            Value::Null
        },
    })
}

/// Saves Claude Code's latest `rate_limit_info` per window (`five_hour`, `seven_day`, …).
pub fn remember_claude(journal: &Journal, events: &[Value]) -> Result<()> {
    const KEY: &str = "provider.claude-code.limits";
    let mut all: serde_json::Map<String, Value> = journal
        .preference(KEY)?
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let now = crate::journal::now();
    for info in events {
        let kind = info["rateLimitType"].as_str().unwrap_or("unknown");
        if kind.len() > 40 || !kind.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            continue;
        }
        let mut keep = serde_json::Map::new();
        for field in ["status", "resetsAt", "utilization", "rateLimitType"] {
            if let Some(v) = info.get(field).filter(|v| !v.is_null()) {
                keep.insert(field.into(), v.clone());
            }
        }
        keep.insert("seen".into(), json!(now));
        all.insert(kind.into(), Value::Object(keep));
    }
    journal.set_preference(KEY, &Value::Object(all).to_string())
}

/// Saved Claude Code windows as report windows, or `None` before Claude Code has answered.
pub fn claude_limits(saved: &Value) -> Option<Value> {
    let map = saved.as_object().filter(|m| !m.is_empty())?;
    let label = |kind: &str| match kind {
        "five_hour" => "5-hour".to_string(),
        "seven_day" => "Weekly".to_string(),
        "seven_day_opus" => "Weekly (Opus)".to_string(),
        "seven_day_sonnet" => "Weekly (Sonnet)".to_string(),
        "overage" => "Extra usage".to_string(),
        other => other.replace('_', " "),
    };
    let order = |kind: &str| match kind {
        "five_hour" => 0,
        "seven_day" => 1,
        "seven_day_sonnet" => 2,
        "seven_day_opus" => 3,
        _ => 4,
    };
    let mut kinds: Vec<&String> = map.keys().collect();
    kinds.sort_by_key(|k| (order(k), (*k).clone()));
    let windows: Vec<Value> = kinds
        .iter()
        .map(|kind| {
            let w = &map[*kind];
            // Claude Code reports utilization as a fraction (0.42); accept a percent as well.
            let used = w["utilization"]
                .as_f64()
                .map(|u| if u <= 1.0 { u * 100.0 } else { u });
            json!({
                "label": label(kind),
                "usedPercent": used,
                "status": w["status"].as_str(),
                "resetsAt": w["resetsAt"].as_i64().map(|s| if s < 100_000_000_000 { s * 1000 } else { s }),
            })
        })
        .collect();
    let seen = map.values().filter_map(|w| w["seen"].as_i64()).max();
    Some(json!({"source": "Claude Code replies in Bridge", "asOf": seen, "windows": windows}))
}

/// OpenRouter's `GET /key` data: credit limit, used and remaining, and spend periods (USD).
pub fn openrouter_limits(key: &Value) -> Value {
    let d = &key["data"];
    json!({
        "source": "OpenRouter key",
        "asOf": crate::journal::now(),
        "windows": [],
        "credits": {
            "unit": "USD",
            "used": d["usage"].as_f64(),
            "limit": d["limit"].as_f64(),
            "remaining": d["limit_remaining"].as_f64(),
            "resets": d["limit_reset"].as_str(),
            "unlimited": d["limit"].is_null(),
        },
        "spend": {
            "day": d["usage_daily"].as_f64(),
            "week": d["usage_weekly"].as_f64(),
            "month": d["usage_monthly"].as_f64(),
        },
        "freeTier": d["is_free_tier"].as_bool(),
    })
}

/// Limits for one provider row: `Ok(None)` means the provider reports none.
async fn limits(engine: &Engine, p: &ProviderConfig) -> Result<Option<Value>> {
    match p.id.as_str() {
        "codex" if p.kind == ProviderKind::Cli => {
            ensure!(
                cli::is_enabled(engine, "codex"),
                "Turn on Codex in Settings → Providers to read its limits"
            );
            cli::codex_limits(engine).await.map(Some)
        }
        "claude-code" if p.kind == ProviderKind::Cli => {
            let saved: Value = engine
                .journal
                .preference("provider.claude-code.limits")?
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_default();
            claude_limits(&saved).map(Some).ok_or_else(|| {
                anyhow::anyhow!("Claude Code reports its limits during a reply. None yet")
            })
        }
        "openrouter" => {
            let Some(a) = managed(p) else {
                return Ok(None);
            };
            let key = credential(&engine.config.home, p)?
                .0
                .context("Add an OpenRouter key to read its credits")?;
            Ok(Some(openrouter_limits(&get(a, "/key", Some(&key)).await?)))
        }
        _ => Ok(None),
    }
}

/// Counted usage rows for the report: one per day and `provider/model`.
pub fn counted(journal: &Journal, now: i64) -> Result<Vec<Value>> {
    let since = (now / DAY - (DAYS - 1)) * DAY;
    Ok(journal
        .usage_by_day_model(since)?
        .into_iter()
        .map(|u| {
            let (provider, model) = u.model.split_once('/').unwrap_or(("", u.model.as_str()));
            json!({
                "day": u.day,
                "provider": provider,
                "model": model,
                "calls": u.calls,
                "input": u.input,
                "cached": u.cached,
                "output": u.output,
                "cost": u.cost,
            })
        })
        .collect())
}

/// `providers.usage`: every provider with its reported limits, and Bridge's counted tokens.
pub async fn report(engine: &Engine) -> Result<Value> {
    let now = crate::journal::now();
    let rows = catalog(engine)?;
    let reads = engine.config.providers.iter().map(|p| limits(engine, p));
    let results = futures_util::future::join_all(reads).await;
    let providers: Vec<Value> = rows
        .into_iter()
        .zip(results)
        .map(|(row, limits)| {
            let (limits, note) = match limits {
                Ok(Some(v)) => (v, Value::Null),
                Ok(None) => (Value::Null, json!(NOT_REPORTED)),
                Err(e) => (Value::Null, json!(redact(&e.to_string()))),
            };
            json!({
                "id": row["id"],
                "name": row["name"].as_str().or(row["id"].as_str()),
                "kind": row["kind"],
                "connected": row["connected"],
                "limits": limits,
                "note": note,
            })
        })
        .collect();
    Ok(json!({
        "now": now,
        "days": DAYS,
        "since": (now / DAY - (DAYS - 1)) * DAY,
        "rows": counted(&engine.journal, now)?,
        "providers": providers,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_windows_come_from_the_app_server_snapshot() {
        // The shape `codex app-server` 0.177 returns (account id left out).
        let r = json!({"ordinaryUsageAllowed":true,"rateLimits":{"limitId":"codex","primary":{"usedPercent":12,"windowDurationMins":300,"resetsAt":1797316713},"secondary":{"usedPercent":35,"windowDurationMins":10080,"resetsAt":1797706812},"credits":{"hasCredits":false,"unlimited":false,"balance":"0"},"planType":"plus"}});
        let v = codex_limits(&r);
        assert_eq!(v["plan"], "plus");
        assert_eq!(v["windows"][0]["label"], "5-hour");
        assert_eq!(v["windows"][0]["usedPercent"], 12.0);
        assert_eq!(v["windows"][0]["resetsAt"], 1797316713000i64);
        assert_eq!(v["windows"][1]["label"], "Weekly");
        assert_eq!(v["windows"][1]["usedPercent"], 35.0);
        assert!(v["credits"].is_null());
        // A plan without windows reports none, never zeros.
        let v = codex_limits(&json!({"rateLimits":{"primary":null,"secondary":null}}));
        assert_eq!(v["windows"], json!([]));
    }

    #[test]
    fn claude_events_keep_the_latest_per_window() {
        let dir = tempfile::tempdir().unwrap();
        let j = Journal::open(dir.path()).unwrap();
        assert!(claude_limits(&json!({})).is_none());
        remember_claude(
            &j,
            &[
                json!({"status":"allowed","resetsAt":1797316713,"rateLimitType":"five_hour","utilization":0.2}),
                json!({"status":"allowed_warning","resetsAt":1797706812,"rateLimitType":"seven_day","utilization":0.81,"secret":"x"}),
                json!({"rateLimitType":"bad type!"}),
            ],
        )
        .unwrap();
        remember_claude(
            &j,
            &[json!({"status":"allowed","resetsAt":1797316713,"rateLimitType":"five_hour","utilization":0.25})],
        )
        .unwrap();
        let saved: Value = serde_json::from_str(
            &j.preference("provider.claude-code.limits")
                .unwrap()
                .unwrap(),
        )
        .unwrap();
        assert!(saved["seven_day"].get("secret").is_none());
        assert!(saved.get("bad type!").is_none());
        let v = claude_limits(&saved).unwrap();
        assert_eq!(v["windows"][0]["label"], "5-hour");
        assert_eq!(v["windows"][0]["usedPercent"], 25.0);
        assert_eq!(v["windows"][0]["resetsAt"], 1797316713000i64);
        assert_eq!(v["windows"][1]["label"], "Weekly");
        assert_eq!(v["windows"][1]["status"], "allowed_warning");
        // No utilization reported: the share stays unknown instead of 0%.
        let v = claude_limits(&json!({"five_hour":{"status":"allowed","seen":1}})).unwrap();
        assert!(v["windows"][0]["usedPercent"].is_null());
    }

    #[test]
    fn openrouter_key_reports_credits_and_spend() {
        let v = openrouter_limits(
            &json!({"data":{"label":"sk-or-v1-abc...","limit":20.0,"usage":7.5,"limit_remaining":12.5,"limit_reset":"monthly","usage_daily":0.4,"usage_weekly":2.1,"usage_monthly":7.5,"is_free_tier":false}}),
        );
        assert_eq!(v["credits"]["limit"], 20.0);
        assert_eq!(v["credits"]["remaining"], 12.5);
        assert_eq!(v["credits"]["resets"], "monthly");
        assert_eq!(v["spend"]["week"], 2.1);
        assert!(v.get("label").is_none() && !v.to_string().contains("sk-or"));
        let v = openrouter_limits(&json!({"data":{"limit":null,"usage":3.0}}));
        assert_eq!(v["credits"]["unlimited"], true);
        assert!(v["credits"]["remaining"].is_null());
    }

    #[test]
    fn counted_usage_is_grouped_by_day_provider_and_model() {
        let dir = tempfile::tempdir().unwrap();
        let j = Journal::open(dir.path()).unwrap();
        j.upsert_agent(&crate::journal::Agent {
            id: "a".into(),
            name: "A".into(),
            model: "codex/gpt-6.2-sol".into(),
            workspace: "/tmp".into(),
            persona: "".into(),
            meta: json!({}),
        })
        .unwrap();
        let s = j.create_session("a").unwrap();
        for (model, input, output) in [
            ("codex/gpt-6.2-sol", 100, 20),
            ("codex/gpt-6.2-sol", 50, 10),
            ("openrouter/anthropic/claude-sonnet-4.5", 30, 5),
        ] {
            j.append(
                &s.id,
                "assistant.message",
                json!({"text":"x","model":model,"cost":0.01,"usage":{"input":input,"output":output,"cache_read":7,"cache_write":1}}),
            )
            .unwrap();
        }
        let rows = counted(&j, crate::journal::now()).unwrap();
        assert_eq!(rows.len(), 2);
        let codex = rows.iter().find(|r| r["provider"] == "codex").unwrap();
        assert_eq!(codex["model"], "gpt-6.2-sol");
        assert_eq!(codex["calls"], 2);
        assert_eq!(codex["input"], 152);
        assert_eq!(codex["cached"], 14);
        assert_eq!(codex["output"], 30);
        let or = rows.iter().find(|r| r["provider"] == "openrouter").unwrap();
        assert_eq!(or["model"], "anthropic/claude-sonnet-4.5");
    }

    #[test]
    fn window_labels() {
        assert_eq!(window_label(300), "5-hour");
        assert_eq!(window_label(10080), "Weekly");
        assert_eq!(window_label(120), "2-hour");
        assert_eq!(window_label(0), "Usage window");
    }
}
