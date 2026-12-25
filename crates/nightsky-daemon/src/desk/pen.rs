//! Drawing a widget's content: words, rows, columns, grids and small
//! drawings laid out in ems, as large as they are, then drawn at any size
//! through one transform. So a widget measures the same at every size, and
//! growing one changes nothing about how it is set.

use nightsky_widgets::colour::packed;
use nightsky_widgets::options::{Align, Look};
use nightsky_widgets::tone::Tone;
use windows::Win32::Graphics::Direct2D::Common::{D2D1_FIGURE_BEGIN, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN};
use windows::Win32::Graphics::Direct2D::{D2D1_CAP_STYLE_ROUND, D2D1_LINE_JOIN_ROUND, D2D1_STROKE_STYLE_PROPERTIES1, ID2D1Bitmap1, ID2D1PathGeometry1, ID2D1StrokeStyle};
use windows::Win32::Graphics::DirectWrite::{DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING};
use windows::core::Interface;
use windows_numerics::{Matrix3x2, Vector2};

use crate::island::gfx::{Gfx, Laid, Run, place, rect, then};

/// Units drawn in for each em: large enough that words set at this size
/// measure as they do at any other.
pub const EM: f32 = 32.0;
/// Room round words drawn into a picture of their own, in ems.
const SLACK: f32 = 0.5;

/// The typeface a look sets its words in, with its three weights.
#[derive(Clone, Debug, PartialEq)]
pub struct Type {
    face: String,
    fallback: &'static str,
    display: u16,
    text: u16,
    strong: u16,
    spacing: f32,
    caps: bool,
}

/// The font behind each named typeface, one of Windows' that's closest, and
/// its weights for large words, for text and for what stands out.
pub const TYPES: [(&str, &str, &str, [u16; 3]); 6] = [
    ("Quiet", "Outfit", "Segoe UI Variable Display", [300, 400, 500]),
    ("Book", "Newsreader", "Georgia", [400, 400, 600]),
    ("Poster", "Barlow Condensed", "Bahnschrift", [600, 500, 700]),
    ("Technical", "Chakra Petch", "Bahnschrift", [500, 400, 600]),
    ("Round", "Nunito", "Segoe UI", [800, 600, 800]),
    ("Brush", "Shippori Mincho B1", "Yu Mincho", [600, 500, 700]),
];

impl Type {
    pub fn of(look: &Look) -> Self {
        let (face, fallback, weights) = match look.font.strip_prefix("pc:") {
            Some(name) => (name, "Segoe UI", [400, 400, 700]),
            None => TYPES.iter().find(|(n, ..)| *n == look.font).map_or((TYPES[0].1, TYPES[0].2, TYPES[0].3), |(_, f, b, w)| (f, b, *w)),
        };
        let w = look.weight;
        let [display, text, strong] = if w > 0.0 { [w, (w * 0.7 + 130.0).clamp(200.0, 800.0), (w + 200.0).min(900.0)].map(|w| w.round() as u16) } else { weights };
        Self { face: face.into(), fallback, display, text, strong, spacing: look.spacing, caps: look.caps }
    }
}

/// Which of a widget's colours a part is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Ink,
    /// The text's colour, quieter.
    Soft,
    /// Barely there: the rest of a line, a ring's groove.
    Faint,
    Hot,
}

/// Which weight words are in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weight {
    Text,
    Strong,
    Display,
}

/// What a part of a widget does when it's clicked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Play,
    Previous,
    Next,
    /// Join the meeting shown.
    Join,
    /// Tick a line of the list.
    Tick(usize),
}

pub struct Words {
    text: String,
    size: f32,
    line: f32,
    weight: Weight,
    role: Role,
    /// Most ems wide, and whether it then goes on below.
    most: Option<(f32, bool)>,
    struck: bool,
    /// Only the outline of its letters.
    hollow: bool,
}

type Draw<'a> = Box<dyn Fn(&Pen) + 'a>;

