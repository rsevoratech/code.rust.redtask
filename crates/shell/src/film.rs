//! The two processes for the video in front of the wallpaper: one shows it, the other gets a new one ready.
use crate::jobs::{Link, Msg};
use smooth_core::i18n::tr;
use smooth_platform::film::{self, Showing};
use smooth_platform::util::thread;
use std::io::{BufRead, BufReader};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

pub const PLAY: &str = "--film";
pub const MAKE: &str = "--film-make";

/// It lives for as long as somebody holds its input.
fn spawn(args: [&str; 3]) -> Option<Child> {
    let exe = std::env::current_exe().ok()?;
    Command::new(exe).args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(CREATE_NO_WINDOW.0).spawn().ok()
}

pub fn start(link: &Link, path: &str) -> Option<Child> {
    if !Path::new(path).is_file() {
        return None;
    }
    let mut p = spawn([PLAY, path, &std::process::id().to_string()])?;
    let (out, pid, link) = (p.stdout.take()?, p.id(), link.clone());
    thread("film", move || {
        for l in BufReader::new(out).lines().map_while(Result::ok) {
            if let Some(s) = Showing::of(&l) {
                link.send(Msg::Film(pid, s));
            }
        }
        // It has ended. If nobody wanted that, something is wrong with it.
        film::repaint();
        link.send(Msg::Film(pid, Showing::Failed));
    });
    Some(p)
}

/// Let the user choose a video, and make one of it that is cheap to play.
pub fn add(link: &Link) {
    let link = link.clone();
    thread("add film", move || {
        let Some(from) = crate::pick::file(tr("Video"), "*.mp4;*.mkv;*.mov;*.webm;*.avi;*.wmv;*.m4v") else { return };
        if Path::new(&from).parent() == Some(&film::folder()) {
            return link.send(Msg::FilmMade(Some(from)));
        }
        link.send(Msg::FilmBusy);
        let to = film::place(&film::folder(), &from).to_string_lossy().into_owned();
        let ok = spawn([MAKE, &from, &to]).is_some_and(|mut p| {
            // `wait` would let go of it.
            let _held = p.stdin.take();
            p.wait().is_ok_and(|s| s.success())
        });
        link.send(Msg::FilmMade(ok.then_some(to)));
    });
}
