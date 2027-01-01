//! The update logic against the bootloader's own command code (`Commands::handle`) on its
//! simulated flashes, so that host and bootloader are tested against each other.

use logica_device::usb::replay::{ReplayTransport, Step};
use logica_device::{ControlRequest, TransferDone};
use logica_dla_bootloader::boot::{Start, Wait as DeviceWait, decide};
use logica_dla_bootloader::commands::Commands;
use logica_dla_bootloader::layout::{APPLICATION, SETTINGS};
use logica_dla_bootloader::sim::{Op, Sim};

use super::*;
use crate::boot_wire::{KIND_OURS, KIND_VENDOR, REPLY_BYTES};

/// Looks at each command after the bootloader has handled it, may change the flash or the
/// reply, and says whether the reply is delivered.
type Tamper = Box<dyn FnMut(&[u8], &mut Sim, &mut [u8; REPLY_BYTES]) -> bool>;

struct Fake {
    sim: Sim,
    commands: Commands,
    reply: Option<Vec<u8>>,
    sent: Vec<Vec<u8>>,
    tamper: Option<Tamper>,
}

impl Fake {
    fn new() -> Self {
        let mut sim = Sim::new();
        sim.put(SETTINGS.start + 4, &[0]);
        Self {
            sim,
            commands: Commands::new(DeviceWait::NoRecord),
            reply: None,
            sent: Vec::new(),
            tamper: None,
        }
    }

    fn with(tamper: impl FnMut(&[u8], &mut Sim, &mut [u8; REPLY_BYTES]) -> bool + 'static) -> Self {
        Self { tamper: Some(Box::new(tamper)), ..Self::new() }
    }

    fn codes(&self) -> Vec<u8> {
        self.sent.iter().map(|command| command[1]).collect()
    }

    fn start(&mut self) -> Start {
        decide(&mut self.sim)
    }

    fn open(&mut self) -> Bootloader<&mut Fake> {
        Bootloader::identify(self).unwrap()
    }
}

impl Link for &mut Fake {
    fn gone(&mut self) -> bool {
        false
    }

    fn send(&mut self, command: &[u8]) -> Result<(), DeviceError> {
        self.sent.push(command.to_vec());
        let mut reply = [0; REPLY_BYTES];
        let mut deliver = self.commands.handle(&mut self.sim, command, &mut reply);
        if deliver && let Some(tamper) = self.tamper.as_mut() {
            deliver = tamper(command, &mut self.sim, &mut reply);
        }
        self.reply = deliver.then(|| reply.to_vec());
        Ok(())
    }

    fn receive(&mut self, _timeout: Duration) -> Result<Option<Vec<u8>>, DeviceError> {
        Ok(self.reply.take())
    }
}

fn data(bytes: usize, salt: u8) -> Vec<u8> {
    (0..bytes).map(|i| u8::try_from(i * 7 % 251).unwrap() ^ salt).collect()
}

fn quiet(_: Progress) {}

const RUN: Start = Start::Application { watchdog: false };
const OURS: Kind = Kind::Ours { watchdog: false };
const OURS_WATCHED: Kind = Kind::Ours { watchdog: true };

fn installed(fake: &mut Fake, bytes: &[u8]) -> Image {
    let image = Image::application(bytes).unwrap();
    fake.open().install(&image, Kind::Vendor, &mut quiet).unwrap();
    image
}

fn writes_to_flash(sim: &Sim) -> bool {
    !sim.erased().is_empty() || !sim.writes().is_empty()
}

// Identifying

#[test]
fn our_bootloader_is_identified_and_described() {
    let mut fake = Fake::new();
    let mut bootloader = fake.open();
    let description = bootloader.describe().unwrap();
    assert_eq!(description.protocol, 1);
    assert_eq!(description.waiting, wire::Wait::NoRecord);
    assert_eq!(description.record, None);
    assert_eq!(fake.codes(), [wire::VERSION, wire::DESCRIBE, wire::DESCRIBE]);
}

#[test]
fn another_device_is_refused_and_nothing_that_changes_flash_is_sent() {
    let mut fake = Fake::with(|command, _, reply| {
        if command[1] == wire::VERSION {
            reply[9] = 0; // what FNIRSI's bootloader and application say
        }
        true
    });
    let error = Bootloader::identify(&mut fake).err().unwrap();
    assert!(matches!(error, BootError::NotOurs(_)), "{error:?}");
    assert!(error.to_string().contains("not ours"), "{error}");
    assert_eq!(fake.codes(), [wire::VERSION], "nothing after the version command");
    assert!(!writes_to_flash(&fake.sim));
}

#[test]
fn a_bootloader_of_another_protocol_version_is_refused() {
    let mut fake = Fake::with(|command, _, reply| {
        if command[1] == wire::DESCRIBE {
            reply[4] = 2;
        }
        true
    });
    let error = Bootloader::identify(&mut fake).err().unwrap();
    assert!(error.to_string().contains("protocol version 2"), "{error}");
    assert_eq!(fake.codes(), [wire::VERSION, wire::DESCRIBE]);
}

#[test]
fn a_device_that_does_not_answer_gives_no_reply_not_a_hang() {
    let mut fake = Fake::with(|_, _, _| false);
    let error = Bootloader::identify(&mut fake).err().unwrap();
    assert_eq!(error, BootError::NoReply { command: wire::VERSION });
    assert!(error.to_string().contains("did not answer"), "{error}");
}

#[test]
fn a_reply_to_another_command_is_a_bad_reply() {
    let mut fake = Fake::with(|command, _, reply| {
        if command[1] == wire::ERASE {
            reply[1] = wire::CHECK;
        }
        true
    });
    let image = Image::application(&data(64, 0)).unwrap();
    let error = fake.open().install(&image, Kind::Vendor, &mut quiet).unwrap_err();
    assert!(matches!(error, BootError::BadReply { command: wire::ERASE, .. }), "{error:?}");
    assert!(!fake.codes().contains(&wire::COMMIT));
}

// Images

#[test]
fn an_image_is_padded_to_whole_words() {
    let image = Image::application(&[1, 2, 3, 4, 5]).unwrap();
    assert_eq!((image.given(), image.length()), (5, 8));
    assert_eq!(image.bytes(), [1, 2, 3, 4, 5, 0xFF, 0xFF, 0xFF]);
    assert_eq!(image.crc(), wire::crc32(image.bytes()));
    assert_eq!(Image::application(&[0; 4]).unwrap().length(), 4);
    assert_eq!(Image::application(&[0; 4096]).unwrap().sectors(), 1);
    assert_eq!(Image::application(&[0; 4097]).unwrap().sectors(), 2);
}

#[test]
fn an_empty_or_too_large_image_is_refused() {
    assert!(matches!(Image::application(&[]), Err(BootError::Image(_))));
    assert!(Image::application(&vec![0; 0x63000]).is_ok(), "exactly the application's range");
    let error = Image::application(&vec![0; 0x63001]).unwrap_err();
    assert!(error.to_string().contains("the room for it"), "{error}");
    assert!(Image::fpga(&vec![0; 0x100_0000]).is_ok());
    assert!(Image::fpga(&vec![0; 0x100_0001]).is_err());
}

// Installing an application

#[test]
fn an_application_is_installed_with_its_padding_and_started() {
    let mut fake = Fake::new();
    assert_eq!(fake.start(), Start::Wait(DeviceWait::NoRecord));
    let bytes = data(0x2345, 0); // not a multiple of 4
    let image = installed(&mut fake, &bytes);

    assert_eq!(fake.sim.bytes(APPLICATION.start, bytes.len()), bytes);
    assert_eq!(fake.sim.bytes(APPLICATION.start + 0x2345, 3), [0xFF; 3], "filled up with erased bytes");
    let record = fake.open().describe().unwrap().record.unwrap();
    assert_eq!((record.kind, record.length, record.crc), (KIND_VENDOR, 0x2348, image.crc()));
    assert!(record.fpga_whole(), "no record before: the analyser's own FPGA image is taken as whole");
    assert_eq!(fake.start(), RUN);
}

