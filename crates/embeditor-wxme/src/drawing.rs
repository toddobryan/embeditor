//! Images made with `2htdp/image`, which are saved as instructions for
//! drawing them. We turn those into SVG.
//!
//! This follows `mrlib/image-core.rkt`, whose comments describe the shapes.
//! Points and sizes are scaled here instead of with SVG transforms because
//! Racket scales some things (like the widths of lines) in its own way.

use std::collections::HashMap;
use std::fmt::Write;

use base64::prelude::*;

use crate::colors::COLORS;
use crate::datum::{Datum, Reader, Ref};
use crate::picture::{from_argb, recognize};

pub struct Drawing {
    pub svg: String,
    pub width: u32,
    pub height: u32,
}

/// Limits, since shared parts let a small file describe a vast drawing.
const MAX_SHAPES: usize = 500_000;
const MAX_SIDE: f64 = 20_000.0;

/// `None` if there's something in it we don't know how to draw.
pub fn draw(bytes: &[u8]) -> Option<Drawing> {
    let mut data = Reader::new(bytes, 0);
    let image = data.read().ok()?;
    let Datum::List(parts) = data.get(image) else {
        return None;
    };
    // Older images have no pinhole.
    let (shape, bounds, pinhole) = match parts[..] {
        [shape, bounds] => (shape, bounds, None),
        [shape, bounds, pinhole] => (shape, bounds, Some(pinhole)),
        _ => return None,
    };
    let mut art = Art {
        data: &data,
        body: String::new(),
        defs: String::new(),
        clips: 0,
        bitmaps: HashMap::new(),
    };
    let ("bb", [right, bottom, _]) = art.structure(bounds)? else {
        return None;
    };
    let (right, bottom) = (art.number(*right)?, art.number(*bottom)?);
    art.shapes(shape)?;
    if let Some(("point", [x, y])) = pinhole.and_then(|p| art.structure(p)) {
        art.pinhole(art.number(*x)?, art.number(*y)?, right, bottom)?;
    }
    let side = |n: f64| n.ceil().clamp(1.0, MAX_SIDE) as u32;
    let (width, height) = (side(right), side(bottom));
    let Art { body, mut defs, .. } = art;
    if !defs.is_empty() {
        defs = format!("<defs>\n{defs}</defs>\n");
    }
    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" \
         viewBox=\"0 0 {width} {height}\">\n{defs}{body}</svg>\n"
    );
    Some(Drawing { svg, width, height })
}

/// Rows of a matrix: x' = ax + cy + e, y' = bx + dy + f.
#[derive(Clone, Copy)]
struct Matrix([f64; 6]);

impl Matrix {
    fn translate(x: f64, y: f64) -> Self {
        Self([1.0, 0.0, 0.0, 1.0, x, y])
    }
    fn scale(x: f64, y: f64) -> Self {
        Self([x, 0.0, 0.0, y, 0.0, 0.0])
    }
    /// Counterclockwise on the screen, where y points down.
    fn rotate(degrees: f64) -> Self {
        let (sin, cos) = degrees.to_radians().sin_cos();
        Self([cos, -sin, sin, cos, 0.0, 0.0])
    }
    /// Do `self` first.
    fn then(self, next: Self) -> Self {
        let [a, b, c, d, e, f] = self.0;
        let (x, y) = next.apply(e, f);
        let n = next.0;
        Self([
            n[0] * a + n[2] * b,
            n[1] * a + n[3] * b,
            n[0] * c + n[2] * d,
            n[1] * c + n[3] * d,
            x,
            y,
        ])
    }
    fn apply(self, x: f64, y: f64) -> (f64, f64) {
        let [a, b, c, d, e, f] = self.0;
        (a * x + c * y + e, b * x + d * y + f)
    }
}

impl std::fmt::Display for Matrix {
    fn fmt(&self, out: &mut std::fmt::Formatter) -> std::fmt::Result {
        let [a, b, c, d, e, f] = self.0;
        // Scales need more digits than positions.
        write!(
            out,
            "matrix({a:.6} {b:.6} {c:.6} {d:.6} {} {})",
            Num(e),
            Num(f)
        )
    }
}

