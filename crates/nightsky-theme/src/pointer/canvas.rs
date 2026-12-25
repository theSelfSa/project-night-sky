//! A small painter for pointers. Designs are drawn on a 32 by 32 grid and come
//! out sharp at every size because each is painted fresh, never scaled: exact
//! coverage for the edges, and a rim measured in whole pixels.

use std::f32::consts::TAU;

/// Points, in pixels, each outline closed.
pub type Shape = Vec<Vec<(f32, f32)>>;

#[derive(Clone, Copy)]
struct Affine {
    a: f32,
    b: f32,
    c: f32,
    d: f32,
    e: f32,
    f: f32,
}

impl Affine {
    fn at(&self, (x, y): (f32, f32)) -> (f32, f32) {
        (self.a * x + self.c * y + self.e, self.b * x + self.d * y + self.f)
    }

    fn then(&self, o: &Affine) -> Affine {
        Affine {
            a: self.a * o.a + self.c * o.b,
            b: self.b * o.a + self.d * o.b,
            c: self.a * o.c + self.c * o.d,
            d: self.b * o.c + self.d * o.d,
            e: self.a * o.e + self.c * o.f + self.e,
            f: self.b * o.e + self.d * o.f + self.f,
        }
    }

    /// Straight lines stay along the pixel grid, turned a quarter or not.
    fn square(&self) -> bool {
        (self.b.abs() < 1e-5 && self.c.abs() < 1e-5) || (self.a.abs() < 1e-5 && self.d.abs() < 1e-5)
    }
}

pub struct Canvas {
    pub size: usize,
    /// Premultiplied red, green, blue and alpha.
    px: Vec<[f32; 4]>,
    tf: Affine,
    saved: Vec<Affine>,
}

fn rgb(colour: u32) -> [f32; 3] {
    [((colour >> 16) & 255) as f32 / 255.0, ((colour >> 8) & 255) as f32 / 255.0, (colour & 255) as f32 / 255.0]
}

impl Canvas {
    pub fn new(size: usize) -> Self {
        let scale = size as f32 / 32.0;
        Self { size, px: vec![[0.0; 4]; size * size], tf: Affine { a: scale, b: 0.0, c: 0.0, d: scale, e: 0.0, f: 0.0 }, saved: Vec::new() }
    }

    /// Pixels to a grid unit.
    pub fn scale(&self) -> f32 {
        self.size as f32 / 32.0
    }

    pub fn save(&mut self) {
        self.saved.push(self.tf);
    }

    pub fn restore(&mut self) {
        self.tf = self.saved.pop().unwrap_or(self.tf);
    }

    /// Back to the plain grid.
    pub fn reset(&mut self) {
        let scale = self.scale();
        self.tf = Affine { a: scale, b: 0.0, c: 0.0, d: scale, e: 0.0, f: 0.0 };
        self.saved.clear();
    }

    pub fn translate(&mut self, x: f32, y: f32) {
        self.tf = self.tf.then(&Affine { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: x, f: y });
    }

    pub fn zoom(&mut self, by: f32) {
        self.tf = self.tf.then(&Affine { a: by, b: 0.0, c: 0.0, d: by, e: 0.0, f: 0.0 });
    }

    /// Turns everything after it about `(x, y)`, clockwise.
    pub fn rotate(&mut self, degrees: f32, x: f32, y: f32) {
        let (s, c) = degrees.to_radians().sin_cos();
        self.translate(x, y);
        self.tf = self.tf.then(&Affine { a: c, b: s, c: -s, d: c, e: 0.0, f: 0.0 });
        self.translate(-x, -y);
    }

    /// `(x, y)` in pixels, sitting on the pixel grid when no turn is in force.
    fn place(&self, p: (f32, f32), whole: bool) -> (f32, f32) {
        let q = self.tf.at(p);
        if whole && self.tf.square() { (q.0.round(), q.1.round()) } else { q }
    }

