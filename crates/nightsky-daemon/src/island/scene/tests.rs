use super::content::LOW;
use super::dashboard::{PANE, Pane, media_buttons};
use super::*;
use crate::island::Art;
use crate::island::gfx::in_our_fonts;
use nightsky_engine::WheelItem;
use std::sync::Arc;
use std::time::Duration;

fn wheel(index: Option<usize>) -> Show {
    Show::Wheel(WheelView {
        title: "System".into(),
        items: (0..8).map(|i| WheelItem { label: format!("Item {i}"), icon: "mic".into(), enabled: true, ..Default::default() }).collect(),
        index,
        sticky: false,
        rotating: false,
        ..Default::default()
    })
}

#[test]
fn the_tallest_body_fits_its_window_at_the_top_of_its_bounce() {
    for form in [Form::Clamp, Form::Shutter, Form::Elbow, Form::Vee] {
        let mut scene = Scene::new();
        scene.form = form;
        scene.open_dashboard();
        scene.appear();
        scene.h.jolt(JOLT_LIMIT_UP);
        let mut tallest: f32 = 0.0;
        for _ in 0..240 {
            scene.step(1.0 / 120.0, Instant::now());
            tallest = tallest.max(scene.shape_now().bottom);
        }
        // Six below it for the hard shadow.
        assert!(tallest + 6.0 < CANVAS_H, "{form:?} reaches {tallest}");
    }
}

#[test]
fn a_wheel_left_alone_looks_the_same_drawn_in_part_as_drawn_whole() {
    for id in ["ghost", "mobile-suit", "bridge"] {
        let theme = Arc::new(in_our_fonts(nightsky_theme::resolve_for(id, &[], nightsky_theme::Mode::Dark).0));
        let mut stage = crate::island::gfx::Offscreen::new(1280, 800, 1.5).unwrap();
        stage.set_theme(theme.clone());
        let now = Instant::now();
        let mut s = Scene::new();
        s.set_form(&theme);
        s.apply(wheel(Some(2)), now);
        for i in 0..240u64 {
            s.step(1.0 / 120.0, now + Duration::from_micros(i * 1_000_000 / 120));
        }
        let at = now + Duration::from_secs(3);
        assert!(s.idling(at), "{id}");
        let mut frame = || stage.render(|g| s.draw_wheel(g, at, 1.5, (0, 0))).unwrap();
        let (first, second) = (frame(), frame());
        let third = frame();
        let differ = |a: &[u8], b: &[u8]| {
            let wrong: Vec<usize> = a.chunks(4).zip(b.chunks(4)).enumerate().filter(|(_, (p, q))| p != q).map(|(i, _)| i).collect();
            let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
            for i in &wrong {
                let (x, y) = (i % 1280, i / 1280);
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            }
            let most = a.iter().zip(b).map(|(p, q)| p.abs_diff(*q)).max();
            format!("{} px, most {most:?}, box {x0},{y0} to {x1},{y1}", wrong.len())
        };
        assert!(first == second, "{id}: two whole frames: {}", differ(&first, &second));
        assert!(second == third, "{id}: a part of one: {}", differ(&second, &third));
    }
}

#[test]
fn a_held_message_outlasts_any_chip_until_it_is_taken_back() {
    let now = Instant::now();
    let mut scene = Scene::new();
    scene.apply(Show::Held(Some(("warning".into(), "Allow the prompt".into()))), now);
    scene.expire(now + Duration::from_secs(600));
    assert!(scene.wants_screen());
    assert!(scene.next_expiry().is_none());
    // Something passing goes over it and it comes back.
    scene.apply(Show::Did { icon: "play".into(), label: "Play".into() }, now);
    scene.expire(now + Duration::from_secs(600));
    assert!(scene.wants_screen());
    scene.apply(Show::Held(None), now);
    assert!(!scene.wants_screen());
}

#[test]
fn quiet_leaves_nothing_up_and_nothing_moving() {
    use crate::island::switcher::{SwitchItem, SwitchShow};
    let now = Instant::now();
    let mut scene = Scene::new();
    scene.apply(Show::Wheel(WheelView { title: "System".into(), ..Default::default() }), now);
    scene.apply(Show::Tour(Some(("volume".into(), "Turn the knob".into(), "text".into(), 0, 4))), now);
    let window = SwitchItem { hwnd: 1, title: "A".into(), app: "App".into(), icon: String::new(), at: (0, 0, 800, 600), minimized: false, above_us: false };
    scene.apply(Show::Switcher(SwitchShow::Open { items: vec![window.clone()], index: 0 }), now);
    scene.switch_style = nightsky_theme::SwitchStyle::Magazine;
    scene.chosen_style = nightsky_theme::SwitchStyle::Magazine;
    scene.apply(Show::Switcher(SwitchShow::Open { items: vec![window], index: 0 }), now);
    scene.open_dashboard();
    scene.set_peek(true);
    assert!(scene.wheel_wanted() && scene.stack.active() && scene.wants_screen());
    scene.apply(Show::Quiet, now);
    assert!(scene.wheel_gone(), "the wheel's window can come down");
    assert!(!scene.stack.active() && !scene.switcher.active());
    assert!(!scene.dashboard_open() && !scene.peeking() && !scene.wants_screen());
}

