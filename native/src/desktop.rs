//! Desktop use: a persistent, isolated virtual desktop per agent on Linux (streamed to Bridge's
//! screen viewer), or the main display on macOS.
//!
//! - **Observation** is accessibility-first (AT-SPI element lines with stable `dN` refs), with
//!   OCR text for apps that expose no accessibility tree, and screenshots (with marks) only
//!   when asked. After actions the model gets what changed: line diffs plus changed regions.
//! - **Actions** run in batches with auto-wait (element showing, enabled, not covered),
//!   stale-ref recovery by role and name, settle detection, expected-state checks and bounded
//!   retries *before* input is sent. Input that was sent is never repeated automatically.
//! - **Safety**: every action goes through the effect gate (`computer`), irreversible-looking
//!   actions ask after the conversation read untrusted content, identical attempts on an
//!   unchanged screen are refused (loop detection), and risky actions with no visible effect
//!   are not repeated without an explicit `again: true`.
//! - **Leases**: a viewer who takes over holds the desktop; the agent's tools wait until it is
//!   handed back, and what the person did is recorded as steps (typed text is never stored).

use crate::atspi::{Node, state};
use crate::journal::Journal;
use crate::rfb::Input;
use crate::screen::{Frame, OcrLine, Rect};
use anyhow::{Context, Result, anyhow, bail};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex};
use std::time::{Duration, Instant};

#[derive(Deserialize, Clone, Debug)]
pub struct DesktopConfig {
    /// Size of the Linux virtual desktop, such as "1280x800".
    #[serde(default = "default_size")]
    pub size: String,
    /// Stop an agent's desktop after this long unused (0 = keep it running). Apps' settings
    /// and sign-ins stay in its home folder either way.
    #[serde(default = "default_idle")]
    pub idle_minutes: u64,
    /// Read text from apps without accessibility (needs tesseract).
    #[serde(default = "yes")]
    pub ocr: bool,
    /// External action selectors for desktop.run (same protocol as the browser's).
    #[serde(default)]
    pub selectors: Vec<crate::browser::SelectorConfig>,
}

impl Default for DesktopConfig {
    fn default() -> Self {
        DesktopConfig {
            size: default_size(),
            idle_minutes: default_idle(),
            ocr: true,
            selectors: vec![],
        }
    }
}

fn default_size() -> String {
    "1280x800".into()
}
fn default_idle() -> u64 {
    60
}
fn yes() -> bool {
    true
}

pub fn parse_size(s: &str) -> (u32, u32) {
    let mut it = s.split(['x', '×']).map(|p| p.trim().parse::<u32>().ok());
    match (it.next().flatten(), it.next().flatten()) {
        (Some(w), Some(h)) => (w.clamp(640, 3840), h.clamp(480, 2160)),
        _ => (1280, 800),
    }
}

// ---------------- keys ----------------

/// The X11 keysym that types a character.
pub fn keysym_for_char(c: char) -> u32 {
    match c {
        '\n' | '\r' => 0xff0d,
        '\t' => 0xff09,
        ' '..='~' => c as u32,
        c if (0xa0..=0xff).contains(&(c as u32)) => c as u32,
        c => 0x0100_0000 + c as u32,
    }
}

/// A key by name: "Enter", "ctrl", "PageDown", "F5", "a" (xdotool, browser and OpenAI names).
pub fn keysym_for_name(name: &str) -> Option<u32> {
    let n = name.trim().to_lowercase().replace(['_', '-', ' '], "");
    Some(match n.as_str() {
        "enter" | "return" | "kpenter" => 0xff0d,
        "tab" => 0xff09,
        "esc" | "escape" => 0xff1b,
        "backspace" => 0xff08,
        "delete" | "del" => 0xffff,
        "space" | "spacebar" => 0x20,
        "up" | "arrowup" => 0xff52,
        "down" | "arrowdown" => 0xff54,
        "left" | "arrowleft" => 0xff51,
        "right" | "arrowright" => 0xff53,
        "home" => 0xff50,
        "end" => 0xff57,
        "pageup" | "pgup" | "prior" => 0xff55,
        "pagedown" | "pgdn" | "next" => 0xff56,
        "insert" | "ins" => 0xff63,
        "ctrl" | "control" | "lctrl" | "rctrl" | "controll" => 0xffe3,
        "shift" | "lshift" | "rshift" => 0xffe1,
        "alt" | "option" | "opt" | "lalt" | "ralt" => 0xffe9,
        "super" | "win" | "windows" | "meta" | "cmd" | "command" => 0xffeb,
        "menu" => 0xff67,
        "print" | "printscreen" | "prtsc" => 0xff61,
        "capslock" => 0xffe5,
        f if f.len() <= 3
            && f.starts_with('f')
            && f[1..].parse::<u32>().is_ok_and(|k| (1..=12).contains(&k)) =>
        {
            0xffbe + f[1..].parse::<u32>().unwrap_or(1) - 1
        }
        _ => {
            let mut chars = name.trim().chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) => keysym_for_char(c),
                _ => return None,
            }
        }
    })
}

/// Parses "ctrl+shift+s" (or "Return") into keysyms, modifiers first.
pub fn parse_keys(combo: &str) -> Result<Vec<u32>> {
    let parts: Vec<&str> = if combo.trim() == "+" {
        vec!["+"]
    } else {
        combo
            .split('+')
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .collect()
    };
    if parts.is_empty() {
        bail!("no key given");
    }
    let many = parts.len() > 1;
    parts
        .iter()
        .map(|p| {
            // In shortcuts, "ctrl+S" means the S key, not Shift+s.
            let p = if many && p.len() == 1 {
                p.to_lowercase()
            } else {
                p.to_string()
            };
            keysym_for_name(&p).ok_or_else(|| anyhow!("unknown key `{p}`"))
        })
        .collect()
}

fn key_name(keysym: u32) -> String {
    match keysym {
        0xff0d => "Enter".into(),
        0xff09 => "Tab".into(),
        0xff1b => "Escape".into(),
        0xff08 => "Backspace".into(),
        0xffff => "Delete".into(),
        0x20 => "Space".into(),
        0xff52 => "Up".into(),
        0xff54 => "Down".into(),
        0xff51 => "Left".into(),
        0xff53 => "Right".into(),
        0xff50 => "Home".into(),
        0xff57 => "End".into(),
        0xff55 => "PageUp".into(),
        0xff56 => "PageDown".into(),
        0xffe3 | 0xffe4 => "ctrl".into(),
        0xffe1 | 0xffe2 => "shift".into(),
        0xffe9 | 0xffea => "alt".into(),
        0xffeb | 0xffec | 0xffe7 | 0xffe8 => "super".into(),
        0xffbe..=0xffc9 => format!("F{}", keysym - 0xffbe + 1),
        k => char::from_u32(if k >= 0x0100_0000 { k - 0x0100_0000 } else { k })
            .map(|c| c.to_string())
            .unwrap_or_else(|| format!("{k:#x}")),
    }
}

// ---------------- risk ----------------

static RISKY: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"(?i)\b(send|submit|delete|remove|erase|wipe|pay|purchase|buy|order|checkout|confirm|transfer|publish|post|accept|approve|install|uninstall|format|empty|discard|overwrite|replace|reply|forward|share|book|reserve|subscribe|unsubscribe|deploy|merge|apply|reset|shut ?down|restart|log ?out|sign out)\b").unwrap()
});

/// Whether an element's label suggests an action that can't be taken back.
pub fn risky(label: &str) -> bool {
    RISKY.is_match(label)
}

/// Whether a `computer` gate target (`desktop App: click "Send"`) names a risky action.
pub fn risky_target(target: &str) -> bool {
    let Some((_, rest)) = target.split_once(": ") else {
        return false;
    };
    match rest.split_once('"') {
        Some((verb, label)) => {
            matches!(
                verb.trim(),
                "click" | "dblclick" | "tripleclick" | "press enter on"
            ) && risky(label.trim_end_matches('"'))
        }
        None => false,
    }
}

// ---------------- backends ----------------

/// A top-level window.
#[derive(Clone, Debug, serde::Serialize)]
pub struct Win {
    pub id: u32,
    pub name: String,
    pub rect: Rect,
    pub active: bool,
}

#[allow(clippy::large_enum_variant)]
pub enum Backend {
    #[cfg(target_os = "linux")]
    X11(crate::x11::Display),
    #[cfg(target_os = "macos")]
    Mac(crate::macos::Screen),
    /// Never constructed; keeps the type usable where desktop use isn't supported.
    Unsupported,
}