/// Writes a position without needless digits.
struct Num(f64);

impl std::fmt::Display for Num {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let n = (self.0 * 1000.0).round() / 1000.0;
        write!(f, "{}", if n == 0.0 { 0.0 } else { n }) // no "-0"
    }
}

/// Where a shape goes: scaled, then moved.
#[derive(Clone, Copy)]
struct Place {
    x: f64,
    y: f64,
    x_scale: f64,
    y_scale: f64,
}

impl Place {
    fn apply(self, (x, y): (f64, f64)) -> (f64, f64) {
        (self.x + self.x_scale * x, self.y + self.y_scale * y)
    }
    fn matrix(self) -> Matrix {
        Matrix::scale(self.x_scale, self.y_scale).then(Matrix::translate(self.x, self.y))
    }
}

enum Task {
    Draw(Ref, Place),
    EndGroup,
}

struct Art<'a> {
    data: &'a Reader<'a>,
    body: String,
    defs: String,
    clips: usize,
    /// Those already in `defs`, each with its size.
    bitmaps: HashMap<Ref, (usize, f64, f64)>,
}

/// A path's data, being built.
#[derive(Default)]
struct Path(String);

impl Path {
    fn add(&mut self, letter: char, points: &[(f64, f64)]) {
        self.0.push(letter);
        for (i, (x, y)) in points.iter().enumerate() {
            let gap = if i == 0 { "" } else { " " };
            write!(self.0, "{gap}{} {}", Num(*x), Num(*y)).expect("strings can be written to");
        }
    }
}

impl<'a> Art<'a> {
    fn number(&self, r: Ref) -> Option<f64> {
        match self.data.get(r) {
            Datum::Number(n) if n.is_finite() => Some(*n),
            _ => None,
        }
    }

