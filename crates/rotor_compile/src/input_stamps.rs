//! Binary cache of input file metadata stamps and SHA-256 digests (`.rotor/cache/input-stamps.bin`).
//!
//! Lets warm incremental builds skip re-hashing unchanged source and declaration files (such as
//! `@rbxts/types`) when their `(mtime, size, inode/ctime)` metadata matches the previous build and
//! is outside the racily-clean timestamp window.

use std::fs;

use rotor_support::gopath;
use rustc_hash::FxHashMap;

use crate::output_stamps::FileStamp;

const MAGIC: &[u8; 8] = b"SLOPINST";
const FORMAT_VERSION: u32 = 1;
const CACHE_FILENAME: &str = "input-stamps.bin";

/// Loaded input-stamp cache for one project directory.
#[derive(Debug, Default)]
pub(crate) struct InputStampCache {
	entries: FxHashMap<String, (FileStamp, [u8; 32])>,
}

impl InputStampCache {
	/// Loads `.rotor/cache/input-stamps.bin`, dropping any entry whose mtime falls inside the
	/// racily-clean window relative to the cache file's own mtime. Missing or corrupt files yield
	/// an empty cache.
	#[must_use]
	pub(crate) fn load(project_dir: &str) -> Self {
		let path = cache_path(project_dir);
		let Ok(meta) = fs::metadata(&path) else {
			return Self::default();
		};
		let Some(written) = FileStamp::of(&meta) else {
			return Self::default();
		};
		let Ok(bytes) = fs::read(&path) else {
			return Self::default();
		};
		Self::decode(&bytes, written).unwrap_or_default()
	}

	/// Returns `(stamp, hex_sha256, raw_digest)` when `abs_path` exists on disk as a regular file
	/// and its current metadata matches the cached non-racy stamp.
	#[must_use]
	pub(crate) fn lookup_matching(&self, abs_path: &str) -> Option<(FileStamp, String, [u8; 32])> {
		let &(cached_stamp, digest) = self.entries.get(abs_path)?;
		let meta = fs::metadata(abs_path).ok()?;
		if !meta.is_file() {
			return None;
		}
		let current = FileStamp::of(&meta)?;
		if current != cached_stamp {
			return None;
		}
		Some((current, encode_hex(&digest), digest))
	}

	/// Persists `entries` atomically to `.rotor/cache/input-stamps.bin` (best-effort).
	pub(crate) fn save(project_dir: &str, entries: &[(String, FileStamp, [u8; 32])]) {
		let Some(bytes) = encode(entries) else {
			return;
		};
		let path = cache_path(project_dir);
		let _ = fs::create_dir_all(gopath::dir(&path));
		if crate::envdecl::atomic_write_file(&path, &bytes).is_err() {
			let _ = fs::remove_file(&path);
		}
	}

	fn decode(bytes: &[u8], written: FileStamp) -> Option<Self> {
		if bytes.len() < 16 || &bytes[0..8] != MAGIC {
			return None;
		}
		let version = u32::from_le_bytes(bytes[8..12].try_into().ok()?);
		if version != FORMAT_VERSION {
			return None;
		}
		let count = u32::from_le_bytes(bytes[12..16].try_into().ok()?) as usize;
		let mut cursor = &bytes[16..];
		let mut entries = FxHashMap::with_capacity_and_hasher(count, rustc_hash::FxBuildHasher);
		for _ in 0..count {
			if cursor.len() < 4 {
				return None;
			}
			let len = u32::from_le_bytes(cursor[0..4].try_into().ok()?) as usize;
			cursor = &cursor[4..];
			if cursor.len() < len {
				return None;
			}
			let path = std::str::from_utf8(&cursor[..len]).ok()?.to_owned();
			cursor = &cursor[len..];
			let stamp = FileStamp::read_from(&mut cursor)?;
			if cursor.len() < 32 {
				return None;
			}
			let digest: [u8; 32] = cursor[0..32].try_into().ok()?;
			cursor = &cursor[32..];
			if !stamp.racy(written.mtime) {
				entries.insert(path, (stamp, digest));
			}
		}
		if !cursor.is_empty() {
			return None;
		}
		Some(Self { entries })
	}
}

fn cache_path(project_dir: &str) -> String {
	gopath::join(&[&gopath::from_slash(project_dir), ".rotor", "cache", CACHE_FILENAME])
}

