// DLA-32 Plus bench: the NUCLEO-H723ZG program. Wiring and rules: ../../nucleo.md.
//
// Built with the STM32 Arduino core ("STM32 MCU based boards"), board "Nucleo-144",
// part number "Nucleo H723ZG". The host speaks one command per line over the ST-LINK's
// serial port (921600 baud) and gets one reply line back (`OK ...` or `ERR ...`), as with
// the Arduino generator (../../arduino/dla_signal_gen).
//
//   PING            -> OK PONG <ms>
//   ID              -> OK DLA-BENCH 1 NUCLEO-H723ZG
//   JTAG RESET      -> OK                 drives TCK and TMS, resets the port
//   JTAG ID         -> OK ID <hex> ...    reads the FPGA's ID; needs TCK, TMS and TDO only
//   JTAG TDI        -> OK TDI ...         proves the data input: a pattern sent in behind the
//                                         ID comes out again. Drives the TDI wire from here on
//   JTAG WIRE       -> OK WIRE ...        what holds the TDI wire while nobody drives it
//   JTAG IRLEN      -> OK IRLEN <bits>    length of the instruction register; needs JTAG TDI
//   JTAG SAMPLE     -> OK SAMPLE <bits>   the state of every FPGA pin: 494 characters 0 or 1,
//                                         cell 0 first. Changes nothing in the FPGA
//   JTAG FIND <n>   -> OK FIND <n> ...    toggles INn and names the cells that follow it
//   JTAG STATE      -> OK STATE <bits>    the ten state bits the FPGA shows when an instruction
//                                         is loaded. Loads the ID instruction; changes nothing
//   JTAG LOAD <bytes> [SLOW] -> OK LOAD READY <block>, then the design in blocks (see
//                        below), then OK LOAD ...   REPLACES THE DESIGN IN THE FPGA until its
//                                         next power-up. SLOW shifts at the 100 kHz of the
//                                         other commands, for wiring the fast clock is too
//                                         much for
//   JTAG OFF        -> OK                 lets go of every JTAG pin
//   OUT <hex32>     -> OK                 which inputs the Nucleo drives; bit n = INn
//   SET <n> <0|1>   -> OK                 one driven input
//   SETM <hex32>    -> OK                 all driven inputs at once; bit n = INn
//   ALL0            -> OK                 all driven inputs low
//   HELD            -> OK HELD low <hex32> high <hex32>   undriven inputs that something
//                                         else holds low or high; run it before OUT
//   STATUS          -> OK <driven hex32> <levels hex32> <jtag state>
//   DAC <mV>        -> OK DAC <mV> ...    a steady level on PA4, 200 to 3100 mV, for IN16 and
//                                         IN24 (threshold.md). Refused while OUT names either
//                                         of them; OUT refuses them while the level is on
//   DAC OFF         -> OK                 lets go of PA4
//   PAT <kind> <steps/s> <seed>  -> OK PAT ...   drives the pattern of pattern.h on the
//                                         inputs OUT named, one step after another until
//                                         stopped. Kinds: busy, slow, burst, one<n>, rare.
//                                         Steps: 10 to 500000 a second
//   PAT STOP        -> OK                 stops it; the driven inputs go low
//   PAT STATUS      -> OK PAT <steps> <late refills>
//   STOP            -> OK                 lets go of everything, as after a reset
// OUT, SET, SETM, ALL0, STOP and JTAG FIND end a running pattern.
//
// What is safe by construction:
// - After a reset every pin wired to the analyser is an input. Nothing is driven until a
//   command asks for it, and OUT names the inputs one by one, so IN0-IN3 and IN16 stay free
//   for their other source (nucleo.md, "One driver per line").
// - The JTAG code only reads, with one exception, JTAG LOAD (below). The ID and the TDI test use the instruction a reset selects
//   (the ID register, which only shifts); IRLEN leaves all ones in the instruction register,
//   which is BYPASS on every JTAG device; SAMPLE and FIND load one instruction, SAMPLE, which
//   reads the pins and drives nothing. There is no command that takes an instruction from
//   the host, on purpose: EXTEST drives the FPGA's pins against the memory and the MCU.
// - EXTEST's code differs from SAMPLE's in one bit. So SAMPLE is sent only right after the
//   TDI test has passed again, and the data shifted in behind it is all ones, which is
//   "output off" for every pin in the boundary register: should the instruction ever arrive
//   as EXTEST, the pins are let go, not driven, until the reset that follows.
//
// JTAG LOAD is the one command that changes the FPGA. It resets it, which stops FNIRSI's
// design, and shifts a design of ours into its configuration memory. That memory is
// volatile: the analyser's own start-up puts FNIRSI's design back at the next power-up. It
// sends four fixed instructions (JRST, CFGI, JWAKEUP, IDCODE) and still none from the host.
// It refuses unless the TDI test passes and the ID is the PGL22G's. The host sends the
// configuration data (the suite's .bin file) in blocks of at most LOAD_BLOCK bytes, each
// followed by its CRC-32 (four bytes, least significant first), and waits for `OK BLOCK
// <bytes so far>` before the next. A wrong CRC or three seconds of silence ends the load;
// the FPGA is then left without a design (all pins let go) until it is loaded again or
// powered up again. What the loaded design does to the board is the design's business:
// nucleo.md, "Loading a design".
//
// Not here yet: the PWM measurement, the console, and the generator's protocols.

#include "Arduino.h"
#include <stdarg.h>
#include <stdlib.h>
#include <string.h>

#include "pattern.h"

