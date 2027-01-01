//! A silent video in front of the wallpaper, behind the icons of the desktop.
//!
//! It runs in a process of its own (`play`), so that nothing that goes wrong with it reaches the bar, and so that its memory is
//! given back. The wallpaper itself is never touched: when the window of the video goes, the picture is simply there again.
//! `make` turns any video into one that is cheap to play.
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::SeqCst};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D10::ID3D10Multithread;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::*;
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::System::SystemServices::GUID_CONSOLE_DISPLAY_STATE;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// What the video is doing. As a word it goes from its process to the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Showing {
    Nothing,
    Playing,
    /// Something is in front of it, or nobody is looking.
    Resting,
    Battery,
    Failed,
}
impl Showing {
    pub fn word(self) -> &'static str {
        match self {
            Showing::Nothing => "nothing",
            Showing::Playing => "playing",
            Showing::Resting => "resting",
            Showing::Battery => "battery",
            Showing::Failed => "failed",
        }
    }
    pub fn of(word: &str) -> Option<Showing> {
        [Showing::Nothing, Showing::Playing, Showing::Resting, Showing::Battery, Showing::Failed].into_iter().find(|s| s.word() == word.trim())
    }
}

pub fn folder() -> PathBuf {
    crate::util::data_dir().join("films")
}
/// The videos that are ready to be shown.
pub fn choices() -> Vec<String> {
    let mut v: Vec<_> = std::fs::read_dir(folder()).into_iter().flatten().flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("mp4")) && !half(p)).collect();
    v.sort();
    v.into_iter().map(|p| p.to_string_lossy().into_owned()).collect()
}
/// One that is still being made, or never got finished.
fn half(p: &Path) -> bool {
    p.to_string_lossy().ends_with(".part.mp4")
}
/// Where a video goes once it is ready; never the place of another one.
pub fn place(dir: &Path, source: &str) -> PathBuf {
    let stem = crate::util::file_stem(source);
    (1..).map(|n| dir.join(if n == 1 { format!("{stem}.mp4") } else { format!("{stem} {n}.mp4") })).find(|p| !p.exists()).unwrap()
}

// Getting a video ready.

const RATE: u32 = 24;
/// Longer ones are cut: this is a wallpaper, not a cinema.
const LONGEST: usize = 60 * RATE as usize;
/// So many frames of the end melt into the beginning, so that nothing jumps.
const MELT: usize = 16;

