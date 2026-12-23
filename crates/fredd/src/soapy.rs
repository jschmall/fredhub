//! SoapySDR input (local devices, or SoapyRemote with `driver=remote,...`).
//!
//! `libSoapySDR` is loaded at run time, so fredd has no link-time dependency on it:
//! a binary without SoapySDR installed still runs every other input.

use crate::input::{Block, Kind, Source, Tuning};
use anyhow::{bail, Context, Result};
use fredhub_core::iq::C32;
use libloading::Library;
use std::ffi::{c_char, c_double, c_int, c_long, c_longlong, c_void, CStr, CString};
use std::ptr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

const SOAPY_SDR_RX: c_int = 1;
const SOAPY_SDR_TIMEOUT: c_int = -1;
const SOAPY_SDR_STREAM_ERROR: c_int = -2;
const SOAPY_SDR_OVERFLOW: c_int = -4;

type Dev = c_void;
type Stream = c_void;

type MakeStrArgs = unsafe extern "C" fn(*const c_char) -> *mut Dev;
type LastError = unsafe extern "C" fn() -> *const c_char;
type Unmake = unsafe extern "C" fn(*mut Dev) -> c_int;
type SetDouble = unsafe extern "C" fn(*mut Dev, c_int, usize, c_double) -> c_int;
type SetFrequency = unsafe extern "C" fn(*mut Dev, c_int, usize, c_double, *const c_void) -> c_int;
type SetGainElement =
    unsafe extern "C" fn(*mut Dev, c_int, usize, *const c_char, c_double) -> c_int;
type SetGainMode = unsafe extern "C" fn(*mut Dev, c_int, usize, bool) -> c_int;
type SetupStream = unsafe extern "C" fn(
    *mut Dev,
    c_int,
    *const c_char,
    *const usize,
    usize,
    *const c_void,
) -> *mut Stream;
type ActivateStream =
    unsafe extern "C" fn(*mut Dev, *mut Stream, c_int, c_longlong, usize) -> c_int;
type ReadStream = unsafe extern "C" fn(
    *mut Dev,
    *mut Stream,
    *const *mut c_void,
    usize,
    *mut c_int,
    *mut c_longlong,
    c_long,
) -> c_int;
type DeactivateStream = unsafe extern "C" fn(*mut Dev, *mut Stream, c_int, c_longlong) -> c_int;
type CloseStream = unsafe extern "C" fn(*mut Dev, *mut Stream) -> c_int;

struct Api {
    _lib: Library,
    last_error: LastError,
    unmake: Unmake,
    read_stream: ReadStream,
    activate_stream: ActivateStream,
    deactivate_stream: DeactivateStream,
    close_stream: CloseStream,
}

/// The device handle is no longer usable (no samples for a while, or a stream error such as a
/// lost SoapyRemote connection); the caller should drop the source and reopen the device.
#[derive(Debug)]
pub struct Stalled(pub String);

impl std::fmt::Display for Stalled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SoapySDR stream lost: {}", self.0)
    }
}

impl std::error::Error for Stalled {}

/// What readStream returned while no samples arrived (for stall diagnostics).
#[derive(Debug, Default)]
struct Empty {
    timeouts: u32,
    zeros: u32,
    overflows: u32,
    errors: Vec<(c_int, u32)>,
}

pub struct SoapySource {
    api: Api,
    dev: *mut Dev,
    stream: *mut Stream,
    rate: f64,
    args: String,
    buf: Vec<C32>,
    last_samples: std::time::Instant,
    odd_returns: u32,
    overflows: Arc<AtomicU64>,
    opened: std::time::Instant,
    got_samples: bool,
    empty: Empty,
    /// Last (re)activation, and how many re-activations since samples last arrived.
    activated: std::time::Instant,
    reactivations: u32,
}

