//! Putting the matches in order, and what Start learns from use.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use crate::answers::{Answer, answer};
use crate::index::Query;
use crate::{Act, Command, Hit, Index, Kind, Quality, commands};

/// A launch through Start counts half as much after this long: a week.
pub const HALF_LIFE_SECS: u64 = 7 * 24 * 60 * 60;

/// What an app with a window open counts for, against launches: one
/// launch just now.
const RUNNING: f64 = 1.0;

/// Uses below this are forgotten by [`Uses::prune`]: about seven weeks after
/// one launch.
const FORGOTTEN: f64 = 0.01;

/// One thing's launches, decayed to `at`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Use {
    pub score: f64,
    /// Seconds since 1970, when `score` was worked out.
    pub at: u64,
}

impl Use {
    /// The score as it stands at `now`.
    pub fn score_at(&self, now: u64) -> f64 {
        let age = now.saturating_sub(self.at) as f64;
        self.score * 0.5f64.powf(age / HALF_LIFE_SECS as f64)
    }
}

/// How often and how lately each thing was run through Start, by target.
/// The daemon keeps it in a file of names and times; times are given in, so
/// nothing here reads the clock.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Uses {
    uses: HashMap<String, Use>,
}

impl Uses {
    pub fn new() -> Uses {
        Uses::default()
    }

    /// One more launch of `target`, at `now` (seconds since 1970).
    pub fn record(&mut self, target: &str, now: u64) {
        let score = self.score(target, now) + 1.0;
        self.uses.insert(target.to_string(), Use { score, at: now.max(self.uses.get(target).map_or(0, |u| u.at)) });
    }

    /// The decayed count of launches of `target` at `now`.
    pub fn score(&self, target: &str, now: u64) -> f64 {
        self.uses.get(target).map_or(0.0, |u| u.score_at(now))
    }

    /// Puts back a use read from the file.
    pub fn insert(&mut self, target: impl Into<String>, used: Use) {
        self.uses.insert(target.into(), used);
    }

    /// Every use, for writing the file.
    pub fn iter(&self) -> impl Iterator<Item = (&str, Use)> {
        self.uses.iter().map(|(t, u)| (t.as_str(), *u))
    }

    /// Forgets what has decayed to almost nothing, so the file stays small.
    pub fn prune(&mut self, now: u64) {
        self.uses.retain(|_, u| u.score_at(now) >= FORGOTTEN);
    }

    pub fn len(&self) -> usize {
        self.uses.len()
    }

    pub fn is_empty(&self) -> bool {
        self.uses.is_empty()
    }
}

impl Index {
    /// Takes in what was run through Start, as it stands at `now`.
    pub fn set_uses(&mut self, uses: &Uses, now: u64) {
        for (i, e) in self.entries.iter().enumerate() {
            self.uses[i] = uses.score(&e.target, now);
        }
    }

