//! Looking after the computer: what it holds and runs, and the few things that may be done about it.
//! What may be done, and when, is decided in `smooth_core::care`; here everything is checked once more
//! right before it happens, because time has passed since the look.
use crate::util::text;
use smooth_core::care::{self, Big, Deed, Drive, Health, Id, Kind, Leftover, Pile, Server, Storage};
use std::ffi::OsString;
use std::fs::{self, DirEntry, File, Metadata};
use std::io::{self, Read};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};
use windows::core::*;
use windows::Wdk::System::Threading::{NtQueryInformationProcess, ProcessCommandLineInformation};
use windows::Win32::Foundation::*;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows::Win32::Security::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Ioctl::*;
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;
use windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
use windows::Win32::System::Threading::*;
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::UI::Shell::*;

const DAY: Duration = Duration::from_secs(86_400);
/// Smaller files are not worth moving.
const BIG: u64 = 500 << 20;
/// Longest each half of a thorough look may take. It runs behind everything else, so it can be slow.
const TIME: Duration = Duration::from_secs(150);
/// What is not all there yet is called this at the end. A name of our own: nobody else has such a file.
const PART: &str = ".red-task-part";
/// What is about to be deleted is called this at the end, so that it is known again if the work is cut short.
const GONE: &str = ".red-task-gone";

/// Lets everything else on the computer go first, on the disks too, for as long as this is kept.
pub struct Behind;
impl Behind {
    pub fn everything() -> Behind {
        unsafe {
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
        }
        Behind
    }
}
impl Drop for Behind {
    fn drop(&mut self) {
        unsafe {
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_END);
        }
    }
}

// A quick look.

pub fn health() -> Health {
    let mut p = PERFORMANCE_INFORMATION::default();
    unsafe {
        let _ = GetPerformanceInfo(&mut p, size_of::<PERFORMANCE_INFORMATION>() as u32);
    }
    let bytes = |pages: usize| pages as u64 * p.PageSize as u64;
    let programs = crate::stats::Sampler::default().top(3, true);
    Health {
        total: bytes(p.PhysicalTotal),
        free: bytes(p.PhysicalAvailable),
        reserved: bytes(p.CommitTotal),
        programs: programs.into_iter().map(|p| (crate::wins::describe(&p.exe), p.memory)).collect(),
        servers: servers(),
        drives: crate::stats::disks().into_iter().map(|d| Drive { letter: d.letter, fast: fast(d.letter), private: private(d.letter), free: d.free, total: d.total }).collect(),
    }
}

/// A disk that need not move a head to read is an SSD.
fn fast(letter: char) -> Option<bool> {
    unsafe {
        // No access rights asked for: enough for this question, and it needs no administrator.
        let h = CreateFileW(&HSTRING::from(format!(r"\\.\{letter}:")), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, Default::default(), None).ok()?;
        let h = OwnedHandle::from_raw_handle(h.0);
        let ask = STORAGE_PROPERTY_QUERY { PropertyId: StorageDeviceSeekPenaltyProperty, QueryType: PropertyStandardQuery, AdditionalParameters: [0] };
        let mut a = DEVICE_SEEK_PENALTY_DESCRIPTOR::default();
        let mut got = 0;
        let size = size_of_val(&a) as u32;
        DeviceIoControl(HANDLE(h.as_raw_handle()), IOCTL_STORAGE_QUERY_PROPERTY, Some(&ask as *const _ as _), size_of_val(&ask) as u32, Some(&mut a as *mut _ as _), size, Some(&mut got), None)
            .ok()?;
        (got >= size).then_some(!a.IncursSeekPenalty)
    }
}

/// Can files there be kept from other people? FAT and exFAT know no such thing.
fn private(letter: char) -> bool {
    const PERSISTENT_ACLS: u32 = 8;
    let mut flags = 0;
    let asked = unsafe { GetVolumeInformationW(&HSTRING::from(format!("{letter}:\\")), None, None, None, Some(&mut flags), None) };
    asked.is_ok() && flags & PERSISTENT_ACLS != 0
}

// Development servers.

#[derive(Clone, Debug)]
struct Process {
    pid: u32,
    parent: u32,
    /// Small letters, without `.exe`.
    name: String,
}
fn processes() -> Vec<Process> {
    let mut out = vec![];
    unsafe {
        let Ok(s) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let s = OwnedHandle::from_raw_handle(s.0);
        let s = HANDLE(s.as_raw_handle());
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(s, &mut e).is_ok();
        while more {
            let name = text(&e.szExeFile).to_lowercase();
            out.push(Process { pid: e.th32ProcessID, parent: e.th32ParentProcessID, name: name.strip_suffix(".exe").unwrap_or(&name).into() });
            more = Process32NextW(s, &mut e).is_ok();
        }
    }
    out
}

fn ticks(t: FILETIME) -> u64 {
    (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64
}

/// A process that is held on to, so that its number cannot go to another one meanwhile.
struct Held {
    pid: u32,
    handle: OwnedHandle,
}
impl Held {
    fn new(pid: u32, rights: PROCESS_ACCESS_RIGHTS) -> Option<Held> {
        let h = unsafe { OpenProcess(rights, false, pid).ok()? };
        Some(Held { pid, handle: unsafe { OwnedHandle::from_raw_handle(h.0) } })
    }
    fn h(&self) -> HANDLE {
        HANDLE(self.handle.as_raw_handle())
    }
    /// When it started, and milliseconds of processor time.
    fn times(&self) -> Option<(i64, u64)> {
        let (mut start, mut end, mut kernel, mut user) = Default::default();
        unsafe { GetProcessTimes(self.h(), &mut start, &mut end, &mut kernel, &mut user).ok()? };
        Some((ticks(start) as i64, (ticks(kernel) + ticks(user)) / 10_000))
    }
    fn memory(&self) -> u64 {
        let mut c = PROCESS_MEMORY_COUNTERS_EX::default();
        unsafe {
            let _ = GetProcessMemoryInfo(self.h(), &mut c as *mut _ as _, size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32);
        }
        c.PrivateUsage as u64
    }
    /// How it was started. Can hold passwords, so it is only looked at and never kept or shown.
    fn command_line(&self) -> Option<String> {
        // Units of eight bytes, because the answer begins with a structure that holds a pointer.
        let mut buf = vec![0u64; 512];
        for _ in 0..4 {
            let bytes = (buf.len() * 8) as u32;
            let mut need = 0u32;
            let r = unsafe { NtQueryInformationProcess(self.h(), ProcessCommandLineInformation, buf.as_mut_ptr() as _, bytes, &mut need) };
            if r.is_ok() {
                let s = unsafe { &*(buf.as_ptr() as *const UNICODE_STRING) };
                let (from, to) = (buf.as_ptr() as usize, buf.as_ptr() as usize + buf.len() * 8);
                let (at, len) = (s.Buffer.0 as usize, s.Length as usize);
                if at < from || at.checked_add(len)? > to {
                    return None;
                }
                return Some(String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(s.Buffer.0, len / 2) }));
            }
            if need <= bytes {
                return None;
            }
            buf = vec![0u64; (need as usize).div_ceil(8) + 8];
        }
        None
    }
}

