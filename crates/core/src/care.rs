//! Looking after the computer: what Care may see to by itself, and what needs the user.
//!
//! By itself it does two things only, and those only once it is allowed to: it deletes what automated tests and programs have left in the temp
//! folder, and it stops development servers nobody uses. Everything else, above all whatever a person may
//! have made, is only pointed out.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;

const GB: u64 = 1 << 30;
const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;

/// Seconds between two looks.
pub const LOOK: i64 = 600;
/// A server nobody has used for that long is worth a word.
pub const FORGOTTEN: i64 = 4 * HOUR;
/// And after that it may be stopped.
pub const LET_GO: i64 = 8 * HOUR;
/// Days a browser made for a test, and a loose temporary file, must have been left alone.
pub const BROWSER_DAYS: u64 = 3;
pub const LOOSE_DAYS: u64 = 7;
/// Less than this is not worth pointing out.
const PILE: u64 = GB;
const BIG: u64 = 5 * GB;
/// As many leftovers are named before anybody is asked to delete them.
const NAMED: usize = 3;
/// How long something stays away that was put off.
const LATER: i64 = 7 * DAY;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drive {
    pub letter: char,
    /// An SSD; `None` when the drive does not say.
    pub fast: Option<bool>,
    /// It remembers who may read a file. Without that, everybody could.
    pub private: bool,
    pub free: u64,
    pub total: u64,
}

/// A process is the same one only if it also started at the same time: Windows gives numbers out again.
pub type Id = (u32, i64);

/// A development server.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Server {
    pub id: Id,
    pub tool: String,
    /// The folder it serves.
    pub project: String,
    pub port: u16,
    /// Connections at the moment.
    pub visitors: u32,
    /// Of itself and everything it started: bytes, and milliseconds of processor time so far.
    pub memory: u64,
    pub cpu: u64,
}
impl Server {
    pub fn name(&self) -> &str {
        self.project.rsplit('\\').next().unwrap_or(&self.project)
    }
}

/// What a quick look sees.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Health {
    pub total: u64,
    pub free: u64,
    /// What programs have been promised, in memory and in the page file together.
    pub reserved: u64,
    /// The hungriest first.
    pub programs: Vec<(String, u64)>,
    pub servers: Vec<Server>,
    pub drives: Vec<Drive>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    /// The profile of a browser that an automated test started.
    Browser,
    /// A `.tmp` file that lies about in the temp folder.
    Loose,
}
/// Something that can go, without asking if Care may act by itself.
#[derive(Clone, Debug, PartialEq)]
pub struct Leftover {
    pub path: PathBuf,
    pub bytes: u64,
    pub kind: Kind,
}
/// Old temporary files nobody can vouch for.
#[derive(Clone, Debug, PartialEq)]
pub struct Pile {
    /// Its name in the temp folder.
    pub name: String,
    /// Where most of it is.
    pub path: PathBuf,
    pub bytes: u64,
}
/// A large file among the user's own.
#[derive(Clone, Debug, PartialEq)]
pub struct Big {
    pub path: PathBuf,
    pub bytes: u64,
    /// The folder it is in, from the personal one on: `Downloads\Films`.
    pub place: String,
}

/// What a thorough look sees.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Storage {
    pub leftovers: Vec<Leftover>,
    pub piles: Vec<Pile>,
    pub big: Vec<Big>,
}

/// Something only the user can decide.
#[derive(Clone, Debug, PartialEq)]
pub enum Need {
    Memory {
        free: u64,
        total: u64,
        reserved: u64,
        top: Vec<(String, u64)>,
    },
    Drive {
        letter: char,
        free: u64,
    },
    Server {
        server: Server,
        quiet: i64,
    },
    Pile(Pile),
    Big {
        files: Vec<Big>,
        bytes: u64,
        to: char,
    },
    /// What Care would have deleted if it were allowed to, and the largest of it by name.
    Leftovers {
        count: usize,
        bytes: u64,
        top: Vec<(String, u64)>,
    },
}
impl Need {
    /// Stays the same from one look to the next.
    pub fn key(&self) -> String {
        match self {
            Need::Memory { .. } => "memory".into(),
            Need::Drive { letter, .. } => format!("drive {letter}"),
            Need::Server { server, .. } => format!("server {} {}", server.id.0, server.id.1),
            Need::Pile(p) => format!("pile {}", p.name),
            Need::Big { .. } => "big".into(),
            Need::Leftovers { .. } => "leftovers".into(),
        }
    }
    /// The computer suffers from it now.
    pub fn urgent(&self) -> bool {
        matches!(self, Need::Memory { .. } | Need::Drive { .. })
    }
}

