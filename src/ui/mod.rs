//! What Skyshot shows, drawn into plain pixel buffers: the same on every system. The windows
//! that put these pictures on screen are the platform's (src/win, src/mac).

pub mod anim;
pub mod devices;
pub mod hand;
pub mod history;
pub mod lit;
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
pub mod signal;
pub mod stitch;
pub mod thumb;
pub mod trail;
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
        // (the Mac App Store build: docs/MAC-APP-STORE.md)
        cfg!(feature = "appstore")
    }
}

/// Shortcut names as this system writes them: "Ctrl+C" on Windows, "⌘C" on a Mac (and
/// "Alt+drag", "⌥drag"; "Ctrl+Shift+P", "⇧⌘P").
pub fn keys(s: &str) -> String {
    if cfg!(target_os = "macos") || mac_look() {
        mac_keys_in(s)
    } else {
        s.to_string()
    }
}

/// For promotional pictures of the Mac made on Windows: `SKYSHOT_MAC_LOOK=1` in test mode
/// writes shortcuts the Mac's way (⌘C, ⇧⌘P) in self-test renders and films. A real copy of
/// Skyshot never reads it: outside test mode this is always false.
fn mac_look() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::test_mode() && std::env::var("SKYSHOT_MAC_LOOK").map(|v| v == "1").unwrap_or(false))
}

/// Every shortcut in a text written the Mac's way ("Copy (Ctrl+C)" is "Copy (⌘C)"): a tooltip
/// says its shortcut at the end of a sentence, where `mac_keys` on the whole of it changed
/// nothing. A shortcut is Ctrl, Alt or Shift joined by plus signs to a key (a word or one sign);
/// one that begins with another name ("Win+Alt+V") is left as it is.
pub fn mac_keys_in(s: &str) -> String {
    const MODS: [&str; 3] = ["Ctrl+", "Alt+", "Shift+"];
    let mut out = String::new();
    let mut rest = s;
    let mut prev: Option<char> = None;
    while !rest.is_empty() {
        let starts = MODS.iter().any(|m| rest.starts_with(m)) && !prev.is_some_and(|c| c.is_alphanumeric() || c == '+');
        if starts {
            let mut end = 0;
            while let Some(m) = MODS.iter().find(|m| rest[end..].starts_with(**m)) {
                end += m.len();
            }
            let tail = &rest[end..];
            let key_len = match tail.chars().next() {
                Some(c) if c.is_alphanumeric() => tail.find(|c: char| !c.is_alphanumeric()).unwrap_or(tail.len()),
                Some(c) if !c.is_whitespace() && c != ')' => c.len_utf8(),
                _ => 0,
            };
            if key_len > 0 {
                let chunk = &rest[..end + key_len];
                out.push_str(&mac_keys(chunk));
                prev = chunk.chars().last();
                rest = &rest[end + key_len..];
                continue;
            }
        }
        let c = rest.chars().next().unwrap_or(' ');
        out.push(c);
        prev = Some(c);
        rest = &rest[c.len_utf8()..];
    }
    out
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
        // (in a sentence, as a tooltip says it)
        use super::mac_keys_in;
        assert_eq!(mac_keys_in("Delay capture: takes the area again after 3, 5 or 10 s (Ctrl+D)"), "Delay capture: takes the area again after 3, 5 or 10 s (⌘D)");
        assert_eq!(mac_keys_in("Save as PDF (Ctrl+Shift+P)"), "Save as PDF (⇧⌘P)");
        assert_eq!(mac_keys_in("Ctrl+C"), "⌘C");
        assert_eq!(mac_keys_in("Alt+drag to move it"), "⌥drag to move it");
        assert_eq!(mac_keys_in("Win+Alt+V and Ctrl+Z"), "Win+Alt+V and ⌘Z");
        assert_eq!(mac_keys_in("Size (drag, or use the mouse wheel)"), "Size (drag, or use the mouse wheel)");
    }
}
