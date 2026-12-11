//! Daemon configuration (TOML).

use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::Deserialize;

pub const DEFAULT_PATH: &str = "/usr/local/etc/kraken-mac.toml";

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
"#;

#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub interval_secs: f64,
    pub cpu_sensor: String,
    pub cpu_emergency_c: f64,
    pub liquid_emergency_c: f64,
    pub fan: Curves,
    pub pump: Curves,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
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

    fn validate(&self) -> Result<()> {
        if !(0.25..=10.0).contains(&self.interval_secs) {
            bail!("interval_secs must be between 0.25 and 10");
        }
        for (name, curve) in [
            ("fan.cpu", &self.fan.cpu),
            ("fan.liquid", &self.fan.liquid),
            ("pump.cpu", &self.pump.cpu),
            ("pump.liquid", &self.pump.liquid),
        ] {
            if curve.is_empty() {
                bail!("{name}: needs at least one point");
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
    fn rejects_unsorted_curve() {
        let bad = DEFAULT_TOML.replace("[[55, 20], [75, 60]", "[[75, 20], [55, 60]");
        assert!(Config::parse(&bad).is_err());
    }
}
