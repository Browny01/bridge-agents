//! Policies: which effects an agent may perform on its own, which wait for you, and which are refused.
//!
//! The policy is `<home>/policy.toml`. It is re-read on every effect, so edits apply at once.
//! Each rule can carry `match` and `not_match` examples. They are checked whenever the file is
//! loaded, and a policy with a failing example is rejected as a whole (fail closed: only reads
//! are allowed until it is fixed).

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// What kind of effect a host call has. The gate decides per class.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effect {
    /// Reading local files.
    Read,
    /// Changing files in the workspace (checkpointed, so it can be undone).
    Write,
    /// Running a shell command or Python inside the OS sandbox.
    Exec,
    /// Reading from the network (search, fetch, GET requests).
    Fetch,
    /// Anything that leaves the machine and can't be taken back (POST, PUT, DELETE, messages).
    Send,
    /// Using a stored secret inside an effect.
    Secret,
    /// Saving to long-term memory (beliefs, user.md).
    Memory,
    /// Calling a tool on an MCP server (target `server.tool`).
    Tool,
    /// Creating, changing or deleting a routine (work that runs unattended).
    Routine,
    /// Clicking and typing on a screen: the agent's own virtual desktop (target `desktop
    /// <window>: click "Save"`) or your real display (target `screen <window>: …`).
    Computer,
    /// Asking another agent: a native one (target its id), one in Bridge (`bridge <name>`), or
    /// a remote A2A agent (`a2a <url>`).
    Agent,
}

