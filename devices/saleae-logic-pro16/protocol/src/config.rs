//! The 33-byte configuration write: the word chain and the fields that are readable.
//!
//! The bytes come from our own USB capture of the vendor app (see ../docs/PROTOCOL.md and
//! ../fixtures/config-writes-2026-12-05.txt). The chain is an observation, and the device must
//! undo it; the message framing around it and the meaning of the fields are not established.

/// The byte positions that change with the sample rate in the 33-byte write.
pub const RATE_BYTES: [usize; 6] = [14, 18, 22, 26, 30, 32];

/// Undoes the word chain: the first four bytes are the seed, and every later byte is the wire
/// byte XORed with the byte four positions before it.
pub fn unchain_words(wire: &[u8]) -> Vec<u8> {
    let mut plain = wire.to_vec();
    for i in 4..wire.len() {
        plain[i] = wire[i] ^ wire[i - 4];
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;

    fn captured() -> Vec<(u64, u64, String, Vec<u8>)> {
        let text = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../fixtures/config-writes-2026-12-05.txt"
        ))
        .expect("the capture fixture");
        text.lines()
            .filter(|line| !line.trim_start().starts_with('#') && !line.trim().is_empty())
            .map(|line| {
                let mut fields = line.split_whitespace();
                let digital = fields.next().unwrap().parse().unwrap();
                let analog = fields.next().unwrap().parse().unwrap();
                let session = fields.next().unwrap().to_string();
                let wire = fields.map(|byte| u8::from_str_radix(byte, 16).unwrap()).collect();
                (digital, analog, session, wire)
            })
            .collect()
    }

    #[test]
    fn the_chain_undoes_to_the_same_rate_bytes_in_both_sessions() {
        let rows = captured();
        assert_eq!(rows.len(), 6, "three settings in two sessions");
        let mut seen = std::collections::BTreeMap::new();
        for (digital, analog, session, wire) in &rows {
            assert_eq!(wire.len(), 33);
            let plain = unchain_words(wire);
            assert_eq!(
                &plain[8..12],
                &[0x00, 0x0e, 0x00, 0x0e],
                "the constant word, session {session} at {digital}/{analog}"
            );
            let rate: Vec<u8> = RATE_BYTES.iter().map(|&i| plain[i]).collect();
            if let Some(previous) = seen.insert((*digital, *analog), rate.clone()) {
                assert_eq!(previous, rate, "session {session} at {digital}/{analog}");
            }
        }
    }

    #[test]
    fn the_captured_rate_bytes_are_what_the_capture_showed() {
        let rows = captured();
        let rate = |digital: u64| {
            let (_, _, _, wire) = rows.iter().find(|row| row.0 == digital).unwrap();
            let plain = unchain_words(wire);
            RATE_BYTES.iter().map(|&i| plain[i]).collect::<Vec<u8>>()
        };
        assert_eq!(rate(6_250_000), [0x23, 0x30, 0x10, 0x02, 0x02, 0x41]);
        assert_eq!(rate(125_000_000), [0x0b, 0x08, 0x02, 0x08, 0x0a, 0x09]);
        assert_eq!(rate(250_000_000), [0x07, 0x04, 0x01, 0x0b, 0x0a, 0x05]);
    }

    #[test]
    fn short_writes_are_left_alone() {
        assert_eq!(unchain_words(&[]), Vec::<u8>::new());
        assert_eq!(unchain_words(&[1, 2, 3]), vec![1, 2, 3]);
        assert_eq!(unchain_words(&[1, 2, 3, 4]), vec![1, 2, 3, 4]);
        assert_eq!(unchain_words(&[1, 2, 3, 4, 5]), vec![1, 2, 3, 4, 4]);
    }
}
