#!/usr/bin/env python3
"""Sends the test board every command and compares the answers. Run it after loading a program.

    python3 bench/weact-h743/check_board.py /dev/cu.usbmodem1101

It drives the outputs at 3.3 V, so the wiring rules of README.md hold. It sends nothing to an analyser's
USB port, no JTAG command that drives a line, and not BOOTLOADER. macOS and Linux; about a minute.
"""
import os
import re
import select
import struct
import sys
import termios
import time
import zlib

ALL = "ffffffff"
HEX = "[0-9a-f]{8}"


class Board:
    def __init__(self, path):
        self.fd = os.open(path, os.O_RDWR | os.O_NOCTTY | os.O_NONBLOCK)
        mode = termios.tcgetattr(self.fd)
        mode[0] = mode[1] = mode[3] = 0
        mode[2] = termios.CS8 | termios.CREAD | termios.CLOCAL
        termios.tcsetattr(self.fd, termios.TCSANOW, mode)
        self.unread = b""
        self.failed = 0
        self.asked = 0
        # what an earlier program left unread goes first
        self.write(b"PING\n")
        while not self.line().startswith("OK PONG"):
            pass

    def write(self, data):
        while data:
            select.select([], [self.fd], [], 5)
            try:
                data = data[os.write(self.fd, data):]
            except BlockingIOError:
                pass

    def line(self, seconds=10):
        end = time.monotonic() + seconds
        while b"\n" not in self.unread:
            if not select.select([self.fd], [], [], max(0, end - time.monotonic()))[0]:
                raise SystemExit("The board does not answer.")
            self.unread += os.read(self.fd, 65536)
        line, self.unread = self.unread.split(b"\n", 1)
        return line.decode(errors="replace").strip()

    def judge(self, asked, answer, wanted):
        self.asked += 1
        if not re.fullmatch(wanted, answer):
            self.failed += 1
            print(f"{asked}\n  answered {answer}\n  wanted   {wanted}")
            if self.failed == 10:
                raise SystemExit("Ten wrong answers; the rest was not tried.")
        return answer

    def ask(self, command, wanted="OK"):
        self.write(command.encode() + b"\n")
        return self.judge(command, self.line(), wanted)

    def upload(self, command, data, done, damage=False):
        """The blocks of a signal with their CRC-32, as `PLAY LOAD` takes them."""
        size = int(self.ask(command, r"OK PLAY READY \d+").split()[-1])
        for at in range(0, len(data), size):
            block = data[at:at + size]
            self.write(block + struct.pack("<I", zlib.crc32(block) ^ damage))
            if done.startswith("ERR"):
                break  # the first block is refused
            self.judge("a block", self.line(), r"OK BLOCK \d+")
        self.judge("the upload", self.line(), done)


def plain(b):
    b.ask("STOP")
    b.ask("PING", r"OK PONG \d+")
    b.ask("ID", "OK LOGICA-BENCH 2 WEACT-H743VI")
    b.ask("STATUS", "OK 00000000 00000000 jtag-off")
    b.ask("HELD", rf"OK HELD low {HEX} high {HEX} .*")
    b.ask("ANALYSER WEACT", "OK ANALYSER WEACT 16: .*")
    b.ask("OUT 10000", "ERR OUT 00010000 names inputs the analyser does not have.*")
    b.ask("ANALYSER DLA16 8", "OK ANALYSER DLA16 8: .*")
    b.ask("ANALYSER NONE", "ERR ANALYSER needs .*")
    b.ask("ANALYSER DLA32", "OK ANALYSER DLA32 32: .*")
    b.ask("EDGES", "OK EDGES 0")
    b.ask("EDGES 3", "OK EDGES 3")
    b.ask("EDGES 4", "ERR EDGES needs .*")
    b.ask("EDGES 0", "OK EDGES 0")
    b.ask("PWM", "OK PWM P0 .*; P1 .*; P2 .*; P3 .*")
    b.ask("DISP ROW 40", "OK [0-9a-f]{640}")
    b.ask("DISP ROW 80", "ERR DISP ROW needs .*")
    b.ask("DISP OFF")
    b.ask("DISP ON")
    b.ask("JTAG", "ERR JTAG needs .*")
    b.ask("JTAG OFF")
    b.ask("NONSENSE", "ERR NONSENSE is not a command")
    b.ask("X" * 120, "ERR the line is too long")
    b.judge("the rest of the long line", b.line(), r"ERR X+ is not a command")