impl Effect {
    pub fn name(self) -> &'static str {
        match self {
            Effect::Read => "read",
            Effect::Write => "write",
            Effect::Exec => "exec",
            Effect::Fetch => "fetch",
            Effect::Send => "send",
            Effect::Secret => "secret",
            Effect::Memory => "memory",
            Effect::Tool => "tool",
            Effect::Routine => "routine",
            Effect::Computer => "computer",
            Effect::Agent => "agent",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Decision {
    /// Runs without asking.
    Allow,
    /// Sends are staged and leave after the undo window unless you undo them. Same as allow
    /// for other effects.
    Undo,
    /// Waits for your approval in Bridge.
    Ask,
    /// Refused.
    Deny,
}

#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct Rule {
    pub effect: Effect,
    /// Glob over the target: a path, URL or command. `*` stays within one path segment,
    /// `**` matches anything, `?` one character, `\` escapes. Omit to match every target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// Limits the rule to one agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    pub decision: Decision,
    #[serde(default, rename = "match", skip_serializing_if = "Vec::is_empty")]
    pub matches: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub not_match: Vec<String>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Defaults {
    #[serde(default = "allow")]
    pub read: Decision,
    #[serde(default = "allow")]
    pub write: Decision,
    #[serde(default = "allow")]
    pub exec: Decision,
    #[serde(default = "allow")]
    pub fetch: Decision,
    #[serde(default = "undo")]
    pub send: Decision,
    #[serde(default = "allow")]
    pub secret: Decision,
    #[serde(default = "allow")]
    pub memory: Decision,
    #[serde(default = "allow")]
    pub tool: Decision,
    #[serde(default = "allow")]
    pub routine: Decision,
    /// Actions on the agent's own virtual desktop. Your real screen always asks unless a rule
    /// allows it.
    #[serde(default = "allow")]
    pub computer: Decision,
    #[serde(default = "allow")]
    pub agent: Decision,
    /// How long a staged send waits before it leaves.
    #[serde(default = "undo_seconds")]
    pub undo_seconds: u64,
    /// How long an approval request waits before it counts as denied.
    #[serde(default = "approval_minutes")]
    pub approval_minutes: u64,
}

impl Default for Defaults {
    fn default() -> Self {
        toml::from_str("").unwrap()
    }
}

#[derive(Deserialize, Clone, Debug, Default)]
pub struct SandboxPolicy {
    /// `required` refuses to run shell commands when the OS sandbox is unavailable.
    #[serde(default)]
    pub mode: Option<String>,
    /// Extra directories shell commands may write to, besides the workspace, temp and caches.
    #[serde(default)]
    pub writable: Vec<String>,
}

#[derive(Deserialize, Clone, Debug, Default)]
pub struct Policy {
    #[serde(default)]
    pub defaults: Defaults,
    #[serde(default)]
    pub rules: Vec<Rule>,
    #[serde(default)]
    pub sandbox: SandboxPolicy,
}

fn allow() -> Decision {
    Decision::Allow
}
fn undo() -> Decision {
    Decision::Undo
}
fn undo_seconds() -> u64 {
    60
}
fn approval_minutes() -> u64 {
    30
}

pub const TEMPLATE: &str = r#"# Bridge Native permissions. Edits apply immediately.
#
# Effects: read (local files), write (workspace files, undoable), exec (shell and Python in
# the OS sandbox), fetch (network reads), send (anything that leaves your computer), secret
# (using a stored secret), memory (saving to long-term memory), tool (MCP tool calls, target
# "server.tool"), routine (creating or changing scheduled work), computer (clicking and typing
# on a screen, target `desktop <window>: click "Save"`; your real screen, target `screen …`,
# always asks unless a rule allows it), agent (asking another agent: a native agent's id,
# `bridge <name>` for agents on other platforms in Bridge, `a2a <url>` for remote ones).
# Decisions: allow, undo (sends wait out an undo window first), ask (wait for you), deny.
#
# Whatever the policy says, once a conversation has read web content, sends, secret use,
# memory writes and MCP tool calls need your approval, and shell commands run without network
# access. Approve with "Allow for this conversation" to stop repeat questions.

[defaults]
read = "allow"
write = "allow"
exec = "allow"
fetch = "allow"
send = "undo"
secret = "allow"
memory = "allow"
tool = "allow"
routine = "allow"
computer = "allow"
agent = "allow"
undo_seconds = 60
approval_minutes = 30

[sandbox]
# mode = "required"         # refuse shell commands if the OS sandbox is unavailable
# writable = ["~/code"]     # extra directories shell commands may write to

# Rules are checked in order; the first match wins. `match` and `not_match` are examples
# that must hold, so a typo can't silently widen a rule. Exec rules match the command's text:
# they steer an honest agent but are not a security boundary (the OS sandbox is).
#
# [[rules]]
# effect = "send"
# target = "https://hooks.slack.com/**"
# decision = "allow"
# match = ["https://hooks.slack.com/services/T0/B0/abc"]
# not_match = ["https://example.com/hooks.slack.com/"]
#
# [[rules]]
# effect = "exec"
# target = "**git push**"
# decision = "ask"
# match = ["git push origin main"]
"#;

/// Glob match where `*` stays within a `/` segment, `**` crosses them, `?` is one character and
/// `\` escapes the next character.
///
/// Targets come from the agent (commands, URLs, paths), so matching must stay fast whatever they
/// contain: this fills one row per pattern token over the text, O(pattern × text). The earlier
/// recursive matcher backtracked exponentially on patterns with several `**`, so a long crafted
/// command could stall the gate.
pub fn glob(pattern: &str, text: &str) -> bool {
    enum Tok {
        Lit(char),
        One,
        Star,
        Any,
    }
    let p: Vec<char> = expand_home(pattern).chars().collect();
    let mut toks = Vec::with_capacity(p.len());
    let mut i = 0;
    while i < p.len() {
        match p[i] {
            '\\' if i + 1 < p.len() => {
                toks.push(Tok::Lit(p[i + 1]));
                i += 2;
            }
            '*' if p.get(i + 1) == Some(&'*') => {
                toks.push(Tok::Any);
                i += 2;
            }
            '*' => {
                toks.push(Tok::Star);
                i += 1;
            }
            '?' => {
                toks.push(Tok::One);
                i += 1;
            }
            c => {
                toks.push(Tok::Lit(c));
                i += 1;
            }
        }
    }
    let t: Vec<char> = text.chars().collect();
    let n = t.len();
    // `next[j]`: whether the tokens after the current one match `t[j..]`.
    let mut next = vec![false; n + 1];
    next[n] = true;
    let mut row = vec![false; n + 1];
    for tok in toks.iter().rev() {
        for j in (0..=n).rev() {
            row[j] = match tok {
                Tok::Lit(c) => j < n && t[j] == *c && next[j + 1],
                Tok::One => j < n && t[j] != '/' && next[j + 1],
                Tok::Star => next[j] || (j < n && t[j] != '/' && row[j + 1]),
                Tok::Any => next[j] || (j < n && row[j + 1]),
            };
        }
        std::mem::swap(&mut next, &mut row);
    }
    next[0]
}

fn expand_home(s: &str) -> String {
    match s.strip_prefix("~/") {
        Some(rest) => dirs::home_dir()
            .map(|h| h.join(rest).to_string_lossy().to_string())
            .unwrap_or_else(|| s.to_string()),
        None => s.to_string(),
    }
}

/// Whether a URL points at this computer or the local network (where Bridge, routers, NAS
/// admin pages and dev servers live). Fetching these needs approval unless a rule allows it.
/// An address on this computer or its network: loopback, private, link-local (including
/// cloud metadata at 169.254.169.254), carrier-grade NAT, or unspecified.
pub fn private_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(ip) => {
            let o = ip.octets();
            ip.is_loopback()
                || ip.is_private()
                || ip.is_link_local()
                || ip.is_unspecified()
                || ip.is_multicast()
                || ip.is_broadcast()
                || o[0] == 0 // 0.0.0.0/8 ("this network"; Linux routes 0.x.y.z to this host)
                || (o[0] == 100 && (o[1] & 0xc0) == 64) // carrier-grade NAT, also Tailscale
                || (o[0] == 192 && o[1] == 0 && o[2] == 0) // IETF protocol assignments
                || (o[0] == 198 && (o[1] & 0xfe) == 18) // benchmarking
        }
        std::net::IpAddr::V6(ip) => {
            let s = ip.segments();
            ip.is_loopback()
                || ip.is_unspecified()
                || ip.is_multicast()
                || (s[0] & 0xfe00) == 0xfc00
                || (s[0] & 0xffc0) == 0xfe80
                // IPv4 inside IPv6: mapped (::ffff:a.b.c.d) and the deprecated compatible form.
                || ip.to_ipv4().is_some_and(|v4| private_ip(std::net::IpAddr::V4(v4)))
                // NAT64 (64:ff9b::/96) and 6to4 (2002::/16) carry an IPv4 address that a gateway
                // will connect to, so judge that address.
                || (s[..6] == [0x64, 0xff9b, 0, 0, 0, 0] && private_v4_from(s[6], s[7]))
                || (s[0] == 0x2002 && private_v4_from(s[1], s[2]))
        }
    }
}

