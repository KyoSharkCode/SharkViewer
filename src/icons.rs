//! Stroke icons, drawn from SVG paths on a 24 × 24 grid, as SharkCut's
//! `Icono.qml` does: the paths are the ones of its `Trazos.qml`, so the same
//! icon looks the same in both applications.

use eframe::egui::{pos2, vec2, Color32, Painter, Pos2, Rect, Shape, Stroke};

/// The path of an icon by its name in `Trazos.qml`.
fn path(name: &str) -> &'static str {
    match name {
        "sonido" => "M4 9v6h4l5 4V5L8 9zM16 9a4 4 0 0 1 0 6",
        "silencio" => "M4 9v6h4l5 4V5L8 9zM16 9l5 6M21 9l-5 6",
        "teclado" => "M3 7a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2zM7 9h1M11 9h2M16 9h1M7 12.5h1M11 12.5h2M16 12.5h1M8 16h8",
        "cerrar" => "M6 6l12 12M18 6L6 18",
        "ojo" => "M2 12c2-4 5.5-7 10-7s8 3 10 7c-2 4-5.5 7-10 7s-8-3-10-7zM15 12a3 3 0 1 1-6 0a3 3 0 1 1 6 0",
        "ojoCerrado" => "M2 12c2-4 5.5-7 10-7s8 3 10 7c-2 4-5.5 7-10 7s-8-3-10-7zM15 12a3 3 0 1 1-6 0a3 3 0 1 1 6 0M4 4l16 16",
        "ajustar" => "M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5",
        "restablecer" => "M4 4v6h6M4.5 10A8 8 0 1 1 6 16.5",
        "video" => "M4 5h16v14H4zM4 9h16M4 15h16M8 5v4M16 5v4M8 15v4M16 15v4",
        "audio" => "M9 18V5l12-2v13M9 18a3 3 0 1 1-6 0a3 3 0 1 1 6 0M21 16a3 3 0 1 1-6 0a3 3 0 1 1 6 0",
        "info" => "M21 12a9 9 0 1 1-18 0a9 9 0 1 1 18 0M12 11v6M12 7.5v.5",
        "carpeta" => "M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z",
        "desplegar" => "M6 9l6 6 6-6",
        "ajustes" => "M9.3 5.5 L10.3 5.2 L10.5 2.8 L13.5 2.8 L13.7 5.2 L14.7 5.5 L15.6 6 L17.5 4.5 L19.5 6.5 L18 8.4 L18.5 9.3 L18.8 10.3 L21.2 10.5 L21.2 13.5 L18.8 13.7 L18.5 14.7 L18 15.6 L19.5 17.5 L17.5 19.5 L15.6 18 L14.7 18.5 L13.7 18.8 L13.5 21.2 L10.5 21.2 L10.3 18.8 L9.3 18.5 L8.4 18 L6.5 19.5 L4.5 17.5 L6 15.6 L5.5 14.7 L5.2 13.7 L2.8 13.5 L2.8 10.5 L5.2 10.3 L5.5 9.3 L6 8.4 L4.5 6.5 L6.5 4.5 L8.4 6zM15 12a3 3 0 1 1-6 0a3 3 0 1 1 6 0",
        "corazon" => "M12 20s-7-4.5-7-10a4 4 0 0 1 7-2.6A4 4 0 0 1 19 10c0 5.5-7 10-7 10z",
        // Own to SharkViewer, drawn in the same manner.
        "reducir" => "M9 4v5H4M15 4v5h5M9 20v-5H4M15 20v-5h5",
        _ => "",
    }
}

/// Draws icon `name` filling `rect` (square), in `color`.
pub fn paint(painter: &Painter, rect: Rect, name: &str, color: Color32) {
    let scale = rect.width().min(rect.height()) / 24.0;
    let origin = rect.center() - vec2(12.0, 12.0) * scale;
    let stroke = Stroke::new(1.7 * scale, color);
    for (points, closed) in parse(path(name)) {
        let points: Vec<Pos2> = points.iter().map(|p| origin + p.to_vec2() * scale).collect();
        match points.len() {
            0 => {}
            // A dot (`h.01`): a round end on its own.
            1 => {
                painter.circle_filled(points[0], stroke.width / 2.0, color);
            }
            _ if closed => {
                painter.add(Shape::closed_line(points, stroke));
            }
            _ => {
                // Round caps, as the paths are drawn in SharkCut.
                for end in [points[0], points[points.len() - 1]] {
                    painter.circle_filled(end, stroke.width / 2.0, color);
                }
                painter.add(Shape::line(points, stroke));
            }
        }
    }
}

/// Reads the numbers and commands of an SVG path. Arc flags may be written
/// without spaces (`a3 3 0 1 1-6 0`), so they are read one digit at a time.
struct Tokens<'a> {
    text: &'a [u8],
    at: usize,
}

