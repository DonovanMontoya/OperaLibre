//! Cheap change detection for responses built from several stores.
//!
//! Every stamp comes from one process-wide counter, so two stamps are equal
//! only when they were handed out by the same change. A response tag built
//! from stamps therefore stays valid exactly as long as nothing it reads has
//! changed, without serializing the response to find out.
//!
//! Writers stamp after their change is visible to readers, and readers take
//! stamps before they read the data. A tag can then lag the body it is sent
//! with, which only costs a later full response, but never runs ahead of it,
//! which would let a stale body be confirmed with a 304.
use crate::*;
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_STAMP: AtomicU64 = AtomicU64::new(1);

pub(crate) fn next_stamp() -> u64 {
    NEXT_STAMP.fetch_add(1, Ordering::SeqCst)
}

/// Random per process. Stamps restart with every launch, so a tag handed
/// out by an earlier run must not match one from this run.
pub(crate) fn process_nonce() -> u64 {
    static NONCE: LazyLock<u64> = LazyLock::new(random_u64);
    *NONCE
}

/// A value that takes a fresh stamp on every mutable access.
///
/// Any change has to go through `DerefMut` or replace the whole value (which
/// carries its own stamp), so an unchanged stamp proves an unchanged value.
/// A clone keeps the stamp because it has the same contents.
#[derive(Clone)]
pub struct Versioned<T> {
    value: T,
    stamp: u64,
}

impl<T> Versioned<T> {
    pub(crate) fn new(value: T) -> Self {
        Self {
            value,
            stamp: next_stamp(),
        }
    }

    pub(crate) fn stamp(&self) -> u64 {
        self.stamp
    }
}

impl<T: PartialEq> Versioned<T> {
    /// Takes `value` as the new contents. The stamp only moves when they
    /// differ, so readers of an equal value keep what they already hold.
    pub(crate) fn replace_if_changed(&mut self, value: T) {
        if self.value != value {
            *self = Self::new(value);
        }
    }
}

impl<T> Deref for Versioned<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.value
    }
}

impl<T> DerefMut for Versioned<T> {
    fn deref_mut(&mut self) -> &mut T {
        self.stamp = next_stamp();
        &mut self.value
    }
}

impl<T: Default> Default for Versioned<T> {
    fn default() -> Self {
        Self::new(T::default())
    }
}

impl<T> From<T> for Versioned<T> {
    fn from(value: T) -> Self {
        Self::new(value)
    }
}

impl<T: std::fmt::Debug> std::fmt::Debug for Versioned<T> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.value.fmt(formatter)
    }
}

impl<T: Serialize> Serialize for Versioned<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.value.serialize(serializer)
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Versioned<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        T::deserialize(deserializer).map(Self::new)
    }
}

impl<'a, T> IntoIterator for &'a Versioned<Vec<T>> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.value.iter()
    }
}

impl<'a, T> IntoIterator for &'a mut Versioned<Vec<T>> {
    type Item = &'a mut T;
    type IntoIter = std::slice::IterMut<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        (**self).iter_mut()
    }
}

/// Only the listener's own listing includes their manual volume settings.
#[derive(Debug, Default)]
struct ListenerStamps {
    own: u64,
    shared: u64,
}

/// Stamps for each listener's saved progress, volume settings and ratings.
/// A restore replaces everyone's rows at once and advances `epoch`.
#[derive(Debug, Default)]
pub(crate) struct ListenerRevisions {
    epoch: AtomicU64,
    by_listener: std::sync::Mutex<HashMap<Box<str>, ListenerStamps>>,
}

impl ListenerRevisions {
    fn stamps(&self) -> std::sync::MutexGuard<'_, HashMap<Box<str>, ListenerStamps>> {
        self.by_listener
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn touch(&self, user_id: &str) {
        let stamp = next_stamp();
        self.stamps().insert(
            user_id.into(),
            ListenerStamps {
                own: stamp,
                shared: stamp,
            },
        );
    }

    pub(crate) fn touch_gain(&self, user_id: String) {
        self.stamps().entry(user_id.into()).or_default().own = next_stamp();
    }

    pub(crate) fn touch_everyone(&self) {
        self.epoch.store(next_stamp(), Ordering::SeqCst);
    }

    pub(crate) fn epoch(&self) -> u64 {
        self.epoch.load(Ordering::SeqCst)
    }

    pub(crate) fn of(&self, user_id: &str) -> u64 {
        self.stamps().get(user_id).map_or(0, |stamps| stamps.own)
    }

    pub(crate) fn shared_of(&self, user_id: &str) -> u64 {
        self.stamps().get(user_id).map_or(0, |stamps| stamps.shared)
    }
}

/// A stamp for a store whose readers hold its own lock: set while the write
/// guard is still held, so a reader that sees the new stamp sees the new data.
#[derive(Debug)]
pub(crate) struct StoreStamp(AtomicU64);

impl Default for StoreStamp {
    fn default() -> Self {
        Self(AtomicU64::new(next_stamp()))
    }
}

impl StoreStamp {
    pub(crate) fn touch(&self) {
        self.0.store(next_stamp(), Ordering::SeqCst);
    }

    pub(crate) fn get(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mutable_access_restamps_and_clones_keep_the_stamp() {
        let mut books = Versioned::new(vec![1, 2]);
        let before = books.stamp();
        assert_eq!(books.len(), 2);
        assert_eq!(books.stamp(), before, "reading must not restamp");
        let copy = books.clone();
        assert_eq!(copy.stamp(), before);
        books.push(3);
        assert_ne!(books.stamp(), before);
        let replaced: Versioned<Vec<i32>> = vec![1, 2].into();
        assert_ne!(replaced.stamp(), before, "a new value never reuses a stamp");
    }

    #[test]
    fn replacing_restamps_only_a_different_value() {
        let mut books = Versioned::new(vec![1, 2]);
        let before = books.stamp();
        books.replace_if_changed(vec![1, 2]);
        assert_eq!(books.stamp(), before);
        books.replace_if_changed(vec![2, 1]);
        assert_ne!(books.stamp(), before);
        assert_eq!(*books, [2, 1]);
    }

    #[test]
    fn listener_stamps_are_per_listener() {
        let revisions = ListenerRevisions::default();
        let (alice, bob) = (revisions.of("alice"), revisions.of("bob"));
        revisions.touch("alice");
        assert_ne!(revisions.of("alice"), alice);
        assert_eq!(revisions.of("bob"), bob);
        let epoch = revisions.epoch();
        revisions.touch_everyone();
        assert_ne!(revisions.epoch(), epoch);
    }
}