    /// The apps that have a window open, by target: a running window lifts
    /// its own app. Only app entries are lifted.
    pub fn set_running<'a>(&mut self, apps: impl IntoIterator<Item = &'a str>) {
        let apps: HashSet<&str> = apps.into_iter().collect();
        for (i, e) in self.entries.iter().enumerate() {
            self.running[i] = e.kind == Kind::App && apps.contains(e.target.as_str());
        }
    }

    /// How much an entry is wanted, apart from how it matched: its use,
    /// whether it is running and its own weight.
    fn pull(&self, i: usize) -> f64 {
        self.uses[i] + if self.running[i] { RUNNING } else { 0.0 } + f64::from(self.entries[i].weight)
    }

    /// The order of two matches: how well they matched; then the kind's group
    /// (apps and games, then actions, desktops and windows, then files and
    /// folders, then settings); then use, running and weight; then the kind
    /// itself; then the shorter title.
    fn order(&self, (a, qa): (usize, Quality), (b, qb): (usize, Quality)) -> Ordering {
        let (ea, eb) = (&self.entries[a], &self.entries[b]);
        qb.cmp(&qa)
            .then(ea.kind.group().cmp(&eb.kind.group()))
            .then(self.pull(b).total_cmp(&self.pull(a)))
            .then(ea.kind.cmp(&eb.kind))
            .then(ea.title.chars().count().cmp(&eb.title.chars().count()))
            .then(a.cmp(&b))
    }

    /// The hits for what was typed, best first, at most `limit` in all.
    /// When the whole text is a command, it comes first; when it is a sum or
    /// a unit change, its answer comes next. Any text gets the web line,
    /// always last; no text gets nothing.
    pub fn query(&self, text: &str, limit: usize) -> Vec<Hit> {
        let text = text.trim();
        let q = Query::new(text);
        if text.is_empty() || limit == 0 {
            return Vec::new();
        }
        let mut hits: Vec<Hit> = commands::parse(text).map(command_hit).into_iter().chain(answer(text).map(answer_hit)).collect();
        hits.truncate(limit);
        let web_room = hits.len() < limit;
        let room = limit - hits.len() - usize::from(web_room);
        let mut found = if q.is_empty() { Vec::new() } else { self.matches(&q) };
        if found.len() > room && room > 0 {
            found.select_nth_unstable_by(room - 1, |&a, &b| self.order(a, b));
        }
        found.truncate(room);
        found.sort_by(|&a, &b| self.order(a, b));
        hits.extend(found.into_iter().map(|(i, quality)| self.hit(i, quality)));
        if web_room {
            hits.push(web(text));
        }
        hits
    }

    fn hit(&self, i: usize, quality: Quality) -> Hit {
        let e = &self.entries[i];
        Hit { kind: e.kind, title: e.title.clone(), subtitle: e.subtitle.clone(), target: e.target.clone(), quality: Some(quality), act: Act::Entry(i) }
    }
}

/// The first line, for a typed command. One that asks first says so.
fn command_hit(c: Command) -> Hit {
    let subtitle = if c.confirm { "Asks first" } else { c.question().unwrap_or("") };
    Hit { kind: Kind::Action, title: c.title(), subtitle: subtitle.to_string(), target: format!("command:{}", c.title()), quality: None, act: Act::Command(c) }
}

/// The line for a sum or a unit change. Choosing it copies the value.
fn answer_hit(a: Answer) -> Hit {
    Hit { kind: Kind::Answer, title: a.shown, subtitle: a.asked, target: format!("answer:{}", a.value), quality: None, act: Act::Answer { value: a.value } }
}

