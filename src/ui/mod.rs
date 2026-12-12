//! What Skyshot shows, drawn into plain pixel buffers: the same on every system. The windows
//! that put these pictures on screen are the platform's (src/win, src/mac).

pub mod anim;
pub mod devices;
pub mod hand;
pub mod history;
pub mod note;
pub mod overlay;
pub mod panel;
pub mod pick;
pub mod pin;
pub mod preview;
pub mod print;
pub mod private;
pub mod recpill;
pub mod settings;
pub mod setlive;
pub mod welcome;
pub mod words;
pub mod setup;
pub mod stitch;
pub mod thumb;
pub mod trim;
pub mod update;

/// This copy came from the Microsoft Store: the Store keeps it up to date, so nothing offers
/// to look for updates on GitHub. (Only on Windows; a Mac copy is never a Store package yet.)
pub fn store_copy() -> bool {
    #[cfg(windows)]
    {
        // (`SKYSHOT_STORE` in test mode: a render of how a Store copy looks)
        crate::packaged() || crate::test_env("SKYSHOT_STORE").is_some()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Shortcut names as this system writes them: "Ctrl+C" on Windows, "⌘C" on a Mac (and
/// "Alt+drag", "⌥drag"; "Ctrl+Shift+P", "⇧⌘P").
pub fn keys(s: &str) -> String {
    if cfg!(target_os = "macos") {
        mac_keys(s)
    } else {
        s.to_string()
    }
}

/// A shortcut written the Mac's way: its symbols in Apple's order (Option, Shift, Command)
/// and the key straight after them, with no plus signs ("Ctrl+Shift+P" was "⌘Shift+P").
pub fn mac_keys(s: &str) -> String {
    let parts: Vec<&str> = s.split('+').collect();
    let (mods, key) = parts.split_at(parts.len().saturating_sub(1));
    if mods.iter().any(|m| !matches!(*m, "Ctrl" | "Alt" | "Shift")) {
        return s.to_string();
    }
    let has = |m: &str| mods.contains(&m);
    let mut out = String::new();
    for (name, sym) in [("Alt", "⌥"), ("Shift", "⇧"), ("Ctrl", "⌘")] {
        if has(name) {
            out.push_str(sym);
        }
    }
    out + key.first().copied().unwrap_or("")
}

#[cfg(test)]
mod key_tests {
    #[test]
    fn mac_shortcuts_use_apples_symbols_in_apples_order() {
        use super::mac_keys;
        assert_eq!(mac_keys("Ctrl+C"), "⌘C");
        assert_eq!(mac_keys("Ctrl+Shift+P"), "⇧⌘P");
        assert_eq!(mac_keys("Alt+drag"), "⌥drag");
        assert_eq!(mac_keys("Ctrl+drag"), "⌘drag");
        assert_eq!(mac_keys("Ctrl+Alt+Shift+F"), "⌥⇧⌘F");
        assert_eq!(mac_keys("Esc"), "Esc");
        assert_eq!(mac_keys("Win+Alt+V"), "Win+Alt+V");
    }
}
