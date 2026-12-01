//! Accessibility trees of the apps on the agent's desktop, read over AT-SPI (D-Bus).
//!
//! Each desktop has its own session bus, so only the agent's own apps are visible here.

use crate::screen::Rect;
#[cfg(target_os = "linux")]
use anyhow::{Context, Result};
#[cfg(target_os = "linux")]
use futures_util::future::join_all;
use std::collections::HashMap;
#[cfg(target_os = "linux")]
use std::time::Duration;
#[cfg(target_os = "linux")]
use zbus::{OwnedObjectPath, OwnedVariant as OwnedValue, Variant as Value};

#[cfg(target_os = "linux")]
const ACCESSIBLE: &str = "org.a11y.atspi.Accessible";
#[cfg(target_os = "linux")]
const COMPONENT: &str = "org.a11y.atspi.Component";
#[cfg(target_os = "linux")]
const PROPS: &str = "org.freedesktop.DBus.Properties";

/// AT-SPI role names, indexed by role number.
pub const ROLES: [&str; 131] = [
    "invalid",
    "accelerator label",
    "alert",
    "animation",
    "arrow",
    "calendar",
    "canvas",
    "check box",
    "check menu item",
    "color chooser",
    "column header",
    "combo box",
    "date editor",
    "desktop icon",
    "desktop frame",
    "dial",
    "dialog",
    "directory pane",
    "drawing area",
    "file chooser",
    "filler",
    "focus traversable",
    "font chooser",
    "frame",
    "glass pane",
    "html container",
    "icon",
    "image",
    "internal frame",
    "label",
    "layered pane",
    "list",
    "list item",
    "menu",
    "menu bar",
    "menu item",
    "option pane",
    "page tab",
    "page tab list",
    "panel",
    "password text",
    "popup menu",
    "progress bar",
    "button",
    "radio button",
    "radio menu item",
    "root pane",
    "row header",
    "scroll bar",
    "scroll pane",
    "separator",
    "slider",
    "spin button",
    "split pane",
    "status bar",
    "table",
    "table cell",
    "table column header",
    "table row header",
    "tearoff menu item",
    "terminal",
    "text",
    "toggle button",
    "tool bar",
    "tool tip",
    "tree",
    "tree table",
    "unknown",
    "viewport",
    "window",
    "extended",
    "header",
    "footer",
    "paragraph",
    "ruler",
    "application",
    "autocomplete",
    "editbar",
    "embedded",
    "entry",
    "chart",
    "caption",
    "document frame",
    "heading",
    "page",
    "section",
    "redundant object",
    "form",
    "link",
    "input method window",
    "table row",
    "tree item",
    "document spreadsheet",
    "document presentation",
    "document text",
    "document web",
    "document email",
    "comment",
    "list box",
    "grouping",
    "image map",
    "notification",
    "info bar",
    "level bar",
    "title bar",
    "block quote",
    "audio",
    "video",
    "definition",
    "article",
    "landmark",
    "log",
    "marquee",
    "math",
    "rating",
    "timer",
    "static",
    "math fraction",
    "math root",
    "subscript",
    "superscript",
    "description list",
    "description term",
    "description value",
    "footnote",
    "content deletion",
    "content insertion",
    "mark",
    "suggestion",
    "push button menu",
    "switch",
];

pub mod state {
    pub const ACTIVE: u32 = 1;
    pub const CHECKED: u32 = 4;
    pub const EDITABLE: u32 = 7;
    pub const ENABLED: u32 = 8;
    pub const EXPANDED: u32 = 10;
    pub const FOCUSABLE: u32 = 11;
    pub const FOCUSED: u32 = 12;
    pub const MODAL: u32 = 16;
    pub const PRESSED: u32 = 20;
    pub const SELECTED: u32 = 23;
    pub const SENSITIVE: u32 = 24;
    pub const SHOWING: u32 = 25;
    pub const VISIBLE: u32 = 30;
    pub const INDETERMINATE: u32 = 32;
    pub const READ_ONLY: u32 = 43;
}

/// One element of an app's accessibility tree.
#[derive(Clone, Debug, Default)]
pub struct Node {
    pub bus: String,
    pub path: String,
    pub role: String,
    pub name: String,
    pub description: String,
    pub states: u64,
    /// Screen pixels; `None` when the toolkit doesn't report a position.
    pub rect: Option<Rect>,
    /// Text in fields, current value of sliders and spinners.
    pub value: Option<String>,
    pub app: String,
    /// The top-level window (frame or dialog) this belongs to.
    pub window: String,
    pub depth: u32,
    pub parent: Option<usize>,
}