fn private_v4_from(high: u16, low: u16) -> bool {
    let [a, b] = high.to_be_bytes();
    let [c, d] = low.to_be_bytes();
    private_ip(std::net::IpAddr::V4(std::net::Ipv4Addr::new(a, b, c, d)))
}

pub fn private_url(url: &str) -> bool {
    let Ok(u) = reqwest::Url::parse(url) else {
        return false;
    };
    let host = u
        .host_str()
        .unwrap_or("")
        .trim_start_matches('[')
        .trim_end_matches(']');
    match host.parse::<std::net::IpAddr>() {
        Ok(ip) => private_ip(ip),
        Err(_) => {
            let d = host.trim_end_matches('.').to_lowercase();
            d == "localhost"
                || [".localhost", ".local", ".lan", ".internal", ".home.arpa"]
                    .iter()
                    .any(|s| d.ends_with(s))
        }
    }
}

/// Escapes glob characters so a literal target only matches itself.
pub fn literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '*' | '?' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

impl Policy {
    pub fn parse(text: &str) -> Result<Policy> {
        let policy: Policy = toml::from_str(text)?;
        for (i, rule) in policy.rules.iter().enumerate() {
            let pattern = rule.target.as_deref().unwrap_or("**");
            for m in &rule.matches {
                if !glob(pattern, m) {
                    bail!(
                        "rule {} ({} {pattern}): example `{m}` should match but doesn't",
                        i + 1,
                        rule.effect.name()
                    );
                }
            }
            for m in &rule.not_match {
                if glob(pattern, m) {
                    bail!(
                        "rule {} ({} {pattern}): example `{m}` should not match but does",
                        i + 1,
                        rule.effect.name()
                    );
                }
            }
        }
        Ok(policy)
    }

