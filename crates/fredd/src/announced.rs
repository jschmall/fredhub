//! ITC channels that base stations name in their beacons: the base's own (local) channel and its
//! channel list. Used to decode more channels (`FREDD_ITC_ADD_CHANNELS`) and to report the named
//! channels that this fredd does not decode.

use fredhub_core::itc::link::{channel_hz, Beacon};
use std::collections::BTreeMap;

/// The ITC channel numbers: 217.6125 to 221.9875 MHz.
const NUMBERS: std::ops::RangeInclusive<u8> = 1..=176;
/// Beacons that must name a channel before it counts. One bad beacon can pass its CRC-16.
const MIN_BEACONS: u32 = 2;

/// How often each channel was named.
#[derive(Default)]
pub struct Announced {
    count: BTreeMap<u8, u32>,
}

impl Announced {
    /// Count one beacon. Returns the channels (Hz) that it makes count now, each only once.
    pub fn beacon(&mut self, b: &Beacon) -> Vec<u64> {
        let mut named = b.channels.v.clone();
        named.push(b.local_channel.v);
        named.sort_unstable();
        named.dedup();
        named.retain(|n| NUMBERS.contains(n));
        let mut new = Vec::new();
        for n in named {
            let c = self.count.entry(n).or_default();
            *c = c.saturating_add(1);
            if *c == MIN_BEACONS {
                new.push(channel_hz(n as u32));
            }
        }
        new
    }

    /// The channels (Hz) named often enough, in order of frequency.
    pub fn channels_hz(&self) -> impl Iterator<Item = u64> + '_ {
        self.count
            .iter()
            .filter(|(_, &c)| c >= MIN_BEACONS)
            .map(|(&n, _)| channel_hz(n as u32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fredhub_core::itc::link::{parse, Message};

    /// A made-up beacon.
    fn beacon(local: u8, list: &[u8]) -> Beacon {
        let mut p = vec![0x88, 0xaa, 0x00, 0x01];
        p.extend(24_000_000i32.to_be_bytes());
        p.extend((-72_000_000i32).to_be_bytes());
        p.extend([local, 1, 5, (list.len() as u8) << 3]);
        p.extend(list);
        p.extend([0, 0, 0x28]);
        match parse(2, &p) {
            Message::Beacon(b) => b,
            m => panic!("{m:?}"),
        }
    }

    #[test]
    fn a_channel_counts_from_the_second_beacon_and_only_once() {
        let mut a = Announced::default();
        assert!(a.beacon(&beacon(154, &[127, 113])).is_empty());
        assert_eq!(a.channels_hz().count(), 0);
        // another base with the same list: its own channel is named for the first time
        assert_eq!(
            a.beacon(&beacon(165, &[127, 113])),
            [220_412_500, 220_762_500]
        );
        assert_eq!(a.beacon(&beacon(154, &[127, 113])), [221_437_500]);
        assert!(a.beacon(&beacon(154, &[127, 113])).is_empty());
        assert_eq!(
            a.channels_hz().collect::<Vec<_>>(),
            [220_412_500, 220_762_500, 221_437_500]
        );
    }

    #[test]
    fn one_beacon_names_a_channel_once_and_bad_numbers_are_ignored() {
        let mut a = Announced::default();
        assert!(a.beacon(&beacon(113, &[113, 113, 0, 177, 255])).is_empty());
        assert_eq!(a.beacon(&beacon(113, &[0, 177, 255])), [220_412_500]);
        assert_eq!(a.channels_hz().collect::<Vec<_>>(), [220_412_500]);
    }
}