impl Tokens<'_> {
    fn skip_separators(&mut self) {
        while self.at < self.text.len() && (self.text[self.at] == b',' || self.text[self.at].is_ascii_whitespace()) {
            self.at += 1;
        }
    }

    fn command(&mut self) -> Option<u8> {
        self.skip_separators();
        let c = *self.text.get(self.at)?;
        if c.is_ascii_alphabetic() {
            self.at += 1;
            Some(c)
        } else {
            None
        }
    }

    fn has_number(&mut self) -> bool {
        self.skip_separators();
        self.text.get(self.at).is_some_and(|c| c.is_ascii_digit() || *c == b'-' || *c == b'+' || *c == b'.')
    }

    fn flag(&mut self) -> f32 {
        self.skip_separators();
        let value = self.text.get(self.at).map_or(0.0, |c| if *c == b'1' { 1.0 } else { 0.0 });
        self.at += 1;
        value
    }

    fn number(&mut self) -> f32 {
        self.skip_separators();
        let start = self.at;
        if matches!(self.text.get(self.at), Some(b'-' | b'+')) {
            self.at += 1;
        }
        let mut dot = false;
        while let Some(&c) = self.text.get(self.at) {
            if c.is_ascii_digit() {
                self.at += 1;
            } else if c == b'.' && !dot {
                dot = true;
                self.at += 1;
            } else {
                break;
            }
        }
        std::str::from_utf8(&self.text[start..self.at]).ok().and_then(|n| n.parse().ok()).unwrap_or(0.0)
    }
}

fn cubic(points: &mut Vec<Pos2>, p0: Pos2, p1: Pos2, p2: Pos2, p3: Pos2) {
    const STEPS: usize = 12;
    for i in 1..=STEPS {
        let t = i as f32 / STEPS as f32;
        let u = 1.0 - t;
        let point = p0.to_vec2() * (u * u * u) + p1.to_vec2() * (3.0 * u * u * t) + p2.to_vec2() * (3.0 * u * t * t) + p3.to_vec2() * (t * t * t);
        points.push(point.to_pos2());
    }
}

/// An elliptical arc (SVG endpoint form) as straight segments.
fn arc(points: &mut Vec<Pos2>, from: Pos2, radii: (f32, f32), rotation: f32, large: bool, sweep: bool, to: Pos2) {
    let (mut rx, mut ry) = (radii.0.abs(), radii.1.abs());
    if rx == 0.0 || ry == 0.0 || from == to {
        points.push(to);
        return;
    }
    let (sin, cos) = rotation.to_radians().sin_cos();
    let half = (from - to) / 2.0;
    let x1 = cos * half.x + sin * half.y;
    let y1 = -sin * half.x + cos * half.y;
    let lambda = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry);
    if lambda > 1.0 {
        rx *= lambda.sqrt();
        ry *= lambda.sqrt();
    }
    let numerator = rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1;
    let denominator = rx * rx * y1 * y1 + ry * ry * x1 * x1;
    let mut factor = (numerator / denominator).max(0.0).sqrt();
    if large == sweep {
        factor = -factor;
    }
    let cx1 = factor * rx * y1 / ry;
    let cy1 = -factor * ry * x1 / rx;
    let middle = (from.to_vec2() + to.to_vec2()) / 2.0;
    let center = vec2(cos * cx1 - sin * cy1, sin * cx1 + cos * cy1) + middle;
    let angle = |ux: f32, uy: f32, vx: f32, vy: f32| {
        let sign = if ux * vy - uy * vx < 0.0 { -1.0 } else { 1.0 };
        let dot = (ux * vx + uy * vy) / ((ux * ux + uy * uy).sqrt() * (vx * vx + vy * vy).sqrt());
        sign * dot.clamp(-1.0, 1.0).acos()
    };
    let start = angle(1.0, 0.0, (x1 - cx1) / rx, (y1 - cy1) / ry);
    let mut delta = angle((x1 - cx1) / rx, (y1 - cy1) / ry, (-x1 - cx1) / rx, (-y1 - cy1) / ry);
    let tau = std::f32::consts::TAU;
    if !sweep && delta > 0.0 {
        delta -= tau;
    } else if sweep && delta < 0.0 {
        delta += tau;
    }
    let steps = ((delta.abs() / tau) * 32.0).ceil().max(2.0) as usize;
    for i in 1..=steps {
        let theta = start + delta * i as f32 / steps as f32;
        let (s, c) = theta.sin_cos();
        let (x, y) = (rx * c, ry * s);
        points.push(pos2(cos * x - sin * y + center.x, sin * x + cos * y + center.y));
    }
}

