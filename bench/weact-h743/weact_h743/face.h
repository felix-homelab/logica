// What the display shows, drawn into memory: 160 by 80 dots of 16 bits. No Arduino in here, so that
// the same code draws a picture on a computer. screen.h sends what has changed.

#pragma once

#include <stdint.h>
#include <stdio.h>
#include <string.h>

#include "font.h"

namespace face {

constexpr int16_t WIDTH = 160;
constexpr int16_t HEIGHT = 80;

uint16_t dots[HEIGHT][WIDTH];

constexpr uint16_t rgb(uint32_t c) {
  return static_cast<uint16_t>((c >> 8 & 0xF800) | (c >> 5 & 0x07E0) | (c >> 3 & 0x001F));
}

constexpr uint16_t BLACK = rgb(0x000000);
constexpr uint16_t WHITE = rgb(0xFFFFFF);
constexpr uint16_t BAR = rgb(0x17305C);
constexpr uint16_t DIM = rgb(0x8A97AC);
constexpr uint16_t FAINT = rgb(0x263041);
constexpr uint16_t AMBER = rgb(0xFFB020);
constexpr uint16_t RED = rgb(0xFF4040);
constexpr uint16_t GREEN = rgb(0x3DDC84);
constexpr uint16_t SKY = rgb(0x55AAFF);

// One colour for each connector of four channels, as in the wiring drawings.
constexpr uint16_t GROUPS[8] = {rgb(0x4F83FF), rgb(0x2DD4BF), rgb(0x84CC16), rgb(0xB56CFF),
                                rgb(0xC98042), rgb(0xFF4F96), rgb(0xEAB308), rgb(0x9FB0C8)};

struct Pwm {
  bool present;
  bool high;
  double hz;
  double duty;
};

struct State {
  const char* title;
  const char* busy;  // in place of all else, while the main loop does not turn; or none
  uint8_t channels;
  const char* mind[2];  // two lines in place of the PWM inputs, or none
  bool running;
  const char* pattern;
  double step_hz;
  uint32_t late;
  bool line_in_use;
  uint32_t driven;
  uint32_t level_mv;  // 0: off
  uint8_t jtag;       // 0 let go, 1 in use, 2 in use and the data input proven
  Pwm pwm[4];
  uint32_t ms;
  int8_t verdict;    // of the last check: 1 passed, -1 failed, 0 none
  const char* note;  // when that was, or whatever the computer says about it
};

uint16_t mix(uint16_t under, uint16_t over, uint8_t shade) {
  const uint32_t rest = 15 - shade;
  const uint32_t r = ((over >> 11) * shade + (under >> 11) * rest + 7) / 15;
  const uint32_t g = ((over >> 5 & 63) * shade + (under >> 5 & 63) * rest + 7) / 15;
  const uint32_t b = ((over & 31) * shade + (under & 31) * rest + 7) / 15;
  return static_cast<uint16_t>(r << 11 | g << 5 | b);
}

void dot(int16_t x, int16_t y, uint16_t colour, uint8_t shade = 15) {
  if (x < 0 || y < 0 || x >= WIDTH || y >= HEIGHT || shade == 0) return;
  dots[y][x] = shade == 15 ? colour : mix(dots[y][x], colour, shade);
}

void box(int16_t x, int16_t y, int16_t width, int16_t height, uint16_t colour) {
  for (int16_t v = y; v < y + height; v++) {
    for (int16_t u = x; u < x + width; u++) dot(u, v, colour);
  }
}

// A box with soft corners of about two dots.
void pill(int16_t x, int16_t y, int16_t width, int16_t height, uint16_t colour) {
  constexpr uint8_t CORNER[2][2] = {{2, 10}, {10, 15}};
  for (int16_t v = 0; v < height; v++) {
    for (int16_t u = 0; u < width; u++) {
      const int16_t across = u < width - 1 - u ? u : width - 1 - u;
      const int16_t down = v < height - 1 - v ? v : height - 1 - v;
      dot(x + u, y + v, colour, across < 2 && down < 2 ? CORNER[down][across] : 15);
    }
  }
}

const font::Glyph& glyph(const font::Face& type, char letter) {
  if (letter < font::FIRST || letter > font::LAST) letter = '?';
  return type.glyphs[letter - font::FIRST];
}

int16_t width_of(const font::Face& type, const char* text) {
  int16_t width = 0;
  for (; *text; text++) width += glyph(type, *text).width;
  return width;
}

// Writes with the letters' top edge at y; gives the place after the last letter.
int16_t write(const font::Face& type, int16_t x, int16_t y, uint16_t colour, const char* text) {
  for (; *text; text++) {
    const font::Glyph& letter = glyph(type, *text);
    for (uint16_t i = 0; i < letter.width * type.height; i++) {
      const uint8_t two = type.shades[letter.at + i / 2];
      dot(x + i % letter.width, y + i / letter.width, colour, i % 2 ? two & 15 : two >> 4);
    }
    x += letter.width;
  }
  return x;
}

void write_right(const font::Face& type, int16_t end, int16_t y, uint16_t colour, const char* text) {
  write(type, end - width_of(type, text), y, colour, text);
}

// Three digits and the prefix that suits: 100 S/s, 1.5 kS/s, 250 kS/s, 12 MS/s.
void scaled(char* text, size_t size, double value, const char* unit) {
  const char* prefix = "";
  if (value >= 999.5e3) {
    value /= 1e6;
    prefix = "M";
  } else if (value >= 999.5) {
    value /= 1e3;
    prefix = "k";
  }
  const uint32_t parts = value >= 99.95 ? 1 : value >= 9.995 ? 10 : 100;
  uint32_t whole = static_cast<uint32_t>(value * parts + 0.5);
  uint32_t part = whole % parts;
  whole /= parts;
  uint8_t digits = parts == 100 ? 2 : parts == 10 ? 1 : 0;
  while (digits > 0 && part % 10 == 0) {
    part /= 10;
    digits--;
  }
  if (digits == 0) {
    snprintf(text, size, "%lu %s%s", static_cast<unsigned long>(whole), prefix, unit);
  } else {
    snprintf(text, size, "%lu.%0*lu %s%s", static_cast<unsigned long>(whole), digits,
             static_cast<unsigned long>(part), prefix, unit);
  }
}

void volts(char* text, size_t size, uint32_t mv) {
  snprintf(text, size, "%lu.%02lu V", static_cast<unsigned long>(mv / 1000),
           static_cast<unsigned long>(mv % 1000 / 10));
}

// A square wave that moves while a pattern runs.
void wave(int16_t x, int16_t y, uint32_t ms, uint16_t colour) {
  constexpr uint16_t SHAPE = 0b1110010011010110;  // 16 steps of 5 dots
  const uint32_t moved = ms / 33;
  for (int16_t u = 0; u < 44; u++) {
    const uint32_t at = u + moved;
    const bool now = SHAPE >> (at / 5 % 16) & 1;
    const bool before = SHAPE >> ((at + 79) / 5 % 16) & 1;
    const int16_t ends = u < 43 - u ? u : 43 - u;
    const uint8_t shade = ends >= 7 ? 15 : static_cast<uint8_t>(ends * 2 + 1);  // fades at both ends
    if (now != before) {
      for (int16_t v = 0; v <= 9; v++) dot(x + u, y + v, colour, shade);
    } else {
      dot(x + u, now ? y : y + 9, colour, shade);
    }
  }
}

void draw(const State& s) {
  char text[32];
  memset(dots, 0, sizeof(dots));

  // the analyser
  const bool careful = s.mind[0] != nullptr;
  box(0, 0, WIDTH, 14, careful ? AMBER : BAR);
  write(font::SMALL, 4, 2, careful ? BLACK : WHITE, s.title);
  if (s.running && s.level_mv) {  // the pattern has the place where they are shown otherwise
    volts(text, sizeof(text), s.level_mv);
  } else if (s.running && s.jtag) {
    snprintf(text, sizeof(text), "JTAG");
  } else {
    snprintf(text, sizeof(text), "%u ch", s.channels);
  }
  write_right(font::SMALL, WIDTH - 4, 2, careful ? BLACK : SKY, text);
  if (s.busy) {
    write(font::LARGE, 3, 28, AMBER, s.busy);
    return;
  }

  // the pattern and its rate
  if (s.line_in_use) {
    write(font::SMALL, 4, 17, RED, "A line is in use");
    write(font::SMALL, 4, 28, DIM, "Send HELD to see which");
  } else if (s.running) {
    scaled(text, sizeof(text), s.step_hz, "S/s");
    write(font::LARGE, 3, 16, WHITE, text);
    if (s.late) {
      snprintf(text, sizeof(text), "%lu late", static_cast<unsigned long>(s.late));
      write_right(font::SMALL, WIDTH - 4, 16, RED, text);
    } else {
      write_right(font::SMALL, WIDTH - 4, 16, GREEN, s.pattern);
    }
    wave(WIDTH - 48, 28, s.ms, s.late ? RED : GREEN);
  } else {
    const bool verdict = !s.driven && s.verdict != 0;
    write(font::LARGE, 3, 16, verdict ? (s.verdict > 0 ? GREEN : RED) : s.driven ? WHITE : DIM,
          verdict ? (s.verdict > 0 ? "Passed" : "Failed") : s.driven ? "Levels" : "Idle");
    if (verdict && !s.level_mv) write_right(font::SMALL, WIDTH - 4, 16, DIM, s.note);
    if (s.level_mv) {
      volts(text, sizeof(text), s.level_mv);
      write_right(font::SMALL, WIDTH - 4, 16, AMBER, text);
    }
    if (s.jtag) write_right(font::SMALL, WIDTH - 4, 27, s.jtag == 2 ? GREEN : SKY, "JTAG");
  }

  // the channels, a block for each, in fours
  const int16_t size = s.channels > 16 ? 4 : 8;
  int16_t x = 5;
  for (uint8_t n = 0; n < s.channels; n++) {
    if (n > 0 && n % 4 == 0) x += s.channels > 16 ? 3 : 7;
    const bool on = s.driven >> n & 1;
    box(x, 42, size - 1, 6, on ? GROUPS[n / 4] : FAINT);
    x += size;
  }

  if (careful) {
    pill(3, 52, WIDTH - 6, 26, rgb(0x3A2800));
    write(font::SMALL, 9, 54, AMBER, s.mind[0]);
    write(font::SMALL, 9, 65, WHITE, s.mind[1]);
    return;
  }
  // the PWM inputs
  for (uint8_t n = 0; n < 4; n++) {
    const int16_t left = n % 2 ? 81 : 0;
    const int16_t top = n < 2 ? 53 : 66;
    const Pwm& in = s.pwm[n];
    snprintf(text, sizeof(text), "P%u", n);
    write(font::SMALL, left + 4, top, in.present ? AMBER : DIM, text);
    if (in.present) {
      scaled(text, sizeof(text), in.hz, "Hz");
      write(font::SMALL, left + 20, top, WHITE, text);
      // the duty as a bar under the number
      box(left + 21, top + 11, 54, 1, FAINT);
      box(left + 21, top + 11, static_cast<int16_t>(in.duty * 0.54 + 0.5), 1, AMBER);
    } else {
      write(font::SMALL, left + 20, top, DIM, in.high ? "high" : "low");
    }
  }
}

}  // namespace face