/// Something Care has seen to.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Deed {
    Cleaned {
        kind: Kind,
        count: u32,
        bytes: u64,
    },
    Stopped {
        name: String,
        memory: u64,
    },
    /// Only ever when told to. `left`: files that had to stay where they were.
    Moved {
        count: u32,
        bytes: u64,
        left: u32,
        to: char,
    },
}

/// What one look sends to the interface.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub needs: Vec<Need>,
    /// Servers that will be stopped, and in how many seconds of quiet.
    pub soon: Vec<(Server, i64)>,
    pub deeds: Vec<Deed>,
}

#[derive(Clone, Copy, Debug, Default)]
struct Quiet {
    secs: i64,
    cpu: u64,
}

/// What can only be known by looking more than once.
#[derive(Debug, Default)]
pub struct Watch {
    last: Option<i64>,
    servers: HashMap<Id, Quiet>,
    kept: HashSet<Id>,
    /// Looks in a row that found little memory.
    tight: u32,
}
impl Watch {
    pub fn look(&mut self, h: &Health, now: i64) {
        // Time asleep does not count, and neither does a clock that was changed.
        let passed = self.last.map_or(0, |l| (now - l).clamp(0, 2 * LOOK));
        self.last = Some(now);
        let was = std::mem::take(&mut self.servers);
        for s in &h.servers {
            let secs = match was.get(&s.id) {
                // It works although nobody is connected: files are being changed, or somebody came and went.
                // An idle one takes next to nothing, so a little is enough to be on the safe side.
                Some(q) if s.visitors == 0 && s.cpu.saturating_sub(q.cpu) as i64 <= 200 + passed => q.secs + passed,
                _ => 0,
            };
            self.servers.insert(s.id, Quiet { secs, cpu: s.cpu });
        }
        self.kept.retain(|id| h.servers.iter().any(|s| s.id == *id));
        let tight = h.total > 0 && h.free < h.total / 8 && h.reserved > h.total;
        self.tight = if tight { self.tight + 1 } else { 0 };
    }
    pub fn quiet(&self, id: Id) -> i64 {
        self.servers.get(&id).map_or(0, |q| q.secs)
    }
    /// Leave this one alone until it ends.
    pub fn keep(&mut self, id: Id) {
        self.kept.insert(id);
    }
    /// The servers to stop now.
    pub fn done<'h>(&self, h: &'h Health) -> Vec<&'h Server> {
        h.servers.iter().filter(|s| !self.kept.contains(&s.id) && self.quiet(s.id) >= LET_GO).collect()
    }
}

/// `alone`: Care may act by itself, so what it will see to anyway is no question for the user.
pub fn report(h: &Health, w: &Watch, s: &Storage, alone: bool) -> Report {
    let mut r = Report::default();
    // Once can be a program that is just starting.
    if w.tight >= 2 {
        r.needs.push(Need::Memory { free: h.free, total: h.total, reserved: h.reserved, top: h.programs.iter().take(2).cloned().collect() });
    }
    for d in h.drives.iter().filter(|d| d.total > 0 && (d.free < d.total / 20 || d.free < d.total / 10 && d.free < 20 * GB)) {
        r.needs.push(Need::Drive { letter: d.letter, free: d.free });
    }
    for v in h.servers.iter().filter(|v| !w.kept.contains(&v.id)) {
        let quiet = w.quiet(v.id);
        if quiet >= FORGOTTEN {
            if alone {
                r.soon.push((v.clone(), (LET_GO - quiet).max(0)));
            } else {
                r.needs.push(Need::Server { server: v.clone(), quiet });
            }
        }
    }
    r.needs.extend(s.piles.iter().filter(|p| p.bytes >= PILE).cloned().map(Need::Pile));
    r.needs.extend(large(h, s).map(|(files, to)| Need::Big { bytes: files.iter().map(|b| b.bytes).sum(), files, to }));
    let bytes = s.leftovers.iter().map(|l| l.bytes).sum();
    if !alone && bytes >= PILE {
        let mut all: Vec<&Leftover> = s.leftovers.iter().collect();
        all.sort_by_key(|l| std::cmp::Reverse(l.bytes));
        let top = all.iter().take(NAMED).map(|l| (short(&l.path), l.bytes)).collect();
        r.needs.push(Need::Leftovers { count: all.len(), bytes, top });
    }
    r
}

