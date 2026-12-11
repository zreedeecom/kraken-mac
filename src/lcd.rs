//! Custom images on the Kraken Z3 LCD (320x320).
//!
//! Images go through a separate vendor interface with a bulk OUT endpoint;
//! the HID interface coordinates the transfer. We alternate between two
//! buckets so the screen never shows a half-written image.

use std::time::Duration;

use anyhow::{Context, Result, bail};
use nusb::MaybeFuture;
use nusb::descriptors::TransferType;
use nusb::transfer::{Buffer, Bulk, Direction, Out};

use crate::kraken::{Kraken, PRODUCT_ID_Z3, VENDOR_ID};

pub const SIZE: usize = 320;
/// Raw frame: R, G, B, 0 per pixel, row by row.
pub const FRAME_BYTES: usize = SIZE * SIZE * 4;

const BULK_INTERFACE: u8 = 0;
const TIMEOUT: Duration = Duration::from_secs(2);

/// Upload header: fixed magic, then image type (0x02 = static) and length.
const MAGIC: [u8; 12] = [
    0x12, 0xfa, 0x01, 0xe8, 0xab, 0xcd, 0xef, 0x98, 0x76, 0x54, 0x32, 0x10,
];
const HEADER_LEN: usize = MAGIC.len() + 8;
/// Bucket size in KiB (header + frame), and the two buckets we use.
const BUCKET_KB: u16 = (HEADER_LEN + FRAME_BYTES).div_ceil(1024) as u16;
const BUCKETS: [u8; 2] = [0, 1];

pub struct Lcd {
    ep: nusb::Endpoint<Bulk, Out>,
    /// Index into `BUCKETS` of the next bucket to write.
    next: usize,
}

impl Lcd {
    pub fn open() -> Result<Self> {
        let info = nusb::list_devices()
            .wait()?
            .find(|d| d.vendor_id() == VENDOR_ID && d.product_id() == PRODUCT_ID_Z3)
            .context("Kraken Z not found on USB")?;
        let device = info
            .open()
            .wait()
            .context("opening the Kraken USB device")?;
        let iface = device
            .claim_interface(BULK_INTERFACE)
            .wait()
            .context("claiming the Kraken LCD interface")?;
        let addr = iface
            .descriptor()
            .and_then(|d| {
                d.endpoints()
                    .find(|e| {
                        e.transfer_type() == TransferType::Bulk && e.direction() == Direction::Out
                    })
                    .map(|e| e.address())
            })
            .context("no bulk OUT endpoint on the LCD interface")?;
        let ep = iface.endpoint::<Bulk, Out>(addr)?;
        Ok(Self { ep, next: 0 })
    }

    /// Start from a clean slate: built-in screen and all buckets freed.
    pub fn reset(&mut self, k: &mut Kraken) -> Result<()> {
        k.lcd_liquid()?;
        for bucket in 0..16 {
            // Freeing an empty bucket may be refused; that's fine.
            let _ = k.bucket_delete(bucket)?;
        }
        self.next = 0;
        Ok(())
    }

    /// Upload a frame into the spare bucket and switch the screen to it.
    /// The frame is sent without copying and handed back afterwards, so the
    /// caller can reuse its allocation.
    pub fn show(&mut self, k: &mut Kraken, frame: &mut Vec<u8>) -> Result<()> {
        assert_eq!(frame.len(), FRAME_BYTES);
        let bucket = BUCKETS[self.next];
        let addr_kb = self.next as u16 * BUCKET_KB;

        k.transfer_prepare()?;
        if !k.bucket_delete(bucket)? {
            bail!("could not free LCD bucket {bucket}");
        }
        if !k.bucket_setup(bucket, addr_kb, BUCKET_KB)? {
            bail!("could not set up LCD bucket {bucket}");
        }
        k.transfer_start(bucket)?;

        let mut header = Vec::with_capacity(HEADER_LEN);
        header.extend_from_slice(&MAGIC);
        header.extend_from_slice(&[0x02, 0x00, 0x00, 0x00]);
        header.extend_from_slice(&(FRAME_BYTES as u32).to_le_bytes());
        self.bulk(header)?;
        // One transfer for the whole frame; the host splits it into packets.
        *frame = self.bulk(std::mem::take(frame))?;

        k.transfer_end()?;
        if !k.bucket_show(bucket)? {
            bail!("could not show LCD bucket {bucket}");
        }
        self.next = (self.next + 1) % BUCKETS.len();
        Ok(())
    }

    /// Send `data` and return its buffer for reuse.
    fn bulk(&mut self, data: Vec<u8>) -> Result<Vec<u8>> {
        let len = data.len();
        let done = self.ep.transfer_blocking(Buffer::from(data), TIMEOUT);
        let actual = done.actual_len;
        let buffer = done
            .into_result()
            .context("bulk transfer to the LCD failed")?;
        if actual != len {
            bail!("short bulk transfer: {actual} of {len} bytes");
        }
        Ok(buffer.into_vec())
    }
}

/// Rotate a square RGBX frame clockwise by `degrees` (0, 90, 180, 270), to
/// match the orientation the LCD is set to.
pub fn rotate(frame: &[u8], degrees: u16) -> Vec<u8> {
    let mut out = Vec::new();
    rotate_into(frame, degrees, &mut out);
    out
}

/// Like `rotate`, reusing `out`'s allocation.
pub fn rotate_into(frame: &[u8], degrees: u16, out: &mut Vec<u8>) {
    let n = SIZE;
    out.clear();
    out.resize(frame.len(), 0);
    for r in 0..n {
        for c in 0..n {
            let (sr, sc) = match degrees {
                90 => (n - 1 - c, r),
                180 => (n - 1 - r, n - 1 - c),
                270 => (c, n - 1 - r),
                _ => (r, c),
            };
            let (d, s) = ((r * n + c) * 4, (sr * n + sc) * 4);
            out[d..d + 4].copy_from_slice(&frame[s..s + 4]);
        }
    }
}

/// Orientation test pattern: top half red, bottom half blue, with a white bar
/// at the top edge and a green square in the top-left corner.
pub fn test_pattern() -> Vec<u8> {
    let mut f = vec![0u8; FRAME_BYTES];
    for y in 0..SIZE {
        for x in 0..SIZE {
            let rgb = if y < 40 && (100..220).contains(&x) {
                [255, 255, 255]
            } else if (60..110).contains(&x) && (60..110).contains(&y) {
                [0, 200, 0]
            } else if y < SIZE / 2 {
                [200, 0, 0]
            } else {
                [0, 0, 200]
            };
            let i = (y * SIZE + x) * 4;
            f[i..i + 3].copy_from_slice(&rgb);
        }
    }
    f
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bucket_size_matches_liquidctl() {
        assert_eq!(BUCKET_KB, 401);
    }

    #[test]
    fn rotation_round_trips() {
        let f = test_pattern();
        assert_eq!(rotate(&rotate(&f, 90), 270), f);
        assert_eq!(rotate(&rotate(&f, 180), 180), f);
        // Top-left pixel moves to the top-right corner after 90° clockwise.
        let r = rotate(&f, 90);
        let tl = |fr: &[u8]| fr[..3].to_vec();
        let tr = |fr: &[u8]| fr[(SIZE - 1) * 4..(SIZE - 1) * 4 + 3].to_vec();
        assert_eq!(tr(&r), tl(&f));
    }
}
