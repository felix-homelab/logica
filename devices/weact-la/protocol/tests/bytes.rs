//! The wire format byte for byte. The expected bytes are made up from the maker's description
//! (`devices/weact-la/docs/PROTOCOL.md`); none was recorded from a device.

use logica_weact_la_protocol::*;

fn setup(link: Link, width: Width, rate_hz: u32) -> Setup {
    Setup::new(link, width, rate_hz, false).unwrap()
}

/// Every command there is. The match makes a new variant fail to build until it is listed.
fn every_command() -> Vec<Command> {
    use Command::*;
    let mut all = Vec::new();
    for link in [Link::HighSpeed, Link::SuperSpeed] {
        for width in [Width::Eight, Width::Sixteen] {
            for &rate in rates_hz(link, width) {
                for button in [false, true] {
                    all.push(SetUp(Setup::new(link, width, rate, button).unwrap()));
                }
            }
        }
    }
    all.extend((0..=u16::MAX).map(SetThreshold));
    all.extend([Start, Stop, ReadSetup, ReadThreshold, Version]);
    for command in &all {
        match command {
            SetUp(_) | SetThreshold(_) | Start | Stop | ReadSetup | ReadThreshold | Version => {}
        }
    }
    all
}

#[test]
fn no_command_can_restart_into_the_bootloader() {
    for command in every_command() {
        assert_ne!(command.encode()[0], 0xae, "{command:?}");
    }
}

#[test]
fn every_command_has_its_64_bytes() {
    let cases: [(Command, &[u8]); 7] = [
        (Command::SetUp(setup(Link::SuperSpeed, Width::Sixteen, 100_000_000)), &[0xa0, 3, 16, 9, 0]),
        (Command::SetThreshold(0x800a), &[0xa1, 2, 0x80, 0x0a]),
        (Command::Start, &[0xa2, 0]),
        (Command::Stop, &[0xa3, 0]),
        (Command::ReadSetup, &[0xa4, 0]),
        (Command::ReadThreshold, &[0xa5, 0]),
        (Command::Version, &[0xac, 0]),
    ];
    for (command, head) in cases {
        let mut expected = [0; COMMAND_LEN];
        expected[..head.len()].copy_from_slice(head);
        assert_eq!(command.encode(), expected, "{command:?}");
    }
    let button = Setup::new(Link::HighSpeed, Width::Eight, 40_000_000, true).unwrap();
    assert_eq!(Command::SetUp(button).encode()[..5], [0xa0, 3, 8, 0, 1]);
}

#[test]
fn every_rate_has_its_index_and_every_index_its_rate() {
    assert_eq!(rates_hz(Link::SuperSpeed, Width::Eight).len(), 25);
    assert_eq!(rates_hz(Link::SuperSpeed, Width::Sixteen), rates_hz(Link::SuperSpeed, Width::Eight));
    assert_eq!(rates_hz(Link::HighSpeed, Width::Eight), [40, 30, 20, 16, 12, 8, 6, 4].map(|m| m * 1_000_000));
    assert_eq!(rates_hz(Link::HighSpeed, Width::Sixteen), [20, 16, 12, 8, 6, 4].map(|m| m * 1_000_000));
    for link in [Link::HighSpeed, Link::SuperSpeed] {
        for width in [Width::Eight, Width::Sixteen] {
            let rates = rates_hz(link, width);
            assert!(rates.windows(2).all(|w| w[0] > w[1]), "falling, so no rate is there twice");
            for (index, &rate) in rates.iter().enumerate() {
                assert_eq!(usize::from(setup(link, width, rate).rate_index()), index);
            }
        }
    }
}

#[test]
fn a_rate_the_table_lacks_is_refused() {
    assert!(Setup::new(Link::SuperSpeed, Width::Eight, 0, false).is_none());
    assert!(Setup::new(Link::SuperSpeed, Width::Eight, 199_999_999, false).is_none());
    assert!(Setup::new(Link::HighSpeed, Width::Eight, 50_000_000, false).is_none());
    assert!(Setup::new(Link::HighSpeed, Width::Sixteen, 30_000_000, false).is_none());
}

