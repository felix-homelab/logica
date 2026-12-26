// The logic analyser test board: a WeAct Studio MiniSTM32H743VIT6 that gives an analyser known
// signals. Wiring, rules and how this gets onto the board: ../README.md.
//
// Built with the STM32 Arduino core ("STM32 MCU based boards"), board "Generic STM32H7
// Series", part number "WeAct MiniSTM32H743VITX", USB support "CDC (generic 'Serial'
// supersede U(S)ART)". The host speaks one command per line over the board's own USB serial
// port (any baud rate) and gets one reply line back (`OK ...` or `ERR ...`), as with the
// Arduino generator (devices/fnirsi-dla/bench/arduino).
//
// It was written for a NUCLEO-H723ZG (devices/fnirsi-dla/bench/nucleo.md), where the JTAG
// commands, OUT and SETM ran. What has run on this board is in ../README.md, "What has been run".
//
//   PING            -> OK PONG <ms>
//   ID              -> OK LOGICA-BENCH 2 WEACT-H743VI
//   VERSION         -> OK VERSION <bytes> <crc32>   the program itself: as long as its file, and the CRC-32
//                                         over it. Two different programs do not share it
//   ANALYSER [<name> [<channels>]] -> OK ANALYSER ...  what is on the outputs: DLA32 (as after a
//                                         reset), DLA16, WEACT or OTHER, with 8, 16 or 32
//                                         channels. Lets go of the outputs and the level; OUT
//                                         then refuses inputs the analyser does not have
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
//   JTAG OFF        -> OK                 lets go of every JTAG pin, as a minute without a JTAG
//                                         command does
//   OUT <hex32>     -> OK                 which inputs the board drives; bit n = INn. Refuses
//                                         IN4 while something ties its pin low (below)
//   SET <n> <0|1>   -> OK                 one driven input
//   SETM <hex32>    -> OK                 all driven inputs at once; bit n = INn
//   ALL0            -> OK                 all driven inputs low
//   HELD            -> OK HELD low <hex32> high <hex32>   undriven inputs that something
//                                         else holds low or high; run it before OUT
//   WIRES           -> OK WIRES connected <hex32> open <hex32> unsure <hex32> held <hex32> short <hex32>
//                                         which lines end at an analyser. Drives each for a moment, so
//                                         it wants STOP first and leaves out what HELD would name
//   WIRES TIMES     -> OK WIRES TIMES ... the same, and how many us each line took to rise, IN0
//                                         first: > for over 1000, - for a line left out
//   STATUS          -> OK <driven hex32> <levels hex32> <jtag state>
//   DAC <mV> [<hex32>] -> OK DAC <mV> ... a steady level on PA5, 200 to 3100 mV. The mask names
//                                         the inputs it is wired to instead of their own pins;
//                                         left out, IN16 and IN24 (DLA32) or IN0 and IN8. Refused
//                                         while OUT names one of them; OUT refuses them while
//                                         the level is on
//   DAC OFF         -> OK                 lets go of PA5
//   LEVEL <mV> [IN23|<hex32>] -> OK LEVEL <mV> asked, <mV> measured ...  the same level, measured and
//                                         corrected. IN23: on that input's own wire instead of PA5
//   LEVEL           -> OK LEVEL ...       what it measures now, or that it is off, and the supply
//   LEVEL OFF       -> OK                 as DAC OFF
//   PAT <kind> <steps/s> <seed>  -> OK PAT ...   drives the pattern of pattern.h on the
//                                         inputs OUT named, one step after another until
//                                         stopped. Kinds: busy, slow, burst, one<n>, rare.
//                                         Steps: 10 to 500000 a second
//   PAT loop <steps/s> <seed> -> OK PAT ...  1024 steps that the DMA repeats on its own.
//                                         Steps: 10000 to 30000000 a second, a divisor of
//                                         240000000; PAT STATUS says whether the DMA keeps up
//   PAT STOP        -> OK                 stops it; the driven inputs go low
//   PAT STATUS      -> OK PAT <steps> <late refills>, for loop the steps each port missed;
//                                         counted exactly once PAT STOP was sent
//   PLAY LOAD <steps> -> OK PLAY READY <block>, then the steps in blocks as JTAG LOAD takes them,
//                        then OK PLAY LOAD ...   any signal, worked out by the computer: 32 bits a
//                                         step, the low byte first, bit n = INn. A multiple of 4
//                                         steps, at most 65468 with one port driven, 32704 with
//                                         two, 21780 with three. PAT overwrites them. The first step is on the
//                                         outputs from here on
//   PLAY <steps/s> [LOOP] -> OK PLAY ...  sends them, after 100 ms at the first step, once or
//                                         again and again. Rates as for PAT loop. Afterwards the
//                                         last step stays
//   PLAY TIMED LOAD <steps> -> as PLAY LOAD, with 8 bytes a step: its levels and its length in ticks of
//                                         1/240 us, 20 to 16777215 (timed.h)
//   PLAY TIMED [LOOP] -> OK PLAY TIMED ...  sends them, once or again and again
//   PLAY STOP, PLAY STATUS                as for PAT
//   PULSE <period> <high> [<high>] [ONCE] -> OK PULSE ...  pulses by the timers on IN21, IN22, IN30 and IN31,
//                                         in ticks of 1/240 us; the second length is for IN22 and IN31
//   PULSE STOP, PULSE STATUS -> OK ...
//   FAST LOAD <steps> -> as PLAY LOAD: 64 to 4092 steps for IN3, 6, 10, 20, 21, 22, 26 and 27
//   FAST <steps/s> [COUNT] -> OK FAST ... sends them, or a count, again and again at 2 to 133 million a second
//   FAST STOP, FAST STATUS -> OK ...
//   PWM             -> OK PWM P0 ...      what the four PWM inputs carry: frequency and duty, or
//                                         no signal and its level
//   EDGES [0-3]     -> OK EDGES <n>       how sharp the outputs switch, 0 (soft) after a reset
//   DISP ON|OFF     -> OK                 the board's display; on after a reset. OFF sends it
//                                         nothing more
//   DISP ROW <n>    -> OK <dots>          a row of the picture, 4 hexadecimal digits a dot
//   DISP VERDICT <PASSED|FAILED> [<note>] -> OK   how the computer's last check ended. The display shows it
//                                         instead of "Idle", with a note of up to 11 characters, until the
//                                         next one, DISP VERDICT OFF or a reset
//   DISP INVERT|TURN -> OK                other panels: colours the other way, the other way up
//   STOP            -> OK                 lets go of everything, as after a reset
//   BOOTLOADER      -> OK                 lets go of everything and restarts into the chip's USB loader
// OUT, SET, SETM, ALL0, STOP and JTAG FIND end a running pattern.
//
// What is safe by construction:
// - After a reset every pin wired to the analyser is an input. Nothing is driven until a
//   command asks for it, and OUT names the inputs one by one, so IN0-IN3 and IN16 stay free
//   for their other source (../README.md, "One driver per line").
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
// devices/fnirsi-dla/bench/nucleo.md, "Loading a design over JTAG".
//
// - PD4 (IN4) also goes to the card socket's switch, which may tie it to ground. OUT reads the
//   pin against its own pull-up before it drives it, and refuses when it stays low.
//
// The button K1 goes through busy, slow, burst and rare at 100,000 steps a second with start value
// 1, then off. It drives the inputs OUT named; if none, every input the analyser has, after the
// check HELD makes: with a line held by something else it drives nothing.
//
// Not here yet: the console, and the generator's protocols.

#include "Arduino.h"
#include <stdarg.h>
#include <stdlib.h>
#include <string.h>

#include "fast_out.h"
#include "level.h"
#include "loader.h"
#include "pattern.h"
#include "play.h"
#include "pwm_in.h"
#include "screen.h"
#include "timed.h"
#include "wires.h"

#if !defined(ARDUINO_WeActMiniH743VITX)
#error "Tools, Board part number: choose WeAct MiniSTM32H743VITX. The pins below are that board's."
#endif
#if !defined(USBD_USE_CDC) || defined(DISABLE_GENERIC_SERIALUSB)
#error "Tools, USB support: choose CDC (generic 'Serial' supersede U(S)ART). The commands come over USB."
#endif

