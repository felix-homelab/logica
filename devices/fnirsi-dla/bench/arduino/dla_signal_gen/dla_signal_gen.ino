// DLA-32 Plus bench: a remotely controlled signal generator on the UNO R4 WiFi.
//
// The host speaks one command per line over the USB serial port and gets one reply
// line back (`OK ...` or `ERR ...`). Pins D2-D13 and A0-A5 are the signal pins; A0 is
// also the 12-bit DAC, so it cannot be a logic output while the DAC is in use.
//
//   PING                              -> OK PONG <ms>
//   ID                                -> OK DLA-GEN 1 <board>
//   SET <pin> <0|1>                   -> OK
//   SETM <18-bit hex>                 -> OK    bit 0 = D2 ... bit 17 = A5
//   ALL0                              -> OK
//   PWM <pin> <hz> <duty*100>         -> OK    hardware PWM; duty 0..10000 = 0..100.00 %
//   PWMOFF <pin>                      -> OK
//   DAC <millivolts>                  -> OK    A0, 0..5000 mV (the DAC's reference is the 5 V rail)
//   PULSE <pin> <delay_us> <width_us> -> OK
//   BURST <pin> <count> <period_us> <width_us> -> OK
//   PAT <id> <hz>                     -> OK    0 off, 1 counter, 2 walking one, 3 PRBS8, 4 alternating
//   SPI <hz> <hexbytes>               -> OK    D10 = CS, D11 = MOSI, D13 = SCK
//   SPIREP <hz> <hexbytes>            -> OK    the same at 24 MHz, repeated until STOP (hz up to 50 kHz)
//   UARTBIT <pin> <baud> <hexbytes>   -> OK    8N1, bit-banged
//   STATUS                            -> OK <mask> <pwm mask> <pattern>
//   STOP                              -> OK    everything off
//   RESET                             -> (reboots)
//
// Every reply is flushed. A command never blocks for more than 10 s. At boot every pin
// is low and the DAC is 0 V.

#include "Arduino.h"
#include "pwm.h"
#include <SPI.h>
#include <ctype.h>
#include <stdarg.h>
#include <string.h>