/// A piece of a widget.
pub enum Node<'a> {
    Words(Words),
    /// Side by side, `gap` ems apart, each in the middle of the height.
    Row(f32, Vec<Node<'a>>),
    /// One under another; `side` where it's not to the widget's own side.
    Column(f32, Option<Align>, Vec<Node<'a>>),
    /// Rows of cells: columns this wide, or as wide as they need.
    Grid(Grid<'a>),
    /// A line that's full so far, 0 to 1.
    Bar(f32, f32),
    /// A drawing `w` × `h` ems, in its own units.
    Drawing { w: f32, h: f32, view: (f32, f32), draw: Draw<'a> },
    /// Nothing, this large.
    Space(f32, f32),
    /// A part that does something of its own.
    Does(Hit, Box<Node<'a>>),
}

pub struct Grid<'a> {
    pub columns: Vec<Option<f32>>,
    pub gap: (f32, f32),
    pub centred: bool,
    pub cells: Vec<Node<'a>>,
}

/// Words in the text's weight and colour.
pub fn words<'a>(text: impl Into<String>, size: f32) -> Node<'a> {
    Node::Words(Words { text: text.into(), size, line: 1.2, weight: Weight::Text, role: Role::Ink, most: None, struck: false, hollow: false })
}

/// Large words, lines `line` of their size apart.
pub fn large<'a>(text: impl Into<String>, size: f32, line: f32) -> Node<'a> {
    words(text, size).weight(Weight::Display).line(line)
}

pub fn row(gap: f32, of: Vec<Node>) -> Node {
    Node::Row(gap, of)
}

pub fn column(gap: f32, of: Vec<Node>) -> Node {
    Node::Column(gap, None, of)
}

/// A column to the left whatever side the widget is on: words beside a
/// picture, a list.
pub fn left(gap: f32, of: Vec<Node>) -> Node {
    Node::Column(gap, Some(Align::Left), of)
}

pub fn drawing<'a>(w: f32, h: f32, view: (f32, f32), draw: impl Fn(&Pen) + 'a) -> Node<'a> {
    Node::Drawing { w, h, view, draw: Box::new(draw) }
}

impl<'a> Node<'a> {
    fn with(mut self, f: impl FnOnce(&mut Words)) -> Self {
        if let Node::Words(w) = &mut self {
            f(w);
        }
        self
    }

    pub fn weight(self, weight: Weight) -> Self {
        self.with(|w| w.weight = weight)
    }

    pub fn strong(self) -> Self {
        self.weight(Weight::Strong)
    }

    pub fn line(self, line: f32) -> Self {
        self.with(|w| w.line = line)
    }

    pub fn role(self, role: Role) -> Self {
        self.with(|w| w.role = role)
    }

    pub fn soft(self) -> Self {
        self.role(Role::Soft)
    }

    pub fn hot(self) -> Self {
        self.role(Role::Hot)
    }

    pub fn struck(self, on: bool) -> Self {
        self.with(|w| w.struck = on)
    }

    pub fn hollow(self) -> Self {
        self.with(|w| w.hollow = true)
    }

    /// Cut short with dots at this many ems.
    pub fn cut(self, most: f32) -> Self {
        self.with(|w| w.most = Some((most, false)))
    }

    /// On to the next line at this many ems.
    pub fn wrap(self, most: f32) -> Self {
        self.with(|w| w.most = Some((most, true)))
    }

    pub fn does(self, hit: Hit) -> Self {
        Node::Does(hit, Box::new(self))
    }
}

/// A widget's colours, as drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colours {
    pub ink: u32,
    pub hot: u32,
    pub shade: u32,
    pub soft: f32,
}

impl Colours {
    pub fn of(t: &Tone) -> Self {
        Self { ink: packed(t.ink), hot: packed(t.hot), shade: packed(t.shade), soft: t.soft }
    }
}

