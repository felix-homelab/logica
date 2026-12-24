//! An update of both images that stops at every single step: the power cut in the middle of each
//! erase and program, each command refused by the flash, each reply lost. After every one of them
//! the analyser starts the old pair, starts the new pair or waits, never a mix of the two, and the
//! update run again succeeds.

use logica_dla_bootloader::layout::RECORDS;
use logica_dla_bootloader::record::{append, scan};

use super::*;

const OURS: Kind = Kind::Ours { watchdog: true };

/// A firmware: both images and whose it is.
#[derive(Clone)]
struct Firmware {
    application: Vec<u8>,
    fpga: Vec<u8>,
    kind: Kind,
}

impl Firmware {
    fn new(salt: u8, kind: Kind) -> Self {
        Self { application: data(0x1200, salt), fpga: data(0x1400, salt ^ 0x3C), kind }
    }

    /// The file it is installed from: FNIRSI's, or a package of ours.
    fn file(&self) -> Vec<u8> {
        if self.kind == Kind::Vendor {
            package(&self.application, &self.fpga)
        } else {
            ours(&self.application, &self.fpga).encode().unwrap()
        }
    }

    fn held_by(&self, sim: &Sim) -> bool {
        sim.bytes(APPLICATION.start, self.application.len()) == self.application
            && sim.fpga_bytes(0, self.fpga.len()) == self.fpga
    }

    /// An analyser it was installed on, as the app installs it.
    fn installed(&self) -> Sim {
        let (result, analyser) = write(Analyser::new(), self);
        result.unwrap();
        analyser.sim
    }
}

/// The whole update with `new`, from the comparison to the restart.
fn write(analyser: Analyser, new: &Firmware) -> (Result<String, DeviceError>, Analyser) {
    let mut opened = open(analyser);
    let result = opened.run(&new.file(), &mut |_| {});
    (result, close(opened))
}

/// What the next start does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Left {
    Old,
    New,
    Waits(Wait),
}

/// The start decision. An application that starts is one of the two, with its own FPGA image and
/// with the watchdog only if its kind asks for it.
fn left(sim: &mut Sim, old: Option<&Firmware>, new: &Firmware) -> Left {
    let watchdog = match decide(sim) {
        Start::Wait(why) => return Left::Waits(why),
        Start::Application { watchdog } => watchdog,
    };
    let (left, runs) = if new.held_by(sim) {
        (Left::New, new)
    } else {
        (Left::Old, old.expect("nothing was installed before, and what starts is not the new pair"))
    };
    assert!(runs.held_by(sim), "an application starts with the other firmware's FPGA image");
    assert_eq!(watchdog, runs.kind == OURS, "the watchdog of {:?}", runs.kind);
    left
}

/// Runs the update again and again, stopped one step later each time (by `fault`, or by a power
/// cut without one), until it goes through. Returns what each stop left behind.
fn stopped_everywhere(
    before: &Sim,
    old: Option<&Firmware>,
    new: &Firmware,
    fault: Option<Fault>,
) -> Vec<Left> {
    let mut all = Vec::new();
    loop {
        let step = all.len();
        let mut analyser = Analyser::with(before.clone());
        match fault {
            Some(fault) => analyser.fault = Some((step, fault)),
            None => analyser.sim.power = Some(step),
        }
        let (result, mut analyser) = write(analyser, new);
        let stopped = if fault.is_some() { analyser.fault.is_none() } else { analyser.sim.dead };
        if !stopped {
            result.unwrap();
            assert_eq!(analyser.sim.resets, before.resets + 1);
            assert_eq!(left(&mut analyser.sim, old, new), Left::New);
            return all;
        }
        assert!(result.is_err(), "step {step} failed and the update did not say so");
        assert_eq!(analyser.sim.resets, before.resets, "step {step}: it was not restarted");
        if fault.is_none() {
            analyser.sim.restore_power();
        }
        all.push(left(&mut analyser.sim, old, new));

        // the way on from here is the same update again, and the way back the old firmware's
        for firmware in [Some(new), old].into_iter().flatten() {
            let (result, mut again) = write(Analyser::with(analyser.sim.clone()), firmware);
            result.unwrap_or_else(|error| panic!("the update after a stop at step {step}: {error:?}"));
            assert_eq!(left(&mut again.sim, None, firmware), Left::New, "step {step}");
        }
    }
}

/// How many erases and programs an image takes.
fn steps(image: &[u8]) -> usize {
    image.len().div_ceil(0x1000) + image.len().div_ceil(0x100)
}

/// Each `Left` for so many steps in a row.
fn expected(rows: &[(Left, usize)]) -> Vec<Left> {
    rows.iter().flat_map(|&(left, times)| std::iter::repeat_n(left, times)).collect()
}

const NOT_WHOLE: Left = Left::Waits(Wait::FpgaNotWhole);
const DAMAGED: Left = Left::Waits(Wait::Damaged);
const NO_RECORD: Left = Left::Waits(Wait::NoRecord);