    /// An outline from path text: `M L H V C Q Z`, capitals absolute and small
    /// letters relative. Whole numbers land on whole pixels at every size,
    /// which is what keeps straight edges from going soft.
    pub fn path(&self, d: &str) -> Shape {
        let mut shape = Shape::new();
        let mut points: Vec<(f32, f32)> = Vec::new();
        let mut at = (0.0f32, 0.0f32);
        let mut start = at;
        let mut numbers = Vec::new();
        let mut command = ' ';
        let flush = |command: char, n: &[f32], at: &mut (f32, f32), start: &mut (f32, f32), points: &mut Vec<(f32, f32)>, shape: &mut Shape, this: &Canvas| {
            let rel = command.is_ascii_lowercase();
            let base = if rel { *at } else { (0.0, 0.0) };
            let take = |x: f32, y: f32| (x + base.0, y + base.1);
            let on = |p: (f32, f32)| this.place(p, p.0.fract() == 0.0 && p.1.fract() == 0.0);
            match command.to_ascii_uppercase() {
                'M' => {
                    for (i, pair) in n.chunks_exact(2).enumerate() {
                        let p = (pair[0] + if rel { at.0 } else { 0.0 }, pair[1] + if rel { at.1 } else { 0.0 });
                        if i == 0 {
                            if points.len() > 1 {
                                shape.push(std::mem::take(points));
                            }
                            points.clear();
                            *start = p;
                        }
                        points.push(on(p));
                        *at = p;
                    }
                }
                'L' => {
                    for pair in n.chunks_exact(2) {
                        let p = (pair[0] + if rel { at.0 } else { 0.0 }, pair[1] + if rel { at.1 } else { 0.0 });
                        points.push(on(p));
                        *at = p;
                    }
                }
                'H' => {
                    for x in n {
                        let p = (x + if rel { at.0 } else { 0.0 }, at.1);
                        points.push(on(p));
                        *at = p;
                    }
                }
                'V' => {
                    for y in n {
                        let p = (at.0, y + if rel { at.1 } else { 0.0 });
                        points.push(on(p));
                        *at = p;
                    }
                }
                'Q' => {
                    for q in n.chunks_exact(4) {
                        let (c, p) = (take(q[0], q[1]), take(q[2], q[3]));
                        let from = *at;
                        for step in 1..=10 {
                            let t = step as f32 / 10.0;
                            let u = 1.0 - t;
                            let x = u * u * from.0 + 2.0 * u * t * c.0 + t * t * p.0;
                            let y = u * u * from.1 + 2.0 * u * t * c.1 + t * t * p.1;
                            points.push(this.place((x, y), false));
                        }
                        *at = p;
                    }
                }
                'C' => {
                    for q in n.chunks_exact(6) {
                        let (c1, c2, p) = (take(q[0], q[1]), take(q[2], q[3]), take(q[4], q[5]));
                        let from = *at;
                        for step in 1..=12 {
                            let t = step as f32 / 12.0;
                            let u = 1.0 - t;
                            let x = u * u * u * from.0 + 3.0 * u * u * t * c1.0 + 3.0 * u * t * t * c2.0 + t * t * t * p.0;
                            let y = u * u * u * from.1 + 3.0 * u * u * t * c1.1 + 3.0 * u * t * t * c2.1 + t * t * t * p.1;
                            points.push(this.place((x, y), false));
                        }
                        *at = p;
                    }
                }
                'Z' => {
                    // Back to the start, so that a line along it closes too.
                    if let Some(first) = points.first().copied() {
                        points.push(first);
                    }
                    if points.len() > 1 {
                        shape.push(std::mem::take(points));
                    }
                    points.clear();
                    *at = *start;
                }
                _ => {}
            }
        };
        let mut word = String::new();
        let cut = |word: &mut String, numbers: &mut Vec<f32>| {
            if !word.is_empty() {
                numbers.push(word.parse().unwrap_or(0.0));
                word.clear();
            }
        };
        for ch in d.chars() {
            match ch {
                'M' | 'm' | 'L' | 'l' | 'H' | 'h' | 'V' | 'v' | 'C' | 'c' | 'Q' | 'q' | 'Z' | 'z' => {
                    cut(&mut word, &mut numbers);
                    flush(command, &numbers, &mut at, &mut start, &mut points, &mut shape, self);
                    numbers.clear();
                    command = ch;
                }
                ' ' | ',' | '\n' => cut(&mut word, &mut numbers),
                '-' => {
                    cut(&mut word, &mut numbers);
                    word.push(ch);
                }
                _ => word.push(ch),
            }
        }
        cut(&mut word, &mut numbers);
        flush(command, &numbers, &mut at, &mut start, &mut points, &mut shape, self);
        if points.len() > 1 {
            shape.push(points);
        }
        shape
    }

