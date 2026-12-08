//! Choosing an RTL-SDR dongle for `rtlsdr:` inputs.
//!
//! `rtl_sdr -d VALUE` treats a number below the device count as a device index before it tries
//! serial numbers, so a dongle whose serial is "01" could open as index 1. fredd therefore
//! resolves the selection itself and always passes an index:
//! `rtlsdr:SERIAL` and `rtlsdr:serial=SERIAL` match the serial exactly (never as an index),
//! `rtlsdr:index=N` picks by position, and a bare `rtlsdr` means index 0.

use anyhow::{bail, Context, Result};
use libloading::Library;
use std::ffi::{c_char, c_int, CStr};

#[derive(Debug, Clone, PartialEq)]
pub enum Select {
    Index(u32),
    Serial(String),
}

impl Select {
    pub fn parse(arg: &str) -> Result<Select> {
        let arg = arg.trim();
        if arg.is_empty() {
            return Ok(Select::Index(0));
        }
        if let Some(n) = arg.strip_prefix("index=") {
            return Ok(Select::Index(n.trim().parse().with_context(|| {
                format!("rtlsdr:index={n}: the index must be a whole number")
            })?));
        }
        let serial = arg.strip_prefix("serial=").unwrap_or(arg).trim();
        anyhow::ensure!(!serial.is_empty(), "rtlsdr:serial= needs a serial number");
        Ok(Select::Serial(serial.to_string()))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Dongle {
    pub index: u32,
    pub product: String,
    /// `None` when the USB strings could not be read (for example no permission).
    pub serial: Option<String>,
}

fn list_text(devs: &[Dongle]) -> String {
    if devs.is_empty() {
        return "no RTL-SDR dongle found".into();
    }
    devs.iter()
        .map(|d| {
            format!(
                "index {} = serial {} ({})",
                d.index,
                d.serial.as_deref().unwrap_or("?"),
                d.product
            )
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// The device index for `sel`, or an error that lists the dongles found.
pub fn resolve(sel: &Select, devs: &[Dongle]) -> Result<u32> {
    match sel {
        Select::Index(i) => {
            if !devs.iter().any(|d| d.index == *i) {
                bail!("no RTL-SDR dongle at index {i}: {}", list_text(devs));
            }
            Ok(*i)
        }
        Select::Serial(s) => {
            let hits: Vec<&Dongle> = devs
                .iter()
                .filter(|d| d.serial.as_deref() == Some(s.as_str()))
                .collect();
            match hits.as_slice() {
                [d] => Ok(d.index),
                [] => {
                    let hint = match s.parse::<u32>() {
                        Ok(n) => format!(" (to pick by position use rtlsdr:index={n})"),
                        Err(_) => String::new(),
                    };
                    bail!(
                        "no RTL-SDR dongle has serial number '{s}'{hint}: {}",
                        list_text(devs)
                    )
                }
                _ => bail!(
                    "{} RTL-SDR dongles have serial number '{s}'; give each a unique serial \
                     (rtl_eeprom -d INDEX -s NEW) or use rtlsdr:index=N: {}",
                    hits.len(),
                    list_text(devs)
                ),
            }
        }
    }
}

/// Text for the start-up log: every dongle found, and the one chosen.
pub fn describe(devs: &[Dongle], chosen: u32) -> String {
    format!("{}; using index {chosen}", list_text(devs))
}

type Count = unsafe extern "C" fn() -> u32;
type Strings = unsafe extern "C" fn(u32, *mut c_char, *mut c_char, *mut c_char) -> c_int;

/// The dongles librtlsdr sees, in its index order. Reading the USB strings opens each device
/// briefly without claiming it (as `rtl_sdr` itself does at start), so dongles other programs
/// are streaming from are not disturbed.
pub fn list() -> Result<Vec<Dongle>> {
    let lib = ["librtlsdr.so.0", "librtlsdr.so"]
        .iter()
        .find_map(|n| unsafe { Library::new(n) }.ok())
        .context("cannot load librtlsdr (librtlsdr.so.0)")?;
    let (count, strings) = unsafe {
        (
            *lib.get::<Count>(b"rtlsdr_get_device_count\0")?,
            *lib.get::<Strings>(b"rtlsdr_get_device_usb_strings\0")?,
        )
    };
    let n = unsafe { count() };
    let mut out = Vec::new();
    for index in 0..n {
        let (mut m, mut p, mut s) = ([0 as c_char; 256], [0 as c_char; 256], [0 as c_char; 256]);
        let r = unsafe { strings(index, m.as_mut_ptr(), p.as_mut_ptr(), s.as_mut_ptr()) };
        let text = |b: &[c_char; 256]| {
            unsafe { CStr::from_ptr(b.as_ptr()) }
                .to_string_lossy()
                .trim()
                .to_string()
        };
        out.push(Dongle {
            index,
            product: if r == 0 {
                format!("{} {}", text(&m), text(&p)).trim().to_string()
            } else {
                "USB strings unreadable".into()
            },
            serial: (r == 0).then(|| text(&s)),
        });
    }
    drop(lib);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn devs() -> Vec<Dongle> {
        let d = |i, s: &str| Dongle {
            index: i,
            product: "RTLSDRBlog Blog V4".into(),
            serial: Some(s.into()),
        };
        vec![
            d(0, "16"),
            d(1, "04"),
            d(2, "01"),
            d(3, "00000001"),
            d(4, "00000001"),
        ]
    }

    #[test]
    fn parse_forms() {
        assert_eq!(Select::parse("").unwrap(), Select::Index(0));
        assert_eq!(Select::parse("index=2").unwrap(), Select::Index(2));
        assert_eq!(Select::parse("01").unwrap(), Select::Serial("01".into()));
        assert_eq!(
            Select::parse("serial=01").unwrap(),
            Select::Serial("01".into())
        );
        assert!(Select::parse("index=x").is_err());
        assert!(Select::parse("serial=").is_err());
    }

    #[test]
    fn numeric_serial_is_never_an_index() {
        let d = devs();
        // serial "01" is the dongle at index 2, not index 1
        assert_eq!(resolve(&Select::Serial("01".into()), &d).unwrap(), 2);
        assert_eq!(resolve(&Select::Serial("16".into()), &d).unwrap(), 0);
        assert_eq!(resolve(&Select::Index(1), &d).unwrap(), 1);
        // "1" matches no serial: no fallback to index 1 (nor prefix/suffix matching)
        let e = resolve(&Select::Serial("1".into()), &d)
            .unwrap_err()
            .to_string();
        assert!(e.contains("no RTL-SDR dongle has serial number '1'"), "{e}");
        assert!(e.contains("rtlsdr:index=1"), "{e}");
        assert!(e.contains("index 2 = serial 01"), "{e}");
    }

    #[test]
    fn duplicate_and_missing() {
        let d = devs();
        let e = resolve(&Select::Serial("00000001".into()), &d)
            .unwrap_err()
            .to_string();
        assert!(
            e.contains("2 RTL-SDR dongles have serial number '00000001'"),
            "{e}"
        );
        assert!(resolve(&Select::Index(9), &d).is_err());
        let e = resolve(&Select::Index(0), &[]).unwrap_err().to_string();
        assert!(e.contains("no RTL-SDR dongle found"), "{e}");
        assert_eq!(
            describe(&d[..1], 0),
            "index 0 = serial 16 (RTLSDRBlog Blog V4); using index 0"
        );
    }
}
