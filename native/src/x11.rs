//! The Linux virtual desktop: TigerVNC's Xvnc (an X server with a built-in RFB server), a private
//! D-Bus session with the accessibility bus, an optional window manager, and an X11 connection
//! for screenshots and input (XTEST). Nothing here touches the user's own screen.

use crate::screen::{Frame, Rect};
use anyhow::{Context, Result, anyhow, bail};
use std::collections::HashMap;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use x11rb::connection::{Connection as _, RequestConnection as _};
use x11rb::protocol::xproto::{self, ConnectionExt as _};
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::rust_connection::{DefaultStream, RustConnection};

/// Window managers we can run on the agent's desktop, lightest first. None is required.
pub const WINDOW_MANAGERS: [&str; 7] = [
    "openbox",
    "icewm",
    "fluxbox",
    "xfwm4",
    "matchbox-window-manager",
    "metacity",
    "twm",
];

/// Finds a program on PATH or in the library directories where distributions keep helpers.
pub fn find(name: &str) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    dirs.extend(
        [
            "/usr/bin",
            "/usr/lib",
            "/usr/libexec",
            "/usr/lib/at-spi2-core",
            "/usr/lib/x86_64-linux-gnu",
        ]
        .map(PathBuf::from),
    );
    dirs.into_iter().map(|d| d.join(name)).find(|p| p.is_file())
}

/// What the desktop needs on this computer: (required, recommended) programs that are missing.
pub fn missing() -> (Vec<&'static str>, Vec<&'static str>) {
    let required: Vec<&str> = ["Xvnc"].into_iter().filter(|n| find(n).is_none()).collect();
    let recommended: Vec<&str> = ["dbus-daemon", "at-spi2-registryd", "tesseract"]
        .into_iter()
        .filter(|n| {
            if *n == "tesseract" {
                crate::screen::tesseract().is_none()
            } else {
                find(n).is_none()
            }
        })
        .collect();
    (required, recommended)
}

/// Install hint for the missing pieces on common distributions.
pub fn install_hint() -> String {
    let pm = |b: &str| find(b).is_some();
    if pm("apt-get") {
        "sudo apt-get install tigervnc-standalone-server at-spi2-core dbus tesseract-ocr openbox"
            .into()
    } else if pm("pacman") {
        "sudo pacman -S tigervnc at-spi2-core dbus tesseract tesseract-data-eng openbox".into()
    } else if pm("dnf") {
        "sudo dnf install tigervnc-server-minimal at-spi2-core dbus-daemon tesseract openbox".into()
    } else {
        "install TigerVNC (Xvnc), at-spi2-core, dbus and tesseract with your package manager".into()
    }
}

/// Starts processes from one long-lived thread: Linux's parent-death signal follows the thread
/// that forked, so children started from short-lived worker threads would be killed early.
fn spawn_owned(mut cmd: Command) -> Result<Child> {
    use std::sync::mpsc;
    type Job = (Command, mpsc::Sender<std::io::Result<Child>>);
    static SPAWNER: std::sync::OnceLock<Mutex<mpsc::Sender<Job>>> = std::sync::OnceLock::new();
    unsafe {
        cmd.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
            Ok(())
        });
    }
    let tx = SPAWNER.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Job>();
        std::thread::Builder::new()
            .name("desktop-spawner".into())
            .spawn(move || {
                for (mut cmd, reply) in rx {
                    let _ = reply.send(cmd.spawn());
                }
            })
            .expect("spawner thread");
        Mutex::new(tx)
    });
    let (reply, rx) = mpsc::channel();
    tx.lock()
        .unwrap()
        .send((cmd, reply))
        .map_err(|_| anyhow!("spawner stopped"))?;
    Ok(rx.recv().map_err(|_| anyhow!("spawner stopped"))??)
}

/// Writes an Xauthority file holding one MIT-MAGIC-COOKIE-1 for any host.
fn write_xauthority(path: &Path, display: u32, cookie: &[u8]) -> Result<()> {
    let mut b = Vec::new();
    let field = |b: &mut Vec<u8>, data: &[u8]| {
        b.extend_from_slice(&(data.len() as u16).to_be_bytes());
        b.extend_from_slice(data);
    };
    b.extend_from_slice(&0xFFFFu16.to_be_bytes()); // FamilyWild
    field(&mut b, b"");
    field(&mut b, display.to_string().as_bytes());
    field(&mut b, b"MIT-MAGIC-COOKIE-1");
    field(&mut b, cookie);
    std::fs::write(path, b)?;
    private(path, 0o600);
    Ok(())
}

