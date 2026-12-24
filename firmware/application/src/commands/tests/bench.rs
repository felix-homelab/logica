//! The hang command of a bench build, and that no other build has it.

use logica_fnirsi_dla_protocol::bench::HANG;

use super::*;

#[cfg(not(feature = "bench-hang"))]
#[test]
fn a_release_build_has_no_hang_command() {
    let (mut commands, mut chip) = firmware();
    assert_eq!(send(&mut commands, &mut chip, HANG), None, "unknown, so no reply at all");
    assert_eq!(chip.resets, 0);
}

#[cfg(feature = "bench-hang")]
#[test]
fn a_bench_build_hangs_only_on_the_whole_command() {
    let (mut commands, mut chip) = firmware();
    for wrong in [&HANG[..2], &HANG[..HANG.len() - 1], b"\x0A\xDFLOGICA-BENCH-HANX"] {
        assert_eq!(send(&mut commands, &mut chip, wrong), None);
        assert_eq!(chip.hangs, 0, "{wrong:?}");
    }
    assert_eq!(send(&mut commands, &mut chip, HANG), None, "nothing is answered");
    assert_eq!(chip.hangs, 1);
    assert_eq!(HANG[1], crate::bench::HANG);
    assert_eq!(&HANG[2..], crate::bench::HANG_WORDS, "the host and the firmware agree");
}
