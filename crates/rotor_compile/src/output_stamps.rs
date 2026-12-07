//! Not a Go file: each output's stat fields beside its content hash.
//!
//! Validating the previous build's output hashes (`validatedOutputHashes`) reads only the files
//! whose stat changed; Go reads and hashes every output on every build. A file whose size,
//! modification and status-change/creation times, and inode/attributes all match the recorded ones
//! holds the recorded content. The cache lives in `.rotor/cache`, is a pure accelerator, and is
//! trusted on Unix and Windows; elsewhere every output is read.

use std::collections::BTreeMap;
use std::fs;
use std::sync::Mutex;

use rotor_support::gopath;
use rustc_hash::FxHashMap;

use crate::project::lock;

const STAMPS_MAGIC: &[u8; 8] = b"SLOPSTMP";
const STAMPS_VERSION: u32 = 1;

/// The stat fields of one file that any content change updates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FileStamp {
	pub(crate) len: u64,
	pub(crate) mtime: i128,
	pub(crate) ctime: i128,
	pub(crate) ino: u64,
	pub(crate) dev: u64,
}

impl FileStamp {
	/// The stamp of a regular file's metadata; `None` off Unix and Windows.
	#[cfg(unix)]
	#[expect(clippy::unnecessary_wraps, reason = "the stamp is `None` off Unix and Windows")]
	pub(crate) fn of(metadata: &fs::Metadata) -> Option<Self> {
		use std::os::unix::fs::MetadataExt;
		Some(Self {
			len: metadata.len(),
			mtime: i128::from(metadata.mtime()) * 1_000_000_000 + i128::from(metadata.mtime_nsec()),
			ctime: i128::from(metadata.ctime()) * 1_000_000_000 + i128::from(metadata.ctime_nsec()),
			ino: metadata.ino(),
			dev: metadata.dev(),
		})
	}

	/// The stamp of a regular file's metadata; `None` off Unix and Windows.
	#[cfg(windows)]
	#[expect(clippy::unnecessary_wraps, reason = "the stamp is `None` off Unix and Windows")]
	pub(crate) fn of(metadata: &fs::Metadata) -> Option<Self> {
		use std::os::windows::fs::MetadataExt;
		Some(Self {
			len: metadata.file_size(),
			mtime: i128::from(metadata.last_write_time()),
			ctime: i128::from(metadata.creation_time()),
			ino: u64::from(metadata.file_attributes()),
			dev: 0,
		})
	}

	/// The stamp of a regular file's metadata; `None` off Unix and Windows.
	#[cfg(not(any(unix, windows)))]
	pub(crate) const fn of(_metadata: &fs::Metadata) -> Option<Self> {
		None
	}
}

/// 20 ms in 100-ns NTFS FILETIME units, covering Windows's ~15.625 ms timer tick granularity.
#[cfg(any(windows, test))]
const WINDOWS_RACY_MARGIN_100NS: i128 = 200_000;

/// 10 ms in nanoseconds, covering Linux `CLOCK_REALTIME_COARSE` jiffies on ext4/tmpfs.
#[cfg(any(target_os = "linux", test))]
const LINUX_RACY_MARGIN_NS: i128 = 10_000_000;

const fn is_racy_with_margin(mtime: i128, ctime: i128, written: i128, margin: i128) -> bool {
	mtime.saturating_add(margin) >= written || ctime.saturating_add(margin) >= written
}

impl FileStamp {
	/// Git's "racily clean" test: whether the file may have changed again since this stamp
	/// without changing it. A file written in the same timestamp tick as the stamps file, or
	/// later, can be rewritten with the same size and times; `written` is the stamps file's mtime,
	/// from the same clock and at the same granularity as the file's times.
	pub(crate) const fn racy(&self, written: i128) -> bool {
		#[cfg(windows)]
		{
			is_racy_with_margin(self.mtime, self.ctime, written, WINDOWS_RACY_MARGIN_100NS)
		}
		#[cfg(target_os = "linux")]
		{
			is_racy_with_margin(self.mtime, self.ctime, written, LINUX_RACY_MARGIN_NS)
		}
		#[cfg(not(any(windows, target_os = "linux")))]
		{
			is_racy_with_margin(self.mtime, self.ctime, written, 0)
		}
	}