fn private(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
}

/// A top-level window on the desktop.
#[derive(Clone, Debug, serde::Serialize)]
pub struct Window {
    pub id: u32,
    pub name: String,
    pub rect: Rect,
    pub active: bool,
}

struct Keymap {
    min: u8,
    per: u8,
    syms: Vec<u32>,
    /// Spare keycodes we bound to characters the layout lacks, oldest first.
    borrowed: Vec<u8>,
}

pub struct Display {
    pub num: u32,
    pub w: u32,
    pub h: u32,
    /// Per-agent state: the apps' home directory and logs (persistent).
    pub dir: PathBuf,
    /// Short directory for sockets (Unix socket paths are limited to ~100 bytes).
    pub sockets: PathBuf,
    pub rfb: PathBuf,
    pub bus: Option<String>,
    pub wm: Option<String>,
    xauth: PathBuf,
    conn: RustConnection,
    root: u32,
    keymap: Mutex<Keymap>,
    /// Xvnc, the session bus, the registry and the window manager.
    children: Mutex<Vec<Child>>,
    /// Apps the agent started.
    apps: Mutex<Vec<Child>>,
    atoms: HashMap<&'static str, u32>,
}

impl Display {
    /// Starts a fresh desktop for an agent. `dir` keeps the apps' home between runs.
    pub fn start(dir: &Path, label: &str, w: u32, h: u32) -> Result<Display> {
        let xvnc = find("Xvnc").ok_or_else(|| {
            anyhow!(
                "the virtual desktop needs TigerVNC's Xvnc: {}",
                install_hint()
            )
        })?;
        std::fs::create_dir_all(dir.join("home"))?;
        private(dir, 0o700);
        let sockets = socket_dir(dir)?;
        let rfb = sockets.join("rfb.sock");
        let xauth = sockets.join("Xauthority");
        let cookie: Vec<u8> = uuid::Uuid::new_v4().as_bytes().to_vec();
        let log = std::fs::File::create(dir.join("xvnc.log"))?;
        let mut children = Vec::new();
        let mut started = None;
        let mut tried = Vec::new();
        for _ in 0..8 {
            let Some(num) = claim_display(&tried) else {
                break;
            };
            tried.push(num);
            write_xauthority(&xauth, num, &cookie)?;
            let _ = std::fs::remove_file(&rfb);
            let mut cmd = Command::new(&xvnc);
            cmd.arg(format!(":{num}"))
                .args([
                    "-geometry",
                    &format!("{w}x{h}"),
                    "-depth",
                    "24",
                    "-dpi",
                    "96",
                ])
                .args(["-rfbport", "-1", "-rfbunixpath"])
                .arg(&rfb)
                .args(["-rfbunixmode", "0600", "-SecurityTypes", "None"])
                .args(["-AlwaysShared", "-AcceptSetDesktopSize=0", "-SendCutText=0"])
                .args([
                    "-MaxCutText",
                    "262144",
                    "-FrameRate",
                    "30",
                    "-nolisten",
                    "tcp",
                ])
                .args(["-desktop", &format!("Bridge: {label}"), "-auth"])
                .arg(&xauth)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(log.try_clone()?);
            let mut child = spawn_owned(cmd).context("start Xvnc")?;
            match connect(num, &cookie, &mut child) {
                Ok(conn) => {
                    children.push(child);
                    started = Some((num, conn));
                    break;
                }
                Err(e) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    release_display(num);
                    eprintln!("desktop: display :{num} failed: {e:#}");
                }
            }
        }
        let (num, conn) =
            started.context("Xvnc didn't start; see xvnc.log in the agent's desktop folder")?;
        conn.extension_information(x11rb::protocol::xtest::X11_EXTENSION_NAME)?
            .context("the X server has no XTEST extension")?;
        let screen = &conn.setup().roots[0];
        let root = screen.root;
        let (sw, sh) = (
            screen.width_in_pixels as u32,
            screen.height_in_pixels as u32,
        );
        if paint_wallpaper(&conn, screen, sw, sh).is_err() {
            let _ = conn.change_window_attributes(
                root,
                &xproto::ChangeWindowAttributesAux::new().background_pixel(0x2a2540),
            );
        }
        let _ = conn.clear_area(false, root, 0, 0, 0, 0);
        let mut atoms = HashMap::new();
        for name in [
            "_NET_CLIENT_LIST",
            "_NET_ACTIVE_WINDOW",
            "_NET_WM_NAME",
            "UTF8_STRING",
            "_NET_SUPPORTING_WM_CHECK",
            "_NET_WM_STATE",
            "_NET_WM_STATE_MAXIMIZED_VERT",
            "_NET_WM_STATE_MAXIMIZED_HORZ",
        ] {
            atoms.insert(
                name,
                conn.intern_atom(false, name.as_bytes())?.reply()?.atom,
            );
        }
        let keymap = load_keymap(&conn)?;
        let mut d = Display {
            num,
            w: sw,
            h: sh,
            dir: dir.to_path_buf(),
            rfb,
            bus: None,
            wm: None,
            xauth,
            conn,
            root,
            keymap: Mutex::new(keymap),
            children: Mutex::new(children),
            apps: Mutex::new(Vec::new()),
            atoms,
            sockets,
        };
        d.start_session()?;
        Ok(d)
    }

    /// The private session bus, the accessibility registry and a window manager.
    fn start_session(&mut self) -> Result<()> {
        let run = self.sockets.join("run");
        std::fs::create_dir_all(&run)?;
        private(&run, 0o700);
        if let Some(dbus) = find("dbus-daemon") {
            let bus = self.sockets.join("bus");
            let _ = std::fs::remove_file(&bus);
            let address = format!("unix:path={}", bus.display());
            let mut cmd = Command::new(dbus);
            cmd.args(["--session", "--nofork", "--nopidfile"])
                .arg(format!("--address={address}"))
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            self.base_env(&mut cmd);
            let child = spawn_owned(cmd)?;
            self.children.lock().unwrap().push(child);
            let deadline = Instant::now() + Duration::from_secs(5);
            while !bus.exists() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            if bus.exists() {
                self.bus = Some(address);
            }
        }
        // The registry is started directly: on some systems its D-Bus activation goes through
        // systemd units that belong to the user's own session.
        if self.bus.is_some()
            && let Some(registry) = find("at-spi2-registryd")
        {
            let mut cmd = Command::new(registry);
            cmd.stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            self.app_env(&mut cmd);
            if let Ok(child) = spawn_owned(cmd) {
                self.children.lock().unwrap().push(child);
            }
        }
        let wm = std::env::var("BRIDGE_DESKTOP_WM")
            .ok()
            .filter(|w| !w.is_empty())
            .map(|w| vec![w])
            .unwrap_or_else(|| WINDOW_MANAGERS.iter().map(|s| s.to_string()).collect());
        for name in wm {
            if name == "none" {
                break;
            }
            let Some(bin) = find(&name) else { continue };
            let mut cmd = Command::new(bin);
            if name == "xfwm4" {
                cmd.args(["--compositor=off", "--sm-client-disable"]);
            }
            cmd.stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            self.app_env(&mut cmd);
            if let Ok(child) = spawn_owned(cmd) {
                self.children.lock().unwrap().push(child);
                self.wm = Some(name);
                // Wait (briefly) until it manages the screen, so the first window gets a frame.
                let deadline = Instant::now() + Duration::from_secs(3);
                while Instant::now() < deadline && !self.has_wm() {
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
            break;
        }
        Ok(())
    }

    fn has_wm(&self) -> bool {
        self.prop32(self.root, "_NET_SUPPORTING_WM_CHECK")
            .is_some_and(|v| !v.is_empty())
    }

    fn base_env(&self, cmd: &mut Command) {
        cmd.env_clear();
        for k in ["PATH", "LANG", "LC_ALL", "USER", "LOGNAME", "SHELL", "TZ"] {
            if let Some(v) = std::env::var_os(k) {
                cmd.env(k, v);
            }
        }
        for (k, v) in self.env() {
            cmd.env(k, v);
        }
    }

    fn app_env(&self, cmd: &mut Command) {
        self.base_env(cmd);
    }

    /// The environment apps on this desktop run with: its own display, session bus and home,
    /// with accessibility switched on for every toolkit.
    pub fn env(&self) -> Vec<(String, String)> {
        let home = self.dir.join("home");
        let mut v: Vec<(String, String)> = vec![
            ("DISPLAY".into(), format!(":{}", self.num)),
            ("XAUTHORITY".into(), self.xauth.display().to_string()),
            ("HOME".into(), home.display().to_string()),
            (
                "XDG_CONFIG_HOME".into(),
                home.join(".config").display().to_string(),
            ),
            (
                "XDG_DATA_HOME".into(),
                home.join(".local/share").display().to_string(),
            ),
            (
                "XDG_CACHE_HOME".into(),
                home.join(".cache").display().to_string(),
            ),
            (
                "XDG_RUNTIME_DIR".into(),
                self.sockets.join("run").display().to_string(),
            ),
            ("XDG_SESSION_TYPE".into(), "x11".into()),
            ("GDK_BACKEND".into(), "x11".into()),
            ("QT_QPA_PLATFORM".into(), "xcb".into()),
            ("MOZ_ENABLE_WAYLAND".into(), "0".into()),
            ("ACCESSIBILITY_ENABLED".into(), "1".into()),
            ("QT_ACCESSIBILITY".into(), "1".into()),
            ("QT_LINUX_ACCESSIBILITY_ALWAYS_ON".into(), "1".into()),
            ("NO_AT_BRIDGE".into(), "0".into()),
            ("LIBGL_ALWAYS_SOFTWARE".into(), "1".into()),
            // No GVFS daemons or FUSE mounts that would outlive the desktop.
            ("GIO_USE_VFS".into(), "local".into()),
            ("GVFS_DISABLE_FUSE".into(), "1".into()),
        ];
        if let Some(bus) = &self.bus {
            v.push(("DBUS_SESSION_BUS_ADDRESS".into(), bus.clone()));
        }
        v
    }

    /// Stops every process of this desktop, apps included.
    pub fn stop(&self) {
        let mut kids: Vec<Child> = self.apps.lock().unwrap().drain(..).collect();
        kids.extend(self.children.lock().unwrap().drain(..).rev());
        for c in kids.iter_mut() {
            unsafe {
                // Apps run in their own process groups; take the whole group.
                libc::kill(-(c.id() as i32), libc::SIGTERM);
                libc::kill(c.id() as i32, libc::SIGTERM);
            }
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        for c in kids.iter_mut() {
            while Instant::now() < deadline && matches!(c.try_wait(), Ok(None)) {
                std::thread::sleep(Duration::from_millis(20));
            }
            let _ = c.kill();
            let _ = c.wait();
        }
        let _ = std::fs::remove_file(&self.rfb);
        release_display(self.num);
    }

    pub fn alive(&self) -> bool {
        let mut kids = self.children.lock().unwrap();
        matches!(kids.first_mut().map(|c| c.try_wait()), Some(Ok(None)))
            && self
                .conn
                .get_input_focus()
                .ok()
                .and_then(|c| c.reply().ok())
                .is_some()
    }

    /// Adopts an app process so it stops with the desktop.
    pub fn adopt(&self, child: Child) {
        self.apps.lock().unwrap().push(child);
    }

    /// How an app started with `launch_app` ended, or None while it runs (or isn't ours).
    pub fn app_exit(&self, pid: u32) -> Option<std::process::ExitStatus> {
        let mut apps = self.apps.lock().unwrap();
        apps.iter_mut()
            .find(|c| c.id() == pid)
            .and_then(|c| c.try_wait().ok().flatten())
    }

    /// Forgets app processes that exited; returns how many are still running.
    pub fn running_apps(&self) -> usize {
        let mut apps = self.apps.lock().unwrap();
        apps.retain_mut(|c| matches!(c.try_wait(), Ok(None)));
        apps.len()
    }

    pub fn capture(&self) -> Result<Frame> {
        let reply = self
            .conn
            .get_image(
                xproto::ImageFormat::Z_PIXMAP,
                self.root,
                0,
                0,
                self.w as u16,
                self.h as u16,
                !0,
            )?
            .reply()
            .context("capture the screen")?;
        if self.conn.setup().image_byte_order == xproto::ImageOrder::MSB_FIRST {
            let swapped: Vec<u8> = reply
                .data
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|p| [p[3], p[2], p[1], p[0]])
                .collect();
            return Ok(Frame::from_bgrx(&swapped, self.w, self.h));
        }
        Ok(Frame::from_bgrx(&reply.data, self.w, self.h))
    }

    fn sync(&self) -> Result<()> {
        self.conn.flush()?;
        self.conn.get_input_focus()?.reply()?;
        Ok(())
    }

    fn fake(&self, kind: u8, detail: u8, x: i16, y: i16) -> Result<()> {
        self.conn
            .xtest_fake_input(kind, detail, x11rb::CURRENT_TIME, self.root, x, y, 0)?;
        Ok(())
    }

    pub fn move_to(&self, x: i32, y: i32) -> Result<()> {
        let x = x.clamp(0, self.w as i32 - 1) as i16;
        let y = y.clamp(0, self.h as i32 - 1) as i16;
        self.fake(xproto::MOTION_NOTIFY_EVENT, 0, x, y)?;
        self.sync()
    }

    pub fn pointer(&self) -> Result<(i32, i32)> {
        let p = self.conn.query_pointer(self.root)?.reply()?;
        Ok((p.root_x as i32, p.root_y as i32))
    }

    /// Presses (`down`) or releases a mouse button: 1 left, 2 middle, 3 right, 4–7 wheel.
    pub fn button(&self, button: u8, down: bool) -> Result<()> {
        let kind = if down {
            xproto::BUTTON_PRESS_EVENT
        } else {
            xproto::BUTTON_RELEASE_EVENT
        };
        self.fake(kind, button, 0, 0)?;
        self.sync()
    }

    pub fn click(&self, x: i32, y: i32, button: u8, count: u32) -> Result<()> {
        self.move_to(x, y)?;
        std::thread::sleep(Duration::from_millis(30));
        for i in 0..count.max(1) {
            if i > 0 {
                std::thread::sleep(Duration::from_millis(60));
            }
            self.button(button, true)?;
            std::thread::sleep(Duration::from_millis(25));
            self.button(button, false)?;
        }
        Ok(())
    }

    pub fn scroll(&self, x: i32, y: i32, dx: i32, dy: i32) -> Result<()> {
        self.move_to(x, y)?;
        let steps = |n: i32, neg: u8, pos: u8| -> Result<()> {
            for _ in 0..n.unsigned_abs().min(50) {
                let b = if n < 0 { neg } else { pos };
                self.button(b, true)?;
                self.button(b, false)?;
                std::thread::sleep(Duration::from_millis(15));
            }
            Ok(())
        };
        steps(dy, 4, 5)?;
        steps(dx, 6, 7)
    }

    /// The keycode (and whether Shift is needed) for a keysym, binding a spare keycode when the
    /// layout has none.
    fn keycode(&self, keysym: u32) -> Result<(u8, bool)> {
        let mut km = self.keymap.lock().unwrap();
        let per = km.per as usize;
        for (i, chunk) in km.syms.chunks(per).enumerate() {
            if chunk.first() == Some(&keysym) {
                return Ok((km.min + i as u8, false));
            }
            if chunk.get(1) == Some(&keysym) {
                return Ok((km.min + i as u8, true));
            }
        }
        // Borrow a keycode with no symbols (or recycle the oldest borrowed one).
        let free = km
            .syms
            .chunks(per)
            .enumerate()
            .rev()
            .find(|(i, c)| c.iter().all(|s| *s == 0) && !km.borrowed.contains(&(km.min + *i as u8)))
            .map(|(i, _)| km.min + i as u8);
        let code = match free {
            Some(c) => c,
            None if !km.borrowed.is_empty() => km.borrowed.remove(0),
            None => bail!("no free keycode to type that character"),
        };
        let mut syms = vec![0u32; per];
        syms[0] = keysym;
        if per > 1 {
            syms[1] = keysym;
        }
        self.conn.change_keyboard_mapping(1, code, km.per, &syms)?;
        let at = (code - km.min) as usize * per;
        km.syms[at..at + per].copy_from_slice(&syms);
        km.borrowed.push(code);
        drop(km);
        self.sync()?;
        // Give clients a moment to pick up the new mapping.
        std::thread::sleep(Duration::from_millis(30));
        Ok((code, false))
    }

    fn key_event(&self, code: u8, down: bool) -> Result<()> {
        let kind = if down {
            xproto::KEY_PRESS_EVENT
        } else {
            xproto::KEY_RELEASE_EVENT
        };
        self.fake(kind, code, 0, 0)
    }

    /// Presses a combination such as Control+Shift+s: modifiers down, key, then all up.
    pub fn combo(&self, keysyms: &[u32]) -> Result<()> {
        let shift_l = 0xffe1;
        let mut codes = Vec::new();
        for ks in keysyms {
            let (code, shift) = self.keycode(*ks)?;
            if shift && !keysyms.contains(&shift_l) {
                codes.push(self.keycode(shift_l)?.0);
            }
            codes.push(code);
        }
        for c in &codes {
            self.key_event(*c, true)?;
        }
        for c in codes.iter().rev() {
            self.key_event(*c, false)?;
        }
        self.sync()
    }

    /// Presses (or releases) several keys, without releasing in between.
    pub fn keys_down(&self, keysyms: &[u32], down: bool) -> Result<()> {
        let codes: Vec<u8> = keysyms
            .iter()
            .map(|k| self.keycode(*k).map(|(c, _)| c))
            .collect::<Result<_>>()?;
        if down {
            for c in &codes {
                self.key_event(*c, true)?;
            }
        } else {
            for c in codes.iter().rev() {
                self.key_event(*c, false)?;
            }
        }
        self.sync()
    }

    /// Types text with real key events.
    pub fn type_text(&self, text: &str) -> Result<()> {
        for ch in text.chars() {
            let ks = crate::desktop::keysym_for_char(ch);
            self.combo(&[ks])?;
            std::thread::sleep(Duration::from_millis(8));
        }
        Ok(())
    }

    fn prop32(&self, win: u32, name: &str) -> Option<Vec<u32>> {
        let atom = *self.atoms.get(name)?;
        let r = self
            .conn
            .get_property(false, win, atom, xproto::AtomEnum::ANY, 0, 4096)
            .ok()?
            .reply()
            .ok()?;
        r.value32().map(|v| v.collect())
    }

    fn name_of(&self, win: u32) -> String {
        let utf8 = self.atoms["UTF8_STRING"];
        if let Ok(Ok(r)) = self
            .conn
            .get_property(false, win, self.atoms["_NET_WM_NAME"], utf8, 0, 1024)
            .map(|c| c.reply())
            && !r.value.is_empty()
        {
            return String::from_utf8_lossy(&r.value).to_string();
        }
        self.conn
            .get_property(
                false,
                win,
                xproto::AtomEnum::WM_NAME,
                xproto::AtomEnum::ANY,
                0,
                1024,
            )
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| String::from_utf8_lossy(&r.value).to_string())
            .unwrap_or_default()
    }

    /// Visible top-level windows, bottom to top.
    pub fn windows(&self) -> Result<Vec<Window>> {
        let active = self
            .prop32(self.root, "_NET_ACTIVE_WINDOW")
            .and_then(|v| v.first().copied())
            .unwrap_or(0);
        let ids: Vec<u32> = match self.prop32(self.root, "_NET_CLIENT_LIST") {
            Some(list) if !list.is_empty() => list,
            _ => self.conn.query_tree(self.root)?.reply()?.children,
        };
        let focus = self.conn.get_input_focus()?.reply()?.focus;
        let mut out = Vec::new();
        for id in ids {
            let Ok(attrs) = self.conn.get_window_attributes(id)?.reply() else {
                continue;
            };
            if attrs.map_state != xproto::MapState::VIEWABLE || attrs.override_redirect {
                continue;
            }
            let name = self.name_of(id);
            let Ok(g) = self.conn.get_geometry(id)?.reply() else {
                continue;
            };
            let Ok(t) = self
                .conn
                .translate_coordinates(id, self.root, 0, 0)?
                .reply()
            else {
                continue;
            };
            if g.width <= 2 || g.height <= 2 || name.is_empty() {
                continue;
            }
            out.push(Window {
                id,
                name,
                rect: Rect::new(
                    t.dst_x as i32,
                    t.dst_y as i32,
                    g.width as i32,
                    g.height as i32,
                ),
                active: id == active || id == focus,
            });
        }
        if !out.iter().any(|w| w.active)
            && let Some(last) = out.last_mut()
        {
            last.active = true;
        }
        Ok(out)
    }

    /// Brings a window to the front and gives it the keyboard.
    pub fn activate(&self, id: u32) -> Result<()> {
        if self.has_wm() {
            let ev = xproto::ClientMessageEvent::new(
                32,
                id,
                self.atoms["_NET_ACTIVE_WINDOW"],
                [2u32, x11rb::CURRENT_TIME, 0, 0, 0],
            );
            self.conn.send_event(
                false,
                self.root,
                xproto::EventMask::SUBSTRUCTURE_REDIRECT | xproto::EventMask::SUBSTRUCTURE_NOTIFY,
                ev,
            )?;
        } else {
            self.conn.configure_window(
                id,
                &xproto::ConfigureWindowAux::new().stack_mode(xproto::StackMode::ABOVE),
            )?;
            self.conn
                .set_input_focus(xproto::InputFocus::PARENT, id, x11rb::CURRENT_TIME)?;
        }
        self.sync()
    }
}

