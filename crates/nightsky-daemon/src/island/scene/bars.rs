//! The spectrum's bars, where music shows: in place of the pause button
//! while a song plays, and beside its title in the dashboard's media pane.

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;

use super::Scene;
use super::content::Content;
use super::dashboard::Pane;
use crate::island::gfx::{Gfx, rect};
use crate::island::spectrum::BANDS;

/// How often the bars are drawn while they show.
pub(super) const SPECTRUM_FRAME: f64 = 1.0 / 30.0;

impl Scene {
    /// Music that plays is on show: on the island, or in the dashboard's
    /// media pane. Only then is the spectrum worked out.
    pub fn wants_spectrum(&self) -> bool {
        let playing = |title: &str| self.media.as_ref().is_some_and(|(np, _)| np.playing && np.title == title);
        match &self.current {
            Some(Content::NowPlaying(np)) => np.playing && (self.media.is_none() || playing(&np.title)),
            Some(Content::Dashboard) => self.pane == Pane::Media && self.media.as_ref().is_some_and(|(np, _)| np.playing),
            _ => false,
        }
    }

    /// The bands to draw (none: the spectrum isn't running).
    pub fn set_spectrum(&mut self, levels: Option<[f32; BANDS]>) {
        self.spectrum = levels;
    }

    /// The bars are up and moving: drawn a few dozen times a second.
    pub(super) fn spectrum_live(&self) -> bool {
        self.spectrum.is_some() && self.wants_spectrum()
    }

    /// The spectrum as `count` bars in `r`, each from its middle, the
    /// quietest a sliver; false when there's none to draw.
    pub(super) fn bars(&self, g: &Gfx, r: D2D_RECT_F, count: usize, a: f32) -> bool {
        let Some(levels) = self.spectrum.filter(|_| self.spectrum_live()) else { return false };
        let tk = g.theme.clone();
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let gap = (w / count as f32 * 0.35).max(1.0);
        let bar = (w - gap * (count - 1) as f32) / count as f32;
        let cy = (r.top + r.bottom) / 2.0;
        for (i, level) in grouped(&levels, count).into_iter().enumerate() {
            let tall = (h * level).max(bar.min(2.5));
            g.fill_round(rect(r.left + i as f32 * (bar + gap), cy - tall / 2.0, bar, tall), bar / 2.0, tk.accent, a);
        }
        true
    }
}

/// `count` bars from the bands: each the mean of its share, lifted a little
/// toward the top, which hearing (and music) have less of.
fn grouped(levels: &[f32; BANDS], count: usize) -> Vec<f32> {
    (0..count)
        .map(|i| {
            let (from, to) = (i * BANDS / count, ((i + 1) * BANDS / count).max(i * BANDS / count + 1));
            let mean = levels[from..to].iter().sum::<f32>() / (to - from) as f32;
            (mean * (1.0 + 0.5 * i as f32 / count as f32)).min(1.0)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::super::Scene;
    use super::*;
    use crate::island::{NowPlaying, Show};

    fn song(playing: bool) -> NowPlaying {
        NowPlaying { title: "Low Tide".into(), artist: "Harbour Lights".into(), app: "Radio".into(), playing, position: None, duration: None, art: None }
    }

    #[test]
    fn the_spectrum_is_wanted_only_while_music_that_plays_is_on_show() {
        let now = Instant::now();
        let mut s = Scene::new();
        s.apply(Show::Media(Some(song(true))), now);
        assert!(!s.wants_spectrum(), "playing, but the island shows nothing");
        s.apply(Show::NowPlaying(song(true)), now);
        assert!(s.wants_spectrum());
        s.apply(Show::Media(Some(song(false))), now);
        assert!(!s.wants_spectrum(), "paused");
        s.apply(Show::Media(Some(song(true))), now);
        s.apply(Show::Chip { icon: "caps".into(), label: "Caps Lock on".into(), tone: crate::island::Tone::Warm }, now);
        assert!(!s.wants_spectrum(), "something else came over it");
        s.open_dashboard();
        assert!(s.wants_spectrum(), "the dashboard opens on music that plays");
        s.scroll(1);
        assert!(!s.wants_spectrum(), "another pane");
    }

    #[test]
    fn only_a_spectrum_that_runs_keeps_the_island_drawing_and_slowly() {
        let now = Instant::now();
        let mut s = Scene::new();
        s.apply(Show::Media(Some(song(true))), now);
        s.apply(Show::NowPlaying(song(true)), now);
        for i in 0..600u64 {
            s.step(1.0 / 120.0, now + std::time::Duration::from_micros(i * 8333));
        }
        assert!(!s.animating(), "settled, and no spectrum running");
        s.set_spectrum(Some([0.5; BANDS]));
        assert!(s.animating());
        assert!(s.idling(now + std::time::Duration::from_secs(5)), "only the bars move");
        assert_eq!(s.idle_frame(), SPECTRUM_FRAME);
        s.set_spectrum(None);
        assert!(!s.animating());
    }

    /// [G3] What a frame of now playing costs with the bars and without,
    /// drawn off screen at 1.5x as the island's window is.
    #[test]
    #[ignore = "measures for the report"]
    fn measures_a_frame_with_the_bars() {
        // SAFETY: COM for this test thread, for drawing off screen.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        let theme = std::sync::Arc::new(nightsky_theme::resolve_for("graphite", &[], nightsky_theme::Mode::Dark).0);
        let scale = 1.5;
        let mut stage = crate::island::gfx::Offscreen::new((crate::island::CANVAS_W * scale) as u32, (crate::island::CANVAS_H * scale) as u32, scale).unwrap();
        stage.set_theme(theme.clone());
        let now = Instant::now();
        let mut s = Scene::new();
        s.set_form(&theme);
        s.appear();
        s.apply(Show::Media(Some(song(true))), now);
        s.apply(Show::NowPlaying(song(true)), now);
        for i in 0..240u64 {
            s.step(1.0 / 120.0, now + std::time::Duration::from_micros(i * 8333));
        }
        let mut time = |bars: bool, s: &mut Scene| {
            let began = crate::island::spectrum::thread_time();
            for k in 0..90 {
                s.set_spectrum(bars.then(|| std::array::from_fn(|b| ((k + b) % 7) as f32 / 7.0)));
                let _ = stage.render(|g| s.draw(g, now)).unwrap();
            }
            (crate::island::spectrum::thread_time() - began) as f64 / 1e6 / 90.0
        };
        let (plain, with) = (time(false, &mut s), time(true, &mut s));
        println!("island frame, now playing: {plain:.3} ms without the bars, {with:.3} ms with; at 30 a second: {:.1} ms of processor time a second", with * 30.0);
    }

    #[test]
    fn bars_take_their_share_of_the_bands() {
        let mut levels = [0.0; BANDS];
        levels[..BANDS / 2].fill(0.4);
        let bars = grouped(&levels, 4);
        assert_eq!(bars.len(), 4);
        assert!(bars[0] > 0.39 && bars[3] == 0.0);
        assert!(grouped(&[1.0; BANDS], 6).iter().all(|b| *b <= 1.0));
    }
}
