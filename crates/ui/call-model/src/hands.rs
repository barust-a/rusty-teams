//! When each raised hand went up, so a hand waves once and not on every new layout.

use std::collections::HashMap;
use std::time::{Duration, Instant};

pub const HAND_WAVE: Duration = Duration::from_millis(1200);

#[derive(Debug, Clone, Default)]
pub struct HandWaves {
    since: HashMap<String, Instant>,
}

impl HandWaves {
    /// Takes the people whose hand is up now. A hand that was up already keeps its time.
    pub fn note<'a>(&mut self, raised: impl Iterator<Item = &'a str>, now: Instant) {
        self.since = raised
            .map(|mri| {
                let since = self.since.get(mri).copied().unwrap_or(now);
                (mri.to_owned(), since)
            })
            .collect();
    }

    /// When the hand went up, while it still waves.
    pub fn waving_since(&self, mri: &str, now: Instant) -> Option<Instant> {
        self.since
            .get(mri)
            .copied()
            .filter(|since| now.saturating_duration_since(*since) < HAND_WAVE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hand_waves_once_until_it_is_raised_again() {
        let mut waves = HandWaves::default();
        let start = Instant::now();
        let later = start + HAND_WAVE;
        waves.note(["ana"].into_iter(), start);
        assert_eq!(waves.waving_since("ana", start), Some(start));
        waves.note(["ana", "bo"].into_iter(), later);
        assert_eq!(waves.waving_since("ana", later), None);
        assert_eq!(waves.waving_since("bo", later), Some(later));
        waves.note(["bo"].into_iter(), later);
        waves.note(["ana", "bo"].into_iter(), later);
        assert_eq!(waves.waving_since("ana", later), Some(later));
    }
}