/// Smaller, if that still fills a Full HD screen. Even numbers, as the encoder wants them.
fn fitting(w: u32, h: u32) -> (u32, u32) {
    let k = (1920.0 / w as f32).max(1080.0 / h as f32).min(1.0);
    let even = |v: u32| ((v as f32 * k / 2.0).round() as u32 * 2).max(2);
    (even(w), even(h))
}
fn two(a: u32, b: u32) -> u64 {
    (a as u64) << 32 | b as u64
}
fn kind(format: GUID, w: u32, h: u32) -> Result<IMFMediaType> {
    unsafe {
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        t.SetGUID(&MF_MT_SUBTYPE, &format)?;
        t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        t.SetUINT64(&MF_MT_FRAME_SIZE, two(w, h))?;
        t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, two(1, 1))?;
        Ok(t)
    }
}
struct Out {
    writer: IMFSinkWriter,
    stream: u32,
    n: i64,
}
impl Out {
    fn new(file: &Path, w: u32, h: u32) -> Result<Out> {
        unsafe {
            let writer = MFCreateSinkWriterFromURL(&HSTRING::from(file), None, None)?;
            let coded = kind(MFVideoFormat_H264, w, h)?;
            coded.SetUINT64(&MF_MT_FRAME_RATE, two(RATE, 1))?;
            coded.SetUINT32(&MF_MT_AVG_BITRATE, (w * h * 4).clamp(2_000_000, 10_000_000))?;
            let stream = writer.AddStream(&coded)?;
            let raw = kind(MFVideoFormat_NV12, w, h)?;
            raw.SetUINT64(&MF_MT_FRAME_RATE, two(RATE, 1))?;
            writer.SetInputMediaType(stream, &raw, None)?;
            writer.BeginWriting()?;
            Ok(Out { writer, stream, n: 0 })
        }
    }
    fn write(&mut self, frame: &[u8]) -> Result<()> {
        const TICKS: i64 = 10_000_000;
        unsafe {
            let b = MFCreateMemoryBuffer(frame.len() as u32)?;
            let mut p = std::ptr::null_mut();
            b.Lock(&mut p, None, None)?;
            std::ptr::copy_nonoverlapping(frame.as_ptr(), p, frame.len());
            b.Unlock()?;
            b.SetCurrentLength(frame.len() as u32)?;
            let s = MFCreateSample()?;
            s.AddBuffer(&b)?;
            s.SetSampleTime(self.n * TICKS / RATE as i64)?;
            s.SetSampleDuration(TICKS / RATE as i64)?;
            self.n += 1;
            self.writer.WriteSample(self.stream, &s)
        }
    }
}
fn blend(from: &mut [u8], to: &[u8], share: f32) {
    let k = (share * 256.0) as u32;
    for (a, b) in from.iter_mut().zip(to) {
        *a = ((*a as u32 * (256 - k) + *b as u32 * k) >> 8) as u8;
    }
}
/// Puts out what is put in, except that the end melts into the beginning, which is left out there.
#[derive(Default)]
struct Loop {
    head: Vec<Vec<u8>>,
    tail: std::collections::VecDeque<Vec<u8>>,
}
impl Loop {
    fn put(&mut self, f: Vec<u8>) -> Option<Vec<u8>> {
        if self.head.len() < MELT {
            self.head.push(f);
            return None;
        }
        self.tail.push_back(f);
        (self.tail.len() > MELT).then(|| self.tail.pop_front()).flatten()
    }
    fn end(self) -> Vec<Vec<u8>> {
        if self.tail.len() < MELT {
            // Too short for that.
            return self.head.into_iter().chain(self.tail).collect();
        }
        let n = MELT as f32;
        self.tail
            .into_iter()
            .zip(self.head)
            .enumerate()
            .map(|(i, (mut t, h))| {
                blend(&mut t, &h, (i as f32 + 1.0) / (n + 1.0));
                t
            })
            .collect()
    }
}
/// Make a silent loop of at most Full HD from a video. The video itself stays as it is.
pub fn make(source: &str, to: &Path) -> Result<()> {
    let part = to.with_extension("part.mp4");
    let r = convert(source, &part).and_then(|()| std::fs::rename(&part, to).map_err(|e| Error::new(E_FAIL, e.to_string())));
    if r.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    r
}
fn convert(source: &str, to: &Path) -> Result<()> {
    if let Some(d) = to.parent() {
        let _ = std::fs::create_dir_all(d);
        for f in std::fs::read_dir(d).into_iter().flatten().flatten().filter(|f| half(&f.path())) {
            let _ = std::fs::remove_file(f.path());
        }
    }
    const V: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
        let mut a = None;
        MFCreateAttributes(&mut a, 1)?;
        let a = a.unwrap();
        a.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
        let r = MFCreateSourceReaderFromURL(&HSTRING::from(source), &a)?;
        r.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        r.SetStreamSelection(V, true)?;
        let size = r.GetNativeMediaType(V, 0)?.GetUINT64(&MF_MT_FRAME_SIZE)?;
        let (w, h) = fitting((size >> 32) as u32, size as u32);
        r.SetCurrentMediaType(V, None, &kind(MFVideoFormat_NV12, w, h)?)?;
        let bytes = (w * h * 3 / 2) as usize;
        let mut out = Out::new(to, w, h)?;
        let mut ring = Loop::default();
        // For every moment of the new video the frame that was showing then.
        let (mut now, mut n): (Option<Vec<u8>>, usize) = (None, 0);
        'read: while n < LONGEST {
            let (mut flags, mut at, mut s) = (0, 0, None);
            r.ReadSample(V, 0, None, Some(&mut flags), Some(&mut at), Some(&mut s))?;
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
            let Some(s) = s else { continue };
            while let Some(f) = now.as_ref().filter(|_| (n as i64) * 10_000_000 / (RATE as i64) < at) {
                if let Some(f) = ring.put(f.clone()) {
                    out.write(&f)?;
                }
                n += 1;
                if n >= LONGEST {
                    break 'read;
                }
            }
            let b = s.ConvertToContiguousBuffer()?;
            let (mut p, mut len) = (std::ptr::null_mut(), 0);
            b.Lock(&mut p, None, Some(&mut len))?;
            let f = std::slice::from_raw_parts(p, len as usize).to_vec();
            b.Unlock()?;
            if f.len() < bytes {
                return Err(Error::new(E_FAIL, "frame of an unexpected size"));
            }
            // Some decoders hand over rows that nobody sees.
            now = Some(if f.len() == bytes { f } else { f[..bytes].to_vec() });
        }
        // The last one lasts as long as the others.
        if let Some(f) = now.filter(|_| n < LONGEST).and_then(|f| ring.put(f)) {
            out.write(&f)?;
        }
        for f in ring.end() {
            out.write(&f)?;
        }
        if out.n == 0 {
            return Err(Error::new(E_FAIL, "no picture in it"));
        }
        out.writer.Finalize()
    }
}