#[test]
fn each_sector_is_erased_when_it_is_reached_and_the_commit_comes_last() {
    let mut fake = Fake::new();
    installed(&mut fake, &data(0x2100, 1));
    assert_eq!(fake.sim.erased(), [0x1000, 0x2000, 0x3000]);

    let mut sector = None;
    let mut programmed = 0;
    for command in &fake.sent {
        match command[1] {
            wire::ERASE => sector = Some(u32::from_le_bytes(command[4..8].try_into().unwrap())),
            wire::PROGRAM => {
                let address = u32::from_le_bytes(command[4..8].try_into().unwrap());
                let sector = sector.expect("a sector was erased before it is programmed");
                assert!((sector..sector + 0x1000).contains(&address), "{address:#x} in {sector:#x}");
                programmed += 1;
            }
            _ => {}
        }
    }
    assert_eq!(programmed, 0x2100 / 0x100, "pages of 256 bytes");
    let codes = fake.codes();
    assert_eq!(codes[codes.len() - 2..], [wire::CHECK, wire::COMMIT], "check the whole range, then commit");
}

#[test]
fn a_refusal_stops_the_update_and_says_why() {
    let mut fake = Fake::new();
    fake.sim.fail_writes = true;
    let image = Image::application(&data(0x200, 0)).unwrap();
    let error = fake.open().install(&image, Kind::Vendor, &mut quiet).unwrap_err();
    assert_eq!(error, BootError::Refused { command: wire::ERASE, refusal: Refusal::Flash });
    assert!(error.to_string().contains("refused erase (0xC1)"), "{error}");
    assert!(error.to_string().contains("did not read back the same"), "{error}");
    assert!(!fake.codes().contains(&wire::COMMIT));
}

#[test]
fn a_reply_that_never_comes_stops_the_update_and_the_old_application_is_not_started() {
    let mut fake = Fake::new();
    installed(&mut fake, &data(0x1800, 0));
    assert_eq!(fake.start(), RUN);

    let mut programs = 0;
    fake.tamper = Some(Box::new(move |command, _, _| {
        programs += u32::from(command[1] == wire::PROGRAM);
        programs != 3
    }));
    let image = Image::application(&data(0x2104, 9)).unwrap();
    let error = fake.open().install(&image, OURS, &mut quiet).unwrap_err();
    assert_eq!(error, BootError::NoReply { command: wire::PROGRAM });
    assert_eq!(
        fake.codes().iter().filter(|&&code| code == wire::COMMIT).count(),
        1,
        "only the first install committed"
    );
    assert_eq!(fake.start(), Start::Wait(DeviceWait::Damaged), "the old record no longer matches");
}

#[test]
fn a_read_back_that_differs_aborts_before_the_commit() {
    let mut fake = Fake::with(|command, sim, _| {
        // a bit goes bad after the first page was programmed and read back
        if command[1] == wire::PROGRAM && command[4..8] == [0, 0x10, 0, 0] {
            sim.put(APPLICATION.start + 8, &[0, 0, 0, 0]);
        }
        true
    });
    let image = Image::application(&data(0x1234, 0)).unwrap();
    let error = fake.open().install(&image, Kind::Vendor, &mut quiet).unwrap_err();
    let BootError::ReadBack { expected, got, .. } = error else { panic!("{error:?}") };
    assert_eq!(expected, image.crc());
    assert_ne!(got, expected);
    assert!(error.to_string().contains("It was not committed"), "{error}");
    assert!(!fake.codes().contains(&wire::COMMIT), "no commit was sent");
    assert_eq!(fake.open().describe().unwrap().record, None);
    assert_eq!(fake.start(), Start::Wait(DeviceWait::NoRecord));
}

#[test]
fn a_check_that_disagrees_aborts_before_the_commit() {
    let mut fake = Fake::with(|command, _, reply| {
        if command[1] == wire::CHECK {
            reply[4] ^= 1;
        }
        true
    });
    let image = Image::application(&data(0x100, 0)).unwrap();
    assert!(matches!(fake.open().install(&image, Kind::Vendor, &mut quiet), Err(BootError::ReadBack { .. })));
    assert!(!fake.codes().contains(&wire::COMMIT));
}

#[test]
fn a_new_application_keeps_the_fpga_flag_of_the_record() {
    let mut fake = Fake::new();
    installed(&mut fake, &data(0x400, 0));
    let application = Image::application(&data(0x400, 0)).unwrap();
    // an FPGA update that stopped: the flag is cleared
    fake.open().commit_record(&Kind::Vendor.record(&application, false)).unwrap();
    assert_eq!(fake.start(), Start::Wait(DeviceWait::FpgaNotWhole));

    installed(&mut fake, &data(0x800, 3));
    assert_eq!(
        fake.start(),
        Start::Wait(DeviceWait::FpgaNotWhole),
        "installing an application does not claim the FPGA image is whole"
    );
}

#[test]
fn an_fpga_image_no_record_vouches_for_is_said_to_be_unproven() {
    let mut fake = Fake::new();
    assert!(fake.open().fpga_unproven().unwrap(), "no record");
    let image = installed(&mut fake, &data(0x400, 0));
    assert!(!fake.open().fpga_unproven().unwrap());
    // the record says "whole" of an application that is not there any more
    fake.sim.put(APPLICATION.start + 8, &[0; 4]);
    assert!(fake.open().fpga_unproven().unwrap());

    // a record that says "not whole" is kept as it is, so nothing is claimed
    fake.open().install(&image, Kind::Vendor, &mut quiet).unwrap();
    fake.open().commit_record(&Kind::Vendor.record(&image, false)).unwrap();
    assert!(!fake.open().fpga_unproven().unwrap());

    let record = logica_dla_bootloader::record::Record {
        length: 6,
        crc: image.crc(),
        kind: KIND_VENDOR,
        flags: wire::FPGA_WHOLE,
    };
    logica_dla_bootloader::record::append(&mut fake.sim, &record).unwrap();
    assert!(fake.open().fpga_unproven().unwrap(), "a length no application can have");
}

// Verify and commit

#[test]
fn verify_only_reads() {
    let mut fake = Fake::new();
    let image = installed(&mut fake, &data(0x900, 0));
    let before = (fake.sim.erased(), fake.sim.writes());

    let same = fake.open().verify(Memory::Code, APPLICATION.start, &image).unwrap();
    assert!(same.matches());
    let other = Image::application(&data(0x900, 1)).unwrap();
    let different = fake.open().verify(Memory::Code, APPLICATION.start, &other).unwrap();
    assert!(!different.matches());
    assert_eq!(different.flash, image.crc());
    assert_eq!((fake.sim.erased(), fake.sim.writes()), before);
    assert!(fake.sim.log.iter().any(|op| matches!(op, Op::Read(..))));
}

#[test]
fn a_commit_of_a_file_that_is_not_in_the_flash_is_refused() {
    let mut fake = Fake::new();
    let image = Image::application(&data(0x300, 0)).unwrap();
    let error = fake.open().commit(&image, Kind::Vendor).unwrap_err();
    assert_eq!(error, BootError::Refused { command: wire::COMMIT, refusal: Refusal::Mismatch });
    assert!(error.to_string().contains("does not hold the application"), "{error}");
}

#[test]
fn a_commit_of_what_is_in_the_flash_is_accepted() {
    let mut fake = Fake::new();
    let image = installed(&mut fake, &data(0x300, 0));
    // another record for the same application, now as ours
    fake.open().commit(&image, OURS).unwrap();
    assert_eq!(fake.open().describe().unwrap().record.unwrap().kind, KIND_OURS);
}