impl Display {
    /// Fills the screen with a window (apps open small; a full-size window is easier to read).
    /// Window managers ignore this for fixed-size windows such as dialogs.
    pub fn maximize(&self, id: u32) -> Result<()> {
        if self.has_wm() {
            let ev = xproto::ClientMessageEvent::new(
                32,
                id,
                self.atoms["_NET_WM_STATE"],
                [
                    1u32,
                    self.atoms["_NET_WM_STATE_MAXIMIZED_VERT"],
                    self.atoms["_NET_WM_STATE_MAXIMIZED_HORZ"],
                    2,
                    0,
                ],
            );
            self.conn.send_event(
                false,
                self.root,
                xproto::EventMask::SUBSTRUCTURE_REDIRECT | xproto::EventMask::SUBSTRUCTURE_NOTIFY,
                ev,
            )?;
        } else {
            self.conn.configure_window(
                id,
                &xproto::ConfigureWindowAux::new()
                    .x(0)
                    .y(0)
                    .width(self.w)
                    .height(self.h),
            )?;
        }
        self.sync()
    }
}

impl Drop for Display {
    fn drop(&mut self) {
        self.stop();
    }
}

fn load_keymap(conn: &RustConnection) -> Result<Keymap> {
    let setup = conn.setup();
    let (min, max) = (setup.min_keycode, setup.max_keycode);
    let r = conn
        .get_keyboard_mapping(min, max - min + 1)?
        .reply()
        .context("read the keyboard map")?;
    Ok(Keymap {
        min,
        per: r.keysyms_per_keycode,
        syms: r.keysyms,
        borrowed: Vec::new(),
    })
}