impl Backend {
    fn size(&self) -> (u32, u32) {
        match self {
            #[cfg(target_os = "linux")]
            Backend::X11(d) => (d.w, d.h),
            #[cfg(target_os = "macos")]
            Backend::Mac(s) => (s.w, s.h),
            Backend::Unsupported => (0, 0),
        }
    }
    /// "desktop" (the agent's own) or "screen" (the user's real display).
    pub fn surface(&self) -> &'static str {
        match self {
            #[cfg(target_os = "macos")]
            Backend::Mac(_) => "screen",
            _ => "desktop",
        }
    }
    #[allow(unused_variables)]
    fn capture(&self, scratch: &Path) -> Result<Frame> {
        match self {
            #[cfg(target_os = "linux")]
            Backend::X11(d) => d.capture(),
            #[cfg(target_os = "macos")]
            Backend::Mac(s) => s.capture(scratch),
            Backend::Unsupported => bail!("desktop use isn't supported here"),
        }
    }
    #[allow(unused_variables)]
    fn click(&self, x: i32, y: i32, button: u8, count: u32) -> Result<()> {
        match self {
            #[cfg(target_os = "linux")]
            Backend::X11(d) => d.click(x, y, button, count),
            #[cfg(target_os = "macos")]
            Backend::Mac(s) => s.click(x, y, button, count),
            Backend::Unsupported => bail!("unsupported"),
        }
    }
    #[allow(unused_variables)]
    fn move_to(&self, x: i32, y: i32) -> Result<()> {
        match self {
            #[cfg(target_os = "linux")]
            Backend::X11(d) => d.move_to(x, y),
            #[cfg(target_os = "macos")]
            Backend::Mac(s) => s.move_to(x, y),
            Backend::Unsupported => bail!("unsupported"),
        }
    }
    #[allow(unused_variables)]
    fn button(&self, down: bool) -> Result<()> {
        match self {
            #[cfg(target_os = "linux")]
            Backend::X11(d) => d.button(1, down),
            #[cfg(target_os = "macos")]
            Backend::Mac(s) => {
                let (x, y) = s.pointer();
                s.button(x, y, down)
            }
            Backend::Unsupported => bail!("unsupported"),
        }
    }
    fn drag(&self, from: (i32, i32), to: (i32, i32)) -> Result<()> {
        self.move_to(from.0, from.1)?;
        std::thread::sleep(Duration::from_millis(40));
        self.button(true)?;
        for i in 1..=8 {
            let x = from.0 + (to.0 - from.0) * i / 8;
            let y = from.1 + (to.1 - from.1) * i / 8;
            match self {
                #[cfg(target_os = "macos")]
                Backend::Mac(s) => s.drag_to(x, y)?,
                _ => self.move_to(x, y)?,
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        self.button(false)
    }
    #[allow(unused_variables)]
    fn scroll(&self, x: i32, y: i32, dx: i32, dy: i32) -> Result<()> {
        match self {
            #[cfg(target_os = "linux")]
            Backend::X11(d) => d.scroll(x, y, dx, dy),
            #[cfg(target_os = "macos")]
            Backend::Mac(s) => s.scroll(x, y, dx, dy),
            Backend::Unsupported => bail!("unsupported"),
        }
    }
    #[allow(unused_variables)]
    fn combo(&self, keys: &[u32]) -> Result<()> {
        match self {
            #[cfg(target_os = "linux")]
            Backend::X11(d) => d.combo(keys),
            #[cfg(target_os = "macos")]
            Backend::Mac(s) => s.combo(keys),
            Backend::Unsupported => bail!("unsupported"),
        }
    }
    #[allow(unused_variables)]
    fn type_text(&self, text: &str) -> Result<()> {
        match self {
            #[cfg(target_os = "linux")]
            Backend::X11(d) => d.type_text(text),
            #[cfg(target_os = "macos")]
            Backend::Mac(s) => s.type_text(text),
            Backend::Unsupported => bail!("unsupported"),
        }
    }
    fn pointer(&self) -> (i32, i32) {
        match self {
            #[cfg(target_os = "linux")]
            Backend::X11(d) => d.pointer().unwrap_or((0, 0)),
            #[cfg(target_os = "macos")]
            Backend::Mac(s) => s.pointer(),
            Backend::Unsupported => (0, 0),
        }
    }
    fn windows(&self) -> Vec<Win> {
        match self {
            #[cfg(target_os = "linux")]
            Backend::X11(d) => d
                .windows()
                .unwrap_or_default()
                .into_iter()
                .map(|w| Win {
                    id: w.id,
                    name: w.name,
                    rect: w.rect,
                    active: w.active,
                })
                .collect(),
            _ => vec![],
        }
    }
    #[allow(unused_variables)]
    fn activate(&self, id: u32) -> Result<()> {
        match self {
            #[cfg(target_os = "linux")]
            Backend::X11(d) => d.activate(id),
            _ => {
                bail!("switching windows isn't available on this screen; click the window instead")
            }
        }
    }
    /// Select-all for replacing a field's text.
    fn select_all(&self) -> Vec<u32> {
        match self {
            #[cfg(target_os = "macos")]
            Backend::Mac(_) => vec![0xffeb, 'a' as u32],
            _ => vec![0xffe3, 'a' as u32],
        }
    }
    fn before_input(&self) -> Result<()> {
        match self {
            #[cfg(target_os = "macos")]
            Backend::Mac(s) => s.check_user_idle(),
            _ => Ok(()),
        }
    }
}

/// Runs async accessibility work from the synchronous desktop code.
#[cfg(target_os = "linux")]
fn block_on<F: std::future::Future>(f: F) -> F::Output {
    match tokio::runtime::Handle::try_current() {
        Ok(h) => tokio::task::block_in_place(|| h.block_on(f)),
        Err(_) => tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime")
            .block_on(f),
    }
}

// ---------------- leases ----------------

#[derive(Clone, Debug, Default)]
pub struct Lease {
    /// The viewer holding control, or `None` when the agent has it.
    pub human: Option<String>,
    pub epoch: u64,
    pub since: i64,
    pub reason: String,
}

impl Lease {
    pub fn view(&self) -> Value {
        use sha2::Digest;
        json!({
            "holder": if self.human.is_some() { "human" } else { "agent" },
            "epoch": self.epoch,
            "viewer_hash": self.human.as_ref().map(|v| hex::encode(&sha2::Sha256::digest(v.as_bytes())[..6])),
            "since": self.since,
            "reason": self.reason,
        })
    }
}

// ---------------- takeover recording ----------------

const MOD_CTRL: u8 = 1;
const MOD_ALT: u8 = 2;
const MOD_SUPER: u8 = 4;

#[derive(Default)]
struct Recorder {
    steps: Vec<Value>,
    mask: u8,
    down_at: Option<(u16, u16)>,
    last_click: Option<(u16, u16, Instant)>,
    typed: usize,
    typing_target: Option<Value>,
    typing_hidden: bool,
    mods: u8,
    scroll: Option<(&'static str, u32, (u16, u16))>,
    /// Accessibility tree for naming what was clicked (values stripped).
    tree: Vec<Node>,
    last_target: Option<(Value, bool)>,
}

fn element_at(tree: &[Node], x: i32, y: i32) -> Option<&Node> {
    tree.iter()
        .filter(|n| n.rect.is_some_and(|r| r.contains(x, y)))
        .filter(|n| {
            !matches!(
                n.role.as_str(),
                "frame" | "window" | "dialog" | "filler" | "panel" | "application"
            )
        })
        .min_by_key(|n| n.rect.map(|r| r.area()).unwrap_or(i64::MAX))
}

fn describe(n: &Node) -> Value {
    json!({ "role": n.role, "name": n.name, "window": n.window, "app": n.app })
}

impl Recorder {
    fn flush_typing(&mut self) {
        if self.typed == 0 {
            return;
        }
        let param = format!("text{}", self.steps.len() + 1);
        let target = self.typing_target.clone().unwrap_or(Value::Null);
        self.steps.push(json!({
            "by": "human",
            "action": { "type": [target, format!("{{{{{param}}}}}")] },
            "target": target,
            "param": param,
            "chars": self.typed,
            "hidden": self.typing_hidden,
        }));
        self.typed = 0;
    }

    fn flush_scroll(&mut self) {
        if let Some((dir, n, (x, y))) = self.scroll.take() {
            self.steps.push(
                json!({ "by": "human", "action": { "scroll": dir, "amount": n, "at": [x, y] } }),
            );
        }
    }

    fn click(&mut self, x: u16, y: u16, verb: &str) {
        self.flush_typing();
        self.flush_scroll();
        let target = element_at(&self.tree, x as i32, y as i32);
        let desc = target.map(describe);
        let hidden = target.is_some_and(|n| n.is_password() || n.role == "terminal");
        self.last_target = desc.clone().map(|d| (d, hidden));
        let action = match &desc {
            Some(d) => json!({ verb: d }),
            None => json!({ verb: [x, y] }),
        };
        self.steps
            .push(json!({ "by": "human", "action": action, "target": desc, "point": [x, y] }));
    }

    /// Feeds one input event; returns true after a click (the tree may need refreshing).
    fn feed(&mut self, input: &Input) -> bool {
        match *input {
            Input::Pointer { mask, x, y } => {
                let rising = mask & !self.mask;
                let falling = self.mask & !mask;
                self.mask = mask;
                let mut clicked = false;
                if rising & 1 != 0 {
                    self.down_at = Some((x, y));
                }
                if falling & 1 != 0 {
                    let (dx, dy) = self.down_at.take().unwrap_or((x, y));
                    let dist = (dx as i32 - x as i32).abs() + (dy as i32 - y as i32).abs();
                    if dist > 8 {
                        self.flush_typing();
                        self.steps.push(
                            json!({ "by": "human", "action": { "drag": [[dx, dy], [x, y]] } }),
                        );
                    } else {
                        let double = self.last_click.is_some_and(|(lx, ly, t)| {
                            t.elapsed() < Duration::from_millis(450)
                                && (lx as i32 - x as i32).abs() < 6
                                && (ly as i32 - y as i32).abs() < 6
                        });
                        if double && let Some(last) = self.steps.last_mut() {
                            if let Some(c) = last["action"].get("click").cloned() {
                                last["action"] = json!({ "dblclick": c });
                            }
                        } else {
                            self.click(x, y, "click");
                        }
                        self.last_click = Some((x, y, Instant::now()));
                        clicked = true;
                    }
                }
                if rising & 4 != 0 {
                    self.click(x, y, "rightclick");
                    clicked = true;
                }
                if rising & 2 != 0 {
                    self.click(x, y, "middleclick");
                }
                for (bit, dir) in [(8u8, "up"), (16, "down"), (32, "left"), (64, "right")] {
                    if rising & bit != 0 {
                        self.flush_typing();
                        match &mut self.scroll {
                            Some((d, n, _)) if *d == dir => *n += 1,
                            _ => {
                                self.flush_scroll();
                                self.scroll = Some((dir, 1, (x, y)));
                            }
                        }
                    }
                }
                clicked
            }
            Input::Key { down, keysym } => {
                let bit = match keysym {
                    0xffe3 | 0xffe4 => MOD_CTRL,
                    0xffe9 | 0xffea => MOD_ALT,
                    0xffeb | 0xffec | 0xffe7 | 0xffe8 => MOD_SUPER,
                    0xffe1 | 0xffe2 => return false, // Shift only changes characters
                    _ => 0,
                };
                if bit != 0 {
                    if down {
                        self.mods |= bit;
                    } else {
                        self.mods &= !bit;
                    }
                    return false;
                }
                if !down {
                    return false;
                }
                self.flush_scroll();
                let printable = (0x20..=0x7e).contains(&keysym)
                    || (0xa0..=0xff).contains(&keysym)
                    || keysym >= 0x0100_0000;
                if printable && self.mods & (MOD_CTRL | MOD_ALT | MOD_SUPER) == 0 {
                    if self.typed == 0 {
                        let (target, hidden) =
                            self.last_target.clone().unwrap_or((Value::Null, true));
                        self.typing_target = Some(target.clone()).filter(|t| !t.is_null());
                        // Unknown fields count as hidden: they could be anything.
                        self.typing_hidden = hidden || target.is_null();
                    }
                    self.typed += 1;
                } else if keysym == 0xff08 && self.typed > 0 {
                    self.typed -= 1;
                } else {
                    self.flush_typing();
                    let mut combo: Vec<String> = Vec::new();
                    if self.mods & MOD_CTRL != 0 {
                        combo.push("ctrl".into());
                    }
                    if self.mods & MOD_ALT != 0 {
                        combo.push("alt".into());
                    }
                    if self.mods & MOD_SUPER != 0 {
                        combo.push("super".into());
                    }
                    combo.push(key_name(keysym));
                    self.steps
                        .push(json!({ "by": "human", "action": { "key": combo.join("+") } }));
                }
                false
            }
            Input::Clipboard { bytes } => {
                self.flush_typing();
                self.steps
                    .push(json!({ "by": "human", "action": { "paste": bytes } }));
                false
            }
        }
    }

    fn finish(&mut self) -> Vec<Value> {
        self.flush_typing();
        self.flush_scroll();
        self.mask = 0;
        self.mods = 0;
        self.last_target = None;
        std::mem::take(&mut self.steps)
    }
}

/// Plain-English summary of recorded steps ("clicked "Save" (button in Order Form)").
pub fn summarize(steps: &[Value]) -> Vec<String> {
    let name = |t: &Value| -> String {
        if t.is_object() {
            let n = t["name"].as_str().unwrap_or("");
            let role = t["role"].as_str().unwrap_or("element");
            let w = t["window"].as_str().unwrap_or("");
            let mut s = if n.is_empty() {
                format!("a {role}")
            } else {
                format!("\"{n}\" ({role}")
            };
            if !n.is_empty() {
                if !w.is_empty() && w != n {
                    s.push_str(&format!(" in {w}"));
                }
                s.push(')');
            }
            s
        } else if let Some(p) = t.as_array() {
            format!(
                "at {},{}",
                p.first().unwrap_or(&json!(0)),
                p.get(1).unwrap_or(&json!(0))
            )
        } else {
            "somewhere".into()
        }
    };
    steps
        .iter()
        .map(|s| {
            let a = &s["action"];
            if let Some(t) = a.get("click") {
                format!("clicked {}", name(t))
            } else if let Some(t) = a.get("dblclick") {
                format!("double-clicked {}", name(t))
            } else if let Some(t) = a.get("rightclick") {
                format!("right-clicked {}", name(t))
            } else if let Some(t) = a.get("middleclick") {
                format!("middle-clicked {}", name(t))
            } else if let Some(t) = a.get("type") {
                let into = t
                    .get(0)
                    .filter(|x| !x.is_null())
                    .map(|x| format!(" into {}", name(x)))
                    .unwrap_or_default();
                let hidden = if s["hidden"] == true {
                    ", not recorded"
                } else {
                    ""
                };
                format!("typed {} characters{into}{hidden}", s["chars"])
            } else if let Some(k) = a.get("key") {
                format!("pressed {}", k.as_str().unwrap_or("a key"))
            } else if let Some(d) = a.get("scroll") {
                format!("scrolled {} {}", d.as_str().unwrap_or(""), a["amount"])
            } else if a.get("drag").is_some() {
                "dragged something".into()
            } else if a.get("paste").is_some() {
                "pasted text".into()
            } else {
                a.to_string()
            }
        })
        .collect()
}

// ---------------- the agent's desktop ----------------

#[derive(Clone, Debug, Default)]
struct Elem {
    bus: String,
    path: String,
    role: String,
    label: String,
    window: String,
}

#[derive(Default)]
struct State {
    next_ref: u32,
    refs: HashMap<(String, String), u32>,
    elems: HashMap<u32, Elem>,
    lines: Vec<String>,
    frame: Option<Frame>,
    /// (action key, screen key before, screen key after) of recent actions.
    history: VecDeque<(u64, u64, u64)>,
    /// Actions in a row that changed nothing visible.
    streak: u32,
    ocr: Option<(u64, Rect, Vec<OcrLine>)>,
}

/// One look at the screen.
pub struct View {
    pub text: String,
    pub lines: Vec<String>,
    pub frame: Frame,
    pub windows: Vec<Win>,
    nodes: Vec<Node>,
    ocr: Vec<OcrLine>,
}

impl View {
    /// Whether some text is on screen (element names and values, or OCR).
    fn contains(&self, needle: &str) -> bool {
        let n = needle.to_lowercase();
        self.lines.iter().any(|l| l.to_lowercase().contains(&n))
            || self.nodes.iter().any(|x| {
                x.name.to_lowercase().contains(&n)
                    || x.value
                        .as_deref()
                        .is_some_and(|v| v.to_lowercase().contains(&n))
            })
            || self.ocr.iter().any(|l| l.text.to_lowercase().contains(&n))
    }
}

/// What a target resolved to.
#[derive(Clone, Debug)]
struct Resolved {
    x: i32,
    y: i32,
    label: String,
    role: String,
    window: String,
    app: String,
    rect: Option<Rect>,
    via: &'static str,
    node: Option<Node>,
}

impl Resolved {
    fn describe(&self) -> Value {
        if self.via == "point" {
            return json!([self.x, self.y]);
        }
        json!({ "role": self.role, "name": self.label, "window": self.window, "app": self.app })
    }
    fn short(&self) -> String {
        match self.via {
            "point" => format!("at {},{}", self.x, self.y),
            _ if self.label.is_empty() => format!("{} at {},{}", self.role, self.x, self.y),
            _ => format!("\"{}\"", self.label),
        }
    }
}

/// A screenshot: (JPEG, width, height, scale, offset); screen = offset + image / scale.
pub type Shot = (Vec<u8>, u32, u32, f64, (i32, i32));

/// What the host checks before an action runs.
pub struct StepInfo {
    pub verb: String,
    /// Policy target, such as `desktop Order Form: click "Save"`.
    pub target: String,
    pub title: String,
    pub risky: bool,
}

/// The host side of an action: permission, journal and cancellation.
pub struct Hooks<'a> {
    pub authorize: &'a dyn Fn(&StepInfo) -> Result<()>,
    pub journal: &'a dyn Fn(Value),
    pub cancelled: &'a dyn Fn() -> bool,
    pub status: &'a dyn Fn(&str),
}

const INTERACTIVE: [&str; 24] = [
    "button",
    "toggle button",
    "check box",
    "radio button",
    "menu item",
    "check menu item",
    "radio menu item",
    "combo box",
    "text",
    "entry",
    "password text",
    "link",
    "list item",
    "page tab",
    "slider",
    "spin button",
    "tree item",
    "table cell",
    "menu",
    "push button menu",
    "switch",
    "terminal",
    "icon",
    "document text",
];
const TEXTUAL: [&str; 10] = [
    "label",
    "static",
    "paragraph",
    "caption",
    "status bar",
    "notification",
    "tool tip",
    "heading",
    "alert",
    "info bar",
];

pub struct AgentDesktop {
    pub agent: String,
    pub dir: PathBuf,
    pub backend: Backend,
    #[cfg(target_os = "linux")]
    a11y: Mutex<Option<Arc<crate::atspi::A11y>>>,
    state: Mutex<State>,
    lease: Mutex<Lease>,
    lease_cv: Condvar,
    recorder: Mutex<Recorder>,
    /// One action or observation at a time.
    op: Mutex<()>,
    pub last_used: AtomicI64,
    pub viewers: AtomicUsize,
    /// The conversation that last used the desktop (where a takeover's steps are journaled).
    pub session: Mutex<Option<String>>,
    /// What the person did during the last takeover.
    last_takeover: Mutex<Vec<Value>>,
    journal: Arc<Journal>,
    ocr: bool,
}

impl AgentDesktop {
    fn new(
        agent: &str,
        dir: PathBuf,
        backend: Backend,
        journal: Arc<Journal>,
        ocr: bool,
    ) -> AgentDesktop {
        AgentDesktop {
            agent: agent.to_string(),
            dir,
            backend,
            #[cfg(target_os = "linux")]
            a11y: Mutex::new(None),
            state: Mutex::new(State {
                next_ref: 1,
                ..Default::default()
            }),
            lease: Mutex::new(Lease::default()),
            lease_cv: Condvar::new(),
            recorder: Mutex::new(Recorder::default()),
            op: Mutex::new(()),
            last_used: AtomicI64::new(crate::journal::now()),
            viewers: AtomicUsize::new(0),
            session: Mutex::new(None),
            last_takeover: Mutex::new(Vec::new()),
            journal,
            ocr,
        }
    }

    pub fn size(&self) -> (u32, u32) {
        self.backend.size()
    }

    pub fn surface(&self) -> &'static str {
        self.backend.surface()
    }

    fn scratch(&self) -> PathBuf {
        self.dir.join("tmp")
    }

    pub fn touch(&self, session: Option<&str>) {
        self.last_used
            .store(crate::journal::now(), Ordering::SeqCst);
        if let Some(s) = session {
            *self.session.lock().unwrap() = Some(s.to_string());
        }
    }

    /// The RFB socket viewers connect to (Linux).
    pub fn rfb_socket(&self) -> Option<PathBuf> {
        match &self.backend {
            #[cfg(target_os = "linux")]
            Backend::X11(d) => Some(d.rfb.clone()),
            _ => None,
        }
    }

    /// Environment for apps started on this desktop.
    pub fn app_env(&self) -> Vec<(String, String)> {
        match &self.backend {
            #[cfg(target_os = "linux")]
            Backend::X11(d) => d.env(),
            _ => vec![],
        }
    }

    pub fn alive(&self) -> bool {
        match &self.backend {
            #[cfg(target_os = "linux")]
            Backend::X11(d) => d.alive(),
            #[cfg(target_os = "macos")]
            Backend::Mac(_) => true,
            Backend::Unsupported => false,
        }
    }

    /// The X display (Linux), for starting apps on it.
    #[cfg(target_os = "linux")]
    pub fn display(&self) -> Option<&crate::x11::Display> {
        match &self.backend {
            Backend::X11(d) => Some(d),
            _ => None,
        }
    }

    pub fn stop(&self) {
        #[cfg(target_os = "linux")]
        if let Backend::X11(d) = &self.backend {
            d.stop();
        }
    }

    // ---- accessibility ----

    #[cfg(target_os = "linux")]
    fn a11y(&self) -> Option<Arc<crate::atspi::A11y>> {
        let mut g = self.a11y.lock().unwrap();
        if g.is_none()
            && let Backend::X11(d) = &self.backend
            && let Some(bus) = &d.bus
        {
            *g = block_on(crate::atspi::A11y::connect(bus))
                .ok()
                .map(Arc::new);
        }
        g.clone()
    }

    fn tree(&self) -> Vec<Node> {
        #[cfg(target_os = "linux")]
        if let Some(a) = self.a11y() {
            let r = block_on(async {
                tokio::time::timeout(Duration::from_secs(5), a.tree(1500)).await
            });
            match r {
                Ok(Ok(nodes)) => return nodes,
                _ => *self.a11y.lock().unwrap() = None,
            }
        }
        vec![]
    }

    fn ocr_cached(&self, frame: &Frame, region: Rect) -> Vec<OcrLine> {
        if !self.ocr || crate::screen::tesseract().is_none() {
            return vec![];
        }
        let key = {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            frame.crop(region).rgb.hash(&mut h);
            h.finish()
        };
        if let Some((k, r, lines)) = &self.state.lock().unwrap().ocr
            && *k == key
            && *r == region
        {
            return lines.clone();
        }
        let lines = crate::screen::ocr(frame, Some(region), &self.scratch()).unwrap_or_default();
        self.state.lock().unwrap().ocr = Some((key, region, lines.clone()));
        lines
    }

    // ---- observation ----

    fn observe(&self, with_ocr: bool) -> Result<View> {
        let frame = self.backend.capture(&self.scratch())?;
        let windows = self.backend.windows();
        let nodes = self.tree();
        let (w, h) = self.size();
        let mut lines: Vec<String> = Vec::new();
        let mut ocr_all: Vec<OcrLine> = Vec::new();
        let mut st = self.state.lock().unwrap();
        // Windows in the order the model should read them: active first, then front to back.
        let mut order: Vec<&Win> = windows.iter().filter(|w| w.active).collect();
        order.extend(windows.iter().rev().filter(|w| !w.active));
        let a11y_windows: Vec<usize> = nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.parent.is_none())
            .map(|(i, _)| i)
            .collect();
        let mut shown: Vec<usize> = Vec::new();
        let mut ocr_budget = 2;
        for win in &order {
            let matched = a11y_windows.iter().copied().find(|&i| {
                !shown.contains(&i)
                    && (nodes[i].name == win.name
                        || nodes[i].rect.is_some_and(|r| {
                            r.x.abs_diff(win.rect.x) < 40
                                && r.y.abs_diff(win.rect.y) < 60
                                && nodes[i].name.is_empty()
                        }))
            });
            let mut head = format!("window \"{}\"", win.name);
            if win.active {
                head.push_str(" (active)");
            }
            match matched {
                Some(i) if node_count(&nodes, i) > 1 => {
                    shown.push(i);
                    lines.push(head);
                    render_window(&nodes, i, &mut st, &mut lines);
                }
                _ => {
                    if with_ocr && ocr_budget > 0 && self.ocr {
                        ocr_budget -= 1;
                        head.push_str(" · no accessibility; text by OCR");
                        lines.push(head);
                        let found = self.ocr_cached_unlocked(&frame, win.rect, &mut st);
                        for l in &found {
                            let (cx, cy) = l.rect.center();
                            lines.push(format!("~ \"{}\" @{cx},{cy}", clip(&l.text, 100)));
                        }
                        ocr_all.extend(found);
                    } else {
                        head.push_str(" · no accessibility");
                        lines.push(head);
                    }
                }
            }
        }
        // Accessible windows the window list didn't include.
        for i in a11y_windows {
            if !shown.contains(&i) && node_count(&nodes, i) > 1 {
                lines.push(format!("window \"{}\"", nodes[i].name));
                render_window(&nodes, i, &mut st, &mut lines);
            }
        }
        let surface = self.surface();
        if lines.is_empty() {
            if surface == "screen" && with_ocr {
                let found =
                    self.ocr_cached_unlocked(&frame, Rect::new(0, 0, w as i32, h as i32), &mut st);
                for l in &found {
                    let (cx, cy) = l.rect.center();
                    lines.push(format!("~ \"{}\" @{cx},{cy}", clip(&l.text, 100)));
                }
                ocr_all.extend(found);
            } else if surface == "desktop" {
                lines.push(format!(
                    "(no windows open. Open an app with desktop.launch(\"Terminal\"), a name or a command. Installed: {})",
                    crate::apps::summary(&crate::apps::installed())
                ));
            }
        }
        let header = match surface {
            "screen" => format!("screen {w}×{h} (your main display)"),
            _ => format!(
                "desktop {w}×{h} · {} window{}",
                windows.len(),
                if windows.len() == 1 { "" } else { "s" }
            ),
        };
        let text = std::iter::once(header)
            .chain(lines.iter().cloned())
            .collect::<Vec<_>>()
            .join("\n");
        Ok(View {
            text,
            lines,
            frame,
            windows,
            nodes,
            ocr: ocr_all,
        })
    }

    fn ocr_cached_unlocked(&self, frame: &Frame, region: Rect, st: &mut State) -> Vec<OcrLine> {
        if crate::screen::tesseract().is_none() {
            return vec![];
        }
        let key = {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            frame.crop(region).rgb.hash(&mut h);
            h.finish()
        };
        if let Some((k, r, lines)) = &st.ocr
            && *k == key
            && *r == region
        {
            return lines.clone();
        }
        let lines = crate::screen::ocr(frame, Some(region), &self.scratch()).unwrap_or_default();
        st.ocr = Some((key, region, lines.clone()));
        lines
    }

    /// Waits while a person has control. Returns whether it waited.
    fn wait_turn(&self, hooks: &Hooks) -> Result<bool> {
        let mut l = self.lease.lock().unwrap();
        if l.human.is_none() {
            return Ok(false);
        }
        (hooks.status)("waiting for you to hand back the screen");
        let start = Instant::now();
        while l.human.is_some() {
            if (hooks.cancelled)() {
                bail!("the turn was stopped");
            }
            if start.elapsed() > Duration::from_secs(30 * 60) {
                bail!("the user still has control of the screen; ask them to hand it back");
            }
            l = self
                .lease_cv
                .wait_timeout(l, Duration::from_millis(300))
                .unwrap()
                .0;
        }
        Ok(true)
    }

    /// The whole screen as lines (refs for elements, OCR for apps without accessibility).
    pub fn snapshot(&self, hooks: &Hooks) -> Result<String> {
        self.wait_turn(hooks)?;
        let _op = self.op.lock().unwrap();
        let v = self.observe(true)?;
        let mut st = self.state.lock().unwrap();
        st.lines = v.lines.clone();
        st.frame = Some(v.frame);
        Ok(v.text)
    }

    /// A screenshot (JPEG), optionally of one region, with element refs drawn in yellow.
    /// Returns (jpeg, width, height, scale, offset): screen = offset + image / scale.
    pub fn screenshot(
        &self,
        region: Option<Rect>,
        marks: bool,
        max: (u32, u32),
        hooks: &Hooks,
    ) -> Result<Shot> {
        self.wait_turn(hooks)?;
        let _op = self.op.lock().unwrap();
        let mut frame = self.backend.capture(&self.scratch())?;
        if marks {
            let nodes = self.tree();
            let st = self.state.lock().unwrap();
            for n in &nodes {
                let Some(r) = n.rect else { continue };
                if let Some(id) = st.refs.get(&n.key()) {
                    frame.outline(r, [255, 214, 0], 2);
                    frame.label(
                        r.x,
                        (r.y - 14).max(0),
                        &id.to_string(),
                        [0, 0, 0],
                        [255, 214, 0],
                    );
                }
            }
        }
        let (w, h) = self.size();
        let region = region.and_then(|r| r.clamp(w, h));
        let (img, offset) = match region {
            Some(r) => {
                let crop = frame.crop(r);
                // Enlarge small regions so details are readable.
                let s = (max.0 as f64 / crop.w as f64)
                    .min(max.1 as f64 / crop.h as f64)
                    .min(3.0);
                let img = crop.resized(
                    ((crop.w as f64 * s) as u32).max(1),
                    ((crop.h as f64 * s) as u32).max(1),
                );
                (img, (r.x, r.y))
            }
            None => (frame.fit(max.0, max.1).0, (0, 0)),
        };
        let scale = match region {
            Some(r) => img.w as f64 / r.w as f64,
            None => img.w as f64 / w as f64,
        };
        Ok((img.jpeg(72)?, img.w, img.h, scale, offset))
    }

    /// Text on screen (or in one region) by OCR, with positions.
    pub fn read(&self, region: Option<Rect>, hooks: &Hooks) -> Result<Vec<Value>> {
        self.wait_turn(hooks)?;
        let _op = self.op.lock().unwrap();
        crate::screen::tesseract()
            .context("reading text needs tesseract (install tesseract or tesseract-ocr)")?;
        let frame = self.backend.capture(&self.scratch())?;
        let (w, h) = self.size();
        let r = region.unwrap_or(Rect::new(0, 0, w as i32, h as i32));
        let lines = crate::screen::ocr(&frame, Some(r), &self.scratch())?;
        Ok(lines
            .iter()
            .map(|l| {
                let (x, y) = l.rect.center();
                json!({ "text": l.text, "x": x, "y": y, "box": [l.rect.x, l.rect.y, l.rect.w, l.rect.h] })
            })
            .collect())
    }

    pub fn windows(&self) -> Vec<Win> {
        self.backend.windows()
    }

    /// Waits (up to `max`) until the screen stops changing.
    pub fn wait_quiet(&self, max: Duration) {
        let _op = self.op.lock().unwrap();
        let _ = self.settle(max);
    }

    /// Where the pointer is, in screen pixels.
    pub fn pointer(&self) -> (i32, i32) {
        self.backend.pointer()
    }

    /// Elements and on-screen text matching `text`.
    pub fn find(&self, text: &str, hooks: &Hooks) -> Result<Vec<Value>> {
        self.wait_turn(hooks)?;
        let _op = self.op.lock().unwrap();
        let v = self.observe(false)?;
        let n = text.to_lowercase();
        let mut out = Vec::new();
        let st = self.state.lock().unwrap();
        for node in &v.nodes {
            let label = node.name.to_lowercase();
            if !label.is_empty() && label.contains(&n) {
                let (x, y) = node.rect.map(|r| r.center()).unwrap_or((-1, -1));
                let r = st.refs.get(&node.key()).map(|i| format!("d{i}"));
                out.push(json!({ "ref": r, "role": node.role, "name": node.name, "window": node.window, "x": x, "y": y }));
            }
        }
        drop(st);
        if out.is_empty() {
            let (w, h) = self.size();
            let lines = self.ocr_cached(&v.frame, Rect::new(0, 0, w as i32, h as i32));
            if let Some(r) = crate::screen::find_text(&lines, text) {
                let (x, y) = r.center();
                out.push(
                    json!({ "ref": null, "role": "text (OCR)", "name": text, "x": x, "y": y }),
                );
            }
        }
        Ok(out)
    }

    /// Where a target is: `{x, y, box}` in screen pixels.
    pub fn locate(&self, target: &Value, hooks: &Hooks) -> Result<Rect> {
        self.wait_turn(hooks)?;
        let _op = self.op.lock().unwrap();
        let v = self.observe(false)?;
        if let Some(name) = target.get("window").and_then(|w| w.as_str()) {
            let n = name.to_lowercase();
            return v
                .windows
                .iter()
                .find(|w| w.name.to_lowercase().contains(&n))
                .map(|w| w.rect)
                .ok_or_else(|| anyhow!("no window called \"{name}\""));
        }
        let r = self.resolve(target, &v)?;
        Ok(r.rect.unwrap_or(Rect::new(r.x - 40, r.y - 20, 80, 40)))
    }

    /// Brings the first window whose title contains `name` to the front.
    pub fn focus(&self, name: &str) -> Result<String> {
        let n = name.to_lowercase();
        let wins = self.backend.windows();
        let w = wins
            .iter()
            .rev()
            .find(|w| w.name.to_lowercase() == n)
            .or_else(|| {
                wins.iter()
                    .rev()
                    .find(|w| w.name.to_lowercase().contains(&n))
            })
            .ok_or_else(|| {
                anyhow!(
                    "no window called \"{name}\" (open: {})",
                    wins.iter()
                        .map(|w| format!("\"{}\"", w.name))
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            })?;
        self.backend.activate(w.id)?;
        Ok(w.name.clone())
    }

    // ---- resolving targets ----

    fn find_node<'a>(
        &self,
        nodes: &'a [Node],
        windows: &[Win],
        pred: &dyn Fn(&Node, &str) -> bool,
    ) -> Option<&'a Node> {
        let active = windows
            .iter()
            .find(|w| w.active)
            .map(|w| w.name.clone())
            .unwrap_or_default();
        let labels = derived_labels(nodes);
        let candidates: Vec<(usize, &Node)> = nodes
            .iter()
            .enumerate()
            .filter(|(i, n)| {
                n.rect.is_some() && pred(n, labels.get(i).map(String::as_str).unwrap_or(&n.name))
            })
            .collect();
        let rank = |n: &Node| {
            (
                !INTERACTIVE.contains(&n.role.as_str()),
                n.window != active,
                n.rect.map(|r| r.area()).unwrap_or(0),
            )
        };
        candidates
            .into_iter()
            .map(|(_, n)| n)
            .min_by_key(|n| rank(n))
    }

    fn resolve(&self, target: &Value, view: &View) -> Result<Resolved> {
        let point = |x: i64, y: i64| Resolved {
            x: x as i32,
            y: y as i32,
            label: String::new(),
            role: String::new(),
            window: window_at(&view.windows, x as i32, y as i32),
            app: String::new(),
            rect: None,
            via: "point",
            node: None,
        };
        let from_node = |n: &Node, via: &'static str| -> Resolved {
            let r = n.rect.unwrap_or_default();
            let (x, y) = r.center();
            Resolved {
                x,
                y,
                label: if n.name.is_empty() {
                    label_of(&view.nodes, n)
                } else {
                    n.name.clone()
                },
                role: n.role.clone(),
                window: n.window.clone(),
                app: n.app.clone(),
                rect: n.rect,
                via,
                node: Some(n.clone()),
            }
        };
        match target {
            Value::Array(p) if p.len() == 2 => {
                return Ok(point(
                    p[0].as_i64().unwrap_or(0),
                    p[1].as_i64().unwrap_or(0),
                ));
            }
            Value::Object(o) if o.contains_key("x") && o.contains_key("y") => {
                return Ok(point(
                    o["x"].as_i64().unwrap_or(0),
                    o["y"].as_i64().unwrap_or(0),
                ));
            }
            _ => {}
        }
        let as_ref = target
            .as_str()
            .or(target.get("ref").and_then(|r| r.as_str()))
            .and_then(|s| s.trim().strip_prefix('d'))
            .and_then(|n| n.parse::<u32>().ok());
        if let Some(id) = as_ref {
            let elem = self
                .state
                .lock()
                .unwrap()
                .elems
                .get(&id)
                .cloned()
                .ok_or_else(|| {
                    anyhow!("d{id} isn't a ref from this desktop; take a fresh desktop.snapshot()")
                })?;
            if let Some(n) = view
                .nodes
                .iter()
                .find(|n| n.bus == elem.bus && n.path == elem.path)
            {
                return Ok(from_node(n, "a11y"));
            }
            // Stale: the app re-created the element. Find it again by role, label and window.
            let found = self.find_node(&view.nodes, &view.windows, &|n, label| {
                n.role == elem.role
                    && label == elem.label
                    && (n.window == elem.window || elem.window.is_empty())
            });
            if let Some(n) = found {
                let mut st = self.state.lock().unwrap();
                st.refs.insert(n.key(), id);
                if let Some(e) = st.elems.get_mut(&id) {
                    e.bus = n.bus.clone();
                    e.path = n.path.clone();
                }
                return Ok(from_node(n, "a11y"));
            }
            bail!(
                "d{id} ({} \"{}\") is no longer on screen",
                elem.role,
                elem.label
            );
        }
        // By description: {text}, {role, name, window} (as replays record them), or a string.
        let (text, role, window) = match target {
            Value::String(s) => (s.clone(), None, None),
            Value::Object(o) => (
                o.get("text")
                    .or(o.get("name"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                o.get("role").and_then(|v| v.as_str()).map(String::from),
                o.get("window")
                    .and_then(|v| v.as_str())
                    .map(String::from)
                    .filter(|w| !w.is_empty()),
            ),
            _ => bail!("a target is a ref like \"d12\", {{text: \"Save\"}}, or a point [x, y]"),
        };
        let t = text.to_lowercase();
        let fits = |n: &Node| {
            role.as_deref().is_none_or(|r| n.role == r)
                && window.as_deref().is_none_or(|w| n.window == w)
        };
        // A role alone ({role: "password text"}) picks the first such element.
        let exact = self.find_node(&view.nodes, &view.windows, &|n, label| {
            fits(n) && (label.to_lowercase() == t || (t.is_empty() && role.is_some()))
        });
        let loose = || {
            self.find_node(&view.nodes, &view.windows, &|n, label| {
                fits(n) && !t.is_empty() && label.to_lowercase().contains(&t)
            })
        };
        if let Some(n) = exact.or_else(loose) {
            return Ok(from_node(n, "a11y"));
        }
        if role.is_some() && t.is_empty() {
            bail!("no {} on screen", role.unwrap_or_default());
        }
        // No accessible element: look for the text on screen.
        let (w, h) = self.size();
        let lines = if view.ocr.is_empty() {
            self.ocr_cached(&view.frame, Rect::new(0, 0, w as i32, h as i32))
        } else {
            view.ocr.clone()
        };
        if let Some(r) = crate::screen::find_text(&lines, &text) {
            let (x, y) = r.center();
            return Ok(Resolved {
                x,
                y,
                label: text.clone(),
                role: "text".into(),
                window: window_at(&view.windows, x, y),
                app: String::new(),
                rect: Some(r),
                via: "ocr",
                node: None,
            });
        }
        bail!("nothing called \"{text}\" on screen")
    }

    /// Why an element can't be used right now, if it can't.
    fn not_ready(&self, r: &Resolved, view: &View) -> Option<String> {
        let (w, h) = self.size();
        if r.x < 0 || r.y < 0 || r.x >= w as i32 || r.y >= h as i32 {
            return Some(format!("{} is off screen", r.short()));
        }
        if let Some(n) = &r.node {
            if !(n.has(state::SENSITIVE) || n.has(state::ENABLED))
                && INTERACTIVE.contains(&n.role.as_str())
            {
                return Some(format!("{} is disabled", r.short()));
            }
            // Covered by another window?
            let top = view
                .windows
                .iter()
                .rev()
                .find(|win| win.rect.contains(r.x, r.y));
            if let Some(top) = top
                && !n.window.is_empty()
                && top.name != n.window
                && view.windows.iter().any(|win| win.name == n.window)
            {
                return Some(format!(
                    "{} is covered by the window \"{}\"",
                    r.short(),
                    top.name
                ));
            }
        }
        None
    }

    /// Resolves and waits (up to `timeout`) until the target can be used.
    fn ready(
        &self,
        target: &Value,
        view: &mut View,
        timeout: Duration,
        hooks: &Hooks,
    ) -> Result<Resolved> {
        let start = Instant::now();
        loop {
            let err = match self.resolve(target, view) {
                Ok(r) => match self.not_ready(&r, view) {
                    None => return Ok(r),
                    Some(why) => why,
                },
                Err(e) => format!("{e:#}"),
            };
            if start.elapsed() >= timeout || (hooks.cancelled)() {
                bail!("{err}");
            }
            std::thread::sleep(Duration::from_millis(200));
            *view = self.observe(false)?;
        }
    }

    /// Waits until the screen stops changing (ignoring a blinking caret).
    fn settle(&self, max: Duration) -> Result<Frame> {
        let start = Instant::now();
        let mut last = self.backend.capture(&self.scratch())?;
        let mut quiet = 0;
        loop {
            std::thread::sleep(Duration::from_millis(60));
            let f = self.backend.capture(&self.scratch())?;
            let significant = f.changed(&last, 4).iter().any(|r| r.area() > 2 * 256);
            quiet = if significant { 0 } else { quiet + 1 };
            last = f;
            if (quiet >= 3 && start.elapsed() > Duration::from_millis(200)) || start.elapsed() > max
            {
                return Ok(last);
            }
        }
    }

    // ---- acting ----

    /// Runs actions in order and returns what changed. Stops at the first failure; input that
    /// was already sent is never repeated automatically.
    pub fn act(&self, actions: &[Value], expect: &Value, hooks: &Hooks) -> Result<Value> {
        let epoch0 = self.lease.lock().unwrap().epoch;
        self.wait_turn(hooks)?;
        let _op = self.op.lock().unwrap();
        self.touch(None);
        let mut view = self.observe(false)?;
        let before_lines = self.state.lock().unwrap().lines.clone();
        let first_frame = view.frame.clone();
        let mut done = 0;
        let mut notes: Vec<String> = Vec::new();
        let mut error: Option<String> = None;
        let mut uncertain = false;
        let (w, h) = self.size();
        for (i, act) in actions.iter().enumerate() {
            if (hooks.cancelled)() {
                error = Some("stopped".into());
                break;
            }
            // A takeover in the middle: the rest of the plan may no longer fit the screen.
            if self.lease.lock().unwrap().epoch != epoch0
                || self.lease.lock().unwrap().human.is_some()
            {
                drop(_op);
                self.wait_turn(hooks)?;
                let did = summarize(&self.last_takeover.lock().unwrap());
                let snap = self.snapshot(hooks)?;
                return Ok(json!({
                    "ok": false,
                    "done": done,
                    "error": "you took over the screen, so the remaining actions didn't run",
                    "human": did,
                    "view": snap,
                }));
            }
            let (verb, target, arg) = parse_action(act)?;
            let screen_key = screen_key(&view);
            // Resolve and wait for the element; safe to retry, nothing has been sent yet.
            let resolved = match &target {
                Some(t) => {
                    let timeout =
                        Duration::from_millis(act["timeout"].as_u64().unwrap_or(5000).min(30_000));
                    let mut attempt = 0;
                    loop {
                        match self.ready(t, &mut view, timeout / 3, hooks) {
                            Ok(r) => break Some(r),
                            Err(e) if attempt >= 2 => {
                                error = Some(format!("action {}: {e:#}", i + 1));
                                break None;
                            }
                            Err(_) => attempt += 1,
                        }
                    }
                }
                None => None,
            };
            if error.is_some() {
                break;
            }
            let label = resolved.as_ref().map(|r| r.short()).unwrap_or_default();
            let window = resolved
                .as_ref()
                .map(|r| r.window.clone())
                .filter(|w| !w.is_empty())
                .unwrap_or_else(|| {
                    view.windows
                        .iter()
                        .find(|w| w.active)
                        .map(|w| w.name.clone())
                        .unwrap_or_default()
                });
            let is_risky = match verb.as_str() {
                "click" | "dblclick" | "tripleclick" => {
                    resolved.as_ref().is_some_and(|r| risky(&r.label))
                }
                "key" => {
                    arg.as_str().is_some_and(|k| {
                        k.to_lowercase().contains("enter") || k.to_lowercase().contains("return")
                    }) && view
                        .nodes
                        .iter()
                        .any(|n| n.has(state::FOCUSED) && risky(&n.name))
                }
                "type" => act["submit"] == true,
                _ => false,
            };
            let gate_target = match verb.as_str() {
                "type" => format!("{} {window}: type into {label}", self.surface()),
                "key" => format!(
                    "{} {window}: press {}",
                    self.surface(),
                    arg.as_str().unwrap_or("")
                ),
                v => format!("{} {window}: {v} {label}", self.surface()),
            };
            let title = match verb.as_str() {
                "type" => format!("Type into {label} in {window}"),
                "key" => format!("Press {} in {window}", arg.as_str().unwrap_or("")),
                v => format!("{} {label} in {window}", capitalize(v)),
            };
            // Loop detection: the same action on the same unchanged screen.
            let action_key = {
                let mut hs = std::collections::hash_map::DefaultHasher::new();
                verb.hash(&mut hs);
                label.hash(&mut hs);
                arg.to_string().hash(&mut hs);
                hs.finish()
            };
            {
                let st = self.state.lock().unwrap();
                let fruitless = st
                    .history
                    .iter()
                    .filter(|(k, b, a)| *k == action_key && *b == screen_key && a == b)
                    .count();
                if act["again"] != true && fruitless >= 2 {
                    error = Some(format!(
                        "action {}: {verb} {label} was tried twice on this same screen and nothing changed; try something else (another element, the keyboard, or desktop.screenshot() to look)",
                        i + 1
                    ));
                    break;
                }
                if act["again"] != true
                    && is_risky
                    && st
                        .history
                        .iter()
                        .any(|(k, b, _)| *k == action_key && *b == screen_key)
                {
                    error = Some(format!(
                        "action {}: {verb} {label} was already done on this screen and may have worked without a visible change; check before repeating it, or pass again: true",
                        i + 1
                    ));
                    break;
                }
            }
            if verb != "wait" && verb != "waitFor" {
                let info = StepInfo {
                    verb: verb.clone(),
                    target: gate_target,
                    title,
                    risky: is_risky,
                };
                if let Err(e) = (hooks.authorize)(&info) {
                    error = Some(format!("action {}: {e:#}", i + 1));
                    break;
                }
            }
            let shown_arg = if act["secret"] == true {
                json!("•••")
            } else {
                act.get("recordAs").cloned().unwrap_or(arg.clone())
            };
            let record = json!({
                "verb": verb,
                "action": record_action(&verb, resolved.as_ref(), &shown_arg, act),
                "target": resolved.as_ref().map(|r| r.describe()),
                "point": resolved.as_ref().map(|r| json!([r.x, r.y])),
                "rect": resolved.as_ref().and_then(|r| r.rect),
                "window": window,
                "risky": is_risky,
            });
            let mut start_rec = record.clone();
            start_rec["phase"] = json!("start");
            (hooks.journal)(start_rec);
            let before = view.frame.clone();
            let sent = self.dispatch(&verb, resolved.as_ref(), &arg, act, &view, (w, h), hooks);
            let settled = match &sent {
                Ok(()) => self.settle(Duration::from_millis(if verb == "wait" {
                    500
                } else {
                    3000
                })),
                Err(_) => self.backend.capture(&self.scratch()),
            };
            let after = settled.unwrap_or_else(|_| before.clone());
            let regions = after.changed(&before, 6);
            let changed = regions.iter().any(|r| r.area() > 2 * 256);
            let mut done_rec = record.clone();
            done_rec["phase"] = json!("done");
            done_rec["ok"] = json!(sent.is_ok());
            done_rec["changed"] = json!(changed);
            if let Err(e) = &sent {
                done_rec["error"] = json!(format!("{e:#}"));
            }
            (hooks.journal)(done_rec);
            view = self.observe(false)?;
            // Progress is judged on what the screen says (element lines), not on pixels a
            // hover highlight or caret can change; screens without accessibility use pixels.
            let after_key = screen_key_of(&view);
            {
                let mut st = self.state.lock().unwrap();
                st.history.push_back((action_key, screen_key, after_key));
                while st.history.len() > 30 {
                    st.history.pop_front();
                }
                st.streak = if after_key != screen_key || verb == "wait" || verb == "waitFor" {
                    0
                } else {
                    st.streak + 1
                };
            }
            if let Err(e) = sent {
                error = Some(format!("action {}: {e:#}", i + 1));
                uncertain = verb != "waitFor";
                break;
            }
            done += 1;
            if is_risky && !changed {
                uncertain = true;
                notes.push(format!("{verb} {label} showed no visible change; it may or may not have worked, so check before doing it again"));
            }
        }
        // Expected state, checked once at the end.
        let mut ok = error.is_none();
        if ok
            && expect.is_object()
            && !expect.as_object().is_some_and(|o| o.is_empty())
            && let Some(problem) = self.check_expect(expect, &mut view, hooks)?
        {
            ok = false;
            error = Some(format!("expected {problem}"));
        }
        let mut st = self.state.lock().unwrap();
        let (diff, total) = crate::browser::diff(&before_lines, &view.lines, 40);
        let streak = st.streak;
        st.lines = view.lines.clone();
        st.frame = Some(view.frame.clone());
        drop(st);
        let regions = view.frame.changed(&first_frame, 6);
        let mut out = String::new();
        out.push_str(&match &error {
            None => format!("✓ {done} action{}", if done == 1 { "" } else { "s" }),
            Some(e) => format!("✗ {e} ({done} done)"),
        });
        let big: Vec<String> = regions
            .iter()
            .filter(|r| r.area() > 2 * 256)
            .map(|r| r.to_string())
            .collect();
        if big.is_empty() {
            out.push_str(" · no visible change");
        } else {
            out.push_str(&format!(" · screen changed: {}", big.join("; ")));
        }
        for n in &notes {
            out.push_str(&format!("\n! {n}"));
        }
        if streak >= 4 {
            out.push_str(&format!("\n! the last {streak} actions changed nothing on screen; look with desktop.screenshot() before trying more"));
        }
        if diff.is_empty() {
            if !big.is_empty() && view.lines.len() < 4 {
                out.push_str(
                    "\n(no accessible text changed; desktop.screenshot() shows what's there)",
                );
            }
        } else {
            out.push_str("\nchanges:\n");
            out.push_str(&diff.join("\n"));
            if total > diff.len() {
                out.push_str(&format!(
                    "\n… {} more changes (desktop.snapshot() for everything)",
                    total - diff.len()
                ));
            }
        }
        if !ok && diff.is_empty() {
            out.push('\n');
            out.push_str(&view.text);
        }
        Ok(json!({ "ok": ok, "done": done, "error": error, "uncertain": uncertain, "view": out }))
    }

    fn check_expect(
        &self,
        expect: &Value,
        view: &mut View,
        hooks: &Hooks,
    ) -> Result<Option<String>> {
        let timeout = Duration::from_millis(expect["timeout"].as_u64().unwrap_or(4000).min(30_000));
        let start = Instant::now();
        loop {
            let mut problem = None;
            if let Some(t) = expect["text"].as_str()
                && !self.view_has(view, t)
            {
                problem = Some(format!("\"{t}\" on screen"));
            }
            if let Some(t) = expect["gone"].as_str()
                && self.view_has(view, t)
            {
                problem = Some(format!("\"{t}\" to be gone"));
            }
            if let Some(w) = expect["window"].as_str()
                && !view
                    .windows
                    .iter()
                    .any(|x| x.name.to_lowercase().contains(&w.to_lowercase()))
                && !view.nodes.iter().any(|n| {
                    n.parent.is_none() && n.name.to_lowercase().contains(&w.to_lowercase())
                })
            {
                problem = Some(format!("a window \"{w}\""));
            }
            if let Some(f) = expect["focused"].as_str() {
                let focused = view.nodes.iter().find(|n| n.has(state::FOCUSED));
                if !focused.is_some_and(|n| n.name.to_lowercase().contains(&f.to_lowercase())) {
                    problem = Some(format!("\"{f}\" to have focus"));
                }
            }
            if problem.is_none() || start.elapsed() >= timeout || (hooks.cancelled)() {
                return Ok(problem);
            }
            std::thread::sleep(Duration::from_millis(250));
            *view = self.observe(false)?;
        }
    }

    fn view_has(&self, view: &View, text: &str) -> bool {
        if view.contains(text) {
            return true;
        }
        let (w, h) = self.size();
        let lines = self.ocr_cached(&view.frame, Rect::new(0, 0, w as i32, h as i32));
        let n = text.to_lowercase();
        lines.iter().any(|l| l.text.to_lowercase().contains(&n))
    }

    #[allow(clippy::too_many_arguments)]
    fn dispatch(
        &self,
        verb: &str,
        r: Option<&Resolved>,
        arg: &Value,
        act: &Value,
        view: &View,
        (w, h): (u32, u32),
        hooks: &Hooks,
    ) -> Result<()> {
        if !matches!(verb, "wait" | "waitFor") {
            self.backend.before_input()?;
        }
        let at = || r.map(|r| (r.x, r.y));
        let need = || at().ok_or_else(|| anyhow!("{verb} needs a target"));
        match verb {
            "click" | "dblclick" | "tripleclick" | "rightclick" | "middleclick" => {
                let (x, y) = need()?;
                let (button, count) = match verb {
                    "dblclick" => (1, 2),
                    "tripleclick" => (1, 3),
                    "rightclick" => (3, 1),
                    "middleclick" => (2, 1),
                    _ => (1, 1),
                };
                let mods: Vec<u32> = match act["modifiers"].as_str() {
                    Some(m) if !m.is_empty() => parse_keys(m)?,
                    _ => vec![],
                };
                if mods.is_empty() {
                    self.backend.click(x, y, button, count)
                } else {
                    // Hold modifiers around the click.
                    self.hold_while(&mods, || self.backend.click(x, y, button, count))
                }
            }
            "hover" => {
                let (x, y) = need()?;
                self.backend.move_to(x, y)
            }
            "mouse" => self.backend.button(arg.as_str() == Some("down")),
            "drag" => {
                let to = act["to"].clone();
                let to = match self.resolve(&to, view) {
                    Ok(t) => (t.x, t.y),
                    Err(e) => bail!("drag needs a destination: {e:#}"),
                };
                self.backend.drag(need()?, to)
            }
            "type" => {
                let text = arg.as_str().context("type needs text")?;
                if let Some((x, y)) = at() {
                    self.backend.click(x, y, 1, 1)?;
                    std::thread::sleep(Duration::from_millis(80));
                    let editable = r.and_then(|r| r.node.as_ref()).is_some_and(|n| {
                        n.has(state::EDITABLE)
                            || matches!(
                                n.role.as_str(),
                                "text" | "entry" | "password text" | "spin button"
                            )
                    });
                    if editable && act["append"] != true {
                        self.backend.combo(&self.backend.select_all())?;
                    }
                }
                self.backend.type_text(text)?;
                if act["submit"] == true {
                    std::thread::sleep(Duration::from_millis(50));
                    self.backend.combo(&[0xff0d])?;
                }
                Ok(())
            }
            "key" => {
                let keys = parse_keys(
                    arg.as_str()
                        .context("key needs a key name, such as \"ctrl+s\"")?,
                )?;
                let repeat = act["repeat"].as_u64().unwrap_or(1).clamp(1, 100);
                for _ in 0..repeat {
                    self.backend.combo(&keys)?;
                }
                Ok(())
            }
            "hold" => {
                let keys = parse_keys(arg.as_str().context("hold needs keys")?)?;
                let secs = act["seconds"].as_f64().unwrap_or(1.0).clamp(0.0, 10.0);
                self.hold_while(&keys, || {
                    std::thread::sleep(Duration::from_secs_f64(secs));
                    Ok(())
                })
            }
            "scroll" => {
                let dir = arg.as_str().unwrap_or("down");
                let n = act["amount"].as_i64().unwrap_or(5).clamp(1, 50) as i32;
                let (x, y) = at().unwrap_or_else(|| {
                    view.windows
                        .iter()
                        .find(|w| w.active)
                        .map(|w| w.rect.center())
                        .unwrap_or((w as i32 / 2, h as i32 / 2))
                });
                let (dx, dy) = match dir {
                    "up" => (0, -n),
                    "left" => (-n, 0),
                    "right" => (n, 0),
                    _ => (0, n),
                };
                self.backend.scroll(x, y, dx, dy)
            }
            "wait" => {
                std::thread::sleep(Duration::from_millis(
                    arg.as_u64().unwrap_or(1000).min(60_000),
                ));
                Ok(())
            }
            "waitFor" => {
                let text = arg.as_str().context("waitFor needs text")?;
                let timeout =
                    Duration::from_millis(act["timeout"].as_u64().unwrap_or(10_000).min(120_000));
                let start = Instant::now();
                loop {
                    let v = self.observe(false)?;
                    if self.view_has(&v, text) {
                        return Ok(());
                    }
                    if start.elapsed() > timeout || (hooks.cancelled)() {
                        bail!("\"{text}\" didn't appear within {} s", timeout.as_secs());
                    }
                    std::thread::sleep(Duration::from_millis(300));
                }
            }
            "focus" => {
                self.focus(arg.as_str().context("focus needs a window title")?)?;
                Ok(())
            }
            other => bail!("unknown action `{other}`; see help(\"desktop\")"),
        }
    }

    fn hold_while(&self, keys: &[u32], f: impl FnOnce() -> Result<()>) -> Result<()> {
        match &self.backend {
            #[cfg(target_os = "linux")]
            Backend::X11(d) => d.hold(keys, f),
            _ => {
                // Modifier flags ride on the events themselves on macOS; plain keys are tapped.
                let r = f();
                if !keys.is_empty() {
                    self.backend.combo(keys)?;
                }
                r
            }
        }
    }

    // ---- provider-native computer tools ----

    /// Image scale for provider-native tools: screenshots fit 1280×800, and the model's
    /// coordinates are in screenshot pixels.
    pub fn native_scale(&self) -> f64 {
        let (w, h) = self.size();
        (1280.0 / w as f64).min(800.0 / h as f64).min(1.0)
    }

    pub fn native_size(&self) -> (u32, u32) {
        let (w, h) = self.size();
        let s = self.native_scale();
        ((w as f64 * s).round() as u32, (h as f64 * s).round() as u32)
    }

    /// Runs one provider-native call: an Anthropic computer toolset member (`left_click`,
    /// `screenshot`, …), the earlier `computer` tool (`{action}`), or an OpenAI `computer_call`
    /// (`openai` with `{actions}`). Every action goes through `act`, so the same gate, journal,
    /// lease and loop rules apply. Returns text and, when the tool wants one, a screenshot.
    pub fn native(
        &self,
        tool: &str,
        input: &Value,
        hooks: &Hooks,
    ) -> Result<(String, Option<Vec<u8>>, bool)> {
        let s = self.native_scale();
        let pt = |v: &Value| -> Option<Value> {
            let (x, y) = match v {
                Value::Array(a) if a.len() == 2 => (a[0].as_f64()?, a[1].as_f64()?),
                Value::Object(o) => (o.get("x")?.as_f64()?, o.get("y")?.as_f64()?),
                _ => return None,
            };
            Some(json!([(x / s).round() as i64, (y / s).round() as i64]))
        };
        let shot = |this: &AgentDesktop| -> Result<Vec<u8>> {
            let (w, h) = this.native_size();
            Ok(this.screenshot(None, false, (w, h), hooks)?.0)
        };
        if tool == "openai" {
            let mut texts = Vec::new();
            let mut ok = true;
            for a in input["actions"].as_array().cloned().unwrap_or_default() {
                let act = openai_action(&a, &pt)?;
                if let Some(act) = act {
                    let r = self.act(&[act], &json!({}), hooks)?;
                    if r["ok"] != true {
                        ok = false;
                        texts.push(r["view"].as_str().unwrap_or("").to_string());
                        break;
                    }
                }
            }
            return Ok((texts.join("\n"), Some(shot(self)?), ok));
        }
        let (name, input) = if tool == "computer" {
            (
                input["action"].as_str().unwrap_or("").to_string(),
                input.clone(),
            )
        } else {
            (tool.to_string(), input.clone())
        };
        let coord = input.get("coordinate").and_then(pt);
        let mods = input["text"].as_str().map(String::from);
        let act = match name.as_str() {
            "screenshot" => return Ok((String::new(), Some(shot(self)?), true)),
            "zoom" => {
                let r = input["region"]
                    .as_array()
                    .context("zoom needs region [x0, y0, x1, y1]")?;
                let n = |i: usize| r.get(i).and_then(|v| v.as_f64()).unwrap_or(0.0) / s;
                let rect = Rect::new(
                    n(0) as i32,
                    n(1) as i32,
                    (n(2) - n(0)) as i32,
                    (n(3) - n(1)) as i32,
                );
                let (img, ..) = self.screenshot(Some(rect), false, (1280, 800), hooks)?;
                return Ok((String::new(), Some(img), true));
            }
            "cursor_position" => {
                let (x, y) = self.backend.pointer();
                return Ok((
                    format!("X={},Y={}", (x as f64 * s).round(), (y as f64 * s).round()),
                    None,
                    true,
                ));
            }
            "left_click" | "right_click" | "middle_click" | "double_click" | "triple_click" => {
                let verb = match name.as_str() {
                    "right_click" => "rightclick",
                    "middle_click" => "middleclick",
                    "double_click" => "dblclick",
                    "triple_click" => "tripleclick",
                    _ => "click",
                };
                let at = coord.clone().unwrap_or_else(|| {
                    let (x, y) = self.backend.pointer();
                    json!([x, y])
                });
                json!({ verb: at, "modifiers": mods.unwrap_or_default() })
            }
            "mouse_move" => json!({ "hover": coord.context("mouse_move needs a coordinate")? }),
            "left_click_drag" => {
                let from = input
                    .get("start_coordinate")
                    .and_then(pt)
                    .unwrap_or_else(|| {
                        let (x, y) = self.backend.pointer();
                        json!([x, y])
                    });
                json!({ "drag": from, "to": coord.context("left_click_drag needs a coordinate")? })
            }
            "left_mouse_down" => json!({ "mouse": "down" }),
            "left_mouse_up" => json!({ "mouse": "up" }),
            "scroll" => {
                let mut a = json!({
                    "scroll": input["scroll_direction"].as_str().unwrap_or("down"),
                    "amount": input["scroll_amount"].as_i64().unwrap_or(3),
                });
                if let Some(c) = coord {
                    a["at"] = c;
                }
                a
            }
            "type" => json!({ "type": input["text"].as_str().unwrap_or("") }),
            "key" => {
                json!({ "key": input["text"].as_str().unwrap_or(""), "repeat": input["repeat"].as_u64().unwrap_or(1) })
            }
            "hold_key" => {
                json!({ "hold": input["text"].as_str().unwrap_or(""), "seconds": input["duration"].as_f64().unwrap_or(1.0) })
            }
            "wait" => {
                json!({ "wait": (input["duration"].as_f64().unwrap_or(1.0) * 1000.0) as u64 })
            }
            other => bail!("this computer can't do `{other}`"),
        };
        let r = self.act(&[act], &json!({}), hooks)?;
        let ok = r["ok"] == true;
        let text = if ok {
            let v = r["view"].as_str().unwrap_or("");
            // Anthropic's toolset only needs "OK"; the change summary helps at no image cost.
            let first = v.lines().next().unwrap_or("").replace("✓ 1 action · ", "");
            format!("OK. {first}")
        } else {
            r["view"].as_str().unwrap_or("failed").to_string()
        };
        Ok((text, None, ok))
    }

    // ---- leases (Take Over / Hand Back) ----

    pub fn lease(&self) -> Lease {
        self.lease.lock().unwrap().clone()
    }

    fn broadcast(&self, lease: &Lease) {
        self.journal.ephemeral(
            "",
            "display.lease",
            json!({ "profile_key": self.agent, "lease": lease.view() }),
        );
    }

    /// A viewer takes control. The agent's tools wait until it is handed back.
    pub fn acquire(self: &Arc<Self>, viewer: &str, reason: &str) -> Value {
        let mut l = self.lease.lock().unwrap();
        if l.human.as_deref() == Some(viewer) {
            return l.view();
        }
        l.human = Some(viewer.to_string());
        l.epoch += 1;
        l.since = crate::journal::now();
        l.reason = reason.chars().take(200).collect();
        let snapshot = l.clone();
        drop(l);
        self.lease_cv.notify_all();
        self.touch(None);
        {
            let mut rec = self.recorder.lock().unwrap();
            rec.finish();
        }
        self.refresh_recorder_tree();
        self.broadcast(&snapshot);
        snapshot.view()
    }

    /// Hands control back to the agent. Only the holder may, unless `force`.
    pub fn release(&self, viewer: Option<&str>, force: bool) -> Result<Value> {
        let mut l = self.lease.lock().unwrap();
        let Some(holder) = l.human.clone() else {
            return Ok(l.view());
        };
        if !force && viewer != Some(holder.as_str()) {
            bail!("another viewer has control of this screen");
        }
        l.human = None;
        l.epoch += 1;
        l.since = crate::journal::now();
        l.reason.clear();
        let snapshot = l.clone();
        drop(l);
        let steps = self.recorder.lock().unwrap().finish();
        if let Some(session) = self.session.lock().unwrap().clone() {
            for s in &steps {
                let mut d = s.clone();
                d["phase"] = json!("done");
                d["ok"] = json!(true);
                let _ = self.journal.append(&session, "desktop.step", d);
            }
        }
        *self.last_takeover.lock().unwrap() = steps;
        self.lease_cv.notify_all();
        self.broadcast(&snapshot);
        Ok(snapshot.view())
    }

    /// Whether this viewer may send input right now.
    pub fn may_input(&self, viewer: &str) -> bool {
        self.lease.lock().unwrap().human.as_deref() == Some(viewer)
    }

    /// What the last person in control did, in plain English.
    pub fn takeover_summary(&self) -> Vec<String> {
        summarize(&self.last_takeover.lock().unwrap())
    }

    pub fn takeover_steps(&self) -> Vec<Value> {
        self.last_takeover.lock().unwrap().clone()
    }

    /// Records a viewer's input while they hold control.
    pub fn on_human_input(self: &Arc<Self>, inputs: &[Input]) {
        let mut refresh = false;
        {
            let mut rec = self.recorder.lock().unwrap();
            for i in inputs {
                refresh |= rec.feed(i);
            }
        }
        if refresh {
            self.refresh_recorder_tree();
        }
    }

    /// Re-reads element names for the recorder (no field values), off the caller's thread.
    fn refresh_recorder_tree(self: &Arc<Self>) {
        let me = self.clone();
        let handle = tokio::runtime::Handle::try_current().ok();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(250));
            let mut tree = match handle {
                Some(h) => {
                    let _guard = h.enter();
                    me.tree()
                }
                None => me.tree(),
            };
            for n in &mut tree {
                n.value = None;
            }
            me.recorder.lock().unwrap().tree = tree;
        });
    }
}

