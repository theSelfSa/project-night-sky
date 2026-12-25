//! What's happening with one audio device, from being asked for to sound really
//! reaching it. A Bluetooth link, a sound output and a stream that opens are three
//! separate things that arrive in that order, sometimes many seconds apart, and
//! only the last one means you'll hear anything. This is the one place that keeps
//! them straight. It only decides; the app does what it says, and tells it what
//! Windows reports, so every path here can be tested without a device.

/// How long each stage may take, in milliseconds. A link comes in about a second
/// or a few, or it isn't coming. The output has been seen to take 23 s after the
/// link on Windows' own schedule, so that wait has to be longer than that.
const LINK_LIMIT: u64 = 12_000;
const OUTPUT_LIMIT: u64 = 40_000;
/// Earbuds come back on their call profile first, and Windows left alone waits about
/// 21 s before stereo. Asked for it once there's a link, it took 3.5 and 4.6 s.
const STEREO_NUDGE: u64 = 1500;
/// An output can blink out while Windows swaps its profiles. Gone for this long, it's gone.
const LOST_GRACE: u64 = 1000;
/// An output can refuse a stream for a moment as it comes up.
const STREAM_TRIES: u8 = 6;
const STREAM_GAP: u64 = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Windows has been asked, and nothing has come back.
    Asking,
    /// The Bluetooth link is up, with no sound output yet.
    Linked,
    /// The output is there; finding out if it'll take sound.
    Opening,
    /// A stream opened: sound will work.
    Ready,
    /// Its output has gone, and may be right back.
    Blinking,
    /// It went away on its own.
    Lost,
    Failed(Why),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// No link came: it's in its case, off, too far, or with another device.
    NoAnswer,
    /// A link, and no output ever came of it.
    NoOutput,
    /// The output refuses every stream.
    Refused {
        /// Because of a stale mixer format, which can be repaired.
        repairable: bool,
    },
}

/// What Windows reported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    Link(bool),
    Output(bool),
    /// The answer to [`Do::CheckStream`].
    Stream { opens: bool, repairable: bool },
}

/// What the app has to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    /// Ask Windows to connect again.
    AskAgain,
    /// Sound moves to it.
    MoveSound,
    /// See if a stream opens, and report back.
    CheckStream,
    /// It's ready: say so.
    SayReady,
    /// It's gone from under what was playing.
    Protect,
    /// Say why it didn't work.
    SayFailed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Link {
    pub stage: Stage,
    /// When the current stage began.
    since: u64,
    /// You asked for this, so sound moves to it and failure gets reported.
    asked: bool,
    /// It's been asked for a second time.
    retried: bool,
    /// Stereo has been asked for since the link came up.
    nudged: bool,
    tries: u8,
    /// When to look at the stream again.
    next_look: u64,
}

impl Link {
    /// You asked for it.
    pub fn asked(now: u64) -> Self {
        Self { stage: Stage::Asking, since: now, asked: true, retried: false, nudged: false, tries: 0, next_look: 0 }
    }

    /// It dropped, and it's being tried once more. It may well be back in its case,
    /// so if nothing comes of this nobody is told.
    pub fn rejoin(now: u64) -> Self {
        Self { asked: false, retried: true, ..Self::asked(now) }
    }

    /// It came back by itself on its call profile, with stereo still to come.
    pub fn joined_for_calls(now: u64) -> Self {
        Self { stage: Stage::Linked, since: now, asked: false, retried: true, nudged: false, tries: 0, next_look: 0 }
    }

    /// Something was done about a refused stream: look again.
    pub fn recheck(&mut self, now: u64) -> Vec<Do> {
        if !matches!(self.stage, Stage::Failed(Why::Refused { .. })) {
            return Vec::new();
        }
        self.tries = 0;
        self.enter(Stage::Opening, now);
        vec![Do::CheckStream]
    }

    /// It connected by itself, as earbuds do, and its output is there.
    pub fn arrived(now: u64) -> (Self, Vec<Do>) {
        (Self { stage: Stage::Opening, since: now, asked: false, retried: false, nudged: false, tries: 0, next_look: 0 }, vec![Do::CheckStream])
    }

    fn enter(&mut self, stage: Stage, now: u64) {
        self.stage = stage;
        self.since = now;
    }

