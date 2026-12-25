//! Play and pause for the player you mean. Windows' media controls only reach
//! apps that join them, and hand a press to whichever app they last heard from,
//! so a film in a player that hasn't joined would pause your music instead.

use std::time::{Duration, Instant};

use nightsky_engine::Player;
use nightsky_win::{focus, input};

use super::actions::Ran;
use super::{App, TIMER_NOW_PLAYING, TIMER_PLAYER, locked};
use crate::island::Show;
use crate::log;

/// Space, once the player has had time to come to the front.
const FORWARD_MS: u32 = 200;
/// A player's sound stops or starts this long after its key.
const SETTLE_MS: u32 = 500;
/// Long enough to read the word before the track shows.
const TRACK_AFTER_MS: u32 = 900;
const VK_SPACE: u16 = 0x20;
/// The player you last pressed for stays yours this long once nothing is playing.
const REMEMBERED: Duration = Duration::from_secs(60 * 60);

/// What a press is for.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Aim {
    /// An app in Windows' media controls, by its id.
    Session(String),
    /// A player that isn't, by its exe.
    Player(String),
}

/// Everything that can decide it, each as found right now.
#[derive(Debug, Default)]
struct Looked {
    /// The session of the app in front.
    own: Option<String>,
    /// The app in front, when it's a player with no session.
    front: Option<String>,
    /// A session that's playing.
    heard: Option<String>,
    /// A player with no session that's playing.
    running: Option<String>,
    /// What you last pressed for, if it's still there.
    last: Option<Aim>,
    /// Windows' current session.
    current: Option<String>,
}

fn choose(looked: Looked) -> Option<Aim> {
    looked
        .own
        .map(Aim::Session)
        .or(looked.front.map(Aim::Player))
        .or(looked.heard.map(Aim::Session))
        .or(looked.running.map(Aim::Player))
        .or(looked.last)
        .or(looked.current.map(Aim::Session))
}

/// A press in progress.
struct Waiting {
    name: String,
    exe: String,
    /// Its sound was running before the press.
    had_sound: bool,
    /// It's still to come to the front.
    forward: bool,
}

#[derive(Default)]
pub(super) struct Players {
    last: Option<(Aim, Instant)>,
    waiting: Option<Waiting>,
}

/// What a player is doing after being told to change, for the island.
fn word(was_playing: bool) -> Show {
    let (icon, label) = if was_playing { ("pause", "Paused") } else { ("play", "Playing") };
    log::info(format!("play/pause: {label}"));
    Show::Did { icon: icon.into(), label: label.into() }
}