/// The last line: the text as a web search. The daemon picks the address.
fn web(text: &str) -> Hit {
    Hit {
        kind: Kind::Web,
        title: format!("Search the web for \"{text}\""),
        subtitle: String::new(),
        target: format!("web:{text}"),
        quality: None,
        act: Act::Web { query: text.to_string() },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Entry;
    use std::time::Instant;

    const DAY: u64 = 24 * 60 * 60;
    /// 2026-11-30, as the clock.
    const NOW: u64 = 1_796_000_000;

    /// A PC's worth of things to find, as the daemon would gather them.
    fn sample() -> Vec<Entry> {
        use Kind::*;
        vec![
            Entry::new(App, "Windows Terminal", "Microsoft.WindowsTerminal_8wekyb3d8bbwe!App"),
            Entry::new(App, "Visual Studio Code", "Microsoft.VisualStudioCode").words("vscode code editor"),
            Entry::new(App, "Steam", "Valve.Steam"),
            Entry::new(App, "Spotify", "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify").words("music"),
            Entry::new(App, "Microsoft Edge", "MSEdge").words("browser web"),
            Entry::new(App, "Zen Browser", "Zen").words("web firefox"),
            Entry::new(App, "File Explorer", "Microsoft.Windows.Explorer").words("files folders"),
            Entry::new(App, "Notepad", "Microsoft.WindowsNotepad_8wekyb3d8bbwe!App").words("text editor"),
            Entry::new(App, "Calculator", "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"),
            Entry::new(App, "Microsoft PowerPoint", "Microsoft.Office.POWERPNT.EXE.15").words("slides"),
            Entry::new(App, "Discord", "com.squirrel.Discord.Discord"),
            Entry::new(App, "Disk Cleanup", "Microsoft.Windows.DiskCleanup"),
            Entry::new(App, "PotPlayer", "Daum.PotPlayer").words("video player"),
            Entry::new(App, "OBS Studio", "com.obsproject.obs").words("record stream"),
            Entry::new(Game, "Terraria", "steam:105600").words("steam"),
            Entry::new(Game, "Counter-Strike 2", "steam:730").words("steam cs2"),
            Entry::new(Game, "Hades", "steam:1145360").words("steam"),
            Entry::new(Action, "Show desktop", "action:show-desktop"),
            Entry::new(Action, "Empty the recycle bin", "action:empty-bin").words("trash"),
            Entry::new(Desktop, "Work", "desktop:1").subtitle("Desktop 2").words("desktop"),
            Entry::new(Window, "Steam", "window:0x30a2c").subtitle("Steam"),
            Entry::new(Window, "notes — Visual Studio Code", "window:0x40b12").subtitle("Visual Studio Code"),
            Entry::new(File, "terminal-notes.md", "C:\\Users\\me\\Documents\\terminal-notes.md").subtitle("Documents"),
            Entry::new(File, "Budget 2026.xlsx", "C:\\Users\\me\\Documents\\Budget 2026.xlsx").subtitle("Documents"),
            Entry::new(File, "Café menu.pdf", "C:\\Users\\me\\Downloads\\Café menu.pdf").subtitle("Downloads"),
            Entry::new(File, "report.docx", "C:\\Users\\me\\Documents\\report.docx"),
            Entry::new(File, "report.pdf", "C:\\Users\\me\\Documents\\report.pdf"),
            Entry::new(Folder, "Downloads", "C:\\Users\\me\\Downloads"),
            Entry::new(Folder, "Projects", "E:\\Work\\projects"),
            Entry::new(Setting, "Mouse pointers", "look/size#pointers").words("cursor"),
            Entry::new(Setting, "Mouse: flick distance", "controls/mapping#flick").words("pixels flick_px pointer fine-tuning"),
            Entry::new(Setting, "Island at the top edge", "desktop#island").words("dashboard pointer weather system load now playing"),
            Entry::new(Setting, "Themes", "look/themes").words("colours dark light"),
            Entry::new(Setting, "Steam games", "wheels/launch#steam").words("library covers hide"),
        ]
    }

    fn titles(index: &Index, query: &str) -> Vec<String> {
        index.query(query, 12).into_iter().map(|h| h.title).collect()
    }

    fn first(index: &Index, query: &str) -> String {
        titles(index, query).into_iter().next().unwrap_or_default()
    }

    #[test]
    fn the_ranking_table() {
        let index = Index::build(sample());
        // (typed, first hit)
        let table = [
            ("ter", "Windows Terminal"),
            ("terminal", "Windows Terminal"),
            ("termnal", "Windows Terminal"),
            ("vsc", "Visual Studio Code"),
            ("code", "Visual Studio Code"),
            ("wt", "Windows Terminal"),
            ("term notes", "terminal-notes.md"),
            ("pointer", "Mouse pointers"),
            ("steam", "Steam"),
            ("edge", "Microsoft Edge"),
            ("browser", "Zen Browser"),
            ("mpp", "Microsoft PowerPoint"),
            ("pp", "PotPlayer"),
            ("cs2", "Counter-Strike 2"),
            ("counter strike", "Counter-Strike 2"),
            ("show desk", "Show desktop"),
            ("trash", "Empty the recycle bin"),
            ("down", "Downloads"),
            ("budget", "Budget 2026.xlsx"),
            ("themes", "Themes"),
            ("spotfy", "Spotify"),
        ];
        for (typed, want) in table {
            assert_eq!(first(&index, typed), want, "typed {typed:?}: {:?}", titles(&index, typed));
        }
    }

    #[test]
    fn steam_is_the_app_before_its_window_and_games() {
        let index = Index::build(sample());
        let hits = index.query("steam", 12);
        let kinds: Vec<Kind> = hits.iter().map(|h| h.kind).collect();
        assert_eq!(hits[0].title, "Steam");
        assert_eq!(kinds[..2], [Kind::App, Kind::Window]);
        assert_eq!(kinds.iter().filter(|&&k| k == Kind::Game).count(), 3);
        assert_eq!(kinds.last(), Some(&Kind::Web));
    }

    #[test]
    fn accents_do_not_matter() {
        let index = Index::build(sample());
        assert_eq!(first(&index, "cafe"), "Café menu.pdf");
        assert_eq!(first(&index, "Café"), "Café menu.pdf");
        assert_eq!(first(&index, "CAFÉ MENU"), "Café menu.pdf");
    }

    #[test]
    fn a_tie_is_broken_by_use() {
        let mut index = Index::build(sample());
        assert_eq!(titles(&index, "report")[..2], ["report.pdf", "report.docx"]);
        let mut uses = Uses::new();
        uses.record("C:\\Users\\me\\Documents\\report.docx", NOW - DAY);
        index.set_uses(&uses, NOW);
        assert_eq!(titles(&index, "report")[..2], ["report.docx", "report.pdf"]);
        // Three uses a month ago weigh less than one yesterday.
        for _ in 0..3 {
            uses.record("C:\\Users\\me\\Documents\\report.pdf", NOW - 30 * DAY);
        }
        index.set_uses(&uses, NOW);
        assert_eq!(titles(&index, "report")[..2], ["report.docx", "report.pdf"]);
        // But three this morning weigh more.
        for _ in 0..3 {
            uses.record("C:\\Users\\me\\Documents\\report.pdf", NOW - 3600);
        }
        index.set_uses(&uses, NOW);
        assert_eq!(titles(&index, "report")[..2], ["report.pdf", "report.docx"]);
    }

    #[test]
    fn use_never_beats_a_better_match_or_an_earlier_group() {
        let mut index = Index::build(sample());
        let mut uses = Uses::new();
        for _ in 0..50 {
            uses.record("look/size#pointers", NOW);
            uses.record("steam:105600", NOW);
        }
        index.set_uses(&uses, NOW);
        // A setting stays behind an app that matched as well.
        assert_eq!(titles(&index, "point")[..2], ["Microsoft PowerPoint", "Mouse pointers"]);
        // A used game comes before an app in its group.
        assert_eq!(first(&index, "ter"), "Terraria");
        // But not before an exact match.
        assert_eq!(first(&index, "steam"), "Steam");
    }

    #[test]
    fn a_running_window_lifts_its_app() {
        let mut index = Index::build(sample());
        assert_eq!(titles(&index, "dis")[..2], ["Discord", "Disk Cleanup"]);
        index.set_running(["Microsoft.Windows.DiskCleanup"]);
        assert_eq!(titles(&index, "dis")[..2], ["Disk Cleanup", "Discord"]);
        index.set_running([]);
        assert_eq!(titles(&index, "dis")[..2], ["Discord", "Disk Cleanup"]);
    }

    #[test]
    fn weight_breaks_a_tie() {
        let mut entries = sample();
        entries.iter_mut().find(|e| e.title == "report.docx").unwrap().weight = 0.5;
        let index = Index::build(entries);
        assert_eq!(titles(&index, "report")[..2], ["report.docx", "report.pdf"]);
    }

    #[test]
    fn the_web_line() {
        let index = Index::build(sample());
        // Unknown text: the web line alone.
        let hits = index.query("qwzx flurb", 12);
        assert_eq!(hits.len(), 1);
        assert_eq!((hits[0].kind, hits[0].title.as_str(), hits[0].target.as_str()), (Kind::Web, "Search the web for \"qwzx flurb\"", "web:qwzx flurb"));
        assert_eq!(hits[0].act, Act::Web { query: "qwzx flurb".into() });
        // Found things come first, the web line last, within the limit.
        let hits = index.query("s", 5);
        assert_eq!(hits.len(), 5);
        assert_eq!(hits[4].kind, Kind::Web);
        assert!(hits[..4].iter().all(|h| h.kind != Kind::Web));
        assert_eq!(index.query("steam", 1).iter().map(|h| h.kind).collect::<Vec<_>>(), [Kind::Web]);
        // No text, nothing at all.
        assert!(index.query("", 12).is_empty());
        assert!(index.query("   ", 12).is_empty());
        assert!(index.query("steam", 0).is_empty());
    }

    #[test]
    fn an_answer_is_the_top_hit() {
        let index = Index::build(sample());
        let hits = index.query("2+2", 12);
        assert_eq!((hits[0].kind, hits[0].title.as_str(), hits[0].subtitle.as_str()), (Kind::Answer, "4", "2+2 ="));
        assert_eq!(hits[0].act, Act::Answer { value: "4".into() });
        assert_eq!(hits.last().unwrap().kind, Kind::Web);
        // Even over an entry that matches the text exactly.
        let index = Index::build(vec![Entry::new(Kind::File, "10 km", "C:\\10 km.gpx")]);
        let kinds: Vec<Kind> = index.query("10 km", 12).iter().map(|h| h.kind).collect();
        assert_eq!(kinds, [Kind::Answer, Kind::File, Kind::Web]);
        // Room for the answer first, then the web line, then entries.
        assert_eq!(index.query("10 km", 1).iter().map(|h| h.kind).collect::<Vec<_>>(), [Kind::Answer]);
        assert_eq!(index.query("10 km", 2).iter().map(|h| h.kind).collect::<Vec<_>>(), [Kind::Answer, Kind::Web]);
        // Text that only half looks like a sum is searched as words.
        assert_eq!(index.query("10 km run", 12).iter().map(|h| h.kind).collect::<Vec<_>>(), [Kind::Web]);
        // Punctuation alone is still text for the web line.
        assert_eq!(index.query("?!", 12).iter().map(|h| h.kind).collect::<Vec<_>>(), [Kind::Web]);
    }

    #[test]
    fn a_command_is_the_top_hit() {
        let index = Index::build(sample());
        let hits = index.query("timer 10 tea", 12);
        assert_eq!((hits[0].kind, hits[0].title.as_str()), (Kind::Action, "Start a 10 minute timer: tea"));
        assert!(matches!(&hits[0].act, Act::Command(c) if c.task == commands::Task::Timer { seconds: Some(600), name: Some("tea".into()) }));
        assert_eq!(hits.last().unwrap().kind, Kind::Web);
        // Before an app with the same name.
        let index = Index::build(vec![Entry::new(Kind::App, "Sleep", "sleep.exe"), Entry::new(Kind::Desktop, "Desktop 2", "desktop:1").words("desktop")]);
        let hits = index.query("sleep", 12);
        assert_eq!((hits[0].title.as_str(), hits[1].title.as_str()), ("Put the PC to sleep", "Sleep"));
        // "desktop" alone offers the desktops, which follow it.
        let titles: Vec<String> = index.query("desktop", 12).into_iter().map(|h| h.title).collect();
        assert_eq!(titles, ["Choose a desktop", "Desktop 2", "Search the web for \"desktop\""]);
        // What asks first says so; what needs more asks for it.
        assert_eq!(index.query("restart", 12)[0].subtitle, "Asks first");
        assert_eq!(index.query("timer", 12)[0].subtitle, "How long?");
        // Not a command: searched as text.
        assert_eq!(index.query("volume 140", 12).iter().map(|h| h.kind).collect::<Vec<_>>(), [Kind::Web]);
    }

    #[test]
    fn the_limit_keeps_the_best() {
        let index = Index::build(sample());
        let all = titles(&index, "s");
        let few: Vec<String> = index.query("s", 4).into_iter().map(|h| h.title).collect();
        assert_eq!(few[..3], all[..3]);
    }

    #[test]
    fn uses_decay_by_half_each_week() {
        let mut uses = Uses::new();
        uses.record("a", NOW);
        assert!((uses.score("a", NOW) - 1.0).abs() < 1e-9);
        assert!((uses.score("a", NOW + HALF_LIFE_SECS) - 0.5).abs() < 1e-9);
        assert!((uses.score("a", NOW + 2 * HALF_LIFE_SECS) - 0.25).abs() < 1e-9);
        uses.record("a", NOW + HALF_LIFE_SECS);
        assert!((uses.score("a", NOW + HALF_LIFE_SECS) - 1.5).abs() < 1e-9);
        assert_eq!(uses.score("never", NOW), 0.0);
        // A launch before the last one is kept, not lost.
        uses.record("a", NOW);
        assert!(uses.score("a", NOW + HALF_LIFE_SECS) > 1.5);
        // Read back from the file as written.
        let mut again = Uses::new();
        for (t, u) in uses.iter() {
            again.insert(t, u);
        }
        assert_eq!(again, uses);
        // Forgotten after about seven weeks.
        uses.record("b", NOW + HALF_LIFE_SECS);
        uses.prune(NOW + 8 * HALF_LIFE_SECS);
        assert_eq!(uses.len(), 1);
        uses.prune(NOW + 20 * HALF_LIFE_SECS);
        assert!(uses.is_empty());
    }

    /// 3,000 entries, as on a full PC: the sample, then made-up apps, files
    /// and windows from a fixed seed.
    fn many() -> Vec<Entry> {
        const PARTS: [&str; 24] = [
            "alpha", "studio", "cloud", "note", "photo", "music", "player", "editor", "manager", "office", "sync", "drive", "remote", "desktop", "mail",
            "chat", "terminal", "code", "paint", "video", "game", "launcher", "update", "reader",
        ];
        const KINDS: [Kind; 6] = [Kind::App, Kind::Game, Kind::Window, Kind::File, Kind::Folder, Kind::Setting];
        let mut entries = sample();
        let mut seed = 0x2545_f491_u32;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as usize
        };
        while entries.len() < 3000 {
            let n = entries.len();
            let title = format!("{} {} {}{}", PARTS[next() % 24], PARTS[next() % 24], PARTS[next() % 24].to_uppercase(), n);
            let words = format!("{} {}", PARTS[next() % 24], PARTS[next() % 24]);
            entries.push(Entry::new(KINDS[next() % 6], title, format!("t{n}")).subtitle("C:\\Somewhere\\Deep").words(words));
        }
        entries
    }

    #[test]
    fn three_thousand_entries_answer_in_under_two_milliseconds() {
        let entries = many();
        assert_eq!(entries.len(), 3000);
        let built = Instant::now();
        let mut index = Index::build(entries);
        let build = built.elapsed();
        let mut uses = Uses::new();
        for n in 0..300 {
            uses.record(&format!("t{n}"), NOW - n as u64 * 3600);
        }
        index.set_uses(&uses, NOW);
        index.set_running(["t40", "t41"]);
        // Short and long, matching much and nothing, and typos that check every word.
        let queries = ["s", "te", "ter", "vsc", "studio code", "termnal", "qwzxflurb", "cloud note pla", "photoo", "manager sync drive"];
        let mut worst = std::time::Duration::ZERO;
        for q in queries {
            index.query(q, 12);
            let mut times: Vec<_> = (0..15)
                .map(|_| {
                    let t = Instant::now();
                    std::hint::black_box(index.query(std::hint::black_box(q), 12));
                    t.elapsed()
                })
                .collect();
            times.sort();
            println!("{q:>20}: median {:?}, worst {:?}", times[7], times[14]);
            worst = worst.max(times[7]);
        }
        println!("built 3,000 entries in {build:?}; slowest median query {worst:?}");
        // Debug builds are many times slower; the budget is for the release build.
        let budget = if cfg!(debug_assertions) { 40 } else { 2 };
        assert!(worst.as_millis() < budget, "slowest median query took {worst:?}");
    }
}