    fn word(&self, r: Ref) -> Option<&'a str> {
        match self.data.get(r) {
            Datum::Symbol(s) | Datum::Text(s) => Some(s),
            _ => None,
        }
    }

    /// The name and fields of a Racket structure.
    fn structure(&self, r: Ref) -> Option<(&'a str, &'a [Ref])> {
        let Datum::Vector(items) = self.data.get(r) else {
            return None;
        };
        let (name, fields) = items.split_first()?;
        Some((self.word(*name)?.strip_prefix("struct:")?, fields))
    }

    fn shapes(&mut self, root: Ref) -> Option<()> {
        let start = Place {
            x: 0.0,
            y: 0.0,
            x_scale: 1.0,
            y_scale: 1.0,
        };
        let mut tasks = vec![Task::Draw(root, start)];
        let mut count = 0;
        while let Some(task) = tasks.pop() {
            let Task::Draw(shape, place) = task else {
                self.body.push_str("</g>\n");
                continue;
            };
            count += 1;
            if count > MAX_SHAPES {
                return None;
            }
            match self.structure(shape)? {
                // The last task added is the first done, and the bottom shape
                // must be drawn first.
                ("overlay", [top, bottom]) => {
                    tasks.push(Task::Draw(*top, place));
                    tasks.push(Task::Draw(*bottom, place));
                }
                ("translate", [dx, dy, inner]) => {
                    let (x, y) = place.apply((self.number(*dx)?, self.number(*dy)?));
                    tasks.push(Task::Draw(*inner, Place { x, y, ..place }));
                }
                ("scale", [x, y, inner]) => {
                    let x_scale = place.x_scale * self.number(*x)?;
                    let y_scale = place.y_scale * self.number(*y)?;
                    tasks.push(Task::Draw(
                        *inner,
                        Place {
                            x_scale,
                            y_scale,
                            ..place
                        },
                    ));
                }
                ("crop", [points, inner]) => {
                    self.clip(*points, place)?;
                    tasks.push(Task::EndGroup);
                    tasks.push(Task::Draw(*inner, place));
                }
                ("polygon", fields) => self.polygon(fields, place)?,
                ("line-segment", fields) => self.line(fields, place)?,
                ("curve-segment", fields) => self.curve(fields, place)?,
                ("ellipse", fields) => self.ellipse(fields, place)?,
                ("text", fields) => self.text(fields, place)?,
                ("bitmap", fields) => self.bitmap(fields, false, place)?,
                ("flip", [flipped, inner]) => {
                    let ("bitmap", fields) = self.structure(*inner)? else {
                        return None;
                    };
                    let flipped = self.word(*flipped)? != "#f";
                    self.bitmap(fields, flipped, place)?;
                }
                _ => return None,
            }
        }
        Some(())
    }

    fn point(&self, r: Ref) -> Option<(f64, f64)> {
        match self.structure(r)? {
            ("point", [x, y]) | ("pulled-point", [_, _, x, y, _, _]) => {
                Some((self.number(*x)?, self.number(*y)?))
            }
            _ => None,
        }
    }

    fn list(&self, r: Ref) -> Option<&'a [Ref]> {
        match self.data.get(r) {
            Datum::List(items) => Some(items),
            _ => None,
        }
    }

    fn clip(&mut self, points: Ref, place: Place) -> Option<()> {
        let mut path = Path::default();
        for (i, p) in self.list(points)?.iter().enumerate() {
            path.add(
                if i == 0 { 'M' } else { 'L' },
                &[place.apply(self.point(*p)?)],
            );
        }
        self.clips += 1;
        let (n, path) = (self.clips, path.0);
        writeln!(
            self.defs,
            "<clipPath id=\"c{n}\"><path d=\"{path}Z\"/></clipPath>"
        )
        .ok()?;
        writeln!(self.body, "<g clip-path=\"url(#c{n})\">").ok()
    }

    fn polygon(&mut self, fields: &[Ref], place: Place) -> Option<()> {
        let [points, mode, color] = fields else {
            return None;
        };
        // The curve's direction at a point, relative to the straight line to
        // its neighbor there, and how strongly it's pulled that way.
        struct Corner {
            at: (f64, f64),
            before: (f64, f64),
            after: (f64, f64),
        }
        let corners = self.list(*points)?.iter().map(|p| {
            let at = place.apply(self.point(*p)?);
            let none = (0.0, 0.0);
            let (before, after) = match self.structure(*p)? {
                ("pulled-point", [lpull, langle, _, _, rpull, rangle]) => (
                    (self.number(*lpull)?, self.number(*langle)?),
                    (self.number(*rpull)?, self.number(*rangle)?),
                ),
                _ => (none, none),
            };
            Some(Corner { at, before, after })
        });
        let corners = corners.collect::<Option<Vec<_>>>()?;
        let mut path = Path::default();
        path.add('M', &[corners.first()?.at]);
        for (i, from) in corners.iter().enumerate() {
            let to = &corners[(i + 1) % corners.len()];
            if from.after.0 == 0.0 && to.before.0 == 0.0 {
                if i + 1 < corners.len() {
                    path.add('L', &[to.at]);
                }
                continue;
            }
            let (x, y) = (to.at.0 - from.at.0, to.at.1 - from.at.1);
            let pulled = |(pull, angle): (f64, f64)| {
                let (sin, cos) = angle.to_radians().sin_cos();
                (pull * (x * cos - y * sin), pull * (x * sin + y * cos))
            };
            let (a, b) = (pulled(from.after), pulled(to.before));
            let a = (from.at.0 + a.0, from.at.1 + a.1);
            let b = (to.at.0 - b.0, to.at.1 - b.1);
            path.add('C', &[a, b, to.at]);
        }
        self.finish(path.0 + "Z", *mode, *color, place, true)
    }

    fn line(&mut self, fields: &[Ref], place: Place) -> Option<()> {
        let [start, end, color] = fields else {
            return None;
        };
        let mut path = Path::default();
        path.add('M', &[place.apply(self.point(*start)?)]);
        path.add('L', &[place.apply(self.point(*end)?)]);
        let line = self.stroke(*color, place)?;
        writeln!(self.body, "<path d=\"{}\" {line}/>", path.0).ok()
    }

    fn curve(&mut self, fields: &[Ref], place: Place) -> Option<()> {
        let (start, s_angle, s_pull, end, e_angle, e_pull, mode, color) = match fields {
            [a, b, c, d, e, f, mode, color] => (a, b, c, d, e, f, Some(*mode), color),
            [a, b, c, d, e, f, color] => (a, b, c, d, e, f, None, color), // older
            _ => return None,
        };
        let (sx, sy) = place.apply(self.point(*start)?);
        let (ex, ey) = place.apply(self.point(*end)?);
        let length = (ex - sx).hypot(ey - sy);
        let pull = |angle: &Ref, pull: &Ref| {
            let (sin, cos) = self.number(*angle)?.to_radians().sin_cos();
            let pull = self.number(*pull)? * length;
            Some((pull * cos, pull * sin))
        };
        let (s, e) = (pull(s_angle, s_pull)?, pull(e_angle, e_pull)?);
        let mut path = Path::default();
        path.add('M', &[(sx, sy)]);
        path.add('C', &[(sx + s.0, sy - s.1), (ex - e.0, ey + e.1), (ex, ey)]);
        match mode {
            Some(mode) => self.finish(path.0, mode, *color, place, false),
            None => {
                let line = self.stroke(*color, place)?;
                writeln!(self.body, "<path d=\"{}\" {line}/>", path.0).ok()
            }
        }
    }

    fn ellipse(&mut self, fields: &[Ref], place: Place) -> Option<()> {
        let (width, height, angle, mode, color, wedge) = match fields {
            [w, h, angle, mode, color] => (w, h, angle, mode, color, None), // older
            [w, h, angle, mode, color, wedge] => (w, h, angle, mode, color, self.number(*wedge)),
            _ => return None,
        };
        let (w, h) = (self.number(*width)?, self.number(*height)?);
        let turn = Matrix::rotate(self.number(*angle)?);
        // Racket scales a circle, or part of one, before it's rotated.
        let shape = if w == h {
            Matrix::scale(place.x_scale, place.y_scale)
                .then(turn)
                .then(Matrix::translate(place.x, place.y))
        } else {
            turn.then(place.matrix())
        };
        let mut path = Path::default();
        if w == 0.0 || h == 0.0 {
            // A line. In older images it's placed by its corner.
            path.add('M', &[shape.apply(0.0, 0.0)]);
            path.add('L', &[shape.apply(w, h)]);
        } else {
            // Curves for up to a quarter turn each.
            let sweep = wedge.unwrap_or(360.0).clamp(0.0, 360.0);
            let steps = (sweep / 90.0).ceil().max(1.0);
            let step = (sweep / steps).to_radians();
            let handle = 4.0 / 3.0 * (step / 4.0).tan();
            let at = |x: f64, y: f64| shape.apply(x * w / 2.0, -y * h / 2.0);
            if wedge.is_some() {
                path.add('M', &[at(0.0, 0.0)]);
                path.add('L', &[at(1.0, 0.0)]);
            } else {
                path.add('M', &[at(1.0, 0.0)]);
            }
            for i in 0..steps as usize {
                let (s0, c0) = (step * i as f64).sin_cos();
                let (s1, c1) = (step * (i + 1) as f64).sin_cos();
                path.add(
                    'C',
                    &[
                        at(c0 - handle * s0, s0 + handle * c0),
                        at(c1 + handle * s1, s1 - handle * c1),
                        at(c1, s1),
                    ],
                );
            }
        }
        self.finish(path.0 + "Z", *mode, *color, place, true)
    }

    /// Fill or outline a path. `mode` is `outline`, `solid`, or an opacity
    /// up to 255.
    fn finish(
        &mut self,
        path: String,
        mode: Ref,
        color: Ref,
        place: Place,
        align: bool,
    ) -> Option<()> {
        if self.word(mode) == Some("outline") {
            let line = self.stroke(color, place)?;
            // Without a pen, Racket puts these lines on whole pixels.
            let is_pen = matches!(self.structure(color), Some(("pen", _)));
            let shift = if align && !is_pen {
                " transform=\"translate(.5 .5)\""
            } else {
                ""
            };
            return writeln!(self.body, "<path d=\"{path}\" {line}{shift}/>").ok();
        }
        let opacity = match self.word(mode) {
            Some("solid") => 1.0,
            _ => self.number(mode)? / 255.0,
        };
        let fill = self.paint("fill", color, opacity)?;
        writeln!(self.body, "<path d=\"{path}\" {fill}/>").ok()
    }

    /// Attributes for a color, which is a name or a structure.
    fn paint(&self, attribute: &str, color: Ref, opacity: f64) -> Option<String> {
        let ([r, g, b], alpha) = match self.data.get(color) {
            Datum::Text(name) | Datum::Symbol(name) => named_color(name),
            _ => {
                let ("color", fields) = self.structure(color)? else {
                    return None;
                };
                let part = |i: usize| self.number(*fields.get(i)?);
                let byte = |i| Some(part(i)?.clamp(0.0, 255.0) as u8);
                let alpha = if fields.len() > 3 {
                    part(3)? / 255.0
                } else {
                    1.0
                };
                ([byte(0)?, byte(1)?, byte(2)?], alpha)
            }
        };
        let mut out = format!("{attribute}=\"#{r:02x}{g:02x}{b:02x}\"");
        let opacity = (alpha * opacity).clamp(0.0, 1.0);
        if opacity < 1.0 {
            write!(out, " {attribute}-opacity=\"{}\"", Num(opacity)).ok()?;
        }
        Some(out)
    }

    /// Attributes for a line, given a pen or just a color.
    fn stroke(&self, pen: Ref, place: Place) -> Option<String> {
        let Some(("pen", [color, width, style, cap, join])) = self.structure(pen) else {
            let color = self.paint("stroke", pen, 1.0)?;
            return Some(format!("fill=\"none\" {color} stroke-linecap=\"round\""));
        };
        let scale = (place.x_scale + place.y_scale) / 2.0;
        let width = self.number(*width)? * scale;
        // A width of 0 means the thinnest line.
        let shown = if width == 0.0 { 1.0 } else { width };
        let color = self.paint("stroke", *color, 1.0)?;
        let mut out = format!("fill=\"none\" {color} stroke-width=\"{}\"", Num(shown));
        // Racket's own patterns, which are looser for thin lines.
        let thin = width <= 1.0;
        let dashes: &[f64] = match (self.word(*style)?, thin) {
            ("long-dash", true) => &[4.0, 4.0],
            ("long-dash", false) => &[4.0, 2.0],
            ("short-dash", true) => &[2.0, 4.0],
            ("short-dash", false) => &[2.0, 2.0],
            ("dot", true) => &[1.0, 4.0],
            ("dot", false) => &[1.0, 2.0],
            ("dot-dash", true) => &[1.0, 4.0, 4.0, 4.0],
            ("dot-dash", false) => &[1.0, 2.0, 4.0, 2.0],
            _ => &[],
        };
        if !dashes.is_empty() {
            let unit = if thin { 1.0 } else { width };
            let dashes = dashes.iter().map(|n| Num(n * unit).to_string());
            let dashes = dashes.collect::<Vec<_>>().join(" ");
            write!(out, " stroke-dasharray=\"{dashes}\"").ok()?;
        }
        let cap = match self.word(*cap)? {
            "projecting" => "square",
            "butt" => "butt",
            _ => "round",
        };
        let join = match self.word(*join)? {
            "bevel" => "bevel",
            "miter" => "miter",
            _ => "round",
        };
        write!(out, " stroke-linecap=\"{cap}\" stroke-linejoin=\"{join}\"").ok()?;
        Some(out)
    }

    fn text(&mut self, fields: &[Ref], place: Place) -> Option<()> {
        let [
            string,
            angle,
            y_scale,
            color,
            size,
            face,
            family,
            style,
            weight,
            underline,
        ] = fields
        else {
            return None;
        };
        let Datum::Text(string) = self.data.get(*string) else {
            return None;
        };
        // Racket makes a font of the wider or narrower size, and then
        // stretches it.
        let size = (self.number(*size)? * place.x_scale)
            .round()
            .clamp(1.0, 255.0);
        let stretch = self.number(*y_scale)? * place.y_scale / place.x_scale;
        let matrix = Matrix::rotate(self.number(*angle)?)
            .then(Matrix::scale(1.0, stretch))
            .then(Matrix::translate(place.x, place.y));
        // The place is the middle of the text, whose height we can't know
        // without Racket's fonts. These distances from there down to the
        // baseline, relative to the size, are right on Linux.
        let (family, drop) = match self.word(*family)? {
            "decorative" | "script" => ("cursive", 0.375),
            "roman" => ("serif", 0.375),
            "modern" => ("monospace", 0.35),
            "swiss" => ("sans-serif", 0.225),
            _ => ("sans-serif", 0.375),
        };
        let drop = Num(drop * size);
        let mut attributes = match self.data.get(*face) {
            Datum::Text(face) => format!("font-family=\"'{}', {family}\"", escape(face)),
            _ => format!("font-family=\"{family}\""),
        };
        if let style @ ("italic" | "slant") = self.word(*style)? {
            let style = if style == "slant" { "oblique" } else { style };
            write!(attributes, " font-style=\"{style}\"").ok()?;
        }
        match self.word(*weight) {
            Some("bold") => attributes.push_str(" font-weight=\"700\""),
            Some("light") => attributes.push_str(" font-weight=\"300\""),
            _ => {}
        }
        if self.word(*underline)? != "#f" {
            attributes.push_str(" text-decoration=\"underline\" text-decoration-skip-ink=\"none\"");
        }
        let fill = self.paint("fill", *color, 1.0)?;
        writeln!(
            self.body,
            "<text transform=\"{matrix}\" y=\"{drop}\" text-anchor=\"middle\" \
             font-size=\"{size}\" {attributes} {fill} xml:space=\"preserve\">{}</text>",
            escape(string)
        )
        .ok()
    }

    fn bitmap(&mut self, fields: &[Ref], flipped: bool, place: Place) -> Option<()> {
        let (raw, angle, x, y) = match fields {
            [raw, angle, x, y, _] => (raw, angle, x, y),
            // Older images have a mask, which isn't needed.
            [raw, _, angle, x, y, _] | [raw, _, angle, x, y, _, _] => (raw, angle, x, y),
            _ => return None,
        };
        let (id, w, h) = match self.bitmaps.get(raw) {
            Some(known) => *known,
            None => self.define_bitmap(*raw)?,
        };
        let angle = self.number(*angle)?;
        // Racket turns those it flips the other way.
        let turn = Matrix::rotate(if flipped { -angle } else { angle });
        let x = self.number(*x)? * place.x_scale;
        let y = self.number(*y)? * place.y_scale;
        let scale = Matrix::scale(x, y);
        let center = Matrix::translate(-w / 2.0, -h / 2.0);
        let matrix = match flipped {
            false => center.then(scale).then(turn),
            true => {
                // The order depends on the size, because Racket does the
                // faster one.
                let flip = Matrix::scale(1.0, -1.0);
                if x * y <= 1.0 {
                    center.then(turn).then(flip).then(scale)
                } else {
                    center.then(scale).then(turn).then(flip)
                }
            }
        };
        let matrix = matrix.then(Matrix::translate(place.x, place.y));
        writeln!(self.body, "<use href=\"#b{id}\" transform=\"{matrix}\"/>").ok()
    }

    fn define_bitmap(&mut self, raw: Ref) -> Option<(usize, f64, f64)> {
        let Datum::Vector(items) = self.data.get(raw) else {
            return None;
        };
        let Datum::Bytes(bytes) = self.data.get(*items.first()?) else {
            return None;
        };
        let made;
        let (png, density): (&[u8], f64) = match items[..] {
            [_, density] => (bytes, self.number(density)?),
            // Older images have bare pixels.
            [_, w, h] => {
                made = from_argb(bytes, self.number(w)? as u32, self.number(h)? as u32)?;
                (&made, 1.0)
            }
            _ => return None,
        };
        let picture = recognize(png)?;
        let w = picture.width as f64 / density;
        let h = picture.height as f64 / density;
        let id = self.bitmaps.len() + 1;
        writeln!(
            self.defs,
            "<image id=\"b{id}\" width=\"{}\" height=\"{}\" href=\"data:{};base64,{}\"/>",
            Num(w),
            Num(h),
            picture.mime,
            BASE64_STANDARD.encode(png)
        )
        .ok()?;
        self.bitmaps.insert(raw, (id, w, h));
        Some((id, w, h))
    }

    /// Cross hairs marking the point where the image is held.
    fn pinhole(&mut self, x: f64, y: f64, w: f64, h: f64) -> Option<()> {
        for (color, shift) in [("#fff", 0.5), ("#000", -0.5)] {
            let mut path = Path::default();
            path.add('M', &[(x + shift, 0.5)]);
            path.add('L', &[(x + shift, h - 0.5)]);
            path.add('M', &[(0.5, y + shift)]);
            path.add('L', &[(w - 0.5, y + shift)]);
            let path = path.0;
            writeln!(
                self.body,
                "<path d=\"{path}\" stroke=\"{color}\" opacity=\".5\"/>"
            )
            .ok()?;
        }
        Some(())
    }
}

