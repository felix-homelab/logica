use super::*;

/// A ring after `words` words of samples with a block every `words_a_block`, as the design sees them:
/// a block is whole when the first word of the next one comes.
fn after(words: u32, words_a_block: u32, most_blocks: u32, words_a_note: u32) -> Ring {
    let mut ring = Ring::new(most_blocks, words_a_note);
    for word in 0..words {
        if word != 0 && word % words_a_block == 0 {
            ring.block();
        }
        ring.word();
    }
    ring
}

#[test]
fn a_ring_holds_at_least_the_time_and_at_most_a_note_and_a_block_more() {
    for words_a_block in [1, 7, 250, 1_000] {
        for words_a_note in [1, 3, 100, 250] {
            for words in [0, 1, 15, 16, 17, 160, 1_601, 4_000, 9_999] {
                let ring = after(words, words_a_block, u32::MAX / 2, words_a_note);
                let held = words - ring.first_block() * words_a_block;
                let asked = 16 * words_a_note;
                assert!(held >= asked.min(words), "{words} {words_a_block} {words_a_note}: {held}");
                assert!(held < asked + words_a_note + words_a_block, "{held}");
                let there = u8::try_from((words / words_a_note).min(16)).unwrap();
                assert_eq!(ring.sixteenths(), there, "{words} {words_a_block} {words_a_note}");
            }
        }
    }
}

#[test]
fn a_ring_by_room_holds_the_newest_blocks_and_says_how_much_of_the_time_that_is() {
    // no notes: by room only, and nothing is said of the time
    let ring = after(10_001, 10, 64, 0);
    assert_eq!((ring.held(), ring.first_block(), ring.sixteenths()), (64, 1_000 - 64, 0));
    // the time asked for is 1,600 words, and 64 blocks are 640: six sixteenths of it
    let ring = after(10_001, 10, 64, 100);
    assert_eq!((ring.held(), ring.first_block(), ring.sixteenths()), (64, 936, 6));
    // room for a single block, all of it younger than the last note
    assert_eq!(after(10_055, 10, 1, 100).sixteenths(), 0);
}

#[test]
fn a_ring_goes_on_when_the_blocks_numbers_wrap() {
    let mut ring = Ring::new(100, 10);
    (ring.first, ring.writing) = (u32::MAX - 20, u32::MAX - 20);
    ring.notes[0] = u32::MAX - 20;
    for word in 0..1_000u32 {
        if word % 5 == 0 {
            ring.block();
        }
        ring.word();
        assert!(ring.held() <= 35, "160 words, 10 more and a block: {ring:?}");
    }
    assert_eq!(ring.writing, 179);
    // the last note was taken at word 999, so the one 16 back at word 839, when block 147 was written
    assert_eq!((ring.first_block(), ring.sixteenths()), (147, 16));
}
