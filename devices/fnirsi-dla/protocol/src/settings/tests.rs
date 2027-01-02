use super::*;
use crate::design::RING_UNIT;
use crate::fpga::{rate_word, start_mapped};
use crate::packed::Width;

fn table(levels: usize) -> TriggerTable {
    let levels = (0..levels)
        .map(|level| {
            let mut inputs = [Condition::Off; 32];
            for (code, condition) in Condition::ALL.into_iter().enumerate() {
                inputs[(level + code * 5) % 32] = condition;
            }
            Level { inputs, count: if level == 0 { 255 } else { level as u8 } }
        })
        .collect();
    TriggerTable { levels, nonce: 0xA55A }
}

#[test]
fn a_trigger_table_reads_back_at_every_length() {
    for levels in 1..=16 {
        let table = table(levels);
        let words = table.words().unwrap();
        assert_eq!(words.len(), 5 + 4 * levels);
        assert_eq!(words[0], 0xA55A_0000 | (levels as u32) << 8 | 1);
        let mut padded = words.clone();
        padded.extend([7; 3]);
        assert_eq!(TriggerTable::from_words(&padded), Ok(table));
    }
    // the codes and their places: input 9 rising is 3 in bits 7:4 of the level's second word
    let mut one = table(1);
    one.levels[0] = Level { inputs: [Condition::Low; 32], count: 2 };
    one.levels[0].inputs[9] = Condition::Rising;
    assert_eq!(one.words().unwrap()[1..], [2, 0, 0, 0, 0, 0x30, 0, 0]);
}

#[test]
fn a_trigger_table_out_of_its_limits_is_refused() {
    assert_eq!(table(0).words(), Err(SettingsError::Levels(0)));
    assert_eq!(table(17).words(), Err(SettingsError::Levels(17)));
    let mut zero = table(3);
    zero.levels[2].count = 0;
    assert_eq!(zero.words(), Err(SettingsError::Count));

    let good = table(2).words().unwrap();
    let with = |at: usize, word: u32| {
        let mut words = good.clone();
        words[at] = word;
        TriggerTable::from_words(&words)
    };
    assert_eq!(with(0, good[0] + 1), Err(SettingsError::Version(2)));
    assert_eq!(with(0, 1), Err(SettingsError::Levels(0)));
    assert_eq!(with(0, 17 << 8 | 1), Err(SettingsError::Levels(17)));
    assert_eq!(with(1, 255), Err(SettingsError::Count));
    assert_eq!(with(5, 6), Err(SettingsError::Malformed), "no condition has code 6");
    assert_eq!(TriggerTable::from_words(&good[..12]), Err(SettingsError::Malformed));
    assert_eq!(TriggerTable::from_words(&[]), Err(SettingsError::Malformed));
}

#[test]
fn outputs_read_back_and_their_limits_are_refused() {
    let on = OutputSetting { on: true, period: MOST_OUTPUT_PERIOD, high: MOST_OUTPUT_PERIOD };
    let off = OutputSetting::default();
    let outputs = Outputs { outputs: [on, off, OutputSetting { high: 0, ..on }, off], align: true, nonce: 9 };
    let words = outputs.words().unwrap();
    assert_eq!(words[0], 9 << 16 | 0x15 << 8 | 1);
    assert_eq!(Outputs::from_words(&words), Ok(outputs));
    assert_eq!(Outputs::from_words(&words[..8]), Err(SettingsError::Malformed));

    for (bad, error) in [
        (OutputSetting { on: true, period: 0, high: 0 }, SettingsError::Period),
        (OutputSetting { period: MOST_OUTPUT_PERIOD + 1, ..on }, SettingsError::Period),
        (OutputSetting { on: true, period: 10, high: 11 }, SettingsError::High),
    ] {
        let outputs = Outputs { outputs: [off, off, off, bad], ..outputs };
        assert_eq!(outputs.words(), Err(error));
        let mut words = [1, 0, 0, 0, 0, 0, 0, bad.period, bad.high];
        words[0] |= u32::from(bad.on) << 11;
        assert_eq!(Outputs::from_words(&words), Err(error));
    }
}

