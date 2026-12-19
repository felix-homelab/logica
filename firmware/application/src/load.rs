//! Loading an FPGA image over USB without writing the flash: the MCU answers the FPGA in the
//! flash's place. The flash U38 is sent into deep power-down, the MCU's SPI0 block becomes a
//! slave on the flash's bus, and the image goes from USB through a ring of memory out to the
//! FPGA, which reads it as it would read the flash (`README.md`, "Loading an image over USB").
//!
//! The FPGA sets the pace, 3.2 MHz, and cannot wait; the ring is smaller than the image. So
//! the host has to keep up, and this module keeps the count of what came in and what went out.

/// The most an image may have: the size of the flash it stands in for.
pub const MOST_BYTES: u32 = 0x100_0000;

/// Flags of the command, byte 2: write the SPI block's byte counter before the start, and
/// keep writing it while the image goes out. Whether a slave needs either is not documented.
pub const SET_COUNTER: u8 = 0x01;
pub const KEEP_COUNTER: u8 = 0x02;

/// A load the host asked for and the firmware has not done yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Request {
    pub bytes: u32,
    pub flags: u8,
}

/// How a load ended. Flags of the reply, byte 4.
pub const ENDED_RELEASED: u8 = 0x01;
pub const ENDED_UNDERRUN: u8 = 0x02;
pub const ENDED_TIMED_OUT: u8 = 0x04;
pub const ENDED_NOT_SELECTED: u8 = 0x08;
pub const ENDED_FLASH_AWAKE: u8 = 0x10;

/// What a load did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Outcome {
    /// [`ENDED_RELEASED`] and the others.
    pub ended: u8,
    /// Bytes of the image that arrived over USB.
    pub received: u32,
    /// Bytes the FPGA clocked out of the ring, filler behind the image included.
    pub sent: u32,
    /// The least the ring held while the image was still coming in.
    pub least_ahead: u32,
    /// Timer ticks from the FPGA's supply to the end.
    pub ticks: u32,
    /// The SPI block's byte counter, flags and state at the end, for finding out how it works.
    pub counter: u16,
    pub spi_flags: u8,
    pub spi_state: u8,
    /// How often the FPGA selected the flash (255: that or more).
    pub selects: u8,
    /// Bytes waiting in the SPI block when the FPGA first let go.
    pub waiting: u8,
    /// Timer ticks between the first release and the second select.
    pub gap_ticks: u32,
    /// Bytes clocked out up to the first release.
    pub sent_first: u32,
    /// The first 8 bytes the MCU put on the bus after the first select, and after the second
    /// select the first 8 the FPGA sent and the first 8 the MCU put out. As sampled at the
    /// pins, so the first bit may be missing.
    pub first_from: [u8; 8],
    pub second_to: [u8; 8],
    pub second_from: [u8; 8],
}

impl Outcome {
    /// Writes the result into a reply from byte 4 on.
    pub fn write(&self, reply: &mut [u8; 64]) {
        reply[4] = self.ended;
        reply[8..12].copy_from_slice(&self.received.to_le_bytes());
        reply[12..16].copy_from_slice(&self.sent.to_le_bytes());
        reply[16..20].copy_from_slice(&self.least_ahead.to_le_bytes());
        reply[20..24].copy_from_slice(&self.ticks.to_le_bytes());
        reply[24..26].copy_from_slice(&self.counter.to_le_bytes());
        reply[26] = self.spi_flags;
        reply[27] = self.spi_state;
        reply[28] = self.selects;
        reply[29] = self.waiting;
        reply[32..36].copy_from_slice(&self.gap_ticks.to_le_bytes());
        reply[36..40].copy_from_slice(&self.sent_first.to_le_bytes());
        reply[40..48].copy_from_slice(&self.first_from);
        reply[48..56].copy_from_slice(&self.second_to);
        reply[56..64].copy_from_slice(&self.second_from);
    }
}

/// The count of a ring of `size` bytes that one side fills and the other empties at its own
/// pace. Positions are bytes since the start, so they do not wrap; the reader's position is
/// followed from the address it is at, which does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ring {
    size: u32,
    written: u32,
    read: u32,
    last_offset: u32,
    underrun: bool,
}

impl Ring {
    pub const fn new(size: u32) -> Self {
        // a ring of no bytes would divide by zero in every position it is asked for
        let size = if size == 0 { 1 } else { size };
        Self { size, written: 0, read: 0, last_offset: 0, underrun: false }
    }

    /// Where in the ring the next byte is written.
    pub fn write_offset(&self) -> u32 {
        self.written % self.size
    }

    pub fn written(&self) -> u32 {
        self.written
    }

    pub fn read(&self) -> u32 {
        self.read
    }

    /// Bytes written and not yet read.
    pub fn ahead(&self) -> u32 {
        self.written.saturating_sub(self.read)
    }

    /// Bytes that can be written without overwriting what has not been read.
    pub fn space(&self) -> u32 {
        self.size - self.ahead().min(self.size)
    }

    /// Whether the reader ever passed the writer: it then sent bytes that were not the image.
    pub fn underrun(&self) -> bool {
        self.underrun
    }

    pub fn wrote(&mut self, bytes: u32) {
        self.written = self.written.saturating_add(bytes);
    }

