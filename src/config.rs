//! Daemon configuration (TOML).

use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::render::Field;

pub const DEFAULT_PATH: &str = "/etc/kraken-mac.toml";

/// Commented default config, written on install and printed by `print-config`.
pub const DEFAULT_TOML: &str = r#"# kraken-mac configuration
#
# Curves are lists of [temperature °C, duty %] points, sorted by temperature.
# Between points the duty is interpolated linearly; outside them it stays flat.
#
# Each channel has two curves and runs at whichever asks for more:
#   cpu    - applied by the daemon from the CPU temperature
#   liquid - stored in the Kraken firmware, which follows it on its own,
#            so cooling keeps reacting to the liquid even if the daemon stops
#
# Floors: the pump never goes below 30 % and the fans below 20 %.

# Seconds between updates.
interval_secs = 1.0

# SMC key with the CPU temperature, or "auto". See `kraken-mac smc-dump T`.
cpu_sensor = "auto"

# Above either of these, pump and fans go to 100 % immediately.
cpu_emergency_c = 90.0
liquid_emergency_c = 50.0

[fan]
cpu = [[55, 20], [75, 60], [85, 100]]
liquid = [[30, 20], [45, 100]]

[pump]
cpu = [[55, 40], [80, 100]]
liquid = [[30, 40], [40, 100]]

[lcd]
# "dashboard": live readings drawn by kraken-mac
# "liquid":    the Kraken's built-in liquid temperature screen
# "off":       leave the screen alone
mode = "dashboard"
# 1 to 5 readings. The first is shown large with the gauge ring, the second
# below it, the next two at the top and a fifth at the bottom edge.
# Available: cpu, gpu, liquid, fan_rpm, pump_rpm, fan_duty, pump_duty
fields = ["cpu", "liquid", "pump_rpm", "fan_rpm"]
"#;

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub interval_secs: f64,
    pub cpu_sensor: String,
    pub cpu_emergency_c: f64,
    pub liquid_emergency_c: f64,
    pub fan: Curves,
    pub pump: Curves,
    /// Optional so configs written before the LCD support keep working.
    #[serde(default)]
    pub lcd: Lcd,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Lcd {
    pub mode: LcdMode,
    pub fields: Vec<Field>,
}

