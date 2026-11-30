//! `outputwriter_manifest.go`: validating the previous build's output hashes and indexing which
//! manifest outputs exist.

use std::collections::{BTreeMap, HashMap, HashSet};

use rotor_support::gopath;
use rustc_hash::FxHashMap;

use crate::output_stamps::FileStamp;
use crate::outputwriter::OutputWriter;
use crate::package_layout::hex_sha256;
use crate::parallelwrite::{WRITE_SYNC_CUTOFF, parallel_fold_with_cutoff, write_workers};

/// Minimum outputs in a parent directory before Windows batches metadata lookups via `read_dir`.
#[cfg(windows)]
const WINDOWS_DIR_BATCH_THRESHOLD: usize = 4;

/// Reads a single directory once and collects `FileStamp`s for every regular non-symlink file,
/// keyed by filename (lowercased when `!case_sensitive`).
///
/// On Windows, `fs::read_dir` + `DirEntry::metadata()` reuses the `WIN32_FIND_DATA` returned by
/// `FindFirstFile`/`FindNextFile` (avoiding per-file `CreateFile` + `GetFileInformationByHandle`
/// + `CloseHandle` Defender hooks).
#[cfg(any(windows, test))]
fn read_dir_stamps(dir: &str, case_sensitive: bool) -> Option<FxHashMap<String, FileStamp>> {
	let entries = std::fs::read_dir(dir).ok()?;
	let mut map = FxHashMap::default();
	for entry in entries {
		let Ok(entry) = entry else {
			continue;
		};
		let Ok(file_type) = entry.file_type() else {
			continue;
		};
		if !file_type.is_file() || file_type.is_symlink() {
			continue;
		}
		let Ok(meta) = entry.metadata() else {
			continue;
		};
		let Some(stamp) = FileStamp::of(&meta) else {
			continue;
		};
		let mut name = entry.file_name().to_string_lossy().into_owned();
		if !case_sensitive {
			name = name.to_lowercase();
		}
		map.insert(name, stamp);
	}
	Some(map)
}

impl OutputWriter {
	/// `validatedOutputHashes`: the outputs whose file on disk still has the recorded hash.
	pub(crate) fn validated_output_hashes(&self, outputs: &BTreeMap<String, String>) -> FxHashMap<String, String> {
		if outputs.is_empty() {
			return FxHashMap::default();
		}
		let mut items: Vec<(&String, &String, String)> = Vec::with_capacity(outputs.len());
		let mut confined_parents: FxHashMap<String, bool> = FxHashMap::default();
		for (path, hash) in outputs {
			let Some(key) = normalize_output_presence_key(path, self.case_sensitive) else {
				continue;
			};
			if !gopath::is_local(&gopath::from_slash(&key)) {
				continue;
			}
			let absolute = gopath::join(&[&self.project_dir, &gopath::from_slash(&key)]);
			let parent = gopath::dir(&key);
			let confined = *confined_parents
				.entry(parent)
				.or_insert_with(|| self.confine_parent(&absolute).is_ok());
			if !confined {
				continue;
			}
			items.push((path, hash, absolute));
		}

		#[cfg(windows)]
		let dir_batches: FxHashMap<String, FxHashMap<String, FileStamp>> = {
			let mut counts: FxHashMap<String, usize> = FxHashMap::default();
			for (_, _, absolute) in &items {
				*counts.entry(gopath::dir(absolute)).or_insert(0) += 1;
			}
			let mut batches = FxHashMap::default();
			for (dir, count) in counts {
				if count >= WINDOWS_DIR_BATCH_THRESHOLD
					&& let Some(stamps) = read_dir_stamps(&dir, self.case_sensitive)
				{
					batches.insert(dir, stamps);
				}
			}
			batches
		};

		let chunks = parallel_fold_with_cutoff(
			write_workers(),
			WRITE_SYNC_CUTOFF,
			&items,
			|acc: &mut Vec<(String, String, Option<FileStamp>)>, (path, hash, absolute)| {
				#[cfg(windows)]
				let stamp = {
					let parent = gopath::dir(absolute);
					if let Some(batch) = dir_batches.get(&parent) {
						let mut base = gopath::base(absolute);
						if !self.case_sensitive {
							base = base.to_lowercase();
						}
						let Some(&stamp) = batch.get(&base) else {
							return Ok(());
						};
						Some(stamp)
					} else {
						let Ok(metadata) = std::fs::symlink_metadata(absolute) else {
							return Ok(());
						};
						if !metadata.file_type().is_file() {
							return Ok(());
						}
						FileStamp::of(&metadata)
					}
				};
				#[cfg(not(windows))]
				let stamp = {
					let Ok(metadata) = std::fs::symlink_metadata(absolute) else {
						return Ok(());
					};
					if !metadata.file_type().is_file() {
						return Ok(());
					}
					FileStamp::of(&metadata)
				};
				if self.stamps.holds(path, stamp, hash) {
					acc.push(((*path).clone(), (*hash).clone(), stamp));
					return Ok(());
				}
				let Ok(contents) = std::fs::read(absolute) else {
					return Ok(());
				};
				if hex_sha256(&contents) == **hash {
					acc.push(((*path).clone(), (*hash).clone(), stamp));
				}
				Ok(())
			},
		);

		let mut validated = FxHashMap::with_capacity_and_hasher(items.len(), rustc_hash::FxBuildHasher);
		let mut stamp_entries = Vec::with_capacity(items.len());
		for chunk in chunks.unwrap_or_default() {
			for (path, hash, stamp) in chunk {
				if let Some(stamp) = stamp {
					stamp_entries.push((path.clone(), stamp, hash.clone()));
				}
				validated.insert(path, hash);
			}
		}
		self.stamps.observe_batch(stamp_entries);
		validated
	}