	/// Compares directory metadata fields (ignoring `len`, which varies by filesystem).
	pub(crate) const fn dir_matches(&self, other: &Self) -> bool {
		self.mtime == other.mtime && self.ctime == other.ctime && self.ino == other.ino && self.dev == other.dev
	}

	/// Encodes this stamp as 56 fixed little-endian bytes.
	pub(crate) fn write_to(&self, out: &mut Vec<u8>) {
		out.extend_from_slice(&self.len.to_le_bytes());
		out.extend_from_slice(&self.mtime.to_le_bytes());
		out.extend_from_slice(&self.ctime.to_le_bytes());
		out.extend_from_slice(&self.ino.to_le_bytes());
		out.extend_from_slice(&self.dev.to_le_bytes());
	}

	/// Decodes a stamp written by [`Self::write_to`].
	pub(crate) fn read_from(input: &mut &[u8]) -> Option<Self> {
		if input.len() < 56 {
			return None;
		}
		let len = u64::from_le_bytes(input[0..8].try_into().ok()?);
		let mtime = i128::from_le_bytes(input[8..24].try_into().ok()?);
		let ctime = i128::from_le_bytes(input[24..40].try_into().ok()?);
		let ino = u64::from_le_bytes(input[40..48].try_into().ok()?);
		let dev = u64::from_le_bytes(input[48..56].try_into().ok()?);
		*input = &input[56..];
		Some(Self {
			len,
			mtime,
			ctime,
			ino,
			dev,
		})
	}
}

/// The output stamps a build read and the ones it observed.
#[derive(Default)]
pub(crate) struct OutputStamps {
	loaded: FxHashMap<String, (FileStamp, String)>,
	observed: Mutex<FxHashMap<String, (FileStamp, String)>>,
}

/// The cache file under the project directory.
fn stamps_path(project_dir: &str) -> String {
	gopath::join(&[project_dir, ".rotor", "cache", "output-stamps"])
}

impl OutputStamps {
	/// The stamps the last build recorded in `project_dir`; none when the file is missing or
	/// malformed.
	///
	/// A racily clean stamp ([`FileStamp::racy`]) is left out, so the file is hashed again and the
	/// next stamps file, written later, records it.
	pub(crate) fn load(project_dir: &str) -> Self {
		let path = stamps_path(project_dir);
		let Some(written) = fs::metadata(&path).ok().and_then(|metadata| FileStamp::of(&metadata)) else {
			return Self::default();
		};
		let Ok(bytes) = fs::read(&path) else {
			return Self::default();
		};
		let Some(loaded) = decode_stamps(&bytes, written.mtime) else {
			return Self::default();
		};
		Self {
			loaded,
			observed: Mutex::default(),
		}
	}

	/// Whether `key`'s file, whose metadata is `stamp`, still holds content hashing to `hash`.
	pub(crate) fn holds(&self, key: &str, stamp: Option<FileStamp>, hash: &str) -> bool {
		stamp.is_some_and(|stamp| {
			self.loaded
				.get(key)
				.is_some_and(|(loaded, loaded_hash)| *loaded == stamp && loaded_hash == hash)
		})
	}

	/// Records that `key`'s file, whose metadata is `stamp`, holds content hashing to `hash`.
	#[cfg(all(test, unix))]
	pub(crate) fn observe(&self, key: &str, stamp: Option<FileStamp>, hash: &str) {
		if let Some(stamp) = stamp {
			lock(&self.observed).insert(key.to_owned(), (stamp, hash.to_owned()));
		}
	}

	/// Records a batch of `(key, stamp, hash)` observations under a single lock acquisition.
	pub(crate) fn observe_batch<I>(&self, entries: I)
	where
		I: IntoIterator<Item = (String, FileStamp, String)>,
	{
		let mut observed = lock(&self.observed);
		for (key, stamp, hash) in entries {
			observed.insert(key, (stamp, hash));
		}
	}

	/// Snapshot of all stamps observed or validated during this build, with decoded SHA-256
	/// digests, for zero-re-stat `fast_noop` persistence.
	pub(crate) fn observed_stamps(&self) -> FxHashMap<String, (FileStamp, [u8; 32])> {
		let observed = lock(&self.observed);
		let mut out = FxHashMap::with_capacity_and_hasher(observed.len(), rustc_hash::FxBuildHasher);
		for (key, (stamp, hash)) in &*observed {
			if let Some(digest) = crate::input_stamps::decode_hex(hash) {
				out.insert(key.clone(), (*stamp, digest));
			}
		}
		drop(observed);
		out
	}