namespace {

// ---- pins (nucleo.md) ------------------------------------------------------------------

constexpr uint32_t PIN_TCK = PC8;   // CN8 pin 2
constexpr uint32_t PIN_TMS = PC9;   // CN8 pin 4
constexpr uint32_t PIN_TDI = PC10;  // CN8 pin 6, the unlabelled pin of P1
constexpr uint32_t PIN_TDO = PC11;  // CN8 pin 8

constexpr uint32_t PIN_DAC = PA4;   // CN7 pin 17, channel 1 of the DAC
// The inputs that level is wired to instead of their own pins (threshold.md).
constexpr uint32_t DAC_INPUTS = (1UL << 16) | (1UL << 24);

constexpr uint8_t INPUT_COUNT = 32;

// One analyser input: the Arduino pin for pinMode, and the port and bit for writing a whole
// group in one go.
struct InputPin {
  uint32_t pin;
  GPIO_TypeDef* port;
  uint8_t bit;
};

const InputPin INPUTS[INPUT_COUNT] = {
    {PD0, GPIOD, 0},   {PD1, GPIOD, 1},   {PD2, GPIOD, 2},   {PD3, GPIOD, 3},
    {PD4, GPIOD, 4},   {PD5, GPIOD, 5},   {PD6, GPIOD, 6},   {PD7, GPIOD, 7},
    {PE8, GPIOE, 8},   {PE9, GPIOE, 9},   {PE10, GPIOE, 10}, {PE11, GPIOE, 11},
    {PE12, GPIOE, 12}, {PE13, GPIOE, 13}, {PE14, GPIOE, 14}, {PE15, GPIOE, 15},
    {PF0, GPIOF, 0},   {PF1, GPIOF, 1},   {PF2, GPIOF, 2},   {PF3, GPIOF, 3},
    {PF4, GPIOF, 4},   {PF5, GPIOF, 5},   {PF6, GPIOF, 6},   {PF7, GPIOF, 7},
    {PE0, GPIOE, 0},   {PG1, GPIOG, 1},   {PE2, GPIOE, 2},   {PE3, GPIOE, 3},
    {PE4, GPIOE, 4},   {PE5, GPIOE, 5},   {PE6, GPIOE, 6},   {PE7, GPIOE, 7},
};

GPIO_TypeDef* const PORTS[] = {GPIOD, GPIOE, GPIOF, GPIOG};
constexpr uint8_t PORT_COUNT = sizeof(PORTS) / sizeof(PORTS[0]);

// ---- state -----------------------------------------------------------------------------

uint32_t driven = 0;  // bit n: the Nucleo drives INn
uint32_t levels = 0;  // bit n: the level asked for on INn

enum class Jtag : uint8_t { Off, Reset, TdiProven };
Jtag jtag = Jtag::Off;
uint32_t proven_id = 0;  // the ID read when the TDI test passed

char line[96];
uint8_t line_len = 0;

void reply(const char* fmt, ...) {
  char text[256];
  va_list args;
  va_start(args, fmt);
  vsnprintf(text, sizeof(text), fmt, args);
  va_end(args);
  // No Serial.flush(): on the Arduino generator it blocked forever when the host stopped
  // reading. A reply is far shorter than the transmit buffer.
  Serial.println(text);
}

// ---- the inputs ------------------------------------------------------------------------

// Writes the asked-for levels of all driven inputs, one write per port, so the inputs of a
// port change at the same instant. The upper half of BSRR clears a pin, the lower half sets it.
void write_levels() {
  for (uint8_t p = 0; p < PORT_COUNT; p++) {
    uint32_t set = 0;
    uint32_t clear = 0;
    for (uint8_t n = 0; n < INPUT_COUNT; n++) {
      if (INPUTS[n].port != PORTS[p] || !(driven & (1UL << n))) continue;
      if (levels & (1UL << n)) {
        set |= 1UL << INPUTS[n].bit;
      } else {
        clear |= 1UL << INPUTS[n].bit;
      }
    }
    if (set || clear) PORTS[p]->BSRR = set | (clear << 16);
  }
}

// Makes exactly the inputs in `mask` outputs, and every other one an input again. A pin
// that becomes an output starts low.
void set_driven(uint32_t mask) {
  for (uint8_t n = 0; n < INPUT_COUNT; n++) {
    const uint32_t bit = 1UL << n;
    if ((mask & bit) && !(driven & bit)) {
      levels &= ~bit;
      digitalWrite(INPUTS[n].pin, LOW);
      pinMode(INPUTS[n].pin, OUTPUT);
    } else if (!(mask & bit) && (driven & bit)) {
      pinMode(INPUTS[n].pin, INPUT);
      levels &= ~bit;
    }
  }
  driven = mask;
  write_levels();
}

// ---- the analogue level ----------------------------------------------------------------

bool dac_on = false;

void dac_off() {
  if (dac_on) DAC1->CR &= ~DAC_CR_EN1;
  dac_on = false;
  pinMode(PIN_DAC, INPUT);
}

// The DAC's own output buffer drives the pin. It is not expected to reach the last 0.2 V at
// either end, hence the limits. The level is a share of the board's 3.3 V supply, so it is only
// about what was asked for: measure it.
void command_dac(const char* text) {
  if (text != nullptr && strcmp(text, "OFF") == 0) {
    dac_off();
    reply("OK");
    return;
  }
  char* end = nullptr;
  const unsigned long mv = text == nullptr ? 0 : strtoul(text, &end, 10);
  if (text == nullptr || *end != '\0' || mv < 200 || mv > 3100) {
    reply("ERR DAC needs 200 to 3100 millivolts, or OFF");
    return;
  }
  if (driven & DAC_INPUTS) {
    reply("ERR the Nucleo drives IN16 or IN24, which this level is for; leave them out of OUT");
    return;
  }
  __HAL_RCC_DAC12_CLK_ENABLE();
  pinMode(PIN_DAC, INPUT_ANALOG);
  DAC1->DHR12R1 = (mv * 4095 + 1650) / 3300;
  if (!dac_on) {
    DAC1->MCR &= ~DAC_MCR_MODE1;  // to the pin, through the buffer; only while it is off
    DAC1->CR = (DAC1->CR & ~DAC_CR_TEN1) | DAC_CR_EN1;  // no trigger: a level is taken at once
    dac_on = true;
  }
  delay(5);
  reply("OK DAC %lu: about that many millivolts; measure it", mv);
}

// ---- other drivers ---------------------------------------------------------------------

// Looks for another driver on the inputs the Nucleo does not drive, before it drives them:
// each is read against the Nucleo's own weak pull-up and then its weak pull-down (about
// 40 kOhm; the analyser's input alone is 250 kOhm and gives way to both). Nothing is driven.
void command_held() {
  uint32_t held_low = 0;
  uint32_t held_high = 0;
  for (uint8_t n = 0; n < INPUT_COUNT; n++) {
    if (driven & (1UL << n)) continue;
    pinMode(INPUTS[n].pin, INPUT_PULLUP);
  }
  delay(5);
  for (uint8_t n = 0; n < INPUT_COUNT; n++) {
    if (driven & (1UL << n)) continue;
    if (digitalRead(INPUTS[n].pin) == LOW) held_low |= 1UL << n;
    pinMode(INPUTS[n].pin, INPUT_PULLDOWN);
  }
  delay(5);
  for (uint8_t n = 0; n < INPUT_COUNT; n++) {
    if (driven & (1UL << n)) continue;
    if (digitalRead(INPUTS[n].pin) == HIGH) held_high |= 1UL << n;
    pinMode(INPUTS[n].pin, INPUT);
  }
  reply("OK HELD low %08lx high %08lx (bit n = INn; a set bit means something else drives "
        "that line)",
        static_cast<unsigned long>(held_low), static_cast<unsigned long>(held_high));
}

// ---- the pattern -----------------------------------------------------------------------

// TIM1 and four DMA streams write one word a step to the four ports' set/reset registers, so
// the edges come from hardware and no interrupt can shift one. The interrupt only computes
// the steps that come later. The four streams answer the same compare value and the DMA
// serves them one after the other (D, E, F, G), so the ports switch a little apart: not
// measured; expected tens of nanoseconds, which the checker's tolerance covers.
constexpr uint16_t RING = 1024;  // steps in each port's ring, refilled by halves
// DMA1 cannot reach the DTCM, so the rings are in the first 16 KB of the AHB SRAM of domain 2,
// which nothing else here uses.
uint32_t* const RINGS = reinterpret_cast<uint32_t*>(0x30000000UL);  // PORT_COUNT * RING words
DMA_Stream_TypeDef* const STREAMS[PORT_COUNT] = {DMA1_Stream0, DMA1_Stream1, DMA1_Stream2,
                                                 DMA1_Stream3};
DMAMUX_Channel_TypeDef* const MUXES[PORT_COUNT] = {DMAMUX1_Channel0, DMAMUX1_Channel1,
                                                   DMAMUX1_Channel2, DMAMUX1_Channel3};
const uint32_t REQUESTS[PORT_COUNT] = {DMA_REQUEST_TIM1_CH1, DMA_REQUEST_TIM1_CH2,
                                       DMA_REQUEST_TIM1_CH3, DMA_REQUEST_TIM1_CH4};

pattern::Pattern running = {pattern::Kind::Busy, 0, 0, 0};
bool pattern_on = false;
volatile uint64_t next_step = 0;  // the first step not yet computed
volatile uint32_t late = 0;       // refills that came too late: old steps were sent again

// The bits of ports D, E, F and G that carry the inputs of `w` (the INPUTS table above).
inline void port_bits(uint32_t w, uint32_t bits[PORT_COUNT]) {
  bits[0] = w & 0x000000FF;                             // IN0-7 on PD0-7
  bits[1] = (w & 0x0000FF00) | ((w >> 24) & 0xFD);      // IN8-15, IN24, IN26-31
  bits[2] = (w >> 16) & 0xFF;                           // IN16-23 on PF0-7
  bits[3] = (w >> 24) & 0x02;                           // IN25 on PG1
}

void fill_half(uint16_t half) {
  uint32_t mask[PORT_COUNT];
  port_bits(driven, mask);
  uint64_t k = next_step;
  const uint16_t first = half * (RING / 2);
  for (uint16_t i = first; i < first + RING / 2; i++, k++) {
    uint32_t bits[PORT_COUNT];
    port_bits(pattern::word(running, k), bits);
    for (uint8_t p = 0; p < PORT_COUNT; p++) {
      RINGS[p * RING + i] = (bits[p] & mask[p]) | ((~bits[p] & mask[p]) << 16);
    }
  }
  next_step = k;
  for (uint8_t p = 0; p < PORT_COUNT; p++) {
    SCB_CleanDCache_by_Addr(&RINGS[p * RING + first], RING / 2 * sizeof(uint32_t));
  }
}

void pattern_stop() {
  if (!pattern_on) return;
  TIM1->CR1 = 0;
  TIM1->DIER = 0;
  HAL_NVIC_DisableIRQ(DMA1_Stream0_IRQn);
  for (uint8_t p = 0; p < PORT_COUNT; p++) {
    STREAMS[p]->CR = 0;
    while (STREAMS[p]->CR & DMA_SxCR_EN) {
    }
  }
  pattern_on = false;
  levels = 0;
  write_levels();
}

// Starts the timer at `step_hz`, after 100 ms with every driven input low, so that step 0 is
// the first edge a waiting checker sees. Returns the rate the timer really runs at.
double pattern_start(const pattern::Pattern& wanted) {
  pattern_stop();
  levels = 0;
  write_levels();
  delay(100);
  running = wanted;
  next_step = 0;
  late = 0;
  __HAL_RCC_D2SRAM1_CLK_ENABLE();
  __HAL_RCC_DMA1_CLK_ENABLE();
  __HAL_RCC_TIM1_CLK_ENABLE();
  fill_half(0);
  fill_half(1);
  DMA1->LIFCR = 0x0F7D0F7D;  // every flag of streams 0 to 3
  for (uint8_t p = 0; p < PORT_COUNT; p++) {
    MUXES[p]->CCR = REQUESTS[p];
    STREAMS[p]->FCR = 0;  // direct mode
    STREAMS[p]->PAR = reinterpret_cast<uint32_t>(&PORTS[p]->BSRR);
    STREAMS[p]->M0AR = reinterpret_cast<uint32_t>(&RINGS[p * RING]);
    STREAMS[p]->NDTR = RING;
    STREAMS[p]->CR = DMA_SxCR_PL | DMA_SxCR_MSIZE_1 | DMA_SxCR_PSIZE_1 | DMA_SxCR_MINC |
                     DMA_SxCR_CIRC | DMA_SxCR_DIR_0 |
                     (p == 0 ? DMA_SxCR_HTIE | DMA_SxCR_TCIE : 0);
    STREAMS[p]->CR |= DMA_SxCR_EN;
  }
  HAL_NVIC_SetPriority(DMA1_Stream0_IRQn, 1, 0);
  HAL_NVIC_EnableIRQ(DMA1_Stream0_IRQn);
  // The APB2 timers run at twice the bus clock when the bus is divided.
  uint32_t clock = HAL_RCC_GetPCLK2Freq();
  if ((RCC->D2CFGR & RCC_D2CFGR_D2PPRE2) >= RCC_D2CFGR_D2PPRE2_DIV2) clock *= 2;
  const uint32_t ticks = (clock + running.step_hz / 2) / running.step_hz;
  const uint32_t prescale = (ticks - 1) / 65536 + 1;
  const uint32_t period = ticks / prescale;
  TIM1->CR1 = 0;
  TIM1->CR2 = 0;
  TIM1->PSC = prescale - 1;
  TIM1->ARR = period - 1;
  TIM1->CCR1 = TIM1->CCR2 = TIM1->CCR3 = TIM1->CCR4 = 1;
  TIM1->EGR = TIM_EGR_UG;  // takes the prescaler
  TIM1->SR = 0;
  TIM1->DIER = TIM_DIER_CC1DE | TIM_DIER_CC2DE | TIM_DIER_CC3DE | TIM_DIER_CC4DE;
  pattern_on = true;
  TIM1->CR1 = TIM_CR1_CEN;  // no pin is given to the timer: it only asks the DMA
  return static_cast<double>(clock) / (static_cast<double>(prescale) * period);
}

void command_pattern(char** save) {
  const char* what = strtok_r(nullptr, " \t", save);
  if (what != nullptr && strcmp(what, "STOP") == 0) {
    pattern_stop();
    reply("OK");
    return;
  }
  if (what != nullptr && strcmp(what, "STATUS") == 0) {
    noInterrupts();
    const uint64_t computed = next_step;
    const uint32_t missed = late;
    interrupts();
    // the steps computed, which run up to one ring ahead of those sent
    reply("OK PAT %s %lu steps computed, %lu late refills", pattern_on ? "on" : "off",
          static_cast<unsigned long>(computed), static_cast<unsigned long>(missed));
    return;
  }
  pattern::Pattern wanted = {pattern::Kind::Busy, 0, 0, 0};
  bool known = what != nullptr;
  if (known && strcmp(what, "busy") == 0) {
    wanted.kind = pattern::Kind::Busy;
  } else if (known && strcmp(what, "slow") == 0) {
    wanted.kind = pattern::Kind::Slow;
  } else if (known && strcmp(what, "burst") == 0) {
    wanted.kind = pattern::Kind::Burst;
  } else if (known && strcmp(what, "rare") == 0) {
    wanted.kind = pattern::Kind::Rare;
  } else if (known && strncmp(what, "one", 3) == 0) {
    char* end = nullptr;
    const long n = strtol(what + 3, &end, 10);
    known = end != what + 3 && *end == '\0' && n >= 0 && n < INPUT_COUNT;
    wanted.kind = pattern::Kind::One;
    wanted.one = static_cast<uint8_t>(n);
  } else {
    known = false;
  }
  const char* rate_text = strtok_r(nullptr, " \t", save);
  const char* seed_text = strtok_r(nullptr, " \t", save);
  char* rate_end = nullptr;
  char* seed_end = nullptr;
  wanted.step_hz = rate_text == nullptr ? 0 : strtoul(rate_text, &rate_end, 10);
  wanted.seed = seed_text == nullptr ? 0 : strtoul(seed_text, &seed_end, 10);
  if (!known || rate_text == nullptr || *rate_end != '\0' || wanted.step_hz < 10 ||
      wanted.step_hz > 500000 || seed_text == nullptr || *seed_end != '\0') {
    reply("ERR PAT needs busy, slow, burst, one<n> or rare, then 10 to 500000 steps a second "
          "and a start value; or STOP or STATUS");
    return;
  }
  if (driven == 0) {
    reply("ERR PAT drives the inputs OUT named, and none is named yet");
    return;
  }
  const double real = pattern_start(wanted);
  reply("OK PAT %s at %lu.%03lu steps a second on %08lx, start value %lu", what,
        static_cast<unsigned long>(real),
        static_cast<unsigned long>((real - static_cast<unsigned long>(real)) * 1000),
        static_cast<unsigned long>(driven), static_cast<unsigned long>(wanted.seed));
}

// ---- JTAG ------------------------------------------------------------------------------

// About 100 kHz. Slow on purpose: jumper wires, 100 ohm in each, and nothing here is long.
constexpr uint32_t HALF_PERIOD_US = 5;

// One clock. TMS and TDI are set first, TDO is read before the rising edge (the device
// changes it on the falling edge), then TCK goes high and low again. Returns TDO.
bool clock_bit(bool tms, bool tdi) {
  digitalWrite(PIN_TMS, tms ? HIGH : LOW);
  if (jtag == Jtag::TdiProven) digitalWrite(PIN_TDI, tdi ? HIGH : LOW);
  delayMicroseconds(HALF_PERIOD_US);
  const bool tdo = digitalRead(PIN_TDO) == HIGH;
  digitalWrite(PIN_TCK, HIGH);
  delayMicroseconds(HALF_PERIOD_US);
  digitalWrite(PIN_TCK, LOW);
  return tdo;
}

// Five clocks with TMS high reach Test-Logic-Reset from any state; one with TMS low goes on
// to Run-Test/Idle. A reset selects the ID register.
void tap_reset() {
  for (uint8_t i = 0; i < 8; i++) clock_bit(true, true);
  clock_bit(false, true);
}

void jtag_off() {
  pinMode(PIN_TCK, INPUT);
  pinMode(PIN_TMS, INPUT);
  pinMode(PIN_TDI, INPUT);
  pinMode(PIN_TDO, INPUT);
  jtag = Jtag::Off;
  proven_id = 0;
}

void jtag_on() {
  // The pull-up makes an open TDO wire read as all ones, which no ID is.
  pinMode(PIN_TDO, INPUT_PULLUP);
  digitalWrite(PIN_TCK, LOW);
  pinMode(PIN_TCK, OUTPUT);
  digitalWrite(PIN_TMS, HIGH);
  pinMode(PIN_TMS, OUTPUT);
  if (jtag == Jtag::Off) jtag = Jtag::Reset;
  tap_reset();
}

// From Run-Test/Idle into Shift-DR, shifts `bits` bits (at most 64) with `out` on TDI
// (least significant bit first; ignored while TDI is not driven), and returns to
// Run-Test/Idle. The value read from TDO comes back the same way round.
uint64_t shift_dr(uint8_t bits, uint64_t out) {
  clock_bit(true, true);   // Select-DR-Scan
  clock_bit(false, true);  // Capture-DR
  clock_bit(false, true);  // Shift-DR
  uint64_t in = 0;
  for (uint8_t i = 0; i < bits; i++) {
    const bool last = i + 1 == bits;  // the last bit leaves Shift-DR
    if (clock_bit(last, (out >> i) & 1)) in |= 1ULL << i;
  }
  clock_bit(true, true);   // Update-DR
  clock_bit(false, true);  // Run-Test/Idle
  return in;
}

// The lower 28 bits of the ID of a PGL22G (FIRMWARE.md); the upper 4 are the revision.
constexpr uint32_t PGL22G_PART = 0x0303899;

void command_jtag_id() {
  jtag_on();
  const uint32_t id = static_cast<uint32_t>(shift_dr(32, 0xFFFFFFFFULL));
  if (id == 0xFFFFFFFF) {
    reply("ERR ID ffffffff: TDO stayed high. Is TDO wired, and is the analyser on?");
  } else if (id == 0) {
    reply("ERR ID 00000000: TDO stayed low. Check TDO, TCK, TMS and ground");
  } else if (!(id & 1)) {
    reply("ERR ID %08lx: an ID always ends in a 1 bit, so this is not one. Check TCK and TMS",
          static_cast<unsigned long>(id));
  } else if ((id & 0x0FFFFFFF) == PGL22G_PART) {
    reply("OK ID %08lx: the PGL22G, revision %lu", static_cast<unsigned long>(id),
          static_cast<unsigned long>(id >> 28));
  } else {
    reply("OK ID %08lx: a JTAG device answers, but not with the PGL22G's %07lx",
          static_cast<unsigned long>(id), static_cast<unsigned long>(PGL22G_PART));
  }
}

// After a reset the ID register sits between TDI and TDO and only shifts. So 64 clocks
// bring out the 32 ID bits and then the first 32 bits that went in at TDI. Nothing in the
// FPGA changes, whatever the wire really goes to. TDI must be driven when this is called.
struct TdiCheck {
  bool passed;
  uint32_t id;
  uint32_t sent;
  uint32_t back;
};

TdiCheck check_tdi(uint32_t expected_id) {
  constexpr uint32_t PATTERNS[] = {0xA5C33C5A, 0x5A3CC3A5};
  TdiCheck check = {true, expected_id, 0, 0};
  tap_reset();
  for (uint32_t pattern : PATTERNS) {
    const uint64_t in = shift_dr(64, pattern);
    check.id = static_cast<uint32_t>(in);
    check.sent = pattern;
    check.back = static_cast<uint32_t>(in >> 32);
    if (check.id != expected_id || check.back != pattern) {
      check.passed = false;
      break;
    }
  }
  return check;
}

void command_jtag_tdi() {
  jtag_on();
  const uint32_t before = static_cast<uint32_t>(shift_dr(32, 0xFFFFFFFFULL));
  if (before == 0xFFFFFFFF || before == 0 || !(before & 1)) {
    reply("ERR no ID (%08lx): get JTAG ID to work first", static_cast<unsigned long>(before));
    return;
  }
  digitalWrite(PIN_TDI, HIGH);
  pinMode(PIN_TDI, OUTPUT);
  jtag = Jtag::TdiProven;  // clock_bit drives TDI from here on
  const TdiCheck check = check_tdi(before);
  if (!check.passed) {
    pinMode(PIN_TDI, INPUT);
    jtag = Jtag::Reset;
    reply("ERR TDI sent %08lx, got %08lx behind ID %08lx: this wire is not the data input, "
          "or it is not connected. It is let go again",
          static_cast<unsigned long>(check.sent), static_cast<unsigned long>(check.back),
          static_cast<unsigned long>(check.id));
    return;
  }
  proven_id = before;
  reply("OK TDI: both patterns came back behind the ID. The wire is the data input");
}

// What holds the TDI wire when the Nucleo does not drive it: its level against the Nucleo's
// own weak pull-down and against its weak pull-up (about 40 kOhm each). Nothing is driven.
void command_jtag_wire() {
  if (jtag == Jtag::TdiProven) {
    jtag = Jtag::Reset;
    proven_id = 0;
  }
  pinMode(PIN_TDI, INPUT_PULLDOWN);
  delay(5);
  const int down = digitalRead(PIN_TDI);
  pinMode(PIN_TDI, INPUT_PULLUP);
  delay(5);
  const int up = digitalRead(PIN_TDI);
  pinMode(PIN_TDI, INPUT);
  const char* meaning =
      down && up ? "something holds the wire high: it is connected, to an input with a "
                   "pull-up or to a supply"
      : !down && !up ? "something holds the wire low: it is connected, and not to an idle "
                       "data input"
      : !down && up ? "nothing holds the wire: it is not connected, or what it goes to "
                      "pulls only weakly"
      : "the readings contradict each other";
  reply("OK WIRE pulled down %d, pulled up %d: %s", down, up, meaning);
}

// Fills the instruction register with zeros, then shifts ones in and counts the clocks
// until the first one comes out. It goes on shifting ones, so the register holds all ones
// when it is left: BYPASS. The zeros are never the instruction: only the last contents
// count, at Update-IR.
void command_jtag_irlen() {
  if (jtag != Jtag::TdiProven) {
    reply("ERR run JTAG TDI first: this shifts into the instruction register, and must end "
          "with ones that really arrive");
    return;
  }
  constexpr uint8_t LIMIT = 64;
  tap_reset();
  clock_bit(true, true);   // Select-DR-Scan
  clock_bit(true, true);   // Select-IR-Scan
  clock_bit(false, true);  // Capture-IR
  clock_bit(false, true);  // Shift-IR
  for (uint8_t i = 0; i < LIMIT; i++) clock_bit(false, false);
  int length = -1;
  for (uint8_t i = 0; i < LIMIT; i++) {
    const bool last = i + 1 == LIMIT;
    const bool tdo = clock_bit(last, true);
    if (tdo && length < 0) length = i;
  }
  clock_bit(true, true);   // Update-IR, with all ones: BYPASS
  clock_bit(false, true);  // Run-Test/Idle
  tap_reset();             // back to the ID register
  if (length <= 0) {
    reply("ERR IRLEN: no one came out within %u clocks", LIMIT);
  } else {
    reply("OK IRLEN %d", length);
  }
}

// From Pango's boundary-scan description of the PGL22G in MBG324 (../../../docs/fpga-design.md).
constexpr uint8_t IR_BITS = 10;
constexpr uint16_t IR_SAMPLE = 0x280;  // 1010000000; EXTEST is 1010000001
constexpr uint16_t CELL_COUNT = 494;
constexpr uint8_t CELL_BYTES = (CELL_COUNT + 7) / 8;

// Reads the boundary register into `cells` (bit n of the array = cell n; cell 0 is the one
// next to TDO and comes out first). False if the TDI test does not pass first; then nothing
// was sent to the instruction register.
bool sample_cells(uint8_t* cells) {
  if (jtag != Jtag::TdiProven || !check_tdi(proven_id).passed) return false;
  tap_reset();
  clock_bit(true, true);   // Select-DR-Scan
  clock_bit(true, true);   // Select-IR-Scan
  clock_bit(false, true);  // Capture-IR
  clock_bit(false, true);  // Shift-IR
  for (uint8_t i = 0; i < IR_BITS; i++) {
    clock_bit(i + 1 == IR_BITS, (IR_SAMPLE >> i) & 1);
  }
  clock_bit(true, true);   // Update-IR: SAMPLE
  clock_bit(false, true);  // Run-Test/Idle
  clock_bit(true, true);   // Select-DR-Scan
  clock_bit(false, true);  // Capture-DR: the pins are read here
  clock_bit(false, true);  // Shift-DR
  memset(cells, 0, CELL_BYTES);
  for (uint16_t i = 0; i < CELL_COUNT; i++) {
    // Ones go in: "output off" for every pin, should anything ever use what is left behind.
    if (clock_bit(i + 1 == CELL_COUNT, true)) cells[i / 8] |= 1 << (i % 8);
  }
  clock_bit(true, true);   // Update-DR
  clock_bit(false, true);  // Run-Test/Idle
  tap_reset();             // back to the ID register
  return true;
}

constexpr char NEEDS_TDI[] = "ERR the TDI test does not pass (run JTAG TDI); nothing was sent";

void command_jtag_sample() {
  static uint8_t cells[CELL_BYTES];
  if (!sample_cells(cells)) {
    reply(NEEDS_TDI);
    return;
  }
  Serial.print("OK SAMPLE ");
  for (uint16_t i = 0; i < CELL_COUNT; i++) {
    Serial.print((cells[i / 8] >> (i % 8)) & 1 ? '1' : '0');
  }
  Serial.println();
}

// Sets INn low and high in turn and reads the pins each time. A cell that is 0 with the
// input low and 1 with it high every time follows the input; one that is the other way
// round every time follows it inverted. Twelve rounds, because the FPGA's own busy pins
// (clocks, the memory) are read at random and a few rounds they could pass by chance.
void command_jtag_find(long n) {
  static uint8_t low[CELL_BYTES];
  static uint8_t high[CELL_BYTES];
  static uint8_t follows[CELL_BYTES];
  static uint8_t inverted[CELL_BYTES];
  constexpr uint8_t ROUNDS = 12;
  const uint32_t bit = 1UL << n;
  if (!(driven & bit)) {
    reply("ERR IN%ld is not driven by the Nucleo; name it in OUT first", n);
    return;
  }
  pattern_stop();
  const uint32_t before = levels;
  memset(follows, 0xFF, CELL_BYTES);
  memset(inverted, 0xFF, CELL_BYTES);
  bool ok = true;
  for (uint8_t round = 0; round < ROUNDS && ok; round++) {
    levels &= ~bit;
    write_levels();
    delay(2);
    ok = sample_cells(low);
    levels |= bit;
    write_levels();
    delay(2);
    ok = ok && sample_cells(high);
    for (uint8_t i = 0; i < CELL_BYTES; i++) {
      follows[i] &= static_cast<uint8_t>(~low[i] & high[i]);
      inverted[i] &= static_cast<uint8_t>(low[i] & ~high[i]);
    }
  }
  levels = before;
  write_levels();
  if (!ok) {
    reply(NEEDS_TDI);
    return;
  }
  char text[200];
  int used = snprintf(text, sizeof(text), "OK FIND %ld", n);
  uint8_t found = 0;
  for (uint16_t i = 0; i < CELL_COUNT && used < static_cast<int>(sizeof(text)) - 16; i++) {
    const uint8_t mask = 1 << (i % 8);
    if (follows[i / 8] & mask) {
      used += snprintf(text + used, sizeof(text) - used, " cell %u", i);
      found++;
    } else if (inverted[i / 8] & mask) {
      used += snprintf(text + used, sizeof(text) - used, " cell %u inverted", i);
      found++;
    }
  }
  if (found == 0) {
    reply("OK FIND %ld NONE: no cell followed the input in %u rounds", n, ROUNDS);
  } else {
    reply("%s", text);
  }
}

// ---- loading a design ------------------------------------------------------------------

// From Pango's configuration guides (../../../docs/fpga-design.md, "Loading over JTAG").
constexpr uint16_t IR_IDCODE = 0x283;   // 1010000011, the instruction a reset selects
constexpr uint16_t IR_JRST = 0x28A;     // 1010001010, resets everything but the JTAG port
constexpr uint16_t IR_CFGI = 0x28B;     // 1010001011, configuration data goes in
constexpr uint16_t IR_JWAKEUP = 0x28D;  // 1010001101, starts the loaded design
// The state bits the instruction register captures, as Pango documents them for its CPLDs:
// {0, busy, wakedown_over, wakeup_over, init_n, init, isc_enabled, isc_done, 0, 1}.
constexpr uint16_t STATE_WAKEUP_OVER = 1 << 6;
constexpr uint16_t STATE_INIT_N = 1 << 5;
constexpr uint16_t STATE_INIT = 1 << 4;

// From Run-Test/Idle: loads `instruction` and comes back to Run-Test/Idle. Returns the ten
// bits the register captured before the instruction went in.
uint16_t shift_ir(uint16_t instruction) {
  clock_bit(true, true);   // Select-DR-Scan
  clock_bit(true, true);   // Select-IR-Scan
  clock_bit(false, true);  // Capture-IR
  clock_bit(false, true);  // Shift-IR
  uint16_t captured = 0;
  for (uint8_t i = 0; i < IR_BITS; i++) {
    if (clock_bit(i + 1 == IR_BITS, (instruction >> i) & 1)) captured |= 1 << i;
  }
  clock_bit(true, true);   // Update-IR
  clock_bit(false, true);  // Run-Test/Idle
  return captured;
}

void idle_clocks(uint16_t count) {
  for (uint16_t i = 0; i < count; i++) clock_bit(false, true);
}

void command_jtag_state() {
  if (jtag != Jtag::TdiProven || !check_tdi(proven_id).passed) {
    reply(NEEDS_TDI);
    return;
  }
  tap_reset();
  const uint16_t state = shift_ir(IR_IDCODE);
  tap_reset();
  char bits[IR_BITS + 1];
  for (uint8_t i = 0; i < IR_BITS; i++) bits[i] = (state >> (IR_BITS - 1 - i)) & 1 ? '1' : '0';
  bits[IR_BITS] = '\0';
  reply("OK STATE %s (first bit = bit 9). By Pango's layout for its CPLDs: wake-up over %d, "
        "INIT_FLAG_N %d, initialised %d; the last two bits are 01 on every JTAG device",
        bits, (state & STATE_WAKEUP_OVER) != 0, (state & STATE_INIT_N) != 0,
        (state & STATE_INIT) != 0);
}

constexpr uint16_t LOAD_BLOCK = 4096;

// The design's bits go out with direct writes to the port's set/reset register, about ten
// times faster than clock_bit. TCK, TMS and TDI are bits 8, 9 and 10 of port C (the pins
// above); the upper half of the register clears a pin, the lower half sets it.
constexpr uint32_t FAST_TCK = 1UL << 8;
constexpr uint32_t FAST_TMS = 1UL << 9;
constexpr uint32_t FAST_TDI = 1UL << 10;
// Half a clock period, in turns of an empty loop. Tuned on the bench for about 1 MHz; the
// reply of a load says what the clock really was.
constexpr uint32_t FAST_HALF_TURNS = 150;

inline void fast_wait() {
  for (uint32_t i = 0; i < FAST_HALF_TURNS; i++) __asm__ volatile("nop");
}

// One clock without reading TDO: TMS and TDI change while TCK is low, half a period before
// the rising edge the FPGA takes them on.
inline void fast_bit(bool tms, bool tdi) {
  GPIOC->BSRR = (tms ? FAST_TMS : FAST_TMS << 16) | (tdi ? FAST_TDI : FAST_TDI << 16);
  fast_wait();
  GPIOC->BSRR = FAST_TCK;
  fast_wait();
  GPIOC->BSRR = FAST_TCK << 16;
}
constexpr uint32_t LOAD_MAX_BYTES = 2UL * 1024 * 1024;
constexpr uint32_t LOAD_SILENCE_MS = 3000;

uint32_t crc32_of(const uint8_t* data, size_t length) {
  uint32_t crc = 0xFFFFFFFF;
  for (size_t i = 0; i < length; i++) {
    crc ^= data[i];
    for (uint8_t bit = 0; bit < 8; bit++) crc = (crc >> 1) ^ (crc & 1 ? 0xEDB88320 : 0);
  }
  return ~crc;
}

bool read_bytes(uint8_t* into, size_t count) {
  uint32_t last = millis();
  for (size_t i = 0; i < count;) {
    if (Serial.available() > 0) {
      into[i++] = static_cast<uint8_t>(Serial.read());
      last = millis();
    } else if (millis() - last > LOAD_SILENCE_MS) {
      return false;
    }
  }
  return true;
}

// Leaves Shift-DR in the middle of the data and resets the port. Then throws away what the
// host still sends, so that the rest of a block is not read as commands.
void abandon_load() {
  tap_reset();
  uint32_t last = millis();
  while (millis() - last < 500) {
    if (Serial.available() > 0) {
      Serial.read();
      last = millis();
    }
  }
}

void command_jtag_load(uint32_t total, bool slow) {
  static uint8_t block[LOAD_BLOCK + 4];
  if (jtag != Jtag::TdiProven || !check_tdi(proven_id).passed) {
    reply(NEEDS_TDI);
    return;
  }
  if ((proven_id & 0x0FFFFFFF) != PGL22G_PART) {
    reply("ERR the device's ID is %08lx, not a PGL22G's; nothing was sent",
          static_cast<unsigned long>(proven_id));
    return;
  }
  tap_reset();
  const uint16_t before = shift_ir(IR_JRST);
  idle_clocks(100);  // the reset happens in Run-Test/Idle
  // The part clears its memory; INIT_FLAG_N comes back high when it is ready for data.
  uint16_t ready = 0;
  const uint32_t start = millis();
  do {
    ready = shift_ir(IR_CFGI);
  } while (!(ready & STATE_INIT_N) && millis() - start < 2000);
  if (!(ready & STATE_INIT_N)) {
    tap_reset();
    reply("ERR the FPGA was reset (state before %03x) but did not report ready within 2 s "
          "(state %03x). It has no design now; power the analyser off and on to get "
          "FNIRSI's back",
          before, ready);
    return;
  }
  clock_bit(true, true);   // Select-DR-Scan
  clock_bit(false, true);  // Capture-DR
  clock_bit(false, true);  // Shift-DR; the clock now rests here between blocks
  reply("OK LOAD READY %u", LOAD_BLOCK);

  uint32_t done = 0;
  uint32_t shifting_us = 0;
  while (done < total) {
    const uint32_t remaining = total - done;
    const size_t length = remaining < LOAD_BLOCK ? remaining : LOAD_BLOCK;
    if (!read_bytes(block, length + 4)) {
      abandon_load();
      reply("ERR no data for 3 s after %lu of %lu bytes. The FPGA has no design now",
            static_cast<unsigned long>(done), static_cast<unsigned long>(total));
      return;
    }
    const uint32_t sent_crc = block[length] | (block[length + 1] << 8) |
                              (static_cast<uint32_t>(block[length + 2]) << 16) |
                              (static_cast<uint32_t>(block[length + 3]) << 24);
    if (crc32_of(block, length) != sent_crc) {
      abandon_load();
      reply("ERR the block at byte %lu arrived damaged (CRC). The FPGA has no design now",
            static_cast<unsigned long>(done));
      return;
    }
    const uint32_t shift_start = micros();
    for (size_t i = 0; i < length; i++) {
      for (int8_t bit = 7; bit >= 0; bit--) {  // the high bit of each byte first
        const bool last = done + i + 1 == total && bit == 0;  // the last bit leaves Shift-DR
        if (slow) {
          clock_bit(last, (block[i] >> bit) & 1);
        } else {
          fast_bit(last, (block[i] >> bit) & 1);
        }
      }
    }
    shifting_us += micros() - shift_start;
    done += length;
    reply("OK BLOCK %lu", static_cast<unsigned long>(done));
  }
  tap_reset();  // through Update-DR to Test-Logic-Reset, then Run-Test/Idle
  shift_ir(IR_JWAKEUP);
  idle_clocks(200);  // the wake-up happens in Run-Test/Idle; Pango asks for at least 30 clocks
  const uint16_t after = shift_ir(IR_IDCODE);
  tap_reset();
  const unsigned long khz =
      shifting_us == 0 ? 0 : static_cast<unsigned long>(8000ULL * total / shifting_us);
  if (after & STATE_WAKEUP_OVER) {
    reply("OK LOAD %lu bytes at %lu kHz; state before %03x, ready %03x, after %03x: the FPGA "
          "reports that the design runs",
          static_cast<unsigned long>(total), khz, before, ready, after);
  } else {
    reply("ERR LOAD %lu bytes sent at %lu kHz, but the FPGA does not report a running design "
          "(state before %03x, ready %03x, after %03x). It has no design now. If the wiring "
          "is long, try JTAG LOAD <bytes> SLOW",
          static_cast<unsigned long>(total), khz, before, ready, after);
  }
}

// ---- commands --------------------------------------------------------------------------

bool parse_hex32(const char* text, uint32_t* value) {
  if (text == nullptr || *text == '\0') return false;
  char* end = nullptr;
  const unsigned long long parsed = strtoull(text, &end, 16);
  if (*end != '\0' || parsed > 0xFFFFFFFFULL) return false;
  *value = static_cast<uint32_t>(parsed);
  return true;
}

void handle(char* text) {
  char* save = nullptr;
  const char* word = strtok_r(text, " \t", &save);
  if (word == nullptr) return;

  if (strcmp(word, "PING") == 0) {
    reply("OK PONG %lu", static_cast<unsigned long>(millis()));
  } else if (strcmp(word, "ID") == 0) {
    reply("OK DLA-BENCH 1 NUCLEO-H723ZG");
  } else if (strcmp(word, "JTAG") == 0) {
    const char* what = strtok_r(nullptr, " \t", &save);
    if (what == nullptr) {
      reply("ERR JTAG needs RESET, ID, TDI, WIRE, IRLEN, SAMPLE, FIND, STATE, LOAD or OFF");
    } else if (strcmp(what, "RESET") == 0) {
      jtag_on();
      reply("OK");
    } else if (strcmp(what, "ID") == 0) {
      command_jtag_id();
    } else if (strcmp(what, "TDI") == 0) {
      command_jtag_tdi();
    } else if (strcmp(what, "WIRE") == 0) {
      command_jtag_wire();
    } else if (strcmp(what, "IRLEN") == 0) {
      command_jtag_irlen();
    } else if (strcmp(what, "SAMPLE") == 0) {
      command_jtag_sample();
    } else if (strcmp(what, "FIND") == 0) {
      const char* n_text = strtok_r(nullptr, " \t", &save);
      char* end = nullptr;
      const long n = n_text == nullptr ? -1 : strtol(n_text, &end, 10);
      if (n_text == nullptr || *end != '\0' || n < 0 || n >= INPUT_COUNT) {
        reply("ERR JTAG FIND needs an input from 0 to 31");
      } else {
        command_jtag_find(n);
      }
    } else if (strcmp(what, "STATE") == 0) {
      command_jtag_state();
    } else if (strcmp(what, "LOAD") == 0) {
      const char* n_text = strtok_r(nullptr, " \t", &save);
      char* end = nullptr;
      const unsigned long n = n_text == nullptr ? 0 : strtoul(n_text, &end, 10);
      const char* speed = strtok_r(nullptr, " \t", &save);
      if (n_text == nullptr || *end != '\0' || n == 0 || n > LOAD_MAX_BYTES) {
        reply("ERR JTAG LOAD needs the number of bytes that follow, at most %lu",
              static_cast<unsigned long>(LOAD_MAX_BYTES));
      } else if (speed != nullptr && strcmp(speed, "SLOW") != 0) {
        reply("ERR JTAG LOAD takes SLOW or nothing after the number of bytes");
      } else {
        command_jtag_load(n, speed != nullptr);
      }
    } else if (strcmp(what, "OFF") == 0) {
      jtag_off();
      reply("OK");
    } else {
      reply("ERR JTAG %s is not a command; there is RESET, ID, TDI, WIRE, IRLEN, SAMPLE, FIND, STATE, LOAD and OFF",
            what);
    }
  } else if (strcmp(word, "OUT") == 0) {
    uint32_t mask = 0;
    if (!parse_hex32(strtok_r(nullptr, " \t", &save), &mask)) {
      reply("ERR OUT needs up to 8 hex digits; bit n = INn");
      return;
    }
    if (dac_on && (mask & DAC_INPUTS)) {
      reply("ERR the analogue level is on, and it is wired to IN16 and IN24; DAC OFF first");
      return;
    }
    pattern_stop();
    set_driven(mask);
    reply("OK");
  } else if (strcmp(word, "SET") == 0) {
    const char* n_text = strtok_r(nullptr, " \t", &save);
    const char* level_text = strtok_r(nullptr, " \t", &save);
    if (n_text == nullptr || level_text == nullptr) {
      reply("ERR SET needs an input number and 0 or 1");
      return;
    }
    const long n = strtol(n_text, nullptr, 10);
    if (n < 0 || n >= INPUT_COUNT || (level_text[0] != '0' && level_text[0] != '1') ||
        level_text[1] != '\0') {
      reply("ERR SET needs an input from 0 to 31 and 0 or 1");
      return;
    }
    const uint32_t bit = 1UL << n;
    if (!(driven & bit)) {
      reply("ERR IN%ld is not driven by the Nucleo; name it in OUT first", n);
      return;
    }
    pattern_stop();
    levels = level_text[0] == '1' ? (levels | bit) : (levels & ~bit);
    write_levels();
    reply("OK");
  } else if (strcmp(word, "SETM") == 0) {
    uint32_t mask = 0;
    if (!parse_hex32(strtok_r(nullptr, " \t", &save), &mask)) {
      reply("ERR SETM needs up to 8 hex digits; bit n = INn");
      return;
    }
    if (mask & ~driven) {
      reply("ERR SETM %08lx asks for inputs the Nucleo does not drive (driven: %08lx)",
            static_cast<unsigned long>(mask), static_cast<unsigned long>(driven));
      return;
    }
    pattern_stop();
    levels = mask;
    write_levels();
    reply("OK");
  } else if (strcmp(word, "PAT") == 0) {
    command_pattern(&save);
  } else if (strcmp(word, "ALL0") == 0) {
    pattern_stop();
    levels = 0;
    write_levels();
    reply("OK");
  } else if (strcmp(word, "DAC") == 0) {
    command_dac(strtok_r(nullptr, " \t", &save));
  } else if (strcmp(word, "HELD") == 0) {
    command_held();
  } else if (strcmp(word, "STATUS") == 0) {
    const char* state = jtag == Jtag::Off ? "jtag-off"
                        : jtag == Jtag::Reset ? "jtag-on" : "jtag-on-tdi-proven";
    reply("OK %08lx %08lx %s", static_cast<unsigned long>(driven),
          static_cast<unsigned long>(levels), state);
  } else if (strcmp(word, "STOP") == 0) {
    pattern_stop();
    set_driven(0);
    dac_off();
    jtag_off();
    reply("OK");
  } else {
    reply("ERR %s is not a command", word);
  }
}

}  // namespace

