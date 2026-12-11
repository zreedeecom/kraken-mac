//! HID protocol for the NZXT Kraken Z3 family (Z53, Z63, Z73).
//!
//! Protocol knowledge comes from liquidctl (`driver/kraken3.py`) and liquidtux
//! (`nzxt-kraken3.c`). All messages are 64-byte HID reports without report IDs.

use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use hidapi::{HidApi, HidDevice};

pub const VENDOR_ID: u16 = 0x1e71;
pub const PRODUCT_ID_Z3: u16 = 0x3008;

const REPORT_LEN: usize = 64;
const READ_TIMEOUT: Duration = Duration::from_millis(1000);

/// Device status update interval in firmware units: 1 + round((secs - 0.5) / 0.25).
const UPDATE_INTERVAL_500MS: u8 = 1;

pub type Report = [u8; REPORT_LEN];

/// The firmware keeps one duty curve per channel, indexed by liquid
/// temperature: one duty value for each degree from 20 to 59 °C.
pub const CURVE_MIN_C: u8 = 20;
pub const CURVE_POINTS: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    Pump,
    Fan,
}

impl Channel {
    fn id(self) -> u8 {
        match self {
            Channel::Pump => 0x01,
            Channel::Fan => 0x02,
        }
    }

    /// Duty range we allow. The floors match the firmware's own defaults
    /// (pump 30 %, fans 20 %), so we never run slower than an unmanaged Kraken.
    pub fn duty_range(self) -> (u8, u8) {
        match self {
            Channel::Pump => (30, 100),
            Channel::Fan => (20, 100),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Status {
    /// `None` when the firmware reports an invalid reading (`ff ff`).
    pub liquid_c: Option<f64>,
    pub pump_rpm: u16,
    pub pump_duty: u8,
    pub fan_rpm: u16,
    pub fan_duty: u8,
}

impl Status {
    fn parse(r: &Report) -> Self {
        let liquid_c = (r[15] != 0xff || r[16] != 0xff).then(|| r[15] as f64 + r[16] as f64 / 10.0);
        Self {
            liquid_c,
            pump_rpm: u16::from_le_bytes([r[17], r[18]]),
            pump_duty: r[19],
            fan_rpm: u16::from_le_bytes([r[23], r[24]]),
            fan_duty: r[25],
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct LcdInfo {
    pub brightness: u8,
    pub orientation: u16,
}

pub struct Kraken {
    dev: HidDevice,
    /// Print every report sent and received (for protocol debugging).
    pub trace: bool,
}

impl Kraken {
    pub fn open(api: &HidApi) -> Result<Self> {
        let dev = api
            .open(VENDOR_ID, PRODUCT_ID_Z3)
            .context("could not open the Kraken Z (USB 1e71:3008); is it connected?")?;
        Ok(Self { dev, trace: false })
    }

    /// Configure status reporting and return the firmware version.
    pub fn initialize(&mut self) -> Result<(u8, u8, u8)> {
        self.drain()?;
        self.write(&[0x70, 0x02, 0x01, 0xb8, UPDATE_INTERVAL_500MS])?;
        self.write(&[0x70, 0x01])?;
        let r = self.request(&[0x10, 0x01], [0x11, 0x01])?;
        Ok((r[0x11], r[0x12], r[0x13]))
    }

    pub fn status(&mut self) -> Result<Status> {
        let r = self.request(&[0x74, 0x01], [0x75, 0x01])?;
        Ok(Status::parse(&r))
    }

    /// Upload a duty curve (one value per °C of liquid, from 20 to 59 °C).
    /// Values are clamped to the channel's safe range.
    pub fn set_curve(&mut self, channel: Channel, curve: &[u8; CURVE_POINTS]) -> Result<()> {
        let (min, max) = channel.duty_range();
        let mut msg = [0u8; 4 + CURVE_POINTS];
        msg[..4].copy_from_slice(&[0x72, channel.id(), 0x00, 0x00]);
        for (dst, &duty) in msg[4..].iter_mut().zip(curve) {
            *dst = duty.clamp(min, max);
        }
        self.write(&msg)
    }

    /// Fixed duty: a flat curve.
    pub fn set_fixed(&mut self, channel: Channel, duty: u8) -> Result<()> {
        self.set_curve(channel, &[duty; CURVE_POINTS])
    }

    /// Current LCD brightness (%) and orientation (degrees).
    pub fn lcd_info(&mut self) -> Result<LcdInfo> {
        let r = self.request(&[0x30, 0x01], [0x31, 0x01])?;
        Ok(LcdInfo {
            brightness: r[0x18],
            orientation: r[0x1a] as u16 * 90,
        })
    }

    /// Set LCD brightness (0-100 %) and orientation (0, 90, 180 or 270°).
    pub fn set_lcd(&mut self, brightness: u8, orientation: u16) -> Result<()> {
        if !orientation.is_multiple_of(90) || orientation >= 360 {
            bail!("orientation must be 0, 90, 180 or 270");
        }
        let o = (orientation / 90) as u8;
        self.write(&[0x30, 0x02, 0x01, brightness.min(100), 0x00, 0x00, 0x01, o])
    }

    /// Switch the LCD to the built-in liquid temperature screen.
    pub fn lcd_liquid(&mut self) -> Result<()> {
        if !self.command_ok(&[0x38, 0x01, 0x02, 0x00])? {
            bail!("the device rejected the screen change");
        }
        Ok(())
    }

    // LCD image memory is split in up to 16 "buckets". An image is uploaded
    // into a bucket over the bulk endpoint (see `lcd.rs`), then shown.

    /// Free a bucket. Returns false if the device refused.
    pub fn bucket_delete(&mut self, bucket: u8) -> Result<bool> {
        self.command_ok(&[0x32, 0x02, bucket])
    }

    /// Reserve `size_kb` KiB of image memory at `addr_kb` for a bucket.
    pub fn bucket_setup(&mut self, bucket: u8, addr_kb: u16, size_kb: u16) -> Result<bool> {
        let [a0, a1] = addr_kb.to_le_bytes();
        let [s0, s1] = size_kb.to_le_bytes();
        self.command_ok(&[0x32, 0x01, bucket, bucket + 1, a0, a1, s0, s1, 0x01])
    }

    /// Show the image stored in a bucket.
    pub fn bucket_show(&mut self, bucket: u8) -> Result<bool> {
        self.command_ok(&[0x38, 0x01, 0x04, bucket])
    }

    /// Announce an upload (sent by NZXT CAM and liquidctl; purpose unknown).
    pub fn transfer_prepare(&mut self) -> Result<()> {
        self.request(&[0x36, 0x03], [0x37, 0x03]).map(drop)
    }

    /// Open a bulk upload into `bucket`.
    pub fn transfer_start(&mut self, bucket: u8) -> Result<()> {
        self.request(&[0x36, 0x01, bucket], [0x37, 0x01]).map(drop)
    }

    /// Close the bulk upload.
    pub fn transfer_end(&mut self) -> Result<()> {
        self.write(&[0x36, 0x02])
    }

    /// Send a command whose reply header is the command's plus one and whose
    /// byte 14 is 1 on success.
    fn command_ok(&mut self, cmd: &[u8]) -> Result<bool> {
        let r = self.request(cmd, [cmd[0] + 1, cmd[1]])?;
        Ok(r[14] == 0x01)
    }

    /// Send a command and wait for the reply starting with `reply`, skipping
    /// any unsolicited reports the device pushes in between.
    pub fn request(&mut self, cmd: &[u8], reply: [u8; 2]) -> Result<Report> {
        self.drain()?;
        self.write(cmd)?;
        let deadline = Instant::now() + READ_TIMEOUT;
        while Instant::now() < deadline {
            if let Some(r) = self.read(deadline - Instant::now())?
                && r[..2] == reply
            {
                return Ok(r);
            }
        }
        bail!(
            "timed out waiting for reply {:02x} {:02x}",
            reply[0],
            reply[1]
        )
    }

    fn write(&mut self, data: &[u8]) -> Result<()> {
        let mut buf = [0u8; REPORT_LEN];
        buf[..data.len()].copy_from_slice(data);
        if self.trace {
            eprintln!("-> {}", hex(&buf));
        }
        // The device uses no report IDs: hidapi sends the buffer as-is when
        // the first byte is non-zero, which is always the case for commands.
        self.dev.write(&buf).context("HID write failed")?;
        Ok(())
    }

    fn read(&mut self, timeout: Duration) -> Result<Option<Report>> {
        let mut buf = [0u8; REPORT_LEN];
        let ms = timeout.as_millis().min(i32::MAX as u128) as i32;
        let n = self
            .dev
            .read_timeout(&mut buf, ms)
            .context("HID read failed")?;
        if n == 0 {
            return Ok(None);
        }
        if self.trace {
            eprintln!("<- {}", hex(&buf[..n]));
        }
        Ok(Some(buf))
    }

    /// Discard pending input reports.
    fn drain(&mut self) -> Result<()> {
        while self.read(Duration::ZERO)?.is_some() {}
        Ok(())
    }
}

fn hex(bytes: &[u8]) -> String {
    // Trim trailing zero padding to keep traces readable.
    let end = bytes.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
    bytes[..end]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(" ")
}