/// The end of a path, enough to know it by.
fn short(p: &std::path::Path) -> String {
    let parts: Vec<_> = p.components().map(|c| c.as_os_str().to_string_lossy()).collect();
    parts[parts.len().saturating_sub(2)..].join("\\")
}

/// Large files on the fast drive, and the slow one that has room for them.
pub fn large(h: &Health, s: &Storage) -> Option<(Vec<Big>, char)> {
    let on = |p: &std::path::Path| {
        let c = p.to_str()?.chars().next()?.to_ascii_uppercase();
        h.drives.iter().find(|d| d.letter == c)
    };
    let files: Vec<Big> = s.big.iter().filter(|b| on(&b.path).is_some_and(|d| d.fast == Some(true))).cloned().collect();
    let bytes: u64 = files.iter().map(|b| b.bytes).sum();
    let to = h.drives.iter().filter(|d| d.fast == Some(false) && d.private).max_by_key(|d| d.free)?;
    (bytes >= BIG && to.free > bytes + bytes / 5 + 10 * GB).then_some((files, to.letter))
}

/// What is kept between two runs.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Diary {
    /// The newest last, with the time in seconds since 1970.
    pub deeds: Vec<(i64, Deed)>,
    /// What was put off, until when.
    pub later: BTreeMap<String, i64>,
    /// What the pill has mentioned already.
    pub told: BTreeSet<String>,
}
impl Diary {
    pub fn note(&mut self, deeds: &[Deed], now: i64) {
        self.deeds.extend(deeds.iter().map(|d| (now, d.clone())));
        self.deeds.retain(|d| now - d.0 < 30 * DAY);
        let old = self.deeds.len().saturating_sub(50);
        self.deeds.drain(..old);
    }
    /// Bytes on the disk that were freed in the last thirty days.
    pub fn freed(&self) -> u64 {
        self.deeds.iter().map(|d| if let Deed::Cleaned { bytes, .. } = d.1 { bytes } else { 0 }).sum()
    }
    pub fn put_off(&mut self, key: String, now: i64) {
        self.later.insert(key, now + LATER);
    }
    /// Without what was put off.
    pub fn open(&self, needs: Vec<Need>, now: i64) -> Vec<Need> {
        needs.into_iter().filter(|n| self.later.get(&n.key()).is_none_or(|t| *t <= now)).collect()
    }
    /// What the pill has not mentioned yet, the most pressing first. Something that went away and came
    /// back is mentioned again.
    pub fn news<'n>(&mut self, needs: &'n [Need], now: i64) -> Vec<&'n Need> {
        self.later.retain(|_, t| *t > now);
        self.told.retain(|k| needs.iter().any(|n| n.key() == *k));
        let mut new: Vec<&Need> = needs.iter().filter(|n| !self.told.contains(&n.key())).collect();
        self.told.extend(new.iter().map(|n| n.key()));
        new.sort_by_key(|n| !n.urgent());
        new
    }
}