	/// `newOutputPresenceIndex(previous)` for the validated previous outputs, which validation
	/// just found to be regular files, without reading their directories again.
	pub(crate) fn validated_presence_index(&self) -> OutputPresenceIndex {
		OutputPresenceIndex {
			case_sensitive: self.case_sensitive,
			regular: self
				.previous
				.keys()
				.filter_map(|path| normalize_output_presence_key(path, self.case_sensitive))
				.collect(),
		}
	}

	/// `newOutputPresenceIndex`: which of the outputs exist as regular files now, reading each
	/// parent directory once.
	pub(crate) fn new_output_presence_index<'a, I: IntoIterator<Item = &'a String>>(
		&self,
		outputs: I,
	) -> OutputPresenceIndex {
		let mut index = OutputPresenceIndex {
			case_sensitive: self.case_sensitive,
			regular: HashSet::new(),
		};
		let mut keys_by_parent: HashMap<String, Vec<String>> = HashMap::new();
		for path in outputs {
			let Some(key) = normalize_output_presence_key(path, self.case_sensitive) else {
				continue;
			};
			let parent = gopath::dir(&key);
			keys_by_parent.entry(parent).or_default().push(key);
		}
		for (parent, keys) in keys_by_parent {
			let directory = gopath::join(&[&self.project_dir, &gopath::from_slash(&parent)]);
			let Ok(entries) = std::fs::read_dir(&directory) else {
				continue;
			};
			let mut regular = HashSet::new();
			for entry in entries.filter_map(Result::ok) {
				if !entry.file_type().is_ok_and(|file_type| file_type.is_file()) {
					continue;
				}
				let mut name = entry.file_name().to_string_lossy().into_owned();
				if !self.case_sensitive {
					name = name.to_lowercase();
				}
				regular.insert(name);
			}
			for key in keys {
				let mut base = gopath::base(&key);
				if !self.case_sensitive {
					base = base.to_lowercase();
				}
				if regular.contains(&base) {
					index.regular.insert(key);
				}
			}
		}
		index
	}
}

/// `outputPresenceIndex`: a snapshot of which manifest output paths exist as regular files.
pub(crate) struct OutputPresenceIndex {
	case_sensitive: bool,
	regular: HashSet<String>,
}

/// `normalizeOutputPresenceKey`: cleaned, slash-separated, local, and lowercased when the file
/// system is case-insensitive.
pub(crate) fn normalize_output_presence_key(output_path: &str, case_sensitive: bool) -> Option<String> {
	let key = gopath::to_slash(&gopath::clean(&gopath::from_slash(output_path))).into_owned();
	if !gopath::is_local(&key) {
		return None;
	}
	Some(if case_sensitive { key } else { key.to_lowercase() })
}

impl OutputPresenceIndex {
	/// `hasRegular`
	pub(crate) fn has_regular(&self, output_path: &str) -> bool {
		normalize_output_presence_key(output_path, self.case_sensitive).is_some_and(|key| self.regular.contains(&key))
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn read_dir_stamps_matches_regular_files_and_skips_dirs() {
		let temp = tempfile::tempdir().expect("tempdir");
		let a = temp.path().join("a.luau");
		let b = temp.path().join("B.luau");
		let sub = temp.path().join("sub");
		std::fs::write(&a, "return 1\n").expect("write a");
		std::fs::write(&b, "return 2\n").expect("write b");
		std::fs::create_dir(&sub).expect("mkdir sub");

		let dir = temp.path().to_string_lossy().into_owned();
		let stamps = read_dir_stamps(&dir, false).expect("read_dir_stamps");
		assert_eq!(stamps.len(), 2);
		assert_eq!(
			stamps.get("a.luau").copied(),
			FileStamp::of(&std::fs::symlink_metadata(&a).expect("meta a"))
		);
		assert_eq!(
			stamps.get("b.luau").copied(),
			FileStamp::of(&std::fs::symlink_metadata(&b).expect("meta b"))
		);
		assert!(!stamps.contains_key("sub"));
	}
}