// Showing it.

static SCREEN_ON: AtomicBool = AtomicBool::new(true);
const WAITING: u8 = 0;
const READY: u8 = 1;
const BROKEN: u8 = 2;
/// How far the video is, from the threads of Media Foundation.
static VIDEO: AtomicU8 = AtomicU8::new(WAITING);
/// Whoever started this process has let go of it.
static ALONE: AtomicBool = AtomicBool::new(false);

/// End when the input does. That happens when whoever started this process lets go of it, or ends in any way.
fn while_held(grace: Duration) {
    let me = unsafe { GetCurrentThreadId() };
    std::thread::spawn(move || {
        let _ = std::io::stdin().read(&mut [0]);
        ALONE.store(true, SeqCst);
        let _ = unsafe { PostThreadMessageW(me, WM_NULL, WPARAM(0), LPARAM(0)) };
        std::thread::sleep(grace);
        std::process::exit(0);
    });
}
/// The process that gets a video ready.
pub fn make_alone(source: &str, to: &str) -> bool {
    while_held(Duration::ZERO);
    let _ = unsafe { SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS) };
    make(source, Path::new(to)).is_ok()
}
/// Have the wallpaper painted again, should the video have ended without doing that.
pub fn repaint() {
    if let Some(h) = behind() {
        let _ = unsafe { RedrawWindow(Some(h), None, None, RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN) };
    }
}

#[implement(IMFMediaEngineNotify)]
struct Heard;
impl IMFMediaEngineNotify_Impl for Heard_Impl {
    fn EventNotify(&self, event: u32, _: usize, _: u32) -> Result<()> {
        match MF_MEDIA_ENGINE_EVENT(event as i32) {
            MF_MEDIA_ENGINE_EVENT_FIRSTFRAMEREADY => VIDEO.store(READY, SeqCst),
            MF_MEDIA_ENGINE_EVENT_ERROR => VIDEO.store(BROKEN, SeqCst),
            _ => {}
        }
        Ok(())
    }
}
unsafe extern "system" fn window(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match m {
            WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
            WM_ERASEBKGND => LRESULT(1),
            WM_POWERBROADCAST if w.0 as u32 == PBT_POWERSETTINGCHANGE && l.0 != 0 => {
                let s = &*(l.0 as *const POWERBROADCAST_SETTING);
                if s.PowerSetting == GUID_CONSOLE_DISPLAY_STATE {
                    SCREEN_ON.store(s.Data[0] != 0, SeqCst);
                }
                LRESULT(1)
            }
            _ => DefWindowProcW(h, m, w, l),
        }
    }
}
const CLASS: PCWSTR = w!("RedTaskFilm");

