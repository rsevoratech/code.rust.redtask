//! The pop-ups with which Windows shows notifications. Red Task shows the same ones, so it can switch them off: app by app,
//! because without notifications altogether there would be nothing to show. What was set before is written down first and
//! comes back when Red Task ends, whatever makes it end.
use crate::util::{data_dir, reg_delete, reg_keys, reg_set_u32, reg_u32};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use windows::Win32::System::Registry::HKEY_CURRENT_USER;

const SETTINGS: &str = r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings";
const SHOW: &str = "ShowBanner";
/// An alarm goes on until somebody presses a button, and that is on the pop-up.
const NEEDED: &str = "Microsoft.WindowsAlarms";

/// What each app that was changed had before; `None`: nothing, which means that it shows them.
type Before = BTreeMap<String, Option<u32>>;

struct Banners {
    settings: String,
    notes: PathBuf,
}
impl Banners {
    fn real() -> Banners {
        Banners { settings: SETTINGS.into(), notes: data_dir().join("banners.json") }
    }
    fn key(&self, id: &str) -> String {
        format!(r"{}\{id}", self.settings)
    }
    /// The apps Windows knows. An id with a `\` in it is a key in a key.
    fn apps(&self, within: &str, out: &mut Vec<String>) {
        for k in reg_keys(HKEY_CURRENT_USER, &if within.is_empty() { self.settings.clone() } else { self.key(within) }) {
            let id = if within.is_empty() { k } else { format!(r"{within}\{k}") };
            let n = out.len();
            self.apps(&id, out);
            if out.len() == n {
                out.push(id);
            }
        }
    }
    fn hide(&self, more: &[String]) {
        let mut before: Before = smooth_core::store::load(&self.notes);
        let mut all = vec![];
        self.apps("", &mut all);
        all.extend(more.iter().filter(|i| !i.is_empty()).cloned());
        let mut new = vec![];
        for id in all {
            let was = reg_u32(HKEY_CURRENT_USER, &self.key(&id), SHOW);
            // Those that were off already stay as they are, and so do those somebody has switched on again since.
            if was != Some(0) && !before.contains_key(&id) && !id.starts_with(NEEDED) {
                before.insert(id.clone(), was);
                new.push(id);
            }
        }
        // Nothing is changed that could not be undone.
        if new.is_empty() || smooth_core::store::save(&self.notes, &before).is_err() {
            return;
        }
        for id in new {
            let _ = reg_set_u32(HKEY_CURRENT_USER, &self.key(&id), SHOW, 0);
        }
    }
    fn give_back(&self) {
        if !Path::exists(&self.notes) {
            return;
        }
        for (id, was) in smooth_core::store::load::<Before>(&self.notes) {
            let key = self.key(&id);
            if reg_u32(HKEY_CURRENT_USER, &key, SHOW) != Some(0) {
                continue;
            }
            match was {
                Some(v) => drop(reg_set_u32(HKEY_CURRENT_USER, &key, SHOW, v)),
                None => reg_delete(HKEY_CURRENT_USER, &key, SHOW),
            }
        }
        let _ = std::fs::remove_file(&self.notes);
    }
}

/// No pop-ups from Windows any more, from any app it knows nor from these.
pub fn hide(more: &[String]) {
    Banners::real().hide(more);
}
/// As it was before.
pub fn give_back() {
    Banners::real().give_back();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::reg_delete_tree;
    #[test]
    fn everything_comes_back() {
        let name = format!("RedTask-test-{}", std::process::id());
        let dir = std::env::temp_dir().join(&name);
        let b = Banners { settings: format!(r"Software\{name}"), notes: dir.join("banners.json") };
        let set = |id: &str, v: u32| reg_set_u32(HKEY_CURRENT_USER, &b.key(id), SHOW, v).unwrap();
        let get = |id: &str| reg_u32(HKEY_CURRENT_USER, &b.key(id), SHOW);
        let clock = format!("{NEEDED}_x!App");
        set("on", 1);
        set("off", 0);
        set(r"{1}\in\side.exe", 1);
        set(&clock, 1);
        reg_set_u32(HKEY_CURRENT_USER, &b.key("bare"), "Other", 7).unwrap();
        b.hide(&["new".into(), String::new()]);
        assert_eq!((get("on"), get("off"), get(r"{1}\in\side.exe"), get("bare"), get("new")), (Some(0), Some(0), Some(0), Some(0), Some(0)));
        assert_eq!((get(&clock), get("{1}")), (Some(1), None));
        // Somebody wants one of them after all.
        set("on", 1);
        b.hide(&[]);
        assert_eq!(get("on"), Some(1));
        // Once more, as after a crash: what was written down first counts.
        set("on", 0);
        b.hide(&[]);
        b.give_back();
        assert_eq!((get("on"), get("off"), get(r"{1}\in\side.exe"), get("bare"), get("new")), (Some(1), Some(0), Some(1), None, None));
        assert!(!b.notes.exists());
        // Without notes there is nothing to undo.
        b.give_back();
        assert_eq!(get("off"), Some(0));
        reg_delete_tree(HKEY_CURRENT_USER, &b.settings);
        let _ = std::fs::remove_dir_all(dir);
    }
}
