//! Minimal read-only access to the System Management Controller through IOKit.
//!
//! On a Hackintosh the SMC is emulated by VirtualSMC, and its sensor plugins
//! (SMCProcessor, SMCProcessorAMD, ...) publish CPU temperatures as SMC keys.

use std::ffi::{c_char, c_void};

use anyhow::{Context, Result, bail};

type KernReturn = i32;
type MachPort = u32;
type IoObject = MachPort;

const KERNEL_INDEX_SMC: u32 = 2;
const CMD_READ_BYTES: u8 = 5;
const CMD_READ_INDEX: u8 = 8;
const CMD_READ_KEYINFO: u8 = 9;

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOServiceMatching(name: *const c_char) -> *mut c_void;
    fn IOServiceGetMatchingService(main_port: MachPort, matching: *mut c_void) -> IoObject;
    fn IOServiceOpen(
        service: IoObject,
        owning_task: MachPort,
        kind: u32,
        conn: *mut IoObject,
    ) -> KernReturn;
    fn IOServiceClose(conn: IoObject) -> KernReturn;
    fn IOObjectRelease(obj: IoObject) -> KernReturn;
    fn IOConnectCallStructMethod(
        conn: IoObject,
        selector: u32,
        input: *const c_void,
        input_size: usize,
        output: *mut c_void,
        output_size: *mut usize,
    ) -> KernReturn;
}

unsafe extern "C" {
    static mach_task_self_: MachPort;
}