pub struct Pen<'a> {
    pub g: &'a Gfx,
    kind: &'a Type,
    colours: Colours,
    side: Align,
    /// Everything in one colour, this strong: the shape of what's drawn, for
    /// its edge.
    only: Option<(u32, f32)>,
    /// From here to the screen.
    to: Matrix3x2,
    round: Option<ID2D1StrokeStyle>,
}

impl<'a> Pen<'a> {
    pub fn new(g: &'a Gfx, kind: &'a Type, colours: Colours, side: Align) -> Self {
        let p = D2D1_STROKE_STYLE_PROPERTIES1 { startCap: D2D1_CAP_STYLE_ROUND, endCap: D2D1_CAP_STYLE_ROUND, dashCap: D2D1_CAP_STYLE_ROUND, lineJoin: D2D1_LINE_JOIN_ROUND, miterLimit: 4.0, ..Default::default() };
        // SAFETY: a stroke style of the renderer's own factory.
        let round = unsafe { g.factory.CreateStrokeStyle(&p, None) }.ok().and_then(|s| s.cast().ok());
        Self { g, kind, colours, side, only: None, to: Matrix3x2::identity(), round }
    }

    /// The same, drawing everything in `rgb`.
    pub fn only(&self, rgb: u32, alpha: f32) -> Self {
        Self { g: self.g, kind: self.kind, colours: self.colours, side: self.side, only: Some((rgb, alpha)), to: self.to, round: self.round.clone() }
    }

    fn at(&self, m: Matrix3x2) -> Self {
        Self { g: self.g, kind: self.kind, colours: self.colours, side: self.side, only: self.only, to: then(m, self.to), round: self.round.clone() }
    }

    fn colour(&self, role: Role) -> (u32, f32) {
        let (rgb, a) = match role {
            Role::Ink => (self.colours.ink, 1.0),
            Role::Soft => (self.colours.ink, self.colours.soft),
            Role::Faint => (self.colours.ink, 0.28),
            Role::Hot => (self.colours.hot, 1.0),
        };
        self.only.map_or((rgb, a), |(rgb, k)| (rgb, a * k))
    }

    fn laid(&self, w: &Words) -> Option<Laid> {
        let size = w.size * EM;
        let weight = match w.weight {
            Weight::Text => self.kind.text,
            Weight::Strong => self.kind.strong,
            Weight::Display => self.kind.display,
        };
        let format = self.g.format(&self.kind.face, self.kind.fallback, weight, false, size, self.kind.spacing * size)?;
        let run = match w.most {
            None => Run::Free,
            Some((most, true)) => Run::Wrap(most * EM),
            Some((most, false)) => Run::Cut(most * EM),
        };
        let align = match self.side {
            Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
            Align::Centre => DWRITE_TEXT_ALIGNMENT_CENTER,
            Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
        };
        let text = if self.kind.caps { w.text.to_uppercase() } else { w.text.clone() };
        self.g.set(&text, &format, w.line * size, run, align)
    }

    /// How large a piece is, in units.
    pub fn size(&self, n: &Node) -> (f32, f32) {
        match n {
            Node::Words(w) => self.laid(w).map_or((0.0, 0.0), |l| (l.w, l.h)),
            Node::Row(gap, of) => {
                let s: Vec<_> = of.iter().map(|n| self.size(n)).collect();
                (s.iter().map(|s| s.0).sum::<f32>() + gap * EM * of.len().saturating_sub(1) as f32, s.iter().map(|s| s.1).fold(0.0, f32::max))
            }
            Node::Column(gap, side, of) => {
                let pen = self.sided(*side);
                let s: Vec<_> = of.iter().map(|n| pen.size(n)).collect();
                (s.iter().map(|s| s.0).fold(0.0, f32::max), s.iter().map(|s| s.1).sum::<f32>() + gap * EM * of.len().saturating_sub(1) as f32)
            }
            Node::Grid(g) => {
                let (w, h) = self.tracks(g);
                (w.iter().sum::<f32>() + g.gap.0 * EM * w.len().saturating_sub(1) as f32, h.iter().sum::<f32>() + g.gap.1 * EM * h.len().saturating_sub(1) as f32)
            }
            Node::Bar(w, _) => (w * EM, 0.125 * EM),
            Node::Drawing { w, h, .. } | Node::Space(w, h) => (w * EM, h * EM),
            Node::Does(_, n) => self.size(n),
        }
    }

