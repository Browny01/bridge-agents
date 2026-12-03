//! The apps installed on this computer, so agents open real ones instead of guessing command
//! names: "Terminal" becomes whichever terminal is installed, and a command that doesn't exist
//! fails at once with the apps that do.

use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct App {
    /// The name people see, such as "Firefox".
    pub name: String,
    /// What it is for: "terminal", "browser", "files" or "editor", when it is one of those.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<&'static str>,
    /// The command that opens it.
    pub command: String,
    #[serde(skip)]
    bin: String,
    #[serde(skip)]
    id: String,
}

/// Kinds of app people ask for by what they do, the words they use for them, and the
/// programs to prefer (ones that work on an X11 desktop and expose accessibility first).
const KINDS: [(&str, &str, &[&str], &[&str]); 4] = [
    (
        "terminal",
        "TerminalEmulator",
        &[
            "terminal",
            "terminal emulator",
            "console",
            "shell",
            "command line",
            "x terminal emulator",
            "gnome terminal",
            "konsole",
            "xdg terminal exec",
        ],
        &[
            "xfce4-terminal",
            "gnome-terminal",
            "konsole",
            "mate-terminal",
            "lxterminal",
            "xterm",
            "kitty",
            "alacritty",
            "ghostty",
            "wezterm",
        ],
    ),
    (
        "browser",
        "WebBrowser",
        &[
            "browser",
            "web browser",
            "internet",
            "x www browser",
            "sensible browser",
        ],
        &["firefox", "chromium", "google-chrome-stable", "brave"],
    ),
    (
        "files",
        "FileManager",
        &[
            "files",
            "file manager",
            "file browser",
            "explorer",
            "finder",
            "nautilus",
            "x file manager",
        ],
        &["thunar", "nautilus", "nemo", "pcmanfm", "dolphin", "caja"],
    ),
    (
        "editor",
        "TextEditor",
        &[
            "text editor",
            "editor",
            "notepad",
            "gedit",
            "gnome text editor",
        ],
        &[
            "mousepad",
            "gnome-text-editor",
            "gedit",
            "kate",
            "xed",
            "pluma",
        ],
    ),
];

/// Programs that only work inside the user's own Wayland session, never on the agent's desktop.
const SESSION_ONLY: [&str; 9] = [
    "foot",
    "footclient",
    "hyprctl",
    "uwsm",
    "uwsm-app",
    "swaymsg",
    "wofi",
    "walker",
    "xdg-terminal-exec",
];

fn on_path(bin: &str) -> Option<PathBuf> {
    if bin.contains('/') {
        let p = PathBuf::from(bin);
        return p.is_file().then_some(p);
    }
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|d| d.join(bin))
        .find(|p| p.is_file())
}

fn usable(bin: &str) -> bool {
    !SESSION_ONLY.contains(&bin)
        && !bin.starts_with("omarchy-")
        && Path::new(bin)
            .file_name()
            .is_some_and(|n| !SESSION_ONLY.contains(&n.to_string_lossy().as_ref()))
}

/// Folders with `.desktop` files: the user's own first, then the system's.
fn entry_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![];
    if let Some(d) = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
    {
        dirs.push(d.join("applications"));
    }
    let system = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    for d in system.split(':').filter(|d| !d.is_empty()) {
        let p = PathBuf::from(d).join("applications");
        if !dirs.contains(&p) {
            dirs.push(p);
        }
    }
    for d in [
        "/usr/share/applications",
        "/var/lib/flatpak/exports/share/applications",
    ] {
        let p = PathBuf::from(d);
        if !dirs.contains(&p) {
            dirs.push(p);
        }
    }
    dirs
}

/// The command in an `Exec=` line without its field codes (%f, %U, …).
fn clean_exec(exec: &str) -> String {
    let mut out = Vec::new();
    for word in exec.split_whitespace() {
        if word.len() == 2 && word.starts_with('%') {
            continue;
        }
        out.push(word.replace("%%", "%"));
    }
    out.join(" ")
}

fn first_word(cmd: &str) -> String {
    cmd.split_whitespace()
        .find(|w| !w.contains('=') && *w != "env")
        .unwrap_or("")
        .trim_matches(|c| c == '"' || c == '\'')
        .to_string()
}

