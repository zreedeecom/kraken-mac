//! Draws the LCD dashboard: a gauge ring for the main reading, the main value
//! in large type, and up to three secondary readings.

use std::f64::consts::PI;

use fontdue::{Font, FontSettings};
use serde::{Deserialize, Serialize};

use crate::lcd::{FRAME_BYTES, SIZE};

static BOLD: &[u8] = include_bytes!("../assets/fonts/Inter-Bold-subset.ttf");
static MEDIUM: &[u8] = include_bytes!("../assets/fonts/Inter-Medium-subset.ttf");

const WHITE: Rgb = [255, 255, 255];
const GREY: Rgb = [150, 150, 150];
const TRACK: Rgb = [38, 38, 38];
/// Gauge colours from cool to hot.
const COOL: Rgb = [40, 210, 160];
const WARM: Rgb = [255, 176, 32];
const HOT: Rgb = [255, 64, 64];

/// The ring: radii in pixels, and a 270° sweep starting at the 7:30 position.
const RING_OUTER: f64 = 154.0;
const RING_INNER: f64 = 140.0;
const SWEEP_START: f64 = 225.0;
const SWEEP: f64 = 270.0;

type Rgb = [u8; 3];

/// A reading that can be shown on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    Cpu,
    Gpu,
    Liquid,
    FanRpm,
    PumpRpm,
    FanDuty,
    PumpDuty,
}

/// Current sensor values; `None` when unavailable.
#[derive(Debug, Default, Clone, Copy, Serialize)]
pub struct Readings {
    pub cpu: Option<f64>,
    pub gpu: Option<f64>,
    pub liquid: Option<f64>,
    pub fan_rpm: Option<u16>,
    pub pump_rpm: Option<u16>,
    pub fan_duty: Option<u8>,
    pub pump_duty: Option<u8>,
}

impl Field {
    fn label(self) -> &'static str {
        match self {
            Field::Cpu => "CPU",
            Field::Gpu => "GPU",
            Field::Liquid => "Liquid",
            Field::FanRpm | Field::FanDuty => "Fans",
            Field::PumpRpm | Field::PumpDuty => "Pump",
        }
    }

    fn is_temperature(self) -> bool {
        matches!(self, Field::Cpu | Field::Gpu | Field::Liquid)
    }

    fn unit(self) -> &'static str {
        match self {
            Field::Cpu | Field::Gpu | Field::Liquid => "°",
            Field::FanRpm | Field::PumpRpm => " rpm",
            Field::FanDuty | Field::PumpDuty => " %",
        }
    }

    fn value(self, r: &Readings) -> Option<f64> {
        match self {
            Field::Cpu => r.cpu,
            Field::Gpu => r.gpu,
            Field::Liquid => r.liquid,
            Field::FanRpm => r.fan_rpm.map(f64::from),
            Field::PumpRpm => r.pump_rpm.map(f64::from),
            Field::FanDuty => r.fan_duty.map(f64::from),
            Field::PumpDuty => r.pump_duty.map(f64::from),
        }
    }

    /// Value range covered by the gauge ring.
    fn gauge_range(self) -> (f64, f64) {
        match self {
            Field::Cpu | Field::Gpu => (30.0, 90.0),
            Field::Liquid => (20.0, 45.0),
            Field::FanRpm => (0.0, 2000.0),
            Field::PumpRpm => (0.0, 2800.0),
            Field::FanDuty | Field::PumpDuty => (0.0, 100.0),
        }
    }

    /// The number as shown, without unit ("--" when missing). Speeds are
    /// rounded to 10 rpm so the screen doesn't flicker with sensor jitter.
    fn number(self, r: &Readings) -> String {
        match self.value(r) {
            Some(v) if matches!(self, Field::FanRpm | Field::PumpRpm) => {
                format!("{}", (v / 10.0).round() as i64 * 10)
            }
            Some(v) => format!("{}", v.round() as i64),
            None => "--".to_string(),
        }
    }

    /// Gauge fill, quantized to 1/100 so tiny changes don't force a redraw.
    fn gauge(self, r: &Readings) -> u8 {
        let (lo, hi) = self.gauge_range();
        self.value(r).map_or(0, |v| {
            (((v - lo) / (hi - lo)).clamp(0.0, 1.0) * 100.0).round() as u8
        })
    }
}

pub struct Renderer {
    bold: Font,
    medium: Font,
}

