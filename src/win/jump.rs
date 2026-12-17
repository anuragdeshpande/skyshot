//! The Jump list: the tasks shown when Skyshot is right-clicked in the taskbar or the Start
//! menu (Capture, Record video, Record GIF, Copy text, Whole page). Each starts skyshot.exe
//! with `--do <task>`; a Skyshot that already runs is handed the task (as a shortcut would
//! press it), otherwise this one starts as usual and then does it.

use crate::ui::panel::{ACT_AREA, ACT_TEXT, ACT_VIDEO};

/// The ids past the panel's actions that the tray window hears as WM_HOTKEY (less one), for
/// tasks that have no shortcut of their own.
pub const DO_GIF: usize = 100;
pub const DO_PAGE: usize = 101;

/// The tasks, in the order of the list: the word after `--do`, and what the list shows.
pub const TASKS: [(&str, &str); 5] = [
    ("capture", "Capture"),
    ("video", "Record video"),
    ("gif", "Record GIF"),
    ("text", "Copy text"),
    ("page", "Whole page"),
];

/// What `--do <word>` asks for, as the action the tray window does (`WM_HOTKEY` with this
/// plus one). None for a word that is not a task.
pub fn task(word: &str) -> Option<usize> {
    match word {
        "capture" => Some(ACT_AREA),
        "video" => Some(ACT_VIDEO),
        "gif" => Some(DO_GIF),
        "text" => Some(ACT_TEXT),
        "page" => Some(DO_PAGE),
        _ => None,
    }
}

/// Builds the list for this program (the running exe: an installed copy, the Store's or a
/// portable one). Takes some milliseconds of COM, so it runs aside; failing, it says nothing:
/// the list is a convenience.
pub fn set_aside() {
    let Ok(exe) = std::env::current_exe() else { return };
    let _ = std::thread::Builder::new().name("jump list".into()).spawn(move || unsafe {
        let _ = build(&exe);
    });
}

/// Takes the list away (Skyshot is uninstalled).
pub fn clear() {
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::{DestinationList, ICustomDestinationList};
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        if let Ok(list) = CoCreateInstance::<_, ICustomDestinationList>(&DestinationList, None, CLSCTX_INPROC_SERVER) {
            let _ = list.DeleteList(None);
        }
    }
}

unsafe fn build(exe: &std::path::Path) -> windows::core::Result<()> {
    use windows::core::{Interface, HSTRING};
    use windows::core::PROPVARIANT;
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::Common::{IObjectArray, IObjectCollection};
    use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, PROPERTYKEY};
    use windows::Win32::UI::Shell::{DestinationList, EnumerableObjectCollection, ICustomDestinationList, IShellLinkW, ShellLink};

    // The title of a task (System.Title).
    const TITLE: PROPERTYKEY = PROPERTYKEY { fmtid: windows::core::GUID::from_u128(0xF29F85E0_4FF9_1068_AB91_08002B27B3D9), pid: 2 };

    let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    let list: ICustomDestinationList = CoCreateInstance(&DestinationList, None, CLSCTX_INPROC_SERVER)?;
    let mut slots = 0u32;
    let _removed: IObjectArray = list.BeginList(&mut slots)?;
    let tasks: IObjectCollection = CoCreateInstance(&EnumerableObjectCollection, None, CLSCTX_INPROC_SERVER)?;
    let exe = HSTRING::from(exe.as_os_str());
    for (word, title) in TASKS {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&exe)?;
        link.SetArguments(&HSTRING::from(format!("--do {word}")))?;
        link.SetIconLocation(&exe, 0)?;
        link.SetDescription(&HSTRING::from(title))?;
        let store: IPropertyStore = link.cast()?;
        store.SetValue(&TITLE, &PROPVARIANT::from(title))?;
        store.Commit()?;
        tasks.AddObject(&link)?;
    }
    list.AddUserTasks(&tasks.cast::<IObjectArray>()?)?;
    list.CommitList()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_task_of_the_list_is_understood() {
        let ids: Vec<_> = TASKS.iter().map(|(w, _)| task(w).expect(w)).collect();
        assert_eq!(ids, vec![ACT_AREA, ACT_VIDEO, DO_GIF, ACT_TEXT, DO_PAGE]);
        // (each one different, and none taken by a shortcut's id)
        let mut d = ids.clone();
        d.sort();
        d.dedup();
        assert_eq!(d.len(), ids.len());
        assert!(DO_GIF > crate::config::HOTKEYS && DO_PAGE > crate::config::HOTKEYS);
    }

    #[test]
    fn other_words_are_no_task() {
        for w in ["", "Capture", "record", "--capture", "gif "] {
            assert_eq!(task(w), None, "{w:?}");
        }
    }

    #[test]
    fn the_names_are_the_app_s_own() {
        let names: Vec<_> = TASKS.iter().map(|(_, n)| *n).collect();
        assert_eq!(names, ["Capture", "Record video", "Record GIF", "Copy text", "Whole page"]);
    }
}