namespace {

// ---- pins (../README.md) ---------------------------------------------------------------

constexpr uint32_t PIN_TCK = PC0;  // P2 pin 11
constexpr uint32_t PIN_TDO = PC1;  // P2 pin 12
constexpr uint32_t PIN_TMS = PC4;  // P2 pin 25
constexpr uint32_t PIN_TDI = PC5;  // P2 pin 26, to the unlabelled pin of the analyser's P1

// PD4 also goes to the card socket's switch, through the solder bridge SB2.
constexpr uint32_t PIN_CARD_SWITCH = PD4;
constexpr uint32_t CARD_SWITCH_INPUT = 1UL << 4;

// The board's two flash chips share pins with the inputs: PD6 even selects one of them. They
// take a command only with a clock, so their clocks are held low and stay unwired.
constexpr uint32_t PIN_SPI_FLASH_CLOCK = PB3;   // P1 pin 11
constexpr uint32_t PIN_QSPI_FLASH_CLOCK = PB2;  // P2 pin 29
constexpr uint32_t PIN_QSPI_FLASH_SELECT = PB6; // P1 pin 8

constexpr uint32_t PIN_BUTTON = PC13;  // K1, high while pressed

constexpr uint8_t INPUT_COUNT = 32;

// One analyser input: the Arduino pin for pinMode, and the port and bit for writing a whole
// group in one go.
struct InputPin {
  uint32_t pin;
  GPIO_TypeDef* port;
  uint8_t bit;
};

const InputPin INPUTS[INPUT_COUNT] = {
    {PD0, GPIOD, 0}, {PD1, GPIOD, 1}, {PD2, GPIOD, 2}, {PD3, GPIOD, 3},
    {PD4, GPIOD, 4}, {PD5, GPIOD, 5}, {PD6, GPIOD, 6}, {PD7, GPIOD, 7},
    {PD8, GPIOD, 8}, {PD9, GPIOD, 9}, {PD10, GPIOD, 10}, {PD11, GPIOD, 11},
    {PD12, GPIOD, 12}, {PD13, GPIOD, 13}, {PD14, GPIOD, 14}, {PD15, GPIOD, 15},
    {PE0, GPIOE, 0}, {PE1, GPIOE, 1}, {PE2, GPIOE, 2}, {PE3, GPIOE, 3},
    {PE4, GPIOE, 4}, {PE5, GPIOE, 5}, {PE6, GPIOE, 6}, {PE7, GPIOE, 7},
    {PE8, GPIOE, 8}, {PE9, GPIOE, 9}, {PB10, GPIOB, 10}, {PB11, GPIOB, 11},
    {PB12, GPIOB, 12}, {PB13, GPIOB, 13}, {PB14, GPIOB, 14}, {PB15, GPIOB, 15},
};

GPIO_TypeDef* const PORTS[] = {GPIOD, GPIOE, GPIOB};
constexpr uint8_t PORT_COUNT = sizeof(PORTS) / sizeof(PORTS[0]);

// ---- the analyser ----------------------------------------------------------------------

struct Analyser {
  const char* name;
  uint8_t channels;
  uint32_t dac_inputs;  // where the analogue level goes unless DAC names others
  const char* mind;
  const char* title;       // for the display
  const char* warning[2];  // for the display, in place of the PWM inputs, or none
};

const Analyser ANALYSERS[] = {
    {"DLA32", 32, (1UL << 16) | (1UL << 24), "FNIRSI DLA-32 Plus",
     "FNIRSI DLA-32 Plus", {nullptr, nullptr}},
    {"DLA16", 16, (1UL << 0) | (1UL << 8), "FNIRSI DLA-16 Plus",
     "FNIRSI DLA-16 Plus", {nullptr, nullptr}},
    {"WEACT", 16, (1UL << 0) | (1UL << 8),
     "WeAct Logic Analyzer V2: AT MOST 3.3 V, and set its input level to 3.3 V before OUT",
     "WeAct Analyzer V2", {"Never above 3.3 V", "Set its input level to 3.3 V"}},
    {"OTHER", 32, (1UL << 0) | (1UL << 8), "any other: check what its inputs can take first",
     "Other analyser", {"Outputs are 3.3 V", "Check what its inputs take"}},
};
const Analyser* analyser = &ANALYSERS[0];
uint8_t channels = 32;

// The inputs the analyser has, bit n for INn.
uint32_t present() { return 0xFFFFFFFFUL >> (32 - channels); }

// ---- state -----------------------------------------------------------------------------

uint32_t driven = 0;  // bit n: the board drives INn
uint32_t levels = 0;  // bit n: the level asked for on INn

enum class Jtag : uint8_t { Off, Reset, TdiProven };
Jtag jtag = Jtag::Off;
uint32_t proven_id = 0;      // the ID read when the TDI test passed
uint32_t jtag_used_ms = 0;  // when the last JTAG command ended
constexpr uint32_t JTAG_IDLE_MS = 60000;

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

bool parse_hex32(const char* text, uint32_t* value) {
  if (text == nullptr || *text == '\0') return false;
  char* end = nullptr;
  const unsigned long long parsed = strtoull(text, &end, 16);
  if (*end != '\0' || parsed > 0xFFFFFFFFULL) return false;
  *value = static_cast<uint32_t>(parsed);
  return true;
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
// How sharp the outputs' edges are: the chip's four speeds for a pin, 0 the softest. The core sets the
// sharpest, and with 8 or more lines switching together over one ground wire an analyser then saw
// short pulses that nobody sent (32 lines, 2026-12-25). 0 is made for up to 12 MHz, far more than here.
uint8_t edges = 0;

void set_edge(uint8_t n) {
  const PinName pin = digitalPinToPinName(INPUTS[n].pin);
  LL_GPIO_SetPinSpeed(get_GPIO_Port(STM_PORT(pin)), STM_LL_GPIO_PIN(pin),
                      edges == 0   ? LL_GPIO_SPEED_FREQ_LOW
                      : edges == 1 ? LL_GPIO_SPEED_FREQ_MEDIUM
                      : edges == 2 ? LL_GPIO_SPEED_FREQ_HIGH
                                   : LL_GPIO_SPEED_FREQ_VERY_HIGH);
}

void set_driven(uint32_t mask) {
  for (uint8_t n = 0; n < INPUT_COUNT; n++) {
    const uint32_t bit = 1UL << n;
    if ((mask & bit) && !(driven & bit)) {
      levels &= ~bit;
      digitalWrite(INPUTS[n].pin, LOW);
      pinMode(INPUTS[n].pin, OUTPUT);
      set_edge(n);
    } else if (!(mask & bit) && (driven & bit)) {
      pinMode(INPUTS[n].pin, INPUT);
      levels &= ~bit;
    }
  }
  driven = mask;
  write_levels();
}

// Whether something holds IN4's pin low, read against its own pull-up while nobody drives it.
bool card_switch_closed() {
  pinMode(PIN_CARD_SWITCH, INPUT_PULLUP);
  delay(5);
  const bool low = digitalRead(PIN_CARD_SWITCH) == LOW;
  pinMode(PIN_CARD_SWITCH, INPUT);
  return low;
}

// ---- the analogue level ----------------------------------------------------------------

uint32_t dac_inputs = 0;  // the inputs the level is on; 0 while it is off
uint32_t dac_mv = 0;
bool amplified = false;     // it is on IN23's own pin, not on PA5

void dac_off() {
  if (amplified) pinMode(level::AMP_PIN, INPUT);
  if (dac_inputs) level::off();
  dac_inputs = 0;
  amplified = false;
}

// The DAC's own output buffer drives the pin. It is not expected to reach the last 0.2 V at
// either end, hence the limits. The level is a share of the board's 3.3 V supply, so it is only
// about what was asked for: measure it.
void command_dac(const char* text, const char* inputs_text) {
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
  uint32_t inputs = analyser->dac_inputs & present();
  if (inputs_text != nullptr &&
      (!parse_hex32(inputs_text, &inputs) || inputs == 0 || (inputs & ~present()))) {
    reply("ERR DAC takes the inputs it is wired to as up to 8 hex digits; bit n = INn, and the "
          "analyser has %u", channels);
    return;
  }
  if (driven & inputs) {
    reply("ERR the board drives %08lx, which this level is wired to; leave them out of OUT",
          static_cast<unsigned long>(driven & inputs));
    return;
  }
  if (amplified) dac_off();
  if (!dac_inputs) level::on(false);
  DAC1->DHR12R2 = (mv * level::FULL + 1650) / 3300;
  dac_inputs = inputs;
  dac_mv = mv;
  delay(5);
  reply("OK DAC %lu: about that many millivolts; measure it", mv);
}

void find_held(uint32_t& held_low, uint32_t& held_high);

void command_level(const char* text, const char* where) {
  if (text == nullptr) {
    const uint32_t supply = level::supply_mv();
    if (!dac_inputs) {
      reply("OK LEVEL off, supply %lu", static_cast<unsigned long>(supply));
      return;
    }
    reply("OK LEVEL %lu asked, %lu measured, supply %lu, on %08lx%s", static_cast<unsigned long>(dac_mv),
          static_cast<unsigned long>(level::read_mv(amplified, supply)), static_cast<unsigned long>(supply),
          static_cast<unsigned long>(dac_inputs), amplified ? " by its own wire" : " through PA5");
    return;
  }
  if (strcmp(text, "OFF") == 0) {
    dac_off();
    reply("OK");
    return;
  }
  char* end = nullptr;
  const unsigned long mv = strtoul(text, &end, 10);
  if (*end != '\0' || mv < 200 || mv > 3100) {
    reply("ERR LEVEL needs 200 to 3100 millivolts, OFF or nothing");
    return;
  }
  const bool amplifier = where != nullptr && strcmp(where, "IN23") == 0;
  uint32_t inputs = amplifier ? level::AMP_INPUT : analyser->dac_inputs & present();
  if (where != nullptr && !amplifier && (!parse_hex32(where, &inputs) || inputs == 0)) {
    reply("ERR LEVEL takes IN23, or the inputs PA5 is wired to as up to 8 hex digits; bit n = INn");
    return;
  }
  if (inputs & ~present()) {
    reply("ERR the analyser has %u inputs, and %08lx names others", channels,
          static_cast<unsigned long>(inputs));
    return;
  }
  if (driven & inputs) {
    reply("ERR the board drives %08lx, which this level goes to; leave them out of OUT",
          static_cast<unsigned long>(driven & inputs));
    return;
  }
  if (!dac_inputs || amplifier != amplified) {
    dac_off();
    if (amplifier) {
      uint32_t low = 0;
      uint32_t high = 0;
      find_held(low, high);
      if ((low | high) & inputs) {
        reply("ERR something else holds IN23 (HELD); nothing was switched on");
        return;
      }
    }
    level::on(amplifier);
  }
  dac_inputs = inputs;
  amplified = amplifier;
  dac_mv = mv;
  const uint32_t supply = level::supply_mv();
  const uint32_t seen = supply == 0 ? 0 : level::reach(mv, amplifier, supply);
  if (seen + 20 < mv || seen > mv + 20 || (amplifier && !level::pin_agrees(mv, supply))) {
    dac_off();
    reply("ERR LEVEL %lu asked, but %lu measured: something holds the line, or the supply (%lu) is wrong. "
          "It is off", mv, static_cast<unsigned long>(seen), static_cast<unsigned long>(supply));
    return;
  }
  reply("OK LEVEL %lu asked, %lu measured, supply %lu, on %08lx%s", mv, static_cast<unsigned long>(seen),
        static_cast<unsigned long>(supply), static_cast<unsigned long>(inputs),
        amplifier ? " by its own wire" : " through PA5");
}

// ---- other drivers ---------------------------------------------------------------------

// Looks for another driver on the inputs the board does not drive, before it drives them:
// each is read against the chip's own weak pull-up and then its weak pull-down (about
// 40 kOhm; the analyser's input alone is 250 kOhm and gives way to both). Nothing is driven.
// Some pins read as held with no wire on them, through parts of the board: ../README.md.
void find_held(uint32_t& held_low, uint32_t& held_high) {
  held_low = 0;
  held_high = 0;
  const uint32_t ours = driven | (amplified ? dac_inputs : 0);
  for (uint8_t n = 0; n < INPUT_COUNT; n++) {
    if (ours & (1UL << n)) continue;
    pinMode(INPUTS[n].pin, INPUT_PULLUP);
  }
  delay(5);
  for (uint8_t n = 0; n < INPUT_COUNT; n++) {
    if (ours & (1UL << n)) continue;
    if (digitalRead(INPUTS[n].pin) == LOW) held_low |= 1UL << n;
    pinMode(INPUTS[n].pin, INPUT_PULLDOWN);
  }
  delay(5);
  for (uint8_t n = 0; n < INPUT_COUNT; n++) {
    if (ours & (1UL << n)) continue;
    if (digitalRead(INPUTS[n].pin) == HIGH) held_high |= 1UL << n;
    pinMode(INPUTS[n].pin, INPUT);
  }
}

void command_held() {
  uint32_t held_low = 0;
  uint32_t held_high = 0;
  find_held(held_low, held_high);
  reply("OK HELD low %08lx high %08lx (bit n = INn; a set bit means something else drives "
        "that line)",
        static_cast<unsigned long>(held_low), static_cast<unsigned long>(held_high));
}

// ---- the pattern -----------------------------------------------------------------------

// TIM1 and three DMA streams write one word a step to the three ports' set/reset registers, so
// the edges come from hardware and no interrupt can shift one. The interrupt only computes
// the steps that come later. The streams answer the same compare value and the DMA serves
// them one after the other (D and E, which have a DMA each, then B), so the ports switch a little apart,
// which the checker's tolerance covers.
constexpr uint16_t RING = 1024;  // steps in each port's ring, refilled by halves
// DMA1 cannot reach the DTCM, so the rings are at the start of the AHB SRAM of domain 2, which
// nothing else here uses: SRAM1 and SRAM2, 256 KB in a row. Kind::Play has its steps in the same
// place. From the AXI SRAM, where this program's own data is, the DMA was too slow for them: 3 of
// 20,000 steps were missed at 20 million a second (2026-12-25).
uint32_t* const RINGS = reinterpret_cast<uint32_t*>(0x30000000UL);  // PORT_COUNT * RING words
// Two DMAs share the work: with all three streams on DMA1, port B lost a step now and then above 20 million
// steps a second.
// It loads the timer's next period for PLAY TIMED.
DMA_Stream_TypeDef* const LENGTH_STREAM = DMA1_Stream1;
DMAMUX_Channel_TypeDef* const LENGTH_MUX = DMAMUX1_Channel1;
DMA_Stream_TypeDef* const STREAMS[PORT_COUNT] = {DMA1_Stream0, DMA2_Stream0, DMA2_Stream1};
DMAMUX_Channel_TypeDef* const MUXES[PORT_COUNT] = {DMAMUX1_Channel0, DMAMUX1_Channel8,
                                                   DMAMUX1_Channel9};
const uint32_t REQUESTS[PORT_COUNT] = {DMA_REQUEST_TIM1_CH1, DMA_REQUEST_TIM1_CH2,
                                       DMA_REQUEST_TIM1_CH3};

pattern::Pattern running = {pattern::Kind::Busy, 0, 0, 0};
bool pattern_on = false;
volatile uint64_t next_step = 0;  // the first step not yet computed
volatile uint32_t late = 0;       // refills that came too late: old steps were sent again

// The loop kind is sent by the DMA alone. Where it is too slow for the rate, a request comes while
// the one before still waits and is lost: that port stays a step behind from then on. So TIM5 counts
// TIM1's steps, and each stream's place in its ring is compared with that count.
constexpr uint32_t LOOP_MIN_HZ = play::MIN_HZ;
// Port D alone misses none at 40 million either, but its pulses then shrink to 1 to 4 ns (1 GS/s,
// 2026-12-25), and no count here can tell.
constexpr uint32_t LOOP_MAX_HZ = play::MAX_HZ;
constexpr uint32_t ON_THE_WAY = 2;  // steps a stream may be behind without having missed one
uint64_t loop_steps = 0;            // what TIM5 counted, beyond its 32 bits
uint32_t behind[PORT_COUNT] = {};   // steps each port fell behind, at least
uint32_t missed[PORT_COUNT] = {};   // of those the ones that were missed
uint32_t lengths_behind = 0;        // the same for the lengths of PLAY TIMED, all of them missed
static_assert(pattern::LOOP_STEPS == RING, "the loop is the ring");

// Kind::Play: the steps the computer sent, as each driven port's set/reset words, one port after the
// other. After them comes the last step again, play::SPARE times: when it is played once, TIM5 has
// a fourth stream write 0 to TIM1's control register after the last step, and these go out until
// that is done. As no stream runs out of steps by then, the count of those missed stays exact.
uint32_t* const play_words = RINGS;  // play::WORDS of them
uint32_t play_steps = 0;  // 0: nothing loaded
uint32_t play_stride = 0;  // from one port's steps to the next's
bool play_timed = false;   // each step has a length of its own; the steps are then timed.h's parts
uint16_t* play_lengths = nullptr;  // of those, for the timer: a tick less
uint64_t play_ticks = 0;           // all of them together
uint32_t play_mask = 0;   // the driven inputs they were loaded for
uint32_t play_first = 0;  // the levels of the first step and of the last
uint32_t play_last = 0;
bool play_once = false;
bool play_done = false;
uint32_t zero[8] __attribute__((aligned(32))) = {};  // what stops TIM1, in a cache line of its own

uint32_t ring_steps = RING;  // the steps after which the streams begin again

bool sent_by_dma_alone() {
  return running.kind == pattern::Kind::Loop || running.kind == pattern::Kind::Play;
}

// The bits of ports D, E and B that carry the inputs of `w` (the INPUTS table above).
inline void port_bits(uint32_t w, uint32_t bits[PORT_COUNT]) {
  bits[0] = w & 0xFFFF;          // IN0-15 on PD0-15
  bits[1] = (w >> 16) & 0x03FF;  // IN16-25 on PE0-9
  bits[2] = (w >> 16) & 0xFC00;  // IN26-31 on PB10-15
}

uint32_t ports_driven() {
  uint32_t mask[PORT_COUNT];
  port_bits(driven, mask);
  return (mask[0] != 0) + (mask[1] != 0) + (mask[2] != 0);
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

// Compares each port's place with the steps the timer asked for. The two are known only within a
// ring, so what is missed beyond that between two looks is not counted.
void watch_loop(bool stopped = false) {
  noInterrupts();
  // the timer first: a stream that moves on meanwhile looks less far behind, never further
  for (uint8_t look = 0; look < (stopped ? 1 : 8); look++) {
    for (uint8_t p = 0; p < PORT_COUNT; p++) {
      if (!(TIM1->DIER & (TIM_DIER_CC1DE << p))) continue;  // not in use
      const uint32_t count = TIM5->CNT;
      const uint32_t sent = ring_steps - STREAMS[p]->NDTR;
      loop_steps += static_cast<uint32_t>(count - static_cast<uint32_t>(loop_steps));
      // TIM5 counts a step's end; the request comes one tick into the step, so one more is due
      const uint64_t due = loop_steps + (stopped && TIM1->CNT == 0 ? 0 : 1);
      const int32_t more = static_cast<int32_t>((due - sent - behind[p] + 8) % ring_steps) - 8;
      // While it runs, a few steps less than before is the time between the two readings.
      if (more > 0 || (stopped && behind[p] >= static_cast<uint32_t>(-more))) behind[p] += more;
      missed[p] = stopped ? behind[p] : behind[p] > ON_THE_WAY ? behind[p] - ON_THE_WAY : 0;
    }
    if (TIM1->DIER & TIM_DIER_UDE) {
      const uint32_t count = TIM5->CNT;
      const uint32_t sent = ring_steps - LENGTH_STREAM->NDTR;
      loop_steps += static_cast<uint32_t>(count - static_cast<uint32_t>(loop_steps));
      const uint32_t behind_now = static_cast<uint32_t>((loop_steps + ring_steps - sent) % ring_steps);
      // one is on its way now and then; none can be ahead, so close to a whole ring is the reading's order
      if ((stopped || behind_now > ON_THE_WAY) && behind_now < ring_steps - 8) lengths_behind = behind_now;
    }
  }
  interrupts();
}

uint32_t most_missed() {
  uint32_t most = 0;
  for (uint8_t p = 0; p < PORT_COUNT; p++) most = max(most, missed[p]);
  most = max(most, lengths_behind);
  return most;
}

// Stops the timer and the streams, which leaves the outputs at the last step sent.
void streams_stop() {
  TIM1->CR1 = 0;
  if (sent_by_dma_alone()) {
    delayMicroseconds(5);  // the last steps go out
    watch_loop(true);
    TIM5->CR1 = 0;
    TIM5->DIER = 0;
    DMA1_Stream3->CR = 0;
    LENGTH_STREAM->CR = 0;
  }
  TIM1->DIER = 0;
  HAL_NVIC_DisableIRQ(DMA1_Stream0_IRQn);
  for (uint8_t p = 0; p < PORT_COUNT; p++) {
    STREAMS[p]->CR = 0;
    while (STREAMS[p]->CR & DMA_SxCR_EN) {
    }
  }
  pattern_on = false;
}

void pattern_stop() {
  if (fast::sends != fast::Sends::Nothing) {
    fast::stop();
    levels = 0;
    write_levels();
  }
  if (!pattern_on) return;
  streams_stop();
  levels = 0;
  write_levels();
}

// Looks after a pattern the DMA sends on its own; called again and again.
void watch_streams() {
  if (!pattern_on || !sent_by_dma_alone()) return;
  if (TIM1->CR1 & TIM_CR1_CEN) {
    watch_loop();
    return;
  }
  play_done = true;  // only a signal played once stops itself
  streams_stop();
  levels = play_last;
  write_levels();
}

// TIM1's clock: the APB2 timers run at twice the bus clock when the bus is divided.
uint32_t timer_clock() {
  const uint32_t clock = HAL_RCC_GetPCLK2Freq();
  return (RCC->D2CFGR & RCC_D2CFGR_D2PPRE2) >= RCC_D2CFGR_D2PPRE2_DIV2 ? 2 * clock : clock;
}

// Starts the timer at `step_hz`, after 100 ms with every driven input low (or at the first of the
// steps to play), so that step 0 is the first edge a waiting checker sees. Returns the rate the timer really runs at.
double pattern_start(const pattern::Pattern& wanted) {
  pattern_stop();
  const bool play = wanted.kind == pattern::Kind::Play;
  levels = play ? play_first : 0;
  write_levels();
  delay(100);
  running = wanted;
  next_step = 0;
  late = 0;
  loop_steps = 0;
  play_done = false;
  const bool alone = sent_by_dma_alone();
  const bool once = play && play_once;
  const bool own_lengths = play && play_timed;
  const uint32_t stride = play ? play_stride : RING;  // from one port's steps to the next's
  ring_steps = !play ? RING : once ? play_steps + play::SPARE : play_steps;
  uint32_t* words = RINGS;
  uint32_t mask[PORT_COUNT];
  port_bits(driven, mask);
  uint32_t requests = 0;
  __HAL_RCC_D2SRAM1_CLK_ENABLE();
  if (!play) play_steps = 0;  // the ring overwrites them
  __HAL_RCC_DMA1_CLK_ENABLE();
  __HAL_RCC_DMA2_CLK_ENABLE();
  __HAL_RCC_TIM1_CLK_ENABLE();
  __HAL_RCC_TIM5_CLK_ENABLE();
  if (!play) {
    fill_half(0);
    fill_half(1);
  }
  DMA1->LIFCR = DMA2->LIFCR = 0x00000F7D;  // every flag of streams 0 and 1
  for (uint8_t p = 0; p < PORT_COUNT; p++) {
    behind[p] = missed[p] = lengths_behind = 0;
    // the DMA alone leaves out the ports without a driven input: the fewer, the faster the others go
    if (alone && mask[p] == 0) {
      if (!play) words += stride;
      continue;
    }
    requests |= TIM_DIER_CC1DE << p;
    MUXES[p]->CCR = REQUESTS[p];
    // Direct mode; the DMA alone reads its ring through the FIFO, a step at a time to keep it filled. Read
    // four at a time, all streams did so at the same step, when their FIFOs were empty, and port B was too
    // late for the next one.
    STREAMS[p]->FCR = alone ? DMA_SxFCR_DMDIS : 0;
    STREAMS[p]->PAR = reinterpret_cast<uint32_t>(&PORTS[p]->BSRR);
    STREAMS[p]->M0AR = reinterpret_cast<uint32_t>(words);
    STREAMS[p]->NDTR = ring_steps;
    words += stride;
    STREAMS[p]->CR = DMA_SxCR_PL | DMA_SxCR_MSIZE_1 | DMA_SxCR_PSIZE_1 | DMA_SxCR_MINC |
                     (once ? 0 : DMA_SxCR_CIRC) | DMA_SxCR_DIR_0 |
                     (p == 0 && !alone ? DMA_SxCR_HTIE | DMA_SxCR_TCIE : 0);
    STREAMS[p]->CR |= DMA_SxCR_EN;
  }
  HAL_NVIC_SetPriority(DMA1_Stream0_IRQn, 1, 0);
  if (!alone) HAL_NVIC_EnableIRQ(DMA1_Stream0_IRQn);
  const uint32_t clock = timer_clock();
  const uint32_t ticks = (clock + running.step_hz / 2) / running.step_hz;
  const uint32_t prescale = (ticks - 1) / 65536 + 1;
  const uint32_t period = ticks / prescale;
  TIM1->CR1 = 0;
  TIM1->CR2 = TIM_CR2_MMS_1;  // each update to TIM5
  TIM1->PSC = prescale - 1;
  TIM1->ARR = period - 1;
  TIM1->CCR1 = TIM1->CCR2 = TIM1->CCR3 = 1;
  if (own_lengths) {
    // The first length now, the second waits in the timer, and each step's end has the DMA write the one
    // after the next. So the DMA is a whole step ahead, and a late write shifts nothing.
    TIM1->PSC = 0;
    TIM1->ARR = play_lengths[0];
  }
  TIM1->EGR = TIM_EGR_UG;  // takes the prescaler
  TIM1->SR = 0;
  if (own_lengths) {
    TIM1->CR1 = TIM_CR1_ARPE;
    TIM1->ARR = play_lengths[1];
    requests |= TIM_DIER_UDE;
    LENGTH_MUX->CCR = DMA_REQUEST_TIM1_UP;
    LENGTH_STREAM->FCR = DMA_SxFCR_DMDIS;
    LENGTH_STREAM->PAR = reinterpret_cast<uint32_t>(&TIM1->ARR);
    LENGTH_STREAM->M0AR = reinterpret_cast<uint32_t>(&play_lengths[2]);
    LENGTH_STREAM->NDTR = ring_steps;
    LENGTH_STREAM->CR = DMA_SxCR_PL | DMA_SxCR_MSIZE_0 | DMA_SxCR_PSIZE_0 | DMA_SxCR_MINC |
                        (once ? 0 : DMA_SxCR_CIRC) | DMA_SxCR_DIR_0;
    LENGTH_STREAM->CR |= DMA_SxCR_EN;
  }
  TIM1->DIER = requests;
  if (alone) {
    TIM5->CR1 = 0;
    TIM5->PSC = 0;
    TIM5->ARR = 0xFFFFFFFFUL;
    TIM5->SMCR = 0;  // the first trigger input, TIM1's, as the clock
    TIM5->EGR = TIM_EGR_UG;
    TIM5->SMCR = TIM_SMCR_SMS_0 | TIM_SMCR_SMS_1 | TIM_SMCR_SMS_2;
    TIM5->CR1 = TIM_CR1_CEN;
    TIM5->CNT = 0;
    TIM5->CCR1 = play_steps;
    TIM5->SR = 0;
    if (once) {
      SCB_CleanDCache_by_Addr(zero, sizeof(zero));
      DMA1->LIFCR = 0x0F400000;  // every flag of stream 3
      DMAMUX1_Channel3->CCR = DMA_REQUEST_TIM5_CH1;
      DMA1_Stream3->FCR = 0;
      DMA1_Stream3->PAR = reinterpret_cast<uint32_t>(&TIM1->CR1);
      DMA1_Stream3->M0AR = reinterpret_cast<uint32_t>(zero);
      DMA1_Stream3->NDTR = 1;
      DMA1_Stream3->CR = DMA_SxCR_PL | DMA_SxCR_MSIZE_1 | DMA_SxCR_PSIZE_1 | DMA_SxCR_DIR_0;
      DMA1_Stream3->CR |= DMA_SxCR_EN;
    }
    TIM5->DIER = once ? TIM_DIER_CC1DE : 0;
  }
  pattern_on = true;
  TIM1->CR1 = TIM_CR1_CEN | (own_lengths ? TIM_CR1_ARPE : 0);  // no pin is given to the timer: it only asks the DMA
  return static_cast<double>(clock) / (static_cast<double>(prescale) * period);
}

void reply_pattern_status() {
  if (sent_by_dma_alone()) {
    watch_streams();
    const bool play = running.kind == pattern::Kind::Play;
    if (play_done) loop_steps = play_steps;
    char steps[24];
    const unsigned long millions = static_cast<unsigned long>(loop_steps / 1000000);
    const unsigned long rest = static_cast<unsigned long>(loop_steps % 1000000);
    if (millions) {
      snprintf(steps, sizeof(steps), "%lu%06lu", millions, rest);
    } else {
      snprintf(steps, sizeof(steps), "%lu", rest);
    }
    char lengths[24] = "";
    if (play && play_timed) {
      snprintf(lengths, sizeof(lengths), ", lengths %lu", static_cast<unsigned long>(lengths_behind));
    }
    reply("OK %s %s %s steps due, missed on port D %lu, E %lu, B %lu%s%s", play ? "PLAY" : "PAT",
          pattern_on ? "on" : play_done ? "done" : "off",
          steps, static_cast<unsigned long>(missed[0]), static_cast<unsigned long>(missed[1]),
          static_cast<unsigned long>(missed[2]), lengths,
          most_missed() ? play_timed && play ? ": the steps are too short" : ": the rate is too high" : "");
    return;
  }
  noInterrupts();
  const uint64_t computed = next_step;
  const uint32_t refills = late;
  interrupts();
  // the steps computed, which run up to one ring ahead of those sent
  reply("OK PAT %s %lu steps computed, %lu late refills", pattern_on ? "on" : "off",
        static_cast<unsigned long>(computed), static_cast<unsigned long>(refills));
}

void command_pattern(char** save) {
  const char* what = strtok_r(nullptr, " \t", save);
  if (what != nullptr && strcmp(what, "STOP") == 0) {
    pattern_stop();
    reply("OK");
    return;
  }
  if (what != nullptr && strcmp(what, "STATUS") == 0) {
    reply_pattern_status();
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
  } else if (known && strcmp(what, "loop") == 0) {
    wanted.kind = pattern::Kind::Loop;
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
  if (wanted.kind == pattern::Kind::Loop &&
      (rate_text == nullptr || *rate_end != '\0' || wanted.step_hz < LOOP_MIN_HZ ||
       wanted.step_hz > LOOP_MAX_HZ || timer_clock() % wanted.step_hz != 0 || seed_text == nullptr ||
       *seed_end != '\0')) {
    reply("ERR PAT loop needs 10000 to 30000000 steps a second, a divisor of %lu, and a start value",
          static_cast<unsigned long>(timer_clock()));
    return;
  }
  const bool loop = wanted.kind == pattern::Kind::Loop;
  if (!known || rate_text == nullptr || *rate_end != '\0' || wanted.step_hz < 10 ||
      (!loop && wanted.step_hz > 500000) || seed_text == nullptr || *seed_end != '\0') {
    reply("ERR PAT needs busy, slow, burst, one<n> or rare, then 10 to 500000 steps a second "
          "and a start value; or loop, STOP or STATUS");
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

// ---- the wires -------------------------------------------------------------------------

// What the board itself does to a line with no wire on it (../README.md): the light pulls IN19 low, and
// resistors hold IN2 (the card socket) and IN6 (the flash chip) high, IN6 too weakly for HELD.
constexpr uint32_t BOARD_HOLDS_LOW = 1UL << 19;
constexpr uint32_t BOARD_HOLDS_HIGH = 1UL << 2;
constexpr uint32_t BOARD_PULLS = BOARD_HOLDS_LOW | BOARD_HOLDS_HIGH | (1UL << 6);

uint32_t read_lines() {
  uint32_t port[PORT_COUNT];
  for (uint8_t p = 0; p < PORT_COUNT; p++) port[p] = PORTS[p]->IDR;
  return (port[0] & 0xFFFF) | (port[1] & 0x03FF) << 16 | (port[2] & 0xFC00) << 16;
}

// Pulls a line low, lets it go and says how long it stays low.
uint32_t rise_ns(uint8_t n) {
  const InputPin& input = INPUTS[n];
  const uint32_t bit = 1UL << input.bit;
  const uint32_t mode = 3UL << (input.bit * 2);
  digitalWrite(input.pin, LOW);
  pinMode(input.pin, OUTPUT);
  delayMicroseconds(20);
  const uint32_t per_us = SystemCoreClock / 1000000;
  noInterrupts();
  input.port->MODER &= ~mode;  // an input, without a pull
  const uint32_t from = DWT->CYCCNT;
  uint32_t cycles = 0;
  while (!(input.port->IDR & bit) && cycles < wires::LONGEST_NS / 1000 * per_us) cycles = DWT->CYCCNT - from;
  interrupts();
  pinMode(input.pin, INPUT);
  return cycles / per_us * 1000 + cycles % per_us * 1000 / per_us;
}

// The lines of `mask` that follow another one: each is driven alone, high against the others' pull-downs and
// then low against their pull-ups. A line the board itself holds is no witness of that level.
uint32_t find_shorts(uint32_t mask) {
  uint32_t shorts = 0;
  for (uint8_t high = 0; high < 2; high++) {
    const uint32_t pull = high ? INPUT_PULLDOWN : INPUT_PULLUP;
    const uint32_t witnesses = mask & ~(high ? BOARD_HOLDS_HIGH : BOARD_HOLDS_LOW);
    for (uint8_t n = 0; n < INPUT_COUNT; n++) {
      if (mask & (1UL << n)) pinMode(INPUTS[n].pin, pull);
    }
    delayMicroseconds(50);
    for (uint8_t n = 0; n < INPUT_COUNT; n++) {
      const uint32_t bit = 1UL << n;
      if (!(mask & bit)) continue;
      digitalWrite(INPUTS[n].pin, high ? HIGH : LOW);
      pinMode(INPUTS[n].pin, OUTPUT);
      set_edge(n);
      delayMicroseconds(50);
      const uint32_t followed = (high ? read_lines() : ~read_lines()) & witnesses & ~bit;
      if (followed) shorts |= followed | bit;
      pinMode(INPUTS[n].pin, pull);
      delayMicroseconds(50);
    }
    for (uint8_t n = 0; n < INPUT_COUNT; n++) {
      if (mask & (1UL << n)) pinMode(INPUTS[n].pin, INPUT);
    }
  }
  return shorts;
}

void command_wires(const char* what) {
  const bool times = what != nullptr && strcmp(what, "TIMES") == 0;
  if (what != nullptr && !times) {
    reply("ERR WIRES takes TIMES or nothing");
    return;
  }
  if (driven || dac_inputs) {
    reply("ERR WIRES needs the lines to itself; STOP first");
    return;
  }
  uint32_t held_low = 0;
  uint32_t held_high = 0;
  find_held(held_low, held_high);
  // never against another driver
  const uint32_t held = ((held_low & ~BOARD_HOLDS_LOW) | (held_high & ~BOARD_HOLDS_HIGH)) & present();
  const uint32_t mask = present() & ~held;
  uint32_t took[wires::LINES] = {};
  for (uint8_t n = 0; n < INPUT_COUNT; n++) {
    if (mask & (1UL << n)) took[n] = rise_ns(n);
  }
  const uint32_t shorts = find_shorts(mask);
  if (times) {
    char text[wires::LINES * 6 + 1];
    size_t at = 0;
    for (uint8_t n = 0; n < channels; n++) {
      if (!(mask & (1UL << n))) {
        at += snprintf(text + at, sizeof(text) - at, " -");
      } else if (took[n] >= wires::LONGEST_NS) {
        at += snprintf(text + at, sizeof(text) - at, " >");
      } else {
        const unsigned long tenths = took[n] / 100;
        at += snprintf(text + at, sizeof(text) - at, tenths < 1000 ? " %lu.%lu" : " %lu", tenths / 10, tenths % 10);
      }
    }
    reply("OK WIRES TIMES%s", text);
    return;
  }
  // only the DLA-32 Plus's inputs were measured
  const wires::Found found = wires::judge(took, mask, BOARD_PULLS, analyser == &ANALYSERS[0]);
  reply("OK WIRES connected %08lx open %08lx unsure %08lx held %08lx short %08lx",
        static_cast<unsigned long>(found.connected), static_cast<unsigned long>(found.open),
        static_cast<unsigned long>(found.unsure), static_cast<unsigned long>(held),
        static_cast<unsigned long>(shorts));
}

// ---- the button and the display --------------------------------------------------------

constexpr uint32_t BUTTON_STEPS_HZ = 100000;
constexpr uint32_t BUTTON_SEED = 1;
constexpr uint32_t DEBOUNCE_MS = 30;

const char* const KIND_NAMES[] = {"busy", "slow", "burst", "one", "rare", "loop", "play"};  // as in Kind
constexpr uint32_t FRAME_MS = 33;
uint32_t notice_until_ms = 0;  // the button's refusal stays on the display until then
const pattern::Kind BUTTON_KINDS[] = {pattern::Kind::Busy, pattern::Kind::Slow,
                                      pattern::Kind::Burst, pattern::Kind::Rare};
uint8_t button_at = 0;  // the next of BUTTON_KINDS; past the last one, off

void button_pressed() {
  if (!pattern_on) button_at = 0;  // a command may have ended the pattern
  if (button_at == sizeof(BUTTON_KINDS) / sizeof(BUTTON_KINDS[0])) {
    pattern_stop();
    set_driven(0);
    button_at = 0;
    return;
  }
  if (driven == 0) {
    const uint32_t mask = present() & ~dac_inputs;
    uint32_t low = 0;
    uint32_t high = 0;
    find_held(low, high);
    if (((low & ~BOARD_HOLDS_LOW) | (high & ~BOARD_HOLDS_HIGH)) & mask) {
      notice_until_ms = millis() + 5000;
      return;
    }
    set_driven(mask);
  }
  pattern_start({BUTTON_KINDS[button_at], BUTTON_STEPS_HZ, BUTTON_SEED, 0});
  button_at++;
}

void watch_button() {
  static bool down = false;
  static uint32_t since_ms = 0;
  const bool now_down = digitalRead(PIN_BUTTON) == HIGH;
  if (now_down == down) {
    since_ms = millis();
    return;
  }
  if (millis() - since_ms < DEBOUNCE_MS) return;
  down = now_down;
  if (down) button_pressed();
}

// Draws the board's state; screen::step sends it. `busy` is shown in place of the rest.
int8_t verdict = 0;  // face::State's
char verdict_note[12] = "";

void describe(const char* busy = nullptr) {
  face::State state = {};
  state.title = analyser->title;
  state.busy = busy;
  state.channels = channels;
  state.mind[0] = analyser->warning[0];
  state.mind[1] = analyser->warning[1];
  char name[12];
  if (pattern_on) {
    const char* kind = KIND_NAMES[static_cast<uint8_t>(running.kind)];
    if (running.kind == pattern::Kind::One) {
      snprintf(name, sizeof(name), "%s%u", kind, running.one);
    } else {
      snprintf(name, sizeof(name), "%s", running.kind == pattern::Kind::Play && play_timed ? "timed" : kind);
    }
    state.running = true;
    state.pattern = name;
    state.step_hz = running.step_hz;
    noInterrupts();
    state.late = sent_by_dma_alone() ? most_missed() : late;
    interrupts();
  }
  if (fast::sends != fast::Sends::Nothing) {
    const bool pulses = fast::sends == fast::Sends::Pulses;
    state.running = true;
    state.pattern = pulses ? "pulse" : "fast";
    state.step_hz = pulses ? timer_clock() / fast::pulse.period : fast::step_hz;
    state.late = pulses ? 0 : fast::too_late;
  }
  state.driven = driven;
  if (!driven && static_cast<int32_t>(notice_until_ms - millis()) > 0) {
    state.line_in_use = true;
  } else {
    notice_until_ms = millis();
  }
  state.level_mv = dac_inputs ? dac_mv : 0;
  state.verdict = verdict;
  state.note = verdict_note;
  state.jtag = jtag == Jtag::Off ? 0 : jtag == Jtag::Reset ? 1 : 2;
  for (uint8_t n = 0; n < pwm_in::COUNT; n++) {
    const pwm_in::Reading& in = pwm_in::readings[n];
    state.pwm[n] = {in.present, in.high, in.hz, in.duty};
  }
  state.ms = millis();
  screen::show(state);
}

// One row of the picture as the display has it, four hexadecimal digits a dot: a check without eyes.
void command_display_row(const char* which) {
  char* end = nullptr;
  const unsigned long row = which == nullptr ? face::HEIGHT : strtoul(which, &end, 10);
  if (row >= face::HEIGHT || end == which || *end != '\0') {
    reply("ERR DISP ROW needs a row, 0 to 79");
    return;
  }
  screen::finish();
  static char text[3 + face::WIDTH * 4 + 1] = "OK ";
  for (uint8_t x = 0; x < face::WIDTH; x++) snprintf(&text[3 + x * 4], 5, "%04x", screen::shown[row][x]);
  Serial.println(text);
}

void command_display_verdict(const char* how, const char* note) {
  const bool passed = how != nullptr && strcmp(how, "PASSED") == 0;
  const bool failed = how != nullptr && strcmp(how, "FAILED") == 0;
  if ((!passed && !failed && (how == nullptr || strcmp(how, "OFF") != 0)) ||
      (note != nullptr && strlen(note) >= sizeof(verdict_note))) {
    reply("ERR DISP VERDICT needs PASSED or FAILED and maybe a note of up to 11 characters, or OFF");
    return;
  }
  verdict = passed ? 1 : failed ? -1 : 0;
  snprintf(verdict_note, sizeof(verdict_note), "%s", note == nullptr ? "" : note);
  reply("OK");
}

void command_display(const char* what) {
  if (what != nullptr && strcmp(what, "OFF") == 0) {
    screen::off();
  } else if (what != nullptr && strcmp(what, "ON") == 0) {
    screen::on();
  } else if (what != nullptr && strcmp(what, "INVERT") == 0) {
    screen::inverted = !screen::inverted;
    screen::on();
  } else if (what != nullptr && strcmp(what, "TURN") == 0) {
    screen::turned = !screen::turned;
    screen::on();
  } else {
    reply("ERR DISP needs ON, OFF, INVERT, TURN, VERDICT and how it ended, or ROW and a number");
    return;
  }
  reply("OK");
}

void command_pwm() {
  char texts[pwm_in::COUNT][40];
  for (uint8_t n = 0; n < pwm_in::COUNT; n++) pwm_in::write(n, texts[n], sizeof(texts[n]));
  reply("OK PWM %s; %s; %s; %s", texts[0], texts[1], texts[2], texts[3]);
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

// What holds the TDI wire when the board does not drive it: its level against the chip's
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
    reply("ERR IN%ld is not driven by the board; name it in OUT first", n);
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
// times faster than clock_bit. TCK, TMS and TDI are bits 0, 4 and 5 of port C (the pins
// above); the upper half of the register clears a pin, the lower half sets it.
constexpr uint32_t FAST_TCK = 1UL << 0;
constexpr uint32_t FAST_TMS = 1UL << 4;
constexpr uint32_t FAST_TDI = 1UL << 5;
// Half a clock period, in turns of an empty loop. Tuned for about 1 MHz on the
// Nucleo's 550 MHz, so a little slower here; the reply of a load says what it really was.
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

// The linker puts the start values of the variables behind everything else in the flash: the file ends there.
extern "C" const uint8_t _sidata, _sdata, _edata;

void command_version() {
  const uint8_t* const program = reinterpret_cast<const uint8_t*>(FLASH_BASE);
  const size_t length = static_cast<size_t>(&_sidata - program) + static_cast<size_t>(&_edata - &_sdata);
  reply("OK VERSION %lu %08lx", static_cast<unsigned long>(length),
        static_cast<unsigned long>(crc32_of(program, length)));
}

bool read_bytes(uint8_t* into, size_t count) {
  uint32_t last = millis();
  for (size_t i = 0; i < count;) {
    loader::alive();  // a load may take longer than the watchdog waits; silence ends it below
    if (Serial.available() > 0) {
      into[i++] = static_cast<uint8_t>(Serial.read());
      last = millis();
    } else if (millis() - last > LOAD_SILENCE_MS) {
      return false;
    }
  }
  return true;
}

uint8_t block[LOAD_BLOCK + 4];
enum class Received : uint8_t { Good, Silence, Damaged };

// Reads `length` bytes and their CRC-32 into `block`.
Received read_block(size_t length) {
  if (!read_bytes(block, length + 4)) return Received::Silence;
  const uint32_t sent = block[length] | (block[length + 1] << 8) |
                        (static_cast<uint32_t>(block[length + 2]) << 16) |
                        (static_cast<uint32_t>(block[length + 3]) << 24);
  return crc32_of(block, length) == sent ? Received::Good : Received::Damaged;
}

// Throws away what the host still sends, so that the rest of a block is not read as commands.
void drain() {
  uint32_t last = millis();
  while (millis() - last < 500) {
    if (Serial.available() > 0) {
      Serial.read();
      last = millis();
    }
  }
}

// Leaves Shift-DR in the middle of the data and resets the port.
void abandon_load() {
  tap_reset();
  drain();
}

// Whether a block of a signal came right; says why not, and nothing is loaded then.
bool play_block_came(Received got, uint32_t done, uint32_t steps) {
  if (got == Received::Good) return true;
  drain();
  reply(got == Received::Silence
            ? "ERR no data for 3 s after %lu of %lu steps; nothing is loaded"
            : "ERR the block at step %lu of %lu arrived damaged (CRC); nothing is loaded",
        static_cast<unsigned long>(done), static_cast<unsigned long>(steps));
  return false;
}

// ---- pulses and steps too fast for the DMA ---------------------------------------------------------------------

void command_pulse(const char* rest) {
  const fast::Pulse wanted = fast::parse_pulse(rest);
  const bool on = fast::sends == fast::Sends::Pulses;
  if (wanted.ask == fast::PulseAsk::Status) {
    if (!on) {
      reply("OK PULSE off");
    } else {
      const bool done = fast::pulse.once && !(TIM15->CR1 & TIM_CR1_CEN) && !(TIM12->CR1 & TIM_CR1_CEN);
      reply("OK PULSE %s period %lu, high %lu and %lu ticks on %08lx", done ? "done" : "on",
            static_cast<unsigned long>(fast::pulse.period), static_cast<unsigned long>(fast::pulse.high[0]),
            static_cast<unsigned long>(fast::pulse.high[1]), static_cast<unsigned long>(fast::taken));
    }
    return;
  }
  if (wanted.ask == fast::PulseAsk::Stop) {
    if (on) pattern_stop();
    reply("OK");
    return;
  }
  if (wanted.ask == fast::PulseAsk::Wrong) {
    reply("ERR PULSE needs a period of 2 to 65536 ticks of 1/240 us and how many of them are high, for IN22 and "
          "IN31 maybe another number, and maybe ONCE; or STOP or STATUS");
    return;
  }
  if (!(driven & fast::PULSE_INPUTS)) {
    reply("ERR PULSE drives IN21, IN22, IN30 and IN31, those of them OUT named, and it named none");
    return;
  }
  if (fast::shortest(wanted) < fast::SHORTEST[edges]) {
    reply("ERR a level of %lu ticks does not leave the pin at EDGES %u, which needs %lu; EDGES 1 needs 3, EDGES 2 "
          "and 3 need 1", static_cast<unsigned long>(fast::shortest(wanted)), edges,
          static_cast<unsigned long>(fast::SHORTEST[edges]));
    return;
  }
  pattern_stop();
  levels = 0;
  write_levels();
  fast::start_pulses(wanted, driven);
  reply("OK PULSE period %lu, high %lu and %lu ticks on %08lx, %s", static_cast<unsigned long>(wanted.period),
        static_cast<unsigned long>(wanted.high[0]), static_cast<unsigned long>(wanted.high[1]),
        static_cast<unsigned long>(fast::taken), wanted.once ? "once" : "again and again");
}

void command_fast_load(uint32_t count) {
  pattern_stop();
  fast::step_count = 0;
  describe("Loading");
  screen::finish();
  reply("OK FAST READY %u", LOAD_BLOCK);
  for (uint32_t done = 0; done < count;) {
    const uint32_t now = min(count - done, static_cast<uint32_t>(LOAD_BLOCK / 4));
    if (!play_block_came(read_block(now * 4), done, count)) return;
    for (uint32_t i = 0; i < now; i++) {
      uint32_t word = 0;
      memcpy(&word, &block[i * 4], 4);
      fast::steps[done + i] = fast::packed(word);
    }
    done += now;
    reply("OK BLOCK %lu", static_cast<unsigned long>(done));
  }
  fast::step_count = count;
  reply("OK FAST LOAD %lu steps", static_cast<unsigned long>(count));
}

void command_fast(const char* rest) {
  const play::Word first = play::next_word(rest);
  const play::Word second = play::next_word(rest);
  const bool more = play::next_word(rest).length > 0;
  const bool on = fast::sends == fast::Sends::Steps;
  if (second.length == 0 && play::is(first, "STATUS")) {
    if (!on) {
      reply("OK FAST off");
      return;
    }
    const bool right = fast::runs_right();
    fast::watch();
    reply("OK FAST on %lu steps at %lu a second on %08lx, %lu times too late%s",
          static_cast<unsigned long>(fast::step_count), static_cast<unsigned long>(fast::step_hz),
          static_cast<unsigned long>(fast::taken), static_cast<unsigned long>(fast::too_late),
          right ? "" : ", and the clock is wrong");
    return;
  }
  if (second.length == 0 && play::is(first, "STOP")) {
    if (on) pattern_stop();
    reply("OK");
    return;
  }
  if (play::is(first, "LOAD") && !more) {
    const uint32_t count = play::number(second);
    if (fast::right_steps(count)) {
      command_fast_load(count);
    } else {
      reply("ERR FAST LOAD needs a number of steps from 64 to 4092, a multiple of 4");
    }
    return;
  }
  const uint32_t hz = play::number(first);
  const bool count = play::is(second, "COUNT");
  if (more || hz < fast::MIN_HZ || hz > fast::MAX_HZ || (second.length > 0 && !count)) {
    reply("ERR FAST needs 2000000 to 133333333 steps a second and maybe COUNT; or LOAD <steps>, STOP or STATUS");
    return;
  }
  if (!(driven & fast::FAST_MASK)) {
    reply("ERR FAST drives IN3, 6, 10, 20, 21, 22, 26 and 27, those of them OUT named, and it named none");
    return;
  }
  const fast::Clock clock = fast::clock_for(hz);
  if (clock.hz() > fast::FASTEST[edges]) {
    reply("ERR steps this short get lost at the pin at EDGES %u, which takes %lu a second; EDGES 1 takes "
          "100000000, EDGES 2 and 3 all", edges, static_cast<unsigned long>(fast::FASTEST[edges]));
    return;
  }
  if (!count && fast::step_count == 0) {
    reply("ERR nothing is loaded; FAST LOAD first, or COUNT for a count on the eight outputs");
    return;
  }
  pattern_stop();
  levels = 0;
  write_levels();
  if (count) {
    fast::step_count = fast::MAX_STEPS;
    for (uint32_t i = 0; i < fast::MAX_STEPS; i++) fast::steps[i] = static_cast<uint8_t>(i);
  }
  if (!fast::start_steps(clock, driven)) {
    reply("ERR the display controller's clock does not run as it should; nothing is sent");
    return;
  }
  reply("OK FAST %lu steps at %lu a second on %08lx, again and again", static_cast<unsigned long>(fast::step_count),
        static_cast<unsigned long>(fast::step_hz), static_cast<unsigned long>(fast::taken));
}

void begin_play_load(uint32_t stride, bool with_lengths) {
  pattern_stop();
  play_steps = 0;
  play_stride = stride;
  play_timed = with_lengths;
  play_done = false;
  describe("Loading");  // nothing is drawn while it does
  screen::finish();
  reply("OK PLAY READY %u", LOAD_BLOCK);
  __HAL_RCC_D2SRAM1_CLK_ENABLE();
  __HAL_RCC_D2SRAM2_CLK_ENABLE();
}

// Writes the step or part number `at` for each driven port.
void store_step(uint32_t at, uint32_t word, const uint32_t mask[PORT_COUNT]) {
  uint32_t bits[PORT_COUNT];
  port_bits(word, bits);
  uint32_t* to = &play_words[at];
  for (uint8_t p = 0; p < PORT_COUNT; p++) {
    if (mask[p] == 0) continue;
    *to = (bits[p] & mask[p]) | ((~bits[p] & mask[p]) << 16);
    to += play_stride;
  }
}

// Behind the last step come its levels again (play::SPARE); then the signal is ready.
void end_play_load(uint32_t steps, uint32_t word, const uint32_t mask[PORT_COUNT]) {
  for (uint32_t i = 0; i < play::SPARE; i++) store_step(steps + i, word, mask);
  SCB_CleanDCache_by_Addr(play_words, play::WORDS * sizeof(uint32_t));
  play_last = word & driven;
  play_steps = steps;
  play_mask = driven;
  levels = play_first;
  write_levels();
}

void command_play_load(uint32_t steps) {
  if (driven == 0) {
    reply("ERR PLAY drives the inputs OUT named, and none is named yet");
    return;
  }
  const uint32_t ports = ports_driven();
  const uint32_t most = play::most_steps(ports);
  if (steps > most) {
    reply("ERR PLAY LOAD takes at most %lu steps with %lu of the three ports driven",
          static_cast<unsigned long>(most), static_cast<unsigned long>(ports));
    return;
  }
  begin_play_load(steps + play::SPARE, false);
  uint32_t mask[PORT_COUNT];
  port_bits(driven, mask);
  uint32_t word = 0;
  for (uint32_t done = 0; done < steps;) {
    const uint32_t count = min(steps - done, static_cast<uint32_t>(LOAD_BLOCK / 4));
    const Received got = read_block(count * 4);
    if (!play_block_came(got, done, steps)) return;
    for (uint32_t i = 0; i < count; i++) {
      memcpy(&word, &block[i * 4], 4);
      if (done + i == 0) play_first = word & driven;
      store_step(done + i, word, mask);
    }
    done += count;
    reply("OK BLOCK %lu", static_cast<unsigned long>(done));
  }
  end_play_load(steps, word, mask);
  reply("OK PLAY LOAD %lu steps on %08lx", static_cast<unsigned long>(steps),
        static_cast<unsigned long>(driven));
}

// Steps with their own lengths. What does not fit or is wrong is found on the way, as only the data says how many
// parts the steps become.
void command_timed_load(uint32_t steps) {
  if (driven == 0) {
    reply("ERR PLAY drives the inputs OUT named, and none is named yet");
    return;
  }
  const uint32_t ports = ports_driven();
  const uint32_t most = timed::most_parts(ports);
  if (steps > most) {
    reply("ERR PLAY TIMED LOAD takes at most %lu steps with %lu of the three ports driven",
          static_cast<unsigned long>(most), static_cast<unsigned long>(ports));
    return;
  }
  begin_play_load(timed::stride(ports), true);
  play_lengths = reinterpret_cast<uint16_t*>(play_words + ports * play_stride);
  play_ticks = 0;
  uint32_t mask[PORT_COUNT];
  port_bits(driven, mask);
  uint32_t word = 0;
  uint32_t parts = 0;
  for (uint32_t done = 0; done < steps;) {
    const uint32_t count = min(steps - done, static_cast<uint32_t>(LOAD_BLOCK / timed::STEP_BYTES));
    if (!play_block_came(read_block(count * timed::STEP_BYTES), done, steps)) return;
    for (uint32_t i = 0; i < count; i++) {
      uint32_t length = 0;
      memcpy(&word, &block[i * timed::STEP_BYTES], 4);
      memcpy(&length, &block[i * timed::STEP_BYTES + 4], 4);
      if (!timed::right_length(length)) {
        reply("ERR step %lu has the length %08lx; 20 to 16777215 ticks of 1/240 us, the upper 8 bits 0. "
              "Nothing is loaded", static_cast<unsigned long>(done + i), static_cast<unsigned long>(length));
        return;
      }
      if (done + i == 0) play_first = word & driven;
      const uint32_t more = timed::parts_of(length);
      if (parts + more > most) {
        reply("ERR no room from step %lu on: a step takes a part for each 273 us begun, and %lu fit. "
              "Nothing is loaded", static_cast<unsigned long>(done + i), static_cast<unsigned long>(most));
        return;
      }
      for (uint32_t part = 0; part < more; part++, parts++) {
        store_step(parts, word, mask);
        play_lengths[parts] = static_cast<uint16_t>(timed::part_ticks(length, part) - 1);
      }
      play_ticks += length;
    }
    done += count;
    if (done == steps && parts < timed::MIN_PARTS) {
      reply("ERR PLAY TIMED needs %lu parts or more, and these are %lu. Nothing is loaded",
            static_cast<unsigned long>(timed::MIN_PARTS), static_cast<unsigned long>(parts));
      return;
    }
    reply("OK BLOCK %lu", static_cast<unsigned long>(done));
  }
  // the lengths are read from the third on: a loop finds its first two behind the last
  for (uint32_t i = 0; i < play::SPARE; i++) play_lengths[parts + i] = play_lengths[i < 2 ? i : 0];
  end_play_load(parts, word, mask);
  reply("OK PLAY TIMED LOAD %lu steps in %lu parts, %lu us on %08lx", static_cast<unsigned long>(steps),
        static_cast<unsigned long>(parts), static_cast<unsigned long>(play_ticks / (timer_clock() / 1000000)),
        static_cast<unsigned long>(driven));
}

// `rest` is the line behind the words PLAY TIMED.
void command_timed(const char* rest) {
  const timed::Command command = timed::parse(rest);
  if (command.ask == timed::Ask::Load) {
    command_timed_load(command.steps);
    return;
  }
  if (command.ask == timed::Ask::Wrong) {
    reply("ERR PLAY TIMED takes LOAD and the number of steps that follow, LOOP or nothing");
    return;
  }
  if (play_steps == 0 || !play_timed || play_mask != driven) {
    reply("ERR no steps with lengths are loaded for the inputs OUT names; PLAY TIMED LOAD first");
    return;
  }
  play_once = !command.loop;
  // the display shows how many steps a second it is on average
  const uint32_t mean_hz = static_cast<uint32_t>(static_cast<uint64_t>(timer_clock()) * play_steps / play_ticks);
  pattern_start({pattern::Kind::Play, max(mean_hz, 1UL), 0, 0});
  reply("OK PLAY TIMED %lu parts, %lu us on %08lx, %s", static_cast<unsigned long>(play_steps),
        static_cast<unsigned long>(play_ticks / (timer_clock() / 1000000)), static_cast<unsigned long>(driven),
        play_once ? "once" : "again and again");
}

// `rest` is the line behind the word PLAY.
void command_play(const char* rest) {
  const char* behind_first = rest;
  if (rest != nullptr && play::is(play::next_word(behind_first), "TIMED")) {
    command_timed(behind_first);
    return;
  }
  const play::Command command = play::parse(rest, timer_clock());
  switch (command.ask) {
    case play::Ask::Stop:
      pattern_stop();
      reply("OK");
      return;
    case play::Ask::Status:
      reply_pattern_status();
      return;
    case play::Ask::Load:
      command_play_load(command.number);
      return;
    case play::Ask::WrongSteps:
      reply("ERR PLAY LOAD needs the number of steps that follow, a multiple of 4");
      return;
    case play::Ask::WrongPlay:
      reply("ERR PLAY needs 10000 to 30000000 steps a second, a divisor of %lu, and LOOP or nothing; or "
            "LOAD, STOP or STATUS",
            static_cast<unsigned long>(timer_clock()));
      return;
    case play::Ask::Play:
      break;
  }
  if (play_steps != 0 && play_timed) {
    reply("ERR the steps loaded have their own lengths; PLAY TIMED sends them");
    return;
  }
  if (play_steps == 0 || play_mask != driven) {
    reply(play_steps == 0 ? "ERR nothing is loaded, or a PAT overwrote it; PLAY LOAD first"
                          : "ERR the steps were loaded for other inputs than OUT names now; load again");
    return;
  }
  play_once = !command.loop;
  pattern_start({pattern::Kind::Play, command.number, 0, 0});
  reply("OK PLAY %lu steps at %lu a second on %08lx, %s", static_cast<unsigned long>(play_steps),
        static_cast<unsigned long>(command.number), static_cast<unsigned long>(driven),
        play_once ? "once" : "again and again");
}

void command_jtag_load(uint32_t total, bool slow) {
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
  describe("Loading");  // nothing is drawn while it does
  screen::finish();
  clock_bit(true, true);   // Select-DR-Scan
  clock_bit(false, true);  // Capture-DR
  clock_bit(false, true);  // Shift-DR; the clock now rests here between blocks
  reply("OK LOAD READY %u", LOAD_BLOCK);

  uint32_t done = 0;
  uint32_t shifting_us = 0;
  while (done < total) {
    const uint32_t remaining = total - done;
    const size_t length = remaining < LOAD_BLOCK ? remaining : LOAD_BLOCK;
    const Received got = read_block(length);
    if (got == Received::Silence) {
      abandon_load();
      reply("ERR no data for 3 s after %lu of %lu bytes. The FPGA has no design now",
            static_cast<unsigned long>(done), static_cast<unsigned long>(total));
      return;
    }
    if (got == Received::Damaged) {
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

// Another analyser may have other limits, so nothing stays driven across the change.
void command_analyser(const char* name, const char* channels_text) {
  if (name != nullptr) {
    const Analyser* wanted = nullptr;
    for (const Analyser& one : ANALYSERS) {
      if (strcmp(name, one.name) == 0) wanted = &one;
    }
    char* end = nullptr;
    const unsigned long count = channels_text != nullptr ? strtoul(channels_text, &end, 10)
                                : wanted != nullptr      ? wanted->channels
                                                         : 0;
    if (wanted == nullptr || (end != nullptr && *end != '\0') || count > wanted->channels ||
        (count != 8 && count != 16 && count != 32)) {
      reply("ERR ANALYSER needs DLA32, DLA16, WEACT or OTHER, and 8, 16 or 32 channels if not all");
      return;
    }
    pattern_stop();
    set_driven(0);
    dac_off();
    analyser = wanted;
    channels = static_cast<uint8_t>(count);
  }
  reply("OK ANALYSER %s %u: %s", analyser->name, channels, analyser->mind);
}

void handle(char* text) {
  char* save = nullptr;
  const char* word = strtok_r(text, " \t", &save);
  if (word == nullptr) return;

  if (strcmp(word, "PING") == 0) {
    reply("OK PONG %lu", static_cast<unsigned long>(millis()));
  } else if (strcmp(word, "ID") == 0) {
    reply("OK LOGICA-BENCH 2 WEACT-H743VI");
  } else if (strcmp(word, "VERSION") == 0) {
    command_version();
  } else if (strcmp(word, "ANALYSER") == 0) {
    const char* name = strtok_r(nullptr, " \t", &save);
    command_analyser(name, strtok_r(nullptr, " \t", &save));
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
    jtag_used_ms = millis();
  } else if (strcmp(word, "OUT") == 0) {
    uint32_t mask = 0;
    if (!parse_hex32(strtok_r(nullptr, " \t", &save), &mask)) {
      reply("ERR OUT needs up to 8 hex digits; bit n = INn");
      return;
    }
    if (mask & ~present()) {
      reply("ERR OUT %08lx names inputs the analyser does not have: it is %s with %u channels "
            "(ANALYSER)",
            static_cast<unsigned long>(mask), analyser->name, channels);
      return;
    }
    if (mask & dac_inputs) {
      reply("ERR the analogue level is on, and it is wired to %08lx; DAC OFF first",
            static_cast<unsigned long>(dac_inputs));
      return;
    }
    if ((mask & ~driven & CARD_SWITCH_INPUT) && card_switch_closed()) {
      reply("ERR something ties IN4's pin PD4 low, maybe the card socket's switch through SB2 "
            "(README.md); nothing was changed. OUT without bit 4 works");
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
      reply("ERR IN%ld is not driven by the board; name it in OUT first", n);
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
      reply("ERR SETM %08lx asks for inputs the board does not drive (driven: %08lx)",
            static_cast<unsigned long>(mask), static_cast<unsigned long>(driven));
      return;
    }
    pattern_stop();
    levels = mask;
    write_levels();
    reply("OK");
  } else if (strcmp(word, "PAT") == 0) {
    command_pattern(&save);
  } else if (strcmp(word, "PLAY") == 0) {
    command_play(save);
  } else if (strcmp(word, "PULSE") == 0) {
    command_pulse(save);
  } else if (strcmp(word, "FAST") == 0) {
    command_fast(save);
  } else if (strcmp(word, "ALL0") == 0) {
    pattern_stop();
    levels = 0;
    write_levels();
    reply("OK");
  } else if (strcmp(word, "DAC") == 0) {
    const char* level = strtok_r(nullptr, " \t", &save);
    command_dac(level, strtok_r(nullptr, " \t", &save));
  } else if (strcmp(word, "LEVEL") == 0) {
    const char* level = strtok_r(nullptr, " \t", &save);
    command_level(level, strtok_r(nullptr, " \t", &save));
  } else if (strcmp(word, "PWM") == 0) {
    command_pwm();
  } else if (strcmp(word, "EDGES") == 0) {
    const char* how = strtok_r(nullptr, " \t", &save);
    if (how != nullptr && (how[0] < '0' || how[0] > '3' || how[1] != '\0')) {
      reply("ERR EDGES needs 0 (soft) to 3 (sharp), or nothing to ask");
    } else if (how != nullptr && fast::sends != fast::Sends::Nothing) {
      reply("ERR EDGES while PULSE or FAST sends; stop it first, as the shortest level depends on it");
    } else {
      if (how != nullptr) edges = how[0] - '0';
      for (uint8_t n = 0; n < INPUT_COUNT; n++) set_edge(n);
      reply("OK EDGES %u", edges);
    }
  } else if (strcmp(word, "DISP") == 0) {
    const char* what = strtok_r(nullptr, " \t", &save);
    if (what != nullptr && strcmp(what, "ROW") == 0) {
      command_display_row(strtok_r(nullptr, " \t", &save));
    } else if (what != nullptr && strcmp(what, "VERDICT") == 0) {
      const char* how = strtok_r(nullptr, " \t", &save);
      command_display_verdict(how, strtok_r(nullptr, " \t", &save));
    } else {
      command_display(what);
    }
  } else if (strcmp(word, "HELD") == 0) {
    command_held();
  } else if (strcmp(word, "WIRES") == 0) {
    command_wires(strtok_r(nullptr, " \t", &save));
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
  } else if (strcmp(word, "BOOTLOADER") == 0) {
    pattern_stop();
    set_driven(0);
    dac_off();
    jtag_off();
    reply("OK the chip's loader comes next; this port goes away");
    delay(100);  // the answer leaves first
    loader::restart_into();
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
  digitalWrite(PIN_SPI_FLASH_CLOCK, LOW);
  pinMode(PIN_SPI_FLASH_CLOCK, OUTPUT);
  digitalWrite(PIN_QSPI_FLASH_CLOCK, LOW);
  pinMode(PIN_QSPI_FLASH_CLOCK, OUTPUT);
  pinMode(PIN_QSPI_FLASH_SELECT, INPUT_PULLUP);
  pinMode(PIN_BUTTON, INPUT_PULLDOWN);
  pwm_in::set_up();
  screen::set_up();
  Serial.begin(921600);  // over USB the rate means nothing
  screen::on();
}

void loop() {
  loader::alive();
  // an idle port is let go, so that nothing pulls on an analyser that is not being looked at
  if (jtag != Jtag::Off && millis() - jtag_used_ms > JTAG_IDLE_MS) jtag_off();
  watch_button();
  pwm_in::step();
  watch_streams();
  fast::watch();
  static uint32_t described_ms = 0;
  if (millis() - described_ms >= FRAME_MS && screen::ready()) {
    described_ms = millis();
    describe();
  }
  screen::step();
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
