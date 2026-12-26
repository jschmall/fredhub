//! The SDR's center frequency when `FREDD_CENTER` is not set: every enabled channel inside the
//! capture and none on the SDR's DC spike (the false carrier many SDRs show at their center).

use crate::itc;

/// The usual distance of the center below the channel.
const BELOW_HZ: i64 = 200_000;
/// A channel this close to the center would sit on the DC spike.
const DC_GUARD_HZ: i64 = 25_000;
/// Room kept free at each edge of the capture (the limits the channel filters check too).
const EDGE_HZ: i64 = 10_000;
const ITC_EDGE_HZ: i64 = 12_500;

/// What one fredd listens to.
#[derive(Debug, Clone, Default)]
pub struct Channels {
    /// EOT channel, when enabled.
    pub eot: Option<u32>,
    /// HOT channel, when enabled.
    pub hot: Option<u32>,
    /// DPU channels, then probes.
    pub extra: Vec<u32>,
    /// ITC channels (stand alone).
    pub itc: Vec<u32>,
}

impl Channels {
    fn all(&self) -> impl Iterator<Item = i64> + '_ {
        self.eot
            .iter()
            .chain(&self.hot)
            .chain(&self.extra)
            .chain(&self.itc)
            .map(|&f| f as i64)
    }

    /// Lowest and highest channel.
    fn span(&self) -> (i64, i64) {
        let lo = self.all().min().unwrap_or(0);
        (lo, self.all().max().unwrap_or(0))
    }

    fn edge_hz(&self) -> i64 {
        if self.itc.is_empty() {
            EDGE_HZ
        } else {
            ITC_EDGE_HZ
        }
    }

    fn fits(&self, center: i64, rate: f64) -> bool {
        let reach = rate / 2.0 - self.edge_hz() as f64;
        self.all().all(|f| ((f - center).abs() as f64) < reach)
    }

    fn clear_of_dc(&self, center: i64) -> bool {
        self.all().all(|f| (f - center).abs() >= DC_GUARD_HZ)
    }

    /// The center for these channels at `rate` S/s.
    ///
    /// First choice: 200 kHz below the channel (EOT or HOT, else the first DPU/probe channel),
    /// midway between EOT and HOT when both are on, 221.05625 MHz for ITC. If a channel is then
    /// outside the capture or on the DC spike: the clear place nearest the middle of all
    /// channels. If no place is clear, one that at least has every channel in the capture; if the
    /// channels do not fit at all, the first choice ([`Channels::check`] says why it fails).
    pub fn auto_center(&self, rate: f64) -> u32 {
        let first = match (self.eot, self.hot) {
            _ if !self.itc.is_empty() => itc::DEFAULT_CENTER as i64,
            (Some(e), Some(h)) => (e as i64 + h as i64) / 2,
            (Some(f), None) | (None, Some(f)) => f as i64 - BELOW_HZ,
            (None, None) => self.extra.first().map_or(0, |&f| f as i64) - BELOW_HZ,
        };
        let good = |c: i64| self.fits(c, rate) && self.clear_of_dc(c);
        let (lo, hi) = self.span();
        let mid = (lo + hi) / 2;
        let steps = (rate / 2.0) as i64 / DC_GUARD_HZ;
        std::iter::once(first)
            .chain((0..=steps).flat_map(|k| [mid - k * DC_GUARD_HZ, mid + k * DC_GUARD_HZ]))
            .find(|&c| good(c))
            .or_else(|| [first, mid].into_iter().find(|&c| self.fits(c, rate)))
            .unwrap_or(first)
            .clamp(0, u32::MAX as i64) as u32
    }

    /// For an automatic center: an error in plain words when the channels do not fit one SDR.
    pub fn check(&self, center: u32, rate: f64) -> Result<(), String> {
        if self.fits(center as i64, rate) {
            return Ok(());
        }
        let (lo, hi) = self.span();
        let mhz = |f: i64| format!("{:.4}", f as f64 / 1e6);
        let need = ((hi - lo + 2 * self.edge_hz()) as f64 / 1e5).ceil() / 10.0;
        let what = format!(
            "the enabled channels ({}-{} MHz) do not fit one SDR at {} MS/s; they need at least {need:.1} MS/s",
            mhz(lo),
            mhz(hi),
            rate / 1e6
        );
        Err(
            if !self.itc.is_empty() && rate >= itc::DEFAULT_RATE as f64 {
                format!("{what}. List fewer channels in FREDD_ITC_CHANNELS, or split them over two fredd services")
            } else if !self.itc.is_empty() {
                format!(
                "{what}. Set FREDD_SAMPLE_RATE to {} for this fredd, or remove the line: that is the default for itc \
                 (other rates must be a multiple of 48000). Or list fewer channels in FREDD_ITC_CHANNELS",
                itc::DEFAULT_RATE
            )
            } else {
                format!(
                "{what}. With RTL-SDR dongles, use one dongle and one fredd service per band: EOT with the 457 MHz \
                 DPU channels, HOT with the 452 MHz ones. With a wideband SDR, raise FREDD_SAMPLE_RATE (Airspy Mini \
                 6000000, Airspy R2 10000000)"
            )
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EOT: u32 = 457_937_500;
    const HOT: u32 = 452_937_500;
    const DPU457: [u32; 2] = [457_925_000, 457_950_000];
    const DPU452: [u32; 2] = [452_925_000, 452_950_000];
    const RTL_RATES: [f64; 3] = [960e3, 1.024e6, 2.4e6];

    fn chans(eot: bool, hot: bool, extra: &[u32]) -> Channels {
        Channels {
            eot: eot.then_some(EOT),
            hot: hot.then_some(HOT),
            extra: extra.to_vec(),
            itc: Vec::new(),
        }
    }

    fn itc_chans(list: &str) -> Channels {
        Channels {
            itc: list.split(',').map(|s| s.trim().parse().unwrap()).collect(),
            ..Default::default()
        }
    }

    /// The automatic center, after making sure that every channel is received well there.
    fn good(c: &Channels, rate: f64) -> u32 {
        let center = c.auto_center(rate);
        assert_eq!(c.check(center, rate), Ok(()), "{c:?} at {rate}");
        assert!(c.clear_of_dc(center as i64), "{c:?} at {rate}: {center}");
        center
    }

    #[test]
    fn one_dongle_per_band() {
        for rate in RTL_RATES {
            for (c, want) in [
                (chans(true, false, &[]), 457_737_500),
                (chans(true, false, &DPU457), 457_737_500),
                (chans(false, true, &[]), 452_737_500),
                (chans(false, true, &DPU452), 452_737_500),
                // DPU only (FREDD_PROTOCOLS empty)
                (chans(false, false, &DPU457), 457_725_000),
                (chans(false, false, &DPU452), 452_725_000),
                (chans(false, false, &DPU457[1..]), 457_750_000),
            ] {
                assert_eq!(good(&c, rate), want, "{c:?} at {rate}");
            }
        }
    }

    #[test]
    fn itc_default_channels() {
        let c = itc_chans(itc::DEFAULT_CHANNELS);
        assert_eq!(good(&c, itc::DEFAULT_RATE as f64), 221_056_250);
    }

    #[test]
    fn itc_other_channels() {
        // 221.0625 MHz would be 6 kHz from the usual center
        let c = itc_chans(&format!("{},221062500", itc::DEFAULT_CHANNELS));
        assert_eq!(good(&c, 2.4e6), 220_937_500);
        // a few channels at a low rate; their middle is a channel itself
        let c = itc_chans("220112500,220437500,220762500");
        assert_eq!(good(&c, 960e3), 220_412_500);
    }

    #[test]
    fn wideband_sdr() {
        let all: Vec<u32> = DPU457.into_iter().chain(DPU452).collect();
        for (c, want) in [
            (chans(true, true, &[]), 455_437_500),
            (chans(true, true, &all), 455_437_500),
            // both bands, but not both EOT and HOT: 200 kHz below one channel misses the other band
            (chans(false, false, &all), 455_437_500),
            (chans(true, false, &DPU452), 455_431_250),
            (chans(false, true, &DPU457), 455_443_750),
        ] {
            assert_eq!(good(&c, 6e6), want, "{c:?}");
            good(&c, 10e6);
        }
    }

    #[test]
    fn probe_away_from_the_usual_center() {
        // a probe on the usual center, and one below its reach
        assert_eq!(
            good(&chans(true, false, &[457_737_500]), 960e3),
            457_837_500
        );
        assert_eq!(
            good(&chans(true, false, &[457_200_000]), 960e3),
            457_568_750
        );
    }

    #[test]
    fn both_bands_do_not_fit_an_rtl() {
        for rate in RTL_RATES {
            for c in [
                chans(true, true, &[]),
                chans(true, true, &DPU457),
                chans(true, false, &DPU452),
                chans(false, false, &[DPU457[0], DPU452[0]]),
            ] {
                let e = c.check(c.auto_center(rate), rate).unwrap_err();
                assert!(
                    e.contains("one dongle and one fredd service per band"),
                    "{e}"
                );
                assert!(e.contains("at least 5.1 MS/s"), "{e}");
            }
        }
    }

    #[test]
    fn itc_at_a_low_rate_names_the_setting() {
        let c = itc_chans(itc::DEFAULT_CHANNELS);
        let e = c.check(c.auto_center(960e3), 960e3).unwrap_err();
        assert!(e.contains("FREDD_SAMPLE_RATE to 2400000"), "{e}");
        // at the default rate already, the list is what has to change
        let c = itc_chans("217600000,221762500");
        let e = c.check(c.auto_center(2.4e6), 2.4e6).unwrap_err();
        assert!(
            e.contains("fewer channels") && !e.contains("SAMPLE_RATE"),
            "{e}"
        );
    }

    /// One setting of the example compose file: key, value, commented out.
    type Setting = (String, String, bool);

    /// The fredd services of docker-compose.example.yml, also those commented out as a whole.
    fn example_services() -> Vec<(String, Vec<Setting>)> {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../docker-compose.example.yml"
        );
        let text = std::fs::read_to_string(path).unwrap();
        let mut out: Vec<(String, Vec<Setting>)> = Vec::new();
        for line in text.lines() {
            // a service that is commented out as a whole has "  # " before every line
            let body = match line.strip_prefix("  # ") {
                Some(b) => format!("  {b}"),
                None => line.to_string(),
            };
            let name = body.strip_prefix("  ").and_then(|s| s.strip_suffix(':'));
            if let Some(n) = name.filter(|n| !n.contains([' ', '#'])) {
                out.push((n.to_string(), Vec::new()));
                continue;
            }
            let t = body.trim_start();
            let (off, t) = match t.strip_prefix("# ") {
                Some(t) => (true, t),
                _ => (false, t),
            };
            let Some((key, rest)) = t.split_once(": \"") else {
                continue;
            };
            if let (true, Some((_, vars))) = (key.starts_with("FREDD_"), out.last_mut()) {
                let value = rest.split('"').next().unwrap();
                // "${NAME:-value}": the value without a .env file
                let value = value
                    .strip_prefix("${")
                    .and_then(|v| v.strip_suffix('}')?.split_once(":-"))
                    .map_or(value, |(_, default)| default)
                    .to_string();
                vars.push((key.to_string(), value, off));
            }
        }
        out.retain(|(n, _)| n.starts_with("fredd"));
        out
    }

    /// Each name in .env.example is one that docker-compose.example.yml reads.
    #[test]
    fn example_env_names_are_in_the_compose_file() {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
        let compose =
            std::fs::read_to_string(format!("{root}/docker-compose.example.yml")).unwrap();
        let env = std::fs::read_to_string(format!("{root}/.env.example")).unwrap();
        let names: Vec<&str> = env
            .lines()
            .map(|l| l.strip_prefix("# ").unwrap_or(l))
            .filter_map(|l| l.split_once('='))
            .map(|(name, _)| name)
            .filter(|n| n.starts_with("FRED") && !n.contains(' '))
            .collect();
        assert!(names.len() >= 11, "{names:?}");
        for n in names {
            assert!(compose.contains(&format!("${{{n}:-")), "{n}");
        }
    }

    #[test]
    fn example_compose_shows_the_automatic_values() {
        let services = example_services();
        let names: Vec<&str> = services.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(
            names,
            [
                "fredd-eot",
                "fredd-hot",
                "fredd-itc",
                "fredd",
                "fredd-airband"
            ]
        );
        for (name, vars) in &services {
            let get = |k: &str| vars.iter().find(|v| v.0 == k);
            let on = |k: &str| get(k).filter(|v| !v.2).map_or("", |v| v.1.as_str());
            assert_eq!(on("FREDD_ENABLED"), "true", "{name}");
            if on("FREDD_INPUT").starts_with("udp:") {
                continue; // audio: no SDR settings
            }
            let protocols: Vec<&str> = on("FREDD_PROTOCOLS").split(',').collect();
            let is_itc = protocols == ["itc"];
            let mut c = chans(protocols.contains(&"eot"), protocols.contains(&"hot"), &[]);
            if is_itc {
                let (_, list, off) = get("FREDD_ITC_CHANNELS").unwrap();
                assert!(off);
                assert_eq!(list, itc::DEFAULT_CHANNELS);
                c = itc_chans(list);
            } else {
                c.extra = on("FREDD_DPU")
                    .split(',')
                    .map(|s| s.parse().unwrap())
                    .collect();
            }
            let (_, rate, rate_off) = get("FREDD_SAMPLE_RATE").unwrap();
            if *rate_off {
                assert_eq!(rate, &crate::default_rate(is_itc).to_string(), "{name}");
            }
            let (_, center, center_off) = get("FREDD_CENTER").unwrap();
            assert!(center_off, "{name}: FREDD_CENTER must be commented out");
            let auto = good(&c, rate.parse().unwrap());
            assert_eq!(center, &auto.to_string(), "{name}");
        }
    }
}