	/// Writes the stamps observed for `outputs` (manifest key to hash), unless they are the ones
	/// loaded. A failure leaves the old file, which the next build checks file by file anyway.
	pub(crate) fn persist(&self, project_dir: &str, outputs: &BTreeMap<String, String>) {
		let observed = lock(&self.observed);
		let mut entries: Vec<(&str, FileStamp, &str)> = Vec::with_capacity(outputs.len());
		let mut unchanged = true;
		for (key, hash) in outputs {
			let Some((stamp, observed_hash)) = observed.get(key) else {
				continue;
			};
			if observed_hash != hash {
				continue;
			}
			unchanged &= self
				.loaded
				.get(key)
				.is_some_and(|(loaded_stamp, loaded_hash)| loaded_stamp == stamp && loaded_hash == hash);
			entries.push((key.as_str(), *stamp, hash.as_str()));
		}
		if unchanged && entries.len() == self.loaded.len() {
			return;
		}
		let mut bytes = Vec::with_capacity(16 + entries.len() * 144);
		bytes.extend_from_slice(STAMPS_MAGIC);
		bytes.extend_from_slice(&STAMPS_VERSION.to_le_bytes());
		let Ok(count) = u32::try_from(entries.len()) else {
			return;
		};
		bytes.extend_from_slice(&count.to_le_bytes());
		for (key, stamp, hash) in entries {
			let (Ok(hash_len), Ok(key_len)) = (u16::try_from(hash.len()), u32::try_from(key.len())) else {
				return;
			};
			stamp.write_to(&mut bytes);
			bytes.extend_from_slice(&hash_len.to_le_bytes());
			bytes.extend_from_slice(hash.as_bytes());
			bytes.extend_from_slice(&key_len.to_le_bytes());
			bytes.extend_from_slice(key.as_bytes());
		}
		drop(observed);
		let path = stamps_path(project_dir);
		let _ = fs::create_dir_all(gopath::dir(&path));
		let _ = crate::envdecl::atomic_write_file(&path, &bytes);
	}
}

fn decode_stamps(bytes: &[u8], written_mtime: i128) -> Option<FxHashMap<String, (FileStamp, String)>> {
	if bytes.len() < 16 || &bytes[0..8] != STAMPS_MAGIC {
		return None;
	}
	let version = u32::from_le_bytes(bytes[8..12].try_into().ok()?);
	if version != STAMPS_VERSION {
		return None;
	}
	let count = u32::from_le_bytes(bytes[12..16].try_into().ok()?) as usize;
	let mut cursor = &bytes[16..];
	let mut loaded = FxHashMap::with_capacity_and_hasher(count, rustc_hash::FxBuildHasher);
	for _ in 0..count {
		let stamp = FileStamp::read_from(&mut cursor)?;
		if cursor.len() < 2 {
			return None;
		}
		let hash_len = usize::from(u16::from_le_bytes(cursor[0..2].try_into().ok()?));
		cursor = &cursor[2..];
		if cursor.len() < hash_len + 4 {
			return None;
		}
		let hash = std::str::from_utf8(&cursor[..hash_len]).ok()?;
		cursor = &cursor[hash_len..];
		let key_len = u32::from_le_bytes(cursor[0..4].try_into().ok()?) as usize;
		cursor = &cursor[4..];
		if cursor.len() < key_len {
			return None;
		}
		let key = std::str::from_utf8(&cursor[..key_len]).ok()?;
		cursor = &cursor[key_len..];
		if !stamp.racy(written_mtime) {
			loaded.insert(key.to_owned(), (stamp, hash.to_owned()));
		}
	}
	cursor.is_empty().then_some(loaded)
}

// Uses Unix nanosecond timestamps; Windows FILETIME margin behavior is covered in `racy_margin_tests`.
#[cfg(all(test, unix))]
mod tests {
	use std::collections::BTreeMap;
	use std::time::{Duration, SystemTime};