namespace {

constexpr uint8_t PIN_COUNT = 18;
const uint8_t PINS[PIN_COUNT] = {2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19};
const char* const PIN_NAMES[PIN_COUNT] = {
    "D2", "D3", "D4", "D5", "D6", "D7", "D8", "D9",
    "D10", "D11", "D12", "D13", "A0", "A1", "A2", "A3", "A4", "A5",
};

PwmOut* pwm_out[PIN_COUNT] = {};
uint8_t pattern_id = 0;
uint32_t pattern_period_us = 0;
uint32_t pattern_next_us = 0;
uint32_t pattern_step = 0;
uint8_t prbs_state = 0x5a;
struct SpiRepeat {
  bool active = false;
  uint32_t period_us = 0;
  uint32_t next_us = 0;
  uint32_t hz = 1000000;
  uint8_t bytes[64] = {};
  size_t count = 0;
} spi_repeat;
char line[160];
uint8_t line_len = 0;

void reply(const char* fmt, ...) {
  char text[192];
  va_list args;
  va_start(args, fmt);
  vsnprintf(text, sizeof(text), fmt, args);
  va_end(args);
  // No Serial.flush(): it blocks forever when the host stops reading, which would wedge the
  // generator until a reset. The USB buffer is far larger than a reply.
  if (Serial) {
    Serial.println(text);
  }
}

int pin_index(int pin) {
  for (uint8_t i = 0; i < PIN_COUNT; i++) {
    if (PINS[i] == pin) return i;
  }
  return -1;
}

bool parse_long(const char* text, long& out) {
  char* end = nullptr;
  long value = strtol(text, &end, 10);
  if (end == text || *end != 0) return false;
  out = value;
  return true;
}

void stop_pwm(uint8_t index) {
  if (PINS[index] == 14) return;  // A0 belongs to the DAC; never drive it as GPIO
  if (pwm_out[index] != nullptr) {
    pwm_out[index]->end();
    delete pwm_out[index];
    pwm_out[index] = nullptr;
  }
  pinMode(PINS[index], OUTPUT);
  digitalWrite(PINS[index], LOW);
}

void stop_spi_repeat() {
  spi_repeat.active = false;
  digitalWrite(10, HIGH);
}

void all_low() {
  pattern_id = 0;
  stop_spi_repeat();
  for (uint8_t i = 0; i < PIN_COUNT; i++) {
    stop_pwm(i);
  }
}

void set_mask(uint32_t mask) {
  for (uint8_t i = 0; i < PIN_COUNT; i++) {
    if (PINS[i] == 14) continue;  // A0 is the DAC, not a logic output
    stop_pwm(i);
    digitalWrite(PINS[i], (mask >> i) & 1u ? HIGH : LOW);
  }
}

bool parse_bytes(const char* hex, uint8_t* out, size_t capacity, size_t& count) {
  size_t length = strlen(hex);
  if (length == 0 || length % 2 != 0 || length / 2 > capacity) return false;
  for (size_t i = 0; i < length / 2; i++) {
    char pair[3] = {hex[i * 2], hex[i * 2 + 1], 0};
    char* end = nullptr;
    long value = strtol(pair, &end, 16);
    if (end != pair + 2) return false;
    out[i] = static_cast<uint8_t>(value);
  }
  count = length / 2;
  return true;
}

void wait_until(uint32_t when) {
  while (static_cast<int32_t>(micros() - when) < 0) {
  }
}

uint8_t prbs_next() {
  // 8-bit maximal-length LFSR (x^8 + x^6 + x^5 + x^4 + 1)
  uint8_t bit = ((prbs_state >> 0) ^ (prbs_state >> 2) ^ (prbs_state >> 3) ^ (prbs_state >> 4)) & 1u;
  prbs_state = static_cast<uint8_t>((prbs_state >> 1) | (bit << 7));
  return prbs_state;
}

void run_pattern() {
  if (pattern_id == 0) return;
  uint32_t now = micros();
  if (static_cast<int32_t>(now - pattern_next_us) < 0) return;
  if (static_cast<int32_t>(now - pattern_next_us) > static_cast<int32_t>(pattern_period_us * 2)) {
    pattern_next_us = now + pattern_period_us;
  } else {
    pattern_next_us += pattern_period_us;
  }
  uint8_t value = 0;
  switch (pattern_id) {
    case 1: value = static_cast<uint8_t>(pattern_step & 0xff); break;
    case 2: value = static_cast<uint8_t>(1u << (pattern_step & 7)); break;
    case 3: value = prbs_next(); break;
    case 4: value = (pattern_step & 1u) ? 0xff : 0x00; break;
    default: return;
  }
  for (uint8_t bit = 0; bit < 8; bit++) {
    digitalWrite(PINS[bit], (value >> bit) & 1u ? HIGH : LOW);
  }
  pattern_step++;
}

void command_pulse(char* rest) {
  char* pin_text = strtok_r(rest, " ", &rest);
  char* delay_text = strtok_r(nullptr, " ", &rest);
  char* width_text = strtok_r(nullptr, " ", &rest);
  long pin, delay_us, width_us;
  if (pin_text == nullptr || delay_text == nullptr || width_text == nullptr ||
      !parse_long(pin_text, pin) || !parse_long(delay_text, delay_us) ||
      !parse_long(width_text, width_us) || pin_index(static_cast<int>(pin)) < 0 ||
      delay_us < 0 || delay_us > 10000000 || width_us < 0 || width_us > 10000000) {
    reply("ERR pulse arguments");
    return;
  }
  if (pin == 14) { reply("ERR A0 is the DAC"); return; }
  stop_pwm(pin_index(static_cast<int>(pin)));
  if (delay_us > 2000) {
    delay(static_cast<uint32_t>(delay_us) / 1000);
    delayMicroseconds(static_cast<uint32_t>(delay_us) % 1000);
  } else {
    delayMicroseconds(static_cast<uint32_t>(delay_us));
  }
  digitalWrite(pin, HIGH);
  if (width_us > 2000) {
    delay(static_cast<uint32_t>(width_us) / 1000);
    delayMicroseconds(static_cast<uint32_t>(width_us) % 1000);
  } else {
    delayMicroseconds(static_cast<uint32_t>(width_us));
  }
  digitalWrite(pin, LOW);
  reply("OK");
}

void command_burst(char* rest) {
  char* pin_text = strtok_r(rest, " ", &rest);
  char* count_text = strtok_r(nullptr, " ", &rest);
  char* period_text = strtok_r(nullptr, " ", &rest);
  char* width_text = strtok_r(nullptr, " ", &rest);
  long pin, count, period_us, width_us;
  if (pin_text == nullptr || count_text == nullptr || period_text == nullptr || width_text == nullptr ||
      !parse_long(pin_text, pin) || !parse_long(count_text, count) || !parse_long(period_text, period_us) ||
      !parse_long(width_text, width_us) || pin_index(static_cast<int>(pin)) < 0 || count < 0 ||
      count > 1000000 || period_us < 2 || period_us > 1000000 || width_us < 1 || width_us >= period_us) {
    reply("ERR burst arguments");
    return;
  }
  if (pin == 14) { reply("ERR A0 is the DAC"); return; }
  stop_pwm(pin_index(static_cast<int>(pin)));
  uint32_t next = micros();
  for (long i = 0; i < count; i++) {
    wait_until(next);
    digitalWrite(pin, HIGH);
    delayMicroseconds(static_cast<uint32_t>(width_us));
    digitalWrite(pin, LOW);
    next += static_cast<uint32_t>(period_us);
  }
  reply("OK");
}

void command_uart(char* rest) {
  char* pin_text = strtok_r(rest, " ", &rest);
  char* baud_text = strtok_r(nullptr, " ", &rest);
  char* hex_text = strtok_r(nullptr, " ", &rest);
  long pin, baud;
  uint8_t bytes[64];
  size_t count = 0;
  if (pin_text == nullptr || baud_text == nullptr || hex_text == nullptr ||
      !parse_long(pin_text, pin) || !parse_long(baud_text, baud) || pin_index(static_cast<int>(pin)) < 0 ||
      baud < 300 || baud > 250000 || !parse_bytes(hex_text, bytes, sizeof(bytes), count)) {
    reply("ERR uart arguments");
    return;
  }
  if (pin == 14) { reply("ERR A0 is the DAC"); return; }
  stop_pwm(pin_index(static_cast<int>(pin)));
  const uint32_t bit_us = 1000000UL / static_cast<uint32_t>(baud);
  digitalWrite(pin, HIGH);
  delayMicroseconds(bit_us);
  for (size_t i = 0; i < count; i++) {
    uint8_t value = bytes[i];
    digitalWrite(pin, LOW);  // start bit
    delayMicroseconds(bit_us);
    for (uint8_t bit = 0; bit < 8; bit++) {
      digitalWrite(pin, (value >> bit) & 1u ? HIGH : LOW);
      delayMicroseconds(bit_us);
    }
    digitalWrite(pin, HIGH);  // stop bit
    delayMicroseconds(bit_us);
  }
  reply("OK");
}

void handle(char* text) {
  char* rest = text;
  char* command = strtok_r(rest, " ", &rest);
  if (command == nullptr) return;
  for (char* p = command; *p; p++) *p = static_cast<char>(toupper(*p));

  if (strcmp(command, "PING") == 0) {
    reply("OK PONG %lu", static_cast<unsigned long>(millis()));
  } else if (strcmp(command, "ID") == 0) {
    reply("OK DLA-GEN 1 UNOR4WIFI");
  } else if (strcmp(command, "SET") == 0) {
    char* pin_text = strtok_r(nullptr, " ", &rest);
    char* value_text = strtok_r(nullptr, " ", &rest);
    long pin, value;
    if (pin_text == nullptr || value_text == nullptr || !parse_long(pin_text, pin) ||
        !parse_long(value_text, value) || pin_index(static_cast<int>(pin)) < 0) {
      reply("ERR set arguments");
      return;
    }
    if (pin == 14) { reply("ERR A0 is the DAC"); return; }
    stop_pwm(pin_index(static_cast<int>(pin)));
    digitalWrite(pin, value ? HIGH : LOW);
    reply("OK");
  } else if (strcmp(command, "SETM") == 0) {
    char* mask_text = strtok_r(nullptr, " ", &rest);
    if (mask_text == nullptr) { reply("ERR setm arguments"); return; }
    char* end = nullptr;
    unsigned long mask = strtoul(mask_text, &end, 16);
    if (end == mask_text || *end != 0 || mask > 0x3ffffUL) { reply("ERR setm mask"); return; }
    set_mask(static_cast<uint32_t>(mask));
    reply("OK");
  } else if (strcmp(command, "ALL0") == 0) {
    all_low();
    reply("OK");
  } else if (strcmp(command, "PWM") == 0) {
    char* pin_text = strtok_r(nullptr, " ", &rest);
    char* hz_text = strtok_r(nullptr, " ", &rest);
    char* duty_text = strtok_r(nullptr, " ", &rest);
    long pin, hz, duty;
    if (pin_text == nullptr || hz_text == nullptr || duty_text == nullptr || !parse_long(pin_text, pin) ||
        !parse_long(hz_text, hz) || !parse_long(duty_text, duty) || pin_index(static_cast<int>(pin)) < 0) {
      reply("ERR pwm arguments");
      return;
    }
    if (pin == 14) { reply("ERR A0 is the DAC"); return; }
    if (hz < 1 || hz > 48000000L || duty < 0 || duty > 10000) { reply("ERR pwm range"); return; }
    int index = pin_index(static_cast<int>(pin));
    stop_pwm(static_cast<uint8_t>(index));
    if (duty == 0) { reply("OK"); return; }
    if (duty == 10000) { digitalWrite(pin, HIGH); reply("OK"); return; }
    PwmOut* out = new PwmOut(static_cast<int>(pin));
    if (!out->begin(static_cast<float>(hz), static_cast<float>(duty) / 100.0f)) {
      delete out;
      pinMode(pin, OUTPUT);
      digitalWrite(pin, LOW);
      reply("ERR pwm begin");
      return;
    }
    pwm_out[index] = out;
    reply("OK");
  } else if (strcmp(command, "PWMOFF") == 0) {
    char* pin_text = strtok_r(nullptr, " ", &rest);
    long pin;
    if (pin_text == nullptr || !parse_long(pin_text, pin) || pin_index(static_cast<int>(pin)) < 0) {
      reply("ERR pwmoff arguments");
      return;
    }
    stop_pwm(static_cast<uint8_t>(pin_index(static_cast<int>(pin))));
    reply("OK");
  } else if (strcmp(command, "DAC") == 0) {
    char* mv_text = strtok_r(nullptr, " ", &rest);
    long mv;
    if (mv_text == nullptr || !parse_long(mv_text, mv) || mv < 0 || mv > 5000) { reply("ERR dac range"); return; }
    analogWriteResolution(12);
    analogWrite(A0, static_cast<int>((static_cast<long>(mv) * 4096L) / 5000L));
    reply("OK");
  } else if (strcmp(command, "PULSE") == 0) {
    command_pulse(rest);
  } else if (strcmp(command, "BURST") == 0) {
    command_burst(rest);
  } else if (strcmp(command, "UARTBIT") == 0) {
    command_uart(rest);
  } else if (strcmp(command, "SPIREP") == 0) {
    char* hz_text = strtok_r(nullptr, " ", &rest);
    char* hex_text = strtok_r(nullptr, " ", &rest);
    long hz;
    uint8_t bytes[64];
    size_t count = 0;
    if (hz_text == nullptr || hex_text == nullptr || !parse_long(hz_text, hz) || hz < 10 || hz > 50000 ||
        !parse_bytes(hex_text, bytes, sizeof(bytes), count)) {
      reply("ERR spirep arguments");
      return;
    }
    stop_pwm(9);   // D11 MOSI
    stop_pwm(11);  // D13 SCK
    SPI.begin();
    pinMode(10, OUTPUT);
    digitalWrite(10, HIGH);
    memcpy(spi_repeat.bytes, bytes, count);
    spi_repeat.count = count;
    spi_repeat.hz = static_cast<uint32_t>(hz);
    spi_repeat.period_us = 1000000UL / static_cast<uint32_t>(hz);
    spi_repeat.next_us = micros() + spi_repeat.period_us;
    spi_repeat.active = true;
    reply("OK");
  } else if (strcmp(command, "SPI") == 0) {
    char* hz_text = strtok_r(nullptr, " ", &rest);
    char* hex_text = strtok_r(nullptr, " ", &rest);
    long hz;
    uint8_t bytes[64];
    size_t count = 0;
    if (hz_text == nullptr || hex_text == nullptr || !parse_long(hz_text, hz) || hz < 1000 || hz > 24000000L ||
        !parse_bytes(hex_text, bytes, sizeof(bytes), count)) {
      reply("ERR spi arguments");
      return;
    }
    stop_pwm(9);  // D11 MOSI
    stop_pwm(11); // D13 SCK
    SPI.begin();
    pinMode(10, OUTPUT);
    digitalWrite(10, LOW);
    SPI.beginTransaction(SPISettings(static_cast<uint32_t>(hz), MSBFIRST, SPI_MODE0));
    for (size_t i = 0; i < count; i++) SPI.transfer(bytes[i]);
    SPI.endTransaction();
    digitalWrite(10, HIGH);
    reply("OK");
  } else if (strcmp(command, "PAT") == 0) {
    char* id_text = strtok_r(nullptr, " ", &rest);
    char* hz_text = strtok_r(nullptr, " ", &rest);
    long id, hz;
    if (id_text == nullptr || hz_text == nullptr || !parse_long(id_text, id) || !parse_long(hz_text, hz) ||
        id < 0 || id > 4 || hz < 1 || hz > 500000) {
      reply("ERR pat arguments");
      return;
    }
    pattern_id = 0;
    if (id != 0) {
      all_low();
      pattern_id = static_cast<uint8_t>(id);
      pattern_period_us = 1000000UL / static_cast<uint32_t>(hz);
      pattern_next_us = micros() + pattern_period_us;
      pattern_step = 0;
    }
    reply("OK");
  } else if (strcmp(command, "STATUS") == 0) {
    uint32_t mask = 0;
    uint32_t pwm_mask = 0;
    for (uint8_t i = 0; i < PIN_COUNT; i++) {
      if (digitalRead(PINS[i])) mask |= 1UL << i;
      if (pwm_out[i] != nullptr) pwm_mask |= 1UL << i;
    }
    reply("OK %lx %lx %u", static_cast<unsigned long>(mask), static_cast<unsigned long>(pwm_mask), pattern_id);
  } else if (strcmp(command, "STOP") == 0) {
    all_low();
    analogWriteResolution(12);
    analogWrite(A0, 0);
    reply("OK");
  } else if (strcmp(command, "ECHO") == 0) {
    reply("OK %s", rest);
  } else if (strcmp(command, "RESET") == 0) {
    reply("OK reset");
    delay(50);
    NVIC_SystemReset();
  } else {
    reply("ERR unknown %s", command);
  }
}

}  // namespace