#[test]
fn the_watchdog_flag_follows_the_kind_and_not_the_record_before() {
    let mut fake = Fake::new();
    let (ours, vendor) = (data(0x300, 1), data(0x400, 2));
    let image = Image::application(&ours).unwrap();
    fake.open().install(&image, OURS_WATCHED, &mut quiet).unwrap();
    assert_eq!(fake.start(), Start::Application { watchdog: true });
    // FNIRSI's put back: a watchdog it may not feed would reset it at every start
    installed(&mut fake, &vendor);
    let record = fake.open().describe().unwrap().record.unwrap();
    assert_eq!((record.kind, record.flags), (KIND_VENDOR, wire::FPGA_WHOLE));
    assert_eq!(fake.start(), RUN);

    // the same for a commit of what is in the flash: only what the kind says counts
    fake.open().install(&image, OURS, &mut quiet).unwrap();
    assert_eq!(fake.start(), RUN, "ours without the watchdog, as the flasher installs it");
    fake.open().commit(&image, OURS_WATCHED).unwrap();
    assert_eq!(fake.start(), Start::Application { watchdog: true });
    fake.open().commit(&image, OURS).unwrap();
    assert_eq!(fake.start(), RUN);
}

#[test]
fn a_range_check_returns_the_crc_of_the_range() {
    let mut fake = Fake::new();
    let bytes = data(0x400, 0);
    installed(&mut fake, &bytes);
    let crc = fake.open().check(Memory::Code, APPLICATION.start, 0x100).unwrap();
    assert_eq!(crc, wire::crc32(&bytes[..0x100]));
    assert!(matches!(
        fake.open().check(Memory::Code, APPLICATION.start, 3),
        Err(BootError::Unbuildable(BuildError::Unaligned))
    ));
    // outside what the bootloader reads
    assert!(matches!(
        fake.open().check(Memory::Code, 0x70000, 4),
        Err(BootError::Refused { refusal: Refusal::Flash, .. })
    ));
}

// The FPGA image

fn pair(application: &[u8], fpga: &[u8], kind: Kind) -> Pair {
    Pair { application: Image::application(application).unwrap(), fpga: Image::fpga(fpga).unwrap(), kind }
}

/// Compares and updates, as the app does; returns the stages without the erases and programs.
fn update(fake: &mut Fake, pair: &Pair) -> Result<Vec<Stage>, BootError> {
    let mut bootloader = fake.open();
    let held = bootloader.compare(pair)?;
    let mut stages = Vec::new();
    bootloader.update(pair, &held, &mut |stage| {
        let writing = |step: Progress| matches!(step, Progress::Erase { .. } | Progress::Program { .. });
        if !matches!(stage, Stage::Fpga(step) | Stage::Application(step) if writing(step)) {
            stages.push(stage);
        }
    })?;
    Ok(stages)
}

/// The commands that change flash, with neighbours that are alike taken together.
fn order(sent: &[Vec<u8>]) -> Vec<(u8, u8)> {
    let mut order: Vec<(u8, u8)> = sent
        .iter()
        .filter(|command| [wire::ERASE, wire::PROGRAM, wire::COMMIT].contains(&command[1]))
        .map(|command| match command[1] {
            // the second byte of a commit is its kind, of the others the memory
            wire::COMMIT => (wire::COMMIT, command[3]),
            _ => (wire::PROGRAM, command[2]),
        })
        .collect();
    order.dedup();
    order
}

#[test]
fn both_images_are_written_fpga_first_with_one_commit_at_the_end() {
    let mut fake = Fake::new();
    let old = Image::application(&data(0x500, 0)).unwrap();
    fake.sim.put_fpga(0, &data(0x3000, 9));
    fake.open().install(&old, OURS_WATCHED, &mut quiet).unwrap();
    fake.sent.clear();

    let (application, fpga) = (data(0x1300, 3), data(0x3457, 5));
    let stages = update(&mut fake, &pair(&application, &fpga, Kind::Vendor)).unwrap();
    assert_eq!(
        stages,
        [Stage::Mark, Stage::Fpga(Progress::Check), Stage::Application(Progress::Check), Stage::Commit]
    );
    assert_eq!(
        order(&fake.sent),
        [
            // the present application keeps its own watchdog flag, and only loses "whole"
            (wire::COMMIT, wire::WATCHDOG),
            (wire::PROGRAM, wire::MEMORY_FPGA),
            (wire::PROGRAM, wire::MEMORY_CODE),
            (wire::COMMIT, wire::FPGA_WHOLE),
        ]
    );
    assert_eq!(fake.sim.bytes(APPLICATION.start, application.len()), application);
    assert_eq!(fake.sim.fpga_bytes(0, fpga.len()), fpga);
    assert_eq!(fake.sim.fpga_bytes(u32::try_from(fpga.len()).unwrap(), 1), [0xFF], "filled up");
    assert_eq!(fake.start(), RUN);
}

#[test]
fn an_update_writes_only_what_differs_and_nothing_twice() {
    let mut fake = Fake::new();
    let (application, fpga) = (data(0x500, 0), data(0x1000, 5));
    fake.sim.put_fpga(0, &fpga);
    let first = pair(&application, &fpga, Kind::Vendor);
    assert_eq!(update(&mut fake, &first).unwrap(), [Stage::Application(Progress::Check), Stage::Commit]);
    assert!(!fake.sim.fpga_log.iter().any(|op| !matches!(op, Op::Read(..))), "U38 was only read");

    fake.sent.clear();
    assert!(update(&mut fake, &first).unwrap().is_empty());
    assert!(order(&fake.sent).is_empty(), "all of it is there");

    // the same images as another kind: only the record is wrong
    assert_eq!(update(&mut fake, &pair(&application, &fpga, OURS_WATCHED)).unwrap(), [Stage::Commit]);
    assert_eq!(order(&fake.sent), [(wire::COMMIT, wire::FPGA_WHOLE | wire::WATCHDOG)]);

    // only the FPGA image differs: the application is not touched
    let erased = fake.sim.erased();
    let stages = update(&mut fake, &pair(&application, &data(0x1000, 6), OURS_WATCHED)).unwrap();
    assert_eq!(stages, [Stage::Mark, Stage::Fpga(Progress::Check), Stage::Commit]);
    assert_eq!(fake.sim.erased(), erased);
}

#[test]
fn an_fpga_read_back_that_differs_stops_before_the_application_and_a_repeat_succeeds() {
    let mut fake = Fake::with(|command, sim, _| {
        if command[1] == wire::PROGRAM && command[2] == wire::MEMORY_FPGA && command[4..8] == [0, 0, 0, 0] {
            sim.put_fpga(8, &[0; 4]);
        }
        true
    });
    let old = data(0x500, 0);
    fake.sim.put_fpga(0, &data(0x2000, 9));
    installed(&mut fake, &old);
    let new = pair(&data(0x700, 1), &data(0x2000, 5), Kind::Vendor);
    let error = update(&mut fake, &new).unwrap_err();
    assert!(matches!(error, BootError::ReadBack { .. }), "{error:?}");
    assert!(error.to_string().contains("can be run again"), "{error}");
    assert_eq!(fake.sim.bytes(APPLICATION.start, old.len()), old, "the application was not touched");
    assert_eq!(fake.start(), Start::Wait(DeviceWait::FpgaNotWhole));

    fake.tamper = None;
    update(&mut fake, &new).unwrap();
    assert_eq!(fake.start(), RUN);
}

#[test]
fn an_application_read_back_that_differs_is_not_committed() {
    let mut fake = Fake::with(|command, sim, _| {
        if command[1] == wire::PROGRAM && command[2] == wire::MEMORY_CODE && command[4..8] == [0, 0x10, 0, 0]
        {
            sim.put(APPLICATION.start + 8, &[0; 4]);
        }
        true
    });
    let new = pair(&data(0x700, 1), &data(0x1000, 5), Kind::Vendor);
    let error = update(&mut fake, &new).unwrap_err();
    assert!(error.to_string().contains("It was not committed"), "{error}");
    assert!(!fake.codes().contains(&wire::COMMIT));
    assert_eq!(fake.start(), Start::Wait(DeviceWait::NoRecord));
}

