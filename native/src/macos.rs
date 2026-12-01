//! The macOS backend: the main display, captured with `screencapture` and driven with Quartz
//! events. It needs Screen Recording and Accessibility permission for the runtime.
//!
//! This is the user's own screen, so every action asks first (once per conversation) and the
//! agent stops when the user moves the mouse. For accessibility trees and background control
//! of individual apps, Cua Driver plugs in as an MCP server (see native/README.md).

use crate::screen::Frame;
use anyhow::{Context, Result, bail};
use std::path::Path;

/// macOS virtual key code for an X11 keysym (US layout), and whether it needs Shift.
pub fn keycode(keysym: u32) -> Option<(u16, bool)> {
    let named = match keysym {
        0xff0d | 0xff8d => Some(36),          // Return, KP_Enter
        0xff09 => Some(48),                   // Tab
        0x20 => Some(49),                     // space
        0xff08 => Some(51),                   // BackSpace
        0xff1b => Some(53),                   // Escape
        0xffeb | 0xffec | 0xffe7 => Some(55), // Super / Meta → Command
        0xffe1 | 0xffe2 => Some(56),          // Shift
        0xffe9 | 0xffea => Some(58),          // Alt → Option
        0xffe3 | 0xffe4 => Some(59),          // Control
        0xffff => Some(117),                  // Delete (forward)
        0xff50 => Some(115),                  // Home
        0xff57 => Some(119),                  // End
        0xff55 => Some(116),                  // Page_Up
        0xff56 => Some(121),                  // Page_Down
        0xff51 => Some(123),                  // Left
        0xff53 => Some(124),                  // Right
        0xff54 => Some(125),                  // Down
        0xff52 => Some(126),                  // Up
        0xffbe..=0xffc9 => {
            // F1–F12
            const F: [u16; 12] = [122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111];
            Some(F[(keysym - 0xffbe) as usize])
        }
        _ => None,
    };
    if let Some(k) = named {
        return Some((k, false));
    }
    let c = char::from_u32(keysym)?;
    const PLAIN: &str = "asdfhgzxcv bqweryt123465=97-80]ou[ip lj'k;\\,/nm.";
    const SHIFTED: &str = "ASDFHGZXCV BQWERYT!@#$^%+(&_*)}OU{IP LJ\"K:|<?NM>";
    if let Some(i) = PLAIN.find(c).filter(|_| c != ' ') {
        return Some((i as u16, false));
    }
    if let Some(i) = SHIFTED.find(c).filter(|_| c != ' ') {
        return Some((i as u16, true));
    }
    match c {
        '`' => Some((50, false)),
        '~' => Some((50, true)),
        _ => None,
    }
}

/// Event flag for a modifier keysym (Shift, Control, Option, Command).
pub fn modifier_flag(keysym: u32) -> Option<u64> {
    match keysym {
        0xffe1 | 0xffe2 => Some(0x20000),
        0xffe3 | 0xffe4 => Some(0x40000),
        0xffe9 | 0xffea => Some(0x80000),
        0xffeb | 0xffec | 0xffe7 => Some(0x100000),
        _ => None,
    }
}

#[cfg(target_os = "macos")]
mod ffi {
    use std::ffi::c_void;
    #[repr(C)]
    #[derive(Clone, Copy, Debug)]
    pub struct CGPoint {
        pub x: f64,
        pub y: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy, Debug)]
    pub struct CGSize {
        pub width: f64,
        pub height: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy, Debug)]
    pub struct CGRect {
        pub origin: CGPoint,
        pub size: CGSize,
    }
    pub type CGEventRef = *mut c_void;
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        pub fn CGMainDisplayID() -> u32;
        pub fn CGDisplayBounds(display: u32) -> CGRect;
        pub fn CGEventCreate(source: *const c_void) -> CGEventRef;
        pub fn CGEventGetLocation(e: CGEventRef) -> CGPoint;
        pub fn CGEventCreateMouseEvent(
            source: *const c_void,
            kind: u32,
            pos: CGPoint,
            button: u32,
        ) -> CGEventRef;
        pub fn CGEventCreateKeyboardEvent(
            source: *const c_void,
            key: u16,
            down: bool,
        ) -> CGEventRef;
        pub fn CGEventCreateScrollWheelEvent2(
            source: *const c_void,
            units: u32,
            count: u32,
            w1: i32,
            w2: i32,
            w3: i32,
        ) -> CGEventRef;
        pub fn CGEventKeyboardSetUnicodeString(e: CGEventRef, len: usize, s: *const u16);
        pub fn CGEventSetFlags(e: CGEventRef, flags: u64);
        pub fn CGEventSetIntegerValueField(e: CGEventRef, field: u32, value: i64);
        pub fn CGEventPost(tap: u32, e: CGEventRef);
        pub fn CGPreflightScreenCaptureAccess() -> bool;
    }
    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        pub fn AXIsProcessTrusted() -> u8;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        pub fn CFRelease(cf: *const c_void);
    }
}