/// A stream that returns only empty reads this long gets deactivated and activated again.
/// SoapyAirspy ignores a failed airspy_start_rx in activateStream and then returns 0
/// samples forever; a second start often works.
const REACTIVATE_AFTER: std::time::Duration = std::time::Duration::from_secs(3);
const MAX_REACTIVATIONS: u32 = 3;
const STALL_AFTER: std::time::Duration = std::time::Duration::from_secs(15);
/// Right after a (re)activation SoapyRemote may report a few transient errors; later ones end the handle.
const ERROR_GRACE: std::time::Duration = std::time::Duration::from_secs(5);
/// How long one `next_block` keeps reading through empty reads before it returns (so the caller
/// can still check for a stop request and the stall logic runs).
const EMPTY_SPIN: std::time::Duration = std::time::Duration::from_millis(100);

// The device and stream handles are only used from the thread that owns the source.
unsafe impl Send for SoapySource {}

fn load() -> Result<Library> {
    let mut last = None;
    for name in ["libSoapySDR.so.0.8", "libSoapySDR.so"] {
        // SAFETY: loading the system SoapySDR library runs its initialisers, nothing else.
        match unsafe { Library::new(name) } {
            Ok(l) => return Ok(l),
            Err(e) => last = Some(e),
        }
    }
    bail!(
        "SoapySDR library not found (install libsoapysdr0.8): {}",
        last.unwrap()
    );
}

macro_rules! sym {
    ($lib:expr, $name:literal, $ty:ty) => {
        // SAFETY: the symbol type matches the SoapySDR 0.8 C API declaration.
        *unsafe { $lib.get::<$ty>(concat!($name, "\0").as_bytes()) }
            .with_context(|| format!("SoapySDR symbol {}", $name))?
    };
}

impl SoapySource {
    pub fn open(args: &str, t: &Tuning, overflows: Arc<AtomicU64>) -> Result<Self> {
        let lib = load()?;
        let make: MakeStrArgs = sym!(lib, "SoapySDRDevice_makeStrArgs", MakeStrArgs);
        let last_error: LastError = sym!(lib, "SoapySDRDevice_lastError", LastError);
        let unmake: Unmake = sym!(lib, "SoapySDRDevice_unmake", Unmake);
        let set_rate: SetDouble = sym!(lib, "SoapySDRDevice_setSampleRate", SetDouble);
        let set_freq: SetFrequency = sym!(lib, "SoapySDRDevice_setFrequency", SetFrequency);
        let set_corr: SetDouble = sym!(lib, "SoapySDRDevice_setFrequencyCorrection", SetDouble);
        let set_gain_mode: SetGainMode = sym!(lib, "SoapySDRDevice_setGainMode", SetGainMode);
        let set_gain: SetDouble = sym!(lib, "SoapySDRDevice_setGain", SetDouble);
        let set_gain_element: SetGainElement =
            sym!(lib, "SoapySDRDevice_setGainElement", SetGainElement);
        let setup_stream: SetupStream = sym!(lib, "SoapySDRDevice_setupStream", SetupStream);
        let activate: ActivateStream = sym!(lib, "SoapySDRDevice_activateStream", ActivateStream);
        let api = Api {
            last_error,
            unmake,
            read_stream: sym!(lib, "SoapySDRDevice_readStream", ReadStream),
            activate_stream: activate,
            deactivate_stream: sym!(lib, "SoapySDRDevice_deactivateStream", DeactivateStream),
            close_stream: sym!(lib, "SoapySDRDevice_closeStream", CloseStream),
            _lib: lib,
        };
        let last_error = api.last_error;
        let err = move |what: &str| -> anyhow::Error {
            // SAFETY: lastError returns a pointer to a thread-local, NUL-terminated string.
            let msg = unsafe { CStr::from_ptr(last_error()) }
                .to_string_lossy()
                .into_owned();
            anyhow::anyhow!("SoapySDR {what}: {msg}")
        };

        let cargs = CString::new(args).context("device args contain NUL")?;
        // SAFETY: plain C calls with valid pointers; every handle is checked before use.
        unsafe {
            let dev = make(cargs.as_ptr());
            if dev.is_null() {
                return Err(err("open device"));
            }
            let mut src = SoapySource {
                api,
                dev,
                stream: ptr::null_mut(),
                rate: t.sample_rate as f64,
                args: args.to_string(),
                buf: vec![C32::default(); 1 << 16],
                last_samples: std::time::Instant::now(),
                odd_returns: 0,
                overflows,
                opened: std::time::Instant::now(),
                got_samples: false,
                empty: Empty::default(),
                activated: std::time::Instant::now(),
                reactivations: 0,
            };
            if set_rate(dev, SOAPY_SDR_RX, 0, t.sample_rate as f64) != 0 {
                return Err(err("set sample rate"));
            }
            if set_freq(dev, SOAPY_SDR_RX, 0, t.center_hz as f64, ptr::null()) != 0 {
                return Err(err("set frequency"));
            }
            if t.ppm != 0 && set_corr(dev, SOAPY_SDR_RX, 0, t.ppm as f64) != 0 {
                eprintln!("fredd: device does not take a ppm correction; ignoring --ppm");
            }
            match t.gain_db {
                None => {
                    set_gain_mode(dev, SOAPY_SDR_RX, 0, true);
                }
                Some(g) => {
                    set_gain_mode(dev, SOAPY_SDR_RX, 0, false);
                    if set_gain(dev, SOAPY_SDR_RX, 0, g as f64) != 0 {
                        return Err(err("set gain"));
                    }
                }
            }
            for (name, value) in &t.gain_elements {
                let cname = CString::new(name.as_str()).context("gain element name")?;
                if set_gain_element(dev, SOAPY_SDR_RX, 0, cname.as_ptr(), *value) != 0 {
                    return Err(err(&format!("set gain element {name}")));
                }
            }
            let fmt = c"CF32";
            let chan: usize = 0;
            src.stream = setup_stream(dev, SOAPY_SDR_RX, fmt.as_ptr(), &chan, 1, ptr::null());
            if src.stream.is_null() {
                return Err(err("setup stream"));
            }
            if activate(dev, src.stream, 0, 0, 0) != 0 {
                return Err(err("activate stream"));
            }
            Ok(src)
        }
    }
}