// Layout of the AppleSMC user client struct (SMCKeyData_t), 80 bytes.
#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Version {
    major: u8,
    minor: u8,
    build: u8,
    reserved: u8,
    release: u16,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct PLimitData {
    version: u16,
    length: u16,
    cpu_p_limit: u32,
    gpu_p_limit: u32,
    mem_p_limit: u32,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct KeyInfo {
    data_size: u32,
    data_type: u32,
    data_attributes: u8,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct KeyData {
    key: u32,
    vers: Version,
    p_limit_data: PLimitData,
    key_info: KeyInfo,
    result: u8,
    status: u8,
    data8: u8,
    data32: u32,
    bytes: [u8; 32],
}

const _: () = assert!(std::mem::size_of::<KeyData>() == 80);

/// Four-character SMC code (key name or data type) packed big-endian.
pub fn fourcc(s: &str) -> u32 {
    let b = s.as_bytes();
    assert!(b.len() == 4, "SMC codes are 4 characters");
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

pub fn fourcc_str(v: u32) -> String {
    v.to_be_bytes().iter().map(|&c| c as char).collect()
}

/// A raw value read from the SMC.
#[derive(Debug, Clone)]
pub struct Value {
    pub data_type: u32,
    pub bytes: Vec<u8>,
}

impl Value {
    /// Decode numeric types. Returns `None` for types we don't understand.
    pub fn as_f64(&self) -> Option<f64> {
        let b = &self.bytes;
        let be16 = || u16::from_be_bytes([b[0], b[1]]);
        Some(match fourcc_str(self.data_type).as_str() {
            "sp78" if b.len() == 2 => be16() as i16 as f64 / 256.0,
            "sp87" if b.len() == 2 => be16() as i16 as f64 / 128.0,
            "sp96" if b.len() == 2 => be16() as i16 as f64 / 64.0,
            "sp5a" if b.len() == 2 => be16() as i16 as f64 / 1024.0,
            "fp88" if b.len() == 2 => be16() as f64 / 256.0,
            "fpe2" if b.len() == 2 => be16() as f64 / 4.0,
            "ui8 " | "si8 " if b.len() == 1 => {
                if self.data_type == fourcc("si8 ") {
                    b[0] as i8 as f64
                } else {
                    b[0] as f64
                }
            }
            "ui16" if b.len() == 2 => be16() as f64,
            "si16" if b.len() == 2 => be16() as i16 as f64,
            "ui32" if b.len() == 4 => u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as f64,
            "flt " if b.len() == 4 => f32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64,
            _ => return None,
        })
    }
}

pub struct Smc {
    conn: IoObject,
}

impl Smc {
    pub fn open() -> Result<Self> {
        unsafe {
            let matching = IOServiceMatching(c"AppleSMC".as_ptr());
            // Consumes `matching`.
            let service = IOServiceGetMatchingService(0, matching);
            if service == 0 {
                bail!("AppleSMC service not found");
            }
            let mut conn = 0;
            let kr = IOServiceOpen(service, mach_task_self_, 0, &mut conn);
            IOObjectRelease(service);
            if kr != 0 {
                bail!("IOServiceOpen(AppleSMC) failed: {kr:#x}");
            }
            Ok(Self { conn })
        }
    }

    fn call(&self, input: &KeyData) -> Result<KeyData> {
        let mut output = KeyData::default();
        let mut out_size = size_of::<KeyData>();
        let kr = unsafe {
            IOConnectCallStructMethod(
                self.conn,
                KERNEL_INDEX_SMC,
                (input as *const KeyData).cast(),
                size_of::<KeyData>(),
                (&mut output as *mut KeyData).cast(),
                &mut out_size,
            )
        };
        if kr != 0 {
            bail!("SMC call failed: {kr:#x}");
        }
        if output.result != 0 {
            bail!("SMC returned error {:#x}", output.result);
        }
        Ok(output)
    }

    fn key_info(&self, key: u32) -> Result<KeyInfo> {
        let input = KeyData {
            key,
            data8: CMD_READ_KEYINFO,
            ..Default::default()
        };
        Ok(self.call(&input)?.key_info)
    }

    pub fn read(&self, key: &str) -> Result<Value> {
        self.read_code(fourcc(key))
            .with_context(|| format!("reading SMC key {key}"))
    }

    fn read_code(&self, key: u32) -> Result<Value> {
        let info = self.key_info(key)?;
        let size = (info.data_size as usize).min(32);
        let input = KeyData {
            key,
            key_info: KeyInfo {
                data_size: info.data_size,
                ..Default::default()
            },
            data8: CMD_READ_BYTES,
            ..Default::default()
        };
        let out = self.call(&input)?;
        Ok(Value {
            data_type: info.data_type,
            bytes: out.bytes[..size].to_vec(),
        })
    }

    /// Number of keys published by the SMC.
    pub fn key_count(&self) -> Result<u32> {
        let v = self.read("#KEY")?;
        Ok(u32::from_be_bytes(v.bytes[..4].try_into()?))
    }

    pub fn key_at(&self, index: u32) -> Result<String> {
        let input = KeyData {
            data8: CMD_READ_INDEX,
            data32: index,
            ..Default::default()
        };
        Ok(fourcc_str(self.call(&input)?.key))
    }

    /// All keys that decode to a number, as (key, type, value).
    pub fn numeric_keys(&self) -> Result<Vec<(String, String, f64)>> {
        let mut out = Vec::new();
        for i in 0..self.key_count()? {
            let Ok(key) = self.key_at(i) else { continue };
            let Ok(val) = self.read_code(fourcc(&key)) else {
                continue;
            };
            if let Some(n) = val.as_f64() {
                out.push((key, fourcc_str(val.data_type), n));
            }
        }
        Ok(out)
    }
}

impl Drop for Smc {
    fn drop(&mut self) {
        unsafe { IOServiceClose(self.conn) };
    }
}

/// SMC keys known to carry the CPU package/die temperature, in order of
/// preference. SMCProcessorAMD and SMCProcessor (Intel) publish TC0P; the rest
/// are fallbacks seen on other setups.
pub const CPU_TEMP_KEYS: &[&str] = &["TC0P", "TC0D", "TC0E", "TC0F", "TCXC", "TC0H", "Tp01"];

/// GPU temperature keys (SMCRadeonSensors and real Macs).
pub const GPU_TEMP_KEYS: &[&str] = &["TG0P", "TG0D", "TGDD", "TG0p"];

/// Return the first CPU temperature key that reads a plausible value.
pub fn detect_cpu_temp_key(smc: &Smc) -> Option<&'static str> {
    detect_temp_key(smc, CPU_TEMP_KEYS)
}

/// Return the first of `keys` that reads a plausible temperature.
pub fn detect_temp_key(smc: &Smc, keys: &[&'static str]) -> Option<&'static str> {
    keys.iter().copied().find(|key| {
        smc.read(key)
            .ok()
            .and_then(|v| v.as_f64())
            .is_some_and(|t| (5.0..=125.0).contains(&t))
    })
}
