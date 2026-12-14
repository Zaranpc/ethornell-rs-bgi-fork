//! Speculate only on immutable UI archive entries. A result has no graph slot
//! or revision: only a fresh, matching demand load can bind its pixels.
use super::find_runtime_resource;
use ethornell_archive::{ResourceEntry, ResourceManager, decode_payload_with_limits};
use ethornell_image::{DecodedImage, decode_image, parse_cbg_metadata, probe_raw_bgi_header};
use std::collections::VecDeque;
use std::sync::{Arc, atomic::{AtomicU8, Ordering}, mpsc::{self, Receiver, SyncSender}};

const SLOTS: usize = 3;
const MAX_BYTES: u64 = 8 * 1024 * 1024;
type Pixels = (DecodedImage, i32, Option<[i32; 2]>);

pub(super) fn eligible(archive: &str, name: &str) -> bool {
    !name.is_empty() && !name.contains(['/', '\\', ':'])
        && (archive.eq_ignore_ascii_case("sysgrpxxx.arc")
            || archive.eq_ignore_ascii_case("sysgrp.arc")
            || (archive.eq_ignore_ascii_case("data02xxx.arc") && name.starts_with("tmb_")))
}

// Adjacent numbered states of the same control/sheet, never arbitrary paths.
fn sibling(name: &str, step: u32) -> Option<String> {
    let stem = name.trim_end_matches(|c: char| c.is_ascii_digit());
    let digits = &name[stem.len()..];
    if stem.is_empty() || digits.len() > 9 || name.len() > 128 {
        return None;
    }
    let width = digits.len();
    let next = digits.parse::<u32>().ok()?.checked_add(step)?;
    let candidate = format!("{stem}{next:0width$}");
    (candidate.len() == name.len()).then_some(candidate)
}

fn same_entry(a: &ResourceEntry, b: &ResourceEntry) -> bool {
    a.archive_path == b.archive_path && a.entry_name == b.entry_name
        && a.packed_size == b.packed_size && a.unpacked_size == b.unpacked_size && a.flags == b.flags
}

fn decode_ui(bytes: &[u8]) -> Option<Pixels> {
    // Only formats whose scratch and output sizes we can bound up front.
    let (width, height, format, point) = if bytes.starts_with(b"CompressedBG___") {
        let m = parse_cbg_metadata(bytes).ok()?;
        if m.version != Some(1) || m.embedded_point_flag > 1
            || u64::from(m.intermediate_length?) > MAX_BYTES
            || u64::from(m.encoded_length?) > MAX_BYTES {
            return None;
        }
        (m.width, m.height, m.native_bitmap_format()?, m.embedded_point())
    } else {
        let h = probe_raw_bgi_header(bytes, bytes.len())?;
        (h.width, h.height, h.native_bitmap_format, h.embedded_point)
    };
    if width == 0 || height == 0 || u64::from(width) * u64::from(height) > MAX_BYTES / 4 {
        return None;
    }
    let image = decode_image(bytes).ok()?;
    Some((image, format, point))
}

fn read_ui(manager: &ResourceManager, entry: &ResourceEntry) -> Option<Pixels> {
    let mut limits = manager.limits();
    limits.max_packed_bytes = limits.max_packed_bytes.min(MAX_BYTES + 16);
    limits.max_decoded_bytes = limits.max_decoded_bytes.min(MAX_BYTES + 16);
    if entry.packed_size > limits.max_packed_bytes {
        return None;
    }
    let raw = manager.read_by_entry_raw(entry).ok()?;
    let bytes = decode_payload_with_limits(&entry.entry_name, &raw, limits).ok()?;
    drop(raw);
    decode_ui(&bytes)
}

const QUEUED: u8 = 0;
const RUNNING: u8 = 1;
const DONE: u8 = 2;
const CANCELLED: u8 = 3;

struct Job {
    entry: ResourceEntry,
    claimed: Arc<AtomicU8>,
    reply: SyncSender<Option<Pixels>>,
}

struct Slot {
    entry: ResourceEntry,
    claimed: Arc<AtomicU8>,
    result: Receiver<Option<Pixels>>,
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.claimed.store(CANCELLED, Ordering::Release);
    }
}

#[derive(Default)]
pub(super) struct Preloader {
    worker: Option<SyncSender<Job>>,
    slots: VecDeque<Slot>,
}

