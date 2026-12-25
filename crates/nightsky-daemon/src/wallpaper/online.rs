//! Online wallpapers: Wallhaven, Bing's picture of the day, Windows Spotlight
//! and NASA's Astronomy Picture of the Day. Unsplash is left out on purpose:
//! its API rules forbid wallpaper apps.
//!
//! Each provider is isolated: building its request and reading its answer
//! are pure (tested on fixtures), and a failure of one (the unofficial Bing
//! and Spotlight endpoints may change any day; APOD's backend moved in 2026)
//! logs once and keeps the current wallpaper. Nothing polls: the daily check
//! runs once a day and when the network comes back.
//!
//! Wallhaven: SFW only (purity 100) unless you turn "sketchy" on and store a
//! key; NSFW is never asked for. At most 40 calls a minute (its limit is 45);
//! a 429 backs off, doubling from 30 s to an hour.

use std::time::{Duration, Instant};

use serde_json::Value;

/// Which provider.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Provider {
    Wallhaven,
    Bing,
    Spotlight,
    Apod,
}

impl Provider {
    pub fn name(self) -> &'static str {
        match self {
            Provider::Wallhaven => "wallhaven",
            Provider::Bing => "bing",
            Provider::Spotlight => "spotlight",
            Provider::Apod => "apod",
        }
    }
}

/// A picture a provider offers, with what the attribution card shows.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Candidate {
    /// Stable within the provider (Wallhaven id, Bing hash, APOD date…).
    pub id: String,
    pub host: String,
    pub path: String,
    pub title: String,
    /// The author or copyright line.
    pub credit: String,
    pub licence: String,
    /// A page about the picture.
    pub link: String,
    pub width: u32,
    pub height: u32,
}

/// A request: host and path (HTTPS only).
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub host: String,
    pub path: String,
}

/// Why a provider gave nothing.
#[derive(Clone, Debug, PartialEq)]
pub enum Trouble {
    /// 429: wait and try later.
    Busy,
    /// Not JSON we know (the endpoint changed).
    Changed(String),
    /// Nothing usable today (APOD's video days, an empty answer).
    Nothing,
    Offline,
}

/// Splits `https://host/path?q` into host and path.
pub fn split_url(url: &str) -> Option<(String, String)> {
    let rest = url.strip_prefix("https://")?;
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    (!host.is_empty()).then(|| (host.to_string(), path.to_string()))
}

/// Percent-encodes a query value.
pub fn encode(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => o.push(b as char),
            b' ' => o.push('+'),
            _ => o.push_str(&format!("%{b:02X}")),
        }
    }
    o
}

// ---------- Wallhaven ----------

/// What to ask Wallhaven for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WallhavenAsk {
    pub query: String,
    /// "sketchy" too (needs a key).
    pub sketchy: bool,
    /// Screen ratios like "16x10".
    pub ratios: Vec<String>,
    /// The largest screen, like "2560x1600".
    pub atleast: Option<String>,
    /// A 6-letter seed for random order (kept so pages don't repeat).
    pub seed: Option<String>,
    pub page: u32,
    pub key: Option<String>,
}

pub fn wallhaven_request(a: &WallhavenAsk) -> Request {
    // SFW always; sketchy only with a key; never NSFW.
    let purity = if a.sketchy && a.key.is_some() { "110" } else { "100" };
    let mut q = vec![format!("purity={purity}"), "categories=111".to_string()];
    if a.query.trim().is_empty() {
        q.push("sorting=toplist".into());
        q.push("topRange=1M".into());
    } else {
        q.push(format!("q={}", encode(a.query.trim())));
        match &a.seed {
            Some(s) => {
                q.push("sorting=random".into());
                q.push(format!("seed={}", encode(s)));
            }
            None => q.push("sorting=relevance".into()),
        }
    }
    if !a.ratios.is_empty() {
        q.push(format!("ratios={}", encode(&a.ratios.join(","))));
    }
    if let Some(at) = &a.atleast {
        q.push(format!("atleast={}", encode(at)));
    }
    if a.page > 1 {
        q.push(format!("page={}", a.page));
    }
    if let Some(k) = &a.key {
        q.push(format!("apikey={}", encode(k)));
    }
    Request { host: "wallhaven.cc".into(), path: format!("/api/v1/search?{}", q.join("&")) }
}