/// The path as polylines, each with whether it is closed.
pub fn parse(path: &str) -> Vec<(Vec<Pos2>, bool)> {
    let mut tokens = Tokens { text: path.as_bytes(), at: 0 };
    let mut shapes = Vec::new();
    let mut points: Vec<Pos2> = Vec::new();
    let mut current = Pos2::ZERO;
    let mut start = Pos2::ZERO;
    // The last control point, for the smooth curves (`s`, `t`).
    let mut last_cubic: Option<Pos2> = None;
    let mut last_quad: Option<Pos2> = None;
    let mut command = b'M';
    let finish = |points: &mut Vec<Pos2>, shapes: &mut Vec<(Vec<Pos2>, bool)>, closed: bool| {
        if !points.is_empty() {
            shapes.push((std::mem::take(points), closed));
        }
    };
    loop {
        if let Some(next) = tokens.command() {
            command = next;
        } else if !tokens.has_number() {
            break;
        }
        let relative = command.is_ascii_lowercase();
        let base = if relative { current.to_vec2() } else { vec2(0.0, 0.0) };
        let read_point = |tokens: &mut Tokens| {
            let x = tokens.number();
            let y = tokens.number();
            pos2(x, y) + base
        };
        let (mut cubic_control, mut quad_control) = (None, None);
        match command.to_ascii_uppercase() {
            b'M' => {
                // A single point left by `z` does not count as a shape.
                if points.len() > 1 {
                    finish(&mut points, &mut shapes, false);
                }
                points.clear();
                current = read_point(&mut tokens);
                start = current;
                points.push(current);
                // More pairs after a move are lines.
                command = if relative { b'l' } else { b'L' };
            }
            b'L' => {
                current = read_point(&mut tokens);
                points.push(current);
            }
            b'H' => {
                let x = tokens.number();
                current.x = if relative { current.x + x } else { x };
                points.push(current);
            }
            b'V' => {
                let y = tokens.number();
                current.y = if relative { current.y + y } else { y };
                points.push(current);
            }
            b'C' => {
                let (c1, c2, end) = (read_point(&mut tokens), read_point(&mut tokens), read_point(&mut tokens));
                cubic(&mut points, current, c1, c2, end);
                cubic_control = Some(c2);
                current = end;
            }
            b'S' => {
                let c1 = last_cubic.map_or(current, |c| current + (current - c));
                let (c2, end) = (read_point(&mut tokens), read_point(&mut tokens));
                cubic(&mut points, current, c1, c2, end);
                cubic_control = Some(c2);
                current = end;
            }
            b'Q' | b'T' => {
                let control = if command.eq_ignore_ascii_case(&b'Q') {
                    read_point(&mut tokens)
                } else {
                    last_quad.map_or(current, |c| current + (current - c))
                };
                let end = read_point(&mut tokens);
                // A quadratic is a cubic with its controls two thirds of the way.
                let c1 = current + (control - current) * (2.0 / 3.0);
                let c2 = end + (control - end) * (2.0 / 3.0);
                cubic(&mut points, current, c1, c2, end);
                quad_control = Some(control);
                current = end;
            }
            b'A' => {
                let (rx, ry, rotation) = (tokens.number(), tokens.number(), tokens.number());
                let (large, sweep) = (tokens.flag() == 1.0, tokens.flag() == 1.0);
                let end = read_point(&mut tokens);
                arc(&mut points, current, (rx, ry), rotation, large, sweep, end);
                current = end;
            }
            b'Z' => {
                finish(&mut points, &mut shapes, true);
                // Whatever follows starts where the closed subpath started.
                current = start;
                points.push(current);
                last_cubic = None;
                last_quad = None;
                continue;
            }
            _ => break,
        }
        last_cubic = cubic_control;
        last_quad = quad_control;
    }
    // A lone point left by a final `z` is not a shape.
    if points.len() > 1 {
        finish(&mut points, &mut shapes, false);
    }
    shapes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_and_closing() {
        let shapes = parse("M6 6l12 12M18 6L6 18");
        assert_eq!(shapes.len(), 2);
        assert_eq!(shapes[0].0, vec![pos2(6.0, 6.0), pos2(18.0, 18.0)]);
        assert_eq!(shapes[1].0, vec![pos2(18.0, 6.0), pos2(6.0, 18.0)]);
        let shapes = parse("M4 5h16v14H4z");
        assert_eq!(shapes[0], (vec![pos2(4.0, 5.0), pos2(20.0, 5.0), pos2(20.0, 19.0), pos2(4.0, 19.0)], true));
    }

    #[test]
    fn arcs_with_packed_flags_end_where_they_should() {
        // A full circle of radius 3 centred at (12, 12), in two halves.
        let shapes = parse("M15 12a3 3 0 1 1-6 0a3 3 0 1 1 6 0");
        let points = &shapes[0].0;
        let last = points[points.len() - 1];
        assert!((last - pos2(15.0, 12.0)).length() < 1e-3, "{last:?}");
        for point in points {
            assert!(((*point - pos2(12.0, 12.0)).length() - 3.0).abs() < 1e-3, "{point:?}");
        }
    }

    #[test]
    fn smooth_quadratics_continue() {
        let shapes = parse("M0 0q5 -5 10 0t10 0");
        let points = &shapes[0].0;
        assert!((points[points.len() - 1] - pos2(20.0, 0.0)).length() < 1e-3);
        // The second wave goes the other way (below the line).
        assert!(points.iter().any(|p| p.y > 1.0));
    }

    #[test]
    fn every_icon_has_a_drawing() {
        for name in ["sonido", "silencio", "teclado", "cerrar", "ojo", "ojoCerrado", "ajustar", "restablecer", "video", "audio", "info", "carpeta", "corazon", "reducir", "desplegar", "ajustes"] {
            assert!(!parse(path(name)).is_empty(), "{name}");
        }
    }
}