impl Renderer {
    pub fn new() -> Self {
        let load = |bytes| {
            Font::from_bytes(bytes, FontSettings::default()).expect("bundled font is valid")
        };
        Self {
            bold: load(BOLD),
            medium: load(MEDIUM),
        }
    }

    /// Everything the frame depends on. Render and upload only when it changes.
    pub fn key(fields: &[Field], r: &Readings) -> String {
        let mut key = fields
            .first()
            .map_or(String::new(), |f| format!("{}|", f.gauge(r)));
        for f in fields {
            key.push_str(&f.number(r));
            key.push('|');
        }
        key
    }

    /// Render an upright frame (R, G, B, 0 per pixel).
    pub fn render(&self, fields: &[Field], r: &Readings) -> Vec<u8> {
        let mut frame = Vec::new();
        self.render_into(fields, r, &mut frame);
        frame
    }

    /// Render into `frame`, reusing its allocation.
    pub fn render_into(&self, fields: &[Field], r: &Readings, frame: &mut Vec<u8>) {
        frame.clear();
        frame.resize(FRAME_BYTES, 0);
        let mut c = Canvas { px: frame };
        let Some((&main, rest)) = fields.split_first() else {
            return;
        };

        let fill = main.gauge(r) as f64 / 100.0;
        c.ring(fill, gauge_colour(fill));

        // Main value, centred; a temperature gets a raised degree sign.
        let number = main.number(r);
        let (size, baseline) = (112.0, 190.0);
        let width = self.width(&self.bold, &number, size);
        let x = SIZE as f64 / 2.0 - width / 2.0;
        self.text(&mut c, &self.bold, &number, size, x, baseline, WHITE);
        if main.is_temperature() {
            self.text(
                &mut c,
                &self.bold,
                "°",
                56.0,
                x + width + 2.0,
                baseline - 46.0,
                WHITE,
            );
        }
        let label = if main.is_temperature() {
            main.label().to_string()
        } else {
            format!("{}{}", main.label(), main.unit())
        };
        self.centred(&mut c, &self.medium, &[(&label, GREY)], 26.0, 228.0);

        // Secondary readings: the first below the main label, the next one or
        // two at the top, a last one at the bottom edge.
        let top: &[(f32, f64)] = if rest.len() >= 3 {
            &[(20.0, 64.0), (20.0, 90.0)]
        } else {
            &[(22.0, 94.0)]
        };
        let slots: Vec<(f32, f64)> = std::iter::once((24.0, 272.0))
            .chain(top.iter().copied())
            .chain(std::iter::once((20.0, 300.0)))
            .collect();
        for (field, &(size, baseline)) in rest.iter().zip(&slots) {
            let label = format!("{} ", field.label());
            let value = format!("{}{}", field.number(r), field.unit());
            self.centred(
                &mut c,
                &self.medium,
                &[(&label, GREY), (&value, WHITE)],
                size,
                baseline,
            );
        }
    }

    fn width(&self, font: &Font, text: &str, size: f32) -> f64 {
        text.chars()
            .map(|ch| font.metrics(ch, size).advance_width as f64)
            .sum()
    }

    /// Draw coloured segments as one centred line.
    fn centred(
        &self,
        c: &mut Canvas,
        font: &Font,
        parts: &[(&str, Rgb)],
        size: f32,
        baseline: f64,
    ) {
        let total: f64 = parts.iter().map(|(t, _)| self.width(font, t, size)).sum();
        let mut x = SIZE as f64 / 2.0 - total / 2.0;
        for (text, colour) in parts {
            x = self.text(c, font, text, size, x, baseline, *colour);
        }
    }

    /// Draw text starting at `x` on `baseline`; returns the x after it.
    #[allow(clippy::too_many_arguments)]
    fn text(
        &self,
        c: &mut Canvas,
        font: &Font,
        text: &str,
        size: f32,
        mut x: f64,
        baseline: f64,
        colour: Rgb,
    ) -> f64 {
        for ch in text.chars() {
            let (m, bitmap) = font.rasterize(ch, size);
            let left = (x + m.xmin as f64).round() as i64;
            let top = (baseline - m.height as f64 - m.ymin as f64).round() as i64;
            for row in 0..m.height {
                for col in 0..m.width {
                    let alpha = bitmap[row * m.width + col] as f64 / 255.0;
                    c.blend(left + col as i64, top + row as i64, colour, alpha);
                }
            }
            x += m.advance_width as f64;
        }
        x
    }
}

