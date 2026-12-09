//! The commands the bootloader answers (`DESIGN.md`, "Commands").
//!
//! A command starts with `0x0A` and a command byte. The reply is 64 bytes: `0x0A`, the command
//! byte, 1 (done) or 0 (refused), and in byte 3 why it was refused; the result follows from
//! byte 4. Numbers are little-endian.
//!
//! | Command | Arguments | Result |
//! |---|---|---|
//! | `0x81` version | | byte 3: `0x62` when the bootloader stays at the next start, else `0x61`; byte 6: 1; byte 9: 2, this bootloader |
//! | `0x89` boot selection | byte 2: 1 stays, 0 starts the application | |
//! | `0x90` restart | | no reply |
//! | `0xC0` describe | | byte 4: protocol version; 5: why the application was not started ([`Wait`]); 6: 1 when a record is in force; 7: its kind; 8: its flags; 12: its length; 16: its CRC-32 |
//! | `0xC1` erase | byte 2: memory; 4: address; 8: not used | |
//! | `0xC2` program | byte 2: memory; 4: address; 8: length; 12: data | |
//! | `0xC3` check | byte 2: memory; 4: address; 8: length | byte 4: the CRC-32 of the range |
//! | `0xC4` commit | byte 2: kind; 3: flags; 4: length; 8: CRC-32 | |
//! | `0xC5` replace the bootloader | byte 4: length of the new one; 8: its CRC-32 | |
//!
//! Memory 0 is the code flash, where erase and program reach only the application's range.
//! Memory 1 is U38, the flash with the FPGA image, all of which can be written. A program
//! is whole words inside one 256-byte page and is read back. Check and commit take whole words
//! too, so an image is padded to a multiple of 4 bytes. Commit sums the application itself and
//! writes the record only if the sum is the one the host gave.
//!
//! The commands keep no state: the check at start is what makes an update safe
//! ([`crate::boot`]), so they can come in any order.

use crate::boot::{Wait, boot_selection, matches};
use crate::flash::{crc32, erase_checked, write_checked};
use core::ops::Range;

use crate::layout::{
    APPLICATION, BOOT_SELECTION_BYTE, BOOTLOADER, FPGA_FLASH, PAGE_BYTES, SETTINGS, SETTINGS_BYTES,
    STAGED_BOOTLOADER, STAY_IN_BOOTLOADER,
};
use crate::record::{Record, append, scan};
use crate::{FlashError, Hardware, Memory};

/// Every reply is this long.
pub const REPLY_BYTES: usize = 64;
/// The version of the commands from `0xC0` on.
pub const PROTOCOL_VERSION: u8 = 1;
/// Byte 9 of the version reply. FNIRSI's bootloader answers 0 there and the open project's 1.
pub const BOOTLOADER_KIND: u8 = 2;
/// The memory number of the code flash.
pub const MEMORY_CODE: u8 = 0;
/// The memory number of U38, the flash with the FPGA image.
pub const MEMORY_FPGA: u8 = 1;

pub const MARK: u8 = 0x0A;
pub const VERSION: u8 = 0x81;
pub const BOOT_SELECT: u8 = 0x89;
pub const RESET: u8 = 0x90;
pub const DESCRIBE: u8 = 0xC0;
pub const ERASE: u8 = 0xC1;
pub const PROGRAM: u8 = 0xC2;
pub const CHECK: u8 = 0xC3;
pub const COMMIT: u8 = 0xC4;
pub const REPLACE: u8 = 0xC5;
/// What every bootloader of ours has at byte 4.
pub const BOOTLOADER_MARK: [u8; 4] = *b"LGCA";

/// Why a command was refused; byte 3 of the reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Refusal {
    /// The command is too short, or its numbers do not go together.
    Malformed = 1,
    /// The flash did not do it, the address is outside what the command may touch, or what was
    /// programmed read back differently.
    Flash = 2,
    /// The flash does not hold what the commit describes.
    Mismatch = 3,
}

impl From<FlashError> for Refusal {
    fn from(_: FlashError) -> Self {
        Self::Flash
    }
}

type Reply = [u8; REPLY_BYTES];

/// The arguments every flash command has: bytes 2 and 3, and two numbers at bytes 4 and 8.
struct Arguments {
    first: u8,
    second: u8,
    address: u32,
    length: u32,
}

fn arguments(command: &[u8]) -> Result<Arguments, Refusal> {
    let &[_, _, first, second, a0, a1, a2, a3, l0, l1, l2, l3] =
        command.first_chunk::<12>().ok_or(Refusal::Malformed)?;
    Ok(Arguments {
        first,
        second,
        address: u32::from_le_bytes([a0, a1, a2, a3]),
        length: u32::from_le_bytes([l0, l1, l2, l3]),
    })
}

fn put(reply: &mut Reply, at: usize, value: u32) {
    if let Some(to) = reply.get_mut(at..).and_then(|rest| rest.first_chunk_mut::<4>()) {
        *to = value.to_le_bytes();
    }
}