def levels(b):
    b.ask("PAT busy 1000 1", "ERR PAT drives the inputs OUT named.*")
    b.ask(f"OUT {ALL}")
    b.ask("SETM 5a5a5a5a")
    b.ask("STATUS", f"OK {ALL} 5a5a5a5a jtag-off")
    b.ask("SET 0 1")
    b.ask("SET 32 1", "ERR SET needs .*")
    b.ask("STATUS", f"OK {ALL} 5a5a5a5b jtag-off")
    b.ask("ALL0")
    b.ask("STATUS", f"OK {ALL} 00000000 jtag-off")
    b.ask("DAC 1500", "ERR the board drives 01010000.*")
    b.ask("STOP")
    b.ask("SET 0 1", "ERR IN0 is not driven.*")
    b.ask("DAC 5000", "ERR DAC needs .*")
    b.ask("DAC 1500", "OK DAC 1500: .*")
    b.ask("OUT 10000", "ERR the analogue level is on.*")
    b.ask("DAC OFF")


def analogue(b):
    b.ask("LEVEL", r"OK LEVEL off, supply 3[1-5]\d\d")
    for wrong in ("LEVEL 100", "LEVEL 3101", "LEVEL 1.5", "LEVEL 1000 IN5", "LEVEL 1000 0"):
        b.ask(wrong, "ERR LEVEL .*")
    b.ask("OUT 00800000")
    b.ask("LEVEL 1000 IN23", "ERR the board drives 00800000.*")
    b.ask("STOP")
    b.ask("ANALYSER WEACT", "OK ANALYSER WEACT 16: .*")
    b.ask("LEVEL 1000 IN23", "ERR the analyser has 16 inputs.*")
    b.ask("ANALYSER DLA32", "OK ANALYSER DLA32 32: .*")
    for where, on, how in (("", "01010000", "through PA5"), (" IN23", "00800000", "by its own wire")):
        for mv in (200, 700, 1500, 2400, 3100):
            answer = b.ask(f"LEVEL {mv}{where}", rf"OK LEVEL {mv} asked, \d+ measured, supply \d+, on {on} {how}")
            seen = int(re.search(r"(\d+) measured", answer)[1])
            b.judge(f"LEVEL {mv}{where}, 5 mV", "near" if abs(seen - mv) <= 5 else f"{seen} mV", "near")
        b.ask("LEVEL", rf"OK LEVEL 3100 asked, \d+ measured, supply \d+, on {on} {how}")
        b.ask(f"OUT {on}", "ERR the analogue level is on.*")
        b.ask("WIRES", "ERR WIRES needs the lines to itself.*")
    b.ask("LEVEL OFF")
    b.ask("LEVEL", r"OK LEVEL off, supply 3[1-5]\d\d")


def patterns(b):
    b.ask(f"OUT {ALL}")
    for kind in ("busy", "slow", "burst", "one31", "rare"):
        b.ask(f"PAT {kind} 500000 1", f"OK PAT {kind} at 500000.000 steps a second on {ALL}, start value 1")
        time.sleep(2)
        b.ask("PAT STATUS", r"OK PAT on \d{6,} steps computed, 0 late refills")
    b.ask("PAT busy 1000000 1", "ERR PAT needs .*")
    b.ask("PAT loop 7000001 1", "ERR PAT loop needs .*")
    b.ask("PAT STOP")
    b.ask("STATUS", f"OK {ALL} 00000000 jtag-off")
    none = "missed on port D 0, E 0, B 0"
    for mask in ("000000ff", "0000ffff", ALL):
        b.ask(f"OUT {mask}")
        for rate in (10000, 12000000, 20000000, 24000000, 30000000):
            b.ask(f"PAT loop {rate} 1", f"OK PAT loop at {rate}.000 steps a second on {mask}, start value 1")
            time.sleep(1)
            b.ask("PAT STATUS", rf"OK PAT on \d+ steps due, {none}")
            b.ask("PAT STOP")
            b.ask("PAT STATUS", rf"OK PAT off \d+ steps due, {none}")


def play(b):
    none = "missed on port D 0, E 0, B 0"
    b.ask("PLAY 1000000", "ERR .*")
    b.ask("PLAY LOAD 6", "ERR PLAY LOAD needs .*")
    for mask, most in (("0000ffff", 65468), ("03ffffff", 32704), (ALL, 21780)):
        b.ask(f"OUT {mask}")
        b.ask(f"PLAY LOAD {most + 4}", "ERR .*")
        steps = struct.pack(f"<{most}I", *(pow(3, k, 1 << 32) for k in range(most)))
        b.upload(f"PLAY LOAD {most}", steps, f"OK PLAY LOAD {most} steps on {mask}")
        for rate in (1000000, 24000000, 30000000):
            b.ask(f"PLAY {rate}", f"OK PLAY {most} steps at {rate} a second on {mask}, once")
            time.sleep(0.2)
            b.ask("PLAY STATUS", f"OK PLAY done {most} steps due, {none}")
            last = struct.unpack("<I", steps[-4:])[0] & int(mask, 16)
            b.ask("STATUS", f"OK {mask} {last:08x} jtag-off")
            b.ask(f"PLAY {rate} LOOP", f"OK PLAY {most} steps at {rate} a second on {mask}, again and again")
            time.sleep(0.5)
            b.ask("PLAY STOP")
            b.ask("PLAY STATUS", rf"OK PLAY off \d+ steps due, {none}")
    b.upload("PLAY LOAD 4096", bytes(16384), "ERR the block at step 0 .*", damage=True)
    b.ask("PLAY 1000000", "ERR nothing is loaded.*")
    b.ask("STOP")