#[test]
fn a_record_no_application_can_match_does_not_stop_an_update() {
    let mut fake = Fake::new();
    let old = Image::application(&data(0x500, 0)).unwrap();
    // 6 bytes are not whole words: no host of ours writes that, and the command cannot say it
    let record = logica_dla_bootloader::record::Record {
        length: 6,
        crc: old.crc(),
        kind: KIND_VENDOR,
        flags: wire::FPGA_WHOLE,
    };
    logica_dla_bootloader::record::append(&mut fake.sim, &record).unwrap();
    assert_eq!(fake.start(), Start::Wait(DeviceWait::Damaged));
    update(&mut fake, &pair(&data(0x700, 1), &data(0x1000, 5), Kind::Vendor)).unwrap();
    assert_eq!(fake.start(), RUN);
}

// Boot selection and restart

#[test]
fn the_boot_selection_is_stored_and_reported() {
    let mut fake = Fake::new();
    installed(&mut fake, &data(0x100, 0));
    let mut bootloader = fake.open();
    assert!(!bootloader.stays().unwrap());
    bootloader.set_boot_selection(true).unwrap();
    assert!(bootloader.stays().unwrap());
    assert_eq!(fake.sim.bytes(SETTINGS.start + 4, 1), [1]);
    assert_eq!(fake.start(), Start::Wait(DeviceWait::BootSelection));
    fake.open().set_boot_selection(false).unwrap();
    assert_eq!(fake.start(), RUN);
}

#[test]
fn a_restart_is_sent_and_does_not_wait_for_a_reply() {
    let mut fake = Fake::new();
    fake.open().restart().unwrap();
    assert_eq!(fake.sim.resets, 1);
    assert_eq!(fake.codes().last(), Some(&wire::RESTART));
}

// Timeouts

#[test]
fn long_operations_get_longer_timeouts() {
    let short = timeout(&wire::version());
    let erase = timeout(&wire::erase(0, 0x1000).unwrap());
    let small = timeout(&wire::check(0, 0x1000, 0x1000).unwrap());
    let large = timeout(&wire::check(1, 0, 0xB_8000).unwrap());
    assert!(erase > short);
    assert!(large > small && large > Duration::from_secs(30), "{large:?}");
    assert!(timeout(&wire::commit(1, 0, 0x6_0000, 0).unwrap()) > Duration::from_secs(5));
}

// The link over a transport

fn reply(code: u8, bytes: &[(usize, u8)]) -> Vec<u8> {
    let mut reply = vec![0; REPLY_BYTES];
    reply[..3].copy_from_slice(&[0x0A, code, 1]);
    for &(at, value) in bytes {
        reply[at] = value;
    }
    reply
}

#[test]
fn the_usb_link_sends_on_0x02_and_reads_on_0x82() {
    let transport = ReplayTransport::new(vec![
        Step::BulkOut { endpoint: 0x02, data: vec![0x0A, 0x81, 0, 0] },
        Step::BulkIn { endpoint: 0x82, len: 1024, data: reply(0x81, &[(3, 0x61), (9, 2)]) },
        Step::BulkOut { endpoint: 0x02, data: vec![0x0A, 0xC0, 0, 0] },
        Step::BulkIn { endpoint: 0x82, len: 1024, data: reply(0xC0, &[(4, 1), (5, 4)]) },
        Step::BulkOut { endpoint: 0x02, data: vec![0x0A, 0x90, 0, 0] },
    ]);
    let mut bootloader = Bootloader::identify(UsbLink::new(transport)).unwrap();
    bootloader.restart().unwrap();
    assert!(bootloader.into_link().transport.finished());
}

#[test]
fn a_silent_usb_device_times_out_instead_of_hanging() {
    let transport = ReplayTransport::new(vec![
        Step::BulkOut { endpoint: 0x02, data: vec![0x0A, 0x81, 0, 0] },
        Step::BulkInPending { endpoint: 0x82, len: 1024 },
    ]);
    let error = Bootloader::identify(UsbLink::new(transport)).err().unwrap();
    assert_eq!(error, BootError::NoReply { command: wire::VERSION });
}

// Replacing the bootloader

/// A bootloader image of ours: the entry, the mark, the configuration word, then code.
fn bootloader_image(bytes: usize, salt: u8) -> Vec<u8> {
    let mut image = data(bytes, salt);
    image[4..8].copy_from_slice(&wire::BOOTLOADER_MARK);
    image[wire::CONFIGURATION_WORD_AT..wire::CONFIGURATION_WORD_AT + 4]
        .copy_from_slice(&wire::CONFIGURATION_NOT_SET.to_le_bytes());
    image
}

#[test]
fn the_bootloader_is_replaced_and_the_application_still_starts() {
    let mut fake = Fake::new();
    fake.sim.put(0, &bootloader_image(0xE00, 1));
    installed(&mut fake, &data(0x3000, 9));
    let new = bootloader_image(0xFE8, 2);
    let mut steps = Vec::new();
    fake.open().replace(&new, &mut |step| steps.push(step)).unwrap();
    assert_eq!(fake.sim.bytes(0, new.len()), new);
    assert!(fake.sim.bytes(0, 0x1000)[new.len()..].iter().all(|&byte| byte == 0xFF));
    assert_eq!(steps.last(), Some(&Progress::Commit));
    // staged, checked, replaced, read back in place; nothing else
    let codes = fake.codes();
    assert_eq!(codes.last(), Some(&wire::CHECK));
    assert_eq!(codes.iter().filter(|&&code| code == wire::REPLACE).count(), 1);
    assert_eq!(fake.start(), RUN, "the application and its record are untouched");
}

#[test]
fn a_file_that_is_not_a_bootloader_of_ours_replaces_nothing() {
    let mut fake = Fake::new();
    let old = bootloader_image(0xE00, 1);
    fake.sim.put(0, &old);
    fake.sim.log.clear();
    let refused = |fake: &mut Fake, file: &[u8], why: &str| {
        let error = fake.open().replace(file, &mut quiet).unwrap_err().to_string();
        assert!(error.contains(why), "{error}");
        assert!(error.contains("Nothing was written") || error.contains("room for it"), "{error}");
    };
    let mut no_mark = bootloader_image(0x800, 2);
    no_mark[4] = b'X';
    refused(&mut fake, &no_mark, "does not carry the mark LGCA");
    // a configuration word that is set could change the memory split or the boot pin
    let mut configured = bootloader_image(0x800, 2);
    configured[wire::CONFIGURATION_WORD_AT + 3] = 0x77;
    refused(&mut fake, &configured, "configuration word");
    refused(&mut fake, &bootloader_image(0x1004, 2), "room for it");
    refused(&mut fake, &data(0x10, 2), "does not carry the mark");
    assert!(!writes_to_flash(&fake.sim));
    assert!(!fake.codes().contains(&wire::REPLACE));
    assert_eq!(fake.sim.bytes(0, old.len()), old);
}

#[test]
fn an_application_that_reaches_the_staging_sector_is_not_overwritten() {
    let mut fake = Fake::new();
    fake.sim.put(0, &bootloader_image(0xE00, 1));
    installed(&mut fake, &data(0x62004, 9));
    fake.sim.log.clear();
    let error = fake.open().replace(&bootloader_image(0x800, 2), &mut quiet).unwrap_err().to_string();
    assert!(error.contains("reaches the sector"), "{error}");
    assert!(!writes_to_flash(&fake.sim));
    assert_eq!(fake.start(), RUN);
}

