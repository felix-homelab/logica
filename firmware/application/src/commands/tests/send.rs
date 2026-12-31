//! A frame to the design while blocks come in: the block's user field can take the place of the
//! frame's kind, so the frame is sent again.

use super::*;
use crate::hspi::tests::Step;

/// A firmware with the block on, and the frame of `user` sent while blocks end as `steps` say:
/// the kinds that went out, and whether the reply says that the frame went.
fn sent_and_told(user: u32, steps: &[Step]) -> (Vec<u32>, bool) {
    let (mut commands, mut chip) = firmware();
    send(&mut commands, &mut chip, &[MARK, FPGA_SUPPLY, 1]).unwrap();
    send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_START, 0x4B, 0x21]).unwrap();
    chip.link.words = 4;
    chip.link.meanwhile = steps.to_vec();
    let [a, b, c, d] = user.to_le_bytes();
    let reply = send(&mut commands, &mut chip, &[MARK, HSPI, HSPI_SEND, 1, a, b, c, d, 7, 0, 0, 0]).unwrap();
    assert_eq!(reply[2..4], [1, 0]);
    assert!(!lost_the_relay(&reply) && chip.link.starts == 1, "a relay goes on");
    let sent = chip.link.sent.iter().inspect(|(_, words)| assert_eq!(words, &[7]));
    (sent.map(|(kind, _)| *kind).collect(), reply[4] == 1)
}

fn sent_while(user: u32, steps: &[Step]) -> Vec<u32> {
    let (kinds, went) = sent_and_told(user, steps);
    assert!(went);
    kinds
}

#[test]
fn a_block_that_ends_at_any_step_of_a_send_has_the_frame_sent_again() {
    // every kind the capture design takes
    for user in hspi::START_FRAME..=hspi::LAST_DESIGN_FRAME {
        assert_eq!(sent_while(user, &[]), [user], "no block, one frame");
        for step in [Step::Before, Step::UserFields, Step::After] {
            let kinds = sent_while(user, &[step]);
            assert_eq!(kinds.len(), 2, "{user} {step:?}");
            assert_eq!(kinds[1], user, "{user} {step:?}");
            assert_eq!(kinds[0] == user, step != Step::UserFields);
        }
        // both blocks still owed to a relay
        let kinds = sent_while(user, &[Step::UserFields, Step::UserFields]);
        assert_eq!((kinds.len(), kinds[2]), (3, user));
    }
}

#[test]
fn a_frame_is_not_sent_without_end_and_other_kinds_go_once() {
    for user in [hspi::STOP_FRAME, 5] {
        let (kinds, went) = sent_and_told(user, &[Step::UserFields; 20]);
        assert_eq!(kinds.len(), 8);
        assert!(!went, "nobody knows whether one arrived");
        // the last copy meets none
        assert_eq!(sent_while(user, &[Step::UserFields; 7]).len(), 8);
    }
    // a bench design answers its frames: an answer is no reason to send again
    for user in [0, 7, 0x42] {
        assert_eq!(sent_while(user, &[Step::After]), [user]);
    }
}
