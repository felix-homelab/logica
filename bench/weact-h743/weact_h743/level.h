// The analogue level, measured by the chip itself. The DAC gives a share of the board's supply, which is not
// 3.3 V but, on the maintainer's board, 3.364 V. The supply is measured against the chip's own reference,
// whose reading at 3.3 V ST wrote into each chip (DS12110, table 19).
//
// The level comes out on PA5, or without any change of the wires on PE7, which is IN23: the DAC's second
// channel also reaches the chip's second amplifier, and that one's output is PE7 (RM0433, table 245). The
// ADC cannot read PE7. It reads what goes into the amplifier, whose own error is at most 2.5 mV (DS12110).

#pragma once

namespace level {

constexpr uint32_t PIN = PA5;
constexpr uint32_t AMP_PIN = PE7;
constexpr uint32_t AMP_INPUT = 1UL << 23;  // IN23
constexpr uint32_t FULL = 4095;

uint32_t supply_mv() {
  analogReadResolution(16);
  uint32_t sum = 0;
  constexpr uint32_t READS = 32;
  for (uint32_t i = 0; i < READS; i++) sum += analogRead(AVREF);
  return sum == 0 ? 0 : static_cast<uint32_t>(3300ULL * READS * *VREFINT_CAL_ADDR / sum);
}

void off() {
  OPAMP2->CSR &= ~OPAMP_CSR_OPAMPxEN;
  DAC1->CR &= ~DAC_CR_EN2;
  pinMode(PIN, INPUT);
}

// Sets the DAC up for PA5, or for the amplifier alone: PA5 is then left alone, as its wire may lie on a line
// that the board drives.
void on(bool amplifier) {
  __HAL_RCC_DAC12_CLK_ENABLE();
  DAC1->CR &= ~DAC_CR_EN2;  // the way out can be changed only while it is off
  DAC1->DHR12R2 = 0;
  if (amplifier) {
    __HAL_RCC_OPAMP_CLK_ENABLE();
    DAC1->MCR = (DAC1->MCR & ~DAC_MCR_MODE2) | DAC_MCR_MODE2_0 | DAC_MCR_MODE2_1;  // to the chip only
    pinMode(AMP_PIN, INPUT_ANALOG);
    // the DAC as its input, its own output back to it: it follows
    OPAMP2->CSR = OPAMP2_CSR_VPSEL_0 | OPAMP2_CSR_VMSEL_0 | OPAMP2_CSR_VMSEL_1;
  } else {
    pinMode(PIN, INPUT_ANALOG);
    DAC1->MCR &= ~DAC_MCR_MODE2;  // to the pin, through the buffer
  }
  DAC1->CR = (DAC1->CR & ~DAC_CR_TEN2) | DAC_CR_EN2;  // no trigger: a level is taken at once
  if (amplifier) OPAMP2->CSR |= OPAMP_CSR_OPAMPxEN;
}

// The DAC's level inside the chip, as ADC2 sees it; 0 to 65535 for the supply. The source is weak without its
// buffer, so the ADC takes its time.
uint32_t read_inside() {
  ADC_HandleTypeDef adc = {};
  adc.Instance = ADC2;
  adc.Init.ClockPrescaler = ADC_CLOCK_ASYNC_DIV4;
  adc.Init.Resolution = ADC_RESOLUTION_16B;
  adc.Init.ScanConvMode = ADC_SCAN_DISABLE;
  adc.Init.EOCSelection = ADC_EOC_SINGLE_CONV;
  adc.Init.NbrOfConversion = 1;
  adc.Init.ExternalTrigConv = ADC_SOFTWARE_START;
  adc.Init.ConversionDataManagement = ADC_CONVERSIONDATA_DR;
  adc.Init.Overrun = ADC_OVR_DATA_OVERWRITTEN;
  adc.Init.OversamplingMode = DISABLE;
  __HAL_RCC_ADC12_CLK_ENABLE();
  ADC_ChannelConfTypeDef channel = {};
  channel.Channel = ADC_CHANNEL_DAC1CH2_ADC2;
  channel.Rank = ADC_REGULAR_RANK_1;
  channel.SamplingTime = ADC_SAMPLETIME_810CYCLES_5;
  channel.SingleDiff = ADC_SINGLE_ENDED;
  channel.OffsetNumber = ADC_OFFSET_NONE;
  uint32_t value = 0;
  if (HAL_ADC_Init(&adc) == HAL_OK &&
      HAL_ADCEx_Calibration_Start(&adc, ADC_CALIB_OFFSET, ADC_SINGLE_ENDED) == HAL_OK &&
      HAL_ADC_ConfigChannel(&adc, &channel) == HAL_OK) {
    constexpr uint32_t READS = 16;
    for (uint32_t i = 0; i < READS; i++) {
      HAL_ADC_Start(&adc);
      if (HAL_ADC_PollForConversion(&adc, 10) == HAL_OK) value += HAL_ADC_GetValue(&adc);
    }
    value /= READS;
  }
  HAL_ADC_DeInit(&adc);
  return value;
}

uint32_t read_pin() {
  analogReadResolution(16);
  uint32_t sum = 0;
  constexpr uint32_t READS = 32;
  for (uint32_t i = 0; i < READS; i++) sum += analogRead(PIN);
  return sum / READS;
}

uint32_t read_mv(bool amplifier, uint32_t supply) {
  const uint32_t value = amplifier ? read_inside() : read_pin();
  return static_cast<uint32_t>((static_cast<uint64_t>(value) * supply + 32767) / 65535);
}

// Whether IN23's pin can carry `mv`: what its own input reads must fit. Between the two limits of a pin
// (0.3 and 0.7 of the supply) it may read either.
bool pin_agrees(uint32_t mv, uint32_t supply) {
  pinMode(AMP_PIN, INPUT);  // the amplifier goes on driving it
  delayMicroseconds(10);
  const bool high = digitalRead(AMP_PIN) == HIGH;
  pinMode(AMP_PIN, INPUT_ANALOG);
  return high ? mv > supply * 3 / 10 : mv < supply * 7 / 10;
}

// Brings the level to `mv`, measuring and correcting. Returns what it measured last.
uint32_t reach(uint32_t mv, bool amplifier, uint32_t supply) {
  int32_t code = static_cast<int32_t>(mv * FULL / supply);
  uint32_t seen = 0;
  for (uint8_t round = 0; round < 4; round++) {
    DAC1->DHR12R2 = static_cast<uint32_t>(constrain(code, 0, static_cast<int32_t>(FULL)));
    delay(2);
    seen = read_mv(amplifier, supply);
    const int32_t off_by = static_cast<int32_t>(mv) - static_cast<int32_t>(seen);
    if (abs(off_by) <= 1) break;
    // never far from the first reckoning: a line that something holds would drive the code to its end
    const int32_t reckoned = static_cast<int32_t>(mv * FULL / supply);
    code = constrain(code + off_by * static_cast<int32_t>(FULL) / static_cast<int32_t>(supply),
                     reckoned - 40, reckoned + 40);
  }
  return seen;
}

}  // namespace level