pub fn parse_wallhaven(status: u32, body: &[u8]) -> Result<(Vec<Candidate>, Option<String>), Trouble> {
    if status == 429 {
        return Err(Trouble::Busy);
    }
    let v: Value = serde_json::from_slice(body).map_err(|e| Trouble::Changed(e.to_string()))?;
    let data = v["data"].as_array().ok_or_else(|| Trouble::Changed("no data".into()))?;
    let seed = v["meta"]["seed"].as_str().map(str::to_string);
    let out: Vec<Candidate> = data
        .iter()
        .filter(|d| d["purity"].as_str().is_none_or(|p| p != "nsfw"))
        .filter_map(|d| {
            let (host, path) = split_url(d["path"].as_str()?)?;
            Some(Candidate {
                id: d["id"].as_str()?.to_string(),
                host,
                path,
                title: String::new(),
                credit: d["uploader"]["username"].as_str().map(|u| format!("Uploaded by {u} on Wallhaven")).unwrap_or_else(|| "Wallhaven".into()),
                licence: "As posted on Wallhaven; rights stay with the creator".into(),
                link: d["url"].as_str().unwrap_or_default().to_string(),
                width: d["dimension_x"].as_u64().unwrap_or(0) as u32,
                height: d["dimension_y"].as_u64().unwrap_or(0) as u32,
            })
        })
        .collect();
    if out.is_empty() { Err(Trouble::Nothing) } else { Ok((out, seed)) }
}

/// A token bucket: `rate` calls per `per`, starting full.
#[derive(Clone, Debug)]
pub struct Bucket {
    rate: u32,
    per: Duration,
    tokens: f64,
    at: Instant,
}

impl Bucket {
    pub fn new(rate: u32, per: Duration) -> Self {
        Self { rate, per, tokens: rate as f64, at: Instant::now() }
    }