#[cfg(target_os = "linux")]
impl crate::x11::Display {
    /// Holds keys down while `f` runs (modifiers around a click, or hold_key).
    pub fn hold(&self, keys: &[u32], f: impl FnOnce() -> Result<()>) -> Result<()> {
        self.keys_down(keys, true)?;
        let r = f();
        self.keys_down(keys, false)?;
        r
    }
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

fn clip(s: &str, n: usize) -> String {
    let t: String = s.chars().take(n).collect();
    if s.chars().count() > n {
        format!("{t}…")
    } else {
        t
    }
}

fn window_at(windows: &[Win], x: i32, y: i32) -> String {
    windows
        .iter()
        .rev()
        .find(|w| w.rect.contains(x, y))
        .map(|w| w.name.clone())
        .unwrap_or_default()
}

fn node_count(nodes: &[Node], window: usize) -> usize {
    1 + nodes[window + 1..]
        .iter()
        .take_while(|n| n.parent.is_some())
        .count()
}

fn screen_key_of(view: &View) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    if view
        .lines
        .iter()
        .any(|l| l.starts_with('[') || l.starts_with("text:"))
    {
        view.lines.hash(&mut h);
    } else {
        view.frame.fingerprint().hash(&mut h);
    }
    h.finish()
}

fn screen_key(view: &View) -> u64 {
    screen_key_of(view)
}

