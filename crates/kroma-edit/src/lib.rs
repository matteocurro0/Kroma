//! Kroma's non-destructive edit format.
//!
//! Each photo gets a sidecar file next to it (`IMG_0001.CR3` → `IMG_0001.CR3.kroma`), a small
//! JSON document. It does not store the final slider values: it stores the **operation log**
//! that produced them. Three properties follow, and the sync feature depends on all of them:
//!
//! - **Deterministic merge.** Every operation carries a [`Stamp`] (Lamport clock + device),
//!   which totally orders operations across devices. Merging two copies is a set union, so
//!   `a ∪ b` and `b ∪ a` give the same document and the same result.
//! - **Conflict detection.** Each operation records the stamp of the last operation on the
//!   same setting that its device had seen ([`Op::parent`]). Two operations on one setting
//!   with the same parent were made without knowing about each other: that is a conflict.
//!   The later stamp wins, and the conflict is reported so the UI can show it.
//! - **Resolution independence.** Values are plain parameters (and, later, masks as
//!   normalised shapes and strokes), never pixels, so an edit made on a reduced copy applies
//!   unchanged to the original.
//!
//! [`EditDocument::process_version`] pins the develop pipeline version a photo was edited
//! with, so pipeline improvements never silently change finished photos.

mod params;

pub use params::{DevelopSettings, Param};

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Version of the sidecar file layout. Bump on incompatible changes.
pub const FORMAT_VERSION: u32 = 1;

/// Version of the develop pipeline that new edits are made with.
pub const CURRENT_PROCESS_VERSION: u32 = 1;

/// Extension appended to the photo's file name to form its sidecar.
pub const SIDECAR_EXTENSION: &str = "kroma";

/// The sidecar path for a photo: the full file name plus `.kroma`, so `a.CR3` and `a.JPG`
/// in the same folder never share a sidecar.
#[must_use]
pub fn sidecar_path(photo: &Path) -> PathBuf {
    let mut name = photo.file_name().unwrap_or_default().to_os_string();
    name.push(".");
    name.push(SIDECAR_EXTENSION);
    photo.with_file_name(name)
}

/// Identifies one installation of Kroma. Random, chosen once per device.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct DeviceId(pub u64);

/// Lamport timestamp: orders operations across devices without trusting wall clocks.
/// Ordered by `clock`, then by `device` to break ties.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Stamp {
    /// Lamport counter: greater than every stamp the device had seen when it wrote this.
    pub clock: u64,
    /// The device that wrote the operation.
    pub device: DeviceId,
}

/// Flag state, as in pick / reject.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Flag {
    /// Neither picked nor rejected.
    #[default]
    None,
    /// Picked.
    Pick,
    /// Rejected.
    Reject,
}

/// Colour label.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[allow(missing_docs)]
pub enum ColorLabel {
    Red,
    Yellow,
    Green,
    Blue,
    Purple,
}

/// One user action.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Change {
    /// Set a develop parameter. Out-of-range values are clamped when read.
    Set {
        /// Which parameter.
        param: Param,
        /// The new value.
        value: f32,
    },
    /// Star rating, 0 to 5.
    Rating {
        /// Stars.
        stars: u8,
    },
    /// Pick / reject flag.
    Flag {
        /// The flag.
        flag: Flag,
    },
    /// Colour label, or none.
    Label {
        /// The label.
        label: Option<ColorLabel>,
    },
    /// Reset every develop parameter to its default.
    ResetDevelop,
}

/// What a [`Change`] writes to; operations on the same key can conflict.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Key {
    /// One develop parameter.
    Param(Param),
    /// The star rating.
    Rating,
    /// The flag.
    Flag,
    /// The colour label.
    Label,
    /// All develop parameters at once.
    AllDevelop,
}

impl Change {
    /// The setting this change writes.
    #[must_use]
    pub fn key(&self) -> Key {
        match self {
            Self::Set { param, .. } => Key::Param(*param),
            Self::Rating { .. } => Key::Rating,
            Self::Flag { .. } => Key::Flag,
            Self::Label { .. } => Key::Label,
            Self::ResetDevelop => Key::AllDevelop,
        }
    }
}

/// A [`Change`] with its position in the log.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Op {
    /// When and where it was made.
    pub stamp: Stamp,
    /// The last operation on the same key that the writing device had seen, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<Stamp>,
    /// What it does.
    #[serde(flatten)]
    pub change: Change,
}

/// Two operations on the same setting made without knowledge of each other.
#[derive(Clone, Debug, PartialEq)]
pub struct Conflict {
    /// The setting both wrote.
    pub key: Key,
    /// The operation whose value is kept (the later stamp).
    pub kept: Stamp,
    /// The operation whose value lost.
    pub lost: Stamp,
}

/// The current values a log produces.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EditState {
    /// Develop parameters.
    pub develop: DevelopSettings,
    /// Star rating, 0 to 5.
    pub rating: u8,
    /// Pick / reject.
    pub flag: Flag,
    /// Colour label.
    pub label: Option<ColorLabel>,
}

