// The board's own display: 0.96 inch, 160 by 80 dots, controller ST7735S, on SPI4. Commands from
// the controller's datasheet (V1.5, the section numbers below); the picture is ours (face.h).
//
// face.h draws a whole picture into memory, about 30 times a second; `step` sends at most 48 changed
// dots of it, about 0.1 ms, and the program calls it once per turn of its main loop. So:
// - No interrupt and no DMA belongs to the display. The pattern's edges come from TIM1 and DMA1,
//   and its interrupt, which computes the next steps, goes before the main loop at any moment.
// - The chip's SPI port makes its own clock and never waits for an answer, so everything runs the
//   same with no display fitted. The program cannot tell whether one is.
// - What is left is the bus: the data/command line is on port E like some outputs, and a write to
//   it can hold a pattern's write to that port up by a few bus clocks, some nanoseconds (assumed,
//   not measured). `off` ends all of it for a run that must not have even that.

#pragma once

#include <SPI.h>
#include <string.h>

#include "face.h"

namespace screen {

constexpr uint32_t PIN_LIGHT = PE10;    // low switches the light on, through a transistor
constexpr uint32_t PIN_SELECT = PE11;   // low while the display listens
constexpr uint32_t PIN_CLOCK = PE12;    // SPI4
constexpr uint32_t PIN_COMMAND = PE13;  // low for a command, high for its data
constexpr uint32_t PIN_DATA = PE14;     // SPI4

constexpr uint8_t RUN = 48;  // dots sent at a time, at most
// The controller drives 162 by 132 dots; the glass is assumed to sit in the middle of them.
constexpr uint8_t LEFT = 1;
constexpr uint8_t TOP = 26;

// The core refuses a port without a pin for data in: it then leaves the port unset, and the first
// byte waits forever (seen on the board, core 3.1.0). PE13 can be that pin, so it is named here, and
// `set_up` takes it back for the command line. The display sends nothing.
SPIClass port(PIN_DATA, PIN_COMMAND, PIN_CLOCK);
uint16_t shown[face::HEIGHT][face::WIDTH];  // what the display has
bool is_on = false;
bool inverted = true;  // most of these panels need it; DISP INVERT if the ground is not black
bool turned = false;
bool sent_all = false;
uint8_t next_row = 0;
// Each picture also sends one whole row again: a dot that went wrong on its way, which this program
// cannot see, is right again within about 3 s.
uint8_t again_row = 0;
uint8_t again_from = 0;

void send(uint8_t command, const uint8_t* data, uint8_t length) {
  uint8_t bytes[RUN * 2];  // transfer may write into what it is given
  digitalWrite(PIN_SELECT, LOW);
  digitalWrite(PIN_COMMAND, LOW);
  port.transfer(&command, 1, SPI_TRANSMITONLY);
  digitalWrite(PIN_COMMAND, HIGH);
  if (length > 0 && length <= sizeof(bytes)) {
    memcpy(bytes, data, length);
    port.transfer(bytes, length, SPI_TRANSMITONLY);
  }
  digitalWrite(PIN_SELECT, HIGH);
}

void send(uint8_t command) { send(command, nullptr, 0); }

// Sends the dots from `from` to `to` of a row.
void send_run(uint8_t row, uint8_t from, uint8_t to) {
  const uint8_t across[4] = {0, static_cast<uint8_t>(LEFT + from), 0, static_cast<uint8_t>(LEFT + to)};
  const uint8_t down[4] = {0, static_cast<uint8_t>(TOP + row), 0, static_cast<uint8_t>(TOP + row)};
  uint8_t bytes[RUN * 2];
  uint8_t count = 0;
  for (uint8_t x = from; x <= to; x++) {
    const uint16_t dot = face::dots[row][x];
    shown[row][x] = dot;
    bytes[count++] = dot >> 8;
    bytes[count++] = dot & 0xFF;
  }
  send(0x2A, across, sizeof(across));  // 10.1.20, the columns
  send(0x2B, down, sizeof(down));      // 10.1.21, the rows
  send(0x2C, bytes, count);            // 10.1.22, the dots of that window
}

// Sends one run of changed dots, if there is one. True when it did.
bool step() {
  if (!is_on || sent_all) return false;
  for (; next_row < face::HEIGHT; next_row++) {
    const uint16_t* now = face::dots[next_row];
    const uint16_t* there = shown[next_row];
    if (next_row == again_row && again_from < face::WIDTH) {
      const uint8_t from = again_from;
      const uint8_t to = from + RUN < face::WIDTH ? from + RUN - 1 : face::WIDTH - 1;
      again_from = to + 1;
      send_run(next_row, from, to);
      return true;
    }
    if (memcmp(now, there, sizeof(shown[0])) == 0) continue;
    uint8_t from = 0;
    while (now[from] == there[from]) from++;
    uint8_t to = from;
    for (uint8_t x = from; x < face::WIDTH && x < from + RUN; x++) {
      if (now[x] != there[x]) to = x;
    }
    send_run(next_row, from, to);
    return true;
  }
  again_row = (again_row + 1) % face::HEIGHT;
  again_from = 0;
  sent_all = true;
  return false;
}

// Takes a new picture. Only when the last one is out, so that no half of one is seen.
bool ready() { return is_on && sent_all; }

void show(const face::State& state) {
  face::draw(state);
  sent_all = false;
  next_row = 0;
}

// Sends everything that is outstanding: at most about 50 ms.
void finish() {
  while (step()) {
  }
}

void set_up() {
  digitalWrite(PIN_LIGHT, HIGH);
  pinMode(PIN_LIGHT, OUTPUT);
  digitalWrite(PIN_SELECT, HIGH);
  pinMode(PIN_SELECT, OUTPUT);
  port.begin();
  port.beginTransaction(SPISettings(10000000, MSBFIRST, SPI_MODE0));  // the display takes 15 MHz
  digitalWrite(PIN_COMMAND, HIGH);  // only now: both calls above give the pin to the port
  pinMode(PIN_COMMAND, OUTPUT);
}

// Starts the display and clears it. Takes about 0.3 s, waits the datasheet asks for.
void on() {
  const uint8_t colours = 0x05;  // 16 bits a dot
  // across: rows and columns exchanged (MV) and one of them mirrored; the panel's blue comes first
  const uint8_t way = turned ? 0xA8 : 0x68;
  send(0x01);  // 10.1.2, reset
  delay(150);
  send(0x11);  // 10.1.12, out of sleep
  delay(120);
  send(0x3A, &colours, 1);      // 10.1.33
  send(0x36, &way, 1);          // 10.1.29
  send(inverted ? 0x21 : 0x20);  // 10.1.15 and 16
  // All of its memory, also around the glass: what it holds after power on is chance.
  const uint8_t black[RUN * 2] = {};
  for (uint8_t y = 0; y < 132; y++) {
    const uint8_t down[4] = {0, y, 0, y};
    for (uint8_t x = 0; x < 162; x += RUN) {
      const uint8_t last = x + RUN < 162 ? x + RUN - 1 : 161;
      const uint8_t across[4] = {0, x, 0, last};
      send(0x2A, across, sizeof(across));
      send(0x2B, down, sizeof(down));
      send(0x2C, black, (last - x + 1) * 2);
    }
  }
  send(0x29);  // 10.1.19, show it
  memset(shown, 0, sizeof(shown));
  sent_all = false;
  next_row = 0;
  digitalWrite(PIN_LIGHT, LOW);
  is_on = true;
}

void off() {
  digitalWrite(PIN_LIGHT, HIGH);
  if (is_on) send(0x28);  // 10.1.18, dark
  is_on = false;
}

}  // namespace screen
