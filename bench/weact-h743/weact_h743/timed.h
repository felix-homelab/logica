// The PLAY TIMED command's words, limits and data: steps that each have their own length. Plain C++, so that
// check_plain.cpp tests it on the computer.
//
// A step is 8 bytes from the computer, the low byte first: 4 with the levels, bit n for INn, as PLAY LOAD takes
// them, and 4 with its length. The length is in the timer's ticks (240 a microsecond) in the low 24 bits. The
// upper 8 bits are for later and must be 0.
//
// A fault in a protocol needs nothing of its own here: the computer works out the signal with the fault in it, a
// wrong bit, a short one, a missing acknowledge, a pulse of 100 ns. The spare bits are for what only the board can
// do, such as a step that counts in every tenth round only.
#pragma once

#include <stdint.h>

#include "play.h"

namespace timed {

constexpr uint32_t STEP_BYTES = 8;
constexpr uint32_t MIN_TICKS = 20;         // 83 ns: the DMA then still writes three ports and the next length
constexpr uint32_t MAX_TICKS = 0xFFFFFF;   // 69.9 ms; longer ones are several steps with the same levels
constexpr uint32_t PERIOD_TICKS = 65536;   // the timer has 16 bits, so a longer step is sent as several parts
constexpr uint32_t MIN_PARTS = 16;         // with fewer the count of missed ones could not tell them apart

enum class Ask : uint8_t { Load, Play, Wrong };

struct Command {
  Ask ask;
  uint32_t steps;
  bool loop;
};

// What follows PLAY TIMED on the line.
inline Command parse(const char* rest) {
  const play::Word first = play::next_word(rest);
  const play::Word second = play::next_word(rest);
  const bool more = play::next_word(rest).length > 0;
  if (first.length == 0) return {Ask::Play, 0, false};
  if (play::is(first, "LOOP") && second.length == 0) return {Ask::Play, 0, true};
  const uint32_t steps = play::is(first, "LOAD") && !more ? play::number(second) : 0;
  return {steps == 0 ? Ask::Wrong : Ask::Load, steps, false};
}

// The places in memory for each port's parts, when `ports` of the three have driven inputs: 4 bytes a part and
// port, and 2 for its length.
inline uint32_t stride(uint32_t ports) { return play::WORDS * 4 / (4 * ports + 2); }

// The most parts that can be loaded; the last places are spare, as for PLAY LOAD.
inline uint32_t most_parts(uint32_t ports) { return stride(ports) - play::SPARE; }

inline bool right_length(uint32_t length) { return length >= MIN_TICKS && length <= MAX_TICKS; }

// How many parts a step of that many ticks is sent in, and the ticks of part `i`: all about the same, so that
// none is too short.
inline uint32_t parts_of(uint32_t ticks) { return (ticks + PERIOD_TICKS - 1) / PERIOD_TICKS; }
inline uint32_t part_ticks(uint32_t ticks, uint32_t i) {
  const uint32_t parts = parts_of(ticks);
  return ticks / parts + (i < ticks % parts ? 1 : 0);
}

}  // namespace timed