/// A soft gradient for the desktop background, so an empty desktop reads as a desktop and not
/// as a stream that hasn't started.
fn paint_wallpaper(conn: &RustConnection, screen: &xproto::Screen, w: u32, h: u32) -> Result<()> {
    let depth = screen.root_depth;
    let bpp = conn
        .setup()
        .pixmap_formats
        .iter()
        .find(|f| f.depth == depth)
        .map(|f| f.bits_per_pixel);
    if depth != 24
        || bpp != Some(32)
        || conn.setup().image_byte_order != xproto::ImageOrder::LSB_FIRST
    {
        bail!("unusual pixel format");
    }
    let pixmap = conn.generate_id()?;
    conn.create_pixmap(depth, pixmap, screen.root, w as u16, h as u16)?;
    let gc = conn.generate_id()?;
    conn.create_gc(gc, pixmap, &xproto::CreateGCAux::new())?;
    // Deep indigo at the bottom left, a violet glow at the top right.
    let (a, b, glow) = ([24.0, 22.0, 38.0], [44.0, 36.0, 74.0], [124.0, 88.0, 220.0]);
    let row_bytes = w as usize * 4;
    let rows_per = ((conn.maximum_request_bytes() - 64) / row_bytes).clamp(1, h as usize);
    let mut y = 0;
    while y < h as usize {
        let n = rows_per.min(h as usize - y);
        let mut data = Vec::with_capacity(n * row_bytes);
        for yy in y..y + n {
            for x in 0..w as usize {
                let t = (x as f64 / w as f64 * 0.6 + (1.0 - yy as f64 / h as f64) * 0.4)
                    .clamp(0.0, 1.0);
                let dx = x as f64 / w as f64 - 0.85;
                let dy = yy as f64 / h as f64 - 0.1;
                let g = (1.0 - (dx * dx + dy * dy).sqrt() / 0.75).max(0.0).powi(2) * 0.22;
                let c: Vec<u8> = (0..3)
                    .map(|i| ((a[i] + (b[i] - a[i]) * t) * (1.0 - g) + glow[i] * g).round() as u8)
                    .collect();
                data.extend_from_slice(&[c[2], c[1], c[0], 0]);
            }
        }
        conn.put_image(
            xproto::ImageFormat::Z_PIXMAP,
            pixmap,
            gc,
            w as u16,
            n as u16,
            0,
            y as i16,
            0,
            depth,
            &data,
        )?;
        y += n;
    }
    conn.change_window_attributes(
        screen.root,
        &xproto::ChangeWindowAttributesAux::new().background_pixmap(pixmap),
    )?;
    conn.free_gc(gc)?;
    conn.free_pixmap(pixmap)?;
    conn.flush()?;
    Ok(())
}