#[test]
fn a_staged_bootloader_that_reads_back_wrong_leaves_the_one_in_place() {
    let old = bootloader_image(0xE00, 1);
    // one byte of the staged copy flips after it was programmed
    let mut fake = Fake::with(|command, sim, _| {
        if command[1] == wire::PROGRAM {
            let address = u32::from_le_bytes([command[4], command[5], command[6], command[7]]);
            if address == wire::STAGED_BOOTLOADER_START + 0x100 {
                sim.put(address, &[0x00]);
            }
        }
        true
    });
    fake.sim.put(0, &old);
    let error = fake.open().replace(&bootloader_image(0x800, 2), &mut quiet).unwrap_err();
    assert!(matches!(error, BootError::ReadBack { .. }), "{error}");
    assert!(error.to_string().contains("was not touched"), "{error}");
    assert!(!fake.codes().contains(&wire::REPLACE));
    assert_eq!(fake.sim.bytes(0, old.len()), old);
}

#[test]
fn a_stream_that_arrives_whole_leaves_its_endpoint_alone() {
    let steps = (0..3).map(|n| Step::BulkIn { endpoint: 0x81, len: 1024, data: vec![n; 1024] }).collect();
    let mut link = UsbLink::new(ReplayTransport::new(steps));
    let mut got = Vec::new();
    link.read_stream(0x81, 3072, 1024, Duration::from_millis(10), &mut |part| {
        got.push(part[0]);
        true
    })
    .unwrap();
    assert_eq!(got, [0, 1, 2]);
    assert!(link.transport.cleared().is_empty());
    assert!(link.transport.finished());
}

#[test]
fn a_stream_the_reader_ends_has_its_endpoint_started_again() {
    let mut steps = vec![
        Step::BulkIn { endpoint: 0x81, len: 1024, data: vec![1; 1024] },
        Step::BulkIn { endpoint: 0x81, len: 1024, data: vec![2; 1024] },
    ];
    // READS_WAITING reads wait at once, and one more was asked for when the first came: these are
    // still waiting when the reader ends it
    steps.extend((0..super::READS_WAITING - 1).map(|_| Step::BulkInPending { endpoint: 0x81, len: 1024 }));
    let mut link = UsbLink::new(ReplayTransport::new(steps));
    let mut got = Vec::new();
    let whole = link
        .read_stream(0x81, 1 << 20, 1024, Duration::from_millis(10), &mut |part| {
            got.push(part[0]);
            got.len() < 2
        })
        .unwrap();
    assert!(!whole);
    assert_eq!(got, [1, 2]);
    assert_eq!(link.transport.cleared(), [0x81], "the firmware ends its stream when the endpoint is cleared");
    // nothing of the stream is asked for when the next command goes: it would meet a burst (#300)
    assert!(link.transport.reap(Duration::ZERO).unwrap_err().0.contains("no completion left"));
}

#[test]
fn a_stream_that_stops_or_fails_has_its_endpoint_started_again() {
    // nothing more comes: the reader is asked, waits once more, then gives up; the read that
    // never finishes is cancelled and the endpoint cleared
    let mut link = UsbLink::new(ReplayTransport::new(vec![
        Step::BulkIn { endpoint: 0x81, len: 1024, data: vec![7; 1024] },
        Step::BulkInPending { endpoint: 0x81, len: 1024 },
    ]));
    let (mut taken, mut quiet) = (0, 0);
    let whole = link
        .read_stream(0x81, 2048, 1024, Duration::from_millis(10), &mut |part| {
            taken += part.len();
            quiet += usize::from(part.is_empty());
            quiet < 2
        })
        .unwrap();
    assert!(!whole);
    assert_eq!((taken, quiet), (1024, 2));
    assert_eq!(link.transport.cleared(), [0x81]);

    // an empty read ends the stream; also then
    let mut link = UsbLink::new(ReplayTransport::new(vec![Step::BulkIn {
        endpoint: 0x81,
        len: 1024,
        data: Vec::new(),
    }]));
    let error = link.read_stream(0x81, 1024, 1024, Duration::from_millis(10), &mut |_| true).unwrap_err();
    assert!(error.to_string().contains("ended after 0 of 1024 bytes"), "{error}");
    assert_eq!(link.transport.cleared(), [0x81, 0x02, 0x82], "an error may have come from any of them");
}

#[test]
fn a_command_with_a_stream_goes_once_the_streams_reads_wait() {
    // the reads first, then the command and its reply; what of the stream comes before the
    // reply is kept, and handed on after it
    let mut link = UsbLink::new(ReplayTransport::new(vec![
        Step::BulkIn { endpoint: 0x81, len: 1024, data: vec![1; 1024] },
        Step::BulkIn { endpoint: 0x81, len: 1024, data: vec![2; 1024] },
        Step::BulkOut { endpoint: 0x02, data: vec![0x0A, 0xDB] },
        Step::BulkIn { endpoint: 0x82, len: 1024, data: vec![0x0A, 0xDB, 1] },
    ]));
    let order = std::cell::RefCell::new(Vec::new());
    let stream = Stream {
        endpoint: 0x81,
        total: 2048,
        chunk: 1024,
        timeout: Duration::from_millis(10),
        when_quiet: None,
    };
    let whole = link
        .command_then_stream(
            &[0x0A, 0xDB],
            &mut |reply| {
                order.borrow_mut().push(reply[2] + 100);
                Ok(())
            },
            stream,
            &mut (),
            &mut |part| {
                order.borrow_mut().push(part[0]);
                true
            },
        )
        .unwrap();
    assert!(whole);
    assert_eq!(*order.borrow(), [101, 1, 2], "the reply first, then the stream in its order");
    assert_eq!(link.transport.cleared(), [0x81], "once, for a halt an earlier program left");
    assert!(link.transport.finished());
}

#[test]
fn a_refused_command_ends_its_stream_before_it_began() {
    // (the replay finishes transfers in the order they were made, so the stream's read
    // brings data here; nothing of it is handed on after a refusal)
    let mut link = UsbLink::new(ReplayTransport::new(vec![
        Step::BulkIn { endpoint: 0x81, len: 1024, data: vec![9; 1024] },
        Step::BulkOut { endpoint: 0x02, data: vec![0x0A, 0xDB] },
        Step::BulkIn { endpoint: 0x82, len: 1024, data: vec![0x0A, 0xDB, 0] },
    ]));
    let stream = Stream {
        endpoint: 0x81,
        total: 1024,
        chunk: 1024,
        timeout: Duration::from_millis(10),
        when_quiet: None,
    };
    let mut taken = 0;
    let error = link
        .command_then_stream(
            &[0x0A, 0xDB],
            &mut |_| Err(DeviceError::new("refused")),
            stream,
            &mut (),
            &mut |_| {
                taken += 1;
                true
            },
        )
        .unwrap_err();
    assert_eq!((error.0.as_str(), taken), ("refused", 0));
    assert_eq!(
        link.transport.cleared(),
        [0x81, 0x81],
        "before the stream, and again with the waiting reads cancelled"
    );
}

/// A relay begun with a command that changes nothing, taking `pieces` pieces of it.
fn relayed(usb: crate::recover::tests::Stuck, pieces: usize) -> (Result<bool, String>, usize, Vec<u8>) {
    let mut link = UsbLink::new(usb).with_reads_waiting(4);
    let stream = Stream {
        endpoint: 0x81,
        total: usize::MAX,
        chunk: 1024,
        timeout: Duration::from_millis(10),
        when_quiet: None,
    };
    let mut taken = 0;
    let ended = link.command_then_stream(
        &crate::ours_wire::describe(),
        &mut |_| Ok(()),
        stream,
        &mut (),
        &mut |_| {
            taken += 1;
            taken < pieces
        },
    );
    (ended.map_err(|error| error.0), taken, link.transport.cleared)
}

#[test]
fn a_halt_that_an_earlier_program_left_does_not_fail_the_next_stream() {
    use crate::recover::tests::Stuck;

    let (ended, taken, cleared) = relayed(Stuck::new(&[0x81]), 3);
    assert_eq!((ended, taken), (Ok(false), 3));
    assert_eq!(cleared, [0x81, 0x81], "before the first read and at the stop");
}