/// Labels for unnamed fields: the label just before them in the same container.
fn derived_labels(nodes: &[Node]) -> HashMap<usize, String> {
    let mut out = HashMap::new();
    let mut last: Option<(Option<usize>, String)> = None;
    for (i, n) in nodes.iter().enumerate() {
        if n.role == "label" && !n.name.trim().is_empty() {
            last = Some((n.parent, n.name.trim().trim_end_matches(':').to_string()));
        } else if n.name.is_empty()
            && INTERACTIVE.contains(&n.role.as_str())
            && let Some((p, l)) = &last
            && *p == n.parent
        {
            out.insert(i, l.clone());
            last = None;
        }
    }
    out
}

fn label_of(nodes: &[Node], n: &Node) -> String {
    let idx = nodes
        .iter()
        .position(|x| x.bus == n.bus && x.path == n.path);
    idx.and_then(|i| derived_labels(nodes).remove(&i))
        .unwrap_or_default()
}

/// Renders one window's elements as lines, assigning refs.
fn render_window(nodes: &[Node], window: usize, st: &mut State, lines: &mut Vec<String>) {
    let end = window + node_count(nodes, window);
    let labels = derived_labels(nodes);
    let mut siblings: HashMap<(Option<usize>, &str), usize> = HashMap::new();
    let mut hidden: Vec<((Option<usize>, String), usize)> = Vec::new();
    let mut last_text = String::new();
    for (i, n) in nodes.iter().enumerate().take(end).skip(window + 1) {
        let role = n.role.as_str();
        let interactive = INTERACTIVE.contains(&role)
            && !(role == "text" && !n.has(state::FOCUSABLE) && !n.has(state::EDITABLE));
        let label = if n.name.trim().is_empty() {
            labels.get(&i).cloned().unwrap_or_default()
        } else {
            n.name.trim().to_string()
        };
        if interactive {
            let count = siblings.entry((n.parent, role)).or_default();
            *count += 1;
            if *count > 12 {
                match hidden
                    .iter_mut()
                    .find(|((p, r), _)| *p == n.parent && r == role)
                {
                    Some((_, c)) => *c += 1,
                    None => hidden.push(((n.parent, role.to_string()), 1)),
                }
                continue;
            }
            let id = match st.refs.get(&n.key()) {
                Some(id) => *id,
                None => {
                    let id = st.next_ref;
                    st.next_ref += 1;
                    st.refs.insert(n.key(), id);
                    id
                }
            };
            st.elems.insert(
                id,
                Elem {
                    bus: n.bus.clone(),
                    path: n.path.clone(),
                    role: n.role.clone(),
                    label: label.clone(),
                    window: n.window.clone(),
                },
            );
            let mut line = format!("[d{id}] {role}");
            if !label.is_empty() {
                line.push_str(&format!(" \"{}\"", clip(&label, 80)));
            }
            for (bit, word) in [
                (state::FOCUSED, "focused"),
                (state::CHECKED, "checked"),
                (state::PRESSED, "pressed"),
                (state::SELECTED, "selected"),
                (state::EXPANDED, "expanded"),
            ] {
                if n.has(bit) {
                    line.push(' ');
                    line.push_str(word);
                }
            }
            if !(n.has(state::SENSITIVE) || n.has(state::ENABLED)) {
                line.push_str(" disabled");
            }
            if let Some(v) = &n.value
                && !v.is_empty()
                && v != &label
            {
                // A terminal's newest output is at the end; blank lines say nothing.
                let v: Vec<&str> = v
                    .lines()
                    .map(str::trim_end)
                    .filter(|l| !l.is_empty())
                    .collect();
                let shown = if role == "terminal" {
                    let tail = v[v.len().saturating_sub(6)..].join("⏎");
                    let n = tail.chars().count();
                    if n > 240 {
                        format!("…{}", tail.chars().skip(n - 240).collect::<String>())
                    } else {
                        tail
                    }
                } else {
                    clip(&v.join("⏎"), 80)
                };
                line.push_str(&format!(" = \"{shown}\""));
            }
            lines.push(line);
        } else if TEXTUAL.contains(&role)
            || (role == "text" && n.value.as_deref().is_some_and(|v| !v.is_empty()))
        {
            let text = if role == "text" {
                n.value.clone().unwrap_or_default()
            } else {
                label.clone()
            };
            let text = text.trim();
            if text.is_empty() || text == last_text {
                continue;
            }
            last_text = text.to_string();
            let prefix = match role {
                "heading" => "# ",
                "alert" | "notification" | "info bar" => "! ",
                _ => "text: ",
            };
            lines.push(format!("{prefix}{}", clip(&text.replace('\n', " "), 120)));
        } else if matches!(
            role,
            "dialog" | "alert" | "page tab list" | "menu bar" | "tool bar"
        ) && !label.is_empty()
        {
            lines.push(format!("— {role} \"{}\"", clip(&label, 60)));
        }
    }
    for ((_, role), n) in hidden {
        lines.push(format!("… {n} more {role} items"));
    }
}