    /// Takes a token at `now` if one is there.
    pub fn take(&mut self, now: Instant) -> bool {
        let gained = now.saturating_duration_since(self.at).as_secs_f64() / self.per.as_secs_f64() * self.rate as f64;
        self.tokens = (self.tokens + gained).min(self.rate as f64);
        self.at = now;
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

/// Exponential back-off after "busy": 30 s, 1 min, 2 min … up to an hour.
#[derive(Clone, Debug, Default)]
pub struct Backoff {
    strikes: u32,
    until: Option<Instant>,
}

impl Backoff {
    pub fn busy(&mut self, now: Instant) -> Duration {
        let wait = Duration::from_secs((30u64 << self.strikes.min(7)).min(3600));
        self.strikes += 1;
        self.until = Some(now + wait);
        wait
    }
    pub fn fine(&mut self) {
        self.strikes = 0;
        self.until = None;
    }
    pub fn waiting(&self, now: Instant) -> bool {
        self.until.is_some_and(|u| now < u)
    }
}

// ---------- Bing ----------

pub fn bing_request(market: &str) -> Request {
    let mkt = if market.trim().is_empty() { "en-US".to_string() } else { market.trim().to_string() };
    Request { host: "www.bing.com".into(), path: format!("/HPImageArchive.aspx?format=js&idx=0&n=8&mkt={}", encode(&mkt)) }
}

/// Bing's answer; `uhd` asks for the 4K version (`_UHD.jpg`, community knowledge).
pub fn parse_bing(status: u32, body: &[u8], uhd: bool) -> Result<Vec<Candidate>, Trouble> {
    if status == 429 {
        return Err(Trouble::Busy);
    }
    let v: Value = serde_json::from_slice(body).map_err(|e| Trouble::Changed(e.to_string()))?;
    let images = v["images"].as_array().ok_or_else(|| Trouble::Changed("no images".into()))?;
    let out: Vec<Candidate> = images
        .iter()
        .filter_map(|i| {
            let path = if uhd { format!("{}_UHD.jpg", i["urlbase"].as_str()?) } else { i["url"].as_str()?.to_string() };
            if !path.starts_with('/') {
                return None;
            }
            Some(Candidate {
                id: i["hsh"].as_str().or(i["startdate"].as_str())?.to_string(),
                host: "www.bing.com".into(),
                path,
                title: i["title"].as_str().unwrap_or_default().to_string(),
                credit: i["copyright"].as_str().unwrap_or_default().to_string(),
                licence: "Bing picture of the day; for use as a wallpaper only".into(),
                link: i["copyrightlink"].as_str().unwrap_or_default().to_string(),
                width: if uhd { 3840 } else { 1920 },
                height: if uhd { 2160 } else { 1080 },
            })
        })
        .collect();
    if out.is_empty() { Err(Trouble::Nothing) } else { Ok(out) }
}

// ---------- Windows Spotlight ----------

pub fn spotlight_request(locale: &str) -> Request {
    let loc = if locale.trim().is_empty() { "en-US" } else { locale.trim() };
    let country = loc.rsplit('-').next().unwrap_or("US");
    Request {
        host: "fd.api.iris.microsoft.com".into(),
        path: format!("/v4/api/selection?placement=88000820&bcnt=4&country={}&locale={}&fmt=json", encode(country), encode(loc)),
    }
}

/// Spotlight's answer: each item holds its own JSON as a string.
pub fn parse_spotlight(status: u32, body: &[u8]) -> Result<Vec<Candidate>, Trouble> {
    if status == 429 {
        return Err(Trouble::Busy);
    }
    let v: Value = serde_json::from_slice(body).map_err(|e| Trouble::Changed(e.to_string()))?;
    let items = v["batchrsp"]["items"].as_array().ok_or_else(|| Trouble::Changed("no items".into()))?;
    let out: Vec<Candidate> = items
        .iter()
        .filter_map(|it| {
            let inner: Value = serde_json::from_str(it["item"].as_str()?).ok()?;
            let ad = &inner["ad"];
            let (host, path) = split_url(ad["landscapeImage"]["asset"].as_str()?)?;
            let id = path.rsplit('/').next().unwrap_or(&path).split('?').next().unwrap_or_default().to_string();
            Some(Candidate {
                id,
                host,
                path,
                title: ad["title"].as_str().unwrap_or_default().to_string(),
                credit: ad["copyright"].as_str().unwrap_or_default().to_string(),
                licence: "Windows Spotlight; for use as a wallpaper only".into(),
                link: ad["ctaUri"].as_str().unwrap_or_default().trim_start_matches("microsoft-edge:").to_string(),
                width: 3840,
                height: 2160,
            })
        })
        .collect();
    if out.is_empty() { Err(Trouble::Nothing) } else { Ok(out) }
}

// ---------- NASA APOD ----------

/// The last week's entries (so a video day can walk back to the newest picture).
pub fn apod_request(key: Option<&str>, start_date: &str) -> Request {
    Request { host: "api.nasa.gov".into(), path: format!("/planetary/apod?api_key={}&start_date={}&thumbs=false", encode(key.unwrap_or("DEMO_KEY")), encode(start_date)) }
}

/// APOD's answer, newest first, pictures only (video days are skipped).
pub fn parse_apod(status: u32, body: &[u8]) -> Result<Vec<Candidate>, Trouble> {
    if status == 429 {
        return Err(Trouble::Busy);
    }
    let v: Value = serde_json::from_slice(body).map_err(|e| Trouble::Changed(e.to_string()))?;
    let list = match &v {
        Value::Array(a) => a.clone(),
        Value::Object(_) if v["date"].is_string() => vec![v.clone()],
        _ => return Err(Trouble::Changed("not a list".into())),
    };
    let mut out: Vec<Candidate> = list
        .iter()
        .filter(|e| e["media_type"].as_str() == Some("image"))
        .filter_map(|e| {
            let url = e["hdurl"].as_str().or(e["url"].as_str())?;
            let (host, path) = split_url(url)?;
            let date = e["date"].as_str()?.to_string();
            let credit = e["copyright"].as_str().map(|c| format!("© {}", c.trim().replace('\n', " "))).unwrap_or_else(|| "NASA (public domain)".into());
            Some(Candidate {
                link: format!("https://apod.nasa.gov/apod/ap{}.html", date.get(2..).unwrap_or_default().replace('-', "")),
                id: date,
                host,
                path,
                title: e["title"].as_str().unwrap_or_default().to_string(),
                licence: if e["copyright"].is_string() { "Copyrighted; shown by APOD with permission".into() } else { "Public domain (NASA)".into() },
                credit,
                width: 0,
                height: 0,
            })
        })
        .collect();
    out.sort_by(|a, b| b.id.cmp(&a.id));
    if out.is_empty() { Err(Trouble::Nothing) } else { Ok(out) }
}

/// Fetches a request: (status, body), or `Offline`.
pub fn fetch(r: &Request, most: usize) -> Result<(u32, Vec<u8>), Trouble> {
    nightsky_win::http::fetch(&r.host, &r.path, most).ok_or(Trouble::Offline)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WALLHAVEN: &str = r#"{"data":[
        {"id":"abc123","url":"https://wallhaven.cc/w/abc123","purity":"sfw","dimension_x":3840,"dimension_y":2400,
         "path":"https://w.wallhaven.cc/full/ab/wallhaven-abc123.jpg","uploader":{"username":"someone"}},
        {"id":"bad","url":"x","purity":"nsfw","path":"https://w.wallhaven.cc/full/xx/bad.jpg"},
        {"id":"nohttps","url":"x","purity":"sfw","path":"http://w.wallhaven.cc/full/xx/n.jpg"}],
        "meta":{"current_page":1,"last_page":5,"seed":"Xy12Ab"}}"#;

