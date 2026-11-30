//! Host functions available to code cells, each checked by the gate before it runs.

use crate::gate::Gate;
use crate::journal::Journal;
use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Text longer than this is returned to cells in full, but printed output beyond
/// `PRINT_LIMIT` is replaced by a handle when it goes back to the model.
pub const PRINT_LIMIT: usize = 6_000;

pub struct CellHost {
    pub journal: Arc<Journal>,
    pub session: String,
    pub gate: Gate,
    pub printed: RefCell<String>,
    http: reqwest::blocking::Client,
}

pub const API_INDEX: &str = r#"fs.read(path, {from?, lines?}) → string            fs.write(path, text)            fs.edit(path, old, new, {all?}) → string
fs.list(dir?) → string[]                            fs.find(glob, {path?}) → string[]   fs.grep(regex, {path?, glob?}) → {file,line,text}[]
sh(cmd, {cwd?, timeout?}) → {code, out, err}        py(code) → {code, out, err}     web.search(query) → {title,url,snippet}[]
web.fetch(url) → {status, url, title, text}         expand(handle, {from?, lines?}) → string
store(key, value) / load(key)  (kept for this conversation)       help(name?) → string        print(...values)"#;

impl CellHost {
    pub fn new(journal: Arc<Journal>, session: String, gate: Gate) -> CellHost {
        let http = reqwest::blocking::Client::builder()
            .user_agent("Mozilla/5.0 (compatible; bridge-native)")
            .timeout(Duration::from_secs(30))
            .build()
            .expect("http client");
        CellHost {
            journal,
            session,
            gate,
            printed: RefCell::new(String::new()),
            http,
        }
    }

    pub fn call(&self, name: &str, args: &str) -> Result<String, String> {
        let args: Vec<Value> = match serde_json::from_str::<Value>(args) {
            Ok(Value::Array(a)) => a,
            Ok(Value::Null) => vec![],
            Ok(v) => vec![v],
            Err(e) => return Err(format!("bad arguments: {e}")),
        };
        self.dispatch(name, &args)
            .map(|v| {
                if v.is_null() {
                    String::new()
                } else {
                    v.to_string()
                }
            })
            .map_err(|e| format!("{e:#}"))
    }