    fn sided(&self, side: Option<Align>) -> Self {
        Self { side: side.unwrap_or(self.side), ..self.at(Matrix3x2::identity()) }
    }

    /// A grid's columns' widths and rows' heights.
    fn tracks(&self, g: &Grid) -> (Vec<f32>, Vec<f32>) {
        let n = g.columns.len().max(1);
        let pen = self.sided(Some(if g.centred { Align::Centre } else { Align::Left }));
        let mut w: Vec<f32> = g.columns.iter().map(|c| c.unwrap_or(0.0) * EM).collect();
        let mut h = vec![0.0f32; g.cells.len().div_ceil(n)];
        for (i, c) in g.cells.iter().enumerate() {
            let s = pen.size(c);
            if g.columns[i % n].is_none() {
                w[i % n] = w[i % n].max(s.0);
            }
            h[i / n] = h[i / n].max(s.1);
        }
        (w, h)
    }

    /// Draws a piece in a box `w` wide with its top left at (x, y), and says
    /// where the parts that do something are.
    pub fn draw(&self, n: &Node, (x, y): (f32, f32), w: f32, hits: &mut Vec<(Hit, [f32; 4])>) {
        let s = self.size(n);
        let x = x + match self.side {
            Align::Left => 0.0,
            Align::Centre => (w - s.0) / 2.0,
            Align::Right => w - s.0,
        };
        match n {
            Node::Words(t) => self.words(t, x, y),
            Node::Row(gap, of) => {
                let mut x = x;
                for n in of {
                    let c = self.size(n);
                    self.draw(n, (x, y + (s.1 - c.1) / 2.0), c.0, hits);
                    x += c.0 + gap * EM;
                }
            }
            Node::Column(gap, side, of) => {
                let pen = self.sided(*side);
                let mut y = y;
                for n in of {
                    pen.draw(n, (x, y), s.0, hits);
                    y += pen.size(n).1 + gap * EM;
                }
            }
            Node::Grid(g) => {
                let (ws, hs) = self.tracks(g);
                let pen = self.sided(Some(if g.centred { Align::Centre } else { Align::Left }));
                let mut cells = g.cells.iter();
                let mut y = y;
                for h in &hs {
                    let mut x = x;
                    for (w, c) in ws.iter().zip(cells.by_ref()) {
                        let up = pen.size(c).1;
                        pen.draw(c, (x, y + (h - up) / 2.0), *w, hits);
                        x += w + g.gap.0 * EM;
                    }
                    y += h + g.gap.1 * EM;
                }
            }
            Node::Bar(_, v) => {
                let r = s.1 / 2.0;
                self.at(Matrix3x2::translation(x, y)).block((0.0, 0.0, s.0, s.1), r, Role::Faint, 1.0);
                let full = s.0 * v.clamp(0.0, 1.0);
                if full > 0.0 {
                    self.at(Matrix3x2::translation(x, y)).block((0.0, 0.0, full.max(s.1), s.1), r, Role::Hot, 1.0);
                }
            }
            Node::Drawing { view, draw, .. } => {
                let k = (s.0 / view.0.max(1e-3)).min(s.1 / view.1.max(1e-3));
                draw(&self.at(place(k, k, 0.0, x + (s.0 - view.0 * k) / 2.0, y + (s.1 - view.1 * k) / 2.0)));
            }
            Node::Space(..) => {}
            Node::Does(hit, n) => {
                hits.push((*hit, [x, y, s.0, s.1]));
                self.draw(n, (x, y), s.0, hits);
            }
        }
    }

