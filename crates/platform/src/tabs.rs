//! The tabs of Edge. Windows has them in its own Alt+Tab; whoever replaces that has to ask the browser.
//! They are asked for when they are about to be shown, and never kept anywhere but in memory.
use crate::Post;
use std::collections::HashMap;
use std::sync::mpsc::{channel, Sender};
use windows::core::*;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::*;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tab {
    pub title: String,
    /// The one that is showing.
    pub on: bool,
    /// Nobody has used it for so long that the browser has taken it out of memory.
    pub asleep: bool,
}
pub type Tabs = HashMap<isize, Vec<Tab>>;

#[derive(Clone, Debug)]
pub enum Cmd {
    /// What do these windows have open?
    Look(Vec<isize>),
    /// Go to a tab: the window, which one it was, and what it was called.
    Show(isize, usize, String),
}

/// A browser that is known to say what tabs it has.
pub fn has_tabs(exe: &str) -> bool {
    exe.rsplit(['\\', '/']).next().is_some_and(|n| n.eq_ignore_ascii_case("msedge.exe"))
}

/// Edge says more than the title: `News - Discarded - Memory usage - 36.8 MB`. What it has added in another language stays.
fn read(name: &str) -> (&str, bool) {
    const ASLEEP: [&str; 2] = ["Discarded", "Sleeping"];
    const MORE: [&str; 5] = ["Pinned", "Audio playing", "Audio muted", "Memory usage", "High memory usage"];
    let (mut title, mut asleep) = (name, false);
    while let Some((rest, last)) = title.rsplit_once(" - ") {
        let size = last.starts_with(|c: char| c.is_ascii_digit()) && last.ends_with('B') && MORE[3..].iter().any(|m| rest.ends_with(&format!(" - {m}")));
        if !size && !MORE.contains(&last) && !ASLEEP.contains(&last) {
            break;
        }
        asleep |= ASLEEP.contains(&last);
        title = rest;
    }
    (title, asleep)
}

/// Which tab is meant, now that some may have come, gone or moved since the list was made.
pub fn find(now: &[Tab], at: usize, title: &str) -> Option<usize> {
    let same = |i: &usize| now[*i].title == title;
    Some(at).filter(|i| *i < now.len() && same(i)).or_else(|| (0..now.len()).filter(same).min_by_key(|i| i.abs_diff(at)))
}

