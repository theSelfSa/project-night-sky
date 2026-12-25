//! The time the desk goes by: Windows' own, or in a test one that moves only
//! when the test says so.

use std::time::Instant;

use nightsky_win::locale::{self, Local};

/// A steady clock, for how long things take and when they're due.
pub fn instant() -> Instant {
    #[cfg(test)]
    if let Some(m) = made_up::now() {
        return m.steady;
    }
    Instant::now()
}

/// The time on the wall here.
pub fn local() -> Local {
    #[cfg(test)]
    if let Some(m) = made_up::now() {
        return Local { ms: (m.wall_ns % SECOND / 1_000_000) as u16, ..locale::from_unix(m.wall_ns / SECOND).unwrap() };
    }
    locale::now()
}

/// Seconds since 1970.
pub fn unix() -> i64 {
    #[cfg(test)]
    if let Some(m) = made_up::now() {
        return m.wall_ns / SECOND;
    }
    crate::now::unix() as i64
}

#[cfg(test)]
const SECOND: i64 = 1_000_000_000;

#[cfg(test)]
pub mod made_up {
    use std::cell::Cell;
    use std::time::{Duration, Instant};

    use super::SECOND;

    /// A steady clock and one on the wall: someone may set the second.
    #[derive(Clone, Copy)]
    pub struct Time {
        pub steady: Instant,
        /// Nanoseconds since 1970: in anything coarser it falls behind the
        /// steady one a little each time some goes by.
        pub wall_ns: i64,
    }

    thread_local! {
        static NOW: Cell<Option<Time>> = const { Cell::new(None) };
    }

    pub fn now() -> Option<Time> {
        NOW.get()
    }

    /// This thread's time is made up from here, `unix` on the wall.
    pub fn start(unix: i64) {
        NOW.set(Some(Time { steady: Instant::now(), wall_ns: unix * SECOND }));
    }

    /// Time goes by.
    pub fn pass(by: Duration) {
        let t = NOW.get().unwrap();
        NOW.set(Some(Time { steady: t.steady + by, wall_ns: t.wall_ns + by.as_nanos() as i64 }));
    }

    /// Someone sets the clock on the wall.
    pub fn set_wall(unix: i64) {
        NOW.set(NOW.get().map(|t| Time { wall_ns: unix * SECOND, ..t }));
    }

    #[test]
    fn both_clocks_go_by_as_much() {
        start(1_000);
        let from = super::instant();
        (0..3000).for_each(|_| pass(Duration::from_micros(333_333)));
        assert_eq!(super::instant() - from, Duration::from_micros(999_999_000));
        assert_eq!((super::unix(), super::local().ms), (1_999, 999));
    }
}
