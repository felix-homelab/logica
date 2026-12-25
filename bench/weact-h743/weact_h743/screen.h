// The board's own display: 0.96 inch, 160 by 80 dots, controller ST7735S, on SPI4. Commands from
// the controller's datasheet (V1.5, the section numbers below); the letters are ours (font.h).
//
// It holds 10 rows of 26 characters. `show` only writes into memory; `step` sends at most one
// changed character, about 0.1 ms, and the program calls it once per turn of its main loop. So:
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

#include "font.h"

namespace screen {

constexpr uint32_t PIN_LIGHT = PE10;    // low switches the light on, through a transistor
constexpr uint32_t PIN_SELECT = PE11;   // low while the display listens
constexpr uint32_t PIN_CLOCK = PE12;    // SPI4
constexpr uint32_t PIN_COMMAND = PE13;  // low for a command, high for its data
constexpr uint32_t PIN_DATA = PE14;     // SPI4

constexpr uint8_t ROWS = 10;
constexpr uint8_t COLUMNS = 26;
constexpr uint8_t CELL_WIDTH = 6;
constexpr uint8_t CELL_HEIGHT = 8;
// The controller drives 162 by 132 dots; the glass is assumed to sit in the middle of them.
constexpr uint8_t LEFT = 1;
constexpr uint8_t TOP = 26;

constexpr uint16_t WHITE = 0xFFFF;
constexpr uint16_t YELLOW = 0xFFE0;
constexpr uint16_t RED = 0xF800;
constexpr uint16_t GREEN = 0x07E0;
constexpr uint16_t GREY = 0x8410;

struct Cell {
  char letter;
  uint16_t colour;
};

SPIClass port(PIN_DATA, PNUM_NOT_DEFINED, PIN_CLOCK);
Cell wanted[ROWS][COLUMNS];
Cell shown[ROWS][COLUMNS];
bool is_on = false;
bool inverted = true;  // most of these panels need it; DISP INVERT if the ground is not black
bool turned = false;
uint16_t next_cell = 0;

void send(uint8_t command, const uint8_t* data, uint8_t length) {
  uint8_t bytes[CELL_WIDTH * CELL_HEIGHT * 2];  // transfer may write into what it is given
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

void draw(uint8_t row, uint8_t column, const Cell& cell) {
  const uint8_t x = LEFT + column * CELL_WIDTH + 2;  // 26 letters leave 4 dots over
  const uint8_t y = TOP + row * CELL_HEIGHT;
  const uint8_t across[4] = {0, x, 0, static_cast<uint8_t>(x + CELL_WIDTH - 1)};
  const uint8_t down[4] = {0, y, 0, static_cast<uint8_t>(y + CELL_HEIGHT - 1)};
  uint8_t dots[CELL_WIDTH * CELL_HEIGHT * 2] = {};
  const uint8_t* letter = font::ROWS[cell.letter - font::FIRST];
  for (uint8_t line = 0; line < 7; line++) {
    for (uint8_t dot = 0; dot < 5; dot++) {
      if (!(letter[line] & (0x10 >> dot))) continue;
      uint8_t* at = &dots[(line * CELL_WIDTH + dot) * 2];
      at[0] = cell.colour >> 8;
      at[1] = cell.colour & 0xFF;
    }
  }
  send(0x2A, across, sizeof(across));  // 10.1.20, the columns
  send(0x2B, down, sizeof(down));      // 10.1.21, the rows
  send(0x2C, dots, sizeof(dots));      // 10.1.22, the dots of that window
}

// Sends one changed character, if there is one. True when it did.
bool step() {
  if (!is_on) return false;
  for (uint16_t looked = 0; looked < ROWS * COLUMNS; looked++) {
    const uint8_t row = next_cell / COLUMNS;
    const uint8_t column = next_cell % COLUMNS;
    next_cell = (next_cell + 1) % (ROWS * COLUMNS);
    const Cell& cell = wanted[row][column];
    Cell& there = shown[row][column];
    if (cell.letter == there.letter && cell.colour == there.colour) continue;
    draw(row, column, cell);
    there = cell;
    return true;
  }
  return false;
}

// Sends everything that is outstanding: at most about 30 ms.
void finish() {
  while (step()) {
  }
}

// Puts a text into a row, in capitals, cut at the edge.
void show(uint8_t row, uint16_t colour, const char* text) {
  bool ended = false;
  for (uint8_t column = 0; column < COLUMNS; column++) {
    char letter = ended ? ' ' : text[column];
    if (letter == '\0') {
      ended = true;
      letter = ' ';
    }
    if (letter >= 'a' && letter <= 'z') letter -= 'a' - 'A';
    if (letter < font::FIRST || letter > font::LAST) letter = '?';
    wanted[row][column] = {letter, letter == ' ' ? WHITE : colour};
  }
}

void set_up() {
  digitalWrite(PIN_LIGHT, HIGH);
  pinMode(PIN_LIGHT, OUTPUT);
  digitalWrite(PIN_SELECT, HIGH);
  pinMode(PIN_SELECT, OUTPUT);
  digitalWrite(PIN_COMMAND, HIGH);
  pinMode(PIN_COMMAND, OUTPUT);
  port.begin();
  port.beginTransaction(SPISettings(10000000, MSBFIRST, SPI_MODE0));  // the display takes 15 MHz
  for (uint8_t row = 0; row < ROWS; row++) show(row, WHITE, "");
}

// Starts the display and clears it. Takes about 0.3 s, waits the datasheet asks for.
void on() {
  const uint8_t colours = 0x05;  // 16 bits a dot
  // across: rows and columns exchanged (MV) and one of them mirrored; the panel's blue comes first
  const uint8_t way = turned ? 0xA8 : 0x68;
  const uint8_t across[4] = {0, 0, 0, 161};
  const uint8_t down[4] = {0, 0, 0, 131};
  const uint8_t black[CELL_WIDTH * CELL_HEIGHT * 2] = {};
  send(0x01);  // 10.1.2, reset
  delay(150);
  send(0x11);  // 10.1.12, out of sleep
  delay(120);
  send(0x3A, &colours, 1);      // 10.1.33
  send(0x36, &way, 1);          // 10.1.29
  send(inverted ? 0x21 : 0x20);  // 10.1.15 and 16
  send(0x2A, across, sizeof(across));
  send(0x2B, down, sizeof(down));
  send(0x2C);
  digitalWrite(PIN_SELECT, LOW);  // the window goes on being filled until the next command
  for (uint16_t sent = 0; sent < 162 * 132 * 2 / sizeof(black) + 1; sent++) {
    uint8_t bytes[sizeof(black)];
    memcpy(bytes, black, sizeof(bytes));
    port.transfer(bytes, sizeof(bytes), SPI_TRANSMITONLY);
  }
  digitalWrite(PIN_SELECT, HIGH);
  send(0x29);  // 10.1.19, show it
  for (auto& row : shown) {
    for (Cell& cell : row) cell = {' ', WHITE};
  }
  digitalWrite(PIN_LIGHT, LOW);
  is_on = true;
}

void off() {
  digitalWrite(PIN_LIGHT, HIGH);
  if (is_on) send(0x28);  // 10.1.18, dark
  is_on = false;
}

}  // namespace screen