/// The main display, in points (the coordinates mouse events use).
pub struct Screen {
    pub w: u32,
    pub h: u32,
    origin: (f64, f64),
    /// Where the agent last left the pointer, to notice when the user takes the mouse.
    last: std::sync::Mutex<Option<(i32, i32)>>,
}

/// Why the agent can't use this Mac's screen yet, if it can't.
pub fn blocker() -> Option<String> {
    #[cfg(target_os = "macos")]
    unsafe {
        if !ffi::CGPreflightScreenCaptureAccess() {
            return Some("Allow Bridge Native in System Settings → Privacy & Security → Screen & System Audio Recording, then restart it (bridge service restart).".into());
        }
        if ffi::AXIsProcessTrusted() == 0 {
            return Some("Allow Bridge Native in System Settings → Privacy & Security → Accessibility, so it can use the mouse and keyboard.".into());
        }
        None
    }
    #[cfg(not(target_os = "macos"))]
    Some("macOS only".into())
}

impl Screen {
    pub fn open() -> Result<Screen> {
        #[cfg(target_os = "macos")]
        unsafe {
            let b = ffi::CGDisplayBounds(ffi::CGMainDisplayID());
            Ok(Screen {
                w: b.size.width as u32,
                h: b.size.height as u32,
                origin: (b.origin.x, b.origin.y),
                last: Default::default(),
            })
        }
        #[cfg(not(target_os = "macos"))]
        bail!("macOS only")
    }

    /// A screenshot of the main display, scaled to points so pixels match mouse coordinates.
    pub fn capture(&self, scratch: &Path) -> Result<Frame> {
        std::fs::create_dir_all(scratch)?;
        let file = scratch.join(format!("screen-{}.bmp", uuid::Uuid::new_v4().simple()));
        let status = std::process::Command::new("/usr/sbin/screencapture")
            .args(["-x", "-t", "bmp", "-D", "1"])
            .arg(&file)
            .status()
            .context("run screencapture")?;
        let bytes = std::fs::read(&file);
        let _ = std::fs::remove_file(&file);
        if !status.success() {
            bail!("screencapture failed; allow Screen Recording for Bridge Native");
        }
        let f = Frame::from_bmp(&bytes.context("read the screenshot")?)?;
        Ok(if f.w != self.w || f.h != self.h {
            f.resized(self.w, self.h)
        } else {
            f
        })
    }

    pub fn pointer(&self) -> (i32, i32) {
        #[cfg(target_os = "macos")]
        unsafe {
            let e = ffi::CGEventCreate(std::ptr::null());
            let p = ffi::CGEventGetLocation(e);
            ffi::CFRelease(e);
            ((p.x - self.origin.0) as i32, (p.y - self.origin.1) as i32)
        }
        #[cfg(not(target_os = "macos"))]
        (0, 0)
    }

    /// Fails when the user moved the mouse since the agent last used it.
    pub fn check_user_idle(&self) -> Result<()> {
        let last = *self.last.lock().unwrap();
        if let Some((x, y)) = last {
            let (px, py) = self.pointer();
            if (px - x).abs() > 3 || (py - y).abs() > 3 {
                *self.last.lock().unwrap() = None;
                bail!(
                    "you moved the mouse, so the agent stopped to stay out of your way; it can continue when you're done"
                );
            }
        }
        Ok(())
    }

    #[allow(unused_variables)]
    fn post_mouse(&self, kind: u32, x: i32, y: i32, button: u32, clicks: i64) {
        #[cfg(target_os = "macos")]
        unsafe {
            let p = ffi::CGPoint {
                x: x as f64 + self.origin.0,
                y: y as f64 + self.origin.1,
            };
            let e = ffi::CGEventCreateMouseEvent(std::ptr::null(), kind, p, button);
            if clicks > 1 {
                ffi::CGEventSetIntegerValueField(e, 1, clicks);
            }
            ffi::CGEventPost(0, e);
            ffi::CFRelease(e);
        }
        *self.last.lock().unwrap() = Some((x, y));
    }