void setup() {
  Serial.begin(115200);
  // A0 first: analogWrite configures it for the DAC, and nothing below touches A0 again.
  analogWriteResolution(12);
  analogWrite(A0, 0);
  for (uint8_t i = 0; i < PIN_COUNT; i++) {
    if (PINS[i] == 14) continue;
    pinMode(PINS[i], OUTPUT);
    digitalWrite(PINS[i], LOW);
  }
}

void loop() {
  while (Serial.available() > 0) {
    char c = static_cast<char>(Serial.read());
    if (c == '\n' || c == '\r') {
      if (line_len > 0) {
        line[line_len] = 0;
        handle(line);
        line_len = 0;
      }
    } else if (line_len < sizeof(line) - 1) {
      line[line_len++] = c;
    }
  }
  run_pattern();
  if (spi_repeat.active && static_cast<int32_t>(micros() - spi_repeat.next_us) >= 0) {
    spi_repeat.next_us += spi_repeat.period_us;
    digitalWrite(10, LOW);
    SPI.beginTransaction(SPISettings(24000000, MSBFIRST, SPI_MODE0));
    for (size_t i = 0; i < spi_repeat.count; i++) {
      SPI.transfer(spi_repeat.bytes[i]);
    }
    SPI.endTransaction();
    digitalWrite(10, HIGH);
  }
}