#[test]
fn a_stall_of_the_stream_itself_is_told_and_not_cleared_away() {
    use crate::recover::tests::Stuck;

    // the stream fails with its first read, and after some of it came
    for after in [0, 5] {
        let usb = Stuck { fails: vec![0x81], after, ..Stuck::new(&[]) };
        let (ended, _, cleared) = relayed(usb, 100);
        assert!(ended.unwrap_err().contains("0x81 stalled"), "after {after}");
        // the endpoints are started again after the failure, for the next capture
        assert_eq!(cleared, [0x81, 0x81, 0x02, 0x82], "after {after}");
    }
    // one that cannot be cleared is told before a command goes
    let (ended, taken, cleared) = relayed(Stuck { deaf: true, ..Stuck::new(&[0x81]) }, 3);
    assert!(ended.is_err());
    assert_eq!((taken, cleared), (0, vec![0x81]));
}

/// A transport that answers every read of a stream at once and counts what waits.
#[derive(Default)]
struct Counting {
    waiting: std::collections::VecDeque<(u64, usize)>,
    most: usize,
    cancelled: usize,
    cleared: usize,
    /// How often everything that waits was cancelled.
    cancels: usize,
    next: u64,
    /// The pieces after which no read finishes any more, as from a design that fell silent.
    silent_after: Option<u64>,
    /// The pieces after which the device is gone: the waiting reads fail, as does every call.
    unplugged_after: Option<u64>,
    reaped: u64,
    /// What the read that fails then has brought.
    brought: Vec<u8>,
}

impl Transport for Counting {
    fn gone(&mut self) -> bool {
        false
    }

    fn control_in(&mut self, _: ControlRequest, _: usize, _: Duration) -> Result<Vec<u8>, DeviceError> {
        Err(DeviceError::new("A stream has no control requests."))
    }
    fn control_out(&mut self, _: ControlRequest, _: &[u8], _: Duration) -> Result<(), DeviceError> {
        Err(DeviceError::new("A stream has no control requests."))
    }
    fn submit_bulk_in(&mut self, _: u8, len: usize) -> Result<u64, DeviceError> {
        self.next += 1;
        self.waiting.push_back((self.next, len));
        self.most = self.most.max(self.waiting.len());
        Ok(self.next)
    }
    fn submit_bulk_out(&mut self, _: u8, _: Vec<u8>) -> Result<u64, DeviceError> {
        Err(DeviceError::new("This stream has no command."))
    }
    fn reap(&mut self, _: Duration) -> Result<Option<TransferDone>, DeviceError> {
        if self.unplugged_after.is_some_and(|pieces| self.reaped >= pieces) {
            self.waiting.pop_front();
            return Err(DeviceError::new("The device is gone."));
        }
        if self.silent_after.is_some_and(|pieces| self.reaped >= pieces) {
            return Ok(None);
        }
        self.reaped += 1;
        Ok(self.waiting.pop_front().map(|(id, len)| TransferDone { id, data: vec![0; len] }))
    }
    fn take_failed(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.brought)
    }
    fn cancel_all(&mut self) {
        self.cancels += 1;
        self.cancelled += self.waiting.len();
        self.waiting.clear();
    }
    fn clear_halt(&mut self, _: u8) -> Result<(), DeviceError> {
        self.cleared += 1;
        match self.unplugged_after {
            Some(_) => Err(DeviceError::new("The device is gone.")),
            None => Ok(()),
        }
    }
}

#[test]
fn a_stream_keeps_as_many_reads_waiting_as_asked_and_cancels_them_when_it_stops() {
    for (asked, most) in [(0, 1), (1, 1), (32, 32), (256, 256)] {
        let mut link = UsbLink::new(Counting::default()).with_reads_waiting(asked);
        let mut pieces = 0;
        let whole = link
            .read_stream(0x81, usize::MAX, 1024, Duration::from_millis(10), &mut |_| {
                pieces += 1;
                pieces < 600
            })
            .unwrap();
        assert!(!whole);
        assert_eq!(link.transport.most, most, "asked for {asked}");
        assert_eq!(link.transport.cancelled, most - 1, "asked for {asked}");
        assert!(link.transport.waiting.is_empty());
        assert_eq!(link.transport.cleared, 1);
    }
    // a stream shorter than that never has more waiting than it needs, and ends by itself
    let mut link = UsbLink::new(Counting::default()).with_reads_waiting(256);
    assert!(link.read_stream(0x81, 3072, 1024, Duration::from_millis(10), &mut |_| true).unwrap());
    assert_eq!((link.transport.most, link.transport.cancelled, link.transport.cleared), (3, 0, 0));
}

#[test]
fn what_a_failed_read_had_brought_is_the_streams_last_part() {
    let failing = || Counting { unplugged_after: Some(2), brought: vec![7; 3072], ..Counting::default() };
    let mut link = UsbLink::new(failing());
    let mut pieces = Vec::new();
    let error = link
        .read_stream(0x81, usize::MAX, 4096, Duration::ZERO, &mut |piece| {
            pieces.push(piece.len());
            true
        })
        .unwrap_err();
    assert_eq!(pieces, [4096, 4096, 3072]);
    assert!(error.0.contains("failed after 11264 bytes"), "{error}");
    // the reader had enough with it: that is no failure
    let mut link = UsbLink::new(failing());
    let ended = link.read_stream(0x81, usize::MAX, 4096, Duration::ZERO, &mut |piece| piece.len() != 3072);
    assert_eq!(ended, Ok(false));
}

#[test]
fn a_stop_with_the_default_reads_waiting_cancels_them_all_at_once() {
    // ended by the reader while data comes, and while nothing comes (a trigger not yet fired)
    for silent_after in [None, Some(10)] {
        let transport = Counting { silent_after, ..Counting::default() };
        let mut link = UsbLink::new(transport);
        let mut pieces = 0;
        let whole = link
            .read_stream(0x81, usize::MAX, 1024, Duration::from_millis(10), &mut |part| {
                pieces += 1;
                pieces < 20 && !part.is_empty()
            })
            .unwrap();
        assert!(!whole);
        // one call for all of them, so that a stop does not wait for one read after another
        assert_eq!((link.transport.cancels, link.transport.cleared), (1, 1));
        assert!(link.transport.cancelled >= super::READS_WAITING - 1);
        assert!(link.transport.waiting.is_empty());
    }
}

#[test]
fn a_device_unplugged_with_reads_waiting_ends_the_stream_and_cancels_them() {
    let mut link = UsbLink::new(Counting { unplugged_after: Some(10), ..Counting::default() });
    let mut pieces = 0;
    let error = link
        .read_stream(0x81, usize::MAX, 1024, Duration::from_millis(10), &mut |_| {
            pieces += 1;
            true
        })
        .unwrap_err();
    assert!(error.to_string().contains("The device is gone."), "{error}");
    assert_eq!(pieces, 10);
    // the failure to start the endpoint again is not what is reported
    assert_eq!((link.transport.cancels, link.transport.cleared), (1, 1));
    assert_eq!(link.transport.cancelled, super::READS_WAITING - 1);
    assert!(link.transport.waiting.is_empty());
}

#[test]
fn a_command_that_failed_does_not_keep_the_next_one_from_its_answer() {
    use crate::recover::tests::Stuck;
    let describe = crate::ours_wire::describe();
    for fails in super::COMMAND_ENDPOINTS {
        let mut link = UsbLink::new(Stuck { fails: vec![fails], ..Stuck::new(&[]) });
        let failed = link.send(&describe).and_then(|()| link.receive(Duration::from_secs(1)));
        assert!(failed.unwrap_err().0.contains(&format!("0x{fails:02x}")));
        // both, as the computer and the analyser may no longer agree on either
        assert_eq!(link.transport.cleared, super::COMMAND_ENDPOINTS);
        assert!(link.transport.stopped.is_empty());
        link.send(&describe).unwrap();
        let reply = link.receive(Duration::from_secs(1)).unwrap().unwrap();
        assert!(crate::ours_wire::parse_describe(&reply).is_ok(), "{reply:02x?}");
    }
}