/// The samples of one read, without values that are not numbers.
fn iq_block(buf: &[C32]) -> Vec<C32> {
    use crate::input::finite;
    let clean = |s: &C32| C32 {
        re: finite(s.re),
        im: finite(s.im),
    };
    buf.iter().map(clean).collect()
}

impl Source for SoapySource {
    fn kind(&self) -> Kind {
        Kind::Iq { rate: self.rate }
    }

    fn next_block(&mut self) -> Result<Option<Block>> {
        let mut flags: c_int = 0;
        let mut time_ns: c_longlong = 0;
        let ptrs = [self.buf.as_mut_ptr() as *mut c_void];
        // Empty reads (0 elements) are read again at once, for up to EMPTY_SPIN: over SoapyRemote
        // each one is a packet counted by the stream's flow control, and while the device starts up
        // the server sends them in bursts. Reading them slowly (fredd up to 0.6.0 slept 5 ms after
        // each) left fredd behind a growing queue of empty packets and the stream never caught up.
        let spin_start = std::time::Instant::now();
        let n = loop {
            // SAFETY: buf holds buf.len() CF32 elements (C32 is two f32 in order).
            let n = unsafe {
                (self.api.read_stream)(
                    self.dev,
                    self.stream,
                    ptrs.as_ptr(),
                    self.buf.len(),
                    &mut flags,
                    &mut time_ns,
                    1_000_000,
                )
            };
            if n == 0 && spin_start.elapsed() < EMPTY_SPIN {
                self.empty.zeros += 1;
                continue;
            }
            break n;
        };
        if n > 0 {
            if !self.got_samples {
                self.got_samples = true;
                eprintln!(
                    "fredd: SoapySDR first samples {:.1} s after opening, after {} re-activation(s) ({:?})",
                    self.opened.elapsed().as_secs_f64(),
                    self.reactivations,
                    self.empty
                );
            }
            if self.reactivations > 0 && self.got_samples {
                eprintln!(
                    "fredd: SoapySDR samples resumed after {} re-activation(s)",
                    self.reactivations
                );
            }
            self.empty = Empty::default();
            self.reactivations = 0;
            self.last_samples = std::time::Instant::now();
            return Ok(Some(Block::Iq(iq_block(&self.buf[..n as usize]))));
        }
        match n {
            SOAPY_SDR_OVERFLOW => {
                self.empty.overflows += 1;
                self.overflows.fetch_add(1, Ordering::Relaxed);
            }
            SOAPY_SDR_TIMEOUT => self.empty.timeouts += 1,
            0 => self.empty.zeros += 1,
            e if e < 0 => match self.empty.errors.iter_mut().find(|(c, _)| *c == e) {
                Some((_, k)) => *k += 1,
                None => self.empty.errors.push((e, 1)),
            },
            _ => {}
        }
        match n {
            SOAPY_SDR_OVERFLOW | SOAPY_SDR_TIMEOUT | 0 => {}
            SOAPY_SDR_STREAM_ERROR => {
                // SoapyRemote returns this when the stream socket fails (e.g. the server restarted):
                // the handle never recovers, so give it up at once.
                return Err(Stalled(format!(
                    "readStream returned stream error {n} (connection lost?)"
                ))
                .into());
            }
            e if e < 0 && self.odd_returns < 5 && self.activated.elapsed() < ERROR_GRACE => {
                // SoapyRemote may report transient errors right after activation; log a few, keep reading.
                self.odd_returns += 1;
                eprintln!("fredd: SoapySDR readStream returned {e}");
            }
            e if e < 0 => {
                return Err(Stalled(format!("readStream returned error {e}")).into());
            }
            _ => {}
        }
        if self.empty.zeros > 0
            && self.reactivations < MAX_REACTIVATIONS
            && self.last_samples.elapsed() > REACTIVATE_AFTER
            && self.activated.elapsed() > REACTIVATE_AFTER
        {
            self.reactivations += 1;
            eprintln!(
                "fredd: SoapySDR stream gives only empty reads ({:?}); re-activating it ({}/{})",
                self.empty, self.reactivations, MAX_REACTIVATIONS
            );
            // SAFETY: stream and device are valid for the lifetime of this source.
            let ret = unsafe {
                (self.api.deactivate_stream)(self.dev, self.stream, 0, 0);
                std::thread::sleep(std::time::Duration::from_millis(500));
                (self.api.activate_stream)(self.dev, self.stream, 0, 0, 0)
            };
            if ret != 0 {
                eprintln!("fredd: SoapySDR activateStream returned {ret}");
            }
            self.activated = std::time::Instant::now();
        }
        if self.last_samples.elapsed() > STALL_AFTER {
            return Err(Stalled(format!(
                "no samples for {} s after {} re-activations ({}; readStream returned {:?})",
                STALL_AFTER.as_secs(),
                self.reactivations,
                if self.got_samples {
                    "after streaming"
                } else {
                    "none since activation"
                },
                self.empty
            ))
            .into());
        }
        if n < 0 && n != SOAPY_SDR_OVERFLOW && n != SOAPY_SDR_TIMEOUT {
            // an error returned without waiting: don't spin on it
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        Ok(Some(Block::Iq(Vec::new())))
    }

    fn describe(&self) -> String {
        format!("soapy {} ({} S/s)", self.args, self.rate)
    }

    fn is_live(&self) -> bool {
        true
    }
}

impl Drop for SoapySource {
    fn drop(&mut self) {
        // SAFETY: handles were created by this source and are released once.
        unsafe {
            if !self.stream.is_null() {
                (self.api.deactivate_stream)(self.dev, self.stream, 0, 0);
                (self.api.close_stream)(self.dev, self.stream);
            }
            (self.api.unmake)(self.dev);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_iq_samples_read_as_zero() {
        let c = |re, im| C32 { re, im };
        let got = iq_block(&[
            c(0.5, f32::NAN),
            c(f32::INFINITY, -0.5),
            c(f32::NEG_INFINITY, 0.25),
        ]);
        let got: Vec<_> = got.iter().map(|s| (s.re, s.im)).collect();
        assert_eq!(got, [(0.5, 0.0), (0.0, -0.5), (0.0, 0.25)]);
    }
}