/// Reads one `.desktop` file into an app, if it is one people can open.
pub fn parse_entry(id: &str, text: &str) -> Option<App> {
    let mut in_entry = false;
    let (mut name, mut exec, mut try_exec, mut cats) = (None, None, None, String::new());
    let mut app = true;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        match k.trim() {
            "Name" => name = Some(v.trim().to_string()),
            "Exec" => exec = Some(v.trim().to_string()),
            "TryExec" => try_exec = Some(v.trim().to_string()),
            "Categories" => cats = v.trim().to_string(),
            "Type" => app &= v.trim() == "Application",
            "NoDisplay" | "Hidden" | "Terminal" => app &= v.trim() != "true",
            "OnlyShowIn" => app = false,
            _ => {}
        }
    }
    let (name, exec) = (name?, clean_exec(&exec?));
    let bin = first_word(&exec);
    if !app || bin.is_empty() || !usable(&bin) {
        return None;
    }
    if let Some(t) = try_exec
        && on_path(&t).is_none()
    {
        return None;
    }
    on_path(&bin)?;
    let categories: Vec<&str> = cats.split(';').collect();
    let kind = KINDS
        .iter()
        .find(|(_, cat, _, _)| categories.contains(cat))
        .map(|(k, ..)| *k);
    Some(App {
        name,
        kind,
        command: exec,
        bin: Path::new(&bin)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or(bin),
        id: id.trim_end_matches(".desktop").to_lowercase(),
    })
}

fn scan() -> Vec<App> {
    let mut apps: Vec<App> = vec![];
    for dir in entry_dirs() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut files: Vec<_> = rd.flatten().map(|e| e.path()).collect();
        files.sort();
        for path in files {
            let Some(id) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
                continue;
            };
            if !id.ends_with(".desktop") {
                continue;
            }
            // An entry in an earlier folder hides the same one later (as the spec says).
            if apps
                .iter()
                .any(|a| a.id == id.trim_end_matches(".desktop").to_lowercase())
            {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            if let Some(app) = parse_entry(&id, &text)
                && !apps
                    .iter()
                    .any(|a| a.bin == app.bin && a.command == app.command)
            {
                apps.push(app);
            }
        }
    }
    #[cfg(target_os = "macos")]
    for dir in ["/Applications", "/System/Applications"] {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if let Some(name) = n.strip_suffix(".app") {
                apps.push(App {
                    name: name.into(),
                    kind: None,
                    command: name.into(),
                    bin: name.to_lowercase(),
                    id: name.to_lowercase(),
                });
            }
        }
    }
    sort(&mut apps);
    apps
}

/// Common kinds first (in the order of `KINDS`, preferred programs first), then by name.
fn sort(apps: &mut [App]) {
    let rank = |a: &App| -> (usize, usize, String) {
        match KINDS.iter().position(|(k, ..)| Some(*k) == a.kind) {
            Some(i) => (
                i,
                KINDS[i].3.iter().position(|b| *b == a.bin).unwrap_or(99),
                a.name.to_lowercase(),
            ),
            None => (KINDS.len(), 0, a.name.to_lowercase()),
        }
    };
    apps.sort_by_key(rank);
}

static CACHE: Mutex<Option<(Instant, Vec<App>)>> = Mutex::new(None);

/// Installed apps (rescanned at most once a minute).
pub fn installed() -> Vec<App> {
    let mut cache = CACHE.lock().unwrap();
    if let Some((at, apps)) = &*cache
        && at.elapsed() < Duration::from_secs(60)
    {
        return apps.clone();
    }
    let apps = scan();
    *cache = Some((Instant::now(), apps.clone()));
    apps
}