impl Node {
    pub fn has(&self, s: u32) -> bool {
        self.states & (1u64 << s) != 0
    }
    pub fn key(&self) -> (String, String) {
        (self.bus.clone(), self.path.clone())
    }
    pub fn is_password(&self) -> bool {
        self.role == "password text"
    }
}

#[cfg(target_os = "linux")]
pub struct A11y {
    conn: zbus::Connection,
}

#[cfg(target_os = "linux")]
async fn call<B, R>(
    c: &zbus::Connection,
    dest: &str,
    path: &str,
    iface: &str,
    method: &str,
    body: &B,
) -> Result<R>
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
    R: for<'d> serde::Deserialize<'d> + zbus::zvariant::Type,
{
    let msg = c
        .call_method(Some(dest), path, Some(iface), method, body)
        .await?;
    Ok(msg.body().deserialize::<R>()?)
}

#[cfg(target_os = "linux")]
impl A11y {
    /// Connects to the accessibility bus of the session bus at `session` and switches
    /// accessibility on for toolkits that ask (Qt, Chromium, Electron).
    pub async fn connect(session: &str) -> Result<A11y> {
        let s = zbus::connection::Builder::address(session)
            .method_timeout(Duration::from_secs(3))
            .build()
            .await
            .context("connect to the desktop's session bus")?;
        let address: String = call(
            &s,
            "org.a11y.Bus",
            "/org/a11y/bus",
            "org.a11y.Bus",
            "GetAddress",
            &(),
        )
        .await
        .context("the accessibility bus isn't running (install at-spi2-core)")?;
        let _ = s
            .call_method(
                Some("org.a11y.Bus"),
                "/org/a11y/bus",
                Some(PROPS),
                "Set",
                &("org.a11y.Status", "IsEnabled", Value::from(true)),
            )
            .await;
        let conn = zbus::connection::Builder::address(address.as_str())
            .method_timeout(Duration::from_millis(1500))
            .build()
            .await
            .context("connect to the accessibility bus")?;
        Ok(A11y { conn })
    }

    async fn children(&self, bus: &str, path: &str) -> Vec<(String, OwnedObjectPath)> {
        call(&self.conn, bus, path, ACCESSIBLE, "GetChildren", &())
            .await
            .unwrap_or_default()
    }

    /// Reads one element (without children).
    pub async fn node(&self, bus: &str, path: &str) -> Option<Node> {
        let c = &self.conn;
        let (props, role, states) = futures_util::join!(
            call::<_, HashMap<String, OwnedValue>>(c, bus, path, PROPS, "GetAll", &(ACCESSIBLE,)),
            call::<_, u32>(c, bus, path, ACCESSIBLE, "GetRole", &()),
            call::<_, Vec<u32>>(c, bus, path, ACCESSIBLE, "GetState", &()),
        );
        let props = props.ok()?;
        let role = role.ok()?;
        let states = states.unwrap_or_default();
        let text = |k: &str| {
            props
                .get(k)
                .and_then(|v| String::try_from(v.try_clone().ok()?).ok())
                .unwrap_or_default()
        };
        let bits = states.first().copied().unwrap_or(0) as u64
            | (states.get(1).copied().unwrap_or(0) as u64) << 32;
        let mut n = Node {
            bus: bus.to_string(),
            path: path.to_string(),
            role: ROLES.get(role as usize).unwrap_or(&"unknown").to_string(),
            name: text("Name"),
            description: text("Description"),
            states: bits,
            ..Default::default()
        };
        if (n.has(state::SHOWING) || n.role == "frame" || n.role == "dialog" || n.role == "window")
            && let Ok((x, y, w, h)) =
                call::<_, (i32, i32, i32, i32)>(c, bus, path, COMPONENT, "GetExtents", &(0u32,))
                    .await
            && w > 0
            && h > 0
            && x > -10_000
        {
            n.rect = Some(Rect::new(x, y, w, h));
        }
        if matches!(
            n.role.as_str(),
            "text" | "entry" | "terminal" | "spin button" | "combo box"
        ) || n.has(state::EDITABLE)
        {
            if n.is_password() {
                n.value = None;
            } else if let Ok(t) = call::<_, String>(
                c,
                bus,
                path,
                "org.a11y.atspi.Text",
                "GetText",
                &(0i32, -1i32),
            )
            .await
            {
                n.value = Some(t);
            }
        }
        if matches!(
            n.role.as_str(),
            "slider" | "spin button" | "progress bar" | "scroll bar"
        ) && let Ok(v) = call::<_, OwnedValue>(
            c,
            bus,
            path,
            PROPS,
            "Get",
            &("org.a11y.atspi.Value", "CurrentValue"),
        )
        .await
            && let Ok(f) = f64::try_from(v)
        {
            n.value = Some(format!("{f}"));
        }
        Some(n)
    }

