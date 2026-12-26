// The PLAY command's words and limits. Plain C++, so that a test on the computer compiles it and puts
// to it what the computer sends (devices/fnirsi-dla/driver/examples/dla_play/tests.rs).
#pragma once

#include <stdint.h>
#include <string.h>

namespace play {

constexpr uint32_t WORDS = 64 * 1024;  // of the memory the steps are in, one a step and driven port
constexpr uint32_t SPARE = 64;         // of each port's behind its steps (weact_h743.ino says why)
constexpr uint32_t DMA_MOST = 65532;   // the DMA counts to 65,535 and reads four at a time
constexpr uint32_t MIN_HZ = 10000;     // also of the pattern loop; the .ino says why it ends there
constexpr uint32_t MAX_HZ = 30000000;

enum class Ask : uint8_t { Stop, Status, Load, Play, WrongSteps, WrongPlay };

struct Command {
  Ask ask;
  uint32_t number;  // the steps to load, or the steps a second
  bool loop;
};

// The most steps that fit when `ports` of the three ports have driven inputs.
inline uint32_t most_steps(uint32_t ports) {
  const uint32_t each = WORDS / ports / 4 * 4;
  return (each < DMA_MOST ? each : DMA_MOST) - SPARE;
}

struct Word {
  const char* text;
  size_t length;
};

// Takes the next word off `rest`, which is not changed itself.
inline Word next_word(const char*& rest) {
  rest += strspn(rest, " \t");
  const Word word = {rest, strcspn(rest, " \t")};
  rest += word.length;
  return word;
}

inline bool is(const Word& word, const char* text) {
  return word.length == strlen(text) && strncmp(word.text, text, word.length) == 0;
}

// A whole number of at most nine digits; 0 for anything else, which no use here takes.
inline uint32_t number(const Word& word) {
  if (word.length == 0 || word.length > 9) return 0;
  uint32_t value = 0;
  for (size_t i = 0; i < word.length; i++) {
    if (word.text[i] < '0' || word.text[i] > '9') return 0;
    value = value * 10 + static_cast<uint32_t>(word.text[i] - '0');
  }
  return value;
}

// What follows PLAY on the line; null when nothing does. `clock` is the timer's, in Hz.
inline Command parse(const char* rest, uint32_t clock) {
  if (rest == nullptr) rest = "";
  const Word first = next_word(rest);
  const Word second = next_word(rest);
  const bool more = next_word(rest).length > 0;
  if (is(first, "STOP") && second.length == 0) return {Ask::Stop, 0, false};
  if (is(first, "STATUS") && second.length == 0) return {Ask::Status, 0, false};
  if (is(first, "LOAD")) {
    const uint32_t steps = number(second);
    return {steps == 0 || steps % 4 != 0 || more ? Ask::WrongSteps : Ask::Load, steps, false};
  }
  const uint32_t hz = number(first);
  const bool loop = is(second, "LOOP");
  const bool right =
      hz >= MIN_HZ && hz <= MAX_HZ && clock % hz == 0 && (loop || second.length == 0) && !more;
  return {right ? Ask::Play : Ask::WrongPlay, hz, loop};
}

}  // namespace play