#[test]
fn a_command_that_is_not_taken_starts_its_endpoint_again() {
    let mut link =
        UsbLink::new(ReplayTransport::new(vec![Step::BulkInPending { endpoint: 0x82, len: 1024 }]));
    // a reply that does not come is no error: the caller may go on waiting
    assert_eq!(link.receive(Duration::from_millis(1)).unwrap(), None);
    assert!(link.transport.cleared().is_empty());
    let mut link = UsbLink::new(Untaken::default());
    assert!(link.send(&[0x0A, 0xD0]).unwrap_err().0.contains("did not take the command"));
    assert_eq!((link.transport.0.as_slice(), link.transport.1), (&super::COMMAND_ENDPOINTS[..], 1));
}

/// Takes no command. The endpoints that were started again, and how often all was cancelled.
#[derive(Default)]
struct Untaken(Vec<u8>, u32);

impl Transport for Untaken {
    fn gone(&mut self) -> bool {
        false
    }

    fn control_in(&mut self, _: ControlRequest, _: usize, _: Duration) -> Result<Vec<u8>, DeviceError> {
        Err(DeviceError::new("No control requests."))
    }
    fn control_out(&mut self, _: ControlRequest, _: &[u8], _: Duration) -> Result<(), DeviceError> {
        Err(DeviceError::new("No control requests."))
    }
    fn submit_bulk_in(&mut self, _: u8, _: usize) -> Result<u64, DeviceError> {
        Ok(1)
    }
    fn submit_bulk_out(&mut self, _: u8, _: Vec<u8>) -> Result<u64, DeviceError> {
        Ok(1)
    }
    fn reap(&mut self, _: Duration) -> Result<Option<TransferDone>, DeviceError> {
        Ok(None)
    }
    fn cancel_all(&mut self) {
        self.1 += 1;
    }
    fn clear_halt(&mut self, endpoint: u8) -> Result<(), DeviceError> {
        assert_eq!(self.1, 1, "cancelled first");
        self.0.push(endpoint);
        Ok(())
    }
}

#[test]
fn a_stream_that_fails_leaves_every_endpoint_ready_and_says_whose_failure_it_was() {
    use crate::recover::tests::Stuck;
    let describe = crate::ours_wire::describe();
    let stream = |when_quiet| Stream {
        endpoint: 0x81,
        total: usize::MAX,
        chunk: 1024,
        timeout: Duration::ZERO,
        when_quiet,
    };
    for fails in [0x81, 0x02, 0x82] {
        let after = u32::from(fails == 0x81) * 5;
        let mut link = UsbLink::new(Stuck { fails: vec![fails], after, ..Stuck::new(&[]) });
        let error = if fails == 0x81 {
            link.read_stream(0x81, usize::MAX, 1024, Duration::ZERO, &mut |_| true).unwrap_err().0
        } else {
            // the command that starts it
            link.command_then_stream(&describe, &mut |_| Ok(()), stream(None), &mut (), &mut |_| true)
                .unwrap_err()
                .0
        };
        assert!(error.contains(&format!("0x{fails:02x}")), "{error}");
        assert_eq!(error.contains("The stream failed after 5120 bytes"), fails == 0x81, "{error}");
        // a stream that a command starts clears its endpoint before it, too
        let before = usize::from(fails != 0x81);
        assert_eq!(link.transport.cleared[before..], [0x81, 0x02, 0x82], "{fails:#x}");
        link.send(&describe).unwrap();
        assert!(link.receive(Duration::from_secs(1)).unwrap().is_some());
    }
    // a command sent beside a quiet stream: its transfer fails, or no reply comes
    let spoken = stream(Some(KeepAlive { command: [0x0A, 0xD3], every: Duration::ZERO }));
    for (reply, why) in [
        (Reply::Fails, "A command beside the stream failed after 0 bytes. Stalled."),
        (Reply::Never, "The analyser did not answer the command."),
    ] {
        let mut link = UsbLink::new(Quiet { reply, ..Quiet::default() });
        let error = link.stream(None, spoken, &mut (), &mut |_| true).unwrap_err().0;
        assert!(error.contains(why), "{error}");
        assert_eq!(link.transport.cleared, [0x81, 0x02, 0x82]);
        assert!(link.transport.reads.is_empty(), "nothing is asked for any more");
    }
    // a transport that cannot take the reads back: no command goes, and the stream says why it ended
    let mut link = UsbLink::new(Counting { silent_after: Some(3), ..Counting::default() });
    let error = link.stream(None, spoken, &mut (), &mut |_| true).unwrap_err().0;
    assert!(error.contains("after 3072 bytes") && error.contains("cannot be taken back"), "{error}");
}

/// What comes of the reply to a command.
#[derive(Default, PartialEq)]
enum Reply {
    #[default]
    Comes,
    Fails,
    Never,
}

/// A stream that stays quiet: its reads wait, and a command's two transfers finish.
#[derive(Default)]
struct Quiet {
    reads: Vec<u64>,
    finished: std::collections::VecDeque<TransferDone>,
    commands: Vec<Vec<u8>>,
    reply: Reply,
    cleared: Vec<u8>,
    next: u64,
}

impl Transport for Quiet {
    fn gone(&mut self) -> bool {
        false
    }

    fn control_in(&mut self, _: ControlRequest, _: usize, _: Duration) -> Result<Vec<u8>, DeviceError> {
        Err(DeviceError::new("A stream has no control requests."))
    }
    fn control_out(&mut self, _: ControlRequest, _: &[u8], _: Duration) -> Result<(), DeviceError> {
        Err(DeviceError::new("A stream has no control requests."))
    }
    fn submit_bulk_in(&mut self, endpoint: u8, _: usize) -> Result<u64, DeviceError> {
        self.next += 1;
        if endpoint == 0x81 {
            self.reads.push(self.next);
        } else if self.reply != Reply::Never {
            self.finished.push_back(TransferDone { id: self.next, data: vec![0x0A; 64] });
        }
        Ok(self.next)
    }
    fn submit_bulk_out(&mut self, _: u8, data: Vec<u8>) -> Result<u64, DeviceError> {
        assert!(self.reads.is_empty(), "the stream is asked for while a command goes");
        self.next += 1;
        self.commands.push(data);
        self.finished.push_back(TransferDone { id: self.next, data: Vec::new() });
        Ok(self.next)
    }
    fn reap(&mut self, _: Duration) -> Result<Option<TransferDone>, DeviceError> {
        let done = self.finished.pop_front();
        if self.reply == Reply::Fails && done.as_ref().is_some_and(|done| !done.data.is_empty()) {
            return Err(DeviceError::new("Stalled."));
        }
        Ok(done)
    }
    fn failed_endpoint(&self) -> Option<u8> {
        (self.reply == Reply::Fails).then_some(0x82)
    }
    fn cancel_all(&mut self) {
        self.reads.clear();
    }
    fn take_back(&mut self, endpoint: u8) -> Result<Vec<TransferDone>, DeviceError> {
        assert_eq!(endpoint, 0x81);
        self.reads.clear();
        Ok(Vec::new())
    }
    fn clear_halt(&mut self, endpoint: u8) -> Result<(), DeviceError> {
        self.cleared.push(endpoint);
        Ok(())
    }
}

#[test]
fn a_quiet_stream_is_sent_its_command_as_rarely_as_asked_and_the_reply_is_not_data() {
    let mut link = UsbLink::new(Quiet::default());
    let every = Duration::from_millis(50);
    let stream = Stream {
        endpoint: 0x81,
        total: usize::MAX,
        chunk: 1024,
        timeout: Duration::from_millis(10),
        when_quiet: Some(KeepAlive { command: [0x0A, 0xD3], every }),
    };
    let (mut waits, mut data) = (0, 0);
    let whole = link.stream(None, stream, &mut (), &mut |piece| {
        data += piece.len();
        waits += 1;
        waits < 13
    });
    assert_eq!((whole, data), (Ok(false), 0), "the reply is not the stream's");
    // after the fifth and the tenth quiet wait of 10 ms
    assert_eq!(link.transport.commands, [[0x0A, 0xD3], [0x0A, 0xD3]]);
    assert!(link.transport.finished.is_empty(), "no reply is left for the next command");
}