    /// Still working on it, rather than settled one way or the other.
    pub fn busy(&self) -> bool {
        matches!(self.stage, Stage::Asking | Stage::Linked | Stage::Opening)
    }

    fn open(&mut self, now: u64) -> Vec<Do> {
        self.enter(Stage::Opening, now);
        self.tries = 0;
        if self.asked { vec![Do::MoveSound, Do::CheckStream] } else { vec![Do::CheckStream] }
    }

    /// Something happened.
    pub fn seen(&mut self, seen: Seen, now: u64) -> Vec<Do> {
        match (self.stage, seen) {
            (Stage::Asking, Seen::Link(true)) => {
                self.enter(Stage::Linked, now);
                Vec::new()
            }
            // Output before link news: it's further on than it looked.
            (Stage::Asking | Stage::Linked, Seen::Output(true)) => self.open(now),
            // Late is still arriving: this finishes what was asked for.
            (Stage::Failed(Why::NoAnswer | Why::NoOutput), Seen::Link(true)) => {
                self.enter(Stage::Linked, now);
                Vec::new()
            }
            (Stage::Failed(Why::NoAnswer | Why::NoOutput) | Stage::Lost, Seen::Output(true)) => self.open(now),
            (Stage::Opening, Seen::Stream { opens: true, .. }) => {
                self.enter(Stage::Ready, now);
                vec![Do::SayReady]
            }
            (Stage::Opening, Seen::Stream { opens: false, repairable }) => {
                self.tries += 1;
                if self.tries >= STREAM_TRIES {
                    self.enter(Stage::Failed(Why::Refused { repairable }), now);
                    vec![Do::SayFailed]
                } else {
                    self.next_look = now + STREAM_GAP;
                    Vec::new()
                }
            }
            (Stage::Ready | Stage::Blinking, Seen::Link(false)) => self.lose(now),
            (Stage::Ready, Seen::Output(false)) => {
                self.enter(Stage::Blinking, now);
                Vec::new()
            }
            (Stage::Blinking, Seen::Output(true)) => {
                self.enter(Stage::Ready, now);
                Vec::new()
            }
            // Gone before it was ready: nothing was playing on it.
            (Stage::Linked | Stage::Opening, Seen::Link(false)) => self.give_up(Why::NoAnswer, now),
            (Stage::Opening, Seen::Output(false)) => {
                self.enter(Stage::Linked, now);
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    fn lose(&mut self, now: u64) -> Vec<Do> {
        self.enter(Stage::Lost, now);
        self.asked = false;
        vec![Do::Protect]
    }

    fn give_up(&mut self, why: Why, now: u64) -> Vec<Do> {
        self.enter(Stage::Failed(why), now);
        if self.asked { vec![Do::SayFailed] } else { Vec::new() }
    }

    /// When [`Link::tick`] next has something to do.
    pub fn deadline(&self) -> Option<u64> {
        match self.stage {
            Stage::Asking => Some(self.since + LINK_LIMIT),
            Stage::Linked if !self.nudged => Some(self.since + STEREO_NUDGE),
            Stage::Linked => Some(self.since + OUTPUT_LIMIT),
            Stage::Opening => Some(self.next_look.max(self.since)),
            Stage::Blinking => Some(self.since + LOST_GRACE),
            _ => None,
        }
    }

    /// Time has passed.
    pub fn tick(&mut self, now: u64) -> Vec<Do> {
        if self.deadline().is_none_or(|at| now < at) {
            return Vec::new();
        }
        match self.stage {
            Stage::Asking if !self.retried => {
                self.retried = true;
                self.since = now;
                vec![Do::AskAgain]
            }
            Stage::Asking => self.give_up(Why::NoAnswer, now),
            Stage::Linked if !self.nudged => {
                self.nudged = true;
                vec![Do::AskAgain]
            }
            Stage::Linked => self.give_up(Why::NoOutput, now),
            Stage::Opening => {
                self.next_look = now + STREAM_GAP;
                vec![Do::CheckStream]
            }
            Stage::Blinking => self.lose(now),
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ready() -> Link {
        let mut l = Link::asked(0);
        l.seen(Seen::Link(true), 1000);
        l.seen(Seen::Output(true), 24000);
        l.seen(Seen::Stream { opens: true, repairable: false }, 24100);
        assert_eq!(l.stage, Stage::Ready);
        l
    }

    #[test]
    fn it_goes_through_each_stage_in_turn_and_ready_means_a_stream_opened() {
        let mut l = Link::asked(0);
        assert_eq!(l.stage, Stage::Asking);
        assert!(l.seen(Seen::Link(true), 1000).is_empty());
        assert_eq!(l.stage, Stage::Linked);
        assert_eq!(l.seen(Seen::Output(true), 24000), [Do::MoveSound, Do::CheckStream]);
        assert_eq!(l.stage, Stage::Opening, "an output isn't ready until a stream opens");
        assert_eq!(l.seen(Seen::Stream { opens: true, repairable: false }, 24100), [Do::SayReady]);
        assert_eq!(l.stage, Stage::Ready);
    }

    #[test]
    fn the_wait_measured_on_real_earbuds_is_not_a_failure() {
        let mut l = Link::asked(0);
        l.seen(Seen::Link(true), 900);
        assert_eq!(l.tick(900 + STEREO_NUDGE), [Do::AskAgain]);
        assert!(l.tick(900 + 23_000).is_empty(), "23 s from link to output has been seen on AirPods");
        assert_eq!(l.stage, Stage::Linked);
    }

    #[test]
    fn a_link_with_no_output_fails_with_its_own_reason_and_late_still_finishes() {
        let mut l = Link::asked(0);
        l.seen(Seen::Link(true), 1000);
        assert_eq!(l.tick(1000 + STEREO_NUDGE), [Do::AskAgain]);
        assert_eq!(l.tick(1000 + OUTPUT_LIMIT), [Do::SayFailed]);
        assert_eq!(l.stage, Stage::Failed(Why::NoOutput));
        assert_eq!(l.seen(Seen::Output(true), 60_000), [Do::MoveSound, Do::CheckStream], "late is still arriving");
    }

    #[test]
    fn no_answer_is_asked_once_more_and_then_said() {
        let mut l = Link::asked(0);
        assert_eq!(l.tick(LINK_LIMIT), [Do::AskAgain]);
        assert_eq!(l.tick(LINK_LIMIT + 1), [] as [Do; 0]);
        assert_eq!(l.tick(LINK_LIMIT * 2), [Do::SayFailed]);
        assert_eq!(l.stage, Stage::Failed(Why::NoAnswer));
    }

    #[test]
    fn a_refused_stream_is_looked_at_a_few_times_then_says_why() {
        let mut l = Link::asked(0);
        l.seen(Seen::Output(true), 100);
        for i in 1..STREAM_TRIES {
            assert!(l.seen(Seen::Stream { opens: false, repairable: true }, 100 + u64::from(i)).is_empty());
            assert_eq!(l.stage, Stage::Opening);
        }
        assert_eq!(l.seen(Seen::Stream { opens: false, repairable: true }, 900), [Do::SayFailed]);
        assert_eq!(l.stage, Stage::Failed(Why::Refused { repairable: true }));
    }

    #[test]
    fn a_stream_that_opens_on_a_later_look_is_ready() {
        let mut l = Link::asked(0);
        l.seen(Seen::Output(true), 100);
        l.seen(Seen::Stream { opens: false, repairable: false }, 200);
        assert_eq!(l.tick(200 + STREAM_GAP), [Do::CheckStream]);
        assert_eq!(l.seen(Seen::Stream { opens: true, repairable: false }, 800), [Do::SayReady]);
    }

    #[test]
    fn a_device_that_drops_is_protected_once_and_can_come_back() {
        let mut l = ready();
        assert_eq!(l.seen(Seen::Link(false), 90_000), [Do::Protect]);
        assert_eq!(l.stage, Stage::Lost);
        assert!(l.seen(Seen::Output(false), 90_001).is_empty(), "the output going too is the same event");
        assert_eq!(l.seen(Seen::Output(true), 95_000), [Do::CheckStream], "back on its own, sound stays where you put it");
    }

    #[test]
    fn an_output_that_blinks_out_and_back_disturbs_nothing() {
        let mut l = ready();
        assert!(l.seen(Seen::Output(false), 90_000).is_empty());
        assert!(l.seen(Seen::Output(true), 90_000 + LOST_GRACE - 1).is_empty(), "no pause, no second announcement");
        assert_eq!(l.stage, Stage::Ready);
        assert!(l.tick(90_000 + LOST_GRACE).is_empty());
    }

    #[test]
    fn an_output_that_stays_gone_is_a_lost_device() {
        let mut l = ready();
        l.seen(Seen::Output(false), 90_000);
        assert_eq!(l.tick(90_000 + LOST_GRACE), [Do::Protect]);
        assert_eq!(l.stage, Stage::Lost);
    }

    #[test]
    fn the_link_going_needs_no_grace() {
        let mut l = ready();
        l.seen(Seen::Output(false), 90_000);
        assert_eq!(l.seen(Seen::Link(false), 90_100), [Do::Protect]);
    }

    #[test]
    fn dropping_mid_connect_is_a_failure_not_a_lost_device() {
        let mut l = Link::asked(0);
        l.seen(Seen::Link(true), 1000);
        assert_eq!(l.seen(Seen::Link(false), 5000), [Do::SayFailed]);
        assert_eq!(l.stage, Stage::Failed(Why::NoAnswer));
    }

    #[test]
    fn a_device_that_connected_by_itself_moves_nothing_and_says_no_failure() {
        let (mut l, first) = Link::arrived(0);
        assert_eq!(first, [Do::CheckStream]);
        assert_eq!(l.seen(Seen::Link(false), 100), [] as [Do; 0], "you never asked, so nothing to report");
        assert!(matches!(l.stage, Stage::Failed(_)));
    }

    #[test]
    fn stereo_is_asked_for_once_as_soon_as_there_is_a_link() {
        let mut l = Link::asked(0);
        l.seen(Seen::Link(true), 1000);
        assert!(l.tick(1000 + STEREO_NUDGE - 1).is_empty());
        assert_eq!(l.tick(1000 + STEREO_NUDGE), [Do::AskAgain]);
        assert!(l.tick(1000 + STEREO_NUDGE + 1).is_empty(), "once");
    }

    #[test]
    fn earbuds_back_on_their_call_profile_get_stereo_and_keep_the_sound_where_it_is() {
        let mut l = Link::joined_for_calls(0);
        assert_eq!(l.tick(STEREO_NUDGE), [Do::AskAgain]);
        assert_eq!(l.seen(Seen::Output(true), 2000), [Do::CheckStream]);
        let mut quiet = Link::joined_for_calls(0);
        quiet.tick(STEREO_NUDGE);
        assert!(quiet.tick(OUTPUT_LIMIT).is_empty(), "you didn't ask, so nothing to report");
    }

    #[test]
    fn trying_to_come_back_is_quiet_if_it_comes_to_nothing() {
        let mut l = Link::rejoin(0);
        assert_eq!(l.stage, Stage::Asking);
        assert_eq!(l.tick(LINK_LIMIT), [] as [Do; 0], "it may just be back in its case");
        assert_eq!(l.stage, Stage::Failed(Why::NoAnswer));
    }

    #[test]
    fn coming_back_leaves_the_sound_where_you_put_it() {
        let mut l = Link::rejoin(0);
        assert_eq!(l.seen(Seen::Output(true), 100), [Do::CheckStream]);
    }

    #[test]
    fn a_repair_is_followed_by_a_fresh_look() {
        let mut l = Link::asked(0);
        l.seen(Seen::Output(true), 100);
        for _ in 0..STREAM_TRIES {
            l.seen(Seen::Stream { opens: false, repairable: true }, 200);
        }
        assert_eq!(l.recheck(300), [Do::CheckStream]);
        assert_eq!(l.stage, Stage::Opening);
        assert_eq!(l.seen(Seen::Stream { opens: true, repairable: false }, 400), [Do::SayReady]);
        assert_eq!(l.recheck(500), [] as [Do; 0], "it's only for one that was refused");
    }

    #[test]
    fn only_working_stages_are_busy_and_settled_ones_have_no_deadline() {
        assert!(Link::asked(0).busy());
        let l = ready();
        assert!(!l.busy());
        assert_eq!(l.deadline(), None);
    }
}
