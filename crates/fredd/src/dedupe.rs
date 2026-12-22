//! A strong DPU transmission splatters into the neighbouring channel and is decoded there too.
//! Messages are held for a moment so that only the strongest copy is sent. The moment is counted in
//! received samples, so with one channel, which has no neighbour to copy from, nothing is held: an
//! audio input can be silent for minutes after a message.

/// Identical messages on different channels this close together are copies.
const SAME_S: f64 = 0.5;
/// How long a message is held, in stream time: `SAME_S` plus the time a decoder may wait for more
/// samples before it can tell whether a weak copy is a message.
const HOLD_S: f64 = 1.0;

pub struct Held<T> {
    /// Stream time of the end of the message, s.
    pub at_s: f64,
    pub channel: usize,
    pub bytes: Vec<u8>,
    pub strength: f32,
    pub item: T,
}

pub struct Dedupe<T> {
    held: Vec<Held<T>>,
    hold_s: f64,
}

impl<T> Dedupe<T> {
    /// `channels`: how many channels can have a copy of the same message.
    pub fn new(channels: usize) -> Self {
        Dedupe {
            held: Vec::new(),
            hold_s: if channels > 1 {
                HOLD_S
            } else {
                f64::NEG_INFINITY
            },
        }
    }

    pub fn push(&mut self, m: Held<T>) {
        let copy = self.held.iter_mut().find(|h| {
            h.bytes == m.bytes && h.channel != m.channel && (h.at_s - m.at_s).abs() < SAME_S
        });
        match copy {
            Some(h) if m.strength > h.strength => *h = m,
            Some(_) => {}
            None => self.held.push(m),
        }
    }

    /// The messages held long enough at stream time `now_s`, oldest first.
    pub fn take(&mut self, now_s: f64) -> Vec<T> {
        let (mut out, keep): (Vec<_>, Vec<_>) = std::mem::take(&mut self.held)
            .into_iter()
            .partition(|h| now_s - h.at_s >= self.hold_s);
        self.held = keep;
        out.sort_by(|a, b| a.at_s.total_cmp(&b.at_s));
        out.into_iter().map(|h| h.item).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(at_s: f64, channel: usize, byte: u8, strength: f32) -> Held<(usize, u8)> {
        Held {
            at_s,
            channel,
            bytes: vec![byte],
            strength,
            item: (channel, byte),
        }
    }

    #[test]
    fn keeps_the_strongest_copy() {
        let mut d = Dedupe::new(2);
        d.push(m(10.0, 0, 7, -40.0));
        d.push(m(10.1, 1, 7, -20.0));
        d.push(m(10.2, 0, 8, -20.0));
        d.push(m(10.2, 1, 8, -50.0));
        assert!(d.take(10.9).is_empty());
        assert_eq!(d.take(11.5), [(1, 7), (0, 8)]);
        assert!(d.take(99.0).is_empty());
    }

    #[test]
    fn one_channel_holds_nothing() {
        let mut d = Dedupe::new(1);
        d.push(m(10.0, 0, 7, -40.0));
        d.push(m(10.2, 0, 7, -40.0));
        assert_eq!(d.take(10.2), [(0, 7), (0, 7)]);
    }

    #[test]
    fn keeps_repeats_that_are_not_copies() {
        let mut d = Dedupe::new(2);
        d.push(m(10.0, 0, 7, -20.0));
        d.push(m(10.2, 0, 7, -20.0)); // same channel
        d.push(m(10.6, 1, 7, -20.0)); // later than both by 0.4 s: a copy of the second
        d.push(m(11.5, 1, 7, -20.0)); // too late
        assert_eq!(d.take(f64::INFINITY).len(), 3);
    }
}