/// The memory with this number, and the part of it that erase and program may reach.
fn memory(number: u8) -> Result<(Memory, Range<u32>), Refusal> {
    match number {
        MEMORY_CODE => Ok((Memory::Code, APPLICATION)),
        MEMORY_FPGA => Ok((Memory::Fpga, FPGA_FLASH)),
        _ => Err(Refusal::Malformed),
    }
}

/// Stores the boot selection in the settings block and keeps the rest of the block. Like the
/// vendor's application it erases the sector to do so; a block that already holds the value is
/// left alone.
pub fn store_boot_selection<H: Hardware>(hardware: &mut H, selection: u8) -> Result<(), FlashError> {
    let mut block = [0u8; SETTINGS_BYTES];
    hardware.read(Memory::Code, SETTINGS.start, &mut block)?;
    if block[BOOT_SELECTION_BYTE] == selection {
        return Ok(());
    }
    block[BOOT_SELECTION_BYTE] = selection;
    erase_checked(hardware, Memory::Code, &SETTINGS, SETTINGS.start)?;
    write_checked(hardware, Memory::Code, &SETTINGS, SETTINGS.start, &block)
}

/// The command handler. All it remembers is why the bootloader is running.
#[derive(Debug)]
pub struct Commands {
    waiting: Wait,
}

impl Commands {
    pub const fn new(waiting: Wait) -> Self {
        Self { waiting }
    }

    /// Handles one command. Returns whether `reply` is to be sent.
    #[inline(never)]
    pub fn handle<H: Hardware>(&mut self, hardware: &mut H, command: &[u8], reply: &mut Reply) -> bool {
        let Some(&[MARK, code]) = command.first_chunk::<2>() else {
            return false;
        };
        *reply = [0; REPLY_BYTES];
        let result = match code {
            VERSION => {
                reply[3] = if boot_selection(hardware) == STAY_IN_BOOTLOADER { 0x62 } else { 0x61 };
                reply[6] = 1;
                reply[9] = BOOTLOADER_KIND;
                Ok(())
            }
            BOOT_SELECT => {
                let selection = u8::from(command.get(2).is_some_and(|&value| value != 0));
                store_boot_selection(hardware, selection).map_err(Refusal::from)
            }
            RESET => {
                hardware.reset();
                return false;
            }
            DESCRIBE => self.describe(hardware, reply),
            ERASE | PROGRAM | CHECK | COMMIT | REPLACE => Self::flash(hardware, code, command, reply),
            _ => return false,
        };
        reply[0] = MARK;
        reply[1] = code;
        match result {
            Ok(()) => reply[2] = 1,
            Err(refusal) => reply[3] = refusal as u8,
        }
        true
    }

    fn describe<H: Hardware>(&self, hardware: &mut H, reply: &mut Reply) -> Result<(), Refusal> {
        reply[4] = PROTOCOL_VERSION;
        reply[5] = self.waiting as u8;
        if let Some(record) = scan(hardware)?.in_force {
            reply[6] = 1;
            reply[7] = record.kind;
            reply[8] = record.flags;
            put(reply, 12, record.length);
            put(reply, 16, record.crc);
        }
        Ok(())
    }

    #[inline(never)]
    fn flash<H: Hardware>(
        hardware: &mut H,
        code: u8,
        command: &[u8],
        reply: &mut Reply,
    ) -> Result<(), Refusal> {
        let Arguments { first, second, address, length } = arguments(command)?;
        if code == COMMIT {
            let record = Record { length: address, crc: length, kind: first, flags: second };
            if !matches(hardware, &record) {
                return Err(Refusal::Mismatch);
            }
            return Ok(append(hardware, &record)?);
        }
        if code == REPLACE {
            return Self::replace(hardware, address, length);
        }
        let (memory, part) = memory(first)?;
        match code {
            ERASE => erase_checked(hardware, memory, &part, address)?,
            PROGRAM => {
                let data = usize::try_from(length).ok().and_then(|length| command.get(12..)?.get(..length));
                let data = data.ok_or(Refusal::Malformed)?;
                // Whole words, and no further than the end of the page the address is in.
                if length == 0 || (address | length) % 4 != 0 || (address % PAGE_BYTES) + length > PAGE_BYTES
                {
                    return Err(Refusal::Malformed);
                }
                write_checked(hardware, memory, &part, address, data)?;
            }
            _ => put(reply, 4, crc32(hardware, memory, address, length)?),
        }
        Ok(())
    }
}