/// Display numbers this process has claimed (other processes are caught by Xvnc itself).
static CLAIMED: Mutex<Vec<u32>> = Mutex::new(Vec::new());

/// Claims a display number with no X server on it, starting from a random point so separate
/// runtimes rarely race for the same one.
fn claim_display(skip: &[u32]) -> Option<u32> {
    let mut claimed = CLAIMED.lock().unwrap();
    let start = 40 + (uuid::Uuid::new_v4().as_u128() % 150) as u32;
    let n = (0..150).map(|i| 40 + (start - 40 + i) % 150).find(|n| {
        !claimed.contains(n)
            && !skip.contains(n)
            && !Path::new(&format!("/tmp/.X{n}-lock")).exists()
            && !Path::new(&format!("/tmp/.X11-unix/X{n}")).exists()
    })?;
    claimed.push(n);
    Some(n)
}

fn release_display(n: u32) {
    CLAIMED.lock().unwrap().retain(|x| *x != n);
}

/// Unix socket paths must stay short, so sockets live under the runtime directory.
fn socket_dir(dir: &Path) -> Result<PathBuf> {
    let candidate = dir.join("sock");
    let s = if candidate.join("rfb.sock").as_os_str().len() < 90 {
        candidate
    } else {
        let base = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .unwrap_or_else(std::env::temp_dir);
        use sha2::Digest;
        let h = hex::encode(&sha2::Sha256::digest(dir.to_string_lossy().as_bytes())[..6]);
        base.join(format!("bridge-desktop-{h}"))
    };
    std::fs::create_dir_all(&s)?;
    private(&s, 0o700);
    Ok(s)
}