/// Unknown names are black, as in Racket.
fn named_color(name: &str) -> ([u8; 3], f64) {
    let name = name.replace(' ', "").to_lowercase().replace("grey", "gray");
    if name == "transparent" {
        return ([255; 3], 0.0);
    }
    let found = COLORS.binary_search_by_key(&&*name, |(name, _)| name);
    (found.map_or([0; 3], |i| COLORS[i].1), 1.0)
}

fn escape(s: &str) -> String {
    // Control characters aren't allowed in XML at all.
    let s = s.replace(|c: char| c.is_control(), " ");
    embeditor_core::html::escape(&s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(shape: &str) -> Option<String> {
        let drawing = draw(format!("({shape} #(struct:bb 10 19.5 19.5) #f)").as_bytes())?;
        assert_eq!((drawing.width, drawing.height), (10, 20));
        Some(drawing.svg)
    }

    #[test]
    fn the_color_table_is_sorted() {
        assert!(COLORS.is_sorted_by_key(|(name, _)| name));
        assert_eq!(named_color("Dark Slate Grey"), named_color("darkslategray"));
        assert_eq!(named_color("green"), ([0, 255, 0], 1.0));
    }

    #[test]
    fn scaling_and_moving() {
        let points = "(#(struct:point 0 0) #(struct:point 1 0) #(struct:point 1 1))";
        let svg = body(&format!(
            "#(struct:translate 5 6 #(struct:scale 2 3 #(struct:translate 1 1 \
             #(struct:polygon {points} solid #(struct:color 1 2 255)))))"
        ));
        assert!(
            svg.unwrap()
                .contains("d=\"M7 9L9 9L9 12Z\" fill=\"#0102ff\"")
        );
    }

    #[test]
    fn unknown_shapes_are_refused() {
        assert!(body("#(struct:blob 1)").is_none());
        assert!(body("#(struct:ellipse 1 2)").is_none());
        assert!(draw(b"#()").is_none());
    }

    #[test]
    fn a_small_file_cannot_describe_a_vast_drawing() {
        let mut shape = "#0=#(struct:ellipse 1 1 0 solid \"red\" #f)".to_owned();
        for n in 1..64 {
            shape = format!("#{n}=#(struct:overlay {shape} #{}#)", n - 1);
        }
        assert!(body(&shape).is_none());
    }
}