impl Commands {
    /// `0xC5`: puts the new bootloader that the host programmed into [`STAGED_BOOTLOADER`] in
    /// the place of this one. `length` and `crc` say what the host means to be there.
    ///
    /// The new bootloader is checked before anything is erased: its CRC-32, and the mark every
    /// bootloader of ours carries. Then the bootloader's sector is erased and programmed from
    /// its end, the first page last. Until that page is being written the start of the code
    /// flash is empty: a power cut never leaves half a bootloader that looks like a whole one,
    /// but it does leave a device without a bootloader of ours (`DESIGN.md`).
    #[inline(never)]
    fn replace<H: Hardware>(hardware: &mut H, length: u32, crc: u32) -> Result<(), Refusal> {
        let mut page = [0; PAGE_BYTES as usize];
        let (start, _) = page.as_chunks_mut::<8>();
        let start = start.first_mut().ok_or(Refusal::Malformed)?;
        hardware.read(Memory::Code, STAGED_BOOTLOADER.start, start)?;
        let marked = matches!(start, [_, _, _, _, b'L', b'G', b'C', b'A']);
        if !(8..=BOOTLOADER.end).contains(&length)
            || !marked
            || crc32(hardware, Memory::Code, STAGED_BOOTLOADER.start, length)? != crc
        {
            return Err(Refusal::Mismatch);
        }
        erase_checked(hardware, Memory::Code, &BOOTLOADER, BOOTLOADER.start)?;
        let mut end = length;
        while end > 0 {
            let from = (end - 1) & !(PAGE_BYTES - 1);
            let piece = usize::try_from(end - from).ok().and_then(|bytes| page.get_mut(..bytes));
            let piece = piece.ok_or(Refusal::Malformed)?;
            hardware.read(Memory::Code, STAGED_BOOTLOADER.start + from, piece)?;
            write_checked(hardware, Memory::Code, &BOOTLOADER, from, piece)?;
            end = from;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boot::{Start, decide};
    use crate::flash::crc32_of;
    use crate::layout::FPGA_FLASH as FPGA;
    use crate::layout::{BOOTLOADER, FACTORY, FLASH_END, RECORDS, SECTOR_BYTES, inside};
    use crate::record::{FPGA_WHOLE, KIND_OURS, KIND_VENDOR};
    use crate::sim::{Op, Sim};

    /// The host's side of the commands, as the driver will have it.
    struct Host {
        commands: Commands,
        /// The memory erase, program and check go to.
        memory: u8,
    }

    impl Host {
        fn new() -> Self {
            Self { commands: Commands::new(Wait::NoRecord), memory: MEMORY_CODE }
        }

        fn send(&mut self, sim: &mut Sim, command: &[u8]) -> Option<Reply> {
            let mut reply = [0xEE; REPLY_BYTES];
            self.commands.handle(sim, command, &mut reply).then_some(reply)
        }

        /// Sends a command and gives its result: the reply, or why it was refused.
        fn ask(&mut self, sim: &mut Sim, command: &[u8]) -> Result<Reply, u8> {
            let reply = self.send(sim, command).expect("a reply");
            assert_eq!(reply[..2], command[..2]);
            if reply[2] == 1 { Ok(reply) } else { Err(reply[3]) }
        }

        fn erase(&mut self, sim: &mut Sim, address: u32) -> Result<Reply, u8> {
            let mut command = vec![MARK, ERASE, self.memory, 0];
            command.extend_from_slice(&address.to_le_bytes());
            command.extend_from_slice(&[0; 4]);
            self.ask(sim, &command)
        }

        fn program(&mut self, sim: &mut Sim, address: u32, data: &[u8]) -> Result<Reply, u8> {
            let mut command = vec![MARK, PROGRAM, self.memory, 0];
            command.extend_from_slice(&address.to_le_bytes());
            command.extend_from_slice(&u32::try_from(data.len()).unwrap().to_le_bytes());
            command.extend_from_slice(data);
            self.ask(sim, &command)
        }

        fn check(&mut self, sim: &mut Sim, address: u32, length: u32) -> Result<u32, u8> {
            let mut command = vec![MARK, CHECK, self.memory, 0];
            command.extend_from_slice(&address.to_le_bytes());
            command.extend_from_slice(&length.to_le_bytes());
            self.ask(sim, &command).map(|reply| u32::from_le_bytes(reply[4..8].try_into().unwrap()))
        }

        fn commit(&mut self, sim: &mut Sim, kind: u8, flags: u8, length: u32, crc: u32) -> Result<Reply, u8> {
            let mut command = vec![MARK, COMMIT, kind, flags];
            command.extend_from_slice(&length.to_le_bytes());
            command.extend_from_slice(&crc.to_le_bytes());
            self.ask(sim, &command)
        }

        /// A whole update of the application, the way the design describes it.
        fn install(&mut self, sim: &mut Sim, image: &[u8], kind: u8) -> Result<(), u8> {
            let image = &padded(image);
            let length = u32::try_from(image.len()).unwrap();
            let mut address = APPLICATION.start;
            for sector in image.chunks(usize::try_from(SECTOR_BYTES).unwrap()) {
                self.erase(sim, address)?;
                for page in sector.chunks(256) {
                    self.program(sim, address, page)?;
                    address += 256;
                }
            }
            let crc = sum(image);
            assert_eq!(self.check(sim, APPLICATION.start, length)?, crc);
            self.commit(sim, kind, FPGA_WHOLE, length, crc).map(|_| ())
        }
    }

    fn sum(bytes: &[u8]) -> u32 {
        crc32_of(bytes)
    }

    /// An image as it is installed: filled up to whole words with erased bytes.
    fn padded(image: &[u8]) -> Vec<u8> {
        let mut image = image.to_vec();
        image.resize(image.len().div_ceil(4) * 4, 0xFF);
        image
    }

    fn image(bytes: usize, salt: u8) -> Vec<u8> {
        (0..bytes).map(|i| u8::try_from(i * 7 % 251).unwrap() ^ salt).collect()
    }

    fn fresh() -> Sim {
        let mut sim = Sim::new();
        sim.put(SETTINGS.start + 4, &[0]);
        sim
    }

    const RUN: Start = Start::Application { watchdog: false };

    #[test]
    fn an_installed_application_is_started() {
        let mut sim = fresh();
        let mut host = Host::new();
        let image = image(0x2345, 0);
        assert_eq!(decide(&mut sim), Start::Wait(Wait::NoRecord));
        assert_eq!(host.install(&mut sim, &image, KIND_VENDOR), Ok(()));
        assert_eq!(sim.bytes(APPLICATION.start, image.len()), image);
        assert_eq!(sim.bytes(APPLICATION.start + 0x2345, 3), [0xFF; 3], "filled up");
        assert_eq!(decide(&mut sim), RUN);
    }

    #[test]
    fn whenever_the_power_goes_the_old_or_the_new_application_runs_or_none() {
        let old = image(0x1800, 0);
        let new = image(0x2104, 0x5A);
        let mut installed = fresh();
        Host::new().install(&mut installed, &old, KIND_VENDOR).unwrap();

        let mut finished = false;
        for cut in 0.. {
            let mut sim = installed.clone();
            sim.power = Some(cut);
            let result = Host::new().install(&mut sim, &new, KIND_OURS);
            let cut_happened = sim.dead;
            sim.restore_power();

            // The next start: never an application that is neither the old nor the new one.
            let holds = |sim: &Sim, image: &[u8]| sim.bytes(APPLICATION.start, image.len()) == image;
            match decide(&mut sim) {
                Start::Application { .. } => {
                    assert!(holds(&sim, &old) || holds(&sim, &new), "cut after {cut} writes");
                }
                Start::Wait(reason) => {
                    assert!(
                        matches!(reason, Wait::NoRecord | Wait::Damaged),
                        "cut after {cut} writes: {reason:?}"
                    );
                }
            }
            if !cut_happened {
                assert_eq!(result, Ok(()));
                assert!(holds(&sim, &new));
                assert_eq!(decide(&mut sim), RUN);
                finished = true;
                break;
            }
            assert!(result.is_err(), "cut after {cut} writes");

            // And the host can always repeat the update from the start.
            assert_eq!(Host::new().install(&mut sim, &new, KIND_OURS), Ok(()), "repeat after cut {cut}");
            assert!(holds(&sim, &new));
            assert_eq!(decide(&mut sim), RUN);
        }
        assert!(finished);
    }

    #[test]
    fn the_power_going_while_the_full_record_sector_is_renewed_ends_in_the_bootloader() {
        let image = image(0x400, 0);
        let length = u32::try_from(image.len()).unwrap();
        let mut sim = fresh();
        let mut host = Host::new();
        host.install(&mut sim, &image, KIND_OURS).unwrap();
        for _ in 1..SECTOR_BYTES / 16 {
            host.commit(&mut sim, KIND_OURS, FPGA_WHOLE, length, sum(&image)).unwrap();
        }
        assert!(
            sim.erased().iter().all(|&address| address != RECORDS.start),
            "the sector is full, not yet renewed"
        );

        for cut in 0..2 {
            let mut sim = sim.clone();
            sim.power = Some(cut);
            assert!(host.commit(&mut sim, KIND_OURS, FPGA_WHOLE, length, sum(&image)).is_err());
            sim.restore_power();
            assert_ne!(decide(&mut sim), Start::Wait(Wait::Damaged));
            // Committing again, without writing the application, brings it back.
            assert!(host.commit(&mut sim, KIND_OURS, FPGA_WHOLE, length, sum(&image)).is_ok());
            assert_eq!(decide(&mut sim), RUN);
        }
    }

    #[test]
    fn a_commit_of_what_the_flash_does_not_hold_is_refused() {
        let mut sim = fresh();
        let mut host = Host::new();
        let image = image(0x300, 0);
        let length = u32::try_from(image.len()).unwrap();
        host.install(&mut sim, &image, KIND_OURS).unwrap();
        let records = sim.writes().len();

        let mismatch = Err(Refusal::Mismatch as u8);
        assert_eq!(host.commit(&mut sim, KIND_OURS, FPGA_WHOLE, length, sum(&image) ^ 1), mismatch);
        assert_eq!(host.commit(&mut sim, KIND_OURS, FPGA_WHOLE, length + 4, sum(&image)), mismatch);
        assert_eq!(host.commit(&mut sim, KIND_OURS, FPGA_WHOLE, 0, 0), mismatch);
        let too_long = APPLICATION.end - APPLICATION.start + 4;
        assert_eq!(host.commit(&mut sim, KIND_OURS, FPGA_WHOLE, too_long, 0), mismatch);
        assert_eq!(host.ask(&mut sim, &[MARK, COMMIT, 1, 1, 0, 3]), Err(Refusal::Malformed as u8));
        assert_eq!(sim.writes().len(), records, "no record was written for any of them");
        assert_eq!(decide(&mut sim), RUN, "and the record in force still stands");
    }

    #[test]
    fn a_new_record_can_clear_the_fpga_flag_and_set_it_again() {
        let mut sim = fresh();
        let mut host = Host::new();
        let image = image(0x300, 0);
        let length = u32::try_from(image.len()).unwrap();
        host.install(&mut sim, &image, KIND_VENDOR).unwrap();
        host.commit(&mut sim, KIND_VENDOR, 0, length, sum(&image)).unwrap();
        assert_eq!(decide(&mut sim), Start::Wait(Wait::FpgaNotWhole));
        host.commit(&mut sim, KIND_VENDOR, FPGA_WHOLE, length, sum(&image)).unwrap();
        assert_eq!(decide(&mut sim), RUN);
    }

    #[test]
    fn erase_and_program_reach_only_the_application() {
        let mut sim = fresh();
        let mut host = Host::new();
        sim.put(0, &[0x11; 0x1000]);
        sim.put(FACTORY.start, &[0x22; 0x40]);
        let flash = Err(Refusal::Flash as u8);
        for address in
            [0, 0xFFC, RECORDS.start, 0x65000, SETTINGS.start, 0x67000, FACTORY.start, FLASH_END, !3]
        {
            assert_eq!(host.erase(&mut sim, address), flash, "erase {address:#x}");
            assert_eq!(host.program(&mut sim, address & !0xFF, &[0; 4]), flash, "program {address:#x}");
        }
        assert!(host.erase(&mut sim, APPLICATION.start).is_ok());
        assert!(host.erase(&mut sim, APPLICATION.end - 1).is_ok());
        assert!(host.program(&mut sim, APPLICATION.end - 4, &[0; 4]).is_ok());

        for op in &sim.log {
            match *op {
                Op::Read(..) => {}
                Op::Erase(address) => assert!(inside(&APPLICATION, address, SECTOR_BYTES), "{op:?}"),
                Op::Write(address, bytes) => assert!(inside(&APPLICATION, address, bytes), "{op:?}"),
            }
        }
        assert_eq!(sim.bytes(BOOTLOADER.start, 0x1000), [0x11; 0x1000]);
        assert_eq!(sim.bytes(FACTORY.start, 0x40), [0x22; 0x40]);
    }

    #[test]
    fn a_program_is_whole_words_inside_one_page() {
        let mut sim = fresh();
        let mut host = Host::new();
        let start = APPLICATION.start;
        let malformed = Err(Refusal::Malformed as u8);
        assert!(host.program(&mut sim, start, &[0xA5; 256]).is_ok());
        assert!(host.program(&mut sim, start + 0x1FC, &[0xA5; 4]).is_ok());
        assert_eq!(host.program(&mut sim, start + 0x200, &[]), malformed, "nothing");
        assert_eq!(host.program(&mut sim, start + 0x200, &[0; 6]), malformed, "not whole words");
        assert_eq!(host.program(&mut sim, start + 0x202, &[0; 4]), malformed, "not a word address");
        assert_eq!(host.program(&mut sim, start + 0x2FC, &[0; 8]), malformed, "over the end of the page");
        assert_eq!(host.program(&mut sim, start + 0x200, &[0; 260]), malformed, "more than a page");
        // Less data than the length says.
        let mut short = vec![MARK, PROGRAM, MEMORY_CODE, 0];
        short.extend_from_slice(&(start + 0x200).to_le_bytes());
        short.extend_from_slice(&[8, 0, 0, 0, 1, 2, 3, 4]);
        assert_eq!(host.ask(&mut sim, &short), malformed);
        assert_eq!(host.ask(&mut sim, &[MARK, PROGRAM, MEMORY_CODE, 0, 0, 0x10]), malformed, "no address");
        assert_eq!(
            host.ask(&mut sim, &[MARK, ERASE, 7, 0, 0, 0x10, 0, 0, 0, 0, 0, 0]),
            malformed,
            "no such memory"
        );
        assert_eq!(sim.writes(), [(start, 256), (start + 0x1FC, 4)]);
    }

    #[test]
    fn what_reads_back_differently_or_fails_is_refused() {
        let mut sim = fresh();
        let mut host = Host::new();
        sim.stuck_bit = Some(APPLICATION.start + 0x10);
        assert_eq!(host.program(&mut sim, APPLICATION.start, &[0xFF; 32]), Err(Refusal::Flash as u8));
        sim.stuck_bit = None;
        sim.fail_writes = true;
        assert_eq!(host.erase(&mut sim, APPLICATION.start), Err(Refusal::Flash as u8));
        assert_eq!(host.program(&mut sim, APPLICATION.start + 0x100, &[0; 4]), Err(Refusal::Flash as u8));
        sim.fail_reads = true;
        assert_eq!(host.check(&mut sim, APPLICATION.start, 4), Err(Refusal::Flash as u8));
    }

    #[test]
    fn any_range_of_the_code_flash_can_be_checked_and_nothing_else() {
        let mut sim = fresh();
        let mut host = Host::new();
        sim.put(0, b"12345678");
        assert_eq!(host.check(&mut sim, 0, 8), Ok(sum(b"12345678")));
        assert_eq!(host.check(&mut sim, 4, 4), Ok(sum(b"5678")));
        assert_eq!(host.check(&mut sim, 4, 3), Err(Refusal::Flash as u8));
        assert!(host.check(&mut sim, 0, FLASH_END).is_ok());
        assert_eq!(host.check(&mut sim, 0, FLASH_END + 4), Err(Refusal::Flash as u8));
        assert_eq!(host.check(&mut sim, 2, 4), Err(Refusal::Flash as u8));
        assert!(sim.log.iter().all(|op| matches!(op, Op::Read(..))));
    }

    #[test]
    fn describe_says_why_the_bootloader_waits_and_what_is_committed() {
        let mut sim = fresh();
        let mut host = Host { commands: Commands::new(Wait::BootSelection), memory: MEMORY_CODE };
        let reply = host.ask(&mut sim, &[MARK, DESCRIBE]).unwrap();
        assert_eq!(reply[4..9], [PROTOCOL_VERSION, Wait::BootSelection as u8, 0, 0, 0]);
        assert!(reply[9..].iter().all(|&byte| byte == 0));

        let image = image(0x1234, 0);
        host.install(&mut sim, &image, KIND_OURS).unwrap();
        let reply = host.ask(&mut sim, &[MARK, DESCRIBE]).unwrap();
        assert_eq!(reply[6..9], [1, KIND_OURS, FPGA_WHOLE]);
        assert_eq!(reply[12..16], 0x1234u32.to_le_bytes());
        assert_eq!(reply[16..20], sum(&image).to_le_bytes());

        sim.fail_reads = true;
        assert_eq!(host.ask(&mut sim, &[MARK, DESCRIBE]), Err(Refusal::Flash as u8));
    }

    #[test]
    fn the_version_reply_names_this_bootloader_and_the_boot_selection() {
        let mut sim = fresh();
        let mut host = Host::new();
        let reply = host.send(&mut sim, &[MARK, VERSION]).unwrap();
        assert_eq!(reply[..10], [0x0A, 0x81, 1, 0x61, 0, 0, 1, 0, 0, BOOTLOADER_KIND]);
        assert!(reply[10..].iter().all(|&byte| byte == 0));
        sim.put(SETTINGS.start + 4, &[1]);
        assert_eq!(host.send(&mut sim, &[MARK, VERSION]).unwrap()[3], 0x62);
        assert!(sim.writes().is_empty(), "asking for the version changes nothing");
    }

    #[test]
    fn the_boot_selection_is_stored_and_the_rest_of_the_settings_kept() {
        let mut sim = Sim::new();
        let mut host = Host::new();
        let settings: Vec<u8> = (0..0x68).map(|i| 0x80 + i).collect();
        sim.put(SETTINGS.start, &settings);

        assert!(host.ask(&mut sim, &[MARK, BOOT_SELECT, 1]).is_ok());
        let mut expected = settings.clone();
        expected[4] = 1;
        assert_eq!(sim.bytes(SETTINGS.start, 0x68), expected);
        assert_eq!(sim.erased(), [SETTINGS.start]);

        // The same value again does not wear the sector.
        host.ask(&mut sim, &[MARK, BOOT_SELECT, 7]).unwrap();
        assert_eq!(sim.erased(), [SETTINGS.start]);

        // No argument means "start the application".
        assert!(host.ask(&mut sim, &[MARK, BOOT_SELECT]).is_ok());
        expected[4] = 0;
        assert_eq!(sim.bytes(SETTINGS.start, 0x68), expected);

        sim.fail_writes = true;
        assert_eq!(host.ask(&mut sim, &[MARK, BOOT_SELECT, 1]), Err(Refusal::Flash as u8));
    }

    #[test]
    fn what_is_not_a_command_gets_no_reply_and_reset_restarts() {
        let mut sim = fresh();
        let mut host = Host::new();
        for command in
            [&[][..], &[MARK], &[0x0B, VERSION], &[MARK, 0x10], &[MARK, 0x82, 0, 0, 0, 0], &[MARK, 0x85]]
        {
            assert_eq!(host.send(&mut sim, command), None, "{command:02x?}");
        }
        assert!(sim.log.is_empty());
        assert_eq!(host.send(&mut sim, &[MARK, RESET]), None);
        assert_eq!(sim.resets, 1);
    }

    impl Host {
        /// An update of the FPGA image, the way the design describes it: say that the image is
        /// not whole, write it, check it, say that it is whole.
        fn install_fpga(&mut self, sim: &mut Sim, bitstream: &[u8], application: &[u8]) -> Result<(), u8> {
            let application = padded(application);
            let length = u32::try_from(application.len()).unwrap();
            self.commit(sim, KIND_VENDOR, 0, length, sum(&application))?;
            self.memory = MEMORY_FPGA;
            let mut address = FPGA.start;
            for sector in bitstream.chunks(usize::try_from(SECTOR_BYTES).unwrap()) {
                self.erase(sim, address)?;
                for page in sector.chunks(256) {
                    self.program(sim, address, page)?;
                    address += 256;
                }
            }
            let checked = self.check(sim, FPGA.start, u32::try_from(bitstream.len()).unwrap())?;
            assert_eq!(checked, sum(bitstream));
            self.memory = MEMORY_CODE;
            self.commit(sim, KIND_VENDOR, FPGA_WHOLE, length, sum(&application)).map(|_| ())
        }
    }

    #[test]
    fn whenever_the_power_goes_the_old_or_the_new_fpga_image_is_used_or_none() {
        let application = image(0x800, 0);
        let old = image(0x2400, 0x11);
        let new = image(0x2800, 0x77);
        let mut installed = fresh();
        installed.put_fpga(FPGA.start, &old);
        Host::new().install(&mut installed, &application, KIND_VENDOR).unwrap();
        assert_eq!(decide(&mut installed), RUN);

        for cut in 0.. {
            let mut sim = installed.clone();
            sim.power = Some(cut);
            let result = Host::new().install_fpga(&mut sim, &new, &application);
            let cut_happened = sim.dead;
            sim.restore_power();

            let holds = |sim: &Sim, image: &[u8]| sim.fpga_bytes(FPGA.start, image.len()) == image;
            match decide(&mut sim) {
                Start::Application { .. } => {
                    assert!(holds(&sim, &old) || holds(&sim, &new), "cut after {cut} writes");
                }
                Start::Wait(reason) => assert_eq!(reason, Wait::FpgaNotWhole, "cut after {cut} writes"),
            }
            if !cut_happened {
                assert_eq!(result, Ok(()));
                assert!(holds(&sim, &new));
                assert_eq!(decide(&mut sim), RUN);
                return;
            }
            assert!(result.is_err(), "cut after {cut} writes");
            assert_eq!(
                Host::new().install_fpga(&mut sim, &new, &application),
                Ok(()),
                "repeat after cut {cut}"
            );
            assert!(holds(&sim, &new));
            assert_eq!(decide(&mut sim), RUN);
        }
    }

    #[test]
    fn all_of_the_fpga_flash_can_be_written_and_none_of_the_code_flash_through_it() {
        let mut sim = fresh();
        let mut host = Host::new();
        host.memory = MEMORY_FPGA;
        assert!(host.erase(&mut sim, 0).is_ok());
        assert!(host.program(&mut sim, 0, &[0x12; 256]).is_ok());
        assert!(host.erase(&mut sim, FPGA.end - 1).is_ok());
        assert!(host.program(&mut sim, FPGA.end - 4, &[0x34; 4]).is_ok());
        assert_eq!(host.check(&mut sim, FPGA.end - 4, 4), Ok(sum(&[0x34; 4])));
        assert_eq!(sim.fpga_bytes(0, 256), [0x12; 256]);

        let flash = Err(Refusal::Flash as u8);
        assert_eq!(host.erase(&mut sim, FPGA.end), flash);
        assert_eq!(host.program(&mut sim, FPGA.end, &[0; 4]), flash);
        assert_eq!(host.check(&mut sim, FPGA.end - 4, 8), Err(Refusal::Flash as u8));
        assert!(sim.log.is_empty(), "the code flash was not touched");

        host.memory = 2;
        assert_eq!(host.erase(&mut sim, 0), Err(Refusal::Malformed as u8), "no such memory");
        assert_eq!(host.check(&mut sim, 0, 4), Err(Refusal::Malformed as u8));
    }

    /// A new bootloader as the build writes it: the jump, the mark, and some code.
    fn bootloader(bytes: usize, salt: u8) -> Vec<u8> {
        let mut image = image(bytes, salt);
        image[..4].copy_from_slice(&[0x6F, 0x00, 0x80, 0x01]);
        image[4..8].copy_from_slice(&BOOTLOADER_MARK);
        image
    }

    impl Host {
        fn replace_now(&mut self, sim: &mut Sim, length: u32, crc: u32) -> Result<Reply, u8> {
            let mut command = vec![MARK, REPLACE, 0, 0];
            command.extend_from_slice(&length.to_le_bytes());
            command.extend_from_slice(&crc.to_le_bytes());
            self.ask(sim, &command)
        }

        /// Programs the new bootloader to where it waits, with the ordinary commands.
        fn stage(&mut self, sim: &mut Sim, new: &[u8]) -> Result<(), u8> {
            self.erase(sim, STAGED_BOOTLOADER.start)?;
            let mut address = STAGED_BOOTLOADER.start;
            for page in new.chunks(256) {
                self.program(sim, address, page)?;
                address += 256;
            }
            Ok(())
        }

        fn replace(&mut self, sim: &mut Sim, new: &[u8]) -> Result<(), u8> {
            self.stage(sim, new)?;
            self.replace_now(sim, u32::try_from(new.len()).unwrap(), sum(new)).map(|_| ())
        }
    }

    #[test]
    fn the_bootloader_replaces_itself_first_page_last() {
        let old = bootloader(0xE00, 0);
        let new = bootloader(0xD04, 0x33);
        let application = image(0x3000, 9);
        let mut sim = fresh();
        sim.put(0, &old);
        let mut host = Host::new();
        host.install(&mut sim, &application, KIND_VENDOR).unwrap();
        sim.log.clear();

        assert_eq!(host.replace(&mut sim, &new), Ok(()));
        assert_eq!(sim.bytes(0, new.len()), new);
        assert!(sim.bytes(0, 0x1000)[new.len()..].iter().all(|&byte| byte == 0xFF));
        assert_eq!(sim.erased(), [STAGED_BOOTLOADER.start, 0]);
        let replacing: Vec<_> = sim.writes().into_iter().filter(|write| write.0 < 0x1000).collect();
        assert_eq!(replacing.first(), Some(&(0xD00, 4)), "the last page first");
        assert_eq!(replacing.last(), Some(&(0, 256)), "the first page last");
        assert_eq!(replacing.len(), 14);
        // The application is as it was and still starts.
        assert_eq!(decide(&mut sim), RUN);
    }

    #[test]
    fn a_power_cut_before_the_first_page_leaves_the_start_of_the_flash_empty() {
        let old = bootloader(0xE00, 0);
        let new = bootloader(0xD04, 0x33);
        let mut installed = fresh();
        installed.put(0, &old);

        for cut in 0.. {
            let mut sim = installed.clone();
            sim.power = Some(cut);
            let result = Host::new().replace(&mut sim, &new);
            let cut_happened = sim.dead;
            sim.restore_power();
            let sector = sim.bytes(0, 0x1000);
            let old_whole = sector[..old.len()] == old[..];
            let new_whole = sector[..new.len()] == new[..];
            let empty_start = sector[..16] == [0xFF; 16];
            if !cut_happened {
                assert_eq!(result, Ok(()));
                assert!(new_whole);
                return;
            }
            assert!(result.is_err());
            // While the new bootloader is being staged the old one is untouched. After that
            // the start of the flash is empty, except in the one moment that is not covered:
            // the power goes while the first page itself is being programmed.
            let in_first_page = sim.writes().last() == Some(&(0, 256));
            assert!(old_whole || new_whole || empty_start || in_first_page, "cut after {cut} writes");
        }
    }

    #[test]
    fn a_bootloader_that_is_not_one_replaces_nothing() {
        let old = bootloader(0xE00, 0);
        let new = bootloader(0x800, 0x33);
        let mut sim = fresh();
        sim.put(0, &old);
        let mut host = Host::new();
        let length = u32::try_from(new.len()).unwrap();
        let mismatch = Err(Refusal::Mismatch as u8);

        assert_eq!(host.replace_now(&mut sim, length, sum(&new)), mismatch, "nothing is staged");
        host.stage(&mut sim, &new).unwrap();
        assert_eq!(host.replace_now(&mut sim, length, sum(&new) ^ 1), mismatch, "the CRC is wrong");
        assert_eq!(host.replace_now(&mut sim, length - 4, sum(&new)), mismatch, "the length is wrong");
        assert_eq!(host.replace_now(&mut sim, 0x1004, 0), mismatch, "longer than the sector");
        assert_eq!(host.replace_now(&mut sim, 0, 0), mismatch, "nothing, which has the CRC 0");
        assert_eq!(sum(&[]), 0);
        assert_eq!(
            host.replace_now(&mut sim, length - 2, sum(&new[..0x7FE])),
            Err(Refusal::Flash as u8),
            "not whole words"
        );

        // The right CRC, but not a bootloader of ours.
        let mut other = new.clone();
        other[4..8].copy_from_slice(b"BTSC");
        host.stage(&mut sim, &other).unwrap();
        assert_eq!(host.replace_now(&mut sim, length, sum(&other)), mismatch, "no mark");

        assert!(sim.erased().iter().all(|&sector| sector == STAGED_BOOTLOADER.start));
        assert!(sim.writes().iter().all(|&(address, _)| address >= STAGED_BOOTLOADER.start));
        assert_eq!(sim.bytes(0, old.len()), old);
    }
}
