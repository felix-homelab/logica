// Tests of the sketch's plain C++ on the computer, no board needed:
//   c++ -std=c++17 -Wall -Wextra bench/weact-h743/check_plain.cpp -o /tmp/check_plain && /tmp/check_plain
#include <stdio.h>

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

int main() {
  wires_are_judged();
  printf(failed ? "FAILED\n" : "passed\n");
  return failed != 0;
}
