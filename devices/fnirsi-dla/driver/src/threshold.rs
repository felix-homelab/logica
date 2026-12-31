//! The input threshold in volts, for a design whose report says which voltage a setting of its
//! PWM and sign gives (tag 10, #241 slice D3), or else for a board on which that was measured
//! ([`board`], #431). **No design sends the field yet.** Where neither says it, the threshold stays
//! at the setting used before that measurement (`InputsSetting::UNMEASURED`) and none is offered.

use std::time::Duration;

use logica_device::DeviceError;
use logica_fnirsi_dla_protocol::design::features::{ThresholdCaps, ThresholdSetting};
use logica_fnirsi_dla_protocol::design::{BOARD_THRESHOLD, BOARD_THRESHOLD_DLA16, Report};
use logica_fnirsi_dla_protocol::ours::{MODEL_DLA16, MODEL_DLA32};

use crate::driver::DEFAULT_THRESHOLD_VOLTS;

/// The most offered to each side, in hundredths of a volt, whatever a design says: a little more than
/// the 5 V that FNIRSI's firmware takes (#431).
const MOST_HUNDREDTHS: i32 = 510;
/// The steps offered, as the stock analyser's.
pub const STEP_VOLTS: f64 = 0.01;
const UV_PER_HUNDREDTH: i32 = 10_000;
/// The longest a threshold may take to settle: a report that asks for more is not believed.
const MOST_SETTLE_US: u32 = 1_000_000;

/// How long the inputs take to follow a new threshold with a design that does not say it.
pub fn board_settles() -> Duration {
    Duration::from_micros(BOARD_THRESHOLD.settle_us.into())
}

/// What the settings give on the board of a model, where it was measured: on the two FNIRSI
/// analysers, the DLA-16 Plus over less of the range ([`BOARD_THRESHOLD_DLA16`]).
pub fn board(model: u8) -> Option<ThresholdCaps> {
    match model {
        MODEL_DLA32 => Some(BOARD_THRESHOLD),
        MODEL_DLA16 => Some(BOARD_THRESHOLD_DLA16),
        _ => None,
    }
}

/// The threshold an analyser offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Threshold {
    caps: ThresholdCaps,
    /// The range offered, in hundredths of a volt.
    lowest: i32,
    highest: i32,
}

impl Threshold {
    /// What the design's report offers: the whole hundredths of a volt within its range, at
    /// most 5.1 V to each side. `None` without tag 10, and when what it says cannot be used: a voltage
    /// in its range that neither sign gives, a range without the voltage taken when none is
    /// chosen, or more than a second to settle.
    pub fn of_design(report: &Report) -> Option<Self> {
        Self::of(report, None)
    }

    /// [`Self::of_design`], or by what was measured on the `board` when the design does not say it.
    pub fn of(report: &Report, board: Option<ThresholdCaps>) -> Option<Self> {
        let caps = report.features.threshold.or(board)?;
        let lowest = caps.lowest_uv.div_euclid(UV_PER_HUNDREDTH)
            + i32::from(caps.lowest_uv.rem_euclid(UV_PER_HUNDREDTH) != 0);
        let highest = caps.highest_uv.div_euclid(UV_PER_HUNDREDTH);
        let offered =
            Self { caps, lowest: lowest.max(-MOST_HUNDREDTHS), highest: highest.min(MOST_HUNDREDTHS) };
        let usable = caps.settle_us <= MOST_SETTLE_US
            && (offered.lowest..=offered.highest).contains(&hundredths(DEFAULT_THRESHOLD_VOLTS))
            && (offered.lowest..=offered.highest)
                .all(|volts| caps.setting(volts * UV_PER_HUNDREDTH).is_some());
        usable.then_some(offered)
    }

    /// Lowest, highest and step in volts, as the capabilities say it.
    pub fn range(&self) -> (f64, f64, f64) {
        (f64::from(self.lowest) / 100.0, f64::from(self.highest) / 100.0, STEP_VOLTS)
    }

    /// The setting for `volts`, or for the stock driver's 1.6 V when none is chosen: the nearest
    /// the design has to the hundredth of a volt asked for.
    pub fn setting(&self, volts: Option<f64>) -> Result<ThresholdSetting, DeviceError> {
        let asked = volts.unwrap_or(DEFAULT_THRESHOLD_VOLTS);
        let hundredths = hundredths(asked);
        if !asked.is_finite() || !(self.lowest..=self.highest).contains(&hundredths) {
            let (lowest, highest, _) = self.range();
            return Err(DeviceError::new(format!(
                "The threshold must be between {lowest} V and {highest} V."
            )));
        }
        self.caps
            .setting(hundredths * UV_PER_HUNDREDTH)
            .ok_or_else(|| DeviceError::new(format!("This design cannot set a threshold of {asked} V.")))
    }

    /// How long the inputs take to follow a new threshold.
    pub fn settle(&self) -> Duration {
        Duration::from_micros(self.caps.settle_us.into())
    }
}