    fn words(&self, t: &Words, x: f32, y: f32) {
        let Some(l) = self.laid(t) else { return };
        let (rgb, a) = self.colour(t.role);
        self.g.transform(self.to);
        if t.hollow && self.only.is_none() {
            self.hollow(&l, t.size * EM, x, y, rgb);
            return;
        }
        self.g.say(&l, x, y, rgb, a);
        if t.struck {
            let mid = y + l.h * 0.54;
            self.g.line((x, mid), (x + l.w, mid), rgb, a, 0.06 * t.size * EM);
        }
    }

    /// Only the outline of the letters: the words a little fatter, with the
    /// words themselves taken out of them.
    fn hollow(&self, l: &Laid, size: f32, x: f32, y: f32, rgb: u32) {
        use windows::Win32::Graphics::Direct2D::Common::D2D1_COMPOSITE_MODE_DESTINATION_OUT;
        use windows::Win32::Graphics::Direct2D::D2D1_INTERPOLATION_MODE_LINEAR;
        let k = (self.to.M11 * self.to.M11 + self.to.M12 * self.to.M12).sqrt().max(1e-3);
        // Not thinner than a pixel on screen.
        let r = (0.018 * size).max(1.1 / (k * self.g.scale));
        let room = SLACK * size;
        let (w, h) = ((l.w + 2.0 * room) * k, (l.h + 2.0 * room) * k);
        let at = place(k, k, 0.0, room * k, room * k);
        let inside = self.g.offscreen(w, h, |g| {
            g.transform(at);
            g.say(l, 0.0, 0.0, rgb, 1.0);
        });
        let ring = self.g.offscreen(w, h, |g| {
            g.transform(at);
            for (dx, dy) in around(20) {
                g.say(l, dx * r, dy * r, rgb, 1.0);
            }
            g.transform(Matrix3x2::identity());
            if let Some(i) = &inside {
                // SAFETY: drawing between begin and end, a picture of the same renderer.
                unsafe { g.dc.DrawImage(i, None, None, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_DESTINATION_OUT) };
            }
        });
        self.g.transform(then(place(1.0 / k, 1.0 / k, 0.0, x - room, y - room), self.to));
        if let Some(b) = ring {
            self.g.picture(&b, rect(0.0, 0.0, w, h), 1.0);
        }
    }

    /// A round-cornered block (x, y, w, h).
    pub fn block(&self, (x, y, w, h): (f32, f32, f32, f32), radius: f32, role: Role, alpha: f32) {
        let (rgb, a) = self.colour(role);
        self.g.transform(self.to);
        self.g.fill_round(rect(x, y, w, h), radius, rgb, a * alpha);
    }

    pub fn dot(&self, x: f32, y: f32, r: f32, role: Role, alpha: f32) {
        self.block((x - r, y - r, 2.0 * r, 2.0 * r), r, role, alpha);
    }

    fn path(&self, points: &[(f32, f32)], closed: bool, filled: bool) -> Option<ID2D1PathGeometry1> {
        let (first, rest) = points.split_first()?;
        let rest: Vec<Vector2> = rest.iter().map(|&(x, y)| Vector2 { X: x, Y: y }).collect();
        let begin: D2D1_FIGURE_BEGIN = if filled { D2D1_FIGURE_BEGIN_FILLED } else { D2D1_FIGURE_BEGIN_HOLLOW };
        // SAFETY: a new path geometry, filled through its sink and closed.
        unsafe {
            let path = self.g.factory.CreatePathGeometry().ok()?;
            let sink = path.Open().ok()?;
            sink.BeginFigure(Vector2 { X: first.0, Y: first.1 }, begin);
            sink.AddLines(&rest);
            sink.EndFigure(if closed { D2D1_FIGURE_END_CLOSED } else { D2D1_FIGURE_END_OPEN });
            sink.Close().ok()?;
            Some(path)
        }
    }

    /// A line through `points`, its ends round.
    pub fn stroke(&self, points: &[(f32, f32)], closed: bool, width: f32, role: Role, alpha: f32) {
        let (rgb, a) = self.colour(role);
        self.g.transform(self.to);
        if let Some(p) = self.path(points, closed, false) {
            // SAFETY: drawing between begin and end.
            unsafe { self.g.dc.DrawGeometry(&p, self.g.brush(rgb, a * alpha), width, self.round.as_ref()) };
        }
    }