#[test]
fn rotating_rings_turn_the_short_way_and_ask_for_pictures_nearby() {
    let now = Instant::now();
    let mut s = Scene::new();
    let (tx, rx) = std::sync::mpsc::channel();
    s.set_loader(tx);
    let ring = |index: Option<usize>| {
        Show::Wheel(WheelView {
            title: "Games".into(),
            items: (0..20).map(|i| WheelItem { label: format!("Game {i}"), art: Some(format!("cover{i}")), ..Default::default() }).collect(),
            index,
            sticky: true,
            rotating: true,
            ..Default::default()
        })
    };
    s.apply(ring(None), now);
    assert_eq!(s.ring_pos.target, 0.0);
    // Left from Cancel is the last game: one slot back, not twenty forward.
    s.apply(ring(Some(19)), now);
    assert_eq!(s.ring_pos.target, -1.0);
    let asked: Vec<String> = rx.try_iter().map(|(key, shelf)| {
        assert_eq!(shelf, Shelf::Covers);
        key
    }).collect();
    assert!(asked.contains(&"cover0".to_string()) && asked.contains(&"cover19".to_string()));
    assert!(!asked.contains(&"cover10".to_string()), "far away pictures wait");
    // Each picture is asked for once.
    assert_eq!(asked.iter().filter(|k| *k == "cover0").count(), 1);
}

#[test]
fn a_long_browse_of_covers_lets_the_oldest_go_and_leaves_icons_alone() {
    let now = Instant::now();
    let art = || Some(Arc::new(Art { pixels: vec![0; 4], width: 1, height: 1 }));
    let mut s = Scene::new();
    s.apply(Show::Art { key: "dock".into(), art: art(), shelf: Shelf::Icons }, now);
    for k in 0..200 {
        s.apply(Show::Art { key: format!("cover{k}"), art: art(), shelf: Shelf::Covers }, now);
    }
    assert!(s.covers.art("cover199").is_some());
    assert!(s.covers.art("cover0").is_none(), "the oldest went");
    assert!(s.art_of("dock").is_some(), "icons are on their own shelf");
    s.forget_covers();
    assert!(s.covers.art("cover199").is_none());
    assert!(s.art_of("dock").is_some(), "at rest too");
}

#[test]
fn the_cover_in_use_outlasts_the_ones_gone_past() {
    let art = || Some(Arc::new(Art { pixels: vec![0; 4], width: 1, height: 1 }));
    let mut gfx = crate::island::gfx::Offscreen::new(8, 8, 1.0).unwrap();
    let mut s = Scene::new();
    let now = Instant::now();
    s.apply(Show::Art { key: "kept".into(), art: art(), shelf: Shelf::Covers }, now);
    for k in 0..100 {
        s.apply(Show::Art { key: format!("cover{k}"), art: art(), shelf: Shelf::Covers }, now);
        gfx.render(|g| {
            g.begin();
            assert!(s.covers.picture(g, "kept").is_some(), "still there after {k}");
        })
        .unwrap();
    }
}

#[test]
fn the_wheel_has_its_own_window_and_the_island_carries_on() {
    let now = Instant::now();
    let mut s = Scene::new();
    s.apply(Show::Did { icon: "next".into(), label: "Next".into() }, now);
    assert!(s.apply(wheel(None), now));
    assert!(s.wheel_wanted());
    // The island keeps showing what just happened; the wheel is mid-screen.
    assert!(matches!(s.top(), Some(Content::Did { .. })));
    s.apply(Show::WheelEnd { chosen: false }, now);
    assert!(!s.wheel_wanted());
    for i in 0..120 {
        s.step(1.0 / 60.0, now + Duration::from_millis(i * 16));
    }
    assert!(s.wheel_gone());
    s.expire(now + Duration::from_secs(2));
    assert!(s.top().is_none());
}

#[test]
fn it_fades_away_when_nothing_is_left() {
    let now = Instant::now();
    let mut s = Scene::new();
    s.apply(Show::Did { icon: "next".into(), label: "Next".into() }, now);
    s.appear();
    for _ in 0..60 {
        s.step(1.0 / 60.0, now);
    }
    assert!(!s.gone());
    s.expire(now + Duration::from_secs(5));
    for _ in 0..120 {
        s.step(1.0 / 60.0, now);
    }
    assert!(s.gone());
}

#[test]
fn the_clamp_drops_from_the_edge_and_goes_back_into_it() {
    let mut scene = Scene::new();
    scene.set_form(&nightsky_theme::by_id("graphite"));
    assert_eq!(scene.form, Form::Clamp);
    let now = Instant::now();
    scene.apply(Show::Did { icon: "check".into(), label: "Done".into() }, now);
    scene.appear();
    assert!(scene.h.value < 1.0, "it starts inside the edge");
    settle(&mut scene);
    assert!(scene.h.value > 20.0 && scene.alpha.value > 0.99);
    scene.clear();
    settle(&mut scene);
    assert!(scene.gone());
}

#[test]
fn only_an_opened_island_waits_for_the_doors() {
    let mut scene = Scene::new();
    scene.set_form(&nightsky_theme::by_id("sumi"));
    assert_eq!(scene.form, Form::Shutter);
    let now = Instant::now();
    scene.apply(Show::Volume { level: Some(0.4), muted: false, label: "Volume".into(), right: true, at_limit: false }, now);
    assert!(scene.doors_at.is_none());
    scene.apply(Show::Notice { icon: "bell".into(), title: "Build".into(), text: "done".into() }, now);
    assert!(scene.doors_at.is_none());
    scene.set_expanded(true);
    scene.apply(Show::Failed { label: "Build".into(), reason: "broke".into() }, now);
    assert!(scene.doors_at.is_some());
}