/// The voltage a setting gives, to the hundredth of a volt, as a capture says it.
pub fn volts_of(setting: ThresholdSetting) -> f64 {
    (f64::from(setting.uv) / f64::from(UV_PER_HUNDREDTH)).round() / 100.0
}

/// To the nearest hundredth of a volt; what is far out of range stays out of range.
fn hundredths(volts: f64) -> i32 {
    #[allow(clippy::cast_possible_truncation)]
    let hundredths = (volts * 100.0).round() as i32;
    hundredths
}

#[cfg(test)]
mod tests {
    use super::*;
    use logica_fnirsi_dla_protocol::design::features::ThresholdLine;
    use logica_fnirsi_dla_protocol::design::{fast_dla16, fast_release};

    /// **Made-up values, not measured ones**: sign 0 falls from 4 V to -5.2 V, sign 1 from 5.5 V
    /// to 1.4 V.
    pub(crate) fn made_up() -> ThresholdCaps {
        ThresholdCaps {
            steps: 2_048,
            settle_us: 30_000,
            lowest_uv: -5_000_000,
            highest_uv: 5_000_000,
            signs: [
                ThresholdLine { at_zero_uv: 4_000_000, per_step_uv: -4_500 },
                ThresholdLine { at_zero_uv: 5_500_000, per_step_uv: -2_000 },
            ],
        }
    }

    fn of(caps: ThresholdCaps) -> Option<Threshold> {
        let mut report = fast_release(false, true);
        report.features.threshold = Some(caps);
        Threshold::of_design(&report)
    }

    #[test]
    fn a_design_without_the_field_offers_no_threshold() {
        for pattern in [false, true] {
            assert_eq!(Threshold::of_design(&fast_release(pattern, true)), None);
        }
    }

    #[test]
    fn the_board_of_the_dla_32_plus_offers_minus_5_1_to_5_1_volts() {
        let report = fast_release(false, true);
        let threshold = Threshold::of(&report, board(MODEL_DLA32)).unwrap();
        assert_eq!(threshold.range(), (-5.1, 5.1, 0.01));
        for (volts, duty, sign) in [
            (-5.1, 1_757, false),
            (-5.0, 1_734, false),
            (0.0, 591, false),
            // as before sign 1 was offered
            (0.35, 511, false),
            (0.9, 386, false),
            (1.6, 226, false),
            (2.5, 20, false),
            // the changeover, where both lines are measured
            (2.58, 2, false),
            (2.59, 1_535, true),
            (3.1, 1_419, true),
            (5.0, 985, true),
            (5.1, 962, true),
        ] {
            let setting = threshold.setting(Some(volts)).unwrap();
            assert_eq!((setting.duty, setting.sign, volts_of(setting)), (duty, sign, volts));
        }
        for volts in [-5.11, 5.11] {
            let refused = threshold.setting(Some(volts)).unwrap_err();
            assert_eq!(refused.0, "The threshold must be between -5.1 V and 5.1 V.");
        }
        assert_eq!(Threshold::of(&report, board(0x12)), None, "a board nobody measured");
        // a design that says its own goes first
        let mut says = report;
        says.features.threshold = Some(made_up());
        assert_eq!(Threshold::of(&says, board(MODEL_DLA32)), of(made_up()));
    }

    #[test]
    fn the_board_of_the_dla_16_plus_offers_the_same_range_by_lines_of_its_own() {
        let report = fast_dla16(false, true);
        let threshold = Threshold::of(&report, board(MODEL_DLA16)).unwrap();
        assert_eq!(threshold.range(), (-5.1, 5.1, 0.01));
        for (volts, duty, sign) in [
            (-5.1, 1_757, false),
            (0.0, 584, false),
            (0.99, 357, false),
            (2.01, 122, false),
            (2.54, 0, false),
            (2.55, 1_535, true),
            (5.1, 953, true),
        ] {
            let setting = threshold.setting(Some(volts)).unwrap();
            assert_eq!((setting.duty, setting.sign, volts_of(setting)), (duty, sign, volts));
        }
        let none = threshold.setting(None).unwrap();
        assert_eq!((none.duty, none.sign, volts_of(none)), (216, false, 1.6));
        for volts in [-5.11, 5.11, f64::NAN] {
            let refused = threshold.setting(Some(volts)).unwrap_err();
            assert_eq!(refused.0, "The threshold must be between -5.1 V and 5.1 V.", "{volts}");
        }
        // what was measured on it: volts and the duty at which the input flipped, in halves
        let line = board(MODEL_DLA16).unwrap().signs[0];
        for (uv, half_duties) in [(990_000, 713), (1_655_000, 408), (2_014_000, 242)] {
            let says = line.at_zero_uv + half_duties * line.per_step_uv / 2;
            assert!((says - uv).abs() < 2_000, "{says} for {uv}");
        }
        // a design that says its own goes first
        let mut says = report;
        says.features.threshold = Some(made_up());
        assert_eq!(Threshold::of(&says, board(MODEL_DLA16)), of(made_up()));
    }

