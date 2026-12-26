// The pattern on the analyser's inputs: the levels of all 32 at step k, from a start value.
// Bit n is INn. The checker computes the same on the computer
// (devices/fnirsi-dla/driver/examples/dla_accept/pattern.rs), whose tests compile this file and
// compare the two; change both together. Plain C++, no Arduino headers, for that reason.

#pragma once

#include <stdint.h>

namespace pattern {

constexpr uint32_t PREAMBLE_SECONDS = 1;  // busy on every input first, whatever the kind
constexpr uint32_t SLOW_STEPS = 64;
constexpr uint32_t BURST_FRAME = 65536;
constexpr uint32_t BURST_BUSY = 1024;
constexpr uint32_t RARE_SECONDS = 5;
constexpr uint32_t PULSE_STEPS = 4;
constexpr uint32_t LOOP_STEPS = 1024;

enum class Kind : uint8_t { Busy, Slow, Burst, One, Rare, Loop, Play };

struct Pattern {
  Kind kind;
  uint32_t step_hz;
  uint32_t seed;
  uint8_t one;  // the input of Kind::One
};

// MurmurHash3's finaliser (public domain).
inline uint32_t mix(uint32_t x) {
  x ^= x >> 16;
  x *= 0x85ebca6bUL;
  x ^= x >> 13;
  x *= 0xc2b2ae35UL;
  return x ^ (x >> 16);
}

inline uint32_t random_word(const Pattern& p, uint64_t k) {
  return mix(mix(static_cast<uint32_t>(k) ^ p.seed) + static_cast<uint32_t>(k >> 32));
}

inline uint32_t word(const Pattern& p, uint64_t k) {
  // the loop is the same from its first step on, so step 0 comes again with every round
  if (p.kind == Kind::Loop) k %= LOOP_STEPS;
  if (p.kind == Kind::Play) return 0;  // its steps come from the computer, not from here
  if (k == 0) return 0xFFFFFFFFUL;
  const uint64_t preamble = static_cast<uint64_t>(PREAMBLE_SECONDS) * p.step_hz;
  if (k < preamble) return random_word(p, k);
  switch (p.kind) {
    case Kind::Busy:
    case Kind::Loop:
    case Kind::Play:
      return random_word(p, k);
    case Kind::Slow:
      return random_word(p, k - k % SLOW_STEPS);
    case Kind::Burst: {
      const uint64_t at = k % BURST_FRAME;
      return random_word(p, k - at + (at < BURST_BUSY ? at : BURST_BUSY - 1));
    }
    case Kind::One:
      return random_word(p, k) & (1UL << p.one);
    case Kind::Rare: {
      const uint64_t every = static_cast<uint64_t>(RARE_SECONDS) * p.step_hz;
      const uint64_t at = (k - preamble) % every;
      if (at < every / 2 || at - every / 2 >= 32 * PULSE_STEPS) return 0;
      return 1UL << ((at - every / 2) / PULSE_STEPS);
    }
  }
  return 0;
}

}  // namespace pattern
