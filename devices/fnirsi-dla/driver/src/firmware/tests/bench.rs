//! The bench's steps towards the first write of U38, on the simulated flashes.

use logica_dla_bootloader::layout::BOOTLOADER;

use super::*;
use crate::boot::{Hang, Pair, TRIAL_SECTOR, TrialLook, hang, model_report, trial_pattern};
use crate::boot_wire::FPGA_BYTES;

const SECTOR: usize = 0x1000;

/// An analyser with an FPGA image at the start of U38.
fn with_fpga_image() -> Analyser {
    let mut analyser = Analyser::new();
    analyser.sim.put_fpga(0, &data(0x3000, 2));
    analyser
}

fn bootloader(analyser: Analyser) -> Bootloader<Analyser> {
    Bootloader::identify(analyser).unwrap()
}

fn stopped(result: Result<(), BootError>) -> String {
    match result {
        Err(BootError::Stopped(why)) => why,
        other => panic!("{other:?}"),
    }
}

/// Nothing was erased or programmed in the bootloader's part of the code flash.
fn bootloader_untouched(sim: &Sim) {
    let touched = sim.log.iter().any(|op| match *op {
        Op::Erase(address) | Op::Write(address, _) => address < BOOTLOADER.end,
        Op::Read(..) => false,
    });
    assert!(!touched, "{:?}", sim.log);
}

#[test]
fn the_trial_writes_one_sector_and_leaves_it_erased() {
    assert_eq!(TRIAL_SECTOR, 0xFF_F000);
    assert_eq!(TRIAL_SECTOR + 0x1000, FPGA_BYTES);
    let mut boot = bootloader(with_fpga_image());
    assert_eq!(boot.trial_look().unwrap(), TrialLook::Ready);
    assert!(TrialLook::Ready.refusal().is_none());
    let mut steps = Vec::new();
    boot.trial_sector(&mut |step| steps.push(step)).unwrap();
    assert!(matches!(steps.first(), Some(Progress::Erase { address: TRIAL_SECTOR })));

    let sim = boot.into_link().sim;
    let changes: Vec<&Op> = sim.fpga_log.iter().filter(|op| !matches!(op, Op::Read(..))).collect();
    assert_eq!(changes.len(), 18, "erase, sixteen pages, erase: {changes:?}");
    for op in &changes {
        match **op {
            Op::Erase(address) => assert_eq!(address, TRIAL_SECTOR),
            Op::Write(address, bytes) => assert!(address >= TRIAL_SECTOR && address + bytes <= FPGA_BYTES),
            Op::Read(..) => unreachable!(),
        }
    }
    assert!(sim.fpga_bytes(TRIAL_SECTOR, SECTOR).iter().all(|&byte| byte == 0xFF));
    assert_eq!(sim.fpga_bytes(0, 0x3000), data(0x3000, 2), "the image is as it was");
    assert_eq!(changed(&sim.log), 0, "nothing in the code flash");
    let pattern = trial_pattern();
    assert_eq!(pattern.len(), SECTOR);
    assert_ne!(pattern[..0x100], pattern[0x100..0x200]);
}

#[test]
fn the_trial_refuses_a_sector_that_is_not_erased() {
    let mut analyser = with_fpga_image();
    analyser.sim.put_fpga(TRIAL_SECTOR + 0xFFC, &[1, 2, 3, 4]);
    let mut boot = bootloader(analyser);
    let why = stopped(boot.trial_sector(&mut |_| {}));
    assert!(why.contains("is not erased") && why.contains("Nothing was written"), "{why}");
    assert_eq!(changed(&boot.into_link().sim.fpga_log), 0);
}

#[test]
fn the_trial_refuses_a_flash_that_seems_to_sleep() {
    // all ones, as the simulator is, and all zeros
    for start in [0xFF, 0x00] {
        let mut analyser = Analyser::new();
        analyser.sim.put_fpga(0, &[start; SECTOR]);
        let mut boot = bootloader(analyser);
        assert_eq!(boot.trial_look().unwrap(), TrialLook::Silent);
        let why = stopped(boot.trial_sector(&mut |_| {}));
        assert!(why.contains("sleeps"), "{why}");
        assert_eq!(changed(&boot.into_link().sim.fpga_log), 0);
    }
}