/// Splits an action object into (verb, target, argument).
fn parse_action(a: &Value) -> Result<(String, Option<Value>, Value)> {
    let o = a
        .as_object()
        .context("each action is an object, such as {click: \"d12\"}")?;
    for verb in [
        "click",
        "dblclick",
        "tripleclick",
        "rightclick",
        "middleclick",
        "hover",
    ] {
        if let Some(t) = o.get(verb) {
            return Ok((verb.into(), Some(t.clone()), Value::Null));
        }
    }
    if let Some(t) = o.get("clickAt") {
        return Ok(("click".into(), Some(t.clone()), Value::Null));
    }
    if let Some(t) = o.get("drag") {
        return Ok(("drag".into(), Some(t.clone()), Value::Null));
    }
    if let Some(t) = o.get("type") {
        return Ok(match t {
            Value::Array(p) if p.len() >= 2 => (
                "type".into(),
                Some(p[0].clone()).filter(|x| !x.is_null()),
                p[1].clone(),
            ),
            Value::String(_) => ("type".into(), o.get("into").cloned(), t.clone()),
            _ => bail!("type takes text, or [target, text]"),
        });
    }
    for verb in ["key", "press"] {
        if let Some(k) = o.get(verb) {
            return Ok(("key".into(), None, k.clone()));
        }
    }
    if let Some(d) = o.get("scroll") {
        let target = o.get("at").cloned();
        return Ok(("scroll".into(), target, d.clone()));
    }
    for verb in ["wait", "waitFor", "focus", "mouse", "hold"] {
        if let Some(v) = o.get(verb) {
            return Ok((verb.into(), None, v.clone()));
        }
    }
    bail!("unknown action {a}; see help(\"desktop\")")
}