def timed(b):
    none = "missed on port D 0, E 0, B 0, lengths 0"
    steps = lambda lengths: b"".join(struct.pack("<II", pow(3, k, 1 << 32), t) for k, t in enumerate(lengths))
    b.ask("PLAY TIMED LOAD 16", "ERR PLAY drives .*")
    b.ask(f"OUT {ALL}")
    for wrong in ("PLAY TIMED LOAD", "PLAY TIMED LOAD 0", "PLAY TIMED 5", "PLAY TIMED LOOP 5"):
        b.ask(wrong, "ERR PLAY TIMED takes .*")
    for mask, most in (("0000ffff", 43626), ("03ffffff", 26150), (ALL, 18660)):
        b.ask(f"OUT {mask}")
        b.ask(f"PLAY TIMED LOAD {most + 1}", "ERR .*")
        for lengths in ([20] * most, [20 + 7 * (k % 300) for k in range(most)]):
            took = sum(lengths) // 240
            b.upload(f"PLAY TIMED LOAD {most}", steps(lengths),
                     f"OK PLAY TIMED LOAD {most} steps in {most} parts, {took} us on {mask}")
            b.ask("PLAY TIMED", f"OK PLAY TIMED {most} parts, {took} us on {mask}, once")
            time.sleep(took / 1e6 + 0.2)
            b.ask("PLAY STATUS", f"OK PLAY done {most} steps due, {none}")
            last = pow(3, most - 1, 1 << 32) & int(mask, 16)
            b.ask("STATUS", f"OK {mask} {last:08x} jtag-off")
            b.ask("PLAY TIMED LOOP", f"OK PLAY TIMED {most} parts, {took} us on {mask}, again and again")
            time.sleep(0.5)
            b.ask("PLAY STOP")
            b.ask("PLAY STATUS", rf"OK PLAY off \d+ steps due, {none}")
        b.ask("PLAY 1000000", "ERR the steps loaded have their own lengths.*")
    # 200 steps of 1 ms are four parts each
    b.upload("PLAY TIMED LOAD 200", steps([240000] * 200),
             f"OK PLAY TIMED LOAD 200 steps in 800 parts, 200000 us on {ALL}")
    b.ask("PLAY TIMED", f"OK PLAY TIMED 800 parts, 200000 us on {ALL}, once")
    b.ask("PLAY STATUS", rf"OK PLAY on \d+ steps due, {none}")
    time.sleep(0.3)
    b.ask("PLAY STATUS", f"OK PLAY done 800 steps due, {none}")
    b.upload("PLAY TIMED LOAD 20", steps([100] * 19 + [19]), "ERR step 19 has the length 00000013.*")
    b.upload("PLAY TIMED LOAD 20", steps([100] * 19 + [1 << 24 | 100]), "ERR step 19 has the length 01000064.*")
    b.upload("PLAY TIMED LOAD 15", steps([100] * 15), "ERR PLAY TIMED needs 16 parts or more.*")
    b.upload("PLAY TIMED LOAD 500", steps([1 << 23] * 500), "ERR no room from step 145 on.*")
    b.upload("PLAY TIMED LOAD 500", steps([100] * 500), "ERR the block at step 0 .*", damage=True)
    b.ask("PLAY TIMED", "ERR no steps with lengths are loaded.*")
    b.ask("STOP")


def wires(b):
    b.ask("OUT 1")
    b.ask("WIRES", "ERR WIRES needs the lines to itself.*")
    b.ask("STOP")
    found = b.ask("WIRES", rf"OK WIRES connected {HEX} open {HEX} unsure {HEX} held {HEX} short 00000000")
    print(found)
    b.ask("WIRES TIMES", r"OK WIRES TIMES( >| -| \d+(\.\d)?){32}")
    b.ask("WIRES ALL", "ERR WIRES takes .*")


def main():
    if len(sys.argv) != 2:
        raise SystemExit(__doc__)
    b = Board(sys.argv[1])
    try:
        for part in (plain, levels, analogue, patterns, play, timed, wires):
            part(b)
    finally:
        b.write(b"STOP\n")  # whatever went wrong, nothing stays driven
    b.line()
    b.ask("STATUS", "OK 00000000 00000000 jtag-off")
    print(f"{b.asked} answers, {b.failed} wrong")
    return b.failed != 0


if __name__ == "__main__":
    sys.exit(main())