/// One end of a TCP connection.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Row {
    pid: u32,
    port: u16,
    listening: bool,
    connected: bool,
}
fn tcp() -> Vec<Row> {
    let row = |pid, port: u32, state: u32| Row {
        pid,
        // The low two bytes, in network order.
        port: u16::from_be(port as u16),
        listening: state == MIB_TCP_STATE_LISTEN.0 as u32,
        connected: state == MIB_TCP_STATE_ESTAB.0 as u32,
    };
    let mut out = vec![];
    if let Some(b) = tcp_table(AF_INET.0 as u32) {
        out.extend(unsafe { rows::<MIB_TCPROW_OWNER_PID>(&b) }.iter().map(|r| row(r.dwOwningPid, r.dwLocalPort, r.dwState)));
    }
    if let Some(b) = tcp_table(AF_INET6.0 as u32) {
        out.extend(unsafe { rows::<MIB_TCP6ROW_OWNER_PID>(&b) }.iter().map(|r| row(r.dwOwningPid, r.dwLocalPort, r.dwState)));
    }
    out
}
/// As Windows writes it: a count, then the rows.
fn tcp_table(family: u32) -> Option<Vec<u32>> {
    let mut bytes = 32 * 1024u32;
    // It can grow between two calls.
    for _ in 0..5 {
        let mut buf = vec![0u32; (bytes as usize).div_ceil(4)];
        bytes = (buf.len() * 4) as u32;
        let r = unsafe { GetExtendedTcpTable(Some(buf.as_mut_ptr() as _), &mut bytes, false, family, TCP_TABLE_OWNER_PID_ALL, 0) };
        match WIN32_ERROR(r) {
            ERROR_SUCCESS => return Some(buf),
            ERROR_INSUFFICIENT_BUFFER => bytes += 4096,
            _ => return None,
        }
    }
    None
}
/// # Safety
/// `T` must be the row type of the table in `buf`: plain numbers, aligned to four bytes.
unsafe fn rows<T>(buf: &[u32]) -> &[T] {
    let room = (buf.len() - 1) * 4 / size_of::<T>();
    unsafe { std::slice::from_raw_parts(buf.as_ptr().add(1) as *const T, (buf[0] as usize).min(room)) }
}

/// Is the process with this number among those that started this one?
fn comes_from(all: &[Process], p: &Process, pid: u32) -> bool {
    let mut up = p.parent;
    // Numbers are given out again, so this could go round in circles.
    for _ in 0..32 {
        if up == pid {
            return true;
        }
        match all.iter().find(|q| q.pid == up) {
            Some(q) => up = q.parent,
            None => return false,
        }
    }
    false
}