    /// Loads `<home>/policy.toml`, writing the template on first run.
    pub fn load(home: &Path) -> Result<Policy> {
        let path = home.join("policy.toml");
        if !path.exists() {
            std::fs::write(&path, TEMPLATE)?;
        }
        let text = std::fs::read_to_string(&path)?;
        Policy::parse(&text).with_context(|| format!("{} is invalid", path.display()))
    }

    /// The decision for one effect, before taint and approvals are considered.
    /// The decision of the first rule in policy.toml that matches, if any.
    pub fn rule(&self, agent: &str, effect: Effect, target: &str) -> Option<Decision> {
        self.rules
            .iter()
            .filter(|r| r.effect == effect && r.agent.as_deref().is_none_or(|a| a == agent))
            .find(|r| r.target.as_deref().is_none_or(|p| glob(p, target)))
            .map(|r| r.decision)
    }

    pub fn decide(&self, agent: &str, effect: Effect, target: &str) -> Decision {
        if let Some(d) = self.rule(agent, effect, target) {
            return d;
        }
        let d = &self.defaults;
        // Services on this computer or network (including Bridge itself) are opt-in.
        if effect == Effect::Fetch && private_url(target) && d.fetch < Decision::Ask {
            return Decision::Ask;
        }
        // Your own screen (macOS main display) is opt-in: the agent would share your mouse.
        if effect == Effect::Computer && target.starts_with("screen ") && d.computer < Decision::Ask
        {
            return Decision::Ask;
        }
        match effect {
            Effect::Read => d.read,
            Effect::Write => d.write,
            Effect::Exec => d.exec,
            Effect::Fetch => d.fetch,
            Effect::Send => d.send,
            Effect::Secret => d.secret,
            Effect::Memory => d.memory,
            Effect::Tool => d.tool,
            Effect::Routine => d.routine,
            Effect::Computer => d.computer,
            Effect::Agent => d.agent,
        }
    }
}

