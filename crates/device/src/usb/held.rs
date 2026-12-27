//! Which devices this process has open. An open one cannot be opened a second time, and trying to
//! takes a second, so a list leaves it alone (issue #397).

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// How long the computer can still refuse a device after this process closed it (seen on macOS).
const SETTLES_WITHIN: Duration = Duration::from_secs(1);

/// The open devices, and the ones closed a moment ago.
pub(super) struct Held<T>(Mutex<Ids<T>>);

struct Ids<T> {
    open: Vec<T>,
    closed: Vec<(T, Instant)>,
}

impl<T: Copy + PartialEq> Held<T> {
    pub(super) const fn new() -> Self {
        Self(Mutex::new(Ids { open: Vec::new(), closed: Vec::new() }))
    }

    /// Notes `id` as open until the hold is dropped.
    pub(super) fn hold(&self, id: T) -> Hold<'_, T> {
        self.ids().open.push(id);
        Hold { held: self, id }
    }

    pub(super) fn has(&self, id: T) -> bool {
        self.ids().open.contains(&id)
    }

    /// Whether this process closed it so short a time ago that opening it can still be refused.
    pub(super) fn settles(&self, id: T) -> bool {
        self.ids().closed.iter().any(|(closed, at)| *closed == id && at.elapsed() < SETTLES_WITHIN)
    }

    fn ids(&self) -> MutexGuard<'_, Ids<T>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// An open device; it counts as closed when this is dropped.
pub(super) struct Hold<'a, T: Copy + PartialEq> {
    held: &'a Held<T>,
    id: T,
}

impl<T: Copy + PartialEq> Drop for Hold<'_, T> {
    fn drop(&mut self) {
        let mut ids = self.held.ids();
        if let Some(at) = ids.open.iter().position(|open| *open == self.id) {
            ids.open.swap_remove(at);
        }
        ids.closed.retain(|(id, at)| *id != self.id && at.elapsed() < SETTLES_WITHIN);
        ids.closed.push((self.id, Instant::now()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_is_held_until_its_transport_is_dropped_and_then_settles() {
        let held = Held::new();
        let one = held.hold(1);
        assert!(held.has(1) && !held.settles(1));
        assert!(!held.has(2), "another device is not held");
        drop(one);
        assert!(!held.has(1) && held.settles(1));
        assert!(!held.settles(2));
        let _again = held.hold(1);
        assert!(held.has(1));
    }

    #[test]
    fn a_device_closed_a_while_ago_has_settled() {
        let held = Held::new();
        let long_ago = Instant::now().checked_sub(SETTLES_WITHIN);
        // a computer that has just started has no such time
        if let Some(at) = long_ago {
            held.ids().closed.push((1, at));
            assert!(!held.settles(1));
            drop(held.hold(2));
            assert_eq!(held.ids().closed.len(), 1, "what has settled is forgotten");
        }
    }
}