    /// The reader starts again at the ring's first byte. Only right while nothing has been
    /// written over what it read, which is the caller's to see to.
    pub fn reader_restarts(&mut self) {
        self.read = 0;
        self.last_offset = 0;
    }

    /// Follows the reader to `offset`, its place in the ring now. It must be called more
    /// often than the reader takes for one round.
    pub fn reader_at(&mut self, offset: u32) {
        // an offset past the ring's end is the reader's register misread: it wraps, as the
        // reader does, and 32-bit sums of it cannot overflow
        let offset = offset % self.size;
        let step = (offset + self.size - self.last_offset) % self.size;
        self.last_offset = offset;
        self.read = self.read.saturating_add(step);
        if self.read > self.written {
            self.underrun = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ring_counts_what_is_ahead_and_what_fits() {
        let mut ring = Ring::new(1000);
        assert_eq!((ring.ahead(), ring.space(), ring.write_offset()), (0, 1000, 0));
        ring.wrote(600);
        assert_eq!((ring.ahead(), ring.space(), ring.write_offset()), (600, 400, 600));
        ring.reader_at(250);
        assert_eq!((ring.read(), ring.ahead(), ring.space()), (250, 350, 650));
        ring.wrote(600);
        assert_eq!((ring.written(), ring.write_offset(), ring.space()), (1200, 200, 50));
    }

    #[test]
    fn the_reader_is_followed_round_the_ring() {
        let mut ring = Ring::new(1000);
        ring.wrote(900);
        ring.reader_at(800);
        ring.wrote(900);
        ring.reader_at(100); // 300 further, through the end
        assert_eq!((ring.read(), ring.ahead()), (1100, 700));
        ring.reader_at(100); // it stood still
        assert_eq!(ring.read(), 1100);
        assert!(!ring.underrun());
    }

    #[test]
    fn a_reader_that_starts_again_has_everything_ahead_of_it_once_more() {
        let mut ring = Ring::new(1000);
        ring.wrote(1000);
        ring.reader_at(481);
        assert_eq!((ring.ahead(), ring.space()), (519, 481));
        ring.reader_restarts();
        assert_eq!((ring.read(), ring.ahead(), ring.space()), (0, 1000, 0));
        ring.reader_at(10);
        assert_eq!(ring.read(), 10);
    }

    #[test]
    fn a_ring_of_no_bytes_a_reader_offset_past_the_end_and_counters_at_their_limit_do_not_panic() {
        let mut empty = Ring::new(0);
        empty.wrote(5);
        empty.reader_at(3);
        assert_eq!(empty.write_offset(), 0);
        let _ = (empty.ahead(), empty.space());

        let mut ring = Ring::new(1000);
        ring.wrote(10);
        for offset in [1000, 1001, u32::MAX, 0, u32::MAX - 1] {
            ring.reader_at(offset);
            assert!(ring.read() < 10 + 1000 * 5, "{offset}");
        }
        // positions are bytes since the start: at the top of the count they stop, not wrap
        let mut ring = Ring::new(1000);
        ring.wrote(u32::MAX);
        ring.wrote(u32::MAX);
        assert_eq!(ring.written(), u32::MAX);
        ring.reader_at(999);
        ring.reader_at(500);
        assert!(ring.ahead() <= ring.written());
        assert_eq!(ring.space(), 0);
    }

    #[test]
    fn a_reader_that_passes_the_writer_is_an_underrun_that_stays() {
        let mut ring = Ring::new(1000);
        ring.wrote(100);
        ring.reader_at(100);
        assert!(!ring.underrun(), "it may catch up");
        ring.reader_at(101);
        assert!(ring.underrun());
        assert_eq!(ring.ahead(), 0);
        ring.wrote(500);
        assert!(ring.underrun(), "what went out wrong stays wrong");
    }

    #[test]
    fn the_outcome_goes_into_the_reply_from_byte_four() {
        let mut reply = [0; 64];
        Outcome {
            ended: ENDED_RELEASED,
            received: 0x000B_A74C,
            sent: 0x000B_A800,
            least_ahead: 0x1234,
            ticks: 0x01C9_C380,
            counter: 0x0FFF,
            spi_flags: 0x40,
            spi_state: 0x20,
            selects: 2,
            waiting: 7,
            gap_ticks: 0x0102_0304,
            sent_first: 481,
            first_from: [1; 8],
            second_to: [2; 8],
            second_from: [3; 8],
        }
        .write(&mut reply);
        assert_eq!(reply[..8], [0, 0, 0, 0, ENDED_RELEASED, 0, 0, 0]);
        assert_eq!(reply[8..12], 0x000B_A74Cu32.to_le_bytes());
        assert_eq!(reply[12..16], 0x000B_A800u32.to_le_bytes());
        assert_eq!(reply[16..20], 0x1234u32.to_le_bytes());
        assert_eq!(reply[20..24], 0x01C9_C380u32.to_le_bytes());
        assert_eq!(reply[24..32], [0xFF, 0x0F, 0x40, 0x20, 2, 7, 0, 0]);
        assert_eq!(reply[32..40], [4, 3, 2, 1, 0xE1, 1, 0, 0]);
        assert_eq!((reply[40], reply[48], reply[56], reply[63]), (1, 2, 3, 3));
    }
}