/// An analyser whose flash says it did erase and program U38, and did not.
struct Deaf(Analyser, u8);

impl Link for Deaf {
    fn send(&mut self, command: &[u8]) -> Result<(), DeviceError> {
        if command[1] == self.1 && command[2] == 1 {
            let mut reply = [0; REPLY_BYTES];
            reply[..3].copy_from_slice(&[0x0A, command[1], 1]);
            self.0.reply = Some(reply.to_vec());
            return Ok(());
        }
        self.0.send(command)
    }

    fn receive(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>, DeviceError> {
        self.0.receive(timeout)
    }
}

#[test]
fn the_trial_says_what_it_found_when_the_flash_takes_no_write() {
    let mut boot = Bootloader::identify(Deaf(with_fpga_image(), PROGRAM)).unwrap();
    let why = stopped(boot.trial_sector(&mut |_| {}));
    assert!(why.contains("still reads as erased") && why.contains("Stop here"), "{why}");
}

#[test]
fn the_trial_stops_at_a_refused_command() {
    for commands_before in [0, 1, 16, 17] {
        let mut analyser = with_fpga_image();
        analyser.fault = Some((commands_before, Fault::Refused));
        let error = bootloader(analyser).trial_sector(&mut |_| {}).unwrap_err();
        assert!(matches!(error, BootError::Refused { .. }), "{commands_before}: {error:?}");
    }
}

fn pair_of(file: &[u8]) -> Pair {
    let package = Package::parse(file).unwrap();
    Pair {
        application: Image::application(package.application.bytes).unwrap(),
        fpga: Image::fpga(package.fpga.bytes).unwrap(),
        kind: Kind::Vendor,
    }
}

/// The analyser with `file` installed by the app.
fn installed(file: &[u8]) -> Analyser {
    let mut firmware = open(Analyser::new());
    firmware.run(file, &mut |_| {}).unwrap();
    let mut analyser = close(firmware);
    analyser.sim.log.clear();
    analyser.sim.fpga_log.clear();
    analyser
}

#[test]
fn the_forced_write_writes_the_whole_image_over_itself() {
    let file = package(&data(0x2345, 1), &data(0x3210, 2));
    let mut boot = bootloader(installed(&file));
    boot.rewrite_u38(&pair_of(&file), &mut |_| {}).unwrap();
    let mut analyser = boot.into_link();
    let erased: Vec<u32> = analyser
        .sim
        .fpga_log
        .iter()
        .filter_map(|op| if let Op::Erase(address) = *op { Some(address) } else { None })
        .collect();
    assert_eq!(erased, [0, 0x1000, 0x2000, 0x3000], "every sector of the image, and no other");
    assert_eq!(analyser.sim.fpga_bytes(0, 0x3210), data(0x3210, 2));
    assert!(
        !analyser.sim.writes().iter().any(|&(at, _)| APPLICATION.contains(&at)),
        "the application is there"
    );
    bootloader_untouched(&analyser.sim);
    analyser.sim.restore_power();
    assert_eq!(decide(&mut analyser.sim), RUNS);
}

#[test]
fn the_forced_write_refuses_another_image_before_it_writes() {
    let file = package(&data(0x2345, 1), &data(0x3210, 2));
    let other = package(&data(0x2345, 1), &data(0x3210, 9));
    let mut boot = bootloader(installed(&file));
    let why = stopped(boot.rewrite_u38(&pair_of(&other), &mut |_| {}));
    assert!(why.contains("over itself only"), "{why}");
    let sim = boot.into_link().sim;
    assert_eq!(changed(&sim.log) + changed(&sim.fpga_log), 0);
}

#[test]
fn a_forced_write_that_stopped_can_be_run_again() {
    let file = package(&data(0x2345, 1), &data(0x3210, 2));
    for commands_before in [0, 1, 2, 20, 55] {
        let mut analyser = installed(&file);
        analyser.fault = Some((commands_before, Fault::Refused));
        let mut boot = bootloader(analyser);
        boot.rewrite_u38(&pair_of(&file), &mut |_| {}).unwrap_err();
        let mut analyser = boot.into_link();
        analyser.fault = None;
        let mut boot = bootloader(analyser);
        boot.rewrite_u38(&pair_of(&file), &mut |_| {}).unwrap();
        let sim = boot.into_link().sim;
        assert_eq!(sim.fpga_bytes(0, 0x3210), data(0x3210, 2), "{commands_before}");
        bootloader_untouched(&sim);
    }
}

#[test]
fn a_file_for_the_bench_tool_is_a_package_or_a_plain_image() {
    let file = package(&data(0x100, 1), &data(0x100, 2));
    assert_eq!(Package::recognise(&file).unwrap().unwrap().fpga.bytes, data(0x100, 2));
    assert_eq!(Package::recognise(&data(0x100, 1)).unwrap(), None);
    // a cut-off package is never written as an application
    let error = Package::recognise(&file[..0x1010]).unwrap_err();
    assert!(error.contains("does not lie in the file"), "{error}");
}

#[test]
fn an_unknown_model_word_stops_the_app_and_leaves_the_bench_tool_a_way() {
    let file = package(&data(0x2345, 1), &data(0x3210, 2));
    let mut analyser = Analyser::new();
    analyser.sim = Sim::new();
    analyser.sim.put(MODEL_WORD_AT, &[0x12, 0x34, 0x56, 0x78]);
    let mut firmware = open(analyser);
    firmware.run(&file, &mut |_| {}).unwrap_err();

    let mut boot = firmware.into_bootloader();
    assert_eq!(boot.model_word().unwrap(), [0x12, 0x34, 0x56, 0x78]);
    let package = Package::recognise(&file).unwrap().unwrap();
    let application = Image::application(package.application.bytes).unwrap();
    boot.install(&application, Kind::Vendor, &mut |_| {}).unwrap();
    let sim = boot.into_link().sim;
    assert_eq!(changed(&sim.fpga_log), 0, "U38 is not touched");
    bootloader_untouched(&sim);
}

#[test]
fn describe_says_the_factory_word_and_what_was_read_from_it() {
    let known = model_report([0xFF, 0xFA, 0xFF, 0xFF]);
    assert!(known.contains("ff fa ff ff") && known.contains("byte 1") && known.contains("DLA-32"), "{known}");
    let first = model_report([0xFC, 0x00, 0x00, 0x00]);
    assert!(first.contains("byte 0 of it: 0xfc") && first.contains("DLA-16"), "{first}");
    let unknown = model_report([0x12, 0x34, 0x56, 0x78]);
    assert!(unknown.contains("12 34 56 78") && unknown.contains("no model"), "{unknown}");
    assert!(unknown.contains("install"), "{unknown}");
}

/// A link to something that answers the version command with `kind`, and hangs when told to
/// if `hangs`.
struct Firmware {
    kind: u8,
    hangs: bool,
    sent: Vec<Vec<u8>>,
    reply: Option<Vec<u8>>,
}

impl Link for Firmware {
    fn send(&mut self, command: &[u8]) -> Result<(), DeviceError> {
        let hung = self.hangs && self.sent.iter().any(|sent| sent == crate::bench_wire::HANG);
        self.sent.push(command.to_vec());
        if hung {
            return Err(DeviceError::new("not taken"));
        }
        self.reply = (command[1] == 0x81).then(|| {
            let mut reply = vec![0; REPLY_BYTES];
            reply[..2].copy_from_slice(&[0x0A, 0x81]);
            reply[9] = self.kind;
            reply
        });
        Ok(())
    }

    fn receive(&mut self, _: Duration) -> Result<Option<Vec<u8>>, DeviceError> {
        Ok(self.reply.take())
    }
}

#[test]
fn hang_is_sent_to_our_firmware_only_and_says_whether_it_hung() {
    let link = |kind, hangs| Firmware { kind, hangs, sent: Vec::new(), reply: None };
    let mut bench = link(3, true);
    assert_eq!(hang(&mut bench).unwrap(), Hang::Hung);
    assert_eq!(bench.sent[1], crate::bench_wire::HANG);
    assert_eq!(hang(&mut link(3, false)).unwrap(), Hang::NotInThisBuild);
    for kind in [0, 2] {
        let mut other = link(kind, true);
        assert!(matches!(hang(&mut other), Err(BootError::Stopped(_))));
        assert_eq!(other.sent.len(), 1, "only the version was asked");
    }
}
