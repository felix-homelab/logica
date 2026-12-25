//! What the bench can change about a capture (#255), as options of the programs that capture:
//! `--queue-mb n` (the first queue, 8 unless given), `--reads n` (reads of the stream that wait),
//! `--bursts n` (bursts of 4 KiB one read asks for, one unless given),
//! `--urgent none|link|all` (the thread that reads and the USB library's, or the stages as well).

use logica_fnirsi_dla::capture::flow::{Tuning, Urgent};

pub const USAGE: &str = "[--queue-mb 1-4096] [--reads 1-1024] [--bursts 1-256] [--urgent none|link|all]";

/// Takes `word` with its `value` when it is one of these switches. `None` for a value that is
/// none; false when the word is not one of them.
pub fn take(tuning: &mut Tuning, word: &str, value: &str) -> Option<bool> {
    match word {
        "--queue-mb" => {
            let mb: usize = value.parse().ok().filter(|mb| (1..=4096).contains(mb))?;
            tuning.first_queue = mb << 20;
        }
        "--reads" => tuning.reads_waiting = value.parse().ok().filter(|n| (1..=1024).contains(n))?,
        "--bursts" => {
            tuning.bursts_a_read = Some(value.parse().ok().filter(|n| (1..=256).contains(n))?);
        }
        "--urgent" => {
            tuning.urgent = match value {
                "none" => Urgent::None,
                "link" => Urgent::Link,
                "all" => Urgent::All,
                _ => return None,
            }
        }
        _ => return Some(false),
    }
    Some(true)
}

/// The line that says what a run was made with.
pub fn say(tuning: &Tuning) {
    println!(
        "First queue {} MB, {} reads waiting, bursts a read: {}, urgent threads: {:?}.",
        tuning.first_queue >> 20,
        tuning.reads_waiting,
        tuning.bursts_a_read.map_or("the driver's choice".to_string(), |n| n.to_string()),
        tuning.urgent
    );
}

/// Runs `work` on a thread of its own, as the engine does: a program's first thread has a higher
/// class on macOS than any it starts, so a capture on it would not be like one in the app.
pub fn as_the_engine_does<R: Send>(work: impl FnOnce() -> R + Send) -> R {
    std::thread::scope(|scope| {
        scope.spawn(work).join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_switch_is_taken_and_a_wrong_value_refused() {
        let mut tuning = Tuning::default();
        assert_eq!((tuning.first_queue >> 20, tuning.urgent), (8, Urgent::None));
        assert_eq!(take(&mut tuning, "--queue-mb", "1024"), Some(true));
        assert_eq!(take(&mut tuning, "--reads", "1024"), Some(true));
        assert_eq!(take(&mut tuning, "--bursts", "16"), Some(true));
        assert_eq!(take(&mut tuning, "--urgent", "all"), Some(true));
        assert_eq!(
            tuning,
            Tuning {
                first_queue: 1 << 30,
                reads_waiting: 1024,
                bursts_a_read: Some(16),
                urgent: Urgent::All
            }
        );
        assert_eq!(take(&mut tuning, "--rate", "1"), Some(false));
        for (word, value) in
            [("--queue-mb", "0"), ("--reads", "1025"), ("--bursts", "0"), ("--urgent", "yes")]
        {
            assert_eq!(take(&mut tuning, word, value), None, "{word} {value}");
        }
    }
}
