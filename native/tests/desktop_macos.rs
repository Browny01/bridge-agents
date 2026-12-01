//! macOS: the main display through screencapture and Quartz events. GitHub's runners usually
//! lack the Screen Recording and Accessibility grants, so the test reports the blocker and
//! checks what it can; with the grants it captures the screen and reads the pointer.
#![cfg(target_os = "macos")]

use bridge_native::desktop::support;
use bridge_native::macos::{Screen, blocker};

#[test]
fn main_display_backend_links_and_reports_permissions() {
    let s = support();
    assert_eq!(s["backend"], "macos");
    assert_eq!(s["live"], false);
    let screen = Screen::open().expect("main display");
    assert!(screen.w > 0 && screen.h > 0);
    let _ = screen.pointer();
    match blocker() {
        Some(why) => eprintln!("not permitted here: {why}"),
        None => {
            let dir = tempfile::tempdir().unwrap();
            let f = screen.capture(dir.path()).expect("capture");
            assert_eq!((f.w, f.h), (screen.w, screen.h));
            eprintln!("captured {}×{}", f.w, f.h);
        }
    }
    // Input is only sent when asked for explicitly (it would move the runner's mouse).
    if std::env::var_os("BRIDGE_MAC_INPUT_TEST").is_some() {
        let (x, y) = screen.pointer();
        screen.move_to(x + 1, y).unwrap();
        screen.click(x, y, 1, 1).unwrap();
        screen.scroll(x, y, 0, 1).unwrap();
        screen.combo(&[0xffe1]).unwrap();
        screen.type_text("a").unwrap();
    }
}