#[test]
fn the_light_reads_back_and_a_state_nobody_knows_is_refused() {
    for light in [Light::Off, Light::Ready, Light::Usb2, Light::Fault] {
        assert_eq!(Light::from_words(&light.words(77)), Ok((light, 77)));
    }
    assert_eq!(Light::from_words(&[4 << 8 | 1]), Err(SettingsError::Malformed));
    assert_eq!(Light::from_words(&[2]), Err(SettingsError::Version(2)));
    assert_eq!(Light::from_words(&[]), Err(SettingsError::Malformed));
}

#[test]
fn a_start_with_settings_keeps_words_0_to_9_and_never_names_one_input_for_every_lane() {
    let settings = StartSettings { lanes: 0b101, wait_for_table: true, nonce: 0xFFFF };
    let map = LaneMap::new(&[5, 20, 0, 1]).unwrap();
    let trigger = Trigger::rising(1, 250);
    let word = rate_word(20, Width::W4);
    let words = start(word, 384, Some(trigger), Some(&map), 0, settings);
    assert_eq!(words[..9], start_mapped(word, 384, Some(trigger), &map));
    assert_eq!(words[9..], [0, 0b101, 0xFFFF_0001]);
    assert_eq!(start_settings(&words), settings);
    // a start without the words says nothing
    assert_eq!(start_settings(&words[..10]), StartSettings::default());

    // no map given: the first inputs, not zeros
    let first = start(rate_word(4, Width::W8), 0, None, None, 7, StartSettings::default());
    assert_eq!(first[6..9], LaneMap::new(&[0, 1, 2, 3, 4, 5, 6, 7]).unwrap().words());
    assert_eq!(first[9], 7);
    // 32 lanes read the inputs as they are: there is nothing to name
    let all = start(rate_word(20, Width::W32), 0, None, None, 0, StartSettings::default());
    assert_eq!(all[6..9], [0, 0, 0]);
}

#[test]
fn a_start_that_keeps_samples_has_words_12_and_13_and_the_others_as_before() {
    let ring = RingCaps { most_units: 1_536 };
    let settings = StartSettings { lanes: 0, wait_for_table: true, nonce: 7 };
    let twelve = start(rate_word(4, Width::W8), 0, None, None, 0, settings);
    // half a second of 8 channels at 250 MS/s: 31.25 million words of 4 samples
    let keep = Keep::at_least(31_250_000, ring);
    assert_eq!(keep, Keep { units: 1_536, words_a_note: 1_953_189 });
    let words = keep.start(twelve);
    assert_eq!(words[..12], twelve);
    assert_eq!(words[12..], [1_536, 1_953_189]);
    assert_eq!(Keep::from_start(&words), Some(keep));
    // the words behind 11 say nothing to a design from before
    assert_eq!(start_settings(&words), settings);

    // it counts only with the words, with room, and when the start waits for the trigger
    assert_eq!(Keep::from_start(&twelve), None);
    assert_eq!(Keep::from_start(&words[..13]), None);
    assert_eq!(Keep::from_start(&Keep { units: 0, ..keep }.start(twelve)), None);
    let at_once = start(rate_word(4, Width::W8), 0, None, None, 0, StartSettings::default());
    assert_eq!(Keep::from_start(&keep.start(at_once)), None);
    // bits for a later design
    let mut later = words;
    later[12] |= 0xFFFF_F000;
    assert_eq!(Keep::from_start(&later), Some(keep));
}

#[test]
fn a_start_asks_for_at_least_the_time_and_no_more_than_the_margin_over_it() {
    let ring = RingCaps { most_units: 1_536 };
    for words in [0, 1, 15, 16, 17, 1_000_000, 1_000_001, (1 << 36) - 2_000] {
        let noted = u64::from(Keep::at_least(words, ring).words_a_note) * u64::from(NOTES);
        assert!((words + KEEP_MORE..words + KEEP_MORE + 16).contains(&noted), "{words}: {noted}");
    }
    // longer than the whole memory holds of a signal that stands still: as much as there is room for
    let most_held = (u64::from(ring.most_units) * u64::from(RING_UNIT)) << 17;
    assert!(u64::from(u32::MAX) * u64::from(NOTES) > most_held);
    for words in [1 << 36, u64::MAX] {
        assert_eq!(Keep::at_least(words, ring), Keep { units: 1_536, words_a_note: u32::MAX });
    }
}
