//! Temperature -> duty curves.

use crate::kraken::{CURVE_MIN_C, CURVE_POINTS};

/// Linear interpolation over `(temp °C, duty %)` points sorted by temperature.
/// Below the first point and above the last one the duty stays flat.
pub fn duty_at(points: &[(f64, f64)], temp: f64) -> f64 {
    let (Some(&first), Some(&last)) = (points.first(), points.last()) else {
        return 100.0;
    };
    if temp <= first.0 {
        return first.1;
    }
    if temp >= last.0 {
        return last.1;
    }
    for w in points.windows(2) {
        let ((t0, d0), (t1, d1)) = (w[0], w[1]);
        if temp <= t1 {
            return d0 + (d1 - d0) * (temp - t0) / (t1 - t0);
        }
    }
    last.1
}

/// Sample a liquid curve at each firmware point (20..59 °C), never below `floor`.
pub fn firmware_curve(liquid: &[(f64, f64)], floor: u8) -> [u8; CURVE_POINTS] {
    std::array::from_fn(|i| {
        let duty = duty_at(liquid, (CURVE_MIN_C as usize + i) as f64).round() as u8;
        duty.max(floor)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interpolates_and_clamps() {
        let c = &[(30.0, 20.0), (40.0, 100.0)];
        assert_eq!(duty_at(c, 10.0), 20.0);
        assert_eq!(duty_at(c, 35.0), 60.0);
        assert_eq!(duty_at(c, 90.0), 100.0);
    }

    #[test]
    fn firmware_curve_spans_20_to_59() {
        let liquid = &[(30.0, 20.0), (45.0, 100.0)];
        let c = firmware_curve(liquid, 0);
        assert_eq!(c[0], 20); // 20 °C
        assert_eq!(c[10], 20); // 30 °C
        assert_eq!(c[25], 100); // 45 °C
        assert_eq!(c[39], 100); // 59 °C
    }

    #[test]
    fn firmware_curve_respects_floor() {
        let c = firmware_curve(&[(30.0, 20.0), (45.0, 100.0)], 50);
        assert_eq!(c[0], 50);
        assert_eq!(c[39], 100);
    }
}