    /// Every showing element of every app, in tree order, up to `limit` elements.
    pub async fn tree(&self, limit: usize) -> Result<Vec<Node>> {
        let apps = call::<_, Vec<(String, OwnedObjectPath)>>(
            &self.conn,
            "org.a11y.atspi.Registry",
            "/org/a11y/atspi/accessible/root",
            ACCESSIBLE,
            "GetChildren",
            &(),
        )
        .await
        .context("read the list of apps")?;
        let mut out: Vec<Node> = Vec::new();
        for (bus, app_path) in apps {
            let app_name = self
                .node(&bus, app_path.as_str())
                .await
                .map(|n| n.name)
                .unwrap_or_default();
            let windows = self.children(&bus, app_path.as_str()).await;
            let nodes = join_all(windows.iter().map(|(b, p)| self.node(b, p.as_str()))).await;
            for (w, (b, p)) in nodes.into_iter().zip(windows.iter()) {
                let Some(mut w) = w else { continue };
                // Hidden or minimised windows are skipped with everything inside them.
                if !w.has(state::SHOWING) && !w.has(state::VISIBLE) {
                    continue;
                }
                w.app = app_name.clone();
                w.window = w.name.clone();
                let window_name = w.name.clone();
                let start = out.len();
                out.push(w);
                // Breadth-first by level, each level's reads in parallel.
                let mut level: Vec<(usize, String, String)> =
                    vec![(start, b.clone(), p.as_str().to_string())];
                let mut depth = 1;
                while !level.is_empty() && out.len() < limit && depth < 40 {
                    let kids = join_all(level.iter().map(|(_, b, p)| self.children(b, p))).await;
                    let mut next_paths = Vec::new();
                    for ((parent, _, _), list) in level.iter().zip(kids) {
                        for (b, p) in list {
                            next_paths.push((*parent, b, p.as_str().to_string()));
                        }
                    }
                    if next_paths.len() + out.len() > limit {
                        next_paths.truncate(limit.saturating_sub(out.len()));
                    }
                    let read = join_all(next_paths.iter().map(|(_, b, p)| self.node(b, p))).await;
                    let mut next = Vec::new();
                    for ((parent, b, p), n) in next_paths.into_iter().zip(read) {
                        let Some(mut n) = n else { continue };
                        if !n.has(state::SHOWING) {
                            continue;
                        }
                        n.app = app_name.clone();
                        n.window = window_name.clone();
                        n.depth = depth;
                        n.parent = Some(parent);
                        let idx = out.len();
                        out.push(n);
                        next.push((idx, b, p));
                    }
                    level = next;
                    depth += 1;
                }
                reorder(&mut out, start);
            }
        }
        Ok(out)
    }
}

/// Puts the nodes appended from `start` (breadth-first) into depth-first order, fixing parents.
pub fn reorder(nodes: &mut Vec<Node>, start: usize) {
    let tail: Vec<Node> = nodes.drain(start..).collect();
    let mut children: HashMap<usize, Vec<usize>> = HashMap::new();
    for (i, n) in tail.iter().enumerate().skip(1) {
        if let Some(p) = n.parent {
            children.entry(p - start).or_default().push(i);
        }
    }
    let mut order = Vec::with_capacity(tail.len());
    let mut stack = vec![0usize];
    while let Some(i) = stack.pop() {
        order.push(i);
        if let Some(c) = children.get(&i) {
            stack.extend(c.iter().rev());
        }
    }
    let mut new_index = vec![0usize; tail.len()];
    for (pos, &i) in order.iter().enumerate() {
        new_index[i] = start + pos;
    }
    for &i in &order {
        let mut n = tail[i].clone();
        n.parent = n.parent.map(|p| new_index[p - start]);
        nodes.push(n);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn breadth_first_reads_become_tree_order() {
        let mk = |name: &str, parent: Option<usize>| Node {
            name: name.into(),
            parent,
            ..Default::default()
        };
        // Window 0 with children a (1), b (2); a has child a1 (3).
        let mut v = vec![
            mk("other", None),
            mk("win", None),
            mk("a", Some(1)),
            mk("b", Some(1)),
            mk("a1", Some(2)),
        ];
        reorder(&mut v, 1);
        let names: Vec<&str> = v.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(names, ["other", "win", "a", "a1", "b"]);
        assert_eq!(v[3].parent, Some(2));
        assert_eq!(v[4].parent, Some(1));
        assert_eq!(ROLES[43], "button");
        assert_eq!(ROLES[40], "password text");
    }
}