/// A stream of three reads of 4 KiB, two waiting at once, that is spoken to after 20 ms of quiet:
/// the numbers its pieces begin with and their lengths, over a replay of `steps`.
fn spoken_to(steps: Vec<Step>) -> Vec<(u8, usize)> {
    let mut link = UsbLink::new(ReplayTransport::new(steps)).with_reads_waiting(2);
    let stream = Stream {
        endpoint: 0x81,
        total: 3 * 4096,
        chunk: 4096,
        timeout: Duration::from_millis(10),
        when_quiet: Some(KeepAlive { command: [0x0A, 0xD3], every: Duration::from_millis(20) }),
    };
    let mut got = Vec::new();
    let whole = link.stream(None, stream, &mut (), &mut |piece| {
        got.extend(piece.first().map(|&first| (first, piece.len())));
        true
    });
    assert_eq!(whole, Ok(true));
    assert!(link.transport.finished(), "every step of the replay, in its order");
    assert!(link.transport.cleared().is_empty(), "the relay runs on");
    got
}

fn stream_read(first: u8, len: usize) -> Step {
    Step::BulkIn { endpoint: 0x81, len, data: vec![first; len] }
}

const STREAM_WAITS: Step = Step::BulkInPending { endpoint: 0x81, len: 4096 };

#[test]
fn no_command_leaves_while_a_read_waits_and_the_stream_goes_on_after_it() {
    let got = spoken_to(vec![
        stream_read(1, 4096),
        STREAM_WAITS,
        STREAM_WAITS,
        // the replay refuses any other order
        Step::TakeBack { endpoint: 0x81, data: Vec::new() },
        Step::BulkOut { endpoint: 0x02, data: vec![0x0A, 0xD3] },
        Step::BulkIn { endpoint: 0x82, len: 1024, data: vec![0x0A, 0xD3, 0, 8] },
        stream_read(2, 4096),
        stream_read(3, 4096),
    ]);
    assert_eq!(got, [(1, 4096), (2, 4096), (3, 4096)]);
}

#[test]
fn a_stream_that_begins_while_its_reads_are_taken_back_loses_nothing_and_gets_no_command() {
    // one packet had come: it is handed on, and the next read asks for the rest of the piece
    let got = spoken_to(vec![
        stream_read(1, 4096),
        STREAM_WAITS,
        STREAM_WAITS,
        Step::TakeBack { endpoint: 0x81, data: vec![2; 1024] },
        stream_read(3, 3072),
        stream_read(4, 4096),
    ]);
    assert_eq!(got, [(1, 4096), (2, 1024), (3, 3072), (4, 4096)]);
}

/// One command, due once two pieces of the stream were read, and what it was answered.
#[derive(Default)]
struct Once {
    asked: u32,
    refused: bool,
    replies: Vec<Vec<u8>>,
}

impl Beside for Once {
    fn due(&mut self) -> Option<Vec<u8>> {
        self.asked += 1;
        (self.asked == 2).then(|| vec![0x0A, 0xDC, 7])
    }

    fn answered(&mut self, reply: &[u8]) -> Result<(), DeviceError> {
        self.replies.push(reply.to_vec());
        if self.refused { Err(DeviceError::new("It was refused.")) } else { Ok(()) }
    }
}

#[test]
fn a_command_that_is_due_goes_between_two_reads_and_what_they_had_brought_stays_in_order() {
    let stream = Stream {
        endpoint: 0x81,
        total: 3 * 4096,
        chunk: 4096,
        timeout: Duration::from_millis(10),
        when_quiet: None,
    };
    let before = |data: Vec<u8>| {
        vec![
            stream_read(1, 4096),
            STREAM_WAITS,
            // unlike the command that only keeps the relay, it goes also when the reads brought data
            Step::TakeBack { endpoint: 0x81, data },
            Step::BulkOut { endpoint: 0x02, data: vec![0x0A, 0xDC, 7] },
            Step::BulkIn { endpoint: 0x82, len: 1024, data: vec![0x0A, 0xDC, 1] },
        ]
    };
    for brought in [0, 1024] {
        let mut steps = before(vec![2; brought]);
        steps.extend([stream_read(3, 4096 - brought), stream_read(4, 4096)]);
        let mut link = UsbLink::new(ReplayTransport::new(steps)).with_reads_waiting(2);
        let (mut once, mut got) = (Once::default(), Vec::new());
        let whole = link.stream(None, stream, &mut once, &mut |piece| {
            got.push((piece[0], piece.len()));
            true
        });
        assert_eq!(whole, Ok(true));
        assert_eq!(once.replies, [[0x0A, 0xDC, 1]]);
        let all = [(1, 4096), (2, brought), (3, 4096 - brought), (4, 4096)];
        assert_eq!(got, all.into_iter().filter(|&(_, len)| len > 0).collect::<Vec<_>>());
        assert!(link.transport.finished() && link.transport.cleared().is_empty(), "the relay runs on");
    }
    // a reply that is not good enough ends the stream with its reason
    let mut link = UsbLink::new(ReplayTransport::new(before(Vec::new()))).with_reads_waiting(2);
    let mut once = Once { refused: true, ..Once::default() };
    let error = link.stream(None, stream, &mut once, &mut |_| true).unwrap_err();
    assert_eq!(error.0, "It was refused.");
}

#[test]
fn the_model_is_read_from_the_factory_block_without_writing() {
    // the second byte, or the first where the second was never written
    for (factory, model) in [
        ([0xFF, 0xFA], 0xFA),
        ([0xFF, 0xFC], 0xFC),
        ([0xFA, 0x00], 0xFA),
        ([0xFC, 0xFF], 0xFC),
        ([0xFF, 0xFF], 0xFF),
        ([0x12, 0x34], 0x34),
    ] {
        let mut fake = Fake::new();
        fake.sim.put(wire::MODEL_WORD_AT, &factory);
        assert_eq!(fake.open().model_byte(), Ok(model), "{factory:02x?}");
        assert!(!writes_to_flash(&fake.sim));
    }
}

#[test]
fn a_word_is_recovered_from_its_sum_for_every_byte_value_in_every_place() {
    for value in 0..=255u8 {
        for at in 0..4 {
            for fill in [0x00, 0xFF, 0x5A] {
                let mut word = [fill; 4];
                word[at] = value;
                assert_eq!(wire::word_of_crc32(wire::crc32(&word)), word, "{word:02x?}");
            }
        }
    }
}

#[test]
fn the_model_byte_is_chosen_as_the_firmware_chooses_it() {
    for first in 0..=255 {
        for second in 0..=255 {
            let theirs = logica_dla_firmware::identity::model([first, second]);
            assert_eq!(wire::model_byte([first, second, 0, 0]), theirs, "{first:#x} {second:#x}");
        }
    }
}

#[test]
fn reads_that_were_there_are_told_apart_from_reads_that_were_waited_for() {
    let reaps = Arc::new(Reaps::default());
    reaps.got(Duration::from_nanos(800));
    reaps.got(Duration::from_micros(12));
    reaps.got(Duration::from_micros(15));
    reaps.asked(Duration::from_micros(5));
    let sums =
        Reaped { ready: 1, waited: 2, waiting: Duration::from_micros(27), asking: Duration::from_micros(5) };
    assert_eq!(reaps.take(), sums);
    assert_eq!(reaps.take(), Reaped::default(), "each capture counts for itself");
    // a link that counts counts every read of a stream it took
    let mut link = UsbLink::new(Counting::default()).counting(Arc::clone(&reaps));
    assert!(link.read_stream(0x81, 32 * 1024, 1024, Duration::from_millis(10), &mut |_| true).unwrap());
    let got = reaps.take();
    assert_eq!(got.ready + got.waited, 32);
}