#[test]
fn reduced_motion_arrives_without_any_of_the_show() {
    let mut scene = Scene::new();
    scene.set_form(&nightsky_theme::by_id("sumi"));
    scene.set_calm(true);
    let now = Instant::now();
    scene.apply(Show::Failed { label: "Build".into(), reason: "broke".into() }, now);
    scene.appear();
    scene.step(1.0 / 120.0, now);
    assert_eq!(scene.shake.value, 0.0, "no shake");
    assert_eq!(scene.flash, 0.0, "no flash on the rim");
    let (w, h) = scene.target_outline();
    assert_eq!((scene.w.value, scene.h.value), (w, h), "it's there, not unfolding");
    // Calm is the final state at once, with no fade either.
    assert_eq!(scene.alpha.value, 1.0, "it's there at once");
    scene.set_expanded(true);
    scene.apply(Show::Notice { icon: "bell".into(), title: "Build".into(), text: "done".into() }, now);
    assert!(scene.doors_at.is_none(), "no doors");
}

#[test]
fn a_state_starts_small_opens_on_request_and_stays_while_held() {
    let mut scene = Scene::new();
    scene.set_form(&nightsky_theme::by_id("sumi"));
    let now = Instant::now();
    scene.apply(Show::Notice { icon: "bell".into(), title: "Build".into(), text: "done".into() }, now);
    scene.appear();
    settle(&mut scene);
    let (w, h) = scene.outline();
    assert!(h < 37.0, "{w} x {h}");
    assert!(scene.has_state());
    scene.set_expanded(true);
    settle(&mut scene);
    let (wide, tall) = scene.outline();
    assert!(tall > 40.0 && wide > w);
    // Held open it doesn't run out.
    scene.expire(now + Duration::from_secs(60));
    assert!(scene.has_state());
    scene.set_expanded(false);
    settle(&mut scene);
    assert!(scene.outline().1 < 37.0);
}

#[test]
fn a_long_notice_opens_to_all_of_itself_and_still_fits_the_window() {
    let mut scene = Scene::new();
    scene.set_form(&nightsky_theme::by_id("sumi"));
    let now = Instant::now();
    let long = Show::Notice { icon: "bell".into(), title: "Build".into(), text: "word ".repeat(60) };
    scene.apply(long, now);
    scene.appear();
    settle(&mut scene);
    let small = scene.outline().1;
    scene.set_expanded(true);
    settle(&mut scene);
    let tall = scene.outline().1;
    assert!(tall > small + 40.0, "{small} to {tall}");
    assert!(tall + TOP_MARGIN + 12.0 < CANVAS_H, "{tall}");
    // A short one has nothing to unroll.
    let mut scene = Scene::new();
    scene.apply(Show::Notice { icon: "bell".into(), title: "Build".into(), text: "done".into() }, now);
    scene.set_expanded(true);
    assert_eq!(scene.target_outline().1, 47.0);
}

#[test]
fn the_top_edge_shows_one_line_and_nothing_opens_by_itself() {
    let mut scene = Scene::new();
    scene.set_form(&nightsky_theme::by_id("sumi"));
    assert!(!scene.wants_screen());
    scene.set_peek(true);
    assert!(scene.wants_screen() && scene.has_state());
    scene.appear();
    settle(&mut scene);
    assert!(scene.outline().1 < 37.0 && !scene.dashboard_open());
    // The click that follows opens the dashboard and ends the peek.
    scene.open_dashboard();
    assert!(!scene.peeking());
    scene.close_dashboard();
    assert!(!scene.wants_screen());
}

#[test]
fn every_state_rests_at_one_height() {
    let (tall, now) = (LOW, Instant::now());
    for form in ["sumi", "sortie"] {
        let mut scene = Scene::new();
        let theme = nightsky_theme::by_id(form);
        scene.set_form(&theme);
        let shows = [
            Show::Volume { level: Some(0.4), muted: false, label: "Volume".into(), right: true, at_limit: false },
            Show::Notice { icon: "bell".into(), title: "Build".into(), text: "done".into() },
            Show::Failed { label: "Build".into(), reason: "broke".into() },
            playing(),
        ];
        let mut heights = Vec::new();
        for show in shows {
            scene.apply(show, now);
            settle(&mut scene);
            heights.push(scene.target_outline().1);
        }
        assert!(heights.iter().all(|h| *h == heights[0]), "{form}: {heights:?}");
        assert!(heights[0] >= tall);
    }
}

fn settle(scene: &mut Scene) {
    for _ in 0..240 {
        scene.step(1.0 / 120.0, Instant::now());
    }
}

fn playing() -> Show {
    Show::Media(Some(NowPlaying { title: "Song".into(), artist: "Band".into(), app: "Player".into(), playing: true, position: Some(10.0), duration: Some(100.0), art: None }))
}

#[test]
fn the_dashboard_opens_on_music_that_plays_and_scrolls_within_its_panes() {
    let mut scene = Scene::new();
    let now = Instant::now();
    scene.apply(playing(), now);
    scene.open_dashboard();
    assert_eq!(scene.pane, Pane::Media);
    assert!(scene.scroll(-1), "the end still bounces");
    assert_eq!(scene.pane, Pane::Media);
    scene.scroll(1);
    assert_eq!(scene.pane, Pane::Time);
    // No weather yet: Time is followed by System, and that is the end.
    scene.scroll(5);
    assert_eq!(scene.pane, Pane::System);
    settle(&mut scene);
    assert!((scene.page.value - 2.0 * PANE.1).abs() < 1.0);
}

fn timer() -> Show {
    Show::Status { dial_battery: None, timer_until: Some(Instant::now() + Duration::from_secs(600)) }
}

fn music() -> Show {
    Show::Media(Some(NowPlaying { title: "Song".into(), artist: "Band".into(), app: "Player".into(), playing: true, position: None, duration: None, art: None }))
}

