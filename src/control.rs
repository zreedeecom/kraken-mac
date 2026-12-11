//! Control logic: CPU temperature -> pump/fan duty. Pure, no I/O, so it can be
//! unit tested.
//!
//! The daemon only decides the CPU-driven part. The liquid-driven part lives
//! in the Kraken firmware: the curve we upload is max(cpu duty, liquid curve).

use crate::config::Config;
use crate::curve::duty_at;
use crate::kraken::Channel;

/// Smoothing time constants for the CPU temperature (seconds). Rising is
/// fairly quick so sustained load is answered in a few seconds; falling is
/// slow so the fans don't pump up and down with every burst.
const RISE_TAU: f64 = 4.0;
const FALL_TAU: f64 = 20.0;

/// Minimum change (in duty points) before we bother the device again.
const DEADBAND_UP: u8 = 2;
const DEADBAND_DOWN: u8 = 4;

/// If the device reports a duty this far below what we wrote, for this many
/// ticks in a row with no write in between, it has lost our curve (manual
/// `restore`/`set`, internal reset, missed wake): rewrite it.
const MISMATCH_TOLERANCE: u8 = 2;
const MISMATCH_TICKS: u8 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Targets {
    pub fan: u8,
    pub pump: u8,
}

impl Targets {
    pub const MAX: Targets = Targets {
        fan: 100,
        pump: 100,
    };