#[test]
fn the_width_follows_the_highest_channel() {
    assert_eq!(Width::for_channels(&[0, 7]), Some(Width::Eight));
    assert_eq!(Width::for_channels(&[8]), Some(Width::Sixteen));
    assert_eq!(Width::for_channels(&[0, 15]), Some(Width::Sixteen));
    assert_eq!(Width::for_channels(&[16]), None);
    assert_eq!(Width::for_channels(&[]), None);
}

#[test]
fn the_link_follows_bcd_usb() {
    assert_eq!(Link::from_bcd_usb(0x0200), Some(Link::HighSpeed));
    assert_eq!(Link::from_bcd_usb(0x0300), Some(Link::SuperSpeed));
    assert_eq!(Link::from_bcd_usb(0x0110), None);
    assert_eq!(Link::from_bcd_usb(0), None);
}

/// A 32-byte reply as the description has it.
fn reply(head: &[u8]) -> Vec<u8> {
    let mut packet = head.to_vec();
    packet.resize(32, 0);
    packet
}

#[test]
fn replies_are_read() {
    assert_eq!(version(&reply(&[0xbc, 3, 0, 2, 1])), Ok(Version { software: 2, bootloader: 1 }));
    assert_eq!(
        setup_readback(&reply(&[0xb4, 4, 0, 16, 9, 200])),
        Ok(SetupReadback { width: 16, rate_index: 9, presses: Some(200) })
    );
    // software version 1 sends no button counter
    assert_eq!(
        setup_readback(&reply(&[0xb4, 3, 0, 8, 0])),
        Ok(SetupReadback { width: 8, rate_index: 0, presses: None })
    );
    assert_eq!(threshold_bits(&reply(&[0xb5, 3, 0, 0x80, 0x21])), Ok(0x8021));
    let set_up = Command::SetUp(setup(Link::SuperSpeed, Width::Eight, 4_000_000));
    assert_eq!(reply_payload(set_up, &reply(&[0xb0, 1, 0])), Ok(&[][..]));
}

#[test]
fn bad_replies_are_refused_with_the_reason() {
    let ask = Command::Version;
    let cases: [(&[u8], ReplyError); 9] = [
        (&[], ReplyError::Short),
        (&[0xbc, 3], ReplyError::Short),
        (&[0xbc, 3, 0, 2], ReplyError::Short),
        (&[0xbc, 0, 0, 2, 1], ReplyError::Length(0)),
        (&[0xbc, 200, 0, 2, 1], ReplyError::Short),
        (&[0xfa, 1, 0], ReplyError::Unknown),
        (&[0xb0, 1, 0], ReplyError::Other(0xb0)),
        (&[0xbc, 3, 1, 2, 1], ReplyError::Status(1)),
        (&[0xac, 3, 0, 2, 1], ReplyError::Other(0xac)),
    ];
    for (packet, error) in cases {
        assert_eq!(reply_payload(ask, packet), Err(error), "{packet:02x?}");
    }
    assert_eq!(version(&reply(&[0xbc, 2, 0, 2])), Err(ReplyError::Payload(1)));
    assert_eq!(setup_readback(&reply(&[0xb4, 1, 0])), Err(ReplyError::Payload(0)));
    assert_eq!(threshold_bits(&reply(&[0xb5, 4, 0, 1, 2, 3])), Err(ReplyError::Payload(3)));
    assert_eq!(reply_payload(Command::Stop, &reply(&[0xb3, 1, 0])), Err(ReplyError::Other(0xb3)));
}

#[test]
fn samples_cut_at_any_place_come_out_whole() {
    let stream: Vec<u8> = (0..40).collect();
    for width in [Width::Eight, Width::Sixteen] {
        for first in 0..=stream.len() {
            for second in first..=stream.len() {
                let mut samples = Samples::new(width);
                let mut got = Vec::new();
                for part in [&stream[..first], &stream[first..second], &stream[second..]] {
                    let joined = samples.join(part.to_vec());
                    assert!(joined.len().is_multiple_of(width.bytes()));
                    got.extend(joined);
                }
                assert_eq!(got, stream, "{width:?} cut at {first} and {second}");
            }
        }
    }
}

#[test]
fn a_part_of_a_sample_at_the_end_is_kept_back() {
    let mut samples = Samples::new(Width::Sixteen);
    assert_eq!(samples.join(vec![1, 2, 3]), [1, 2]);
    assert_eq!(samples.join(Vec::new()), [] as [u8; 0]);
}