fn peeking(shows: Vec<Show>) -> Scene {
    let mut scene = Scene::new();
    let now = Instant::now();
    for show in shows {
        scene.apply(show, now);
    }
    scene.set_peek(true);
    settle(&mut scene);
    scene
}

#[test]
fn the_second_activity_sits_in_a_bubble_and_a_click_swaps_them() {
    let mut scene = peeking(vec![music(), timer()]);
    assert!(matches!(scene.current, Some(Content::NowPlaying(_))));
    assert!(matches!(scene.beside, Some(Content::Timer { .. })));
    assert!(scene.bubble_room() > 0.0);
    scene.swap();
    settle(&mut scene);
    assert!(matches!(scene.current, Some(Content::Timer { .. })));
    assert!(matches!(scene.beside, Some(Content::NowPlaying(_))));
    scene.swap();
    settle(&mut scene);
    assert!(matches!(scene.current, Some(Content::NowPlaying(_))));
}

#[test]
fn one_activity_has_no_bubble() {
    let scene = peeking(vec![music()]);
    assert_eq!(scene.bubble_room(), 0.0);
    let scene = peeking(vec![timer()]);
    assert!(matches!(scene.current, Some(Content::Timer { .. })));
    assert_eq!(scene.bubble_room(), 0.0);
    let scene = peeking(vec![]);
    assert!(matches!(scene.current, Some(Content::Now)));
}

#[test]
fn a_quick_answer_to_the_dial_stays_on_its_own() {
    let mut scene = peeking(vec![music(), timer()]);
    scene.apply(Show::Volume { level: Some(0.5), muted: false, label: "Volume".into(), right: true, at_limit: false }, Instant::now());
    settle(&mut scene);
    assert_eq!(scene.bubble_room(), 0.0);
}

#[test]
fn a_timer_that_ended_takes_its_bubble_with_it() {
    let mut scene = peeking(vec![music(), timer()]);
    scene.swap();
    scene.apply(Show::Status { dial_battery: None, timer_until: None }, Instant::now());
    settle(&mut scene);
    assert!(matches!(scene.current, Some(Content::NowPlaying(_))));
    assert_eq!(scene.bubble_room(), 0.0);
    assert!(!scene.timer_leads);
}

#[test]
fn a_swap_on_a_passing_state_replaces_it_and_gives_it_its_full_time() {
    let mut scene = Scene::new();
    let now = Instant::now();
    scene.apply(music(), now);
    scene.apply(timer(), now);
    let Show::Media(Some(np)) = music() else { unreachable!() };
    scene.apply(Show::NowPlaying(np), now);
    scene.passing.as_mut().unwrap().1 = now - Duration::from_secs(3);
    scene.swap();
    let (content, at) = scene.passing.as_ref().unwrap();
    assert!(matches!(content, Content::Timer { .. }));
    assert!(*at > now - Duration::from_secs(1));
}