/// Errors reading or writing a sidecar.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The file was written by a newer Kroma whose format this build cannot read.
    #[error(
        "sidecar format {found} is newer than this Kroma supports ({FORMAT_VERSION}); update Kroma"
    )]
    NewerFormat {
        /// Format found in the file.
        found: u32,
    },
    /// Not valid JSON, or not a Kroma sidecar.
    #[error("invalid sidecar: {0}")]
    Parse(#[from] serde_json::Error),
    /// Reading or writing the file failed.
    #[error("sidecar I/O: {0}")]
    Io(#[from] std::io::Error),
}

/// The contents of one sidecar file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EditDocument {
    /// Sidecar layout version, see [`FORMAT_VERSION`].
    pub format: u32,
    /// Develop pipeline version, see [`CURRENT_PROCESS_VERSION`].
    pub process_version: u32,
    /// Operations, sorted by stamp, no duplicates.
    ops: Vec<Op>,
}

impl Default for EditDocument {
    fn default() -> Self {
        Self {
            format: FORMAT_VERSION,
            process_version: CURRENT_PROCESS_VERSION,
            ops: Vec::new(),
        }
    }
}

impl EditDocument {
    /// An empty document for a photo never edited before.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The operation log, oldest first.
    #[must_use]
    pub fn ops(&self) -> &[Op] {
        &self.ops
    }

    fn last_on(&self, key: Key) -> Option<Stamp> {
        self.ops
            .iter()
            .rev()
            .find(|op| op.change.key() == key)
            .map(|op| op.stamp)
    }

    /// Records `change` made on `device` and returns its stamp.
    pub fn apply(&mut self, device: DeviceId, change: Change) -> Stamp {
        let clock = self.ops.last().map_or(0, |op| op.stamp.clock) + 1;
        let stamp = Stamp { clock, device };
        let parent = self.last_on(change.key());
        self.ops.push(Op {
            stamp,
            parent,
            change,
        });
        stamp
    }

    /// Merges `other` into `self` (set union of operations) and returns the conflicts
    /// between operations that only one side had. The result is the same whichever side
    /// is merged into which.
    pub fn merge(&mut self, other: &EditDocument) -> Vec<Conflict> {
        let mut by_stamp: BTreeMap<Stamp, Op> =
            self.ops.drain(..).map(|op| (op.stamp, op)).collect();
        for op in &other.ops {
            by_stamp.entry(op.stamp).or_insert_with(|| op.clone());
        }
        self.ops = by_stamp.into_values().collect();
        self.process_version = self.process_version.max(other.process_version);
        self.conflicts()
    }

    /// Every pair of operations on the same key that share a parent, i.e. were made
    /// concurrently. The later stamp is the one whose value is in effect.
    #[must_use]
    pub fn conflicts(&self) -> Vec<Conflict> {
        let mut seen: BTreeMap<(Key, Option<Stamp>), Stamp> = BTreeMap::new();
        let mut out = Vec::new();
        for op in &self.ops {
            let key = op.change.key();
            if let Some(&earlier) = seen.get(&(key, op.parent))
                && earlier.device != op.stamp.device
            {
                out.push(Conflict {
                    key,
                    kept: op.stamp,
                    lost: earlier,
                });
            }
            seen.insert((key, op.parent), op.stamp);
        }
        out
    }

    /// Replays the log into current values.
    #[must_use]
    pub fn state(&self) -> EditState {
        let mut s = EditState::default();
        for op in &self.ops {
            match &op.change {
                Change::Set { param, value } => s.develop.set(*param, *value),
                Change::Rating { stars } => s.rating = (*stars).min(5),
                Change::Flag { flag } => s.flag = *flag,
                Change::Label { label } => s.label = *label,
                Change::ResetDevelop => s.develop = DevelopSettings::default(),
            }
        }
        s
    }

    /// Serialises to pretty JSON.
    pub fn to_json(&self) -> Result<String, Error> {
        Ok(serde_json::to_string_pretty(self)?)
    }

    /// Parses a sidecar, refusing files from a newer format instead of misreading them.
    pub fn from_json(text: &str) -> Result<Self, Error> {
        #[derive(Deserialize)]
        struct Header {
            format: u32,
        }
        let header: Header = serde_json::from_str(text)?;
        if header.format > FORMAT_VERSION {
            return Err(Error::NewerFormat {
                found: header.format,
            });
        }
        let mut doc: Self = serde_json::from_str(text)?;
        doc.ops.sort_by_key(|op| op.stamp);
        doc.ops.dedup_by_key(|op| op.stamp);
        Ok(doc)
    }

    /// Loads the sidecar of `photo`, or an empty document if it has none yet.
    pub fn load_for(photo: &Path) -> Result<Self, Error> {
        match std::fs::read_to_string(sidecar_path(photo)) {
            Ok(text) => Self::from_json(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::new()),
            Err(e) => Err(e.into()),
        }
    }