    #[test]
    fn going_through_the_voltages_of_a_board_changes_the_sign_once() {
        for (model, last_of_sign_0) in [(MODEL_DLA32, 258), (MODEL_DLA16, 254)] {
            let threshold = Threshold::of(&fast_release(false, true), board(model)).unwrap();
            let mut before = i32::MIN;
            for hundredths in -510..=510 {
                let setting = threshold.setting(Some(f64::from(hundredths) / 100.0)).unwrap();
                assert_eq!(setting.sign, hundredths > last_of_sign_0, "{hundredths}");
                assert!(
                    (setting.uv - hundredths * UV_PER_HUNDREDTH).abs() <= 2_191,
                    "half a step: {setting:?}"
                );
                assert!(setting.uv > before, "a higher one gives more: {setting:?}");
                before = setting.uv;
            }
        }
    }

    #[test]
    fn the_range_is_the_designs_in_whole_hundredths_and_never_more_than_5_1_volts() {
        assert_eq!(of(made_up()).unwrap().range(), (-5.0, 5.0, 0.01));
        let narrow = ThresholdCaps { lowest_uv: -1_504_999, highest_uv: 3_299_999, ..made_up() };
        assert_eq!(of(narrow).unwrap().range(), (-1.5, 3.29, 0.01), "inwards");
        let wide = ThresholdCaps { lowest_uv: -5_200_000, highest_uv: 5_400_000, ..made_up() };
        assert_eq!(of(wide).unwrap().range(), (-5.1, 5.1, 0.01));
    }

    #[test]
    fn what_cannot_be_used_is_not_offered() {
        let line = |at_zero_uv, per_step_uv| ThresholdLine { at_zero_uv, per_step_uv };
        for (why, caps) in [
            ("1.6 V is not in it", ThresholdCaps { highest_uv: 1_599_999, ..made_up() }),
            ("1.6 V is below it", ThresholdCaps { lowest_uv: 1_610_000, ..made_up() }),
            ("too long to settle", ThresholdCaps { settle_us: 1_000_001, ..made_up() }),
            ("more duties than a start says", ThresholdCaps { steps: 4_096, ..made_up() }),
            // sign 1 ends at 1.4 V and sign 0 begins at 1 V
            (
                "a gap between the signs",
                ThresholdCaps { signs: [line(1_000_000, -4_500), line(5_500_000, -2_000)], ..made_up() },
            ),
            (
                "the lines end before the range",
                ThresholdCaps { signs: [line(2_000_000, -1_000); 2], ..made_up() },
            ),
        ] {
            assert_eq!(of(caps), None, "{why}");
        }
        assert!(of(ThresholdCaps { settle_us: 1_000_000, ..made_up() }).is_some());
    }

    #[test]
    fn volts_are_taken_to_the_hundredth_and_1_6_when_none_is_chosen() {
        let threshold = of(made_up()).unwrap();
        let none = threshold.setting(None).unwrap();
        assert_eq!((none.duty, none.sign), (1_950, true));
        assert_eq!(volts_of(none), 1.6);
        assert_eq!(threshold.setting(Some(1.6)).unwrap(), none);
        assert_eq!(threshold.setting(Some(1.6049)).unwrap(), none);
        assert_ne!(threshold.setting(Some(1.6051)).unwrap(), none);
        // the sign changes between 1.41 V and 1.40 V; sign 0's steps are 4.5 mV
        let (above, below) = (threshold.setting(Some(1.41)).unwrap(), threshold.setting(Some(1.4)).unwrap());
        assert_eq!((above.duty, above.sign), (2_045, true));
        assert_eq!((below.duty, below.sign, volts_of(below)), (578, false, 1.4));
        for volts in [-5.0, -0.005, 0.0, 5.0] {
            assert!(
                (volts_of(threshold.setting(Some(volts)).unwrap()) - volts).abs() <= 0.005 + 1e-9,
                "{volts}"
            );
        }
        for volts in [-5.01, 5.01, 1e300, -1e300, f64::NAN, f64::INFINITY] {
            let error = threshold.setting(Some(volts)).unwrap_err();
            assert_eq!(error.0, "The threshold must be between -5 V and 5 V.", "{volts}");
        }
    }

    #[test]
    fn coarse_steps_say_the_voltage_they_give_and_not_the_one_asked_for() {
        let coarse = ThresholdLine { at_zero_uv: 6_000_000, per_step_uv: -30_000 };
        let threshold = of(ThresholdCaps { signs: [coarse; 2], ..made_up() }).unwrap();
        let got = threshold.setting(Some(1.6)).unwrap();
        assert_eq!((got.duty, got.sign, volts_of(got)), (147, false, 1.59));
    }
}
