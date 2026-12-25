//! Which programs are running, kept once for everyone who asks.
//!
//! A snapshot of every process with its name takes Windows about 8 ms; their
//! ids alone take a few hundredths of one. So each look lists the ids, and
//! only a process not seen before is asked for its name. A program found is
//! known by its id and when it started: while that one still runs, nothing is
//! listed at all.

use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex, PoisonError};

/// When a process started, as its id is looked up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Born {
    At(u64),
    /// Windows doesn't let us open it (a service, another user's).
    Refused,
    /// No longer running.
    Gone,
}

/// What Windows is asked. A test asks its own.
trait Ask {
    fn ids(&mut self) -> Option<Vec<u32>>;
    fn born(&mut self, pid: u32) -> Born;
    /// Its file name, from the process itself: cheap, for one.
    fn name(&mut self, pid: u32) -> Option<String>;
    /// Every process's id and file name: dear, whatever for.
    fn snapshot(&mut self) -> Vec<(u32, String)>;
}

struct Known {
    born: Born,
    name: String,
}

struct Roster<A> {
    ask: A,
    known: HashMap<u32, Known>,
}

impl<A: Ask> Roster<A> {
    fn new(ask: A) -> Self {
        Self { ask, known: HashMap::new() }
    }

    /// Whether any of these programs runs now.
    fn any(&mut self, names: &[&str]) -> bool {
        // One found before and still there: nothing to list.
        let found: Vec<(u32, Born)> = self.known.iter().filter(|(_, k)| named(&k.name, names)).map(|(pid, k)| (*pid, k.born)).collect();
        if found.into_iter().any(|(pid, born)| born != Born::Refused && self.ask.born(pid) == born) {
            return true;
        }
        if !self.look() {
            return self.ask.snapshot().iter().any(|(_, name)| named(name, names));
        }
        self.known.values().any(|k| named(&k.name, names))
    }

    /// Brings the names up to date; false when Windows wouldn't list the ids.
    fn look(&mut self) -> bool {
        let Some(ids) = self.ask.ids() else { return false };
        let here: HashSet<u32> = ids.iter().copied().collect();
        self.known.retain(|pid, _| here.contains(pid));
        // An id is used again once its process has ended: the same process is
        // the one that also started at the same moment.
        let mut new = Vec::new();
        for pid in here {
            match self.ask.born(pid) {
                Born::Gone => {
                    self.known.remove(&pid);
                }
                born if self.known.get(&pid).is_some_and(|k| k.born == born) => {}
                born => new.push((pid, born)),
            }
        }
        // Each is asked for its name; one that won't say needs the snapshot,
        // which then names them all.
        let mut unnamed = Vec::new();
        if new.iter().any(|(_, born)| *born == Born::Refused) {
            unnamed = new;
        } else {
            for (pid, born) in new {
                match self.ask.name(pid) {
                    Some(name) => {
                        self.known.insert(pid, Known { born, name });
                    }
                    None => unnamed.push((pid, born)),
                }
            }
        }
        if !unnamed.is_empty() {
            let all: HashMap<u32, String> = self.ask.snapshot().into_iter().collect();
            for (pid, born) in unnamed {
                match all.get(&pid) {
                    Some(name) => {
                        self.known.insert(pid, Known { born, name: name.clone() });
                    }
                    None => {
                        self.known.remove(&pid);
                    }
                }
            }
        }
        true
    }
}

fn named(name: &str, names: &[&str]) -> bool {
    names.iter().any(|n| name.eq_ignore_ascii_case(n))
}

struct Windows;

impl Ask for Windows {
    fn ids(&mut self) -> Option<Vec<u32>> {
        use windows::Win32::System::ProcessStatus::K32EnumProcesses;
        let mut ids = vec![0u32; 1024];
        loop {
            let (room, mut used) = ((ids.len() * 4) as u32, 0u32);
            // SAFETY: the buffer and its size in bytes go together.
            if !unsafe { K32EnumProcesses(ids.as_mut_ptr(), room, &mut used) }.as_bool() {
                return None;
            }
            // Full means there may be more.
            if used < room {
                ids.truncate(used as usize / 4);
                return Some(ids);
            }
            ids.resize(ids.len() * 2, 0);
        }
    }