    pub fn get(&self, ch: Channel) -> u8 {
        match ch {
            Channel::Fan => self.fan,
            Channel::Pump => self.pump,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    Normal,
    /// CPU temperature could not be read: fail high.
    NoCpuSensor,
    Emergency,
}

pub struct Controller {
    cfg: Config,
    cpu_smooth: Option<f64>,
    written: Option<Targets>,
    mismatch_ticks: u8,
}

impl Controller {
    pub fn new(cfg: Config) -> Self {
        Self {
            cfg,
            cpu_smooth: None,
            written: None,
            mismatch_ticks: 0,
        }
    }

    /// Apply a new config; forces the curves to be rewritten, since the
    /// liquid part may have changed even if the CPU duty hasn't.
    pub fn set_config(&mut self, cfg: Config) {
        self.cfg = cfg;
        self.invalidate();
    }

    pub fn cpu_smooth(&self) -> Option<f64> {
        self.cpu_smooth
    }

    /// Compute the CPU-driven targets for this tick.
    pub fn update(&mut self, cpu: Option<f64>, liquid: Option<f64>, dt: f64) -> (Targets, Reason) {
        let Some(cpu) = cpu else {
            self.cpu_smooth = None;
            return (Targets::MAX, Reason::NoCpuSensor);
        };

        let emergency = cpu >= self.cfg.cpu_emergency_c
            || liquid.is_some_and(|l| l >= self.cfg.liquid_emergency_c);

        let smooth = match self.cpu_smooth {
            Some(s) if !emergency => {
                let tau = if cpu > s { RISE_TAU } else { FALL_TAU };
                s + (cpu - s) * (1.0 - (-dt / tau).exp())
            }
            _ => cpu,
        };
        self.cpu_smooth = Some(smooth);

        if emergency {
            return (Targets::MAX, Reason::Emergency);
        }
        let duty = |ch: Channel, points: &[(f64, f64)]| {
            let (min, max) = ch.duty_range();
            (duty_at(points, smooth).round() as u8).clamp(min, max)
        };
        let targets = Targets {
            fan: duty(Channel::Fan, &self.cfg.fan.cpu),
            pump: duty(Channel::Pump, &self.cfg.pump.cpu),
        };
        (targets, Reason::Normal)
    }

    /// Whether `target` for `ch` differs enough from what the device has.
    pub fn should_write(&self, ch: Channel, target: u8) -> bool {
        let Some(written) = self.written else {
            return true;
        };
        let current = written.get(ch);
        let (min, max) = ch.duty_range();
        if target > current {
            target - current >= DEADBAND_UP || target == max
        } else if target < current {
            current - target >= DEADBAND_DOWN || target == min
        } else {
            false
        }
    }

    pub fn mark_written(&mut self, ch: Channel, duty: u8) {
        let mut w = self.written.unwrap_or(Targets { fan: 0, pump: 0 });
        match ch {
            Channel::Fan => w.fan = duty,
            Channel::Pump => w.pump = duty,
        }
        self.written = Some(w);
        self.mismatch_ticks = 0;
    }

    /// Compare the duties the device reports with what we wrote. Returns true
    /// (and forces a rewrite) when the device is running below our targets.
    pub fn check_reported(&mut self, reported: Targets) -> bool {
        let Some(written) = self.written else {
            return false;
        };
        let low =
            |ch: Channel| reported.get(ch).saturating_add(MISMATCH_TOLERANCE) < written.get(ch);
        if !(low(Channel::Fan) || low(Channel::Pump)) {
            self.mismatch_ticks = 0;
            return false;
        }
        self.mismatch_ticks += 1;
        if self.mismatch_ticks < MISMATCH_TICKS {
            return false;
        }
        self.invalidate();
        true
    }

    /// Forget what the device has (after reconnect or wake), forcing a write.
    pub fn invalidate(&mut self) {
        self.written = None;
        self.mismatch_ticks = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctl() -> Controller {
        Controller::new(Config::default())
    }

    #[test]
    fn missing_cpu_sensor_fails_high() {
        let mut c = ctl();
        assert_eq!(
            c.update(None, Some(30.0), 1.0),
            (Targets::MAX, Reason::NoCpuSensor)
        );
    }

    #[test]
    fn emergency_goes_to_max_immediately() {
        let mut c = ctl();
        c.update(Some(50.0), Some(30.0), 1.0);
        assert_eq!(c.update(Some(95.0), Some(30.0), 1.0).1, Reason::Emergency);
        assert_eq!(
            c.update(Some(50.0), Some(55.0), 1.0),
            (Targets::MAX, Reason::Emergency)
        );
    }

    #[test]
    fn idle_cpu_stays_at_floor() {
        let mut c = ctl();
        let (t, _) = c.update(Some(50.0), Some(29.0), 1.0);
        assert_eq!(t, Targets { fan: 20, pump: 40 });
    }

    #[test]
    fn short_spike_is_damped_sustained_load_is_followed() {
        let mut c = ctl();
        c.update(Some(55.0), None, 1.0);
        let (spike, _) = c.update(Some(80.0), None, 1.0);
        assert!(
            spike.fan < 35,
            "1 s spike should barely move fans, got {}",
            spike.fan
        );
        let mut t = spike;
        for _ in 0..20 {
            t = c.update(Some(80.0), None, 1.0).0;
        }
        assert!(t.fan >= 65, "20 s at 80 °C should ramp fans, got {}", t.fan);
    }

    #[test]
    fn device_running_below_target_forces_rewrite() {
        let mut c = ctl();
        c.mark_written(Channel::Fan, 75);
        c.mark_written(Channel::Pump, 97);
        let ok = Targets { fan: 74, pump: 97 };
        let lost = Targets { fan: 20, pump: 40 };
        assert!(!c.check_reported(ok));
        assert!(!c.check_reported(lost)); // one stale report is tolerated
        assert!(c.check_reported(lost));
        assert!(c.should_write(Channel::Fan, 75));
        // A write in between resets the count (reports can lag one tick).
        c.mark_written(Channel::Fan, 75);
        c.mark_written(Channel::Pump, 97);
        assert!(!c.check_reported(lost));
        c.mark_written(Channel::Fan, 77);
        assert!(!c.check_reported(lost));
    }

    #[test]
    fn deadband_avoids_tiny_writes() {
        let mut c = ctl();
        assert!(c.should_write(Channel::Fan, 30));
        c.mark_written(Channel::Fan, 30);
        assert!(!c.should_write(Channel::Fan, 31));
        assert!(c.should_write(Channel::Fan, 32));
        assert!(!c.should_write(Channel::Fan, 27));
        assert!(c.should_write(Channel::Fan, 26));
        c.mark_written(Channel::Fan, 22);
        assert!(c.should_write(Channel::Fan, 20)); // reaching the floor always counts
        c.invalidate();
        assert!(c.should_write(Channel::Fan, 22));
    }
}
