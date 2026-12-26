//! Robustness of what is read from the device: random and damaged replies and streams never
//! panic, and a reply is only accepted when its bytes say what was asked for.
//!
//! Everything is deterministic: a case is a seed. A failing case prints it.
//!
//! Environment: `LOGICA_FUZZ_ITERS` (default 2000), `LOGICA_FUZZ_SEED` (default 1),
//! `LOGICA_FUZZ_SECONDS` (run for this long instead).

use std::time::{Duration, Instant};

use logica_weact_la_protocol::*;

/// SplitMix64.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn byte(&mut self) -> u8 {
        self.next().to_le_bytes()[0]
    }
    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % n as u64).unwrap_or(0)
    }
}

fn env(key: &str, default: u64) -> u64 {
    std::env::var(key).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

#[test]
fn any_bytes_are_read_without_a_panic() {
    let first = env("LOGICA_FUZZ_SEED", 1);
    let seconds = env("LOGICA_FUZZ_SECONDS", 0);
    let iterations = env("LOGICA_FUZZ_ITERS", 2000);
    let started = Instant::now();
    let commands = [Command::ReadSetup, Command::ReadThreshold, Command::Version, Command::Stop];
    let mut n = 0;
    while if seconds > 0 { started.elapsed() < Duration::from_secs(seconds) } else { n < iterations } {
        let seed = first + n;
        n += 1;
        let mut rng = Rng(seed);
        let command = commands[rng.below(commands.len())];
        let mut packet: Vec<u8> = (0..rng.below(70)).map(|_| rng.byte()).collect();
        // half the cases start like the right reply, to reach past the first checks
        if rng.below(2) == 0 && packet.len() >= 3 {
            packet[0] = command.code().wrapping_add(0x10);
            packet[1] = rng.byte() % 8;
            packet[2] = 0;
        }
        match reply_payload(command, &packet) {
            Ok(payload) => {
                assert!(command.has_reply(), "seed {seed}");
                assert_eq!(packet[0], command.code() + 0x10, "seed {seed}");
                assert_eq!(payload.len() + 1, usize::from(packet[1]), "seed {seed}");
                assert_eq!(packet[2], 0, "seed {seed}");
            }
            Err(error) => assert!(!error.to_string().is_empty(), "seed {seed}"),
        }
        let _ = (version(&packet), setup_readback(&packet), threshold_bits(&packet));

        let width = if rng.below(2) == 0 { Width::Eight } else { Width::Sixteen };
        let mut samples = Samples::new(width);
        let (mut put, mut got) = (Vec::new(), Vec::new());
        for _ in 0..rng.below(8) {
            let part: Vec<u8> = (0..rng.below(9)).map(|_| rng.byte()).collect();
            put.extend_from_slice(&part);
            got.extend(samples.join(part));
        }
        put.truncate(put.len() - put.len() % width.bytes());
        assert_eq!(got, put, "seed {seed}");
    }
}