    fn born(&mut self, pid: u32) -> Born {
        use windows::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED, FILETIME};
        use windows::Win32::System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
        // SAFETY: limited access is enough for the times; the handle is closed here.
        unsafe {
            let process = match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                Ok(p) => p,
                Err(e) if e.code() == ERROR_ACCESS_DENIED.to_hresult() => return Born::Refused,
                Err(_) => return Born::Gone,
            };
            let (mut created, mut exited, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
            let read = GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user);
            let _ = CloseHandle(process);
            let whole = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
            match read {
                // Ended, and only kept because something holds a handle to it.
                Ok(()) if whole(exited) != 0 => Born::Gone,
                Ok(()) => Born::At(whole(created)),
                Err(_) => Born::Refused,
            }
        }
    }

    fn name(&mut self, pid: u32) -> Option<String> {
        crate::focus::image_name(pid)
    }

    fn snapshot(&mut self) -> Vec<(u32, String)> {
        crate::process::list().into_iter().map(|p| (p.pid, p.exe)).collect()
    }
}

static ROSTER: LazyLock<Mutex<Roster<Windows>>> = LazyLock::new(|| Mutex::new(Roster::new(Windows)));

/// Whether any program with one of these file names is running.
pub fn any_running(names: &[&str]) -> bool {
    ROSTER.lock().unwrap_or_else(PoisonError::into_inner).any(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake {
        /// (id, started, name, whether it can be opened)
        all: Vec<(u32, u64, &'static str, bool)>,
        no_ids: bool,
        listed: u32,
        named: u32,
        snapshots: u32,
    }

    impl Ask for Fake {
        fn ids(&mut self) -> Option<Vec<u32>> {
            self.listed += 1;
            (!self.no_ids).then(|| self.all.iter().map(|p| p.0).collect())
        }
        fn born(&mut self, pid: u32) -> Born {
            match self.all.iter().find(|p| p.0 == pid) {
                Some(p) if p.3 => Born::At(p.1),
                Some(_) => Born::Refused,
                None => Born::Gone,
            }
        }
        fn name(&mut self, pid: u32) -> Option<String> {
            self.named += 1;
            self.all.iter().find(|p| p.0 == pid && p.3).map(|p| p.2.into())
        }
        fn snapshot(&mut self) -> Vec<(u32, String)> {
            self.snapshots += 1;
            self.all.iter().map(|p| (p.0, p.2.into())).collect()
        }
    }

    fn roster(all: &[(u32, u64, &'static str, bool)]) -> Roster<Fake> {
        Roster::new(Fake { all: all.to_vec(), ..Fake::default() })
    }

    #[test]
    fn a_program_starting_and_closing_is_seen_at_the_next_look() {
        let mut r = roster(&[(8, 1, "a.exe", true), (12, 2, "b.exe", true)]);
        assert!(!r.any(&["obs64.exe"]));
        r.ask.all.push((16, 9, "OBS64.exe", true));
        assert!(r.any(&["obs64.exe"]), "whatever its case");
        r.ask.all.pop();
        assert!(!r.any(&["obs64.exe"]));
        assert_eq!(r.ask.snapshots, 0, "every one of them could be asked by itself");
        assert_eq!(r.ask.named, 3, "each once");
    }

    #[test]
    fn while_the_one_found_runs_nothing_is_listed() {
        let mut r = roster(&[(8, 1, "wallpaper32.exe", true)]);
        assert!(r.any(&["wallpaper64.exe", "wallpaper32.exe"]));
        let listed = r.ask.listed;
        for _ in 0..10 {
            assert!(r.any(&["wallpaper64.exe", "wallpaper32.exe"]));
        }
        assert_eq!(r.ask.listed, listed);
    }

    #[test]
    fn an_id_used_again_is_another_program() {
        let mut r = roster(&[(8, 1, "obs64.exe", true), (12, 1, "notes.exe", true)]);
        assert!(r.any(&["obs64.exe"]));
        r.ask.all = vec![(8, 5, "notes.exe", true), (12, 6, "obs64.exe", true)];
        assert!(r.any(&["obs64.exe"]));
        r.ask.all[1] = (12, 7, "calc.exe", true);
        assert!(!r.any(&["obs64.exe"]));
        // One that couldn't be opened, its id now one that can.
        r.ask.all.push((16, 8, "service.exe", false));
        assert!(!r.any(&["obs64.exe"]));
        r.ask.all[2] = (16, 9, "obs64.exe", true);
        assert!(r.any(&["obs64.exe"]));
    }

    #[test]
    fn one_that_cant_be_opened_is_named_by_one_snapshot() {
        let mut r = roster(&[(4, 0, "System", false), (8, 1, "a.exe", true)]);
        for _ in 0..5 {
            assert!(!r.any(&["steam.exe"]));
        }
        assert_eq!(r.ask.snapshots, 1, "once, not for each look");
        r.ask.all.push((12, 3, "steam.exe", false));
        assert!(r.any(&["steam.exe"]) && r.any(&["steam.exe"]));
        assert_eq!(r.ask.snapshots, 2);
        r.ask.all.pop();
        assert!(!r.any(&["steam.exe"]));
    }

    #[test]
    fn with_no_ids_to_be_had_the_snapshot_answers() {
        let mut r = roster(&[(8, 1, "obs64.exe", true)]);
        r.ask.no_ids = true;
        assert!(r.any(&["obs64.exe"]) && !r.any(&["steam.exe"]));
    }

    #[test]
    fn this_very_program_is_found_and_one_that_isnt_is_not() {
        let me = std::env::current_exe().unwrap().file_name().unwrap().to_string_lossy().to_string();
        assert!(any_running(&[&me]));
        assert!(!any_running(&["no-such-program-7f3a.exe"]));
        // Agrees with the snapshot for every name that lasts through both.
        let before = crate::process::list();
        let after: HashSet<(u32, String)> = crate::process::list().into_iter().map(|p| (p.pid, p.exe)).collect();
        for p in before.iter().filter(|p| p.pid > 4 && after.contains(&(p.pid, p.exe.clone()))) {
            // One that ended since isn't missed.
            assert!(any_running(&[&p.exe]) || crate::process::list().iter().all(|q| q.exe != p.exe), "{}", p.exe);
        }
    }

    #[test]
    fn a_child_is_seen_starting_and_ending() {
        // A copy under a name of its own, so nobody else's counts.
        let dir = std::env::temp_dir().join(format!("nightsky-programs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("nightsky-programs-test.exe");
        std::fs::copy(std::path::Path::new(&std::env::var("SystemRoot").unwrap()).join(r"System32\PING.EXE"), &exe).unwrap();
        assert!(!any_running(&["nightsky-programs-test.exe"]));
        let mut child = std::process::Command::new(&exe).args(["-n", "30", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        let seen = any_running(&["nightsky-programs-test.exe"]);
        child.kill().unwrap();
        child.wait().unwrap();
        // `child` still holds its handle here, as a program that started one does.
        let after = any_running(&["nightsky-programs-test.exe"]);
        drop(child);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(seen && !after);
    }

    /// `cargo test -p nightsky-win --release -- --ignored --nocapture what_a_look_costs`
    #[test]
    #[ignore = "timings, for a person to read"]
    fn what_a_look_costs() {
        let median = |mut f: Box<dyn FnMut()>| {
            let mut t: Vec<f64> = (0..60)
                .map(|_| {
                    let at = std::time::Instant::now();
                    f();
                    at.elapsed().as_secs_f64() * 1000.0
                })
                .collect();
            t.sort_by(f64::total_cmp);
            t[30]
        };
        let me = std::env::current_exe().unwrap().file_name().unwrap().to_string_lossy().to_string();
        assert!(any_running(&[&me]));
        println!("a snapshot                 {:.3} ms", median(Box::new(|| drop(crate::process::list()))));
        println!("a look, not running        {:.3} ms", median(Box::new(|| assert!(!any_running(&["no-such-program-7f3a.exe"])))));
        println!("a look, running            {:.3} ms", median(Box::new(move || assert!(any_running(&[&me])))));
    }
}
