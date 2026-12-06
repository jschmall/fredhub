//! Saves the demodulated audio of each transmission on a channel to a WAV file, for
//! inspecting unknown traffic and collecting real-world test fixtures.
//!
//! A transmission starts when the channel power rises `threshold_db` over the noise floor
//! (a slow average of the power while idle) and ends after `HANG_S` below it. Each channel
//! keeps its newest `max_files` recordings: older ones (also from earlier runs) are deleted.

use std::collections::VecDeque;
use std::path::PathBuf;

const PRE_S: f64 = 0.3;
const HANG_S: f64 = 0.5;
const MAX_S: f64 = 15.0;
/// Audio to see before trusting the floor (SDR streams often start with a few odd blocks).
const WARMUP_S: f64 = 2.0;
/// Noise-floor time constants while idle.
const FLOOR_UP_S: f64 = 10.0;
const FLOOR_DOWN_S: f64 = 0.5;

pub struct Recorder {
    dir: PathBuf,
    prefix: String,
    rate: f64,
    threshold_db: f32,
    floor_db: Option<f32>,
    pre: VecDeque<f32>,
    rec: Option<Vec<f32>>,
    quiet: usize,
    peak_db: f32,
    max_files: usize,
    /// This channel's recordings, oldest first.
    files: VecDeque<PathBuf>,
    warmup: usize,
}

impl Recorder {
    pub fn new(dir: PathBuf, prefix: String, rate: f64, threshold_db: f32, max_files: u32) -> Self {
        // recordings from earlier runs count towards the limit (names sort by time)
        let mut old: Vec<PathBuf> = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with(&format!("{prefix}-")) && n.ends_with(".wav"))
            })
            .collect();
        old.sort();
        Recorder {
            dir,
            prefix,
            rate,
            threshold_db,
            floor_db: None,
            pre: VecDeque::new(),
            rec: None,
            quiet: 0,
            peak_db: -200.0,
            max_files: max_files as usize,
            files: old.into(),
            warmup: (WARMUP_S * rate) as usize,
        }
    }

    /// Smoothing factor for a block of `n` samples and time constant `tau` seconds.
    fn alpha(&self, n: usize, tau: f64) -> f32 {
        (1.0 - (-(n as f64) / (tau * self.rate)).exp()) as f32
    }

    /// Feed one block of channel audio with the channel power at its end.
    pub fn push(&mut self, audio: &[f32], power_db: f32) {
        if self.max_files == 0 || audio.is_empty() {
            return;
        }
        let floor = *self.floor_db.get_or_insert(power_db);
        if self.warmup > 0 {
            self.warmup = self.warmup.saturating_sub(audio.len());
            self.floor_db = Some(floor + (power_db - floor) * self.alpha(audio.len(), 0.2));
            return;
        }
        let keyed = power_db > floor + self.threshold_db;
        match &mut self.rec {
            None => {
                // the floor falls quickly but rises slowly, so a carrier's ramp-up is not absorbed
                let tau = if power_db < floor {
                    FLOOR_DOWN_S
                } else {
                    FLOOR_UP_S
                };
                self.floor_db = Some(floor + (power_db - floor) * self.alpha(audio.len(), tau));
                if keyed {
                    let mut buf: Vec<f32> = self.pre.drain(..).collect();
                    buf.extend_from_slice(audio);
                    self.rec = Some(buf);
                    self.quiet = 0;
                    self.peak_db = power_db;
                } else {
                    self.pre.extend(audio);
                    let keep = (PRE_S * self.rate) as usize;
                    while self.pre.len() > keep {
                        self.pre.pop_front();
                    }
                }
            }
            Some(buf) => {
                buf.extend_from_slice(audio);
                self.peak_db = self.peak_db.max(power_db);
                self.quiet = if keyed { 0 } else { self.quiet + audio.len() };
                let full = buf.len() as f64 >= MAX_S * self.rate;
                if self.quiet as f64 >= HANG_S * self.rate || full {
                    let buf = self.rec.take().unwrap();
                    self.write(&buf, floor);
                    if full && keyed {
                        // a carrier that stays up is the new floor, not a transmission
                        self.floor_db = Some(power_db);
                    }
                }
            }
        }
    }

    fn write(&mut self, buf: &[f32], floor: f32) {
        let name = format!(
            "{}-{}-{:+.0}dB.wav",
            self.prefix,
            chrono::Utc::now().format("%Y%m%dT%H%M%S%.3fZ"),
            self.peak_db - floor
        );
        let path = self.dir.join(name);
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: self.rate.round() as u32,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let res = (|| -> Result<(), hound::Error> {
            let mut w = hound::WavWriter::create(&path, spec)?;
            for &x in buf {
                w.write_sample((x * 0.5 * 32767.0).clamp(-32768.0, 32767.0) as i16)?;
            }
            w.finalize()
        })();
        match res {
            Ok(()) => {
                eprintln!(
                    "fredd: recorded {} ({:.1} s, peak {:+.0} dB over floor)",
                    path.display(),
                    buf.len() as f64 / self.rate,
                    self.peak_db - floor,
                );
                self.files.push_back(path);
                while self.files.len() > self.max_files {
                    if let Some(old) = self.files.pop_front() {
                        let _ = std::fs::remove_file(&old);
                    }
                }
            }
            Err(e) => eprintln!("fredd: cannot write {}: {e}", path.display()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_one_file_per_transmission() {
        let dir = std::env::temp_dir().join(format!("fredd-rec-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut r = Recorder::new(dir.clone(), "hot-452937500".into(), 48_000.0, 10.0, 3);
        let block = vec![0.1f32; 48]; // 1 ms, like small SDR blocks
        let feed = |r: &mut Recorder, db: f32, blocks: usize| {
            for _ in 0..blocks {
                r.push(&block, db);
            }
        };
        feed(&mut r, -120.0, 30); // odd start-up blocks
        feed(&mut r, -80.0, 3000); // warm-up + idle
        for k in 0..30 {
            feed(&mut r, -80.0 + k as f32 * 0.4, 1); // 30 ms ramp to +12 dB
        }
        feed(&mut r, -68.0, 470); // ~0.5 s carrier
        feed(&mut r, -80.0, 1000); // hang time passes -> file 1
        feed(&mut r, -79.0, 1000); // small wiggle: no file
        feed(&mut r, -55.0, 200);
        feed(&mut r, -80.0, 600); // file 2
        let mut files: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        files.sort();
        assert_eq!(files.len(), 2, "{files:?}");
        // a carrier that never drops: one 15 s file, then quiet
        feed(&mut r, -50.0, 30_000);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 3);
        let rd = hound::WavReader::open(&files[0]).unwrap();
        assert_eq!(rd.spec().sample_rate, 48_000);
        // pre-roll 0.3 s + 0.5 s carrier + 0.5 s hang
        let secs = rd.duration() as f64 / 48_000.0;
        assert!((1.25..1.45).contains(&secs), "{secs}");
        assert!(files[0].to_str().unwrap().contains("hot-452937500-"));
        // one more transmission: the limit (3) keeps the newest files, the first is deleted
        feed(&mut r, -50.0, 3_000);
        feed(&mut r, -30.0, 300);
        feed(&mut r, -50.0, 1_000);
        let mut now: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        now.sort();
        assert_eq!(now.len(), 3, "{now:?}");
        assert!(!now.contains(&files[0]), "{now:?}");
        assert!(now.contains(&files[1]), "{now:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