/// Cool below half the gauge, warming to amber at 3/4 and red near the top.
fn gauge_colour(fill: f64) -> Rgb {
    let lerp = |a: Rgb, b: Rgb, t: f64| -> Rgb {
        std::array::from_fn(|i| {
            (a[i] as f64 + (b[i] as f64 - a[i] as f64) * t.clamp(0.0, 1.0)).round() as u8
        })
    };
    match fill {
        f if f <= 0.5 => COOL,
        f if f <= 0.75 => lerp(COOL, WARM, (f - 0.5) / 0.25),
        f => lerp(WARM, HOT, (f - 0.75) / 0.15),
    }
}

/// Drawing surface over a frame buffer (R, G, B, 0 per pixel).
struct Canvas<'a> {
    px: &'a mut [u8],
}

impl Canvas<'_> {
    fn blend(&mut self, x: i64, y: i64, colour: Rgb, alpha: f64) {
        if alpha <= 0.0 || x < 0 || y < 0 || x >= SIZE as i64 || y >= SIZE as i64 {
            return;
        }
        let i = (y as usize * SIZE + x as usize) * 4;
        let p = &mut self.px[i..i + 3];
        let a = alpha.min(1.0);
        for i in 0..3 {
            p[i] = (p[i] as f64 * (1.0 - a) + colour[i] as f64 * a).round() as u8;
        }
    }

    /// Gauge ring: a dark track over the full sweep and the filled part on top.
    fn ring(&mut self, fill: f64, colour: Rgb) {
        let centre = (SIZE as f64 - 1.0) / 2.0;
        for y in 0..SIZE {
            for x in 0..SIZE {
                let (dx, dy) = (x as f64 - centre, y as f64 - centre);
                let d = (dx * dx + dy * dy).sqrt();
                // Anti-aliased radial coverage.
                let radial =
                    (RING_OUTER - d + 0.5).clamp(0.0, 1.0) * (d - RING_INNER + 0.5).clamp(0.0, 1.0);
                if radial == 0.0 {
                    continue;
                }
                // Angle clockwise from 12 o'clock, then relative to the sweep start.
                let theta = dx.atan2(-dy).to_degrees().rem_euclid(360.0);
                let a = (theta - SWEEP_START).rem_euclid(360.0);
                // Coverage across the sweep ends, in pixels along the arc.
                let px_per_deg = d * PI / 180.0;
                let edge = |limit: f64| ((limit - a) * px_per_deg + 0.5).clamp(0.0, 1.0);
                let track = edge(SWEEP) * (a * px_per_deg + 0.5).clamp(0.0, 1.0);
                self.blend(x as i64, y as i64, TRACK, radial * track);
                if fill > 0.0 {
                    let filled = edge(SWEEP * fill) * (a * px_per_deg + 0.5).clamp(0.0, 1.0);
                    self.blend(x as i64, y as i64, colour, radial * filled);
                }
            }
        }
    }
}

/// Encode a frame as a 24-bit BMP, for previews.
pub fn to_bmp(frame: &[u8]) -> Vec<u8> {
    let row = SIZE * 3; // 960, already a multiple of 4
    let data_len = row * SIZE;
    let mut out = Vec::with_capacity(54 + data_len);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&((54 + data_len) as u32).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(SIZE as i32).to_le_bytes());
    out.extend_from_slice(&(-(SIZE as i32)).to_le_bytes()); // top-down
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&[0; 24]);
    for px in frame.as_chunks::<4>().0 {
        out.extend_from_slice(&[px[2], px[1], px[0]]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_ignores_sub_degree_changes() {
        let fields = [Field::Cpu, Field::Liquid];
        let a = Readings {
            cpu: Some(45.2),
            liquid: Some(29.4),
            ..Default::default()
        };
        let b = Readings {
            cpu: Some(45.3),
            liquid: Some(29.3),
            ..Default::default()
        };
        let c = Readings {
            cpu: Some(47.0),
            liquid: Some(29.4),
            ..Default::default()
        };
        assert_eq!(Renderer::key(&fields, &a), Renderer::key(&fields, &b));
        assert_ne!(Renderer::key(&fields, &a), Renderer::key(&fields, &c));
    }

    #[test]
    fn renders_a_full_frame() {
        let r = Readings {
            cpu: Some(55.0),
            liquid: Some(29.0),
            ..Default::default()
        };
        let frame = Renderer::new().render(&[Field::Cpu, Field::Liquid], &r);
        assert_eq!(frame.len(), FRAME_BYTES);
        assert!(frame.iter().any(|&b| b > 200), "something white was drawn");
    }
}