fn words(s: &str) -> String {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// What to run for `cmd`: the command itself when its program exists, or the installed app it
/// names ("Terminal", "Firefox", "gnome-terminal" when only another terminal is installed).
pub enum Launch {
    Command(String),
    App(App),
    Missing(String),
}

const SHELL_WORDS: [&str; 7] = ["cd", "exec", "nohup", "setsid", "sh", "bash", "env"];

pub fn resolve(cmd: &str, apps: &[App]) -> Launch {
    let cmd = cmd.trim();
    let bin = first_word(cmd);
    if bin.is_empty() || SHELL_WORDS.contains(&bin.as_str()) || on_path(&bin).is_some() {
        return Launch::Command(cmd.to_string());
    }
    let asked = words(cmd);
    let by_name = apps.iter().find(|a| {
        words(&a.name) == asked
            || words(&a.id) == asked
            || words(&a.bin) == asked
            || words(a.id.rsplit('.').next().unwrap_or("")) == asked
    });
    if let Some(a) = by_name {
        return Launch::App(a.clone());
    }
    // Only a bare name is swapped for another program; arguments differ between programs.
    let bare =
        !cmd.contains(char::is_whitespace) || KINDS.iter().any(|k| k.2.contains(&asked.as_str()));
    if bare
        && let Some((kind, ..)) = KINDS
            .iter()
            .find(|(k, _, aliases, _)| *k == asked || aliases.contains(&asked.as_str()))
        && let Some(a) = apps.iter().find(|a| a.kind == Some(kind))
    {
        return Launch::App(a.clone());
    }
    Launch::Missing(bin)
}

/// A short line for the model: the common apps and how many others there are.
pub fn summary(apps: &[App]) -> String {
    let mut parts: Vec<String> = KINDS
        .iter()
        .filter_map(|(kind, ..)| {
            apps.iter()
                .find(|a| a.kind == Some(kind))
                .map(|a| format!("{} ({})", a.name, first_word(&a.command)))
        })
        .collect();
    let rest = apps.iter().filter(|a| a.kind.is_none()).count();
    if rest > 0 {
        parts.push(format!("{rest} more in desktop.apps()"));
    }
    if parts.is_empty() {
        "no apps found".into()
    } else {
        parts.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str, kind: Option<&'static str>, bin: &str) -> App {
        App {
            name: name.into(),
            kind,
            command: bin.into(),
            bin: bin.into(),
            id: bin.into(),
        }
    }

    #[test]
    fn desktop_entries_become_apps() {
        let sh = on_path("sh").unwrap();
        let text = format!(
            "[Desktop Entry]\nType=Application\nName=Shell Thing\nExec={} %U\nCategories=System;TerminalEmulator;\n[Desktop Action new]\nName=New\nExec=nope\n",
            sh.display()
        );
        let a = parse_entry("shell-thing.desktop", &text).unwrap();
        assert_eq!(a.name, "Shell Thing");
        assert_eq!(a.kind, Some("terminal"));
        assert_eq!(a.command, sh.display().to_string());
        assert!(parse_entry("x.desktop", &text.replace("Type=Application", "Type=Link")).is_none());
        assert!(
            parse_entry(
                "x.desktop",
                &text.replace("Type=Application", "Type=Application\nNoDisplay=true")
            )
            .is_none()
        );
        assert!(
            parse_entry(
                "x.desktop",
                "[Desktop Entry]\nName=Gone\nExec=no-such-program-here\n"
            )
            .is_none()
        );
        assert!(parse_entry("foot.desktop", "[Desktop Entry]\nName=Foot\nExec=foot\n").is_none());
    }

    #[test]
    fn names_and_kinds_resolve_to_installed_apps() {
        let apps = vec![
            app("Xfce Terminal", Some("terminal"), "xfce4-terminal"),
            app("Firefox", Some("browser"), "firefox"),
            app("Calculator", None, "galculator"),
        ];
        let pick = |c: &str| match resolve(c, &apps) {
            Launch::App(a) => a.name,
            Launch::Command(c) => format!("cmd:{c}"),
            Launch::Missing(b) => format!("missing:{b}"),
        };
        assert_eq!(pick("terminal"), "Xfce Terminal");
        assert_eq!(pick("Terminal"), "Xfce Terminal");
        assert_eq!(pick("gnome-terminal"), "Xfce Terminal");
        assert_eq!(pick("x-terminal-emulator"), "Xfce Terminal");
        assert_eq!(pick("web browser"), "Firefox");
        assert_eq!(pick("calculator"), "Calculator");
        assert_eq!(pick("sh -c 'echo hi'"), "cmd:sh -c 'echo hi'");
        assert_eq!(pick("gnome-terminal -- top"), "missing:gnome-terminal");
        assert_eq!(pick("no-such-app"), "missing:no-such-app");
        assert!(summary(&apps).starts_with("Xfce Terminal (xfce4-terminal), Firefox (firefox)"));
    }
}