/// A server and what it has started to do its work, the server itself first.
struct Family {
    server: Server,
    members: Vec<Held>,
}
fn families(rights: PROCESS_ACCESS_RIGHTS) -> Vec<Family> {
    let all = processes();
    // Whatever starts from now on is not in that list, even if it has the number of something that is.
    let listed = ticks(unsafe { GetSystemTimePreciseAsFileTime() }) as i64;
    let tcp = tcp();
    let known = |p: &Process| {
        let h = care::runs_scripts(&p.name).then(|| Held::new(p.pid, PROCESS_QUERY_LIMITED_INFORMATION)).flatten()?;
        let (tool, project) = care::dev_server(&h.command_line()?)?;
        Some((h.times()?.0, tool, project))
    };
    let found: Vec<_> = all.iter().filter_map(|p| Some((p, known(p)?))).collect();
    // Some start themselves a second time. The first one stands for all of them.
    let first = found.iter().filter(|(p, k)| !found.iter().any(|(q, l)| q.pid != p.pid && l.0 <= k.0 && comes_from(&all, p, q.pid)));
    first.filter_map(|(p, k)| family(&all, listed, &tcp, p, k, rights)).collect()
}
fn family(all: &[Process], listed: i64, tcp: &[Row], top: &Process, (born, tool, project): &(i64, &'static str, String), rights: PROCESS_ACCESS_RIGHTS) -> Option<Family> {
    let (mut members, mut memory, mut cpu): (Vec<Held>, u64, u64) = (vec![], 0, 0);
    let mut todo = vec![(top, *born)];
    while let Some((p, parent)) = todo.pop() {
        let Some(h) = Held::new(p.pid, rights | PROCESS_QUERY_LIMITED_INFORMATION) else { continue };
        let Some((start, used)) = h.times() else { continue };
        // Older than its parent, younger than the list, or not the one that was found: the number belongs to another process by now.
        if start < parent || start > listed || p.pid == top.pid && start != *born {
            continue;
        }
        memory += h.memory();
        cpu += used;
        members.push(h);
        todo.extend(all.iter().filter(|c| c.parent == p.pid && care::helps(&c.name) && !members.iter().any(|m| m.pid == c.pid)).map(|c| (c, start)));
    }
    if members.first()?.pid != top.pid {
        return None;
    }
    let ours: Vec<&Row> = tcp.iter().filter(|r| members.iter().any(|m| m.pid == r.pid)).collect();
    let ports: Vec<u16> = ours.iter().filter(|r| r.listening).map(|r| r.port).collect();
    let visitors = ours.iter().filter(|r| r.connected && ports.contains(&r.port)).count() as u32;
    let server = Server { id: (top.pid, *born), tool: tool.to_string(), project: project.clone(), port: *ports.iter().min()?, visitors, memory, cpu };
    Some(Family { server, members })
}

fn servers() -> Vec<Server> {
    let mut v: Vec<Server> = families(PROCESS_QUERY_LIMITED_INFORMATION).into_iter().map(|f| f.server).collect();
    v.sort_by_key(|s| std::cmp::Reverse(s.memory));
    v
}
/// End a server and its helpers. `unasked`: only if still nobody is connected.
pub fn stop(id: Id, unasked: bool) -> Option<Deed> {
    let f = families(PROCESS_TERMINATE).into_iter().find(|f| f.server.id == id)?;
    if unasked && f.server.visitors > 0 {
        return None;
    }
    let end = |m: &Held| unsafe { TerminateProcess(m.h(), 1).is_ok() };
    // The server first, or it would start its helpers again.
    let (server, helpers) = f.members.split_first()?;
    end(server).then(|| {
        for h in helpers {
            end(h);
        }
        Deed::Stopped { name: f.server.name().into(), memory: f.server.memory }
    })
}

// A thorough look.

/// Kept in the cloud and only listed here: takes no room, and must not be fetched.
fn elsewhere(m: &Metadata) -> bool {
    m.file_attributes() & (FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_OPEN | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS).0 != 0
}
/// Has to stay where it is. Nobody but its owner can read an encrypted file, and on another drive everybody could.
fn stays(m: &Metadata) -> bool {
    elsewhere(m) || m.file_attributes() & (FILE_ATTRIBUTE_ENCRYPTED | FILE_ATTRIBUTE_READONLY).0 != 0
}
/// Whatever is in a folder, without links, and whether that is really everything.
fn entries(dir: &Path) -> (Vec<(DirEntry, Metadata)>, bool) {
    let (mut out, mut all) = (vec![], true);
    match fs::read_dir(dir) {
        Ok(d) => {
            for e in d {
                // On Windows this asks for nothing beyond the listing itself.
                match e.and_then(|e| e.metadata().map(|m| (e, m))) {
                    Ok((_, m)) if m.is_symlink() => {}
                    Ok(x) => out.push(x),
                    Err(_) => all = false,
                }
            }
        }
        Err(_) => all = false,
    }
    (out, all)
}
/// Unpacked files keep an old date of change, so the later of the two dates counts.
fn touched(m: &Metadata) -> Option<SystemTime> {
    Some(m.modified().ok()?.max(m.created().ok()?))
}

#[derive(Default)]
struct Tree {
    bytes: u64,
    /// Of files that nobody has touched for some days.
    old: u64,
    /// Everything in it could be read, and all of it is old.
    rests: bool,
    /// The heaviest folder in it, the heaviest in that one, and so on, from the innermost outwards.
    heaviest: Vec<(OsString, u64)>,
}

struct Walk {
    now: SystemTime,
    until: Instant,
    /// There was not enough time, so nothing can be said about what is being looked at.
    cut: bool,
    leftovers: Vec<Leftover>,
}
impl Walk {
    fn new() -> Walk {
        Walk { now: SystemTime::now(), until: Instant::now() + TIME, cut: false, leftovers: vec![] }
    }
    fn over(&mut self) -> bool {
        self.cut = self.cut || Instant::now() >= self.until;
        self.cut
    }
    fn old(&self, m: &Metadata, days: u64) -> bool {
        touched(m).and_then(|t| self.now.duration_since(t).ok()).is_some_and(|d| d > DAY * days as u32)
    }
    /// `part`: of something that is a leftover or not as a whole.
    fn tree(&mut self, dir: &Path, part: bool) -> Tree {
        let mut t = Tree { rests: true, ..Default::default() };
        if self.over() {
            return Tree::default();
        }
        if !part && (is_browser(dir) || is_gone(dir)) {
            let t = self.tree(dir, true);
            if !self.cut && (t.rests || is_gone(dir)) {
                self.leftovers.push(Leftover { path: dir.into(), bytes: t.bytes, kind: Kind::Browser });
                return Tree { rests: true, ..Default::default() };
            }
            return t;
        }
        let (all, sure) = entries(dir);
        t.rests = sure;
        for (e, m) in all {
            if m.is_dir() {
                let mut sub = self.tree(&e.path(), part);
                t.bytes += sub.bytes;
                t.old += sub.old;
                t.rests &= sub.rests;
                if sub.old > t.heaviest.last().map_or(0, |h| h.1) {
                    sub.heaviest.push((e.file_name(), sub.old));
                    t.heaviest = sub.heaviest;
                }
            } else if self.old(&m, care::BROWSER_DAYS) {
                t.bytes += m.len();
                t.old += m.len();
            } else {
                t.bytes += m.len();
                t.rests = false;
            }
        }
        t
    }
    fn temp(&mut self, root: &Path) -> Vec<Pile> {
        let mut out = vec![];
        for (e, m) in entries(root).0 {
            let (path, name) = (e.path(), e.file_name().to_string_lossy().into_owned());
            if m.is_dir() {
                let t = self.tree(&path, false);
                if !self.cut && t.old > 0 {
                    // Down to the innermost folder that still holds most of it.
                    let down = t.heaviest.iter().rev().take_while(|h| h.1 as f64 >= t.old as f64 * 0.8);
                    out.push(Pile { name, path: down.fold(path, |p, h| p.join(&h.0)), bytes: t.old });
                }
            } else if is_loose(&path) && self.old(&m, care::LOOSE_DAYS) {
                self.leftovers.push(Leftover { path, bytes: m.len(), kind: Kind::Loose });
            } else if self.old(&m, care::LOOSE_DAYS) {
                out.push(Pile { name, path, bytes: m.len() });
            }
        }
        out.sort_by_key(|p| std::cmp::Reverse(p.bytes));
        out
    }
    fn big(&mut self, roots: &[PathBuf], clouds: &[PathBuf]) -> Vec<Big> {
        let mut out = vec![];
        for root in roots {
            let own = root.parent().unwrap_or(root);
            let mut todo = vec![root.clone()];
            while let Some(dir) = todo.pop() {
                if self.over() {
                    break;
                }
                if in_a_cloud(&dir, clouds) {
                    continue;
                }
                for (e, m) in entries(&dir).0 {
                    if m.is_dir() {
                        todo.push(e.path());
                    } else if m.len() >= BIG && care::movable(&e.file_name().to_string_lossy()) && !stays(&m) && self.old(&m, 1) {
                        let place = dir.strip_prefix(own).unwrap_or(&dir).to_string_lossy().into_owned();
                        out.push(Big { path: e.path(), bytes: m.len(), place });
                    }
                }
            }
        }
        out.sort_by_key(|f| std::cmp::Reverse(f.bytes));
        out
    }
}

/// The profile folder of a browser, as automated tests make them by the dozen.
fn is_browser(dir: &Path) -> bool {
    dir.join("Local State").is_file() && dir.join("Default").is_dir() && ["Last Version", "Last Browser", "First Run"].iter().any(|f| dir.join(f).is_file())
}
fn is_gone(dir: &Path) -> bool {
    dir.to_string_lossy().ends_with(GONE)
}
fn is_loose(file: &Path) -> bool {
    file.extension().is_some_and(|e| e.eq_ignore_ascii_case("tmp"))
}

/// The temp folder, if it is one: the variables that name it can say anything.
fn temp() -> Option<PathBuf> {
    let t = std::env::temp_dir();
    let name = t.file_name()?.to_string_lossy().to_lowercase();
    (matches!(name.as_str(), "temp" | "tmp") && t.is_absolute() && t.is_dir()).then_some(t)
}
/// Folders that some program keeps in step with a cloud, as far as they have told Windows. In small letters.
fn clouds() -> Vec<PathBuf> {
    const ALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\SyncRootManager";
    // Each is named after the program, the user, and the account there.
    let root = |id: String| crate::util::reg_text(HKEY_LOCAL_MACHINE, &format!(r"{ALL}\{id}\UserSyncRoots"), id.split('!').nth(1)?);
    crate::util::reg_keys(HKEY_LOCAL_MACHINE, ALL).into_iter().filter_map(root).filter(|p| !p.is_empty()).map(|p| PathBuf::from(p.to_lowercase())).collect()
}
/// Moving something away from there would delete it on every other device too.
fn in_a_cloud(dir: &Path, clouds: &[PathBuf]) -> bool {
    const BEGIN: [&str; 8] = ["onedrive", "dropbox", "icloud", "google drive", "googledrive", "nextcloud", "owncloud", "pcloud"];
    const WHOLE: [&str; 3] = ["my drive", "mega", "box"];
    let dir = PathBuf::from(dir.to_string_lossy().to_lowercase());
    clouds.iter().any(|c| dir.starts_with(c))
        || dir.components().any(|c| {
            let c = c.as_os_str().to_string_lossy();
            BEGIN.iter().any(|b| c.starts_with(b)) || WHOLE.contains(&c.as_ref())
        })
}
/// Where it really is, if it is a link. On another computer there is nothing to do.
fn real(p: PathBuf) -> Option<PathBuf> {
    let real = fs::canonicalize(p).ok()?;
    let s = real.to_str()?.strip_prefix(r"\\?\")?;
    (s.as_bytes().get(1) == Some(&b':')).then(|| s.into())
}
/// Where people keep files. What a cloud looks after is left out when it is gone through.
fn personal() -> Vec<PathBuf> {
    let ids = [FOLDERID_Downloads, FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Videos, FOLDERID_Music, FOLDERID_Pictures];
    let known = |id: &GUID| Some(PathBuf::from(crate::util::take(unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()? })));
    let mut out: Vec<PathBuf> = ids.iter().filter_map(known).filter_map(real).collect();
    // One inside another would be counted twice.
    let all = out.clone();
    out.retain(|p| !all.iter().any(|q| p != q && p.starts_with(q)));
    out.sort();
    out.dedup();
    out
}

/// Takes a while. Needs a thread with a large stack, for folders in folders in folders.
/// `before`: what is still known from the last time, for whatever there is not enough time for now.
pub fn storage(before: &Storage) -> Storage {
    let mut w = Walk::new();
    let mut now = Storage { piles: temp().map(|t| w.temp(&t)).unwrap_or_default(), ..Default::default() };
    now.leftovers = std::mem::take(&mut w.leftovers);
    if w.cut {
        let more: Vec<_> = before.piles.iter().filter(|p| p.path.exists() && !now.piles.iter().any(|q| q.name == p.name)).cloned().collect();
        now.piles.extend(more);
        let more: Vec<_> = before.leftovers.iter().filter(|l| l.path.exists() && !now.leftovers.iter().any(|m| m.path == l.path)).cloned().collect();
        now.leftovers.extend(more);
    }
    let mut w = Walk::new();
    now.big = w.big(&personal(), &clouds());
    if w.cut {
        let more: Vec<_> = before.big.iter().filter(|b| b.path.exists() && !now.big.iter().any(|c| c.path == b.path)).cloned().collect();
        now.big.extend(more);
        now.big.sort_by_key(|f| std::cmp::Reverse(f.bytes));
    }
    now
}

/// Delete what was found, except for what somebody has used since. `go` is asked before each of them, because leave
/// to do this can be taken back. Also returns what is still left.
pub fn clean(all: &[Leftover], go: &dyn Fn() -> bool) -> (Vec<Deed>, Vec<Leftover>) {
    temp().map(|root| clean_in(&root, all, go)).unwrap_or_default()
}
fn clean_in(root: &Path, all: &[Leftover], go: &dyn Fn() -> bool) -> (Vec<Deed>, Vec<Leftover>) {
    let mut sums = [(Kind::Browser, 0, 0), (Kind::Loose, 0, 0)];
    for l in all.iter().filter(|l| inside(root, &l.path)) {
        if !go() {
            break;
        }
        let freed = match l.kind {
            Kind::Browser => forget_browser(&l.path),
            Kind::Loose => forget_loose(&l.path),
        };
        for s in sums.iter_mut().filter(|s| s.0 == l.kind) {
            s.1 += freed.is_some() as u32;
            s.2 += freed.unwrap_or(0);
        }
    }
    let deeds = sums.into_iter().filter(|s| s.1 > 0).map(|(kind, count, bytes)| Deed::Cleaned { kind, count, bytes }).collect();
    (deeds, all.iter().filter(|l| inside(root, &l.path) && still(l)).cloned().collect())
}
/// Is it what it was taken for, and has nobody touched it since?
fn still(l: &Leftover) -> bool {
    match l.kind {
        Kind::Browser => is_gone(&l.path) && l.path.is_dir() || unused(&l.path),
        Kind::Loose => l.path.symlink_metadata().is_ok_and(|m| forgotten(&l.path, &m)),
    }
}
fn unused(browser: &Path) -> bool {
    let mut w = Walk::new();
    is_browser(browser) && w.tree(browser, true).rests && !w.cut
}
fn forgotten(file: &Path, m: &Metadata) -> bool {
    m.is_file() && is_loose(file) && Walk::new().old(m, care::LOOSE_DAYS)
}
/// Below this folder, and not by way of a link that leads out of it.
fn inside(root: &Path, p: &Path) -> bool {
    let Ok(rest) = p.strip_prefix(root) else { return false };
    let mut at = root.to_path_buf();
    rest.components().count() > 0
        && rest.components().all(|c| {
            at.push(c);
            matches!(c, std::path::Component::Normal(_)) && at.symlink_metadata().is_ok_and(|m| !m.is_symlink())
        })
}
fn forget_browser(dir: &Path) -> Option<u64> {
    let mut w = Walk::new();
    let gone = if is_gone(dir) {
        dir.to_path_buf()
    } else {
        if !unused(dir) {
            return None;
        }
        let mut name = dir.as_os_str().to_owned();
        name.push(GONE);
        // Windows refuses this while anything in it is open, so a browser that still runs keeps its folder.
        fs::rename(dir, &name).ok()?;
        name.into()
    };
    let before = w.tree(&gone, true).bytes;
    match fs::remove_dir_all(&gone) {
        Ok(()) => Some(before),
        // The rest goes next time; it is known by its name.
        Err(_) => Some(before.saturating_sub(Walk::new().tree(&gone, true).bytes)).filter(|b| *b > 0),
    }
}
fn forget_loose(file: &Path) -> Option<u64> {
    let m = file.symlink_metadata().ok()?;
    if !forgotten(file, &m) {
        return None;
    }
    fs::remove_file(file).ok().map(|()| m.len())
}

// Moving large files to another drive.

static HALT: AtomicBool = AtomicBool::new(false);
static CARRYING: Mutex<()> = Mutex::new(());
/// Stop moving and take back what is half done, because the program is about to end.
pub fn halt() {
    HALT.store(true, SeqCst);
    let until = Instant::now() + Duration::from_secs(3);
    while CARRYING.try_lock().is_err() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
}

const COMPARED: &str = "compared";
/// Where a move is written down for as long as it takes.
fn book() -> PathBuf {
    crate::util::data_dir().join("care-move.txt")
}
fn jot(book: &Path, from: &Path, part: &Path) -> io::Result<()> {
    let (Some(from), Some(part)) = (from.to_str(), part.to_str()) else { return Err(io::ErrorKind::InvalidInput.into()) };
    let mut f = File::create(book)?;
    io::Write::write_all(&mut f, format!("{from}\n{part}\n").as_bytes())?;
    f.sync_all()
}
/// From now on the copy is as good as the original. Added at the end, so that the rest is on the disk at any moment.
fn jot_compared(book: &Path) -> io::Result<()> {
    let mut f = File::options().append(true).open(book)?;
    io::Write::write_all(&mut f, COMPARED.as_bytes())?;
    f.sync_all()
}
/// Is the only good copy one that could not be given its name yet? Then this must not be written over.
fn owed(book: &Path) -> bool {
    let t = fs::read_to_string(book).unwrap_or_default();
    matches!(t.split('\n').collect::<Vec<_>>()[..], [from, _, COMPARED] if !Path::new(from).is_file())
}
/// See to a move that was cut short because the computer was switched off.
pub fn settle() {
    let _busy = CARRYING.lock();
    settle_in(&book());
}
fn settle_in(book: &Path) {
    let Ok(t) = fs::read_to_string(book) else { return };
    let v: Vec<&str> = t.split('\n').collect();
    let done = match v[..] {
        [from, part, state] if part.ends_with(PART) => {
            let (from, part) = (Path::new(from), Path::new(part));
            let here = |p: &Path| p.parent().is_some_and(|d| d.is_dir());
            if !part.is_file() {
                // Unless that drive is only not there at the moment.
                here(part)
            } else if from.is_file() && (state != COMPARED || from.metadata().map(|m| m.len()).ok() == part.metadata().map(|m| m.len()).ok()) {
                fs::remove_file(part).is_ok()
            } else if state == COMPARED && here(from) {
                // The original is gone, or another file has its name by now, so this is the file. Only its name was not written down in time.
                let name = part.to_string_lossy();
                let target = HSTRING::from(name.strip_suffix(PART).unwrap_or(&name));
                unsafe { MoveFileExW(&HSTRING::from(part), &target, MOVEFILE_WRITE_THROUGH) }.is_ok()
            } else {
                // Somebody has taken the original away. Half a copy may be all there is, so it is not for us to delete.
                here(from)
            }
        }
        _ => true,
    };
    if done {
        let _ = fs::remove_file(book);
    }
}

/// Move them to folders of the same names on that drive. `step` hears how far it is, 0–1.
pub fn carry(files: &[Big], to: char, step: &dyn Fn(f32)) -> Deed {
    let _busy = CARRYING.lock();
    settle_in(&book());
    if owed(&book()) {
        return Deed::Moved { count: 0, bytes: 0, left: files.len() as u32, to };
    }
    carry_to(files, &PathBuf::from(format!("{to}:\\")), to, &book(), step)
}
fn carry_to(files: &[Big], root: &Path, to: char, book: &Path, step: &dyn Fn(f32)) -> Deed {
    // Every byte is written once and read once more.
    let total = files.iter().map(|f| f.bytes * 2).sum::<u64>().max(1);
    let (mut done, mut count, mut bytes, mut left) = (0, 0, 0, 0);
    for f in files {
        let at = std::cell::Cell::new(done);
        let moved = carry_one(&f.path, &root.join(&f.place), book, &|n| {
            at.set(at.get() + n);
            step(at.get() as f32 / total as f32);
        });
        done += f.bytes * 2;
        match moved {
            Ok(n) => {
                (count, bytes) = (count + 1, bytes + n);
                // Subtitles and the like go with their film. If one cannot, the film is still where it was sent.
                for s in companions(&f.path) {
                    let _ = carry_one(&s, &root.join(&f.place), book, &|_| ());
                }
            }
            Err(_) => left += 1,
        }
    }
    Deed::Moved { count, bytes, left, to }
}
/// Small files next to it that are of no use without it: subtitles, checksums.
fn companions(file: &Path) -> Vec<PathBuf> {
    let (Some(dir), Some(stem)) = (file.parent(), file.file_stem()) else { return vec![] };
    let stem = format!("{}.", stem.to_string_lossy());
    let ours = entries(dir).0.into_iter().filter(|(e, m)| {
        let name = e.file_name().to_string_lossy().into_owned();
        m.is_file() && m.len() < BIG && name.starts_with(&stem) && care::goes_along(&name)
    });
    ours.map(|(e, _)| e.path()).collect()
}

/// Memory at an address that drives can read into without a detour through the cache.
#[repr(align(4096))]
#[derive(Clone, Copy)]
struct Page {
    _bytes: [u8; 4096],
}
struct Buffer(Vec<Page>);
impl Buffer {
    fn new() -> Buffer {
        Buffer(vec![Page { _bytes: [0; 4096] }; 1024])
    }
    fn bytes(&mut self) -> &mut [u8] {
        let n = self.0.len() * 4096;
        // Pages are nothing but bytes, one after the other.
        unsafe { std::slice::from_raw_parts_mut(self.0.as_mut_ptr() as *mut u8, n) }
    }
}

/// What else is written down with a file, above all that it came from the internet: Windows warns before it
/// opens such a file, and must go on doing so. Each is named like `:Zone.Identifier:$DATA`.
fn notes(file: &Path) -> io::Result<Vec<(String, Vec<u8>)>> {
    let mut out = vec![];
    let mut d = WIN32_FIND_STREAM_DATA::default();
    let h = match unsafe { FindFirstStreamW(&HSTRING::from(file), FindStreamInfoStandard, &mut d as *mut _ as _, None) } {
        Ok(h) => h,
        // There is nothing at all, or the drive knows no such thing.
        Err(e) if [ERROR_HANDLE_EOF, ERROR_INVALID_PARAMETER].iter().any(|x| e.code() == x.to_hresult()) => return Ok(out),
        Err(e) => return Err(e.into()),
    };
    let all = loop {
        let name = text(&d.cStreamName);
        // The first one is what is in the file itself.
        if name != "::$DATA" {
            if d.StreamSize > 1 << 20 {
                break Err(io::ErrorKind::FileTooLarge.into());
            }
            let mut path = file.as_os_str().to_owned();
            path.push(&name);
            match fs::read(path) {
                Ok(b) => out.push((name, b)),
                Err(e) => break Err(e),
            }
        }
        match unsafe { FindNextStreamW(h, &mut d as *mut _ as _) } {
            Ok(()) => {}
            Err(e) if e.code() == ERROR_HANDLE_EOF.to_hresult() => break Ok(()),
            Err(e) => break Err(e.into()),
        }
    };
    let _ = unsafe { FindClose(h) };
    all.map(|()| out)
}

/// Let the same people read and change the second file as the first, whatever the folder it is in says.
fn as_private(from: &File, to: &File) -> io::Result<()> {
    let h = |f: &File| HANDLE(f.as_raw_handle());
    let mut need = 0;
    // Fails, and says how much it takes. Units of eight bytes, because it is a structure.
    let _ = unsafe { GetKernelObjectSecurity(h(from), DACL_SECURITY_INFORMATION.0, None, 0, &mut need) };
    let mut buf = vec![0u64; (need as usize).div_ceil(8).max(8)];
    let who = PSECURITY_DESCRIPTOR(buf.as_mut_ptr() as _);
    unsafe {
        GetKernelObjectSecurity(h(from), DACL_SECURITY_INFORMATION.0, Some(who), (buf.len() * 8) as u32, &mut need)?;
        SetKernelObjectSecurity(h(to), DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION, who)?;
    }
    Ok(())
}

/// Copy it, compare the copy with the original byte by byte as it is on the disk, and only then delete
/// the original. All that time it is held on to, so nobody can change it. Never writes over anything.
fn carry_one(from: &Path, dir: &Path, book: &Path, step: &dyn Fn(u64)) -> io::Result<u64> {
    use io::{Error, ErrorKind, Seek, Write};
    let name = from.file_name().ok_or(ErrorKind::InvalidInput)?;
    // Fails while a program has it open for writing, or in a way that does not let it be deleted.
    let mut source = File::options().access_mode((FILE_GENERIC_READ | DELETE).0).share_mode(FILE_SHARE_READ.0).open(from)?;
    let m = source.metadata()?;
    if !m.is_file() || stays(&m) {
        return Err(ErrorKind::PermissionDenied.into());
    }
    fs::create_dir_all(dir)?;
    let target = dir.join(name);
    if target.symlink_metadata().is_ok() {
        return Err(ErrorKind::AlreadyExists.into());
    }
    let mut part = target.clone().into_os_string();
    part.push(PART);
    let part = PathBuf::from(part);
    jot(book, from, &part)?;
    // Nobody else may write to the copy or take it away, neither now nor while it is compared.
    let alone = || {
        let mut o = File::options();
        o.share_mode(FILE_SHARE_READ.0);
        o
    };
    let mut work = || -> io::Result<()> {
        let (mut a, mut b) = (Buffer::new(), Buffer::new());
        let mut out = alone().write(true).access_mode((FILE_GENERIC_WRITE | WRITE_DAC).0).create(true).truncate(true).open(&part)?;
        as_private(&source, &out)?;
        loop {
            let n = source.read(a.bytes())?;
            if n == 0 {
                break;
            }
            if HALT.load(SeqCst) {
                return Err(ErrorKind::Interrupted.into());
            }
            out.write_all(&a.bytes()[..n])?;
            step(n as u64);
        }
        // A drive that cannot keep these refuses, and then the file stays where it was.
        let extra = notes(from)?;
        for (name, bytes) in &extra {
            let mut path = part.as_os_str().to_owned();
            path.push(name);
            fs::write(path, bytes)?;
        }
        if notes(&part)?.len() != extra.len() {
            return Err(ErrorKind::InvalidData.into());
        }
        out.set_times(times(&m)?)?;
        out.sync_all()?;
        drop(out);
        source.seek(io::SeekFrom::Start(0))?;
        let mut copy = alone().read(true).custom_flags(FILE_FLAG_NO_BUFFERING.0).open(&part)?;
        if copy.metadata()?.len() != m.len() {
            return Err(ErrorKind::InvalidData.into());
        }
        let mut left = m.len();
        while left > 0 {
            if HALT.load(SeqCst) {
                return Err(ErrorKind::Interrupted.into());
            }
            let n = left.min(a.bytes().len() as u64) as usize;
            source.read_exact(&mut a.bytes()[..n])?;
            full(&mut copy, b.bytes(), n)?;
            if a.bytes()[..n] != b.bytes()[..n] {
                return Err(ErrorKind::InvalidData.into());
            }
            left -= n as u64;
            step(n as u64);
        }
        drop(copy);
        jot_compared(book)?;
        // Without the right to replace anything, should there be something of that name by now.
        unsafe { MoveFileExW(&HSTRING::from(part.as_path()), &HSTRING::from(target.as_path()), MOVEFILE_WRITE_THROUGH) }.map_err(Error::from)
    };
    if let Err(e) = work() {
        let _ = fs::remove_file(&part);
        // If the drive has gone away with it, it stays written down.
        settle_in(book);
        return Err(e);
    }
    let gone = FILE_DISPOSITION_INFO { DeleteFile: true };
    // The new name has to be on the disk before the original goes. Some program may look into every new file for a moment.
    let flush = |n: u32| {
        std::thread::sleep(Duration::from_millis(200) * n.min(1));
        File::options().write(true).open(&target).and_then(|f| f.sync_all()).ok()
    };
    let r = (0..10)
        .find_map(flush)
        .ok_or(Error::from(ErrorKind::ResourceBusy))
        .and_then(|()| unsafe { SetFileInformationByHandle(HANDLE(source.as_raw_handle()), FileDispositionInfo, &gone as *const _ as _, size_of_val(&gone) as u32) }.map_err(Error::from));
    if r.is_err() {
        // The original is still there and cannot go, so the copy does. It would be in the way the next time.
        let _ = fs::remove_file(&target);
    }
    let _ = fs::remove_file(book);
    r.map(|()| m.len())
}
/// Without the cache, only whole pages can be asked for; the end of the file comes up shorter.
fn full(f: &mut File, b: &mut [u8], n: usize) -> io::Result<()> {
    let mut at = 0;
    while at < n {
        match f.read(&mut b[at..])? {
            0 => return Err(io::ErrorKind::UnexpectedEof.into()),
            k => at += k,
        }
    }
    Ok(())
}
fn times(m: &Metadata) -> io::Result<fs::FileTimes> {
    use std::os::windows::fs::FileTimesExt;
    Ok(fs::FileTimes::new().set_modified(m.modified()?).set_created(m.created()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::fs::FileTimesExt;

    fn clean_in(root: &Path, all: &[Leftover]) -> Vec<Deed> {
        super::clean_in(root, all, &|| true).0
    }
    fn carry_to(files: &[Big], root: &Path, to: char, step: &dyn Fn(f32)) -> Deed {
        let book = root.with_file_name("book.txt");
        let d = super::carry_to(files, root, to, &book, step);
        assert!(!book.exists(), "nothing is left to see to");
        d
    }

    /// A folder of its own for each test, gone afterwards.
    struct Room(PathBuf);
    impl Room {
        fn new(name: &str) -> Room {
            let p = std::env::temp_dir().join(format!("smooth-care-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&p);
            fs::create_dir_all(&p).unwrap();
            Room(p)
        }
        fn file(&self, name: &str, bytes: usize, days: u64) -> PathBuf {
            let p = self.0.join(name);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(&p, vec![7; bytes]).unwrap();
            let t = SystemTime::now() - DAY * days as u32 - Duration::from_secs(60);
            File::options().write(true).open(&p).unwrap().set_times(fs::FileTimes::new().set_modified(t).set_created(t)).unwrap();
            p
        }
        fn browser(&self, name: &str, days: u64) -> PathBuf {
            for f in ["Local State", "Last Version", r"Default\History"] {
                self.file(&format!(r"{name}\{f}"), 100, days);
            }
            self.0.join(name)
        }
        fn found(&self) -> (Vec<Leftover>, Vec<Pile>) {
            let mut w = Walk::new();
            let piles = w.temp(&self.0);
            (w.leftovers, piles)
        }
    }
    impl Drop for Room {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn only_old_leftovers_go() {
        let r = Room::new("old");
        let gone = [r.browser("a", 4), r.browser(r"claude\x\b", 9), r.file("x.tmp", 10, 8)];
        let mut kept = vec![r.browser("new", 1), r.file("y.tmp", 10, 5), r.file(r"work\Default\notes.txt", 10, 90), r.file("letter.docx", 10, 90)];
        // One file that was used yesterday is enough.
        r.browser("used", 30);
        kept.push(r.file(r"used\Default\Cookies", 10, 1));
        let (l, piles) = r.found();
        assert_eq!(l.iter().map(|l| &l.path).collect::<std::collections::BTreeSet<_>>(), gone.iter().collect());
        assert_eq!(l.iter().map(|l| l.bytes).sum::<u64>(), 610);
        let deeds = clean_in(&r.0, &l);
        assert_eq!(deeds, [Deed::Cleaned { kind: Kind::Browser, count: 2, bytes: 600 }, Deed::Cleaned { kind: Kind::Loose, count: 1, bytes: 10 }]);
        assert!(gone.iter().all(|p| !p.exists()) && kept.iter().all(|p| p.exists()));
        assert!(piles.iter().any(|p| p.name == "work" && p.path.ends_with(r"work\Default")), "it may be somebody's work, so it is only pointed out");
        assert!(r.found().0.is_empty());
    }
    #[test]
    fn a_browser_that_runs_keeps_its_folder() {
        let r = Room::new("runs");
        let b = r.browser("b", 9);
        let open = File::open(b.join(r"Default\History")).unwrap();
        let (l, _) = r.found();
        assert_eq!((l.len(), clean_in(&r.0, &l)), (1, vec![]));
        assert!(b.join("Local State").exists());
        drop(open);
        assert_eq!(clean_in(&r.0, &l).len(), 1);
    }
    #[test]
    fn leave_can_be_taken_back() {
        let r = Room::new("leave");
        let all = [r.browser("a", 9), r.browser("b", 9), r.file("x.tmp", 10, 8)];
        let l = r.found().0;
        assert_eq!(super::clean_in(&r.0, &l, &|| false), (vec![], l.clone()));
        assert!(all.iter().all(|p| p.exists()));
        let asked = std::cell::Cell::new(0);
        let once = || asked.replace(asked.get() + 1) == 0;
        let (deeds, left) = super::clean_in(&r.0, &l, &once);
        assert_eq!((deeds.len(), left.len(), all.iter().filter(|p| p.exists()).count()), (1, 2, 2));
        // What somebody uses again is no leftover any more.
        let used = left.iter().find(|l| l.kind == Kind::Browser).unwrap();
        fs::write(used.path.join("Default").join("Preferences"), "x").unwrap();
        assert_eq!(super::clean_in(&r.0, &left, &|| false).1.len(), 1);
    }
    #[test]
    fn what_a_cloud_looks_after_stays() {
        let r = Room::new("cloud");
        for place in ["Films", r"Dropbox (Work)\Films", r"iCloud Photos\a", "Synced"] {
            r.file(&format!(r"{place}\film.mkv"), 1, 5);
            let f = File::options().write(true).open(r.0.join(place).join("film.mkv")).unwrap();
            // Takes no room on the disk: nothing is ever written to it.
            crate::care::tests::sparse(&f, BIG);
            let t = SystemTime::now() - DAY * 5;
            f.set_times(fs::FileTimes::new().set_modified(t).set_created(t)).unwrap();
        }
        let synced = PathBuf::from(r.0.join("Synced").to_string_lossy().to_lowercase());
        let found = Walk::new().big(std::slice::from_ref(&r.0), &[synced]);
        assert_eq!(found.iter().map(|b| b.path.clone()).collect::<Vec<_>>(), [r.0.join(r"Films\film.mkv")]);
        assert!(in_a_cloud(Path::new(r"C:\Users\a\OneDrive - Work\Documents"), &[]) && !in_a_cloud(Path::new(r"C:\Users\a\Videos\Megadeth"), &[]));
        clouds();
    }
    fn sparse(f: &File, bytes: u64) {
        unsafe { DeviceIoControl(HANDLE(f.as_raw_handle()), FSCTL_SET_SPARSE, None, 0, None, 0, None, None) }.unwrap();
        f.set_len(bytes).unwrap();
    }
    #[test]
    fn a_link_to_a_folder_is_followed_once() {
        let (r, other) = (Room::new("home"), Room::new("elsewhere"));
        let link = r.0.join("Videos");
        assert!(std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&link).arg(&other.0).output().unwrap().status.success());
        assert_eq!(real(link.clone()), real(other.0.clone()));
        assert!(!real(link.clone()).unwrap().to_string_lossy().contains('?') && real(r.0.join("nothing")).is_none());
        fs::remove_dir(link).unwrap();
    }
    #[test]
    fn a_copy_is_as_private_as_the_original() {
        let r = Room::new("private");
        let f = film(&r, "a.mkv", 9000);
        let to = r.0.join("disk");
        // Everybody may read whatever is made in the folder it goes to.
        fs::create_dir_all(to.join("Downloads")).unwrap();
        let icacls = |p: &Path, args: &[&str]| String::from_utf8_lossy(&std::process::Command::new("icacls").arg(p).args(args).output().unwrap().stdout).into_owned();
        icacls(&to.join("Downloads"), &["/grant", "*S-1-1-0:(OI)(CI)F"]);
        let people = |p: &Path| {
            let t = icacls(p, &[]).replace(p.to_str().unwrap(), "").replace("(I)", "");
            t.lines().map(str::trim).take_while(|l| !l.is_empty()).map(String::from).collect::<std::collections::BTreeSet<_>>()
        };
        let other = to.join(r"Downloads\other.txt");
        fs::write(&other, "x").unwrap();
        let was = people(&f.path);
        assert!(!was.is_empty() && people(&other) != was);
        assert!(matches!(carry_to(std::slice::from_ref(&f), &to, 'D', &|_| ()), Deed::Moved { count: 1, .. }));
        let there = to.join(r"Downloads\a.mkv");
        assert_eq!(people(&there), was);
        // And it stays that way when the folder is given to somebody.
        icacls(&to.join("Downloads"), &["/grant", "*S-1-5-32-545:(OI)(CI)F"]);
        assert!(people(&there) == was && people(&other).len() > 1);
        const PROTECTED: u16 = 0x1000;
        let (mut buf, mut need, mut control, mut revision) = (vec![0u64; 512], 0, 0u16, 0);
        let who = PSECURITY_DESCRIPTOR(buf.as_mut_ptr() as _);
        let f = File::open(&there).unwrap();
        unsafe {
            GetKernelObjectSecurity(HANDLE(f.as_raw_handle()), DACL_SECURITY_INFORMATION.0, Some(who), 4096, &mut need).unwrap();
            GetSecurityDescriptorControl(who, &mut control, &mut revision).unwrap();
        }
        assert!(control & PROTECTED != 0);
    }
    fn note(book: &Path, from: &Path, part: &Path, compared: bool) {
        jot(book, from, part).unwrap();
        if compared {
            jot_compared(book).unwrap();
        }
    }
    #[test]
    fn a_move_that_was_cut_short_is_settled() {
        let r = Room::new("settle");
        let book = r.0.join("book.txt");
        let (from, target) = (r.0.join("a.mkv"), r.0.join(r"disk\a.mkv"));
        let part = r.0.join(format!(r"disk\a.mkv{PART}"));
        // The original is there: the copy goes.
        for compared in [false, true] {
            fs::write(&from, "whole").unwrap();
            r.file(&format!(r"disk\a.mkv{PART}"), if compared { 5 } else { 3 }, 0);
            note(&book, &from, &part, compared);
            settle_in(&book);
            assert!(from.exists() && !part.exists() && !target.exists() && !book.exists());
        }
        // Only the copy is there, and it had been compared: it gets its name.
        fs::remove_file(&from).unwrap();
        fs::write(&part, "whole").unwrap();
        note(&book, &from, &part, true);
        settle_in(&book);
        assert!(fs::read_to_string(&target).unwrap() == "whole" && !part.exists() && !book.exists());
        // Another file has the name of the original by now: the compared copy is still a file of its own.
        fs::remove_file(&target).unwrap();
        fs::write(&from, "something else").unwrap();
        fs::write(&part, "whole").unwrap();
        note(&book, &from, &part, true);
        settle_in(&book);
        assert!(fs::read_to_string(&target).unwrap() == "whole" && from.exists() && !part.exists() && !book.exists());
        fs::remove_file(&from).unwrap();
        // Nothing is written over, and nothing deleted that may be the only one.
        for compared in [true, false] {
            fs::write(&part, "other").unwrap();
            note(&book, &from, &part, compared);
            settle_in(&book);
            assert!(part.exists() && fs::read_to_string(&target).unwrap() == "whole");
            assert_eq!(owed(&book), compared);
        }
        // Only what we have made ourselves is ever touched.
        fs::write(&from, "whole").unwrap();
        note(&book, &from, &target, true);
        settle_in(&book);
        assert!(target.exists() && from.exists() && !book.exists());
        // The drive is not there at the moment: it is seen to later.
        note(&book, &from, &r.0.join(format!(r"gone\a.mkv{PART}")), true);
        settle_in(&book);
        assert!(book.exists());
    }
    #[test]
    fn used_between_the_look_and_the_deed() {
        let r = Room::new("since");
        let b = r.browser("b", 9);
        let (l, _) = r.found();
        r.file(r"b\Default\Preferences", 5, 0);
        assert!(clean_in(&r.0, &l).is_empty() && b.exists());
    }
    #[test]
    fn work_that_was_cut_short_is_finished() {
        let r = Room::new("short");
        let half = r.file(&format!(r"b{GONE}\Default\History"), 50, 0);
        let (l, _) = r.found();
        assert_eq!(clean_in(&r.0, &l), [Deed::Cleaned { kind: Kind::Browser, count: 1, bytes: 50 }]);
        assert!(!half.parent().unwrap().parent().unwrap().exists());
    }
    #[test]
    fn links_are_never_followed() {
        let (r, other) = (Room::new("links"), Room::new("linked"));
        let precious = other.browser("b", 9);
        let link = r.0.join("link");
        // A junction needs no rights of an administrator.
        let made = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&link).arg(&other.0).output().unwrap();
        assert!(made.status.success());
        assert_eq!(r.found(), (vec![], vec![]));
        let path = link.join("b");
        assert!(clean_in(&r.0, &[Leftover { path, bytes: 1, kind: Kind::Browser }]).is_empty());
        for path in [precious.clone(), r.0.clone(), r.0.join(r"..\x")] {
            assert!(clean_in(&r.0, &[Leftover { path, bytes: 1, kind: Kind::Browser }]).is_empty());
        }
        // A profile with a link in it goes, and what the link leads to stays.
        let b = r.browser("own", 9);
        assert!(std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(b.join("away")).arg(&precious).output().unwrap().status.success());
        assert_eq!(clean_in(&r.0, &r.found().0).len(), 1);
        assert!(!b.exists() && precious.join("Local State").exists());
        fs::remove_dir(link).unwrap();
    }

    fn film(r: &Room, name: &str, bytes: usize) -> Big {
        Big { path: r.file(&format!(r"Downloads\{name}"), bytes, 5), bytes: bytes as u64, place: "Downloads".into() }
    }
    #[test]
    fn a_film_moves_with_its_subtitles() {
        let r = Room::new("film");
        // Not a whole number of pages, and more than one buffer.
        let f = film(&r, "Film.mkv", (4 << 20) + 4097);
        let (was, when) = (fs::read(&f.path).unwrap(), f.path.metadata().unwrap().modified().unwrap());
        r.file(r"Downloads\Film.en.srt", 30, 5);
        r.file(r"Downloads\Films.txt", 30, 5);
        r.file(r"Downloads\Film.docx", 30, 5);
        let heard = std::cell::RefCell::new(vec![]);
        let to = r.0.join("disk");
        let d = carry_to(std::slice::from_ref(&f), &to, 'D', &|v| heard.borrow_mut().push(v));
        assert_eq!(d, Deed::Moved { count: 1, bytes: f.bytes, left: 0, to: 'D' });
        let there = to.join(r"Downloads\Film.mkv");
        assert_eq!((fs::read(&there).unwrap(), there.metadata().unwrap().modified().unwrap()), (was, when));
        assert!(!f.path.exists() && to.join(r"Downloads\Film.en.srt").exists() && ["Films.txt", "Film.docx"].iter().all(|f| r.0.join("Downloads").join(f).exists()));
        assert_eq!(fs::read_dir(to.join("Downloads")).unwrap().count(), 2);
        assert!(heard.borrow().is_sorted() && heard.borrow().last() == Some(&1.0));
    }
    #[test]
    fn where_it_came_from_is_not_forgotten() {
        let r = Room::new("zone");
        let f = film(&r, "setup.msi", 9000);
        let note = |p: &Path| PathBuf::from(format!("{}:Zone.Identifier", p.display()));
        fs::write(note(&f.path), "[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
        let when = f.path.metadata().unwrap().modified().unwrap();
        let to = r.0.join("disk");
        assert_eq!(carry_to(std::slice::from_ref(&f), &to, 'D', &|_| ()), Deed::Moved { count: 1, bytes: 9000, left: 0, to: 'D' });
        let there = to.join(r"Downloads\setup.msi");
        assert_eq!(fs::read_to_string(note(&there)).unwrap(), "[ZoneTransfer]\r\nZoneId=3\r\n");
        assert_eq!(there.metadata().unwrap().modified().unwrap(), when);
        // More than a note: nobody knows what it is, so the file stays.
        let g = film(&r, "odd.iso", 9000);
        fs::write(format!("{}:more", g.path.display()), vec![1; (1 << 20) + 1]).unwrap();
        assert_eq!(carry_to(std::slice::from_ref(&g), &to, 'D', &|_| ()), Deed::Moved { count: 0, bytes: 0, left: 1, to: 'D' });
        assert!(g.path.exists() && fs::read_dir(to.join("Downloads")).unwrap().count() == 1);
    }
    #[test]
    fn what_is_protected_stays() {
        let r = Room::new("protected");
        let f = film(&r, "a.mkv", 9000);
        let mut p = f.path.metadata().unwrap().permissions();
        p.set_readonly(true);
        fs::set_permissions(&f.path, p.clone()).unwrap();
        assert_eq!(carry_to(std::slice::from_ref(&f), &r.0.join("disk"), 'D', &|_| ()), Deed::Moved { count: 0, bytes: 0, left: 1, to: 'D' });
        assert!(f.path.exists());
        #[allow(clippy::permissions_set_readonly_false)]
        p.set_readonly(false);
        fs::set_permissions(&f.path, p).unwrap();
        // The home editions of Windows cannot encrypt files; there is nothing to check there.
        if unsafe { EncryptFileW(&HSTRING::from(f.path.as_path())) }.is_ok() {
            assert_eq!(carry_to(std::slice::from_ref(&f), &r.0.join("disk"), 'D', &|_| ()), Deed::Moved { count: 0, bytes: 0, left: 1, to: 'D' });
            assert!(f.path.exists());
        }
    }
    #[test]
    fn a_program_that_looks_at_new_files_is_waited_for() {
        let r = Room::new("looks");
        let f = film(&r, "a.mkv", 9000);
        let there = r.0.join(r"disk\Downloads\a.mkv");
        let looks = {
            let there = there.clone();
            std::thread::spawn(move || {
                let until = Instant::now() + Duration::from_secs(5);
                while Instant::now() < until {
                    // Lets nobody write to it meanwhile.
                    if let Ok(f) = File::options().read(true).share_mode(FILE_SHARE_READ.0).open(&there) {
                        std::thread::sleep(Duration::from_millis(500));
                        drop(f);
                        return;
                    }
                }
            })
        };
        assert!(matches!(carry_to(std::slice::from_ref(&f), &r.0.join("disk"), 'D', &|_| ()), Deed::Moved { count: 1, .. }));
        assert!(there.exists() && !f.path.exists());
        looks.join().unwrap();
    }
    #[test]
    fn nothing_is_overwritten_or_taken_from_a_program() {
        let r = Room::new("taken");
        let (a, b) = (film(&r, "a.mkv", 9000), film(&r, "b.mkv", 9000));
        let there = r.file(r"disk\Downloads\a.mkv", 5, 1);
        let open = File::options().append(true).open(&b.path).unwrap();
        let d = carry_to(&[a.clone(), b.clone()], &r.0.join("disk"), 'D', &|_| ());
        assert_eq!(d, Deed::Moved { count: 0, bytes: 0, left: 2, to: 'D' });
        assert!(a.path.exists() && b.path.exists() && there.metadata().unwrap().len() == 5);
        assert_eq!(fs::read_dir(r.0.join(r"disk\Downloads")).unwrap().count(), 1, "nothing half done stays behind");
        drop(open);
        assert_eq!(carry_to(&[b], &r.0.join("disk"), 'D', &|_| ()), Deed::Moved { count: 1, bytes: 9000, left: 0, to: 'D' });
    }

    #[test]
    fn this_computer() {
        let h = health();
        assert!(h.total > 0 && h.free < h.total && h.reserved > 0);
        assert!(!h.programs.is_empty() && h.drives.iter().any(|d| d.total > d.free));
    }
    #[test]
    fn its_own_command_line() {
        let me = Held::new(std::process::id(), PROCESS_QUERY_LIMITED_INFORMATION).unwrap();
        assert!(me.command_line().unwrap().contains("smooth_platform"));
        assert!(me.times().unwrap().0 > 0 && me.memory() > 0);
    }
    #[test]
    fn a_listener_and_its_visitor() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let mine = |f: fn(&Row) -> bool| tcp().iter().any(|r| r.pid == std::process::id() && r.port == port && f(r));
        assert!(mine(|r| r.listening) && !mine(|r| r.connected));
        let _client = std::net::TcpStream::connect(l.local_addr().unwrap()).unwrap();
        let _server = l.accept().unwrap();
        assert!(mine(|r| r.connected));
    }
    /// With a real Node.js, where there is one.
    #[test]
    fn a_server_is_found_and_stopped() {
        use std::io::BufRead;
        let r = Room::new("server");
        // Not in the temp folder, because a path with AppData in it is never taken for a project.
        let project = PathBuf::from(std::env::var_os("CARGO_TARGET_TMPDIR").unwrap_or(env!("CARGO_MANIFEST_DIR").into())).join(format!(r"..\..\target\care-{}", std::process::id()));
        let bin = project.join(r"node_modules\vite\bin");
        fs::create_dir_all(&bin).unwrap();
        let project = fs::canonicalize(&project).unwrap();
        let project = PathBuf::from(project.to_string_lossy().trim_start_matches(r"\\?\").to_string());
        let script = project.join(r"node_modules\vite\bin\vite.js");
        fs::write(&script, "const c=require('child_process').spawn(process.execPath,['-e','setInterval(()=>{},1e3)']);require('net').createServer(()=>{}).listen(0,'127.0.0.1',function(){console.log(this.address().port+' '+c.pid)})").unwrap();
        let node = std::process::Command::new("node").arg(&script).arg("--token=secret").stdout(std::process::Stdio::piped()).spawn();
        if let Ok(mut node) = node {
            let mut line = String::new();
            io::BufReader::new(node.stdout.take().unwrap()).read_line(&mut line).unwrap();
            let (port, helper) = line.trim().split_once(' ').unwrap();
            let (port, helper): (u16, u32) = (port.parse().unwrap(), helper.parse().unwrap());
            let find = || servers().into_iter().find(|s| s.id.0 == node.id());
            let s = find().expect("it is found");
            assert_eq!((s.tool.as_str(), s.port, s.visitors, PathBuf::from(&s.project)), ("Vite", port, 0, project.clone()));
            assert!(!format!("{s:?}").contains("secret"));
            let visitor = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            assert_eq!(find().unwrap().visitors, 1);
            assert_eq!(stop(s.id, true), None, "somebody is there");
            assert_eq!(stop((s.id.0, s.id.1 + 1), false), None, "another process with the same number");
            drop(visitor);
            assert_eq!(stop(s.id, false).map(|d| matches!(d, Deed::Stopped { name, .. } if name == s.name())), Some(true));
            node.wait().unwrap();
            std::thread::sleep(Duration::from_millis(200));
            assert!(!processes().iter().any(|p| p.pid == helper && p.name == "node"));
        }
        fs::remove_dir_all(&project).unwrap();
        drop(r);
    }
}