fn record_action(verb: &str, r: Option<&Resolved>, arg: &Value, act: &Value) -> Value {
    let target = r.map(|r| r.describe()).unwrap_or(Value::Null);
    let mut a = match verb {
        "type" => json!({ "type": [target, arg] }),
        "key" | "scroll" | "wait" | "waitFor" | "focus" | "mouse" | "hold" => json!({ verb: arg }),
        "drag" => json!({ "drag": target, "to": act["to"] }),
        v => json!({ v: target }),
    };
    for k in [
        "submit",
        "append",
        "amount",
        "repeat",
        "modifiers",
        "seconds",
    ] {
        if let Some(v) = act.get(k) {
            a[k] = v.clone();
        }
    }
    if verb == "scroll" && !target.is_null() {
        a["at"] = target;
    }
    a
}

/// One OpenAI computer action as a desktop action (`None` for screenshot: taken anyway).
fn openai_action(a: &Value, pt: &dyn Fn(&Value) -> Option<Value>) -> Result<Option<Value>> {
    let at = || pt(&json!({"x": a["x"], "y": a["y"]}));
    let mods = a["keys"]
        .as_array()
        .map(|k| {
            k.iter()
                .filter_map(|x| x.as_str())
                .collect::<Vec<_>>()
                .join("+")
        })
        .unwrap_or_default();
    Ok(Some(match a["type"].as_str().unwrap_or("") {
        "click" => {
            let verb = match a["button"].as_str().unwrap_or("left") {
                "right" => "rightclick",
                "wheel" | "middle" => "middleclick",
                "back" | "forward" => {
                    bail!("this computer has no back/forward mouse buttons; use the keyboard")
                }
                _ => "click",
            };
            json!({ verb: at().context("click needs x, y")?, "modifiers": mods })
        }
        "double_click" => {
            json!({ "dblclick": at().context("double_click needs x, y")?, "modifiers": mods })
        }
        "move" => json!({ "hover": at().context("move needs x, y")? }),
        "scroll" => {
            let (sx, sy) = (
                a["scroll_x"].as_f64().unwrap_or(0.0),
                a["scroll_y"].as_f64().unwrap_or(0.0),
            );
            let (dir, amount) = if sy.abs() >= sx.abs() {
                (if sy < 0.0 { "up" } else { "down" }, sy.abs())
            } else {
                (if sx < 0.0 { "left" } else { "right" }, sx.abs())
            };
            // OpenAI scroll amounts are pixels; one wheel step is about 50.
            json!({ "scroll": dir, "amount": ((amount / 50.0).round() as i64).max(1), "at": at() })
        }
        "type" => json!({ "type": a["text"].as_str().unwrap_or("") }),
        "keypress" => json!({ "key": mods }),
        "drag" => {
            let path = a["path"].as_array().context("drag needs a path")?;
            let first = path.first().and_then(pt).context("drag path is empty")?;
            let last = path.last().and_then(pt).context("drag path is empty")?;
            json!({ "drag": first, "to": last })
        }
        "wait" => json!({ "wait": 1000 }),
        "screenshot" => return Ok(None),
        other => bail!("unknown computer action `{other}`"),
    }))
}