    pub fn move_to(&self, x: i32, y: i32) -> Result<()> {
        self.post_mouse(5, x, y, 0, 0);
        Ok(())
    }

    /// `button`: 1 left, 2 middle, 3 right (X11 numbering).
    pub fn click(&self, x: i32, y: i32, button: u8, count: u32) -> Result<()> {
        let (down, up, b) = match button {
            3 => (3, 4, 1),
            2 => (25, 26, 2),
            _ => (1, 2, 0),
        };
        self.move_to(x, y)?;
        std::thread::sleep(std::time::Duration::from_millis(40));
        for i in 1..=count.max(1) as i64 {
            self.post_mouse(down, x, y, b, i);
            std::thread::sleep(std::time::Duration::from_millis(30));
            self.post_mouse(up, x, y, b, i);
        }
        Ok(())
    }

    pub fn button(&self, x: i32, y: i32, down: bool) -> Result<()> {
        self.post_mouse(if down { 1 } else { 2 }, x, y, 0, 1);
        Ok(())
    }

    pub fn drag_to(&self, x: i32, y: i32) -> Result<()> {
        self.post_mouse(6, x, y, 0, 1);
        Ok(())
    }

    #[allow(unused_variables)]
    pub fn scroll(&self, x: i32, y: i32, dx: i32, dy: i32) -> Result<()> {
        self.move_to(x, y)?;
        #[cfg(target_os = "macos")]
        unsafe {
            // Lines; positive is up / left in Quartz, the opposite of X11 wheel buttons.
            let e = ffi::CGEventCreateScrollWheelEvent2(std::ptr::null(), 1, 2, -dy, -dx, 0);
            ffi::CGEventPost(0, e);
            ffi::CFRelease(e);
        }
        Ok(())
    }

    #[allow(unused_variables)]
    fn key(&self, code: u16, down: bool, flags: u64, text: Option<&[u16]>) {
        #[cfg(target_os = "macos")]
        unsafe {
            let e = ffi::CGEventCreateKeyboardEvent(std::ptr::null(), code, down);
            if flags != 0 {
                ffi::CGEventSetFlags(e, flags);
            }
            if let Some(t) = text {
                ffi::CGEventKeyboardSetUnicodeString(e, t.len(), t.as_ptr());
            }
            ffi::CGEventPost(0, e);
            ffi::CFRelease(e);
        }
    }

    /// A combination such as Command+s (keysyms, modifiers first).
    pub fn combo(&self, keysyms: &[u32]) -> Result<()> {
        let mut flags = 0u64;
        let mut keys = Vec::new();
        for ks in keysyms {
            if let Some(f) = modifier_flag(*ks) {
                flags |= f;
                continue;
            }
            let (code, shift) = keycode(*ks).with_context(|| format!("no key for {ks:#x}"))?;
            if shift {
                flags |= 0x20000;
            }
            keys.push(code);
        }
        for k in &keys {
            self.key(*k, true, flags, None);
            self.key(*k, false, flags, None);
        }
        Ok(())
    }

    /// Types any text (including emoji and accents) as Unicode key events.
    pub fn type_text(&self, text: &str) -> Result<()> {
        for ch in text.chars() {
            let mut buf = [0u16; 2];
            let units = ch.encode_utf16(&mut buf);
            self.key(0, true, 0, Some(units));
            self.key(0, false, 0, Some(units));
            std::thread::sleep(std::time::Duration::from_millis(6));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keysyms_map_to_mac_keys() {
        assert_eq!(keycode('s' as u32), Some((1, false)));
        assert_eq!(keycode('S' as u32), Some((1, true)));
        assert_eq!(keycode('1' as u32), Some((18, false)));
        assert_eq!(keycode('!' as u32), Some((18, true)));
        assert_eq!(keycode(0xff0d), Some((36, false)));
        assert_eq!(keycode(0xffbe), Some((122, false)));
        assert_eq!(keycode('/' as u32), Some((44, false)));
        assert_eq!(modifier_flag(0xffeb), Some(0x100000));
        assert_eq!(keycode(0x1000e9), None);
    }
}