#[test]
fn the_bubble_is_found_where_it_is_drawn_and_the_pointer_lights_it() {
    for form in [Form::Clamp, Form::Shutter, Form::Elbow, Form::Vee] {
        let mut scene = peeking(vec![music(), timer()]);
        scene.form = form;
        scene.retarget();
        settle(&mut scene);
        let r = scene.bubble_at(scene.shape_now(), 1.0);
        let (x, y) = ((r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0);
        assert!(scene.on_bubble(x, y), "{form:?}");
        assert!(!scene.on_bubble(scene.shape_now().left + 20.0, y), "{form:?}");
        assert!(r.right < CANVAS_W, "{form:?}");
        assert!(scene.set_bubble_pointer(Some((x, y))));
        assert!(!scene.set_bubble_pointer(Some((x, y))));
    }
}

#[test]
fn the_weather_says_how_it_went_and_only_once_it_was_asked_for() {
    let mut scene = Scene::new();
    scene.open_dashboard();
    assert!(!scene.panes().contains(&Pane::Weather));
    scene.weather_asked();
    assert!(scene.panes().contains(&Pane::Weather));
    assert_eq!(scene.weather_news, Some(crate::island::kit::Line::Waiting));
    scene.apply(Show::WeatherFailed, Instant::now());
    assert_eq!(scene.weather_news, Some(crate::island::kit::Line::Failed));
    scene.apply(Show::Weather(crate::island::Weather { temp_c: 20, feels_c: 20, text: String::new(), place: String::new(), icon: String::new(), humidity: None, wind_kmh: None, high: None, low: None }), Instant::now());
    assert_eq!(scene.weather_news, None);
    // What it knows stays through a failure to refresh it.
    scene.weather_asked();
    assert_eq!(scene.weather_news, None);
    // Switched off, or for another place: nothing of it is left.
    scene.forget_weather();
    assert!(scene.weather.is_none() && !scene.panes().contains(&Pane::Weather));
}

#[test]
fn the_system_pane_tells_waiting_from_never_and_keeps_the_last_reading() {
    let mut scene = Scene::new();
    assert!(scene.load.is_none() && !scene.load_failed);
    scene.set_load(None);
    assert!(scene.load_failed);
    scene.set_load(Some(Load { cpu: 10.0, ..Load::default() }));
    assert!(!scene.load_failed && scene.load.is_some());
}

#[test]
fn panes_arriving_keep_the_one_in_view() {
    let mut scene = Scene::new();
    let now = Instant::now();
    scene.open_dashboard();
    scene.scroll(1);
    assert_eq!(scene.pane, Pane::System);
    settle(&mut scene);
    scene.apply(playing(), now);
    assert_eq!(scene.pane, Pane::System);
    assert!((scene.page.value - 2.0 * PANE.1).abs() < 1.0, "no jump: {}", scene.page.value);
}

#[test]
fn media_buttons_are_found_where_they_are_drawn() {
    let mut scene = Scene::new();
    let now = Instant::now();
    scene.apply(playing(), now);
    scene.open_dashboard();
    settle(&mut scene);
    let well = form::well_rect(scene.form, scene.shape_now());
    let (ox, oy) = ((well.left + well.right - PANE.0) / 2.0, (well.top + well.bottom - PANE.1) / 2.0);
    for (command, x, y, _) in media_buttons(ox, oy) {
        assert_eq!(scene.hit(x, y), Some(command));
    }
    assert_eq!(scene.hit(ox + 40.0, oy + 40.0), None, "the cover is not a button");
    scene.press(MediaCommand::Toggle, now);
    assert!(!scene.media.as_ref().unwrap().0.playing, "pause shows at once");
    scene.scroll(1);
    let (_, x, y, _) = media_buttons(ox, oy)[1];
    assert_eq!(scene.hit(x, y), None, "buttons only on the media pane");
}

#[test]
fn an_open_dashboard_stays_when_a_notice_comes() {
    let mut scene = Scene::new();
    let now = Instant::now();
    scene.open_dashboard();
    scene.apply(Show::Notice { icon: "bell".into(), title: "Build".into(), text: "done".into() }, now);
    assert!(matches!(scene.top(), Some(Content::Dashboard)));
    scene.close_dashboard();
    assert!(matches!(scene.top(), Some(Content::Notice { .. })), "closed, the notice shows");
}

fn notice(title: &str) -> Show {
    Show::Notice { icon: "notification".into(), title: title.into(), text: "text".into() }
}

#[test]
fn a_second_notice_waits_its_turn_and_the_first_goes_soon_after() {
    let now = Instant::now();
    let mut scene = Scene::new();
    scene.apply(notice("one"), now);
    scene.apply(notice("two"), now + Duration::from_millis(200));
    assert!(matches!(&scene.current, Some(Content::Notice { title, .. }) if title == "one"), "the first is read first");
    assert_eq!(scene.notices.len(), 1);
    // It's up a moment more, not its whole time.
    let ends = scene.next_expiry().unwrap();
    assert!(ends <= now + Duration::from_millis(NOTICE_LEAST_MS + 5), "{:?}", ends.duration_since(now));
    scene.expire(ends);
    assert!(matches!(&scene.current, Some(Content::Notice { title, .. }) if title == "two"), "then the next");
    assert!(scene.notices.is_empty());
    assert!(scene.old.is_some(), "the two cross over");
}

#[test]
fn a_new_notice_or_song_crosses_over_and_a_level_moves_in_place() {
    let now = Instant::now();
    let mut scene = Scene::new();
    scene.apply(Show::Did { icon: "play".into(), label: "Play".into() }, now);
    for _ in 0..120 {
        scene.step(1.0 / 120.0, now);
    }
    scene.apply(Show::Did { icon: "pause".into(), label: "Pause".into() }, now);
    assert!(scene.old.is_some());
    assert_eq!(scene.content_alpha.value, 0.0);
    for _ in 0..240 {
        scene.step(1.0 / 120.0, now);
    }
    scene.apply(Show::Volume { level: Some(0.4), muted: false, label: "Volume".into(), right: true, at_limit: false }, now);
    for _ in 0..240 {
        scene.step(1.0 / 120.0, now);
    }
    scene.apply(Show::Volume { level: Some(0.42), muted: false, label: "Volume".into(), right: true, at_limit: false }, now);
    assert!(scene.old.is_none(), "a notch moves the level, it doesn't cross over");
}

/// The streak crosses on its path as a Medium move: it keeps drawing while it
/// travels, even with every spring done, and is gone on the class's time.
#[test]
fn the_streak_keeps_drawing_until_it_has_crossed() {
    use crate::island::mass::Move;
    motion::set_feel(nightsky_theme::Motion::Snap, false);
    let now = Instant::now();
    let mut scene = Scene::new();
    scene.comet = true;
    scene.apply(notice("one"), now);
    for _ in 0..120 {
        scene.step(1.0 / 120.0, now);
    }
    let travel = Move::new(Class::Medium).ms;
    scene.passing.as_mut().unwrap().1 = Instant::now() - Duration::from_secs_f32((travel - 40.0) / 1000.0);
    assert!(scene.moving(), "the springs may be done, the streak isn't");
    scene.passing.as_mut().unwrap().1 = Instant::now() - Duration::from_secs_f32((travel + 1.0) / 1000.0);
    assert!(!scene.comet_running(), "gone on its time");
}

/// The volume's ghost falls to the level as light fades (e^(−t/40) of the drop
/// left, none at 120 ms), and a ring's cells turn a notch as a Detent (8% past
/// and back, on its time).
#[test]
fn the_ghost_falls_as_light_and_a_ring_turns_as_a_detent() {
    use crate::island::mass::{LIGHT_CUT_MS, Move};
    motion::set_feel(nightsky_theme::Motion::Snap, false);
    let now = Instant::now();
    let mut scene = Scene::new();
    let volume = |l: f32| Show::Volume { level: Some(l), muted: false, label: "Volume".into(), right: true, at_limit: false };
    scene.apply(volume(0.8), now);
    for _ in 0..240 {
        scene.step(1.0 / 120.0, now);
    }
    scene.apply(volume(0.2), now);
    assert_eq!(scene.trail.value, 0.8, "the ghost stays where the level was");
    for _ in 0..40 {
        scene.step(0.001, now);
    }
    assert!((scene.trail.value - (0.2 + 0.6 * (-1.0f32).exp())).abs() < 1e-3, "{}", scene.trail.value);
    for _ in 40..LIGHT_CUT_MS as u32 {
        scene.step(0.001, now);
    }
    assert_eq!(scene.trail.value, 0.2, "gone at the light's cut");
    let ring = |index: Option<usize>| {
        Show::Wheel(WheelView { title: "Games".into(), items: (0..20).map(|i| WheelItem { label: format!("Game {i}"), ..Default::default() }).collect(), index, sticky: true, rotating: true, ..Default::default() })
    };
    scene.apply(ring(Some(3)), now);
    scene.apply(ring(Some(4)), now);
    let (from, detent) = (scene.ring_pos.value, Move::new(Class::Detent).ms);
    let mut most = 0.0f32;
    for _ in 0..detent as u32 {
        scene.step(0.001, now);
        most = most.max(scene.ring_pos.value - from);
    }
    scene.step(0.001, now);
    assert_eq!(scene.ring_pos.value, from + 1.0, "a notch, on its time");
    assert!((most - 1.08).abs() < 0.005, "8% past: {most}");
}

#[test]
fn opening_up_crosses_over_from_the_small_layout() {
    let now = Instant::now();
    let mut scene = Scene::new();
    scene.apply(notice("one"), now);
    for _ in 0..120 {
        scene.step(1.0 / 120.0, now);
    }
    scene.set_expanded(true);
    assert_eq!(scene.old_full, Some(false), "what's leaving is the small one");
    assert!(scene.old.is_some() && scene.content_alpha.value == 0.0);
}

#[test]
fn with_reduced_motion_it_fades_away_in_every_form() {
    for form in [Form::Clamp, Form::Shutter, Form::Elbow, Form::Vee] {
        let now = Instant::now();
        let mut scene = Scene::new();
        scene.form = form;
        scene.set_calm(true);
        scene.apply(Show::Did { icon: "play".into(), label: "Play".into() }, now);
        scene.expire(now + Duration::from_secs(60));
        assert_eq!(scene.alpha.target, 0.0, "{form:?}");
    }
    motion::set_feel(Motion::Snap, false);
}

#[test]
fn waiting_notices_spread_under_an_opened_one() {
    let now = Instant::now();
    let mut scene = Scene::new();
    scene.apply(notice("one"), now);
    scene.apply(notice("two"), now);
    scene.apply(notice("three"), now);
    scene.set_expanded(true);
    for _ in 0..240 {
        scene.step(1.0 / 120.0, now);
    }
    assert!(scene.spread.value > 0.99);
    scene.set_expanded(false);
    for _ in 0..240 {
        scene.step(1.0 / 120.0, now);
    }
    assert!(scene.spread.value < 0.01, "small again, they tuck back in");
}

/// Draws live activities on the island to pictures in NIGHTSKY_SHOTS, to look at.
#[test]
#[ignore = "draws to pictures for a look (needs NIGHTSKY_SHOTS)"]
fn draws_live_activities_for_a_look() {
    use crate::island::{ActivityView, Clock, Phase};
    let Ok(dir) = std::env::var("NIGHTSKY_SHOTS") else { return };
    // SAFETY: COM for this test thread, for writing the pictures.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    let dir = std::path::PathBuf::from(dir);
    let theme = Arc::new(nightsky_theme::resolve_for("ghost", &[], nightsky_theme::Mode::Dark).0);
    let (w, h) = (CANVAS_W as u32, CANVAS_H as u32);
    let mut stage = crate::island::gfx::Offscreen::new(w, h, 1.0).unwrap();
    stage.set_theme(theme.clone());
    let now = Instant::now();
    let view = |id: &str, title: &str, detail: &str, progress: Option<f32>, value: &str, clock: Option<Clock>, phase: Phase, actions: &[(&str, &str)]| ActivityView {
        id: id.into(),
        icon: "download".into(),
        art: None,
        title: title.into(),
        detail: detail.into(),
        progress,
        value: value.into(),
        clock,
        phase,
        actions: actions.iter().map(|(l, i)| (l.to_string(), i.to_string())).collect(),
        on_island: true,
    };
    let shots: Vec<(&str, Vec<ActivityView>, bool)> = vec![
        ("live-download.png", vec![view("dl", "ubuntu-24.04.iso", "2.1 GB of 5.8 GB · 24 MB/s · 3 min left", Some(0.36), "36%", None, Phase::Running, &[("Pause", "pause"), ("Cancel", "close"), ("Put away", "close")])], false),
        ("live-download-open.png", vec![view("dl", "ubuntu-24.04.iso", "2.1 GB of 5.8 GB · 24 MB/s · 3 min left", Some(0.36), "36%", None, Phase::Running, &[("Pause", "pause"), ("Cancel", "close"), ("Put away", "close")]), view("call", "In a call · Discord", "Microphone on", None, "", Some(Clock::Since(now - Duration::from_secs(754))), Phase::Running, &[("Mute mic", "mic_off")])], true),
        ("live-needs-you.png", vec![view("cc", "Claude Code · nightsky", "Claude needs your permission to use Bash", None, "", Some(Clock::Since(now - Duration::from_secs(190))), Phase::NeedsYou, &[("Put away", "close")])], false),
        ("live-meeting.png", vec![view("m", "Design review", "Starting soon", None, "", Some(Clock::Until(now + Duration::from_secs(252))), Phase::Running, &[("Join", "link"), ("Put away", "close")])], true),
        ("live-done.png", vec![view("t", "cargo build", "Done in 1m 12s", Some(1.0), "Done", None, Phase::Done, &[])], false),
    ];
    for (name, list, open) in shots {
        let mut scene = Scene::new();
        scene.set_form(&theme);
        scene.appear();
        scene.apply(Show::Activities(list), now);
        if open {
            scene.set_expanded(true);
        }
        for i in 0..240u64 {
            scene.step(1.0 / 120.0, now + Duration::from_micros(i * 8333));
        }
        let pixels = stage.render(|g| scene.draw(g, now + Duration::from_secs(2))).unwrap();
        nightsky_win::image::save_png(&dir.join(name), &pixels, w, h).unwrap();
    }
}

#[test]
fn a_ring_at_rest_shows_its_covers_once_they_have_faded_in_unwatched() {
    // SAFETY: COM for this test thread, for drawing offscreen.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    let theme = Arc::new(in_our_fonts(nightsky_theme::resolve_for("ghost", &[], nightsky_theme::Mode::Dark).0));
    let mut stage = crate::island::gfx::Offscreen::new(1280, 800, 1.5).unwrap();
    stage.set_theme(theme.clone());
    let now = Instant::now();
    let mut s = Scene::new();
    s.set_form(&theme);
    let mut pixels = Vec::with_capacity(64 * 64 * 4);
    for _ in 0..64 * 64 {
        pixels.extend_from_slice(&[40, 200, 240, 255]);
    }
    let art = Arc::new(Art { pixels, width: 64, height: 64 });
    let keys: Vec<String> = (0..6).map(|i| format!("cover {i}")).collect();
    for key in &keys {
        s.apply(Show::Art { key: key.clone(), art: Some(art.clone()), shelf: Shelf::Covers }, now);
    }
    let items = keys.iter().map(|k| WheelItem { label: k.clone(), icon: "mic".into(), enabled: true, art: Some(k.clone()), ..Default::default() }).collect();
    s.apply(Show::Wheel(WheelView { title: "Games".into(), items, index: Some(1), sticky: true, rotating: true, ..Default::default() }), now);
    for i in 0..300u64 {
        s.step(1.0 / 120.0, now + Duration::from_micros(i * 1_000_000 / 120));
    }
    let at = now + Duration::from_millis(2500);
    assert!(s.idling(at));
    // The first frame makes the pictures, which then fade in with no frame drawn.
    let before = stage.render(|g| s.draw_wheel(g, at, 1.5, (0, 0))).unwrap();
    std::thread::sleep(Duration::from_millis((motion::PICTURE_MS * 2.0) as u64));
    let after = stage.render(|g| s.draw_wheel(g, at, 1.5, (0, 0))).unwrap();
    assert!(before != after, "the covers came in");
}

#[test]
fn only_what_waits_on_you_counts_for_over_full_screen() {
    use crate::island::{ActivityView, Phase};
    let view = |id: &str, phase: Phase, on_island: bool| ActivityView {
        id: id.into(),
        icon: "call".into(),
        art: None,
        title: id.into(),
        detail: String::new(),
        progress: None,
        value: String::new(),
        clock: None,
        phase,
        actions: Vec::new(),
        on_island,
    };
    let now = Instant::now();
    let mut scene = Scene::new();
    assert!(!scene.needs_you());
    scene.apply(Show::Activities(vec![view("download", Phase::Running, true)]), now);
    assert!(!scene.needs_you(), "a download isn't a reason to cover a full-screen window");
    scene.apply(Show::Activities(vec![view("ring", Phase::NeedsYou, false), view("download", Phase::Running, true)]), now);
    assert!(!scene.needs_you(), "one put away stays away");
    scene.apply(Show::Activities(vec![view("ring", Phase::NeedsYou, true), view("download", Phase::Running, true)]), now);
    assert!(scene.needs_you());
}

/// Strips of the island's motion, written to `NIGHTSKY_PREVIEW_DIR` when it's
/// set, at 125%, a frame every 8 ms, in Graphite and Washi: the body deploying
/// and opening (Heavy), and each kick as it is now — the click, the volume at
/// either limit, done, not there, a tour's step and the failed shake
/// (`island-{theme}-{what}-every8ms.png`).
#[test]
fn m2_island_strips() {
    use crate::island::mass::{Class, Move};
    use crate::island::strips::{self, Frame, Mark};
    let Some(dir) = strips::dir() else { return };
    let scale = 1.25f32;
    let (pw, ph) = ((CANVAS_W * scale) as u32, (CANVAS_H * scale) as u32);
    let heavy = Move::new(Class::HeavyOpen).still_ms();
    let detent = Move::new(Class::Detent).ms;
    let volume = |at_limit: bool, right: bool| Show::Volume { level: Some(if right { 1.0 } else { 0.0 }), muted: false, label: "Speakers".into(), right, at_limit };
    motion::set_feel(nightsky_theme::Motion::Snap, false);
    for (id, mode) in [("graphite", nightsky_theme::Mode::Dark), ("washi", nightsky_theme::Mode::Light)] {
        let theme = Arc::new(in_our_fonts(nightsky_theme::resolve_for(id, &[], mode).0));
        let back = strips::backdrop(mode == nightsky_theme::Mode::Light);
        let mut stage = crate::island::gfx::Offscreen::new(pw, ph, scale).unwrap();
        stage.set_theme(theme.clone());
        // A scene at rest by `t0`, drawn once on the way (so what comes
        // first has had its rim flash): showing the volume, or quiet.
        let t0 = Instant::now();
        let ready = |stage: &mut crate::island::gfx::Offscreen, with_volume: bool| {
            let mut s = Scene::new();
            s.set_form(&theme);
            if with_volume {
                s.apply(volume(false, true), t0 - Duration::from_millis(600));
            }
            s.appear();
            let from = t0 - Duration::from_millis(600);
            for i in 0..72u64 {
                let now = from + Duration::from_micros(i * 8333);
                s.step(1.0 / 120.0, now);
                if i == 12 {
                    stage.render(|g| s.draw(g, now)).unwrap();
                }
            }
            s
        };
        // What happens at 0, then a frame every 8 ms to `last`; still from `still`.
        type Kick<'a> = Box<dyn Fn(&mut Scene) + 'a>;
        let shows: Vec<(&str, u32, f32, Kick)> = vec![
            ("deploy", 304, heavy, Box::new(|s: &mut Scene| {
                *s = Scene::new();
                s.set_form(&theme);
                s.apply(volume(false, true), t0);
                s.appear();
            })),
            ("open", 304, heavy, Box::new(|s: &mut Scene| { s.open_dashboard(); })),
            ("click", 200, detent, Box::new(|s: &mut Scene| s.set_expanded(true))),
            ("limit-up", 200, detent, Box::new(move |s: &mut Scene| { s.apply(volume(true, true), t0); })),
            ("limit-down", 200, detent, Box::new(move |s: &mut Scene| { s.apply(volume(true, false), t0); })),
            ("did", 304, heavy, Box::new(|s: &mut Scene| { s.apply(Show::Did { icon: "check".into(), label: "Saved".into() }, t0); })),
            ("unavailable", 304, heavy, Box::new(|s: &mut Scene| { s.apply(Show::Unavailable { label: "Next track".into(), app: "Player".into() }, t0); })),
            ("failed", 520, SHAKE_STROKES as f32 * detent, Box::new(|s: &mut Scene| { s.apply(Show::Failed { label: "Couldn't connect".into(), reason: "Not found".into() }, t0); })),
        ];
        for (what, last, still, kick) in shows {
            let mut s = ready(&mut stage, !matches!(what, "open" | "click"));
            kick(&mut s);
            let mut frames = Vec::new();
            for ms in strips::times(last) {
                let now = t0 + Duration::from_secs_f32(ms / 1000.0);
                if ms > 0.0 {
                    s.step(strips::EVERY as f32 / 1000.0, now);
                }
                let px = stage.render(|g| s.draw(g, now)).unwrap();
                frames.push(Frame { pixels: px, ms, mark: if ms >= still { Mark::Still } else { Mark::Moving } });
            }
            strips::save(&dir, &format!("island-{id}-{what}-every8ms.png"), &frames, (pw, ph), 4, last as f32, 1, back);
        }
    }
}

/// What the island shows next comes as light does: the rim lit at once and
/// decaying, the old content decaying from where it was, both gone within 120
/// ms, and the new content in by a Light's time. The body grows as a Heavy body
/// on whole device pixels, its width an even number of them, so it stays
/// centred on one; and in Calm there's no fade at all.
#[test]
fn the_island_crosses_over_as_light_and_grows_on_whole_pixels() {
    use crate::island::mass::{Class, LIGHT_CUT_MS, Move};
    motion::set_feel(nightsky_theme::Motion::Snap, false);
    let t0 = Instant::now();
    let mut s = Scene::new();
    s.apply(Show::Volume { level: Some(0.5), muted: false, label: "Speakers".into(), right: true, at_limit: false }, t0);
    s.appear();
    for i in 0..60u64 {
        s.step(1.0 / 120.0, t0 + Duration::from_micros(i * 8333));
    }
    s.last_scale = 1.25;
    let t1 = t0 + Duration::from_millis(500);
    s.apply(Show::Did { icon: "check".into(), label: "Saved".into() }, t1);
    s.step(0.0, t1);
    assert!((s.flash - RIM_FLASH).abs() < 1e-6, "the rim lit at once: {}", s.flash);
    let a0 = s.old.as_ref().map(|(_, a)| *a).expect("the volume goes as the change comes");
    let mut ms = 0.0;
    let light = Move::new(Class::Light).ms;
    while ms < 200.0 {
        s.step(0.004, t1 + Duration::from_secs_f32(ms / 1000.0));
        ms += 4.0;
        let old = s.old.as_ref().map(|(_, a)| *a);
        if (ms - 40.0).abs() < 0.01 {
            let a = old.unwrap();
            assert!((a / a0 - (-1.0f32).exp()).abs() < 0.01, "decaying with τ 40 ms: {}", a / a0);
        }
        if ms >= LIGHT_CUT_MS {
            assert!(old.is_none() && s.flash == 0.0, "gone by {LIGHT_CUT_MS} ms ({ms})");
        }
        if ms >= light + 1.0 {
            assert_eq!(s.content_alpha.value, 1.0, "the new content in by {light} ms");
        }
        let r = s.shape_now();
        let px = (r.right - r.left) * 1.25;
        assert!((px - px.round()).abs() < 1e-3 && px.round() as i32 % 2 == 0, "an even number of whole device pixels wide at {ms}: {px}");
    }
    // Calm: no fades.
    motion::set_feel(nightsky_theme::Motion::Snap, true);
    let mut s = Scene::new();
    s.calm = true;
    s.apply(Show::Volume { level: Some(0.5), muted: false, label: "Speakers".into(), right: true, at_limit: false }, t0);
    s.appear();
    s.step(0.01, t0);
    s.apply(Show::Did { icon: "check".into(), label: "Saved".into() }, t1);
    s.step(0.001, t1);
    assert!(s.old.is_none() && s.flash == 0.0, "Calm: the old goes at once, no flash");
    motion::set_feel(nightsky_theme::Motion::Snap, false);
}