    #[test]
    fn wallhaven_asks_sfw_only_without_a_key() {
        let r = wallhaven_request(&WallhavenAsk { query: "neon city".into(), sketchy: true, ratios: vec!["16x10".into()], atleast: Some("2560x1600".into()), seed: Some("Xy12Ab".into()), page: 2, key: None });
        assert_eq!(r.host, "wallhaven.cc");
        assert!(r.path.contains("purity=100"));
        assert!(r.path.contains("q=neon+city") && r.path.contains("sorting=random") && r.path.contains("seed=Xy12Ab"));
        assert!(r.path.contains("ratios=16x10") && r.path.contains("atleast=2560x1600") && r.path.contains("page=2"));
        let k = wallhaven_request(&WallhavenAsk { sketchy: true, key: Some("k&y".into()), ..Default::default() });
        assert!(k.path.contains("purity=110") && k.path.contains("apikey=k%26y") && k.path.contains("sorting=toplist"));
        assert!(!k.path.contains("purity=111") && !k.path.contains("purity=001"));
    }

    #[test]
    fn wallhaven_answers_read_and_nsfw_never_passes() {
        let (c, seed) = parse_wallhaven(200, WALLHAVEN.as_bytes()).unwrap();
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].host, "w.wallhaven.cc");
        assert_eq!(c[0].path, "/full/ab/wallhaven-abc123.jpg");
        assert_eq!((c[0].width, c[0].height), (3840, 2400));
        assert!(c[0].credit.contains("someone"));
        assert_eq!(seed.as_deref(), Some("Xy12Ab"));
        assert_eq!(parse_wallhaven(429, b""), Err(Trouble::Busy));
        assert!(matches!(parse_wallhaven(200, b"<html>"), Err(Trouble::Changed(_))));
        assert_eq!(parse_wallhaven(200, br#"{"data":[]}"#), Err(Trouble::Nothing));
    }

    #[test]
    fn the_bucket_allows_forty_a_minute() {
        let t0 = Instant::now();
        let mut b = Bucket::new(40, Duration::from_secs(60));
        assert!((0..40).all(|_| b.take(t0)));
        assert!(!b.take(t0));
        // One more after 1.5 s.
        assert!(b.take(t0 + Duration::from_millis(1500)));
        assert!(!b.take(t0 + Duration::from_millis(1500)));
    }

    #[test]
    fn back_off_doubles_and_caps() {
        let t0 = Instant::now();
        let mut b = Backoff::default();
        assert_eq!(b.busy(t0), Duration::from_secs(30));
        assert_eq!(b.busy(t0), Duration::from_secs(60));
        assert!(b.waiting(t0 + Duration::from_secs(59)));
        assert!(!b.waiting(t0 + Duration::from_secs(61)));
        for _ in 0..10 {
            b.busy(t0);
        }
        assert_eq!(b.busy(t0), Duration::from_secs(3600));
        b.fine();
        assert!(!b.waiting(t0));
    }

    #[test]
    fn bing_reads_both_sizes() {
        let body = br#"{"images":[{"startdate":"20261211","url":"/th?id=OHR.Owls_EN-US123_1920x1080.jpg&rf=x","urlbase":"/th?id=OHR.Owls_EN-US123",
            "copyright":"Owls (c) Someone","copyrightlink":"https://www.bing.com/search?q=owls","title":"Owls","hsh":"h1"}]}"#;
        let c = parse_bing(200, body, true).unwrap();
        assert_eq!(c[0].path, "/th?id=OHR.Owls_EN-US123_UHD.jpg");
        assert_eq!(c[0].id, "h1");
        assert_eq!(parse_bing(200, body, false).unwrap()[0].path, "/th?id=OHR.Owls_EN-US123_1920x1080.jpg&rf=x");
        assert!(bing_request("").path.ends_with("mkt=en-US"));
        assert!(matches!(parse_bing(200, b"{}", true), Err(Trouble::Changed(_))));
    }

    #[test]
    fn spotlight_reads_items_inside_strings() {
        let item = serde_json::json!({"ad": {"landscapeImage": {"asset": "https://img-s-msn-com.akamaized.net/tenant/amp/entityid/AA1.img?w=3840"},
            "title": "A lake", "copyright": "© Someone", "ctaUri": "microsoft-edge:https://www.bing.com/search?q=lake"}}).to_string();
        let body = serde_json::json!({"batchrsp": {"items": [{"item": item}, {"item": "not json"}]}}).to_string();
        let c = parse_spotlight(200, body.as_bytes()).unwrap();
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].host, "img-s-msn-com.akamaized.net");
        assert_eq!(c[0].id, "AA1.img");
        assert_eq!(c[0].link, "https://www.bing.com/search?q=lake");
        let r = spotlight_request("en-GB");
        assert!(r.path.contains("country=GB") && r.path.contains("locale=en-GB"));
    }

    #[test]
    fn apod_skips_video_days_and_credits_copyright() {
        let body = br#"[
            {"date":"2026-12-09","media_type":"image","title":"Nebula","url":"https://apod.nasa.gov/apod/image/2612/n_1024.jpg","hdurl":"https://apod.nasa.gov/apod/image/2612/n.jpg"},
            {"date":"2026-12-10","media_type":"image","title":"Comet","url":"https://apod.nasa.gov/apod/image/2612/c.jpg","copyright":"\nAn Astronomer\n"},
            {"date":"2026-12-11","media_type":"video","title":"Launch","url":"https://www.youtube.com/embed/x"}]"#;
        let c = parse_apod(200, body).unwrap();
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].id, "2026-12-10");
        assert_eq!(c[0].credit, "© An Astronomer");
        assert_eq!(c[1].path, "/apod/image/2612/n.jpg");
        assert_eq!(c[1].credit, "NASA (public domain)");
        assert_eq!(c[1].link, "https://apod.nasa.gov/apod/ap261209.html");
        let only_video = br#"[{"date":"2026-12-11","media_type":"video","url":"https://x/y"}]"#;
        assert_eq!(parse_apod(200, only_video), Err(Trouble::Nothing));
        assert!(apod_request(None, "2026-12-04").path.contains("api_key=DEMO_KEY&start_date=2026-12-04"));
    }

    #[test]
    fn urls_split_and_encode() {
        assert_eq!(split_url("https://a.b/c?d=e"), Some(("a.b".into(), "/c?d=e".into())));
        assert_eq!(split_url("https://a.b"), Some(("a.b".into(), "/".into())));
        assert_eq!(split_url("http://a.b/c"), None);
        assert_eq!(encode("a b&c/é"), "a+b%26c%2F%C3%A9");
    }

    /// One real request to each provider, to see the parsers still match. No
    /// picture is downloaded or set.
    #[test]
    #[ignore = "live: one request to each online provider"]
    fn live_providers_answer_in_the_shapes_we_read() {
        let w = fetch(&wallhaven_request(&WallhavenAsk::default()), 2 << 20).map(|(s, b)| parse_wallhaven(s, &b).map(|(c, _)| c.len()));
        println!("wallhaven: {w:?}");
        let b = fetch(&bing_request(""), 1 << 20).map(|(s, b)| parse_bing(s, &b, true).map(|c| c.len()));
        println!("bing: {b:?}");
        let s = fetch(&spotlight_request("en-US"), 1 << 20).map(|(s, b)| parse_spotlight(s, &b).map(|c| c.len()));
        println!("spotlight: {s:?}");
        let a = fetch(&apod_request(None, "2026-12-01"), 1 << 20).map(|(s, b)| parse_apod(s, &b).map(|c| c.len()));
        println!("apod: {a:?}");
    }
}
