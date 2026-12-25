//! What is played: the examples of `logica-protocols`, and UART, SPI and I2C, for which it has
//! generators but no example. Its I2S example is left out: no rate of the board divides its clock of
//! 3.072 MHz, so at 24 million steps a second the clock's halves are 3 or 4 steps long, and that is no
//! longer taken for a clock. Ours has 3 MHz, 8 steps.

use logica_protocols::examples::example;
use logica_protocols::synth::{
    GenCapture, I2cTransfer, Lane, UartOptions, i2c_transaction, i2s_stream, make_capture, spi_frame,
    uart_send,
};

pub struct Signal {
    pub name: &'static str,
    /// The board's steps a second: a divisor of 240 MHz with several steps in the shortest pulse,
    /// and slow enough that the signal fits in the board's memory.
    pub step_hz: u32,
    /// How to make it; without, the example of that name.
    build: Option<fn() -> GenCapture>,
}

const fn known(name: &'static str, step_hz: u32) -> Signal {
    Signal { name, step_hz, build: None }
}

const fn made(name: &'static str, step_hz: u32, build: fn() -> GenCapture) -> Signal {
    Signal { name, step_hz, build: Some(build) }
}

pub const SIGNALS: &[Signal] = &[
    made("uart", 4_000_000, || uart(115_200.0)),
    made("uart-fast", 24_000_000, || uart(3e6)),
    made("spi", 10_000_000, || spi(1e6)),
    made("spi-fast", 30_000_000, || spi(5e6)),
    made("spi-short", 10_000_000, || spi_frames(1e6, 0, 8, 4, 20e-6)),
    made("spi-even", 10_000_000, || spi_frames(1e6, 0, 20, 4, 60e-6)),
    made("spi-mode3", 10_000_000, || spi_frames(1e6, 3, 8, 2, 200e-6)),
    made("i2c", 4_000_000, || i2c(100e3)),
    made("i2c-fast", 10_000_000, || i2c(400e3)),
    known("can", 5_000_000),
    made("i2s", 24_000_000, i2s),
    known("swd", 10_000_000),
    known("jtag", 10_000_000),
    known("servo", 100_000),
    known("nec", 100_000),
    known("dht22", 1_000_000),
    known("ws2812", 20_000_000),
    known("onewire", 1_000_000),
    known("dmx512", 4_000_000),
];

impl Signal {
    pub fn capture(&self) -> Result<GenCapture, String> {
        let build = match self.build {
            Some(build) => build,
            None => example(self.name).ok_or("logica-protocols has no such example")?.build,
        };
        Ok(build())
    }

    /// The sample rate to capture it with: several samples a step, from the rates the analyser
    /// streams on eight inputs.
    pub fn rate_hz(&self) -> f64 {
        if self.step_hz <= 5_000_000 { 50e6 } else { 250e6 }
    }
}

fn uart(baud: f64) -> GenCapture {
    let mut tx = Lane::high(100e6);
    let bit = 1.0 / baud;
    let options = UartOptions::baud(baud);
    let t = uart_send(&mut tx, 50.0 * bit, b"Logica plays this.\r\n", options);
    let t = uart_send(&mut tx, t + 40.0 * bit, &[0x00, 0xff, 0x55, 0xaa, 0x01, 0x80], options);
    make_capture("UART", 100e6, t + 50.0 * bit, vec![(0, "TX", tx)])
}

// Pauses of over 30 times a frame's length: the chip select's frames stand alone.
fn spi(hz: f64) -> GenCapture {
    spi_frames(hz, 0, 5, 4, 1100.0 / hz)
}

/// `frames` transfers of `bytes` bytes with the same pause between them, which in the shorter pauses
/// were once taken for JTAG (#349).
fn spi_frames(hz: f64, mode: u8, frames: u8, bytes: usize, pause: f64) -> GenCapture {
    let rate = 100e6;
    let mut clk = if mode >= 2 { Lane::high(rate) } else { Lane::low(rate) };
    let (mut cs, mut mosi, mut miso) = (Lane::high(rate), Lane::low(rate), Lane::low(rate));
    let mut t = 50.0 / hz;
    for k in 0..frames {
        let out = &[0x9f, k, 0xa5, !k][..bytes];
        let back = &[0x00, 0xef, 0x40, k.wrapping_mul(37)][..bytes];
        t = spi_frame(
            &mut clk,
            Some(&mut cs),
            Some(&mut mosi),
            Some(&mut miso),
            t,
            hz,
            mode,
            out,
            back,
            true,
        ) + pause;
    }
    make_capture(
        "SPI",
        rate,
        t + 50.0 / hz,
        vec![(0, "CLK", clk), (1, "CS", cs), (2, "MOSI", mosi), (3, "MISO", miso)],
    )
}

fn i2c(hz: f64) -> GenCapture {
    let rate = 100e6;
    let (mut scl, mut sda) = (Lane::high(rate), Lane::high(rate));
    let to = |address, read, data: &[u8], nack| I2cTransfer { address, read, data: data.to_vec(), nack };
    let mut t = 20.0 / hz;
    for transfers in [
        vec![to(0x50, false, &[0x00, 0x10], false), to(0x50, true, &[0xde, 0xad, 0xbe, 0xef], false)],
        vec![to(0x3c, false, &[0x00, 0xaf, 0x81, 0x7f], false)],
        vec![to(0x68, false, &[], true)],
        vec![to(0x68, false, &[0x75], false), to(0x68, true, &[0x71], false)],
    ] {
        t = i2c_transaction(&mut scl, &mut sda, t, hz, &transfers) + 20.0 / hz;
    }
    make_capture("I2C", rate, t + 20.0 / hz, vec![(0, "SCL", scl), (1, "SDA", sda)])
}

fn i2s() -> GenCapture {
    let rate = 96e6;
    let (mut sck, mut ws, mut sd) = (Lane::low(rate), Lane::low(rate), Lane::low(rate));
    let samples: Vec<(i64, i64)> = (0..48).map(|i| (i * 1000, -i * 1000)).collect();
    i2s_stream(&mut sck, &mut ws, &mut sd, 0.0, 3e6, 32, &samples, 16);
    make_capture("I2S", rate, 0.0011, vec![(0, "BCLK", sck), (1, "WS", ws), (2, "SD", sd)])
}