/// Explorer has no desktop at the moment (`E_PENDING`).
const NOT_YET: HRESULT = HRESULT(0x8000_000Au32 as i32);
/// The window between the wallpaper and the icons. Explorer makes one when it is asked.
fn behind() -> Option<HWND> {
    unsafe extern "system" fn each(h: HWND, out: LPARAM) -> BOOL {
        unsafe {
            if FindWindowExW(Some(h), None, w!("SHELLDLL_DefView"), None).is_ok() {
                if let Ok(w) = FindWindowExW(None, Some(h), w!("WorkerW"), None) {
                    *(out.0 as *mut HWND) = w;
                }
            }
        }
        true.into()
    }
    unsafe {
        let desktop = FindWindowW(w!("Progman"), None).ok()?;
        SendMessageTimeoutW(desktop, 0x052C, WPARAM(0xD), LPARAM(1), SMTO_ABORTIFHUNG, 1000, None);
        let mut out = HWND::default();
        let _ = EnumWindows(Some(each), LPARAM(&mut out as *mut _ as isize));
        (!out.is_invalid()).then_some(out)
    }
}
fn screen() -> (i32, i32) {
    unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) }
}

/// How much of the screen shows the desktop, 0–1, given what lies on it.
fn free(w: i32, h: i32, over: &[RECT]) -> f32 {
    const N: i32 = 24;
    let seen = |i: i32| {
        let (x, y) = ((i % N * 2 + 1) * w / (N * 2), (i / N * 2 + 1) * h / (N * 2));
        !over.iter().any(|r| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
    };
    (0..N * N).filter(|i| seen(*i)).count() as f32 / (N * N) as f32
}
/// What lies on the desktop, except for the bar and the desktop itself.
fn over(bar: u32) -> Vec<RECT> {
    unsafe extern "system" fn each(h: HWND, out: LPARAM) -> BOOL {
        unsafe {
            let (bar, out) = &mut *(out.0 as *mut (u32, Vec<RECT>));
            if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() {
                return true.into();
            }
            let mut pid = 0;
            GetWindowThreadProcessId(h, Some(&mut pid));
            // What lets clicks through is seldom something to look at.
            let through = GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT.0 != 0;
            let mut hidden = 0u32;
            let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut hidden as *mut _ as _, 4);
            if pid == *bar || through || hidden != 0 || matches!(crate::wins::class(h).as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") {
                return true.into();
            }
            let mut r = RECT::default();
            if DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as _, size_of::<RECT>() as u32).is_ok() {
                out.push(r);
            }
        }
        true.into()
    }
    let mut out = (bar, vec![]);
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut out as *mut _ as isize));
    }
    out.1
}
/// Is this the desktop of the user, and not the lock screen or a question about permissions?
fn at_home() -> bool {
    unsafe {
        let Ok(d) = OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS) else { return false };
        let mut name = [0u16; 32];
        let ok = GetUserObjectInformationW(HANDLE(d.0), UOI_NAME, Some(name.as_mut_ptr() as _), size_of_val(&name) as u32, None).is_ok();
        let _ = CloseDesktop(d);
        ok && crate::util::text(&name) == "Default"
    }
}
/// Below this the video is not worth its price.
const ENOUGH: f32 = 0.06;
fn wanted(bar: u32) -> Showing {
    if !SCREEN_ON.load(SeqCst) || !at_home() {
        return Showing::Resting;
    }
    let (w, h) = screen();
    match () {
        _ if free(w, h, &over(bar)) < ENOUGH => Showing::Resting,
        _ if crate::power::battery().is_some_and(|b| !b.plugged) => Showing::Battery,
        _ => Showing::Playing,
    }
}

