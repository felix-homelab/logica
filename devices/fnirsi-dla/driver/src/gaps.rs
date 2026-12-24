//! Counts the times a stream's pieces came further apart than the reads that wait can hold.
//!
//! The bench tool's measure (`examples/dla_fw.rs`, `usb3 relay`): a gap longer than the time in
//! hand says that the reads may have run out, so that the analyser had to wait. It is taken
//! between two pieces as the reading thread gets them, so what that thread does with a piece is
//! part of it.

/// The fastest the relay has been measured to pass the stream on, in bytes a second
/// (`firmware/usb3-research.md`): at this rate the waiting reads are used up soonest.
pub const RELAY_BEST: f64 = 268e6;

/// The gaps of one stream.
#[derive(Debug, Default)]
pub struct Gaps {
    reads_waiting: usize,
    last: Option<f64>,
    /// How many gaps were longer than the time in hand.
    pub over: u64,
    /// Those gaps together, in seconds.
    pub over_seconds: f64,
    /// The longest gap of all, in seconds.
    pub longest: f64,
}

impl Gaps {
    pub fn new(reads_waiting: usize) -> Self {
        Self { reads_waiting, ..Self::default() }
    }

    /// How long `reads_waiting` reads of `bytes` each last at [`RELAY_BEST`], in seconds.
    #[allow(clippy::cast_precision_loss)]
    pub fn in_hand(&self, bytes: usize) -> f64 {
        (self.reads_waiting * bytes) as f64 / RELAY_BEST
    }

    /// A piece of `bytes` came `seconds` after the stream began. The first piece ends no gap.
    pub fn arrived(&mut self, seconds: f64, bytes: usize) {
        if let Some(last) = self.last.replace(seconds) {
            let gap = seconds - last;
            self.longest = self.longest.max(gap);
            if gap > self.in_hand(bytes) {
                self.over += 1;
                self.over_seconds += gap;
            }
        }
    }
}

impl std::fmt::Display for Gaps {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            out,
            "{} gaps longer than the time in hand, {:.3} s together; the longest gap {:.2} ms",
            self.over,
            self.over_seconds,
            self.longest * 1e3
        )
    }
}

#[cfg(test)]
mod tests {
    use super::Gaps;

    /// The time 32 reads of 4 KiB last: about 0.49 ms.
    const PIECE: usize = 4096;

    fn run(times: impl IntoIterator<Item = f64>) -> Gaps {
        let mut gaps = Gaps::new(32);
        for time in times {
            gaps.arrived(time, PIECE);
        }
        gaps
    }

    #[test]
    fn a_steady_stream_has_no_gap_over() {
        // the first piece is late, which is no gap
        let gaps = run((0..100).map(|n| 0.5 + f64::from(n) * 16e-6));
        assert_eq!((gaps.over, gaps.over_seconds), (0, 0.0));
        assert!((gaps.longest - 16e-6).abs() < 1e-9);
        assert!((gaps.in_hand(PIECE) - 0.000_489).abs() < 1e-6);
    }

    #[test]
    fn one_long_gap_is_counted_with_its_length() {
        let gaps = run([0.0, 16e-6, 0.040_016, 0.040_032]);
        assert_eq!(gaps.over, 1);
        assert!((gaps.over_seconds - 0.040).abs() < 1e-9);
        assert!((gaps.longest - 0.040).abs() < 1e-9);
        assert!(gaps.to_string().starts_with("1 gaps longer"));
    }

    #[test]
    fn many_short_gaps_under_the_time_in_hand_are_not_counted_and_over_it_each_is() {
        let under = run((0..1000).map(|n| f64::from(n) * 400e-6));
        assert_eq!(under.over, 0);
        let over = run((0..1001).map(|n| f64::from(n) * 600e-6));
        assert_eq!(over.over, 1000);
        assert!((over.over_seconds - 0.6).abs() < 1e-9);
        // more reads waiting hold the same gaps
        let mut more = Gaps::new(256);
        (0..1000).for_each(|n| more.arrived(f64::from(n) * 600e-6, PIECE));
        assert_eq!(more.over, 0);
    }
}
