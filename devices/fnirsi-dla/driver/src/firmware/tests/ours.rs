//! A package of ours (`devices/fnirsi-dla/docs/package.md`) beside the two files the update takes.

use logica_fnirsi_dla_protocol::package::{Package as Ours, is_package};

use super::*;

#[test]
fn a_package_of_ours_is_taken_for_neither_file() {
    let (application, fpga) = (data(0x200, 1), data(0x300, 2));
    let ours = Ours {
        model: 0xFA,
        version: [0, 1, 0],
        bootloader_protocol: 1,
        interface: 1,
        application: &application,
        fpga: &fpga,
        design: None,
        commit: None,
        test: false,
    }
    .encode()
    .unwrap();
    // small enough to be a bootloader by its size, and long enough to have FNIRSI's header
    let mut padded = ours.clone();
    padded.resize(0x4000, 0);
    assert!(ours.len() <= BOOTLOADER_BYTES as usize);
    for file in [&ours, &padded] {
        assert!(!bootloader_image(file));
        assert!(Package::parse(file).unwrap_err().starts_with("This is not a firmware file"));
        assert!(plan_unseen(file).is_err());
        let mut firmware = open(Analyser::new());
        assert!(firmware.plan(file).is_err());
        assert!(firmware.run(file, &mut |_| {}).is_err());
        let analyser = close(firmware);
        assert_eq!((changed(&analyser.sim.log), changed(&analyser.sim.fpga_log)), (0, 0));
    }

    // and the other way round
    let (fnirsi, bootloader) = (package(&application, &fpga), bootloader_file(0xFCC, 3));
    for file in [&fnirsi, &bootloader] {
        assert!(!is_package(file));
    }
    assert!(Package::parse(&fnirsi).is_ok() && bootloader_image(&bootloader));
}
