// Tests of the sketch's plain C++ on the computer, no board needed:
//   c++ -std=c++17 -Wall -Wextra bench/weact-h743/check_plain.cpp -o /tmp/check_plain && /tmp/check_plain
#include <stdio.h>

#include "weact_h743/timed.h"
#include "weact_h743/wires.h"

static int failed = 0;

static void same(const char* what, unsigned long got, unsigned long wanted) {
  if (got == wanted) return;
  printf("%s: %lx, not %lx\n", what, got, wanted);
  failed++;
}

static void wires_are_judged() {
  uint32_t ns[wires::LINES];
  for (uint32_t& one : ns) one = 25000;
  ns[2] = 1900;     // a resistor on the board pulls it up
  ns[5] = 1000000;  // stayed low
  ns[7] = 200000;   // in between
  ns[9] = wires::CONNECTED_NS;
  ns[10] = wires::OPEN_NS;
  wires::Found found = wires::judge(ns, 0xFFFFFFFFUL, 1UL << 2, true);
  same("connected", found.connected, 0xFFFFFB5BUL);
  same("open", found.open, 0x420);
  same("unsure", found.unsure, 0x84);
  // an analyser whose inputs were never measured: no line is called open
  found = wires::judge(ns, 0x0000FFFFUL, 0, false);
  same("connected of 16", found.connected, 0xFB5F);
  same("open without limits", found.open, 0);
  same("unsure without limits", found.unsure, 0x4A0);
  // lines left out are in none of the three
  found = wires::judge(ns, 1, 0, true);
  same("one line", found.connected | found.open | found.unsure, 1);
}

static void timed_steps_are_read() {
  struct {
    const char* line;
    timed::Ask ask;
    uint32_t steps;
    bool loop;
  } const lines[] = {
      {"", timed::Ask::Play, 0, false},           {" LOOP", timed::Ask::Play, 0, true},
      {" LOAD 100", timed::Ask::Load, 100, false}, {" LOAD", timed::Ask::Wrong, 0, false},
      {" LOAD 0", timed::Ask::Wrong, 0, false},    {" LOAD 5 5", timed::Ask::Wrong, 0, false},
      {" LOOP 5", timed::Ask::Wrong, 0, false},    {" 1000000", timed::Ask::Wrong, 0, false},
  };
  for (const auto& one : lines) {
    const timed::Command got = timed::parse(one.line);
    if (got.ask == one.ask && got.steps == one.steps && got.loop == one.loop) continue;
    printf("PLAY TIMED%s was read wrong\n", one.line);
    failed++;
  }
}

static void timed_steps_keep_their_length() {
  const uint32_t lengths[] = {20, 21, 65535, 65536, 65537, 131072, 131073, 1000000, timed::MAX_TICKS};
  for (const uint32_t ticks : lengths) {
    uint32_t sum = 0;
    for (uint32_t i = 0; i < timed::parts_of(ticks); i++) {
      const uint32_t part = timed::part_ticks(ticks, i);
      if (part < timed::MIN_TICKS || part > timed::PERIOD_TICKS) same("a part of a step", part, 0);
      sum += part;
    }
    same("a step's parts together", sum, ticks);
  }
  same("too short", timed::right_length(19), false);
  same("the shortest", timed::right_length(20), true);
  same("the longest", timed::right_length(timed::MAX_TICKS), true);
  same("a bit that is for later", timed::right_length(0x01000100), false);
  for (uint32_t ports = 1; ports <= 3; ports++) {
    const uint32_t bytes = timed::stride(ports) * (4 * ports + 2);
    same("fits the memory", bytes <= play::WORDS * 4, true);
    same("the DMA can count it", timed::stride(ports) <= play::DMA_MOST, true);
  }
}

int main() {
  timed_steps_are_read();
  timed_steps_keep_their_length();
  wires_are_judged();
  printf(failed ? "FAILED\n" : "passed\n");
  return failed != 0;
}
