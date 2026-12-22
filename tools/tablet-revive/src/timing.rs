//! How long things take, reported by default: every step of a longer command, and every command
//! that took a second or more. To stderr, so that stdout stays what the command printed.

use std::time::{Duration, Instant};

use anyhow::Result;

pub fn human(d: Duration) -> String {
    let s = d.as_secs_f32();
    // round first, so that 59.96 s does not read "0 min 60 s"
    match d.as_millis().saturating_add(500) / 1000 {
        whole if s >= 59.95 => format!("{} min {} s", whole / 60, whole % 60),
        _ => format!("{s:.1} s"),
    }
}

/// Runs one step and says how long it took, whether it worked or not.
pub fn step<T>(name: &str, run: impl FnOnce() -> Result<T>) -> Result<T> {
    let start = Instant::now();
    let result = run();
    eprintln!("  [{name}: {}]", human(start.elapsed()));
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_like_a_person_would_say_it() {
        assert_eq!(human(Duration::from_millis(3_140)), "3.1 s");
        assert_eq!(human(Duration::from_millis(59_960)), "1 min 0 s");
        assert_eq!(human(Duration::from_secs(107)), "1 min 47 s");
    }
}