// ---------------- the manager ----------------

struct Ticket {
    agent: String,
    viewer: String,
    expires: Instant,
}

pub struct Desktops {
    pub home: PathBuf,
    pub config: DesktopConfig,
    journal: Arc<Journal>,
    agents: Mutex<HashMap<String, Arc<AgentDesktop>>>,
    starting: Mutex<()>,
    tickets: Mutex<HashMap<String, Ticket>>,
}

/// Whether this computer can run desktop use, and what's missing.
pub fn support() -> Value {
    #[cfg(target_os = "linux")]
    {
        let (required, recommended) = crate::x11::missing();
        let mut missing: Vec<&str> = required.clone();
        missing.extend(recommended.iter());
        json!({
            "supported": true,
            "installed": required.is_empty(),
            "missing": missing,
            "blocker": if required.is_empty() { Value::Null } else { json!(format!("Install the virtual desktop: {}", crate::x11::install_hint())) },
            "backend": "xvnc",
            "live": true,
        })
    }
    #[cfg(target_os = "macos")]
    {
        json!({
            "supported": true,
            "installed": true,
            "missing": [],
            "blocker": crate::macos::blocker(),
            "backend": "macos",
            "live": false,
        })
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    json!({ "supported": false, "installed": false, "missing": [], "blocker": "Desktop use works on Linux and macOS.", "backend": null, "live": false })
}

impl Desktops {
    pub fn new(home: &Path, config: DesktopConfig, journal: Arc<Journal>) -> Arc<Desktops> {
        Arc::new(Desktops {
            home: home.to_path_buf(),
            config,
            journal,
            agents: Mutex::new(HashMap::new()),
            starting: Mutex::new(()),
            tickets: Mutex::new(HashMap::new()),
        })
    }

    pub fn dir(&self, agent: &str) -> PathBuf {
        let safe: String = agent
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        self.home.join("desktop").join(safe)
    }

    /// The agent's desktop if it is running.
    pub fn existing(&self, agent: &str) -> Option<Arc<AgentDesktop>> {
        let map = self.agents.lock().unwrap();
        map.get(agent).filter(|d| d.alive()).cloned()
    }

    /// The agent's desktop, started if needed (blocking: call from a blocking thread).
    pub fn get(&self, agent: &str) -> Result<Arc<AgentDesktop>> {
        if let Some(d) = self.existing(agent) {
            return Ok(d);
        }
        let _starting = self.starting.lock().unwrap();
        if let Some(d) = self.existing(agent) {
            return Ok(d);
        }
        if let Some(old) = self.agents.lock().unwrap().remove(agent) {
            old.stop();
        }
        let dir = self.dir(agent);
        std::fs::create_dir_all(&dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(
                dir.parent().unwrap_or(&dir),
                std::fs::Permissions::from_mode(0o700),
            );
        }
        let backend = self.start_backend(agent, &dir)?;
        let d = Arc::new(AgentDesktop::new(
            agent,
            dir,
            backend,
            self.journal.clone(),
            self.config.ocr,
        ));
        self.agents
            .lock()
            .unwrap()
            .insert(agent.to_string(), d.clone());
        self.journal.ephemeral(
            "",
            "display.status",
            json!({ "profile_key": agent, "running": true }),
        );
        Ok(d)
    }

    #[allow(unused_variables)]
    fn start_backend(&self, agent: &str, dir: &Path) -> Result<Backend> {
        #[cfg(target_os = "linux")]
        {
            let (w, h) = parse_size(&self.config.size);
            quiet_toolkits(&dir.join("home"));
            let d = crate::x11::Display::start(dir, agent, w, h)?;
            Ok(Backend::X11(d))
        }
        #[cfg(target_os = "macos")]
        {
            if let Some(why) = crate::macos::blocker() {
                bail!("{why}");
            }
            Ok(Backend::Mac(crate::macos::Screen::open()?))
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        bail!("desktop use works on Linux and macOS")
    }

    /// Stops an agent's desktop. Refused while a person holds it, unless `force`.
    pub fn stop(&self, agent: &str, force: bool) -> Result<bool> {
        let d = self.agents.lock().unwrap().get(agent).cloned();
        let Some(d) = d else { return Ok(false) };
        if !force && d.lease().human.is_some() {
            bail!("a person has control of this screen; hand it back first (or force)");
        }
        self.agents.lock().unwrap().remove(agent);
        d.stop();
        self.journal.ephemeral(
            "",
            "display.status",
            json!({ "profile_key": agent, "running": false }),
        );
        Ok(true)
    }

    /// Bridge's `display.status` shape.
    pub fn status(&self, agent: &str) -> Value {
        let mut s = support();
        let d = self.existing(agent);
        s["running"] = json!(d.is_some());
        s["profile_key"] = json!(agent);
        s["lease"] = d
            .as_ref()
            .map(|d| d.lease().view())
            .unwrap_or_else(|| Lease::default().view());
        if let Some(d) = &d {
            let (w, h) = d.size();
            s["size"] = json!([w, h]);
            s["viewers"] = json!(d.viewers.load(Ordering::SeqCst));
        }
        if s["live"] == false && s["blocker"].is_null() {
            s["supported"] = json!(false);
            s["blocker"] = json!(
                "On macOS the agent works on your own screen, so there's nothing separate to watch: its steps show screenshots in the chat."
            );
        }
        s
    }

    pub fn list(&self) -> Vec<Value> {
        self.agents
            .lock()
            .unwrap()
            .values()
            .map(|d| {
                let (w, h) = d.size();
                json!({ "agent": d.agent, "size": [w, h], "alive": d.alive(), "lease": d.lease().view(), "viewers": d.viewers.load(Ordering::SeqCst) })
            })
            .collect()
    }

    /// The screenshot size provider-native tools see for this agent's screen.
    pub fn native_size(&self, agent: &str) -> (u32, u32) {
        if let Some(d) = self.existing(agent) {
            return d.native_size();
        }
        #[cfg(target_os = "macos")]
        let (w, h) = crate::macos::Screen::open()
            .map(|s| (s.w, s.h))
            .unwrap_or((1280, 800));
        #[cfg(not(target_os = "macos"))]
        let (w, h) = parse_size(&self.config.size);
        let s = (1280.0 / w as f64).min(800.0 / h as f64).min(1.0);
        ((w as f64 * s).round() as u32, (h as f64 * s).round() as u32)
    }

    /// A single-use, 30-second ticket for one viewer to open the screen stream.
    pub fn mint_ticket(&self, agent: &str, viewer: &str) -> String {
        let t = format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        let mut tickets = self.tickets.lock().unwrap();
        tickets.retain(|_, v| v.expires > Instant::now());
        tickets.insert(
            t.clone(),
            Ticket {
                agent: agent.to_string(),
                viewer: viewer.to_string(),
                expires: Instant::now() + Duration::from_secs(30),
            },
        );
        t
    }

    /// Redeems a ticket (once): (agent, viewer).
    pub fn redeem(&self, ticket: &str) -> Option<(String, String)> {
        let t = self.tickets.lock().unwrap().remove(ticket)?;
        (t.expires > Instant::now()).then_some((t.agent, t.viewer))
    }

    /// Stops desktops nobody has used for a while (never while a person holds or watches one).
    pub fn spawn_reaper(self: &Arc<Self>) {
        if self.config.idle_minutes == 0 {
            return;
        }
        let me = self.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(60)).await;
                let idle_ms = me.config.idle_minutes as i64 * 60_000;
                let stale: Vec<String> = me
                    .agents
                    .lock()
                    .unwrap()
                    .iter()
                    .filter(|(_, d)| {
                        d.lease().human.is_none()
                            && d.viewers.load(Ordering::SeqCst) == 0
                            && crate::journal::now() - d.last_used.load(Ordering::SeqCst) > idle_ms
                    })
                    .map(|(a, _)| a.clone())
                    .collect();
                for a in stale {
                    let m = me.clone();
                    let _ = tokio::task::spawn_blocking(move || m.stop(&a, false)).await;
                }
            }
        });
    }
}