fn encode(entries: &[(String, FileStamp, [u8; 32])]) -> Option<Vec<u8>> {
	let count = u32::try_from(entries.len()).ok()?;
	let mut out = Vec::with_capacity(16 + entries.len() * 128);
	out.extend_from_slice(MAGIC);
	out.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
	out.extend_from_slice(&count.to_le_bytes());
	for (path, stamp, digest) in entries {
		let len = u32::try_from(path.len()).ok()?;
		out.extend_from_slice(&len.to_le_bytes());
		out.extend_from_slice(path.as_bytes());
		stamp.write_to(&mut out);
		out.extend_from_slice(digest);
	}
	Some(out)
}

/// Encodes a 32-byte SHA-256 digest as a 64-character lowercase hex string.
#[must_use]
pub(crate) fn encode_hex(digest: &[u8; 32]) -> String {
	const HEX: &[u8; 16] = b"0123456789abcdef";
	let mut out = String::with_capacity(64);
	for &byte in digest {
		out.push(char::from(HEX[usize::from(byte >> 4)]));
		out.push(char::from(HEX[usize::from(byte & 0x0f)]));
	}
	out
}

/// Decodes a 64-character hex string into a 32-byte SHA-256 digest.
#[must_use]
pub(crate) fn decode_hex(hex: &str) -> Option<[u8; 32]> {
	if hex.len() != 64 {
		return None;
	}
	let mut out = [0u8; 32];
	let bytes = hex.as_bytes();
	for (i, slot) in out.iter_mut().enumerate() {
		let hi = hex_nibble(bytes[i * 2])?;
		let lo = hex_nibble(bytes[i * 2 + 1])?;
		*slot = (hi << 4) | lo;
	}
	Some(out)
}

const fn hex_nibble(byte: u8) -> Option<u8> {
	match byte {
		b'0'..=b'9' => Some(byte - b'0'),
		b'a'..=b'f' => Some(byte - b'a' + 10),
		b'A'..=b'F' => Some(byte - b'A' + 10),
		_ => None,
	}
}

#[cfg(test)]
mod tests {
	use std::time::{Duration, SystemTime};

	use super::*;

	#[test]
	fn round_trip_and_racy_filter() {
		let temp = tempfile::tempdir().expect("tempdir");
		let dir = temp.path().to_string_lossy().into_owned();
		let file_path = temp.path().join("src.ts");
		fs::write(&file_path, "export const x = 1;\n").expect("write src.ts");

		// Backdate src.ts so it is well outside any racily-clean window.
		let old_time = SystemTime::now() - Duration::from_secs(60);
		let file = fs::File::options().write(true).open(&file_path).expect("open src.ts");
		file.set_modified(old_time).expect("backdate src.ts");
		drop(file);
		// Backdating bumps the ctime to now; let it age out of the racily-clean margin (10 ms on
		// Linux) before the stamps file is written.
		std::thread::sleep(Duration::from_millis(50));

		let abs = file_path.to_string_lossy().into_owned();
		let meta = fs::metadata(&abs).expect("meta");
		let stamp = FileStamp::of(&meta).expect("stamp");
		let digest = [0x42u8; 32];

		InputStampCache::save(&dir, &[(abs.clone(), stamp, digest)]);

		let loaded = InputStampCache::load(&dir);
		let matched = loaded.lookup_matching(&abs).expect("matching stamp");
		assert_eq!(matched.0, stamp);
		assert_eq!(matched.1, encode_hex(&digest));
		assert_eq!(matched.2, digest);

		// Mutating the file invalidates the cached stamp.
		fs::write(&file_path, "export const x = 222;\n").expect("rewrite src.ts");
		assert!(loaded.lookup_matching(&abs).is_none());
	}

	#[test]
	fn corrupt_or_missing_cache_returns_empty() {
		let temp = tempfile::tempdir().expect("tempdir");
		let dir = temp.path().to_string_lossy().into_owned();
		assert!(InputStampCache::load(&dir).entries.is_empty());

		let path = cache_path(&dir);
		fs::create_dir_all(gopath::dir(&path)).expect("mkdir");
		fs::write(&path, b"corrupt-bytes").expect("write corrupt");
		assert!(InputStampCache::load(&dir).entries.is_empty());
	}
}
