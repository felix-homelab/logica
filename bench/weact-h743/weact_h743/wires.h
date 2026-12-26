// What the WIRES command makes of its measurement. Plain C++, so that check_plain.cpp tests it on
// the computer.
//
// A line is pulled low and let go. The DLA-32 Plus pulls its inputs up a little, so a line that ends there
// rises within 23 to 31 us; a pin with nothing on it stays low for over 1,000 us (2026-12-26).
#pragma once

#include <stdint.h>

namespace wires {

constexpr uint8_t LINES = 32;
constexpr uint32_t LONGEST_NS = 1000000;  // as long as a line is watched
constexpr uint32_t CONNECTED_NS = 100000;
constexpr uint32_t OPEN_NS = 500000;

struct Found {
  uint32_t connected;
  uint32_t open;
  uint32_t unsure;
};

// `rise_ns` says how long each line of `measured` took. `board` are the lines that a part of the board pulls
// up or down, which hides what the wire does. `limits_known` is false for an analyser whose inputs were
// never measured: a line that stays low may then still end at an input.
inline Found judge(const uint32_t rise_ns[LINES], uint32_t measured, uint32_t board, bool limits_known) {
  Found found = {0, 0, 0};
  for (uint8_t n = 0; n < LINES; n++) {
    const uint32_t bit = 1UL << n;
    if (!(measured & bit)) continue;
    if (!(board & bit) && rise_ns[n] <= CONNECTED_NS) {
      found.connected |= bit;
    } else if (!(board & bit) && rise_ns[n] >= OPEN_NS && limits_known) {
      found.open |= bit;
    } else {
      found.unsure |= bit;
    }
  }
  return found;
}

}  // namespace wires