/// Turns off caret blinking and animations for GTK apps, so "the screen stopped changing" is
/// meaningful and screenshots are stable.
#[cfg(target_os = "linux")]
fn quiet_toolkits(home: &Path) {
    for v in ["gtk-3.0", "gtk-4.0"] {
        let dir = home.join(".config").join(v);
        let file = dir.join("settings.ini");
        if !file.exists() {
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::fs::write(
                &file,
                "[Settings]\ngtk-cursor-blink=false\ngtk-enable-animations=false\n",
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_parse_like_people_write_them() {
        assert_eq!(parse_keys("ctrl+s").unwrap(), vec![0xffe3, 's' as u32]);
        assert_eq!(
            parse_keys("Control+Shift+S").unwrap(),
            vec![0xffe3, 0xffe1, 's' as u32]
        );
        assert_eq!(parse_keys("Return").unwrap(), vec![0xff0d]);
        assert_eq!(parse_keys("ENTER").unwrap(), vec![0xff0d]);
        assert_eq!(parse_keys("F5").unwrap(), vec![0xffc2]);
        assert_eq!(parse_keys("cmd+c").unwrap(), vec![0xffeb, 'c' as u32]);
        assert_eq!(parse_keys("+").unwrap(), vec!['+' as u32]);
        assert!(parse_keys("ctrl+banana").is_err());
        assert_eq!(keysym_for_char('é'), 0xe9);
        assert_eq!(keysym_for_char('€'), 0x0100_20ac);
        assert_eq!(key_name(0xff0d), "Enter");
    }

    #[test]
    fn risky_labels_and_gate_targets() {
        assert!(risky("Send"));
        assert!(risky("Delete account"));
        assert!(risky("Place order"));
        assert!(!risky("Sign in"));
        assert!(!risky("Save"));
        assert!(risky_target("desktop Mail: click \"Send\""));
        assert!(!risky_target("desktop Mail: click \"Inbox\""));
        assert!(!risky_target("desktop Mail: type into \"Send to\""));
    }

    #[test]
    fn takeover_recording_keeps_typed_text_out() {
        let mut r = Recorder {
            tree: vec![
                Node {
                    role: "password text".into(),
                    name: "Password".into(),
                    window: "Bank".into(),
                    rect: Some(Rect::new(10, 10, 100, 20)),
                    ..Default::default()
                },
                Node {
                    role: "button".into(),
                    name: "Sign in".into(),
                    window: "Bank".into(),
                    rect: Some(Rect::new(10, 40, 100, 20)),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let click = |r: &mut Recorder, x, y| {
            r.feed(&Input::Pointer { mask: 1, x, y });
            r.feed(&Input::Pointer { mask: 0, x, y });
        };
        click(&mut r, 20, 15);
        for c in "hunter2".chars() {
            r.feed(&Input::Key {
                down: true,
                keysym: c as u32,
            });
            r.feed(&Input::Key {
                down: false,
                keysym: c as u32,
            });
        }
        r.feed(&Input::Key {
            down: true,
            keysym: 0xffe3,
        });
        r.feed(&Input::Key {
            down: true,
            keysym: 'a' as u32,
        });
        r.feed(&Input::Key {
            down: false,
            keysym: 0xffe3,
        });
        click(&mut r, 20, 45);
        r.feed(&Input::Pointer {
            mask: 16,
            x: 50,
            y: 50,
        });
        r.feed(&Input::Pointer {
            mask: 0,
            x: 50,
            y: 50,
        });
        let steps = r.finish();
        let text = serde_json::to_string(&steps).unwrap();
        assert!(!text.contains("hunter2"), "{text}");
        let summary = summarize(&steps);
        assert_eq!(summary[0], "clicked \"Password\" (password text in Bank)");
        assert_eq!(
            summary[1],
            "typed 7 characters into \"Password\" (password text in Bank), not recorded"
        );
        assert_eq!(summary[2], "pressed ctrl+a");
        assert_eq!(summary[3], "clicked \"Sign in\" (button in Bank)");
        assert_eq!(summary[4], "scrolled down 1");
        assert_eq!(steps[1]["param"], "text2");
    }

    #[test]
    fn native_actions_map_onto_desktop_actions() {
        let pt = |v: &Value| -> Option<Value> {
            Some(json!([
                v["x"].as_f64()? as i64 * 2,
                v["y"].as_f64()? as i64 * 2
            ]))
        };
        let a = openai_action(
            &json!({"type": "click", "button": "right", "x": 5, "y": 6}),
            &pt,
        )
        .unwrap()
        .unwrap();
        assert_eq!(a["rightclick"], json!([10, 12]));
        let s = openai_action(
            &json!({"type": "scroll", "x": 1, "y": 1, "scroll_x": 0, "scroll_y": -300}),
            &pt,
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            (s["scroll"].as_str(), s["amount"].as_i64()),
            (Some("up"), Some(6))
        );
        let k = openai_action(&json!({"type": "keypress", "keys": ["CTRL", "A"]}), &pt)
            .unwrap()
            .unwrap();
        assert_eq!(
            parse_keys(k["key"].as_str().unwrap()).unwrap(),
            vec![0xffe3, 'a' as u32]
        );
        assert!(
            openai_action(&json!({"type": "screenshot"}), &pt)
                .unwrap()
                .is_none()
        );
        assert_eq!(parse_size("1024x768"), (1024, 768));
        assert_eq!(parse_size("junk"), (1280, 800));
    }
}