    fn dispatch(&self, name: &str, a: &[Value]) -> Result<Value> {
        let s = |i: usize| -> Result<String> {
            a.get(i)
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .ok_or_else(|| anyhow!("{name}: argument {} must be a string", i + 1))
        };
        let opt = |i: usize, key: &str| a.get(i).and_then(|o| o.get(key)).cloned();
        match name {
            "print" => {
                let mut p = self.printed.borrow_mut();
                if !p.is_empty() {
                    p.push('\n');
                }
                p.push_str(&s(0)?);
                Ok(Value::Null)
            }
            "fs.read" => {
                let path = self.gate.read_path(&s(0)?)?;
                let text = std::fs::read_to_string(&path)
                    .with_context(|| format!("read {}", path.display()))?;
                let from = opt(1, "from").and_then(|v| v.as_u64()).unwrap_or(1).max(1) as usize;
                let lines = opt(1, "lines").and_then(|v| v.as_u64());
                if from == 1 && lines.is_none() {
                    return Ok(json!(text));
                }
                let it = text.lines().skip(from - 1);
                let picked: Vec<&str> = match lines {
                    Some(n) => it.take(n as usize).collect(),
                    None => it.collect(),
                };
                Ok(json!(picked.join("\n")))
            }
            "fs.write" => {
                let path = self.gate.write_path(&s(0)?)?;
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                let text = s(1)?;
                std::fs::write(&path, &text)?;
                Ok(json!(format!(
                    "wrote {} ({} bytes)",
                    path.display(),
                    text.len()
                )))
            }
            "fs.edit" => {
                let path = self.gate.write_path(&s(0)?)?;
                let (old, new) = (s(1)?, s(2)?);
                let all = opt(3, "all").and_then(|v| v.as_bool()).unwrap_or(false);
                let text = std::fs::read_to_string(&path)
                    .with_context(|| format!("read {}", path.display()))?;
                let count = text.matches(&old).count();
                if count == 0 {
                    bail!("text to replace was not found in {}", path.display());
                }
                if count > 1 && !all {
                    bail!(
                        "text to replace occurs {count} times in {}; pass more context or {{all: true}}",
                        path.display()
                    );
                }
                let updated = if all {
                    text.replace(&old, &new)
                } else {
                    text.replacen(&old, &new, 1)
                };
                std::fs::write(&path, updated)?;
                Ok(json!(format!(
                    "edited {} ({count} replacement{})",
                    path.display(),
                    if count == 1 { "" } else { "s" }
                )))
            }
            "fs.list" => {
                let dir = self
                    .gate
                    .read_path(a.first().and_then(|v| v.as_str()).unwrap_or("."))?;
                let mut names: Vec<String> = std::fs::read_dir(&dir)?
                    .filter_map(|e| e.ok())
                    .map(|e| {
                        let n = e.file_name().to_string_lossy().to_string();
                        if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                            format!("{n}/")
                        } else {
                            n
                        }
                    })
                    .collect();
                names.sort();
                Ok(json!(names))
            }
            "fs.find" => {
                let glob = s(0)?;
                let root = self.gate.read_path(
                    opt(1, "path")
                        .and_then(|v| v.as_str().map(String::from))
                        .as_deref()
                        .unwrap_or("."),
                )?;
                let mut overrides = ignore::overrides::OverrideBuilder::new(&root);
                overrides.add(&glob)?;
                let walker = ignore::WalkBuilder::new(&root)
                    .overrides(overrides.build()?)
                    .build();
                let mut out = Vec::new();
                for entry in walker.filter_map(|e| e.ok()) {
                    if entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
                        out.push(rel(&root, entry.path()));
                        if out.len() >= 500 {
                            break;
                        }
                    }
                }
                Ok(json!(out))
            }
            "fs.grep" => {
                let re = regex::Regex::new(&s(0)?)?;
                let root = self.gate.read_path(
                    opt(1, "path")
                        .and_then(|v| v.as_str().map(String::from))
                        .as_deref()
                        .unwrap_or("."),
                )?;
                let mut builder = ignore::WalkBuilder::new(&root);
                if let Some(g) = opt(1, "glob").and_then(|v| v.as_str().map(String::from)) {
                    let mut o = ignore::overrides::OverrideBuilder::new(&root);
                    o.add(&g)?;
                    builder.overrides(o.build()?);
                }
                let mut out = Vec::new();
                'files: for entry in builder.build().filter_map(|e| e.ok()) {
                    if !entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
                        continue;
                    }
                    let Ok(text) = std::fs::read_to_string(entry.path()) else {
                        continue;
                    };
                    for (i, line) in text.lines().enumerate() {
                        if re.is_match(line) {
                            out.push(json!({"file": rel(&root, entry.path()), "line": i + 1, "text": line.chars().take(300).collect::<String>()}));
                            if out.len() >= 300 {
                                break 'files;
                            }
                        }
                    }
                }
                Ok(json!(out))
            }
            "sh" => {
                let cmd = s(0)?;
                self.gate.command(&cmd)?;
                let cwd = match opt(1, "cwd").and_then(|v| v.as_str().map(String::from)) {
                    Some(c) => self.gate.read_path(&c)?,
                    None => self.gate.workspace.clone(),
                };
                let timeout = opt(1, "timeout").and_then(|v| v.as_u64()).unwrap_or(120);
                let mut c = Command::new("bash");
                c.arg("-c").arg(&cmd);
                run_process(c, &cwd, timeout)
            }
            "py" => {
                let code = s(0)?;
                self.gate.command("python3")?;
                let mut c = Command::new("python3");
                c.arg("-c").arg(&code);
                run_process(c, &self.gate.workspace, 300)
            }
            "web.fetch" => {
                let url = self.gate.url(&s(0)?)?;
                let resp = self.http.get(url.clone()).send()?;
                let status = resp.status().as_u16();
                let final_url = resp.url().to_string();
                let ctype = resp
                    .headers()
                    .get("content-type")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_string();
                let body = resp.text()?;
                let (title, text) = if ctype.contains("html") || body.trim_start().starts_with('<')
                {
                    html_to_text(&body)
                } else {
                    (String::new(), body)
                };
                Ok(json!({"status": status, "url": final_url, "title": title, "text": text}))
            }
            "web.search" => {
                let q = s(0)?;
                self.gate.url("https://html.duckduckgo.com/html/")?;
                let url = reqwest::Url::parse_with_params(
                    "https://html.duckduckgo.com/html/",
                    &[("q", q.as_str())],
                )?;
                let body = self.http.get(url).send()?.text()?;
                Ok(json!(parse_ddg(&body)))
            }
            "expand" => {
                let bytes = self.journal.get_blob(&s(0)?)?;
                let text = String::from_utf8_lossy(&bytes).to_string();
                let from = opt(1, "from").and_then(|v| v.as_u64()).unwrap_or(1).max(1) as usize;
                let lines = opt(1, "lines").and_then(|v| v.as_u64()).unwrap_or(200) as usize;
                Ok(json!(
                    text.lines()
                        .skip(from - 1)
                        .take(lines)
                        .collect::<Vec<_>>()
                        .join("\n")
                ))
            }
            "store" => {
                self.journal
                    .kv_set(&self.session, &s(0)?, a.get(1).unwrap_or(&Value::Null))?;
                Ok(Value::Null)
            }
            "load" => self.journal.kv_get(&self.session, &s(0)?),
            "help" => Ok(json!(match a.first().and_then(|v| v.as_str()) {
                None => API_INDEX.to_string(),
                Some(n) => API_INDEX
                    .split("  ")
                    .flat_map(|chunk| chunk.lines())
                    .map(str::trim)
                    .filter(|l| l.starts_with(n))
                    .collect::<Vec<_>>()
                    .join("\n"),
            })),
            other => bail!("unknown function `{other}`; call help() for the list"),
        }
    }
}

fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root)
        .unwrap_or(p)
        .to_string_lossy()
        .to_string()
}

fn run_process(mut c: Command, cwd: &PathBuf, timeout_s: u64) -> Result<Value> {
    c.current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = c.spawn().context("start process")?;
    let mut so = child.stdout.take().unwrap();
    let mut se = child.stderr.take().unwrap();
    let t1 = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = so.read_to_end(&mut b);
        b
    });
    let t2 = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = se.read_to_end(&mut b);
        b
    });
    let deadline = Instant::now() + Duration::from_secs(timeout_s);
    let status = loop {
        if let Some(s) = child.try_wait()? {
            break Some(s);
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(15));
    };
    let out = String::from_utf8_lossy(&t1.join().unwrap_or_default()).to_string();
    let err = String::from_utf8_lossy(&t2.join().unwrap_or_default()).to_string();
    match status {
        Some(s) => Ok(json!({"code": s.code().unwrap_or(-1), "out": out, "err": err})),
        None => Ok(
            json!({"code": -1, "out": out, "err": format!("{err}\n(stopped after {timeout_s}s)")}),
        ),
    }
}

pub fn html_to_text(html: &str) -> (String, String) {
    let title = regex::Regex::new(r"(?is)<title[^>]*>(.*?)</title>")
        .unwrap()
        .captures(html)
        .map(|c| decode_entities(c[1].trim()))
        .unwrap_or_default();
    let mut s = regex::Regex::new(
        r"(?is)<(script|style|noscript|svg|head)[^>]*>.*?</\s*(script|style|noscript|svg|head)\s*>",
    )
    .unwrap()
    .replace_all(html, " ")
    .to_string();
    s = regex::Regex::new(r"(?i)<(br|/p|/div|/li|/h[1-6]|/tr|/section|/article)[^>]*>")
        .unwrap()
        .replace_all(&s, "\n")
        .to_string();
    s = regex::Regex::new(r"(?s)<[^>]+>")
        .unwrap()
        .replace_all(&s, " ")
        .to_string();
    s = decode_entities(&s);
    let lines: Vec<String> = s
        .lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|l| !l.is_empty())
        .collect();
    (title, lines.join("\n"))
}

fn decode_entities(s: &str) -> String {
    s.replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
}

fn parse_ddg(body: &str) -> Vec<Value> {
    let link =
        regex::Regex::new(r#"(?s)class="result__a"[^>]*href="([^"]+)"[^>]*>(.*?)</a>"#).unwrap();
    let snip = regex::Regex::new(r#"(?s)class="result__snippet"[^>]*>(.*?)</a>"#).unwrap();
    let tags = regex::Regex::new(r"<[^>]+>").unwrap();
    let snippets: Vec<String> = snip
        .captures_iter(body)
        .map(|c| decode_entities(&tags.replace_all(&c[1], "")))
        .collect();
    link.captures_iter(body)
        .enumerate()
        .filter_map(|(i, c)| {
            let mut url = decode_entities(&c[1]);
            if url.starts_with("//") {
                url = format!("https:{url}");
            }
            if let Ok(u) = reqwest::Url::parse(&url)
                && let Some((_, target)) = u.query_pairs().find(|(k, _)| k == "uddg")
            {
                url = target.to_string();
            }
            if url.contains("duckduckgo.com/y.js") {
                return None; // ads
            }
            Some(json!({"title": decode_entities(&tags.replace_all(&c[2], "")), "url": url, "snippet": snippets.get(i).cloned().unwrap_or_default()}))
        })
        .take(10)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_text_drops_scripts_and_keeps_title() {
        let (t, x) = html_to_text(
            "<html><head><title>Hi &amp; bye</title></head><body><script>x()</script><p>One</p><p>Two</p></body></html>",
        );
        assert_eq!(t, "Hi & bye");
        assert_eq!(x, "One\nTwo");
    }

    #[test]
    fn ddg_results_unwrap_redirects() {
        let body = r#"<a rel="nofollow" class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fexample.com%2Fa&rut=x">Ex <b>A</b></a><a class="result__snippet" href="x">Snip</a>"#;
        let r = parse_ddg(body);
        assert_eq!(r[0]["url"], "https://example.com/a");
        assert_eq!(r[0]["title"], "Ex A");
        assert_eq!(r[0]["snippet"], "Snip");
    }
}
