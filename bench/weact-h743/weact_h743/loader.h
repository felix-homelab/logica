// Into the chip's own USB loader without the buttons, so that a new program can be loaded from the
// computer alone.
//
// The loader wants a chip as it is after a reset. So the command leaves a mark in a register that
// a reset keeps, and resets the chip; the check below runs before anything else of the program,
// clears the mark and jumps.
//
// A program that hangs is caught as well: the chip's watchdog resets it after about 16 s, and the
// check takes that reset as a wish for the loader. So the buttons (hold B0, press NR) are needed only
// for a program without this file.
#pragma once

#include "Arduino.h"
#include "backup.h"

namespace loader {

// Where the loader begins in the STM32H743 (ST, AN2606, "STM32H74xxx/75xxx devices").
constexpr uint32_t START = 0x1FF09800UL;
constexpr uint32_t MARK = 0x4C4F4144UL;

[[noreturn]] inline void restart_into() {
  enableBackupDomain();
  setBackupRegister(LL_RTC_BKP_DR0, MARK);
  __DSB();
  NVIC_SystemReset();
}

// To be called at least every few seconds while all is well.
inline void alive() { IWDG1->KR = 0xAAAA; }

inline void start_watch() {
  IWDG1->KR = 0xCCCC;  // on; only a reset ends it
  IWDG1->KR = 0x5555;  // lets the two registers below be written
  IWDG1->PR = 6;       // the 32 kHz clock over 256
  IWDG1->RLR = 2000;   // 16 s
  while (IWDG1->SR != 0) {
  }
  alive();
}

inline void jump_if_marked() {
  const bool hung = (RCC->RSR & RCC_RSR_IWDG1RSTF) != 0;
  RCC->RSR |= RCC_RSR_RMVF;  // forgets why the chip was reset
  if (!hung && RTC->BKP0R != MARK) {
    start_watch();
    return;
  }
  PWR->CR1 |= PWR_CR1_DBP;
  while ((PWR->CR1 & PWR_CR1_DBP) == 0) {
  }
  RTC->BKP0R = 0;  // once only: the next reset starts the program again
  __DSB();
  const uint32_t* const vectors = reinterpret_cast<const uint32_t*>(START);
  const uint32_t stack = vectors[0];
  void (*const enter)() = reinterpret_cast<void (*)()>(vectors[1]);
  SCB->VTOR = START;
  __set_MSP(stack);
  __DSB();
  __ISB();
  enter();
  while (true) {
  }
}

// Runs before the constructors, and so before the core sets the clocks.
__attribute__((section(".preinit_array"), used)) void (*const check_at_start)() = jump_if_marked;

}  // namespace loader