fn connect(num: u32, cookie: &[u8], child: &mut Child) -> Result<RustConnection> {
    let path = format!("/tmp/.X11-unix/X{num}");
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Ok(Some(status)) = child.try_wait() {
            bail!("Xvnc exited ({status})");
        }
        if let Ok(stream) = std::os::unix::net::UnixStream::connect(&path) {
            let (stream, _) = DefaultStream::from_unix_stream(stream)?;
            match RustConnection::connect_to_stream_with_auth_info(
                stream,
                0,
                b"MIT-MAGIC-COOKIE-1".to_vec(),
                cookie.to_vec(),
            ) {
                Ok(c) => return Ok(c),
                Err(e) if Instant::now() > deadline => return Err(e.into()),
                Err(_) => {}
            }
        }
        if Instant::now() > deadline {
            bail!("Xvnc didn't open display :{num}");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Starts an app on the desktop in its own process group (so stopping takes its children too).
pub fn launch_app(display: &Display, mut cmd: Command) -> Result<u32> {
    // Apps' output goes to apps.log in the desktop folder (the last part is shown when an app
    // doesn't open a window).
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(display.dir.join("apps.log"))?;
    cmd.process_group(0)
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log);
    let child = spawn_owned(cmd)?;
    let pid = child.id();
    display.adopt(child);
    Ok(pid)
}
