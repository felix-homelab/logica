//! A RISC-V core with the instructions the firmware is built with (RV32IMAC), as the public
//! specification describes them. No interrupts, and of the privileged state only what a trap needs.

use crate::chip::Chip;

/// Cycles a taken branch and a division take beyond the one of every instruction.
const BRANCH: u64 = 1;
const DIVISION: u64 = 16;

pub struct Cpu {
    pub pc: u32,
    registers: [u32; 32],
    /// `mtvec`, `mepc` and `mcause`.
    trap: [u32; 3],
}

/// Which of them a register of the core is.
fn of_a_trap(number: u32) -> Option<usize> {
    [0x305, 0x341, 0x342].iter().position(|&known| known == number)
}

/// Bits `high` to `low` of an instruction.
fn bits(word: u32, high: u32, low: u32) -> u32 {
    (word >> low) & ((1 << (high - low + 1)) - 1)
}

/// The low `width` bits as a signed number.
fn signed(word: u32, width: u32) -> u32 {
    (((word << (32 - width)).cast_signed()) >> (32 - width)).cast_unsigned()
}

impl Cpu {
    pub fn new(pc: u32) -> Self {
        Self { pc, registers: [0; 32], trap: [0; 3] }
    }

    /// The processor stops at the next instruction with this cause.
    pub fn trap(&mut self, cause: u32) {
        (self.trap[1], self.trap[2]) = (self.pc, cause);
        self.pc = self.trap[0];
    }

    /// Runs one instruction.
    pub fn step(&mut self, chip: &mut Chip) -> Result<(), String> {
        let first = chip.fetch(self.pc)?;
        let (word, length) = if first & 3 == 3 {
            (first, 4)
        } else {
            (expand(first & 0xFFFF).ok_or_else(|| self.unknown(first))?, 2)
        };
        chip.pass(1);
        let next = self.pc.wrapping_add(length);
        let mut jump = None;
        let (function, high) = (bits(word, 14, 12), word >> 25);
        let (a, b) =
            (self.registers[bits(word, 19, 15) as usize], self.registers[bits(word, 24, 20) as usize]);
        let immediate = signed(word >> 20, 12);
        let result = match word & 0x7F {
            0x37 => Some(word & 0xFFFF_F000),
            0x17 => Some(self.pc.wrapping_add(word & 0xFFFF_F000)),
            0x6F => {
                let offset = bits(word, 31, 31) << 20
                    | bits(word, 19, 12) << 12
                    | bits(word, 20, 20) << 11
                    | bits(word, 30, 21) << 1;
                jump = Some(self.pc.wrapping_add(signed(offset, 21)));
                Some(next)
            }
            0x67 => {
                jump = Some(a.wrapping_add(immediate) & !1);
                Some(next)
            }
            0x63 => {
                let offset = bits(word, 31, 31) << 12
                    | bits(word, 7, 7) << 11
                    | bits(word, 30, 25) << 5
                    | bits(word, 11, 8) << 1;
                let taken = match function {
                    0 => a == b,
                    1 => a != b,
                    4 => a.cast_signed() < b.cast_signed(),
                    5 => a.cast_signed() >= b.cast_signed(),
                    6 => a < b,
                    7 => a >= b,
                    _ => return Err(self.unknown(word)),
                };
                if taken {
                    jump = Some(self.pc.wrapping_add(signed(offset, 13)));
                }
                None
            }
            0x03 => {
                let at = a.wrapping_add(immediate);
                Some(match function {
                    0 => signed(chip.load(at, 1)?, 8),
                    1 => signed(chip.load(at, 2)?, 16),
                    2 => chip.load(at, 4)?,
                    4 => chip.load(at, 1)?,
                    5 => chip.load(at, 2)?,
                    _ => return Err(self.unknown(word)),
                })
            }
            0x23 => {
                let offset = signed(high << 5 | bits(word, 11, 7), 12);
                chip.store(a.wrapping_add(offset), 1 << function, b)?;
                None
            }
            0x13 => Some(calculate(function, a, immediate, function == 5 && high == 32)),
            0x33 if high == 1 => {
                if function >= 4 {
                    chip.pass(DIVISION);
                }
                Some(multiply(function, a, b))
            }
            0x33 => Some(calculate(function, a, b, high == 32)),
            // a fence, and the registers of the core, which the firmware sets once at its start
            0x0F => None,
            0x73 if function != 0 => {
                let known = of_a_trap(word >> 20);
                let old = known.map_or(0, |at| self.trap[at]);
                // only `csrw` and `csrr` of them are used
                if let Some(at) = known.filter(|_| function == 1) {
                    self.trap[at] = a;
                }
                Some(old)
            }
            0x2F => {
                let old = if high >> 2 == 3 { 0 } else { chip.load(a, 4)? };
                let new = match high >> 2 {
                    0 => Some(old.wrapping_add(b)),
                    1 | 3 => Some(b),
                    2 => None,
                    4 => Some(old ^ b),
                    8 => Some(old | b),
                    12 => Some(old & b),
                    16 => Some(old.cast_signed().min(b.cast_signed()).cast_unsigned()),
                    20 => Some(old.cast_signed().max(b.cast_signed()).cast_unsigned()),
                    24 => Some(old.min(b)),
                    28 => Some(old.max(b)),
                    _ => return Err(self.unknown(word)),
                };
                if let Some(new) = new {
                    chip.store(a, 4, new)?;
                }
                Some(old)
            }
            _ => return Err(self.unknown(word)),
        };
        let target = bits(word, 11, 7) as usize;
        if let Some(result) = result
            && target != 0
        {
            self.registers[target] = result;
        }
        if jump.is_some() {
            chip.pass(BRANCH);
        }
        self.pc = jump.unwrap_or(next);
        Ok(())
    }