struct Player {
    parent: HWND,
    win: HWND,
    size: (i32, i32),
    engine: IMFMediaEngine,
    shown: bool,
}
impl Player {
    fn new(file: &str) -> Result<Player> {
        VIDEO.store(WAITING, SeqCst);
        unsafe {
            let parent = behind().ok_or_else(|| Error::new(NOT_YET, "Explorer is not there"))?;
            let mut at = RECT::default();
            GetWindowRect(parent, &mut at)?;
            let (w, h) = screen();
            let inst = GetModuleHandleW(None)?;
            // The first screen begins at 0, 0; the window behind the icons where the leftmost one does.
            let win = CreateWindowExW(WS_EX_NOACTIVATE, CLASS, None, WS_CHILD, -at.left, -at.top, w, h, Some(parent), None, Some(inst.into()), None)?;
            let made = Self::engine(file, win);
            if made.is_err() {
                let _ = DestroyWindow(win);
            }
            Ok(Player { parent, win, size: (w, h), engine: made?, shown: false })
        }
    }
    fn engine(file: &str, win: HWND) -> Result<IMFMediaEngine> {
        unsafe {
            let mut dev = None;
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut dev),
                None,
                None,
            )?;
            let dev = dev.ok_or(E_FAIL)?;
            let _ = dev.cast::<ID3D10Multithread>()?.SetMultithreadProtected(true);
            let (mut token, mut man) = (0, None);
            MFCreateDXGIDeviceManager(&mut token, &mut man)?;
            let man = man.ok_or(E_FAIL)?;
            man.ResetDevice(&dev, token)?;
            let mut a = None;
            MFCreateAttributes(&mut a, 4)?;
            let a = a.ok_or(E_FAIL)?;
            a.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &IMFMediaEngineNotify::from(Heard))?;
            a.SetUnknown(&MF_MEDIA_ENGINE_DXGI_MANAGER, &man)?;
            a.SetUINT64(&MF_MEDIA_ENGINE_PLAYBACK_HWND, win.0 as u64)?;
            a.SetUINT32(&MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32)?;
            let f: IMFMediaEngineClassFactory = CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)?;
            let e = f.CreateInstance(0, &a)?;
            e.SetMuted(true)?;
            e.SetLoop(true)?;
            e.SetSource(&BSTR::from(file))?;
            e.Play()?;
            Ok(e)
        }
    }
    /// Fill the screen and cut off what is too much, as Windows does with pictures.
    fn fill(&self) {
        unsafe {
            let (mut w, mut h) = (0, 0);
            let _ = self.engine.GetNativeVideoSize(Some(&mut w), Some(&mut h));
            let part = middle(w as f32, h as f32, self.size.0 as f32, self.size.1 as f32);
            let src = MFVideoNormalizedRect { left: part.0, top: part.1, right: 1.0 - part.0, bottom: 1.0 - part.1 };
            let dst = RECT { left: 0, top: 0, right: self.size.0, bottom: self.size.1 };
            if let Ok(x) = self.engine.cast::<IMFMediaEngineEx>() {
                let _ = x.UpdateVideoStream(Some(&src), Some(&dst), None);
            }
        }
    }
    /// Explorer may have started anew, or the screen may be another one.
    fn stale(&self) -> bool {
        unsafe { !IsWindow(Some(self.win)).as_bool() || screen() != self.size }
    }
}
impl Drop for Player {
    fn drop(&mut self) {
        unsafe {
            let _ = self.engine.Shutdown();
            let _ = DestroyWindow(self.win);
            // The wallpaper comes back by itself, but only where it is painted again.
            let _ = RedrawWindow(Some(self.parent), None, None, RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN);
        }
    }
}
/// How much to leave out on the left and on top, as a share, so that the rest has the shape of the screen.
fn middle(w: f32, h: f32, sw: f32, sh: f32) -> (f32, f32) {
    if w <= 0.0 || h <= 0.0 {
        return (0.0, 0.0);
    }
    let (video, screen) = (w / h, sw / sh);
    if video > screen {
        ((1.0 - screen / video) / 2.0, 0.0)
    } else {
        (0.0, (1.0 - video / screen) / 2.0)
    }
}