/// Files that lose nothing by being somewhere else: films, music, disc images, archives, installers. Others may
/// belong to a program that would look for them in vain. So may an `.exe`: it can be the program itself.
pub fn movable(name: &str) -> bool {
    const KINDS: &str = " mkv mp4 m4v avi mov wmv webm mpg mpeg ts m2ts flac wav iso img zip 7z rar tar gz xz bz2 zst msi apk ";
    let name = name.to_lowercase();
    // One part of an archive is worth nothing without the others, and the last one is often a small file.
    let part = |stem: &str| stem.rsplit_once(".part").is_some_and(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    name.rsplit_once('.').is_some_and(|(stem, e)| !e.is_empty() && !e.contains(' ') && KINDS.contains(&format!(" {e} ")) && !part(stem))
}
/// What belongs to a film or an archive and is of no use without it. Anything else of the same name may be somebody's work.
pub fn goes_along(name: &str) -> bool {
    const KINDS: &str = " srt sub idx ass ssa vtt nfo cue md5 sha1 sha256 sha512 sig asc ";
    name.rsplit_once('.').is_some_and(|(_, e)| !e.is_empty() && !e.contains(' ') && KINDS.contains(&format!(" {} ", e.to_lowercase())))
}

// Which programs are servers.

const RUNTIMES: [&str; 5] = ["node", "deno", "bun", "python", "ruby"];
/// The folder of the tool in `node_modules`, and its name. Only these are ever stopped: what else a
/// runtime may be doing while it listens, nobody knows.
const TOOLS: [(&str, &str); 12] = [
    ("astro", "Astro"),
    ("next", "Next.js"),
    ("nuxt", "Nuxt"),
    ("nuxi", "Nuxt"),
    ("vite", "Vite"),
    ("webpack-dev-server", "webpack"),
    ("react-scripts", "React"),
    ("@angular", "Angular"),
    ("gatsby", "Gatsby"),
    ("expo", "Expo"),
    ("parcel", "Parcel"),
    ("wrangler", "Wrangler"),
];

/// `name` is that of a program that runs scripts, in small letters and without `.exe`.
pub fn runs_scripts(name: &str) -> bool {
    RUNTIMES.contains(&name)
}

/// Programs that a server starts to do its work, and that end with it. It may also have opened an editor or a
/// browser, and those belong to the user.
pub fn helps(name: &str) -> bool {
    runs_scripts(name) || ["esbuild", "workerd", "cmd", "conhost"].contains(&name)
}

/// The tool and the folder of the project, if this command line starts a development server.
pub fn dev_server(line: &str) -> Option<(&'static str, String)> {
    let args = arguments(line);
    // What the runtime runs is the first thing after it that is no option. Whatever follows is for the script, and
    // can name any file. An option with a value of its own hides the script, and then nothing is known.
    let at = 1 + args.iter().skip(1).position(|a| !a.starts_with('-') && a != "run")?;
    if ["-r", "--require", "--import", "--loader", "--experimental-loader", "--preload", "-C", "--conditions"].contains(&args[at - 1].as_str()) {
        return None;
    }
    let mut s: Vec<&str> = vec![];
    for x in args[at].split(['\\', '/']).filter(|x| !x.is_empty() && *x != ".") {
        if x != ".." {
            s.push(x);
        } else if s.len() > 1 {
            s.pop();
        }
    }
    let modules = |x: &&str| x.eq_ignore_ascii_case("node_modules");
    let (first, last) = (s.iter().position(modules)?, s.iter().rposition(modules)?);
    let own = ["appdata", "program files", "program files (x86)", "programdata", "windows"];
    let drive = s[0].len() == 2 && s[0].ends_with(':');
    if first < 2 || !drive || s[..first].iter().any(|x| own.contains(&x.to_lowercase().as_str())) {
        return None;
    }
    // The package it is from. A folder of that name further down says nothing.
    let tool = TOOLS.iter().find(|t| s.get(last + 1).is_some_and(|x| t.0.eq_ignore_ascii_case(x)))?.1;
    let project = s[..first].join("\\");
    // The same tools also build, check and deploy, and those must be left to finish.
    let busy = ["build", "check", "deploy", "export", "generate", "sync", "test", "add", "install"];
    (!args[at + 1..].iter().any(|a| busy.contains(&a.as_str()))).then_some((tool, project))
}

/// Quotes keep spaces together; paths need no more than that.
fn arguments(line: &str) -> Vec<String> {
    let (mut out, mut cur, mut quoted) = (vec![], String::new(), false);
    for c in line.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASTRO: &str = r#"node   "D:\work\my site\node_modules\.bin\\..\astro\bin\astro.mjs" dev"#;

    fn server(visitors: u32, cpu: u64) -> Server {
        Server { id: (7, 100), tool: "Astro".into(), project: r"D:\work\my site".into(), port: 4321, visitors, memory: 485 << 20, cpu }
    }
    fn with(s: Server) -> Health {
        Health { servers: vec![s], ..Default::default() }
    }
    /// Looks every ten minutes for that many hours.
    fn hours(w: &mut Watch, h: &Health, from: i64, n: i64) -> i64 {
        for i in 1..=n * 6 {
            w.look(h, from + i * LOOK);
        }
        from + n * HOUR
    }
    fn drives() -> Vec<Drive> {
        let d = |letter, fast, free, total| Drive { letter, fast: Some(fast), private: true, free: free * GB, total: total * GB };
        vec![d('C', true, 70, 238), d('D', false, 800, 931)]
    }
    fn film(gb: u64) -> Storage {
        Storage { big: vec![Big { path: r"C:\Users\a\Downloads\film.mkv".into(), bytes: gb * GB, place: "Downloads".into() }], ..Default::default() }
    }

    #[test]
    fn a_server_is_stopped_after_eight_quiet_hours() {
        let (mut w, h) = (Watch::default(), with(server(0, 5000)));
        w.look(&h, 0);
        assert_eq!(report(&h, &w, &Storage::default(), true), Report::default());
        let t = hours(&mut w, &h, 0, 4);
        let r = report(&h, &w, &Storage::default(), true);
        assert_eq!((r.needs.len(), r.soon[0].1), (0, 4 * HOUR), "Care sees to it, so nobody is asked");
        let r = report(&h, &w, &Storage::default(), false);
        assert!(matches!(&r.needs[..], [Need::Server { quiet, .. }] if *quiet == 4 * HOUR) && r.soon.is_empty());
        assert!(w.done(&h).is_empty());
        hours(&mut w, &h, t, 4);
        assert_eq!(w.done(&h).len(), 1);
    }
    #[test]
    fn a_visitor_or_work_starts_the_count_again() {
        let (mut w, idle) = (Watch::default(), with(server(0, 5000)));
        w.look(&idle, 0);
        let t = hours(&mut w, &idle, 0, 7);
        w.look(&with(server(1, 5000)), t + 1);
        assert_eq!(w.quiet((7, 100)), 0);
        let t = hours(&mut w, &idle, t, 7);
        // Nobody is there, but it has worked for a second in ten minutes.
        w.look(&with(server(0, 6000)), t + LOOK);
        assert_eq!(w.quiet((7, 100)), 0);
        // The little an idle one does is no work.
        w.look(&with(server(0, 6500)), t + 2 * LOOK);
        assert_eq!(w.quiet((7, 100)), LOOK);
    }
    #[test]
    fn sleep_does_not_count() {
        let (mut w, h) = (Watch::default(), with(server(0, 0)));
        w.look(&h, 0);
        w.look(&h, 12 * HOUR);
        assert_eq!(w.quiet((7, 100)), 2 * LOOK);
        w.look(&h, 5 * HOUR);
        assert_eq!(w.quiet((7, 100)), 2 * LOOK, "the clock was put back");
    }
    #[test]
    fn a_new_process_with_an_old_number() {
        let (mut w, h) = (Watch::default(), with(server(0, 0)));
        w.look(&h, 0);
        let t = hours(&mut w, &h, 0, 9);
        let other = with(Server { id: (7, 9999), ..server(0, 0) });
        w.look(&other, t);
        assert!(w.done(&other).is_empty());
    }
    #[test]
    fn what_is_kept_is_left_alone() {
        let (mut w, h) = (Watch::default(), with(server(0, 0)));
        w.look(&h, 0);
        w.keep((7, 100));
        hours(&mut w, &h, 0, 20);
        assert!(w.done(&h).is_empty());
        for alone in [true, false] {
            assert_eq!(report(&h, &w, &Storage::default(), alone), Report::default());
        }
    }
    #[test]
    fn memory_must_be_short_twice() {
        let h = Health { total: 8 * GB, free: GB / 2, reserved: 13 * GB, programs: vec![("VS Code".into(), 3 * GB)], ..Default::default() };
        let mut w = Watch::default();
        w.look(&h, 0);
        assert!(report(&h, &w, &Storage::default(), true).needs.is_empty());
        w.look(&h, LOOK);
        assert!(matches!(&report(&h, &w, &Storage::default(), true).needs[..], [Need::Memory { .. }]));
        let better = Health { free: 3 * GB, ..h };
        w.look(&better, 2 * LOOK);
        assert!(report(&better, &w, &Storage::default(), true).needs.is_empty());
    }
    #[test]
    fn full_drives() {
        let full = |free, total| {
            let h = Health { drives: vec![Drive { letter: 'C', fast: None, private: true, free: free * GB, total: total * GB }], ..Default::default() };
            !report(&h, &Watch::default(), &Storage::default(), true).needs.is_empty()
        };
        assert!(full(9, 238) && full(20, 238 * 2));
        assert!(!full(70, 238) && !full(90, 931), "nine percent of a large drive is still a lot");
    }
    #[test]
    fn large_files_need_somewhere_to_go() {
        let needs = |h: &Health, s: &Storage| report(h, &Watch::default(), s, true).needs;
        let mut h = Health { drives: drives(), ..Default::default() };
        assert!(matches!(&needs(&h, &film(12))[..], [Need::Big { to: 'D', .. }]));
        assert!(needs(&h, &film(3)).is_empty());
        h.drives[1].free = 20 * GB;
        assert!(!needs(&h, &film(12)).iter().any(|n| matches!(n, Need::Big { .. })));
        h.drives = drives();
        h.drives[0].fast = None;
        assert!(needs(&h, &film(12)).is_empty());
        h.drives = drives();
        h.drives[1].private = false;
        assert!(needs(&h, &film(12)).is_empty(), "everybody could read them there");
        h.drives.pop();
        assert!(needs(&h, &film(12)).is_empty());
    }
    #[test]
    fn small_piles_are_nothing() {
        let pile = |bytes| Storage { piles: vec![Pile { name: "claude".into(), path: "x".into(), bytes }], ..Default::default() };
        let count = |s: &Storage| report(&Health::default(), &Watch::default(), s, true).needs.len();
        assert_eq!((count(&pile(GB - 1)), count(&pile(GB))), (0, 1));
    }

    #[test]
    fn leftovers_are_a_question_only_if_care_may_not_act() {
        let l = |n: u64| Leftover { path: format!(r"C:\Temp\tests\{n}").into(), bytes: n * GB / 2, kind: Kind::Browser };
        let s = Storage { leftovers: vec![l(1), l(4), l(2), l(3)], ..Default::default() };
        let needs = |alone| report(&Health::default(), &Watch::default(), &s, alone).needs;
        let top = [4, 3, 2].map(|n| (format!(r"tests\{n}"), n * GB / 2)).to_vec();
        assert_eq!((needs(true), needs(false)), (vec![], vec![Need::Leftovers { count: 4, bytes: 5 * GB, top }]), "and it says what they are");
    }

    #[test]
    fn told_once_and_again_when_it_comes_back() {
        let needs = vec![Need::Pile(Pile { name: "claude".into(), path: "x".into(), bytes: GB }), Need::Drive { letter: 'C', free: GB }];
        let mut d = Diary::default();
        assert_eq!(d.news(&needs, 0), [&needs[1], &needs[0]], "what is urgent comes first");
        assert!(d.news(&needs, 1).is_empty());
        assert!(d.news(&[], 2).is_empty());
        assert_eq!(d.news(&needs, 3).len(), 2);
    }
    #[test]
    fn put_off_for_a_week() {
        let needs = vec![Need::Drive { letter: 'C', free: GB }];
        let mut d = Diary::default();
        d.put_off(needs[0].key(), 0);
        assert!(d.open(needs.clone(), 6 * DAY).is_empty());
        assert_eq!(d.open(needs.clone(), 7 * DAY), needs);
        d.news(&needs, 7 * DAY);
        assert!(d.later.is_empty());
    }
    #[test]
    fn the_diary_ends_somewhere() {
        let clean = |bytes| Deed::Cleaned { kind: Kind::Browser, count: 1, bytes };
        let mut d = Diary::default();
        d.note(&[clean(5), Deed::Stopped { name: "site".into(), memory: 9 }], 0);
        assert_eq!(d.freed(), 5);
        d.note(&vec![clean(1); 60], DAY);
        assert_eq!((d.deeds.len(), d.freed()), (50, 50));
        d.note(&[], 40 * DAY);
        assert_eq!(d, Diary::default());
        d.note(&[clean(7)], 0);
        assert_eq!(serde_json::from_str::<Diary>(&serde_json::to_string(&d).unwrap()).unwrap(), d);
    }

    #[test]
    fn servers_by_their_command_line() {
        assert_eq!(dev_server(ASTRO), Some(("Astro", r"D:\work\my site".into())));
        assert_eq!(dev_server(r"node C:/code/shop/node_modules/next/dist/bin/next"), Some(("Next.js", r"C:\code\shop".into())));
        assert_eq!(dev_server(r"node C:\shop\node_modules\vite\bin\vite.js --port 80 preview").map(|s| s.0), Some("Vite"));
        assert_eq!(dev_server(r"node D:\a\site\node_modules\.pnpm\vite@5.0.0\node_modules\vite\bin\vite.js"), Some(("Vite", r"D:\a\site".into())));
        assert_eq!(dev_server(r"bun run D:\a\node_modules\@angular\cli\bin\ng.js serve").map(|s| s.0), Some("Angular"));
        assert_eq!(server(0, 0).name(), "my site");
    }
    #[test]
    fn what_a_server_takes_with_it() {
        assert!(["node", "esbuild", "cmd"].into_iter().all(helps));
        assert!(!["code", "msedge", "chrome", "powershell", "explorer", "devenv"].into_iter().any(helps));
    }
    #[test]
    fn what_may_be_moved() {
        assert!(["Film.2026.MKV", "setup.msi", "a.7z", "part2.zip", "a.party.rar"].into_iter().all(movable));
        assert!(!["machine.vhdx", "mail.pst", "data", "x.", "a.mkv mp4", "base.sqlite", ".part", "game.exe", "a.part1.rar", "b.PART02.RAR"].into_iter().any(movable));
        assert!(["Film.en.SRT", "a.zip.sha256"].into_iter().all(goes_along) && !["Film.docx", "Film.txt", "Film", "srt"].into_iter().any(goes_along));
    }
    #[test]
    fn everything_else_is_left_alone() {
        for line in [
            "",
            "node",
            "node server.js",
            r"node D:\astro\server.js",
            r"node D:\work\site\node_modules\some-database\bin\serve.js",
            r"node node_modules\vite\bin\vite.js",
            r#"node "C:\Users\a\AppData\Local\app\node_modules\vite\bin\vite.js" dev"#,
            r#""C:\Program Files\nodejs\node.exe" "C:\Program Files\App\node_modules\vite\x.js""#,
            r"node D:\work\site\node_modules\astro\bin\astro.mjs build",
            r"node D:\work\site\node_modules\wrangler\bin\wrangler.js --env x deploy",
            r"node D:\node_modules\vite\bin\vite.js",
            r"node server.js --config D:\x\node_modules\vite\config.js",
            r"node D:\work\site\node_modules\queue\dist\next\worker.js",
            r"node D:\work\site\node_modules\vite\node_modules\esbuild\bin\esbuild",
            r"node D:\..\..\node_modules\vite\bin\vite.js",
            r"node D:\work\site\node_modules",
            r"node --require D:\work\site\node_modules\next\dist\hook.js server.js",
        ] {
            assert_eq!(dev_server(line), None, "{line}");
        }
    }
}
