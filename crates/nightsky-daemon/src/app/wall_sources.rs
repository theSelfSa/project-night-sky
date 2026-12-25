//! The app's side of the wallpaper sources: starting them, telling them about
//! settings and the desktop in front, and the `wallpaper` op on the channel
//! that Settings and the command line use.

use nightsky_ipc::ClientId;
use serde_json::{Value, json};

use super::App;
use crate::wallpaper::live::{Keeper, Tell};
use crate::wallpaper::{Ask, Reply, Service};

/// The wallpaper sources' state on the app.
#[derive(Default)]
pub(super) struct WallSources {
    pub service: Option<Service>,
    pub live: Option<Keeper>,
    /// The desktop last told (32 hex digits, as Settings names desktops).
    pub desktop: Option<String>,
}

impl App {
    pub(super) fn wall_sources_start(&mut self) {
        if self.wall_sources.service.is_none() {
            let config = self.engine.config();
            self.wall_sources.service = Service::start(config.wallpaper_sources.clone(), config.wallpaper_engine.clone());
            // Whose picture Windows' lock screen shows, before anything asks.
            if let Some(w) = &self.wall_sources.service {
                w.ask(Ask::LockOwned(crate::lock::owns_picture(&config.lock)));
                let calm = super::island_options(config).calm;
                crate::lock::start(crate::lock::settings_of(config, calm), w.sender());
            }
        }
        if self.wall_sources.live.is_none()
            && let (Some(ipc), Some(w)) = (&self.ipc, &self.wall_sources.service)
        {
            self.wall_sources.live = Keeper::start(ipc.clone(), w.sender(), w.status_handle());
        }
        self.wall_live_told();
        self.everyday_start();
    }

    pub(super) fn wall_sources_reloaded(&mut self) {
        let config = self.engine.config();
        if let Some(w) = &self.wall_sources.service {
            w.ask(Ask::Settings(Box::new(config.wallpaper_sources.clone())));
            w.ask(Ask::Engine(config.wallpaper_engine.clone()));
        }
        self.wall_live_told();
        self.everyday_reloaded();
    }

    /// The live wallpapers' settings and the theme they draw in.
    fn wall_live_told(&mut self) {
        let Some(k) = &self.wall_sources.live else { return };
        let config = self.engine.config();
        let s = &config.wallpaper_sources;
        // No place set: a mid-latitude sky at this time zone's longitude.
        let lon = s.longitude.unwrap_or_else(|| crate::wallpaper::utc_offset_minutes() as f64 / 4.0);
        k.tell(Tell::Settings { live: Box::new(config.live.clone()), lat: s.latitude.unwrap_or(45.0), lon });
        let t = crate::paths::theme(config);
        k.tell(Tell::Look(json!({
            "screen": nightsky_theme::hex(t.screen),
            "ink": nightsky_theme::hex(t.ink),
            "accent": nightsky_theme::hex(t.accent),
            "signal": nightsky_theme::hex(t.signal),
            "cool": nightsky_theme::hex(t.cool),
            "grain": t.grain,
            "scanlines": t.scanlines,
            "snap": t.motion == nightsky_theme::Motion::Snap,
        })));
    }

    /// What the live host said.
    pub(super) fn on_live_note(&mut self, message: &Value) {
        if let Some(k) = &self.wall_sources.live {
            k.tell(Tell::Note(message.clone()));
        }
    }

    /// The desktop in front, after a switch.
    pub(super) fn wall_sources_desktop(&mut self, id: u128) {
        let id = format!("{id:032x}");
        if self.wall_sources.desktop.as_deref() == Some(id.as_str()) {
            return;
        }
        self.wall_sources.desktop = Some(id.clone());
        if let Some(w) = &self.wall_sources.service {
            w.ask(Ask::Desktop(id));
        }
    }