    /// Writes the sidecar of `photo` atomically (temporary file, then rename), so a crash
    /// never leaves a half-written sidecar.
    pub fn save_for(&self, photo: &Path) -> Result<(), Error> {
        let path = sidecar_path(photo);
        let mut tmp = path.clone().into_os_string();
        tmp.push(".tmp");
        std::fs::write(&tmp, self.to_json()?)?;
        std::fs::rename(&tmp, &path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PC: DeviceId = DeviceId(1);
    const PHONE: DeviceId = DeviceId(2);

    fn set(param: Param, value: f32) -> Change {
        Change::Set { param, value }
    }

    #[test]
    fn sidecar_keeps_the_full_file_name() {
        assert_eq!(
            sidecar_path(Path::new("/p/IMG_1.CR3")),
            Path::new("/p/IMG_1.CR3.kroma")
        );
        assert_eq!(
            sidecar_path(Path::new("IMG_1.JPG")),
            Path::new("IMG_1.JPG.kroma")
        );
    }

    #[test]
    fn state_replays_in_order_and_reset_clears_develop_only() {
        let mut d = EditDocument::new();
        d.apply(PC, set(Param::Exposure, 1.0));
        d.apply(PC, Change::Rating { stars: 4 });
        d.apply(PC, set(Param::Exposure, 0.5));
        assert_eq!(d.state().develop.get(Param::Exposure), 0.5);
        d.apply(PC, Change::ResetDevelop);
        let s = d.state();
        assert_eq!(s.develop, DevelopSettings::default());
        assert_eq!(s.rating, 4);
    }

    #[test]
    fn json_round_trips() {
        let mut d = EditDocument::new();
        d.apply(PC, set(Param::Temperature, -0.3));
        d.apply(
            PC,
            Change::Label {
                label: Some(ColorLabel::Green),
            },
        );
        d.apply(PC, Change::Flag { flag: Flag::Pick });
        let back = EditDocument::from_json(&d.to_json().unwrap()).unwrap();
        assert_eq!(back, d);
    }

    #[test]
    fn newer_format_is_refused() {
        let text = r#"{"format": 99, "process_version": 1, "ops": []}"#;
        assert!(matches!(
            EditDocument::from_json(text),
            Err(Error::NewerFormat { found: 99 })
        ));
    }

    #[test]
    fn merge_is_order_independent() {
        let mut base = EditDocument::new();
        base.apply(PC, set(Param::Exposure, 1.0));

        let mut pc = base.clone();
        pc.apply(PC, set(Param::Contrast, 0.2));
        let mut phone = base.clone();
        phone.apply(PHONE, set(Param::Shadows, 0.4));

        let mut a = pc.clone();
        a.merge(&phone);
        let mut b = phone.clone();
        b.merge(&pc);
        assert_eq!(a, b);
        let s = a.state();
        assert_eq!(s.develop.get(Param::Contrast), 0.2);
        assert_eq!(s.develop.get(Param::Shadows), 0.4);
        assert!(a.conflicts().is_empty(), "different sliders never conflict");
    }

    #[test]
    fn concurrent_edits_of_one_slider_are_reported_and_resolved_the_same_everywhere() {
        let mut base = EditDocument::new();
        base.apply(PC, set(Param::Exposure, 0.0));

        let mut pc = base.clone();
        pc.apply(PC, set(Param::Exposure, 1.0));
        let mut phone = base.clone();
        phone.apply(PHONE, set(Param::Exposure, -1.0));

        let mut a = pc.clone();
        let conflicts_a = a.merge(&phone);
        let mut b = phone.clone();
        let conflicts_b = b.merge(&pc);
        assert_eq!(conflicts_a, conflicts_b);
        assert_eq!(conflicts_a.len(), 1);
        assert_eq!(conflicts_a[0].key, Key::Param(Param::Exposure));
        assert_eq!(a.state(), b.state());
    }

    #[test]
    fn sequential_edits_after_sync_are_not_conflicts() {
        let mut pc = EditDocument::new();
        pc.apply(PC, set(Param::Exposure, 1.0));
        let mut phone = pc.clone();
        phone.apply(PHONE, set(Param::Exposure, 2.0)); // phone saw the PC's edit
        pc.merge(&phone);
        assert!(pc.conflicts().is_empty());
        assert_eq!(pc.state().develop.get(Param::Exposure), 2.0);
    }

    #[test]
    fn save_and_load_next_to_the_photo() {
        let dir = std::env::temp_dir().join(format!("kroma-edit-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let photo = dir.join("IMG_0001.CR3");
        assert_eq!(EditDocument::load_for(&photo).unwrap(), EditDocument::new());
        let mut d = EditDocument::new();
        d.apply(PC, set(Param::Vibrance, 0.3));
        d.save_for(&photo).unwrap();
        assert_eq!(EditDocument::load_for(&photo).unwrap(), d);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