    pub fn fill(&self, points: &[(f32, f32)], role: Role, alpha: f32) {
        let (rgb, a) = self.colour(role);
        self.g.transform(self.to);
        if let Some(p) = self.path(points, true, true) {
            // SAFETY: drawing between begin and end.
            unsafe { self.g.dc.FillGeometry(&p, self.g.brush(rgb, a * alpha), None) };
        }
    }

    pub fn ring(&self, x: f32, y: f32, r: f32, width: f32, role: Role, alpha: f32) {
        self.stroke(&arc((x, y), (r, r), 0.0, 360.0), true, width, role, alpha);
    }

    /// A picture in a round-cornered square, or a quiet tile with a note
    /// where there's none.
    pub fn cover(&self, art: Option<&ID2D1Bitmap1>, side: f32, radius: f32) {
        let shape = round((0.0, 0.0, side, side), radius);
        match (art, self.only) {
            (Some(b), None) => {
                self.g.transform(self.to);
                if let Some(s) = self.g.polygon(&shape) {
                    self.g.push_shape(&s);
                    self.g.picture(b, rect(0.0, 0.0, side, side), 1.0);
                    self.g.pop_shape();
                }
            }
            _ => {
                self.fill(&shape, Role::Ink, if self.only.is_some() { 1.0 } else { 0.14 });
                let k = side / 80.0;
                let at = self.at(place(k, k, 0.0, 0.0, 0.0));
                at.dot(33.0, 53.0, 6.5, Role::Ink, 0.7);
                at.stroke(&[(38.0, 53.0), (38.0, 26.0), (52.0, 30.0)], false, 3.4, Role::Ink, 0.7);
            }
        }
    }

    /// Words inside a drawing, centred on (x, y), `size` of its units high.
    pub fn label(&self, text: &str, x: f32, y: f32, size: f32, role: Role) {
        let w = Words { text: text.into(), size: size / EM, line: 1.0, weight: Weight::Text, role, most: None, struck: false, hollow: false };
        if let Some(l) = self.laid(&w) {
            self.words(&w, x - l.w / 2.0, y - l.h / 2.0);
        }
    }

    pub fn kind(&self) -> &'a Type {
        self.kind
    }

    /// Where it draws: units to the screen.
    pub fn to(&self) -> Matrix3x2 {
        self.to
    }

    /// Where the pen draws from here: units to pixels.
    pub fn set_to(&mut self, m: Matrix3x2) {
        self.to = m;
    }
}

/// `n` directions, all the way round.
pub fn around(n: usize) -> impl Iterator<Item = (f32, f32)> {
    (0..n).map(move |i| (i as f32 / n as f32 * std::f32::consts::TAU).sin_cos())
}

/// Points along part of an ellipse, clockwise from `from` degrees (0 is up).
pub fn arc((x, y): (f32, f32), (rx, ry): (f32, f32), from: f32, sweep: f32) -> Vec<(f32, f32)> {
    let n = (sweep.abs() / 4.0).ceil().max(2.0) as usize;
    (0..=n)
        .map(|i| {
            let (s, c) = (from + sweep * i as f32 / n as f32).to_radians().sin_cos();
            (x + rx * s, y - ry * c)
        })
        .collect()
}

/// A round-cornered box's outline.
pub fn round((x, y, w, h): (f32, f32, f32, f32), r: f32) -> Vec<(f32, f32)> {
    let r = r.min(w.min(h) / 2.0).max(0.0);
    [((x + w - r, y + r), 0.0), ((x + w - r, y + h - r), 90.0), ((x + r, y + h - r), 180.0), ((x + r, y + r), 270.0)].into_iter().flat_map(|(c, a)| arc(c, (r, r), a, 90.0)).collect()
}