impl Preloader {
    fn start(manager: ResourceManager) -> Option<SyncSender<Job>> {
        let (tx, rx) = mpsc::sync_channel::<Job>(SLOTS);
        std::thread::Builder::new().name("ui-preload".into()).spawn(move || {
            while let Ok(job) = rx.recv() {
                if job.claimed.compare_exchange(QUEUED, RUNNING, Ordering::AcqRel, Ordering::Acquire).is_ok() {
                    let _ = job.reply.send(read_ui(&manager, &job.entry));
                    job.claimed.store(DONE, Ordering::Release);
                }
            }
        }).ok()?;
        Some(tx)
    }

    pub(super) fn predict(&mut self, manager: &ResourceManager, archive: &str, name: &str,
                          missing: impl Fn(&str) -> bool) {
        if !eligible(archive, name) {
            return;
        }
        for step in 1..=2 {
            let Some(next) = sibling(name, step) else { break };
            if !missing(&format!("{archive}:{next}")) {
                continue;
            }
            let Some(entry) = find_runtime_resource(manager, archive, &next) else { continue };
            if entry.packed_size > MAX_BYTES + 16
                || self.slots.iter().any(|slot| same_entry(&entry, &slot.entry)) {
                continue;
            }
            if self.worker.is_none() {
                self.worker = Self::start(manager.clone());
            }
            let Some(tx) = &self.worker else { return };
            let (reply, result) = mpsc::sync_channel(1);
            // Never evict an in-flight job: a later demand must still be able
            // to join it. Cancel queued work atomically before removing it.
            if self.slots.len() == SLOTS {
                let Some(i) = self.slots.iter().position(|slot| {
                    matches!(slot.claimed.compare_exchange(QUEUED, CANCELLED, Ordering::AcqRel, Ordering::Acquire), Ok(_) | Err(DONE))
                }) else { return };
                self.slots.remove(i);
            }
            let claimed = Arc::new(AtomicU8::new(QUEUED));
            let job = Job { entry: entry.clone(), claimed: claimed.clone(), reply };
            if tx.try_send(job).is_err() {
                return;
            }
            self.slots.push_back(Slot { entry, claimed, result });
        }
    }

    pub(super) fn take(&mut self, manager: &ResourceManager, archive: &str, name: &str) -> Option<Pixels> {
        if self.slots.is_empty() {
            return None;
        }
        let current = find_runtime_resource(manager, archive, name)?;
        self.take_entry(&current)
    }

    fn take_entry(&mut self, current: &ResourceEntry) -> Option<Pixels> {
        let index = self.slots.iter().position(|slot| same_entry(current, &slot.entry))?;
        let slot = self.slots.remove(index)?;
        // Steal queued work for the normal synchronous path. If already
        // decoding, join only this exact request, never unrelated queue work.
        if slot.claimed.compare_exchange(QUEUED, CANCELLED, Ordering::AcqRel, Ordering::Acquire).is_ok() {
            return None;
        }
        slot.result.recv().ok()?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_preload_limits_prediction_to_numbered_archive_siblings() {
        assert!(eligible("SYSgrp.arc", "state01"));
        assert!(!eligible("sysgrp.arc", "../state01"));
        assert!(!eligible("other.arc", "state01"));
        assert_eq!(sibling("state009", 1).as_deref(), Some("state010"));
        assert_eq!(sibling("state99", 1), None);
        assert_eq!(sibling("state", 1), None);
    }

    #[test]
    fn ui_preload_bounds_pixels_and_preserves_metadata() {
        let mut bytes = vec![1,0,1,0,32,0,0,0,4,0,1,0,5,0,6,0,3,2,1,255];
        let (image, format, point) = decode_ui(&bytes).unwrap();
        assert_eq!(image.rgba, [1,2,3,255]);
        assert_eq!((format, point), (4, Some([5,6])));
        bytes[..6].copy_from_slice(&[0,8,1,4,8,0]);
        bytes.resize(16 + 2048 * 1025, 0);
        assert!(decode_ui(&bytes).is_none());
    }

    #[test]
    fn ui_preload_rechecks_entry_and_cancels_queued_demand() {
        let mut loader = Preloader::default();
        let mut entry = ResourceEntry { archive_path: "one.arc".into(), entry_name: "state01".into(), packed_size: 20, unpacked_size: None, flags: 0 };
        let claimed = Arc::new(AtomicU8::new(QUEUED));
        let (_tx, result) = mpsc::sync_channel(1);
        loader.slots.push_back(Slot { entry: entry.clone(), claimed: claimed.clone(), result });
        entry.archive_path = "two.arc".into();
        assert!(loader.take_entry(&entry).is_none());
        assert_eq!(loader.slots.len(), 1);
        entry.archive_path = "one.arc".into();
        assert!(loader.take_entry(&entry).is_none());
        assert_eq!(claimed.load(Ordering::Acquire), CANCELLED);
        assert!(loader.slots.is_empty());
    }
}
