//! Shared wall time, cancellation and regular-file reads for one request.

use std::io::{self, Read};
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A transport's cancellation signal. The callback must stay true once cancelled.
pub type Cancelled = Arc<dyn Fn() -> bool + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Stopped {
    Cancelled = 1,
    Wall = 2,
    Bytes = 3,
}

impl Stopped {
    /// The name of the limit in a partial result.
    pub fn limit(self) -> Option<&'static str> {
        match self {
            Self::Cancelled => None,
            Self::Wall => Some("wall_ms"),
            Self::Bytes => Some("bytes_read"),
        }
    }

    fn from_byte(value: u8) -> Option<Self> {
        match value {
            1 => Some(Self::Cancelled),
            2 => Some(Self::Wall),
            3 => Some(Self::Bytes),
            _ => None,
        }
    }
}

/// Clones share a single byte count and stop reason with workers and index connections.
#[derive(Clone)]
pub struct Budget(Arc<State>);

struct State {
    until: Option<Instant>,
    #[cfg(feature = "test-clock")]
    now: Option<Box<dyn Fn() -> Instant + Send + Sync>>,
    cancelled: Option<Cancelled>,
    max_bytes: Option<u64>,
    bytes_read: AtomicU64,
    first: AtomicU8,
    // Only a byte cap needs to serialize the reservation and read. An uncapped search reads
    // its files in parallel and just adds their byte counts.
    capped_read: Mutex<()>,
}

impl Budget {
    pub fn new(
        until: Option<Instant>,
        max_bytes: Option<u64>,
        cancelled: Option<Cancelled>,
    ) -> Self {
        Self(Arc::new(State {
            until,
            #[cfg(feature = "test-clock")]
            now: None,
            cancelled,
            max_bytes,
            bytes_read: AtomicU64::new(0),
            first: AtomicU8::new(0),
            capped_read: Mutex::new(()),
        }))
    }

    pub fn until(until: Option<Instant>) -> Self {
        Self::new(until, None, None)
    }

    /// Inject a deterministic clock before sharing this budget with workers.
    #[cfg(feature = "test-clock")]
    pub fn with_test_clock(mut self, now: impl Fn() -> Instant + Send + Sync + 'static) -> Self {
        Arc::get_mut(&mut self.0)
            .expect("set the clock before cloning")
            .now = Some(Box::new(now));
        self
    }

    fn now(&self) -> Instant {
        #[cfg(feature = "test-clock")]
        if let Some(now) = &self.0.now {
            return now();
        }
        Instant::now()
    }

    pub(crate) fn may_stop(&self) -> bool {
        self.0.until.is_some() || self.0.cancelled.is_some() || self.0.max_bytes.is_some()
    }

    pub(crate) fn remaining(&self, wait: Duration) -> Duration {
        self.0.until.map_or(wait, |until| {
            until.saturating_duration_since(self.now()).min(wait)
        })
    }

    /// Reports a stop without checking for a new one.
    pub fn recorded_stop(&self) -> Option<Stopped> {
        Stopped::from_byte(self.0.first.load(Ordering::Relaxed))
    }

    /// Checks cancellation before time. A request always acts on the first recorded stop.
    pub fn stop(&self) -> Option<Stopped> {
        if let Some(stopped) = self.recorded_stop() {
            return Some(stopped);
        }
        if self
            .0
            .cancelled
            .as_ref()
            .is_some_and(|cancelled| cancelled())
        {
            return Some(self.record(Stopped::Cancelled));
        }
        if self.0.until.is_some_and(|until| self.now() >= until) {
            return Some(self.record(Stopped::Wall));
        }
        None
    }

    fn record(&self, reason: Stopped) -> Stopped {
        match self
            .0
            .first
            .compare_exchange(0, reason as u8, Ordering::Relaxed, Ordering::Relaxed)
        {
            Ok(_) => reason,
            Err(first) => Stopped::from_byte(first).expect("the request recorded a stop"),
        }
    }

    pub fn bytes_read(&self) -> u64 {
        self.0.bytes_read.load(Ordering::Relaxed)
    }

    /// Checks a read of regular-file contents. Callers with a known file length bound the reader
    /// to that length, so checking for EOF does not ask for another byte after an exact fit.
    pub(crate) fn read(&self, input: &mut impl Read, bytes: &mut [u8]) -> io::Result<usize> {
        let _capped = self.0.max_bytes.map(|_| self.0.capped_read.lock().unwrap());
        if self.stop().is_some() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        if bytes.is_empty() {
            return Ok(0);
        }
        let len = self.0.max_bytes.map_or(bytes.len(), |max| {
            usize::try_from(max.saturating_sub(self.bytes_read()))
                .unwrap_or(usize::MAX)
                .min(bytes.len())
        });
        if len == 0 {
            if self.stop().is_none() {
                self.record(Stopped::Bytes);
            }
            return Err(io::ErrorKind::TimedOut.into());
        }
        let n = input.read(&mut bytes[..len])?;
        self.0.bytes_read.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    #[test]
    fn exp_res_004_two_readers_share_one_byte_limit() {
        let budget = Budget::new(None, Some(5), None);
        let mut bytes = [0; 4];
        let mut first = b"abcd".as_slice();
        let mut second = b"efgh".as_slice();
        assert_eq!(budget.read(&mut first, &mut bytes).unwrap(), 4);
        assert_eq!(budget.clone().read(&mut second, &mut bytes).unwrap(), 1);
        assert_eq!(second, b"fgh");
        assert_eq!(budget.bytes_read(), 5);
        assert!(budget.read(&mut second, &mut bytes).is_err());
        assert_eq!(budget.stop(), Some(Stopped::Bytes));
        assert_eq!(second, b"fgh");
    }

    #[test]
    fn exp_res_004_cancellation_wins_over_a_pending_deadline() {
        let cancelled = Arc::new(AtomicBool::new(true));
        let signal = cancelled.clone();
        let budget = Budget::new(
            Some(Instant::now()),
            None,
            Some(Arc::new(move || signal.load(Ordering::Relaxed))),
        );
        assert_eq!(budget.stop(), Some(Stopped::Cancelled));
        cancelled.store(false, Ordering::Relaxed);
        assert_eq!(budget.stop(), Some(Stopped::Cancelled));
    }
}