    /// A band round a centre, from `from` to `to` degrees (clockwise from the
    /// top), `inner` to `outer` thick at each end.
    pub fn arc(&self, c: (f32, f32), radius: f32, from: f32, to: f32, thick_from: f32, thick_to: f32) -> Shape {
        let steps = (((to - from).abs() / 4.0).ceil() as usize).max(4);
        let at = |t: f32, r: f32| {
            let a = (from + (to - from) * t - 90.0).to_radians();
            self.tf.at((c.0 + r * a.cos(), c.1 + r * a.sin()))
        };
        let mut outline = Vec::with_capacity(steps * 2 + 2);
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            outline.push(at(t, radius + (thick_from + (thick_to - thick_from) * t) / 2.0));
        }
        for i in (0..=steps).rev() {
            let t = i as f32 / steps as f32;
            outline.push(at(t, radius - (thick_from + (thick_to - thick_from) * t) / 2.0));
        }
        vec![outline]
    }

    pub fn disc(&self, c: (f32, f32), r: f32) -> Shape {
        let n = ((r * self.scale()).ceil() as usize * 6).max(16);
        vec![(0..n).map(|i| self.tf.at({
            let a = i as f32 / n as f32 * TAU;
            (c.0 + r * a.cos(), c.1 + r * a.sin())
        })).collect()]
    }

    /// A line `width` units wide along `d`, with round joins and ends.
    pub fn stroke(&self, d: &str, width: f32) -> Shape {
        let half = width * self.tf.a.hypot(self.tf.b) / 2.0;
        let mut out = Shape::new();
        for line in self.path(d) {
            for pair in line.windows(2) {
                let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
                let (dx, dy) = (x1 - x0, y1 - y0);
                let len = dx.hypot(dy);
                if len < 1e-4 {
                    continue;
                }
                let (nx, ny) = (-dy / len * half, dx / len * half);
                out.push(vec![(x0 + nx, y0 + ny), (x1 + nx, y1 + ny), (x1 - nx, y1 - ny), (x0 - nx, y0 - ny)]);
            }
            for &(x, y) in &line {
                let n = 16;
                out.push((0..n).map(|i| {
                    let a = i as f32 / n as f32 * TAU;
                    (x + half * a.cos(), y + half * a.sin())
                }).collect());
            }
        }
        out
    }

    /// How much of each pixel `shape` covers.
    fn coverage(&self, shape: &Shape) -> Vec<f32> {
        let (w, h) = (self.size, self.size);
        let stride = w + 2;
        let mut out = vec![0.0f32; w * h];
        let mut acc = vec![0.0f32; stride * h];
        for outline in shape {
            // Each outline is counted alone, so that parts can overlap freely,
            // and only where it is: a line is many small ones.
            for i in 0..outline.len() {
                edge(&mut acc, stride, w, h, outline[i], outline[(i + 1) % outline.len()]);
            }
            let within = |v: f32, most: usize| (v.max(0.0) as usize).min(most);
            let (mut left, mut top, mut right, mut bottom) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for &(x, y) in outline {
                (left, top, right, bottom) = (left.min(x), top.min(y), right.max(x), bottom.max(y));
            }
            for y in within(top - 1.0, h)..within(bottom + 2.0, h) {
                let mut sum = 0.0;
                for x in within(left - 1.0, w)..within(right + 2.0, w) {
                    sum += std::mem::take(&mut acc[y * stride + x]);
                    let cover = &mut out[y * w + x];
                    *cover = 1.0 - (1.0 - *cover) * (1.0 - sum.abs().min(1.0));
                }
                // What an edge leaves past the last pixel of its row.
                acc[y * stride + w..(y + 1) * stride].fill(0.0);
            }
        }
        out
    }

    pub fn fill(&mut self, shape: &Shape, colour: u32) {
        self.fill_alpha(shape, colour, 1.0);
    }

    pub fn fill_alpha(&mut self, shape: &Shape, colour: u32, alpha: f32) {
        let cover = self.coverage(shape);
        let [r, g, b] = rgb(colour);
        for (px, c) in self.px.iter_mut().zip(cover) {
            let a = c * alpha;
            if a > 0.0 {
                px[0] = px[0] * (1.0 - a) + r * a;
                px[1] = px[1] * (1.0 - a) + g * a;
                px[2] = px[2] * (1.0 - a) + b * a;
                px[3] = px[3] * (1.0 - a) + a;
            }
        }
    }

    /// `shape` with a hole of `hole` cut in what's been painted so far.
    pub fn erase(&mut self, shape: &Shape) {
        let cover = self.coverage(shape);
        for (px, c) in self.px.iter_mut().zip(cover) {
            for v in px.iter_mut() {
                *v *= 1.0 - c;
            }
        }
    }

    /// Everything painted so far grown by `pixels` whole pixels, in `colour`,
    /// behind it. A rim stays one crisp pixel at small sizes and in proportion
    /// at large ones.
    pub fn rim(&mut self, pixels: usize, colour: u32) {
        let (n, r) = (self.size, pixels as isize);
        let [cr, cg, cb] = rgb(colour);
        let alpha: Vec<f32> = self.px.iter().map(|p| p[3]).collect();
        let reach = pixels as f32 + 0.5;
        let mut spots: Vec<(isize, isize, f32)> = Vec::new();
        for dy in -r - 1..=r + 1 {
            for dx in -r - 1..=r + 1 {
                let w = (reach - ((dx * dx + dy * dy) as f32).sqrt() + 0.5).clamp(0.0, 1.0);
                if w > 0.0 {
                    spots.push((dx, dy, w));
                }
            }
        }
        // The strongest first: once one gives as much as the next could, that's it.
        spots.sort_by(|a, b| b.2.total_cmp(&a.2));
        // How many pixels are painted above and left of each, so that one with
        // nothing near it is passed over.
        let side = n + 1;
        let mut painted = vec![0u32; side * side];
        for y in 0..n {
            for x in 0..n {
                painted[(y + 1) * side + x + 1] = painted[y * side + x + 1] + painted[(y + 1) * side + x] - painted[y * side + x] + u32::from(alpha[y * n + x] > 0.0);
            }
        }
        let reached = |x: usize, y: usize| {
            let (l, t, r, b) = (x.saturating_sub(pixels + 1), y.saturating_sub(pixels + 1), (x + pixels + 2).min(n), (y + pixels + 2).min(n));
            painted[b * side + r] + painted[t * side + l] > painted[t * side + r] + painted[b * side + l]
        };
        for y in 0..n as isize {
            for x in 0..n as isize {
                if alpha[y as usize * n + x as usize] >= 1.0 || !reached(x as usize, y as usize) {
                    continue;
                }
                let mut grown = 0.0f32;
                for &(dx, dy, w) in &spots {
                    if grown >= w {
                        break;
                    }
                    let (qx, qy) = (x + dx, y + dy);
                    if qx >= 0 && qy >= 0 && qx < n as isize && qy < n as isize {
                        grown = grown.max(alpha[qy as usize * n + qx as usize] * w);
                    }
                }
                let px = &mut self.px[y as usize * n + x as usize];
                let under = grown * (1.0 - px[3]);
                px[0] += cr * under;
                px[1] += cg * under;
                px[2] += cb * under;
                px[3] += under;
            }
        }
    }

    /// A soft shadow behind everything painted so far.
    pub fn shadow(&mut self, dx: f32, dy: f32, soft: f32, strength: f32) {
        let n = self.size;
        let (ox, oy) = ((dx * self.scale()).round() as isize, (dy * self.scale()).round() as isize);
        let mut a = vec![0.0f32; n * n];
        for y in 0..n as isize {
            for x in 0..n as isize {
                let (qx, qy) = (x - ox, y - oy);
                if qx >= 0 && qy >= 0 && qx < n as isize && qy < n as isize {
                    a[y as usize * n + x as usize] = self.px[qy as usize * n + qx as usize][3];
                }
            }
        }
        let radius = ((soft * self.scale()).round() as usize).max(1);
        for _ in 0..2 {
            a = blur(&a, n, radius);
        }
        for (px, s) in self.px.iter_mut().zip(a) {
            let under = s * strength * (1.0 - px[3]);
            px[3] += under;
        }
    }

    /// Straight red, green, blue and alpha, top row first.
    pub fn pixels(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.px.len() * 4);
        for p in &self.px {
            let a = p[3].clamp(0.0, 1.0);
            let un = |v: f32| if a > 0.0 { (v / a * 255.0 + 0.5).clamp(0.0, 255.0) as u8 } else { 0 };
            out.extend([un(p[0]), un(p[1]), un(p[2]), (a * 255.0 + 0.5) as u8]);
        }
        out
    }
}