#[test]
fn a_power_cut_at_every_step_leaves_a_whole_pair_or_the_bootloader_waiting() {
    let (ours, vendor) = (Firmware::new(1, OURS), Firmware::new(2, Kind::Vendor));
    let later = Firmware::new(3, OURS);
    // to ours, from ours to ours, and back, where FNIRSI's does not keep the watchdog
    for (old, new) in [(&vendor, &ours), (&ours, &later), (&ours, &vendor)] {
        assert_eq!(
            stopped_everywhere(&old.installed(), Some(old), new, None),
            expected(&[
                // the record without "whole"
                (Left::Old, 1),
                (NOT_WHOLE, steps(&new.fpga)),
                (DAMAGED, steps(&new.application)),
                // the one commit
                (DAMAGED, 1),
            ])
        );
    }
}

#[test]
fn a_power_cut_while_only_one_image_is_written() {
    let old = Firmware::new(1, Kind::Vendor);
    let new = Firmware { fpga: data(0x1400, 9), ..old.clone() };
    assert_eq!(
        stopped_everywhere(&old.installed(), Some(&old), &new, None),
        expected(&[(Left::Old, 1), (NOT_WHOLE, steps(&new.fpga) + 1)])
    );

    let new = Firmware { application: data(0x1200, 9), ..old.clone() };
    assert_eq!(
        stopped_everywhere(&old.installed(), Some(&old), &new, None),
        expected(&[(DAMAGED, steps(&new.application) + 1)])
    );

    // nothing differs: there is no step to cut
    assert_eq!(stopped_everywhere(&old.installed(), Some(&old), &old, None), expected(&[]));
}

#[test]
fn a_power_cut_with_no_record_or_a_damaged_application() {
    let new = Firmware::new(2, Kind::Vendor);
    let writes = steps(&new.fpga) + steps(&new.application);
    assert_eq!(
        stopped_everywhere(&Analyser::new().sim, None, &new, None),
        expected(&[(NO_RECORD, writes + 1)])
    );

    // the record cannot lose "whole", because the application it describes is not there; the
    // bootloader waits for that reason all the way
    let old = Firmware::new(1, OURS);
    let mut damaged = old.installed();
    damaged.put(APPLICATION.start + 8, &[0; 4]);
    assert_eq!(stopped_everywhere(&damaged, Some(&old), &new, None), expected(&[(DAMAGED, writes + 1)]));

    // the same application again: once it is whole the old record describes it, and U38 is
    // right by then
    let new = Firmware { fpga: data(0x1400, 9), ..old.clone() };
    assert_eq!(
        stopped_everywhere(&damaged, Some(&old), &new, None),
        expected(&[(DAMAGED, writes), (Left::New, 1)])
    );
}

#[test]
fn a_power_cut_while_the_full_record_sector_is_erased() {
    let (old, new) = (Firmware::new(1, OURS), Firmware::new(2, Kind::Vendor));
    let slots = (RECORDS.end - RECORDS.start) / 16;
    let with_records = |count: u32| {
        let mut sim = old.installed();
        let record = scan(&mut sim).unwrap().in_force.unwrap();
        for _ in 1..count {
            append(&mut sim, &record).unwrap();
        }
        sim
    };
    // full: the record without "whole" is the one that needs the erase
    assert_eq!(
        stopped_everywhere(&with_records(slots), Some(&old), &new, None),
        expected(&[(NO_RECORD, 2), (NOT_WHOLE, steps(&new.fpga)), (DAMAGED, steps(&new.application) + 1),])
    );
    // one slot left: the commit at the end is
    assert_eq!(
        stopped_everywhere(&with_records(slots - 1), Some(&old), &new, None),
        expected(&[
            (Left::Old, 1),
            (NOT_WHOLE, steps(&new.fpga)),
            (DAMAGED, steps(&new.application)),
            (NO_RECORD, 2),
        ])
    );
}

#[test]
fn a_power_cut_of_an_update_that_started_from_the_running_firmware() {
    let (old, new) = (Firmware::new(1, Kind::Vendor), Firmware::new(2, OURS));
    let mut sim = old.installed();
    sim.put(SETTINGS.start + 4, &[1]);
    let writes = steps(&new.fpga) + steps(&new.application);
    assert_eq!(
        stopped_everywhere(&sim, Some(&old), &new, None),
        expected(&[
            (Left::Waits(Wait::BootSelection), 1 + writes + 1),
            // the settings block is erased and written; the new pair is committed by then
            (Left::New, 2),
        ])
    );
}

#[test]
fn a_command_that_fails_or_a_computer_that_stops_at_every_step() {
    let (old, new) = (Firmware::new(1, OURS), Firmware::new(2, Kind::Vendor));
    let (fpga, application) = (steps(&new.fpga), steps(&new.application));
    // a refused command changed nothing: the state is the one before it
    assert_eq!(
        stopped_everywhere(&old.installed(), Some(&old), &new, Some(Fault::Refused)),
        expected(&[(Left::Old, 1), (NOT_WHOLE, fpga + 1), (DAMAGED, application)])
    );
    // a lost reply comes after the change: the state is the one behind it
    assert_eq!(
        stopped_everywhere(&old.installed(), Some(&old), &new, Some(Fault::NoReply)),
        expected(&[(NOT_WHOLE, 1 + fpga), (DAMAGED, application), (Left::New, 1)])
    );
}