/// Adds an "always allow" rule from an approval, as plain text you can read and remove.
/// Fetches are granted for the whole site (origin), not one page.
pub fn append_grant(home: &Path, agent: &str, effect: Effect, target: &str) -> Result<()> {
    let pattern = if effect == Effect::Fetch {
        format!("{}/**", literal(&crate::browser::origin_of(target)))
    } else {
        literal(target)
    };
    let rule = Rule {
        effect,
        target: Some(pattern),
        agent: Some(agent.to_string()),
        decision: Decision::Allow,
        matches: vec![target.to_string()],
        not_match: vec![],
    };
    #[derive(Serialize)]
    struct One<'a> {
        rules: [&'a Rule; 1],
    }
    let block = toml::to_string(&One { rules: [&rule] })?;
    let path = home.join("policy.toml");
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    let grant = format!(
        "# Added from Bridge (\"Always allow\") on {}.\n{block}\n",
        crate::context::civil_date(crate::journal::now())
    );
    // Grants go before the first rule so a broader "ask" rule further down can't shadow them.
    let at = old
        .match_indices("[[rules]]")
        .find(|(i, _)| *i == 0 || old[..*i].ends_with('\n'))
        .map(|(i, _)| i);
    let text = match at {
        Some(i) => format!("{}{grant}\n{}", &old[..i], &old[i..]),
        None => format!("{old}\n{grant}"),
    };
    Policy::parse(&text)?;
    std::fs::write(&path, text)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_network_addresses() {
        for u in [
            "http://localhost:3000/",
            "http://127.0.0.1:9142/",
            "http://192.168.1.1/",
            "http://10.0.0.2/x",
            "http://nas.local/",
            "http://[::1]:8080/",
            "http://router.lan/",
            // Other spellings of this computer and its network.
            "http://0.0.0.0:80/",
            "http://0.1.2.3/",
            "http://169.254.169.254/latest/meta-data/",
            "http://198.18.0.1/",
            "http://[::ffff:127.0.0.1]/",
            "http://[::127.0.0.1]/",
            "http://[64:ff9b::7f00:1]/",
            "http://[64:ff9b::a9fe:a9fe]/",
            "http://[2002:7f00:1::]/",
            "http://[ff02::1]/",
        ] {
            assert!(private_url(u), "{u}");
        }
        for u in [
            "https://example.com/",
            "https://8.8.8.8/",
            "https://localhost.example.com/",
            "http://[64:ff9b::808:808]/",
            "http://[2002:808:808::]/",
            "http://[2606:4700:4700::1111]/",
        ] {
            assert!(!private_url(u), "{u}");
        }
        let p = Policy::parse("").unwrap();
        assert_eq!(
            p.decide("a", Effect::Fetch, "http://127.0.0.1:9142/"),
            Decision::Ask
        );
        assert_eq!(
            p.decide("a", Effect::Fetch, "https://example.com/"),
            Decision::Allow
        );
    }

    #[test]
    fn globs() {
        assert!(glob(
            "https://api.github.com/**",
            "https://api.github.com/repos/a/b"
        ));
        assert!(!glob(
            "https://api.github.com/*",
            "https://api.github.com/repos/a"
        ));
        assert!(glob("**git push**", "cd x && git push origin main"));
        assert!(!glob("https://a.com/**", "https://a.com.evil.net/x"));
        assert!(glob(&literal("rm *.txt"), "rm *.txt"));
        assert!(!glob(&literal("rm *.txt"), "rm a.txt"));
        assert!(glob("a?c", "abc") && !glob("a?c", "a/c"));
        assert!(glob("a\\", "a\\") && glob("x***y", "x/a/y") && glob("", ""));
        assert!(glob("**", "") && !glob("*", "a/b") && glob("*/b", "a/b"));
        assert!(!glob("https://*.com/**", "https://a.b/c.com/x"));
    }

    /// Review finding G3: agent-controlled targets against patterns with several `**` used to
    /// backtrack exponentially. This took minutes before; it must now be instant.
    #[test]
    fn matching_stays_fast_on_hostile_targets() {
        let start = std::time::Instant::now();
        let pattern = "**a**a**a**a**a**a**a**a**b";
        let text = "a".repeat(5_000);
        assert!(!glob(pattern, &text));
        let long_cmd = format!("{}git push", "git pus".repeat(20_000));
        assert!(glob("**git push**", &long_cmd));
        assert!(
            start.elapsed() < std::time::Duration::from_secs(2),
            "{:?}",
            start.elapsed()
        );
    }

    #[test]
    fn first_matching_rule_wins_then_defaults() {
        let p = Policy::parse(
            r#"
[defaults]
send = "ask"
[[rules]]
effect = "send"
target = "https://hooks.example.com/**"
decision = "allow"
match = ["https://hooks.example.com/a"]
not_match = ["https://evil.com/https://hooks.example.com/"]
[[rules]]
effect = "exec"
agent = "kid"
decision = "deny"
"#,
        )
        .unwrap();
        assert_eq!(
            p.decide("a", Effect::Send, "https://hooks.example.com/x"),
            Decision::Allow
        );
        assert_eq!(p.decide("a", Effect::Send, "https://x.com/"), Decision::Ask);
        assert_eq!(p.decide("kid", Effect::Exec, "ls"), Decision::Deny);
        assert_eq!(p.decide("a", Effect::Exec, "ls"), Decision::Allow);
        assert_eq!(p.defaults.undo_seconds, 60);
    }

    #[test]
    fn failing_examples_reject_the_policy() {
        let err = Policy::parse(
            "[[rules]]\neffect = \"send\"\ntarget = \"https://a.com/*\"\ndecision = \"allow\"\nmatch = [\"https://a.com/x/y\"]\n",
        )
        .unwrap_err();
        assert!(err.to_string().contains("should match"));
        assert!(Policy::parse(TEMPLATE).is_ok());
    }

    #[test]
    fn grants_are_appended_as_literal_rules() {
        let dir = tempfile::tempdir().unwrap();
        Policy::load(dir.path()).unwrap();
        append_grant(dir.path(), "a", Effect::Send, "https://x.com/hook?id=*").unwrap();
        let p = Policy::load(dir.path()).unwrap();
        assert_eq!(
            p.decide("a", Effect::Send, "https://x.com/hook?id=*"),
            Decision::Allow
        );
        assert_eq!(
            p.decide("a", Effect::Send, "https://x.com/hook?id=2"),
            Decision::Undo
        );
        assert_eq!(
            p.decide("b", Effect::Send, "https://x.com/hook?id=*"),
            Decision::Undo
        );
    }
}
