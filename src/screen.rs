//! LCD management inside the daemon. Screen problems never affect cooling:
//! errors are logged, the LCD falls back to the built-in liquid screen and
//! we retry later.

use std::time::{Duration, Instant};

use anyhow::Result;

use crate::config::{Lcd as LcdConfig, LcdMode};
use crate::daemon::log;
use crate::kraken::Kraken;
use crate::lcd::{self, Lcd};
use crate::render::{Readings, Renderer};

/// Minimum time between uploads, and the maximum time an unchanged frame is
/// left alone (re-sent in case the device dropped it).
const MIN_INTERVAL: Duration = Duration::from_secs(2);
const REFRESH: Duration = Duration::from_secs(60);
const RETRY_AFTER: Duration = Duration::from_secs(30);

pub struct Screen {
    cfg: LcdConfig,
    renderer: Option<Renderer>,
    lcd: Option<Lcd>,
    orientation: u16,
    last_key: Option<String>,
    last_upload: Option<Instant>,
    retry_at: Option<Instant>,
    /// Frame buffers reused for every upload.
    canvas: Vec<u8>,
    frame: Vec<u8>,
}

impl Screen {
    pub fn new(cfg: LcdConfig) -> Self {
        let renderer = (cfg.mode == LcdMode::Dashboard).then(Renderer::new);
        Self {
            cfg,
            renderer,
            lcd: None,
            orientation: 0,
            last_key: None,
            last_upload: None,
            retry_at: None,
            canvas: Vec::new(),
            frame: Vec::new(),
        }
    }

    /// Call after (re)connecting to the device.
    pub fn connected(&mut self, k: &mut Kraken) {
        self.lcd = None;
        self.last_key = None;
        self.retry_at = None;
        if self.cfg.mode == LcdMode::Liquid
            && let Err(e) = k.lcd_liquid()
        {
            log(&format!("LCD: could not select the liquid screen: {e:#}"));
        }
    }

    pub fn update(&mut self, k: &mut Kraken, readings: &Readings) {
        if self.cfg.mode != LcdMode::Dashboard {
            return;
        }
        if self.retry_at.is_some_and(|t| Instant::now() < t) {
            return;
        }
        if let Err(e) = self.try_update(k, readings) {
            log(&format!(
                "LCD error: {e:#}; showing the liquid screen, retrying in {} s",
                RETRY_AFTER.as_secs()
            ));
            self.lcd = None;
            self.last_key = None;
            self.retry_at = Some(Instant::now() + RETRY_AFTER);
            let _ = k.lcd_liquid();
        }
    }

    fn try_update(&mut self, k: &mut Kraken, readings: &Readings) -> Result<()> {
        if self.lcd.is_none() {
            let mut lcd = Lcd::open()?;
            lcd.reset(k)?;
            self.orientation = k.lcd_info()?.orientation;
            self.lcd = Some(lcd);
            self.last_key = None;
            log(&format!(
                "LCD: dashboard on (orientation {}°)",
                self.orientation
            ));
        }

        let key = Renderer::key(&self.cfg.fields, readings);
        let since = self.last_upload.map(|t| t.elapsed());
        let changed = self.last_key.as_ref() != Some(&key);
        let due = match since {
            None => true,
            Some(s) => (changed && s >= MIN_INTERVAL) || s >= REFRESH,
        };
        if !due {
            return Ok(());
        }

        let renderer = self
            .renderer
            .as_ref()
            .expect("dashboard mode has a renderer");
        renderer.render_into(&self.cfg.fields, readings, &mut self.canvas);
        lcd::rotate_into(&self.canvas, self.orientation, &mut self.frame);
        self.lcd
            .as_mut()
            .expect("opened above")
            .show(k, &mut self.frame)?;
        self.last_key = Some(key);
        self.last_upload = Some(Instant::now());
        Ok(())
    }

    /// Apply a new LCD config at runtime.
    pub fn reconfigure(&mut self, cfg: LcdConfig, k: Option<&mut Kraken>) {
        let old = self.cfg.mode;
        self.cfg = cfg;
        self.last_key = None;
        self.retry_at = None;
        if self.cfg.mode == LcdMode::Dashboard {
            if self.renderer.is_none() {
                self.renderer = Some(Renderer::new());
            }
            return;
        }
        // Leaving the dashboard: release the bulk interface and its buffers.
        self.renderer = None;
        self.lcd = None;
        self.canvas = Vec::new();
        self.frame = Vec::new();
        // "off" means leave the screen alone, but not frozen on a stale frame.
        let to_liquid = self.cfg.mode == LcdMode::Liquid || old == LcdMode::Dashboard;
        if to_liquid
            && let Some(k) = k
            && let Err(e) = k.lcd_liquid()
        {
            log(&format!("LCD: could not select the liquid screen: {e:#}"));
        }
    }

    /// The LCD orientation was changed: redraw rotated.
    pub fn set_orientation(&mut self, degrees: u16) {
        self.orientation = degrees;
        self.last_key = None;
    }

    /// Before the daemon exits: don't leave a frozen dashboard on screen.
    pub fn stop(&mut self, k: &mut Kraken) {
        if self.cfg.mode == LcdMode::Dashboard {
            match k.lcd_liquid() {
                Ok(()) => log("stopping: LCD back to the liquid screen"),
                Err(e) => log(&format!("stopping: could not reset the LCD: {e:#}")),
            }
        }
    }

    /// The device went away; the bulk interface must be reopened.
    pub fn disconnected(&mut self) {
        self.lcd = None;
        self.last_key = None;
    }
}