// Half a ring was sent: compute it anew while the other half goes out.
extern "C" void DMA1_Stream0_IRQHandler(void) {
  const uint32_t flags = DMA1->LISR & (DMA_LISR_HTIF0 | DMA_LISR_TCIF0);
  DMA1->LIFCR = flags;  // the clear bits lie where the flags do
  if (flags == (DMA_LISR_HTIF0 | DMA_LISR_TCIF0)) late = late + 1;
  if (flags & DMA_LISR_HTIF0) fill_half(0);
  if (flags & DMA_LISR_TCIF0) fill_half(1);
}

void setup() {
  // Every pin towards the analyser is an input after a reset, and stays one until asked.
  for (uint8_t n = 0; n < INPUT_COUNT; n++) pinMode(INPUTS[n].pin, INPUT);
  dac_off();
  jtag_off();
  Serial.begin(921600);
}

void loop() {
  while (Serial.available() > 0) {
    const char c = static_cast<char>(Serial.read());
    if (c == '\n' || c == '\r') {
      line[line_len] = '\0';
      if (line_len > 0) handle(line);
      line_len = 0;
    } else if (line_len + 1u < sizeof(line)) {
      line[line_len++] = c;
    } else {
      line_len = 0;
      reply("ERR the line is too long");
    }
  }
}