/// How long something may cover it before it stops, and before it lets go of its memory.
const PATIENCE: Duration = Duration::from_millis(1500);
const LET_GO: Duration = Duration::from_secs(120);

fn say(s: Showing) {
    let mut o = std::io::stdout();
    if writeln!(o, "{}", s.word()).and_then(|()| o.flush()).is_err() {
        std::process::exit(0);
    }
}
/// The process of the video. `bar`: whose windows do not count as being in front of it. It ends when its input does.
pub fn play(file: &str, bar: u32) {
    while_held(Duration::from_secs(2));
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        // Everything else goes first.
        let _ = SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS);
        if MFStartup(MF_VERSION, MFSTARTUP_LITE).is_err() {
            return say(Showing::Failed);
        }
        let inst = GetModuleHandleW(None).unwrap_or_default();
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(window), hInstance: inst.into(), lpszClassName: CLASS, ..Default::default() });
        // Not the window of the video: that one comes and goes.
        if let Ok(ear) = CreateWindowExW(Default::default(), CLASS, None, WS_POPUP, 0, 0, 0, 0, None, None, Some(inst.into()), None) {
            let _ = RegisterPowerSettingNotification(HANDLE(ear.0), &GUID_CONSOLE_DISPLAY_STATE, DEVICE_NOTIFY_WINDOW_HANDLE);
        }
    }
    let mut player: Option<Player> = None;
    let mut told = None;
    let (mut playing, mut errors) = (false, 0);
    let (mut good, mut since) = (Instant::now(), Instant::now());
    while !ALONE.load(SeqCst) {
        let mut now = wanted(bar);
        if now == Showing::Playing {
            good = Instant::now();
        } else if playing && good.elapsed() < PATIENCE {
            // Windows on their way across the screen.
            now = Showing::Playing;
        }
        if player.as_ref().is_some_and(|p| p.stale()) {
            (player, playing) = (None, false);
        }
        if now == Showing::Playing {
            if player.is_none() {
                match Player::new(file) {
                    Ok(p) => (player, playing, since) = (Some(p), true, Instant::now()),
                    // Explorer is on its way.
                    Err(e) if e.code() == NOT_YET => {}
                    Err(_) => VIDEO.store(BROKEN, SeqCst),
                }
            }
            if let Some(p) = &mut player {
                if !playing {
                    let _ = unsafe { p.engine.Play() };
                    playing = true;
                }
                if !p.shown && VIDEO.load(SeqCst) == READY {
                    p.fill();
                    let _ = unsafe { ShowWindow(p.win, SW_SHOWNA) };
                    p.shown = true;
                }
                // Neither an error nor a picture.
                if !p.shown && since.elapsed() > Duration::from_secs(15) {
                    VIDEO.store(BROKEN, SeqCst);
                }
            }
            if VIDEO.load(SeqCst) == BROKEN {
                (player, playing) = (None, false);
                errors += 1;
                // The graphics driver may have started anew. That happens once, not all the time.
                if errors > 3 {
                    say(Showing::Failed);
                    return;
                }
                VIDEO.store(WAITING, SeqCst);
                std::thread::sleep(Duration::from_secs(2));
            }
            if player.as_ref().is_some_and(|p| p.shown) && since.elapsed() > Duration::from_secs(600) {
                errors = 0;
            }
        } else if let Some(p) = &player {
            if playing {
                let _ = unsafe { p.engine.Pause() };
                playing = false;
            }
            if good.elapsed() > LET_GO {
                player = None;
                let _ = unsafe { SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX) };
            }
        }
        let word = if now == Showing::Playing && !player.as_ref().is_some_and(|p| p.shown) { Showing::Nothing } else { now };
        if told != Some(word) {
            told = Some(word);
            say(word);
        }
        // Messages are answered at once; the rest is looked at now and then.
        let until = Instant::now() + Duration::from_millis(if playing && player.as_ref().is_some_and(|p| !p.shown) { 60 } else { 600 });
        loop {
            let left = until.saturating_duration_since(Instant::now()).as_millis() as u32;
            if left == 0 || ALONE.load(SeqCst) {
                break;
            }
            unsafe {
                MsgWaitForMultipleObjects(None, false, left, QS_ALLINPUT);
                let mut m = MSG::default();
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&m);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_come_back() {
        for s in [Showing::Nothing, Showing::Playing, Showing::Resting, Showing::Battery, Showing::Failed] {
            assert_eq!(Showing::of(&format!("{}\r\n", s.word())), Some(s));
        }
        assert_eq!(Showing::of("else"), None);
    }
    #[test]
    fn covered_or_not() {
        let r = |left, top, right, bottom| RECT { left, top, right, bottom };
        assert_eq!(free(2560, 1440, &[]), 1.0);
        assert_eq!(free(2560, 1440, &[r(-8, -8, 2568, 1448)]), 0.0);
        // Two halves cover it together, and a window on the next screen does not count.
        assert_eq!(free(2560, 1440, &[r(0, 0, 1280, 1440), r(1280, 0, 2560, 1440)]), 0.0);
        assert_eq!(free(2560, 1440, &[r(2560, 0, 4480, 1440)]), 1.0);
        assert!((free(2560, 1440, &[r(0, 0, 1280, 1440)]) - 0.5).abs() < 0.01);
    }
    #[test]
    fn big_videos_get_smaller() {
        assert_eq!(fitting(3840, 2160), (1920, 1080));
        assert_eq!(fitting(1280, 720), (1280, 720));
        // Upright or very wide: what fills the screen decides.
        assert_eq!(fitting(2160, 3840), (1920, 3414));
        assert_eq!(fitting(5120, 2160), (2560, 1080));
    }
    #[test]
    fn cut_like_a_picture() {
        assert_eq!(middle(1920.0, 1080.0, 2560.0, 1440.0), (0.0, 0.0));
        let (x, y) = middle(2560.0, 1080.0, 1920.0, 1080.0);
        assert!((x - 0.125).abs() < 1e-4 && y == 0.0);
        assert_eq!(middle(0.0, 0.0, 1.0, 1.0), (0.0, 0.0));
    }
    #[test]
    fn the_end_melts_into_the_beginning() {
        let mut l = Loop::default();
        let mut out: Vec<u8> = (0..100u8).filter_map(|i| l.put(vec![i])).map(|f| f[0]).collect();
        out.extend(l.end().into_iter().map(|f| f[0]));
        // The beginning is left out, because the end already leads into it.
        assert_eq!(out.len(), 100 - MELT);
        assert_eq!(out[0], MELT as u8);
        assert!(*out.last().unwrap() < 25);
        let mut short = Loop::default();
        assert!((0..20u8).all(|i| short.put(vec![i]).is_none()));
        assert_eq!(short.end().len(), 20);
    }
    #[test]
    fn nothing_is_overwritten() {
        let d = std::env::temp_dir().join(format!("redtask-film-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        assert_eq!(place(&d, r"C:\x\Car.mkv"), d.join("Car.mp4"));
        std::fs::write(d.join("Car.mp4"), b"").unwrap();
        assert_eq!(place(&d, r"C:\x\Car.mkv"), d.join("Car 2.mp4"));
        assert!(make(r"C:\there\is\nothing.mp4", &d.join("a.mp4")).is_err());
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }
}