struct Asker {
    ui: IUIAutomation,
    strip: IUIAutomationCondition,
    tab: IUIAutomationCondition,
    /// Everything of interest comes along with the answer, instead of one question for each thing.
    along: IUIAutomationCacheRequest,
    /// Looking for the row of tabs means going through the whole window, so that is done once.
    strips: HashMap<isize, IUIAutomationElement>,
}
impl Asker {
    fn new() -> Result<Asker> {
        unsafe {
            let ui: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
            // A browser that hangs must not hold us up for long.
            if let Ok(u) = ui.cast::<IUIAutomation2>() {
                let _ = u.SetConnectionTimeout(1000);
                let _ = u.SetTransactionTimeout(1500);
            }
            let class = |s: &str| ui.CreatePropertyCondition(UIA_ClassNamePropertyId, &VARIANT::from(BSTR::from(s)));
            let along = ui.CreateCacheRequest()?;
            along.AddProperty(UIA_NamePropertyId)?;
            along.AddProperty(UIA_SelectionItemIsSelectedPropertyId)?;
            let (strip, tab) = (class("EdgeTabContainerImpl")?, class("EdgeTab")?);
            Ok(Asker { strip, tab, along, strips: HashMap::new(), ui })
        }
    }
    fn elements(&mut self, h: isize) -> Result<Vec<IUIAutomationElement>> {
        unsafe {
            // Known from before, if it is still there.
            if let Some(v) = self.strips.get(&h).and_then(|s| self.inside(s).ok()).filter(|v| !v.is_empty()) {
                return Ok(v);
            }
            self.strips.remove(&h);
            let s = self.ui.ElementFromHandle(HWND(h as _))?.FindFirst(TreeScope_Descendants, &self.strip)?;
            let v = self.inside(&s)?;
            self.strips.insert(h, s);
            Ok(v)
        }
    }
    fn inside(&self, strip: &IUIAutomationElement) -> Result<Vec<IUIAutomationElement>> {
        unsafe {
            // Groups of tabs have a place of their own in it.
            let all = strip.FindAllBuildCache(TreeScope_Descendants, &self.tab, &self.along)?;
            (0..all.Length()?).map(|i| all.GetElement(i)).collect()
        }
    }
    fn tab(e: &IUIAutomationElement) -> Tab {
        unsafe {
            let on = e.GetCachedPropertyValue(UIA_SelectionItemIsSelectedPropertyId).ok().and_then(|v| bool::try_from(&v).ok());
            let name = e.CachedName().map(|n| n.to_string()).unwrap_or_default();
            let (title, asleep) = read(&name);
            Tab { title: title.into(), on: on.unwrap_or(false), asleep }
        }
    }
    fn look(&mut self, all: &[isize]) -> Tabs {
        self.strips.retain(|h, _| all.contains(h));
        all.iter().filter_map(|h| Some((*h, self.elements(*h).ok()?.iter().map(Self::tab).collect()))).collect()
    }
    fn show(&mut self, h: isize, at: usize, title: &str) -> Result<()> {
        let v = self.elements(h)?;
        let now: Vec<Tab> = v.iter().map(Self::tab).collect();
        let Some(i) = find(&now, at, title) else { return Ok(()) };
        unsafe { v[i].GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)?.Select() }
    }
}

pub fn start(post: Post<Tabs>) -> Sender<Cmd> {
    let (tx, rx) = channel();
    crate::util::thread("tabs", move || {
        let mut asker = None;
        while let Ok(c) = rx.recv() {
            if asker.is_none() {
                asker = Asker::new().ok();
            }
            let Some(a) = &mut asker else { continue };
            match c {
                Cmd::Look(all) => post(a.look(&all)),
                Cmd::Show(h, at, title) => {
                    let _ = a.show(h, at, &title);
                }
            }
        }
    });
    tx
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_tab_that_was_meant_is_found_again() {
        let tabs = |s: &str| s.chars().map(|c| Tab { title: c.to_string(), ..Default::default() }).collect::<Vec<_>>();
        assert_eq!(find(&tabs("abc"), 1, "b"), Some(1));
        // One before it was closed.
        assert_eq!(find(&tabs("bc"), 1, "b"), Some(0));
        // Several of the same name: the nearest.
        assert_eq!(find(&tabs("xaxbx"), 3, "x"), Some(2));
        // It is gone: rather nothing than another one.
        assert_eq!((find(&tabs("ac"), 1, "b"), find(&[], 0, "b")), (None, None));
    }
    #[test]
    fn only_the_title_is_shown() {
        assert_eq!(read("News - The Paper - Discarded - Memory usage - 36.8 MB"), ("News - The Paper", true));
        assert_eq!(read("Song - Audio playing - High memory usage - 1.2 GB"), ("Song", false));
        assert_eq!((read("Mail - Pinned"), read("Mail - Pinned - Sleeping")), (("Mail", false), ("Mail", true)));
        // These belong to the title.
        for t in ["", "Mail", "A - B", "Disk - 36.8 MB", "Sleeping", "Why memory is Discarded", "Sleeping - a guide"] {
            assert_eq!(read(t), (t, false));
        }
    }
    #[test]
    fn only_edge_is_asked() {
        assert!(has_tabs(r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe") && has_tabs("MSEDGE.EXE"));
        assert!(!has_tabs(r"C:\Windows\explorer.exe") && !has_tabs(r"C:\msedge.exe\other.exe") && !has_tabs(""));
    }
}