fn same_exe(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

impl App {
    /// The player entry for an exe.
    fn player_of(&self, exe: &str) -> Option<Player> {
        self.engine.players().into_iter().find(|p| p.exes.iter().any(|e| same_exe(e, exe)))
    }

    /// The app in front is a player with no session, so nothing in Windows' media
    /// controls is what you mean, however current it is.
    pub(super) fn front_player_alone(&self) -> Option<Player> {
        let player = self.player_of(&self.focus.front.exe)?;
        let media = self.sound.media.as_ref()?;
        media.own(&self.media_names()).is_none().then_some(player)
    }

    fn has_sound(&self, exe: &str) -> bool {
        let sounds = self.sound.audio.as_ref().and_then(|a| a.app_sounds().ok()).unwrap_or_default();
        sounds.iter().any(|s| s.playing && same_exe(&s.exe, exe))
    }

    /// A player with no session that's playing now.
    fn running_player(&self) -> Option<String> {
        self.engine.players().into_iter().flat_map(|p| p.exes).find(|exe| self.has_sound(exe))
    }

    fn remembered(&self) -> Option<Aim> {
        let (aim, at) = self.players.last.as_ref()?;
        if at.elapsed() > REMEMBERED {
            return None;
        }
        let there = match aim {
            Aim::Session(id) => self.sound.media.as_ref()?.all().iter().any(|p| p.id == *id),
            Aim::Player(exe) => !focus::windows_of(exe).is_empty(),
        };
        there.then(|| aim.clone())
    }

    fn aim(&self) -> Option<Aim> {
        let media = self.sound.media.as_ref();
        let own = media.and_then(|m| m.own(&self.media_names())).map(|p| p.id);
        let front = if own.is_none() { self.player_of(&self.focus.front.exe).map(|_| self.focus.front.exe.clone()) } else { None };
        choose(Looked {
            own,
            front,
            heard: media.and_then(|m| m.for_listening(&[])).map(|p| p.id),
            running: self.running_player(),
            last: self.remembered(),
            current: media.and_then(|m| m.for_control(&[])).map(|p| p.id),
        })
    }

    /// Plays or pauses the player you mean, and says which on the island.
    pub(super) fn play_pause(&mut self) -> Ran {
        let Some(aim) = self.aim() else {
            if !input::combo(&[0xB3]) {
                return Ran::Failed("No player answered".into());
            }
            self.island.show(Show::Did { icon: "play".into(), label: "Media key".into() });
            return Ran::Shown;
        };
        log::info(format!("play/pause: aimed at {aim:?}"));
        let ran = match &aim {
            Aim::Session(id) => self.toggle_session(id),
            Aim::Player(exe) => self.press_space(exe),
        };
        if !matches!(ran, Ran::Failed(_)) {
            self.players.last = Some((aim, Instant::now()));
        }
        ran
    }

    fn toggle_session(&mut self, id: &str) -> Ran {
        let Some(media) = &self.sound.media else { return Ran::Failed("No player answered".into()) };
        let Some(session) = media.all().into_iter().find(|p| p.id == id) else { return Ran::Failed("No player answered".into()) };
        let was_playing = session.playing;
        if !media.toggle(&session) {
            return Ran::Failed("No player answered".into());
        }
        self.island.show(word(was_playing));
        if !was_playing {
            self.later(TIMER_NOW_PLAYING, TRACK_AFTER_MS);
        }
        Ran::Shown
    }

    /// A player that only takes keys has to be in front, and the key must never
    /// land in anything else, where it would be a typed space.
    fn press_space(&mut self, exe: &str) -> Ran {
        let Some(Player { name, .. }) = self.player_of(exe) else { return Ran::Failed("No player answered".into()) };
        if locked() {
            return Ran::Failed(format!("{name} can't be reached while locked"));
        }
        let waiting = Waiting { had_sound: self.has_sound(exe), exe: exe.to_string(), name: name.clone(), forward: false };
        if focus::foreground().is_some_and(|(_, front, _)| same_exe(&front, exe)) {
            if !input::combo(&[VK_SPACE]) {
                return Ran::Failed(format!("{name} didn't take it"));
            }
            self.players.waiting = Some(waiting);
            self.later(TIMER_PLAYER, SETTLE_MS);
            return Ran::Shown;
        }
        let Some((window, ..)) = focus::windows_of(exe).into_iter().next() else { return Ran::Failed(format!("{name} isn't open")) };
        // At once, a minimized player too: its key follows in a moment, and
        // a flight out of the dock would only land after that.
        if !focus::bring_forward_now(window) {
            return Ran::Failed(format!("{name} wouldn't come to the front"));
        }
        self.players.waiting = Some(Waiting { forward: true, ..waiting });
        self.later(TIMER_PLAYER, FORWARD_MS);
        Ran::Shown
    }

    /// The next step of a press: the key, then what became of it.
    pub(super) fn player_tick(&mut self) {
        let Some(mut waiting) = self.players.waiting.take() else { return };
        if waiting.forward {
            if !focus::foreground().is_some_and(|(_, front, _)| same_exe(&front, &waiting.exe)) || !input::combo(&[VK_SPACE]) {
                self.island.show(Show::Failed { label: waiting.name.clone(), reason: format!("{} wouldn't come to the front", waiting.name) });
                return;
            }
            waiting.forward = false;
            self.players.waiting = Some(waiting);
            self.later(TIMER_PLAYER, SETTLE_MS);
            return;
        }
        let has_sound = self.has_sound(&waiting.exe);
        log::info(format!("player: {} sound {} before the key, {} after", waiting.name, waiting.had_sound, has_sound));
        // Only a change says what happened: a film can be silent, and some players
        // keep their sound open while paused. Their name is what's left to say.
        let shown = if has_sound == waiting.had_sound { Show::Did { icon: "play".into(), label: waiting.name } } else { word(waiting.had_sound) };
        self.island.show(shown);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(id: &str) -> Option<String> {
        Some(id.to_string())
    }

    #[test]
    fn the_player_in_front_comes_before_music_that_windows_thinks_is_current() {
        let aim = choose(Looked { front: session("stremio.exe"), heard: session("venuta"), current: session("venuta"), ..Looked::default() });
        assert_eq!(aim, Some(Aim::Player("stremio.exe".into())));
    }

    #[test]
    fn an_app_in_front_with_its_own_session_is_asked_directly() {
        let aim = choose(Looked { own: session("zen"), heard: session("venuta"), ..Looked::default() });
        assert_eq!(aim, Some(Aim::Session("zen".into())));
    }

    #[test]
    fn with_no_player_in_front_what_you_hear_is_what_you_mean() {
        let aim = choose(Looked { heard: session("venuta"), running: session("vlc.exe"), last: Some(Aim::Player("vlc.exe".into())), ..Looked::default() });
        assert_eq!(aim, Some(Aim::Session("venuta".into())));
    }

    #[test]
    fn a_film_in_a_player_behind_comes_before_paused_music() {
        let aim = choose(Looked { running: session("vlc.exe"), current: session("venuta"), ..Looked::default() });
        assert_eq!(aim, Some(Aim::Player("vlc.exe".into())));
    }

    #[test]
    fn a_second_press_resumes_what_the_first_paused_not_windows_current_app() {
        let aim = choose(Looked { last: Some(Aim::Player("vlc.exe".into())), current: session("venuta"), ..Looked::default() });
        assert_eq!(aim, Some(Aim::Player("vlc.exe".into())));
    }

    #[test]
    fn with_nothing_else_it_falls_to_windows_current_app() {
        assert_eq!(choose(Looked { current: session("venuta"), ..Looked::default() }), Some(Aim::Session("venuta".into())));
        assert_eq!(choose(Looked::default()), None);
    }
}
