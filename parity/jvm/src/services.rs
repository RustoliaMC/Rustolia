//! Ordered service registrations for the Bukkit bridge. Each live service
//! class has a distinct bucket. Its Java manager retains the provider, owner
//! and Class objects, and resolves their equality before requesting removal.
//! All handles are numbers. No native lock is held while plugin code runs.

use crate::plugins::ffi;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

#[derive(Default)]
struct Registry {
    next: i32,
    buckets: HashMap<i32, Vec<Registration>>,
}

struct Registration {
    token: i32,
    priority: i32,
}

static SERVICES: LazyLock<Mutex<Registry>> = LazyLock::new(Default::default);

impl Registry {
    fn add(&mut self, bucket: i32, token: i32, priority: i32) -> Option<i32> {
        if token <= 0 || !(0..=4).contains(&priority) {
            return None;
        }
        let bucket = if bucket == 0 {
            self.next = self.next.checked_add(1)?;
            self.buckets.insert(self.next, Vec::new());
            self.next
        } else {
            bucket
        };
        let entries = self.buckets.get_mut(&bucket)?;
        if entries.iter().any(|r| r.token == token) {
            return None;
        }

        // SimpleServicesManager inserts at the first matching midpoint from
        // Collections.binarySearch. Equal priorities are neither FIFO nor LIFO.
        let (mut low, mut high) = (0, entries.len());
        while low < high {
            let mid = low + (high - low - 1) / 2;
            match entries[mid].priority.cmp(&priority) {
                Ordering::Greater => low = mid + 1,
                Ordering::Less => high = mid,
                Ordering::Equal => {
                    low = mid;
                    break;
                }
            }
        }
        entries.insert(low, Registration { token, priority });
        Some(bucket)
    }

    fn get(&self, bucket: i32, index: i32) -> Option<i32> {
        let entries = self.buckets.get(&bucket)?;
        Some(
            entries
                .get(usize::try_from(index).ok()?)
                .map_or(0, |r| r.token),
        )
    }

    fn remove(&mut self, bucket: i32, token: i32) -> Option<i32> {
        let entries = self.buckets.get_mut(&bucket)?;
        if token == 0 {
            // Release leftover registrations when tearing down a host.
            entries.clear();
        } else {
            let index = entries.iter().position(|r| r.token == token)?;
            entries.remove(index);
        }
        let remaining = i32::try_from(entries.len()).ok()?;
        if remaining == 0 {
            self.buckets.remove(&bucket);
        }
        Some(remaining)
    }
}

// SAFETY: this library owns the rustolia_service_add symbol and its scalar C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_service_add(bucket: i32, token: i32, priority: i32) -> i32 {
    ffi(|| SERVICES.lock().ok()?.add(bucket, token, priority))
}

// SAFETY: this library owns the rustolia_service_get symbol and its scalar C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_service_get(bucket: i32, index: i32) -> i32 {
    ffi(|| SERVICES.lock().ok()?.get(bucket, index))
}

// SAFETY: this library owns the rustolia_service_remove symbol and its scalar C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn rustolia_service_remove(bucket: i32, token: i32) -> i32 {
    ffi(|| SERVICES.lock().ok()?.remove(bucket, token))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn priority_and_java_binary_search_ties() {
        let mut registry = Registry::default();
        let bucket = registry.add(0, 1, 2).unwrap();
        for (token, priority) in [(2, 2), (3, 2), (4, 2), (5, 4), (6, 0), (7, 1), (8, 3)] {
            assert_eq!(registry.add(bucket, token, priority), Some(bucket));
        }
        let order = |r: &Registry| {
            (0..=8)
                .map(|i| r.get(bucket, i).unwrap())
                .collect::<Vec<_>>()
        };
        assert_eq!(order(&registry), [5, 8, 3, 4, 2, 1, 7, 6, 0]);
        assert_eq!(registry.remove(bucket, 5), Some(7));
        assert_eq!(order(&registry), [8, 3, 4, 2, 1, 7, 6, 0, 0]);
    }

    #[test]
    fn foreign_and_retired_registrations_are_isolated() {
        let mut registry = Registry::default();
        assert_eq!(registry.add(0, 0, 2), None);
        assert_eq!(registry.add(0, 1, 5), None);
        let first = registry.add(0, 1, 0).unwrap();
        let second = registry.add(0, 1, 4).unwrap();
        assert_eq!(registry.add(first, 1, 2), None);
        assert_eq!(registry.remove(first, 2), None);
        assert_eq!(registry.remove(first, 1), Some(0));
        assert_eq!(registry.get(first, 0), None);
        assert_eq!(registry.add(first, 2, 3), None);
        assert_eq!(registry.get(second, 0), Some(1));
        assert_eq!(registry.remove(second, 0), Some(0));
        assert!(registry.buckets.is_empty());
        assert!(registry.add(0, 1, 2).unwrap() > second);
    }
}