fn blur(a: &[f32], n: usize, r: usize) -> Vec<f32> {
    let pass = |a: &[f32], flip: bool| {
        let mut out = vec![0.0f32; n * n];
        let at = |i: usize, j: usize| if flip { j * n + i } else { i * n + j };
        let mut upto = vec![0.0f64; n + 1];
        for i in 0..n {
            for k in 0..n {
                upto[k + 1] = upto[k] + f64::from(a[at(i, k)]);
            }
            for j in 0..n {
                let sum = upto[(j + r + 1).min(n)] - upto[j.saturating_sub(r)];
                out[at(i, j)] = (sum / (2 * r + 1) as f64) as f32;
            }
        }
        out
    };
    pass(&pass(a, false), true)
}

/// Adds one edge to the signed-area sums of the rows it crosses.
fn edge(acc: &mut [f32], stride: usize, w: usize, h: usize, a: (f32, f32), b: (f32, f32)) {
    if a.1 == b.1 {
        return;
    }
    let (dir, p0, p1) = if a.1 < b.1 { (1.0, a, b) } else { (-1.0, b, a) };
    let dxdy = (p1.0 - p0.0) / (p1.1 - p0.1);
    let mut x = p0.0;
    if p0.1 < 0.0 {
        x -= p0.1 * dxdy;
    }
    let first = p0.1.max(0.0) as usize;
    let last = (p1.1.ceil().max(0.0) as usize).min(h);
    let right = w as f32;
    for y in first..last {
        let row = y * stride;
        let dy = (y as f32 + 1.0).min(p1.1) - (y as f32).max(p0.1);
        let xnext = x + dxdy * dy;
        let d = dy * dir;
        let (x0, x1) = if x < xnext { (x, xnext) } else { (xnext, x) };
        let (x0, x1) = (x0.clamp(0.0, right), x1.clamp(0.0, right));
        let x0floor = x0.floor();
        let x0i = x0floor as usize;
        let x1ceil = x1.ceil();
        let x1i = x1ceil as usize;
        if x1i <= x0i + 1 {
            let xmf = 0.5 * (x0 + x1) - x0floor;
            acc[row + x0i] += d - d * xmf;
            acc[row + x0i + 1] += d * xmf;
        } else {
            let s = 1.0 / (x1 - x0);
            let x0f = x0 - x0floor;
            let a0 = 0.5 * s * (1.0 - x0f) * (1.0 - x0f);
            let x1f = x1 - x1ceil + 1.0;
            let am = 0.5 * s * x1f * x1f;
            acc[row + x0i] += d * a0;
            if x1i == x0i + 2 {
                acc[row + x0i + 1] += d * (1.0 - a0 - am);
            } else {
                let a1 = s * (1.5 - x0f);
                acc[row + x0i + 1] += d * (a1 - a0);
                for xi in x0i + 2..x1i - 1 {
                    acc[row + xi] += d * s;
                }
                let a2 = a1 + (x1i - x0i - 3) as f32 * s;
                acc[row + x1i - 1] += d * (1.0 - a2 - am);
            }
            acc[row + x1i] += d * am;
        }
        x = xnext;
    }
}