impl Default for Lcd {
    fn default() -> Self {
        Self {
            mode: LcdMode::Dashboard,
            fields: vec![Field::Cpu, Field::Liquid, Field::PumpRpm, Field::FanRpm],
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LcdMode {
    Dashboard,
    Liquid,
    Off,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Curves {
    pub cpu: Vec<(f64, f64)>,
    pub liquid: Vec<(f64, f64)>,
}

impl Default for Config {
    fn default() -> Self {
        Self::parse(DEFAULT_TOML).expect("built-in config is valid")
    }
}

impl Config {
    pub fn parse(text: &str) -> Result<Self> {
        let cfg: Config = toml::from_str(text)?;
        cfg.validate()?;
        Ok(cfg)
    }

    /// Load `path`; if it is the default path and missing, use the defaults.
    pub fn load(path: &Path) -> Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => {
                Self::parse(&text).with_context(|| format!("invalid config {}", path.display()))
            }
            Err(e)
                if e.kind() == std::io::ErrorKind::NotFound && path == Path::new(DEFAULT_PATH) =>
            {
                Ok(Self::default())
            }
            Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
        }
    }

    /// Serialize for saving. Comments are not preserved, so the file gets a
    /// header saying it is managed.
    pub fn to_toml(&self) -> Result<String> {
        Ok(format!(
            "# kraken-mac configuration, written by kraken-mac (menu bar app or `ctl`).\n\
             # Hand edits are fine; see `kraken-mac print-config` for the documented defaults.\n\n{}",
            toml::to_string(self)?
        ))
    }

    /// Write atomically to `path`, root-owned (the daemon runs as root).
    pub fn save(&self, path: &Path) -> Result<()> {
        let text = self.to_toml()?;
        // Never save something we couldn't load back.
        Self::parse(&text).context("refusing to save an unreadable config")?;
        let tmp = path.with_extension("toml.new");
        std::fs::write(&tmp, text).with_context(|| format!("writing {}", tmp.display()))?;
        if unsafe { libc::geteuid() } == 0 {
            crate::service::own_by_root(&tmp.to_string_lossy(), 0o644)?;
        }
        std::fs::rename(&tmp, path).with_context(|| format!("replacing {}", path.display()))?;
        Ok(())
    }

    pub fn validate(&self) -> Result<()> {
        if !(1..=5).contains(&self.lcd.fields.len()) {
            bail!("lcd.fields: choose between 1 and 5 readings");
        }
        let mut seen = Vec::new();
        for f in &self.lcd.fields {
            if seen.contains(f) {
                bail!("lcd.fields: {f:?} appears twice");
            }
            seen.push(*f);
        }
        // Emergency thresholds must stay meaningful: a value out of reach
        // would silently disable the fail-safe.
        if !(60.0..=95.0).contains(&self.cpu_emergency_c) {
            bail!("cpu_emergency_c must be between 60 and 95 °C");
        }
        if !(35.0..=60.0).contains(&self.liquid_emergency_c) {
            bail!("liquid_emergency_c must be between 35 and 60 °C");
        }
        if self.cpu_sensor != "auto" && self.cpu_sensor.len() != 4 {
            bail!("cpu_sensor must be \"auto\" or a 4-character SMC key");
        }
        if !(0.25..=10.0).contains(&self.interval_secs) {
            bail!("interval_secs must be between 0.25 and 10");
        }
        for (name, curve) in [
            ("fan.cpu", &self.fan.cpu),
            ("fan.liquid", &self.fan.liquid),
            ("pump.cpu", &self.pump.cpu),
            ("pump.liquid", &self.pump.liquid),
        ] {
            if curve.is_empty() || curve.len() > 16 {
                bail!("{name}: needs between 1 and 16 points");
            }
            if curve.iter().any(|&(t, _)| !(0.0..=110.0).contains(&t)) {
                bail!("{name}: temperatures must be between 0 and 110 °C");
            }
            if curve.windows(2).any(|w| w[1].0 <= w[0].0) {
                bail!("{name}: temperatures must be strictly increasing");
            }
            if curve.iter().any(|&(_, d)| !(0.0..=100.0).contains(&d)) {
                bail!("{name}: duty must be between 0 and 100");
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_parses() {
        let cfg = Config::default();
        assert_eq!(cfg.fan.cpu.len(), 3);
        assert_eq!(cfg.cpu_sensor, "auto");
    }

    #[test]
    fn lcd_section_is_optional() {
        let start = DEFAULT_TOML.find("[lcd]").unwrap();
        let cfg = Config::parse(&DEFAULT_TOML[..start]).unwrap();
        assert_eq!(cfg.lcd, Lcd::default());
        assert_eq!(Config::default().lcd, Lcd::default());
    }

    #[test]
    fn round_trips_through_toml() {
        let cfg = Config::default();
        assert_eq!(Config::parse(&cfg.to_toml().unwrap()).unwrap(), cfg);
    }

    #[test]
    fn rejects_unsafe_values() {
        let cfg = Config {
            cpu_emergency_c: 200.0,
            ..Config::default()
        };
        assert!(cfg.validate().is_err());
        let mut cfg = Config::default();
        cfg.lcd.fields = vec![Field::Cpu, Field::Cpu];
        assert!(cfg.validate().is_err());
        let mut cfg = Config::default();
        cfg.fan.cpu = vec![(500.0, 20.0)];
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn rejects_unsorted_curve() {
        let bad = DEFAULT_TOML.replace("[[55, 20], [75, 60]", "[[75, 20], [55, 60]");
        assert!(Config::parse(&bad).is_err());
    }
}