    fn unknown(&self, word: u32) -> String {
        format!("the instruction {word:#010x} at {:#x} is not one this core knows", self.pc)
    }
}

fn calculate(function: u32, a: u32, b: u32, other: bool) -> u32 {
    match function {
        0 if other => a.wrapping_sub(b),
        0 => a.wrapping_add(b),
        1 => a.wrapping_shl(b),
        2 => u32::from(a.cast_signed() < b.cast_signed()),
        3 => u32::from(a < b),
        4 => a ^ b,
        5 if other => a.cast_signed().wrapping_shr(b).cast_unsigned(),
        5 => a.wrapping_shr(b),
        6 => a | b,
        _ => a & b,
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn multiply(function: u32, a: u32, b: u32) -> u32 {
    let (wide_a, wide_b) = (i64::from(a.cast_signed()), i64::from(b.cast_signed()));
    match function {
        0 => a.wrapping_mul(b),
        1 => ((wide_a * wide_b) >> 32) as u32,
        2 => ((wide_a * i64::from(b)) >> 32) as u32,
        3 => ((u64::from(a) * u64::from(b)) >> 32) as u32,
        4 if b == 0 => u32::MAX,
        4 => a.cast_signed().wrapping_div(b.cast_signed()).cast_unsigned(),
        5 => a.checked_div(b).unwrap_or(u32::MAX),
        6 if b == 0 => a,
        6 => a.cast_signed().wrapping_rem(b.cast_signed()).cast_unsigned(),
        _ => a.checked_rem(b).unwrap_or(a),
    }
}

/// The 32-bit instruction that a compressed one stands for.
fn expand(c: u32) -> Option<u32> {
    let i = |immediate: u32, source: u32, function: u32, target: u32, code: u32| {
        (immediate & 0xFFF) << 20 | source << 15 | function << 12 | target << 7 | code
    };
    let store = |offset: u32, value: u32, base: u32| {
        (offset >> 5 & 0x7F) << 25 | value << 20 | base << 15 | 2 << 12 | (offset & 31) << 7 | 0x23
    };
    let r = |high: u32, b: u32, a: u32, function: u32, target: u32| {
        high << 25 | b << 20 | a << 15 | function << 12 | target << 7 | 0x33
    };
    let jump = |offset: u32, target: u32| {
        bits(offset, 20, 20) << 31
            | bits(offset, 10, 1) << 21
            | bits(offset, 11, 11) << 20
            | bits(offset, 19, 12) << 12
            | target << 7
            | 0x6F
    };
    let (target, second) = (bits(c, 11, 7), bits(c, 6, 2));
    // the short register numbers, x8 to x15
    let (low, high) = (8 + bits(c, 4, 2), 8 + bits(c, 9, 7));
    let small = signed(bits(c, 12, 12) << 5 | second, 6);
    let word = bits(c, 5, 5) << 6 | bits(c, 12, 10) << 3 | bits(c, 6, 6) << 2;
    let near = || {
        jump_offset(
            c,
            &[(12, 11), (8, 10), (10, 9), (9, 8), (6, 7), (7, 6), (2, 5), (11, 4), (5, 3), (4, 2), (3, 1)],
        )
    };
    Some(match (c & 3, c >> 13) {
        (0, 0) if c != 0 => {
            let up = bits(c, 10, 7) << 6 | bits(c, 12, 11) << 4 | bits(c, 5, 5) << 3 | bits(c, 6, 6) << 2;
            i(up, 2, 0, low, 0x13)
        }
        (0, 2) => i(word, high, 2, low, 0x03),
        (0, 6) => store(word, low, high),
        (1, 0) => i(small, target, 0, target, 0x13),
        (1, 1) => jump(near(), 1),
        (1, 2) => i(small, 0, 0, target, 0x13),
        (1, 3) if target == 2 => {
            let up = jump_offset(c, &[(12, 9), (4, 8), (3, 7), (5, 6), (2, 5), (6, 4)]);
            i(up, 2, 0, 2, 0x13)
        }
        (1, 3) => small << 12 | target << 7 | 0x37,
        (1, 4) => match (bits(c, 11, 10), bits(c, 6, 5)) {
            (0, _) => i(second, high, 5, high, 0x13),
            (1, _) => i(0x400 | second, high, 5, high, 0x13),
            (2, _) => i(small, high, 7, high, 0x13),
            (_, 0) => r(32, low, high, 0, high),
            (_, 1) => r(0, low, high, 4, high),
            (_, 2) => r(0, low, high, 6, high),
            _ => r(0, low, high, 7, high),
        },
        (1, 5) => jump(near(), 0),
        (1, function) => {
            let offset = jump_offset(c, &[(12, 8), (6, 7), (5, 6), (2, 5), (11, 4), (10, 3), (4, 2), (3, 1)]);
            bits(offset, 12, 12) << 31
                | bits(offset, 10, 5) << 25
                | high << 15
                | (function & 1) << 12
                | bits(offset, 4, 1) << 8
                | bits(offset, 11, 11) << 7
                | 0x63
        }
        (2, 0) => i(second, target, 1, target, 0x13),
        (2, 2) => {
            let up = bits(c, 3, 2) << 6 | bits(c, 12, 12) << 5 | bits(c, 6, 4) << 2;
            i(up, 2, 2, target, 0x03)
        }
        (2, 4) => match (bits(c, 12, 12), target, second) {
            (0, _, 0) => i(0, target, 0, 0, 0x67),
            (0, _, _) => r(0, second, 0, 0, target),
            (_, 0, 0) => return None,
            (_, _, 0) => i(0, target, 0, 1, 0x67),
            _ => r(0, second, target, 0, target),
        },
        (2, 6) => store(bits(c, 8, 7) << 6 | bits(c, 12, 9) << 2, second, 2),
        _ => return None,
    })
}

/// A signed offset put together from single bits, each named by its place in the instruction and
/// the one in the offset; the first is the sign.
fn jump_offset(c: u32, places: &[(u32, u32)]) -> u32 {
    let offset = places.iter().fold(0, |sum, &(from, to)| sum | bits(c, from, from) << to);
    signed(offset, places[0].1 + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The same instruction in both lengths, encoded by hand from the specification's tables.
    #[test]
    fn a_compressed_instruction_is_its_long_one() {
        for (short, long, what) in [
            (0x4501, 0x0000_0513, "li a0, 0"),
            (0x157D, 0xFFF5_0513, "addi a0, a0, -1"),
            (0x1141, 0xFF01_0113, "addi sp, sp, -16"),
            (0xC606, 0x0011_2623, "sw ra, 12(sp)"),
            (0x40B2, 0x00C1_2083, "lw ra, 12(sp)"),
            (0x8082, 0x0000_8067, "ret"),
            (0x852E, 0x00B0_0533, "mv a0, a1"),
            (0x952E, 0x00B5_0533, "add a0, a0, a1"),
            (0x8D0D, 0x40B5_0533, "sub a0, a0, a1"),
            (0x4188, 0x0005_A503, "lw a0, 0(a1)"),
            (0xC188, 0x00A5_A023, "sw a0, 0(a1)"),
            (0xBFFD, 0xFFFF_F06F, "j -2"),
            (0xDD7D, 0xFE05_0FE3, "beqz a0, -2"),
            (0x7179, 0xFD01_0113, "addi sp, sp, -48"),
        ] {
            assert_eq!(expand(short), Some(long), "{what}: {:#010x}", expand(short).unwrap_or(0));
        }
        assert_eq!(expand(0), None, "no instruction");
        assert_eq!(expand(0x9002), None, "a breakpoint");
    }

    #[test]
    fn a_division_by_zero_has_the_specified_result() {
        assert_eq!(multiply(4, 7, 0), u32::MAX);
        assert_eq!(multiply(5, 7, 0), u32::MAX);
        assert_eq!((multiply(6, 7, 0), multiply(7, 7, 0)), (7, 7));
        let least = 1 << 31;
        assert_eq!((multiply(4, least, u32::MAX), multiply(6, least, u32::MAX)), (least, 0));
        assert_eq!(multiply(4, 0xFFFF_FFF9, 2), 0xFFFF_FFFD, "-7 / 2 = -3");
    }

    #[test]
    fn a_shift_keeps_or_drops_the_sign() {
        assert_eq!(calculate(5, 0x8000_0000, 4, true), 0xF800_0000);
        assert_eq!(calculate(5, 0x8000_0000, 4, false), 0x0800_0000);
    }
}
