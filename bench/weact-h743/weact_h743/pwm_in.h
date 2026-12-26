// Measures the analyser's four PWM outputs. The pins only listen.
//
// Each has a timer of its own in "PWM input" mode (ST's RM0433): a rising edge stores the count
// and starts it anew, the falling edge stores it too, so the timer always holds the last period
// and its high time. That takes no interrupt and no DMA, so nothing here can touch the pattern;
// the program only reads the registers. A signal above 500 kHz has too few counts a period for
// that, so its rising edges are counted for a while instead (at most 20 ms for one input, once a
// second).

#pragma once

namespace pwm_in {

constexpr uint8_t COUNT = 4;

struct Input {
  TIM_TypeDef* timer;
  uint8_t channel;  // the timer's input the pin is on, 1 or 2
  uint32_t pin;
  GPIO_TypeDef* port;
  uint16_t mask;
  uint8_t function;  // the pin's alternate function
};

const Input INPUTS[COUNT] = {
    {TIM8, 1, PC6, GPIOC, GPIO_PIN_6, GPIO_AF3_TIM8},    // P0
    {TIM3, 2, PC7, GPIOC, GPIO_PIN_7, GPIO_AF2_TIM3},    // P1
    {TIM4, 2, PB7, GPIOB, GPIO_PIN_7, GPIO_AF2_TIM4},    // P2
    {TIM2, 1, PA15, GPIOA, GPIO_PIN_15, GPIO_AF1_TIM2},  // P3
};

// The counter has 16 bits. These divide its clock so that it holds periods up to 0.27 ms, 4.4 ms,
// 70 ms and 1.1 s; each range is watched for a little more than two of its longest periods.
constexpr uint16_t DIVIDERS[] = {1, 16, 256, 4096};
constexpr uint16_t WATCH_MS[] = {1, 10, 150, 2300};
constexpr uint8_t RANGES = sizeof(DIVIDERS) / sizeof(DIVIDERS[0]);

struct Reading {
  bool present;
  bool high;  // the level while no signal is there
  double hz;
  double duty;  // 0 to 100
};

struct State {
  uint8_t range;
  bool settled;  // the first watch is over; what is captured from here on counts
  uint32_t due_ms;
};

Reading readings[COUNT];
State states[COUNT];
double clock_hz = 0;

void watch(uint8_t n, uint8_t range) {
  TIM_TypeDef* timer = INPUTS[n].timer;
  const bool first = INPUTS[n].channel == 1;
  timer->CR1 = 0;
  timer->CCER = 0;
  timer->SMCR = 0;
  // both captures from this pin: the rising edge on its own channel, the falling on the other
  timer->CCMR1 = first ? (TIM_CCMR1_CC1S_0 | TIM_CCMR1_CC2S_1)
                       : (TIM_CCMR1_CC2S_0 | TIM_CCMR1_CC1S_1);
  timer->CCER = TIM_CCER_CC1E | TIM_CCER_CC2E | (first ? TIM_CCER_CC2P : TIM_CCER_CC1P);
  timer->PSC = DIVIDERS[range] - 1;
  timer->ARR = 0xFFFF;
  timer->CR1 = TIM_CR1_URS;  // only an overflow counts as an update, not a restart by the signal
  timer->EGR = TIM_EGR_UG;   // takes the divider
  // trigger TI1FP1 (5) or TI2FP2 (6), and start anew at it (4)
  timer->SMCR = (first ? 5UL : 6UL) << TIM_SMCR_TS_Pos | 4UL << TIM_SMCR_SMS_Pos;
  timer->SR = 0;
  timer->CR1 = TIM_CR1_URS | TIM_CR1_CEN;
  states[n] = {range, false, millis() + WATCH_MS[range]};
}

void set_up() {
  __HAL_RCC_TIM2_CLK_ENABLE();
  __HAL_RCC_TIM3_CLK_ENABLE();
  __HAL_RCC_TIM4_CLK_ENABLE();
  __HAL_RCC_TIM8_CLK_ENABLE();
  // both buses are set alike on this board: their timers run at twice the bus clock
  clock_hz = 2.0 * HAL_RCC_GetPCLK1Freq();
  for (uint8_t n = 0; n < COUNT; n++) {
    pinMode(INPUTS[n].pin, INPUT_PULLDOWN);  // switches the port on as well
    watch(n, 0);  // the timer listens before the pin is given to it, so it never drives it
    GPIO_InitTypeDef pin = {};
    pin.Pin = INPUTS[n].mask;
    pin.Mode = GPIO_MODE_AF_PP;
    pin.Pull = GPIO_PULLDOWN;
    pin.Speed = GPIO_SPEED_FREQ_LOW;
    pin.Alternate = INPUTS[n].function;
    HAL_GPIO_Init(INPUTS[n].port, &pin);
  }
  CoreDebug->DEMCR |= CoreDebug_DEMCR_TRCENA_Msk;
  DWT->LAR = 0xC5ACCE55;  // unlocks the cycle counter on this processor
  DWT->CTRL |= DWT_CTRL_CYCCNTENA_Msk;
}

// Counts the rising edges for about 40,000 of them, at most 20 ms: the counter must not come round.
double count_hz(uint8_t n, double about_hz) {
  TIM_TypeDef* timer = INPUTS[n].timer;
  const double seconds = min(40000.0 / about_hz, 0.02);
  timer->CR1 = 0;
  timer->SMCR = (INPUTS[n].channel == 1 ? 5UL : 6UL) << TIM_SMCR_TS_Pos | 7UL << TIM_SMCR_SMS_Pos;
  timer->PSC = 0;
  timer->EGR = TIM_EGR_UG;
  timer->CR1 = TIM_CR1_CEN;
  // the counter and the processor's clock are read together, whatever interrupts do in between
  noInterrupts();
  const uint16_t from = timer->CNT;
  const uint32_t began = DWT->CYCCNT;
  interrupts();
  delayMicroseconds(static_cast<uint32_t>(seconds * 1e6));
  noInterrupts();
  const uint16_t to = timer->CNT;
  const uint32_t ended = DWT->CYCCNT;
  interrupts();
  return static_cast<uint16_t>(to - from) * static_cast<double>(SystemCoreClock) / (ended - began);
}

// Goes on with the measurement of one input when its watch is over.
void step(uint8_t n) {
  State& state = states[n];
  if (static_cast<int32_t>(millis() - state.due_ms) < 0) return;
  TIM_TypeDef* timer = INPUTS[n].timer;
  if (!state.settled) {
    timer->SR = 0;
    state.settled = true;
    state.due_ms = millis() + WATCH_MS[state.range];
    return;
  }
  const bool first = INPUTS[n].channel == 1;
  const uint32_t flags = timer->SR;
  const bool captured = flags & (first ? TIM_SR_CC1IF : TIM_SR_CC2IF);
  Reading& reading = readings[n];
  if (!captured || (flags & TIM_SR_UIF)) {
    if (state.range + 1 < RANGES) {
      watch(n, state.range + 1);
      return;
    }
    reading = {false, digitalRead(INPUTS[n].pin) == HIGH, 0, 0};
    watch(n, 0);
    return;
  }
  // the counts start at 0, so a period of N counts leaves N - 1 behind
  double period = 0;
  double high = 0;
  constexpr uint8_t READS = 32;
  for (uint8_t i = 0; i < READS; i++) {
    period += (first ? timer->CCR1 : timer->CCR2) + 1;
    high += (first ? timer->CCR2 : timer->CCR1) + 1;
    if (state.range == 0) delayMicroseconds(3);
  }
  const double counts = period / READS;
  double hz = clock_hz / DIVIDERS[state.range] / counts;
  if (hz > 500000) hz = count_hz(n, hz);
  reading = {true, false, hz, min(100.0 * high / period, 100.0)};
  watch(n, 0);
  states[n].due_ms += 1000;  // the next round, a second on
}

void step() {
  for (uint8_t n = 0; n < COUNT; n++) step(n);
}

// One input as text, for the reply and the display.
void write(uint8_t n, char* text, size_t size) {
  const Reading& reading = readings[n];
  if (!reading.present) {
    snprintf(text, size, "P%u none, %s", n, reading.high ? "high" : "low");
    return;
  }
  // no %f: the core's printf leaves it out unless it is asked for
  const bool mega = reading.hz >= 1e6;
  const double shown = mega ? reading.hz / 1e6 : reading.hz;
  const uint32_t scaled = static_cast<uint32_t>(shown * 1000 + 0.5);
  const uint32_t duty = static_cast<uint32_t>(reading.duty * 10 + 0.5);
  snprintf(text, size, "P%u %lu.%03lu %s %lu.%lu%%", n, static_cast<unsigned long>(scaled / 1000),
           static_cast<unsigned long>(scaled % 1000), mega ? "MHz" : "Hz",
           static_cast<unsigned long>(duty / 10), static_cast<unsigned long>(duty % 10));
}

}  // namespace pwm_in