    /// `{"op":"wallpaper","do":…}`. Every `do` answers once:
    /// - `status` (or none): what the sources, Wallpaper Engine and the live host are doing;
    /// - `daily`, `next_online`, `keep`, `import` (`heic`, `folder`): queued;
    /// - `engine_library` (`screen`?), `engine_open` (`id`, `screen`?),
    ///   `engine_close` (`screen`), `engine_prop` (`id`, `screen`, `key`,
    ///   `value`), `lively_open` (`id`, `screen`), `lively_close` (`screen`?):
    ///   from the sources' thread.
    pub(super) fn on_wallpaper_ipc(&mut self, client: ClientId, message: &Value) {
        let text = |key: &str| message.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
        let ipc = self.ipc.clone();
        let reply: Reply = Box::new(move |v: Value| {
            if let Some(ipc) = ipc {
                ipc.send(client, &json!({ "type": "wallpaper", "answer": v }));
            }
        });
        // Everyday use: sets, history, hidden wallpapers, Keep and Back.
        if let "everyday" | "history" | "hidden" | "unhide" | "sets" | "unpick" | "use_set" | "folder" | "go" | "back" | "never" | "pin" | "clear_history" = text("do").as_str() {
            let mut m = message.clone();
            if text("do") == "pin" {
                m["do"] = json!("keep");
            }
            match &self.everyday.service {
                Some(s) => s.ask(crate::everyday::Ask::Query { message: m, reply }),
                None => reply(json!({ "ok": false, "error": "wallpapers aren't running" })),
            }
            return;
        }
        let Some(w) = &self.wall_sources.service else {
            reply(json!({ "ok": false, "error": "wallpaper sources aren't running" }));
            return;
        };
        let screen = Some(text("screen")).filter(|s| !s.is_empty());
        let queued = json!({ "ok": true });
        match text("do").as_str() {
            "daily" => {
                w.ask(Ask::Daily);
                reply(queued);
            }
            "next_online" => {
                w.ask(Ask::NextOnline);
                reply(queued);
            }
            "keep" => {
                w.ask(Ask::Keep);
                reply(queued);
            }
            "import" if !text("heic").is_empty() && !text("folder").is_empty() => {
                w.ask(Ask::Import { heic: text("heic").into(), folder: text("folder").into() });
                reply(queued);
            }
            "engine_library" => w.ask(Ask::EngineLibrary { screen, reply }),
            "lively_open" if !text("id").is_empty() && screen.is_some() => w.ask(Ask::LivelyOpen { id: text("id"), screen: screen.unwrap_or_default(), reply }),
            "lively_close" => w.ask(Ask::LivelyClose { screen, reply }),
            "engine_close" if screen.is_some() => w.ask(Ask::EngineClose { screen: screen.unwrap_or_default(), reply }),
            "engine_open" if !text("id").is_empty() => w.ask(Ask::EngineOpen { id: text("id"), screen, reply }),
            "engine_prop" if !text("id").is_empty() && screen.is_some() && !text("key").is_empty() => w.ask(Ask::EngineProp {
                id: text("id"),
                screen: screen.unwrap_or_default(),
                key: text("key"),
                value: message.get("value").cloned().unwrap_or(Value::Null),
                reply,
            }),
            "status" | "" => {
                let s = w.status();
                reply(json!({
                    "credit": s.credit,
                    "pictures": s.pictures,
                    "placeholders": s.placeholders,
                    "trouble": s.trouble.map(|(p, said)| json!({ "provider": p, "said": said })),
                    "imported": s.imported.map(|r| match r { Ok(m) => json!({ "ok": m }), Err(e) => json!({ "error": e }) }),
                    "engine": s.engine,
                    "lively": s.lively,
                    "lock": s.lock,
                    "lock_picture_mode": crate::wallpaper::lock_image::picture_mode(),
                    "live": self.live_status_json(),
                }));
            }
            _ => reply(json!({ "ok": false, "error": "unknown or incomplete request" })),
        }
    }

    /// Something that decides whether live wallpapers play changed (locked, and
    /// whether Project Night Sky's lock screen shows them, now;
    /// the live policy adds cover, full screen, power and remote sessions).
    pub(super) fn wall_playback_changed(&mut self) {
        let want = if super::locked() && !crate::lock::wallpaper_plays() { Some(false) } else { None };
        if let Some(w) = &self.wall_sources.service {
            w.ask(Ask::EnginePlayback(want));
        }
        if let Some(k) = &self.wall_sources.live {
            k.tell(Tell::Poke);
        }
    }

    /// The live host as Settings sees it.
    pub(super) fn live_status_json(&self) -> Value {
        self.wall_sources.live.as_ref().map(Keeper::status).unwrap_or(Value::Null)
    }
}