	use super::{FileStamp, OutputStamps, stamps_path};

	const SECOND: i128 = 1_000_000_000;

	const fn stamp(mtime: i128, ctime: i128) -> FileStamp {
		FileStamp {
			len: 6,
			mtime,
			ctime,
			ino: 7,
			dev: 8,
		}
	}

	/// A file whose mtime or ctime is not older than the stamps file may have changed again in
	/// the same timestamp tick without changing its stamp, so the next build must hash it again;
	/// an older stamp is trusted.
	#[test]
	fn load_leaves_out_racily_clean_stamps() {
		let temp = crate::tests::Temp::new();
		let dir = temp.dir();
		let written = SystemTime::UNIX_EPOCH + Duration::from_hours(500_000);
		let at = i128::from(1_800_000_000_u32) * SECOND;
		let cases = [
			("old.luau", stamp(at - SECOND, at - SECOND)),
			("same-tick-mtime.luau", stamp(at, at - SECOND)),
			("same-tick-ctime.luau", stamp(at - SECOND, at)),
			("later.luau", stamp(at + SECOND, at + SECOND)),
		];
		let stamps = OutputStamps::default();
		let mut outputs = BTreeMap::new();
		for (key, file_stamp) in cases {
			stamps.observe(key, Some(file_stamp), "hash");
			outputs.insert(key.to_owned(), "hash".to_owned());
		}
		stamps.persist(&dir, &outputs);
		let file = std::fs::File::options()
			.write(true)
			.open(stamps_path(&dir))
			.expect("the stamps file opens");
		file.set_modified(written).expect("the stamps file's mtime sets");

		let loaded = OutputStamps::load(&dir);
		let trusted: Vec<&str> = cases
			.iter()
			.filter(|(key, file_stamp)| loaded.holds(key, Some(*file_stamp), "hash"))
			.map(|(key, _)| *key)
			.collect();
		assert_eq!(trusted, ["old.luau"], "trusted stamps");
	}

	#[test]
	fn legacy_text_or_corrupt_stamps_fall_back_to_empty() {
		let temp = crate::tests::Temp::new();
		let dir = temp.dir();
		let path = stamps_path(&dir);
		std::fs::create_dir_all(rotor_support::gopath::dir(&path)).expect("create cache dir");
		std::fs::write(&path, "deadbeef\t10\t100\t100\t1\t2\tout/main.luau\n").expect("write legacy text");
		let loaded = OutputStamps::load(&dir);
		assert!(!loaded.holds("out/main.luau", Some(stamp(100, 100)), "deadbeef"));
	}
}

#[cfg(test)]
mod racy_margin_tests {
	use super::{LINUX_RACY_MARGIN_NS, WINDOWS_RACY_MARGIN_100NS, is_racy_with_margin};

	#[test]
	fn racy_with_margin_accounts_for_tick_granularity() {
		let written = 100_000_000;
		assert!(!is_racy_with_margin(written - 1, written - 1, written, 0));
		assert!(is_racy_with_margin(written, written - 1, written, 0));
		assert!(is_racy_with_margin(written - 1, written, written, 0));

		// Within 20 ms of `written` is treated as racy on Windows; strictly older is trusted.
		assert!(is_racy_with_margin(
			written - WINDOWS_RACY_MARGIN_100NS,
			written - WINDOWS_RACY_MARGIN_100NS - 1,
			written,
			WINDOWS_RACY_MARGIN_100NS,
		));
		assert!(!is_racy_with_margin(
			written - WINDOWS_RACY_MARGIN_100NS - 1,
			written - WINDOWS_RACY_MARGIN_100NS - 1,
			written,
			WINDOWS_RACY_MARGIN_100NS,
		));

		// Within 10 ms of `written` is treated as racy on Linux (`CLOCK_REALTIME_COARSE`).
		assert!(is_racy_with_margin(
			written - LINUX_RACY_MARGIN_NS,
			written - LINUX_RACY_MARGIN_NS - 1,
			written,
			LINUX_RACY_MARGIN_NS,
		));
		assert!(!is_racy_with_margin(
			written - LINUX_RACY_MARGIN_NS - 1,
			written - LINUX_RACY_MARGIN_NS - 1,
			written,
			LINUX_RACY_MARGIN_NS,
		));
	}
}
