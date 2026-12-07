//! `incremental_manifest.go`: what one build leaves behind for the next one to select against.
//!
//! `files` carries each source's content hash and the project files it resolved a reference to
//! (the import graph selection walks); keys are absolute in memory and `project://`-anchored on
//! disk. `outputs` carries the hash of every file the build wrote, which lets the writer skip a
//! byte-identical rewrite and doubles as the declaration signature store. `salt` invalidates the
//! whole manifest at once.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt::Write as _;

use rayon::prelude::*;
use rotor_support::{fsutil, gopath};
use rotor_tsrs::ast::{self, SourceFile};
use rotor_tsrs::checker::TypeChecker;
use rotor_tsrs::compiler::Program;
use rotor_tsrs::{Context, P, tspath};
use rustc_hash::{FxHashMap, FxHashSet};
use sha2::{Digest, Sha256};

use crate::compile::Error;
use crate::gojson::{self, Value};
use crate::incremental_paths::{incremental_source_path_encoder, resolve_incremental_source_path};
use crate::input_stamps::{InputStampCache, decode_hex, encode_hex};
use crate::output_stamps::FileStamp;
use crate::outputwriter_manifest::OutputPresenceIndex;

const MANIFEST_MIRROR_MAGIC: &[u8; 8] = b"SLOPMANI";
const MANIFEST_MIRROR_VERSION: u32 = 1;

/// `incrementalFileState`
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IncrementalFileState {
	/// The content hash.
	pub hash: String,
	/// The project files the source resolved a reference to, sorted.
	pub refs: Vec<String>,
}

/// `incrementalManifest`
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IncrementalManifest {
	/// The format version (3).
	pub version: i64,
	/// Invalidates the whole manifest.
	pub salt: String,
	/// Each input's state, by path.
	pub files: BTreeMap<String, IncrementalFileState>,
	/// Each written output's hash, by project-relative path.
	pub outputs: BTreeMap<String, String>,
}

/// `normalizeSourceFilePath`
#[must_use]
pub fn normalize_source_file_path(path: &str) -> String {
	gopath::clean(&gopath::from_slash(path))
}

impl IncrementalManifest {
	/// An empty version 3 manifest with `salt`.
	pub(crate) fn empty(salt: String) -> Self {
		Self {
			version: 3,
			salt,
			..Self::default()
		}
	}

	/// Go's `json.MarshalIndent(manifest, "", "\t")` plus the trailing newline.
	fn to_json(&self) -> String {
		let estimated = 64 + self.files.len() * 128 + self.outputs.len() * 96;
		let mut out = String::with_capacity(estimated);
		let _ = writeln!(out, "{{");
		let _ = writeln!(out, "\t\"version\": {},", self.version);
		out.push_str("\t\"salt\": ");
		gojson::write_string(&mut out, &self.salt);
		out.push_str(",\n\t\"files\": ");
		if self.files.is_empty() {
			out.push_str("{},\n");
		} else {
			out.push_str("{\n");
			let last_file = self.files.len() - 1;
			for (idx, (name, state)) in self.files.iter().enumerate() {
				out.push_str("\t\t");
				gojson::write_string(&mut out, name);
				out.push_str(": {\n\t\t\t\"hash\": ");
				gojson::write_string(&mut out, &state.hash);
				if state.refs.is_empty() {
					out.push_str("\n\t\t}");
				} else {
					out.push_str(",\n\t\t\t\"refs\": [\n");
					let last_ref = state.refs.len() - 1;
					for (ridx, item) in state.refs.iter().enumerate() {
						out.push_str("\t\t\t\t");
						gojson::write_string(&mut out, item);
						if ridx < last_ref {
							out.push(',');
						}
						out.push('\n');
					}
					out.push_str("\t\t\t]\n\t\t}");
				}
				if idx < last_file {
					out.push(',');
				}
				out.push('\n');
			}
			out.push_str("\t},\n");
		}
		out.push_str("\t\"outputs\": ");
		if self.outputs.is_empty() {
			out.push_str("{}\n");
		} else {
			out.push_str("{\n");
			let last_output = self.outputs.len() - 1;
			for (idx, (key, value)) in self.outputs.iter().enumerate() {
				out.push_str("\t\t");
				gojson::write_string(&mut out, key);
				out.push_str(": ");
				gojson::write_string(&mut out, value);
				if idx < last_output {
					out.push(',');
				}
				out.push('\n');
			}
			out.push_str("\t}\n");
		}
		out.push_str("}\n");
		out
	}

	fn from_json(data: &[u8]) -> Option<Self> {
		let value = gojson::parse(data).ok()?;
		if !matches!(value, Value::Object(_)) {
			return None;
		}
		let version = match value.field("version") {
			Some(Value::Number(text)) => text.parse().ok()?,
			None | Some(Value::Null) => 0,
			Some(_) => return None,
		};
		let salt = match value.field("salt") {
			Some(Value::String(text)) => text.clone(),
			None | Some(Value::Null) => String::new(),
			Some(_) => return None,
		};
		let mut manifest = Self {
			version,
			salt,
			..Self::default()
		};
		if let Some(files) = value.field("files").filter(|files| **files != Value::Null) {
			for (name, state) in files.as_object()? {
				let mut refs = Vec::new();
				if let Some(list) = state.field("refs").filter(|refs| **refs != Value::Null) {
					for entry in list.as_array()? {
						refs.push(entry.as_str()?.to_owned());
					}
				}
				let hash = match state.field("hash") {
					Some(Value::String(hash)) => hash.clone(),
					None | Some(Value::Null) => String::new(),
					Some(_) => return None,
				};
				manifest.files.insert(name.clone(), IncrementalFileState { hash, refs });
			}
		}
		if let Some(outputs) = value.field("outputs").filter(|outputs| **outputs != Value::Null) {
			for (name, hash) in outputs.as_object()? {
				manifest.outputs.insert(name.clone(), hash.as_str()?.to_owned());
			}
		}
		Some(manifest)
	}
}

/// `readIncrementalManifest`: `None` for a missing, unreadable-as-JSON or other-version
/// manifest. Stored names are mapped back to the program's file names.
pub(crate) fn read_incremental_manifest(
	path: &str,
	program: Option<&Program>,
) -> Result<Option<IncrementalManifest>, Error> {
	if let Some(program) = program
		&& let Some(manifest) = try_read_manifest_mirror(path, program)
	{
		return Ok(Some(manifest));
	}
	let data = match std::fs::read(path) {
		Ok(data) => data,
		Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
		// `os.ReadFile` opens a directory fine and fails reading it.
		Err(error) => {
			let op = if error.kind() == std::io::ErrorKind::IsADirectory {
				"read"
			} else {
				"open"
			};
			return Err(Error::message(rotor_support::gostr::path_error(op, path, &error)));
		}
	};
	let Some(mut manifest) = IncrementalManifest::from_json(&data) else {
		return Ok(None);
	};
	if manifest.version != 3 {
		return Ok(None);
	}
	let Some(program) = program else {
		return Ok(Some(manifest));
	};
	// Reuse the compiler's file names without a realpath per file on a warm build.
	let project_dir = program.get_current_directory();
	let encode = incremental_source_path_encoder(program);
	let source_paths: FxHashMap<String, String> = program
		.source_files()
		.iter()
		.map(|file| {
			let stored = resolve_incremental_source_path(project_dir, &encode(file.file_name()));
			(
				normalize_source_file_path(&stored),
				normalize_source_file_path(file.file_name()),
			)
		})
		.collect();
	let preserve_symlinks = program.options().preserve_symlinks.is_true();
	// A name recurs as every importer's ref; each converts once.
	let converted: std::cell::RefCell<FxHashMap<String, String>> = std::cell::RefCell::default();
	manifest.files = map_incremental_files(&manifest.files, &|name: &str| {
		if let Some(done) = converted.borrow().get(name) {
			return done.clone();
		}
		let absolute = resolve_incremental_source_path(project_dir, name);
		let result = source_paths.get(&normalize_source_file_path(&absolute)).map_or_else(
			|| {
				let real = if preserve_symlinks {
					None
				} else {
					fsutil::eval_symlinks(&absolute).ok()
				};
				normalize_source_file_path(real.as_deref().unwrap_or(&absolute))
			},
			Clone::clone,
		);
		converted.borrow_mut().insert(name.to_owned(), result.clone());
		result
	});
	Ok(Some(manifest))
}

/// `writeIncrementalManifest`: atomic, with stored names encoded portably.
pub(crate) fn write_incremental_manifest(
	path: &str,
	manifest: &IncrementalManifest,
	program: &Program,
) -> Result<(), Error> {
	write_incremental_manifest_data(path, &encode_incremental_manifest(manifest, program))
}

/// The bytes [`write_incremental_manifest`] writes, with the source paths encoded against
/// `program`. A deferred write encodes first, so it does not keep the program alive.
pub(crate) fn encode_incremental_manifest(manifest: &IncrementalManifest, program: &Program) -> String {
	let encode = incremental_source_path_encoder(program);
	let stored = IncrementalManifest {
		files: map_incremental_files(&manifest.files, &*encode),
		..manifest.clone()
	};
	stored.to_json()
}

/// Writes encoded manifest `data` to `path` atomically.
pub(crate) fn write_incremental_manifest_data(path: &str, data: &str) -> Result<(), Error> {
	write_incremental_manifest_data_with_stamp(path, data).map(|_| ())
}

/// Writes encoded manifest `data` to `path` atomically and returns its post-persist stamp and
/// SHA-256 digest so `fast_noop` does not re-read and re-hash the manifest.
pub(crate) fn write_incremental_manifest_data_with_stamp(
	path: &str,
	data: &str,
) -> Result<(Option<FileStamp>, [u8; 32]), Error> {
	let io = |error: std::io::Error| Error::message(rotor_support::gostr::io_error_text(&error));
	let directory = gopath::dir(path);
	fsutil::mkdir_all(&directory, 0o755).map_err(io)?;
	let mut temp = tempfile::Builder::new()
		.prefix(".tsbuildinfo-")
		.suffix(".tmp")
		.tempfile_in(&directory)
		.map_err(io)?;
	std::io::Write::write_all(&mut temp, data.as_bytes()).map_err(io)?;
	// Go chmods the temp file (created 0600) to 0644 before the rename.
	fsutil::chmod(temp.as_file(), 0o644).map_err(io)?;
	temp.persist(path).map_err(|error| io(error.error))?;
	let digest: [u8; 32] = Sha256::digest(data.as_bytes()).into();
	let stamp = std::fs::symlink_metadata(path)
		.ok()
		.and_then(|meta| FileStamp::of(&meta));
	Ok((stamp, digest))
}

fn manifest_mirror_path(project_dir: &str, manifest_path: &str) -> String {
	let clean_manifest = gopath::clean(&gopath::from_slash(manifest_path));
	let digest = crate::package_layout::hex_sha256(clean_manifest.as_bytes());
	let prefix = &digest[..16];
	gopath::join(&[
		&gopath::from_slash(project_dir),
		".rotor",
		"cache",
		&format!("manifest-{prefix}.bin"),
	])
}

fn write_mirror_str(out: &mut Vec<u8>, text: &str) -> Option<()> {
	let len = u32::try_from(text.len()).ok()?;
	out.extend_from_slice(&len.to_le_bytes());
	out.extend_from_slice(text.as_bytes());
	Some(())
}

fn read_mirror_str<'a>(cursor: &mut &'a [u8]) -> Option<&'a str> {
	if cursor.len() < 4 {
		return None;
	}
	let len = u32::from_le_bytes(cursor[0..4].try_into().ok()?) as usize;
	*cursor = &cursor[4..];
	if cursor.len() < len {
		return None;
	}
	let text = std::str::from_utf8(&cursor[..len]).ok()?;
	*cursor = &cursor[len..];
	Some(text)
}

fn write_mirror_hash(out: &mut Vec<u8>, hash: &str) -> Option<()> {
	if let Some(digest) = decode_hex(hash) {
		out.push(1);
		out.extend_from_slice(&digest);
		Some(())
	} else {
		out.push(0);
		write_mirror_str(out, hash)
	}
}

fn read_mirror_hash(cursor: &mut &[u8]) -> Option<String> {
	let tag = *cursor.first()?;
	*cursor = &cursor[1..];
	match tag {
		1 => {
			if cursor.len() < 32 {
				return None;
			}
			let digest: [u8; 32] = cursor[0..32].try_into().ok()?;
			*cursor = &cursor[32..];
			Some(encode_hex(&digest))
		}
		0 => read_mirror_str(cursor).map(str::to_owned),
		_ => None,
	}
}

fn encode_manifest_mirror<'a>(
	project_dir: &str,
	preserve_symlinks: bool,
	tsbuildinfo_stamp: FileStamp,
	tsbuildinfo_sha256: [u8; 32],
	manifest: &'a IncrementalManifest,
) -> Option<Vec<u8>> {
	let mut strings: Vec<&str> = Vec::with_capacity(manifest.files.len() + 16);
	let mut string_ids: FxHashMap<&str, u32> =
		FxHashMap::with_capacity_and_hasher(manifest.files.len() + 16, rustc_hash::FxBuildHasher);
	let mut intern = |text: &'a str| -> Option<u32> {
		if let Some(&id) = string_ids.get(text) {
			return Some(id);
		}
		let id = u32::try_from(strings.len()).ok()?;
		strings.push(text);
		string_ids.insert(text, id);
		Some(id)
	};
	let mut file_records: Vec<(u32, &str, Vec<u32>)> = Vec::with_capacity(manifest.files.len());
	for (path, state) in &manifest.files {
		let key_id = intern(path.as_str())?;
		let mut ref_ids = Vec::with_capacity(state.refs.len());
		for reference in &state.refs {
			ref_ids.push(intern(reference.as_str())?);
		}
		file_records.push((key_id, state.hash.as_str(), ref_ids));
	}

	let mut out =
		Vec::with_capacity(256 + strings.len() * 48 + manifest.files.len() * 48 + manifest.outputs.len() * 64);
	out.extend_from_slice(MANIFEST_MIRROR_MAGIC);
	out.extend_from_slice(&MANIFEST_MIRROR_VERSION.to_le_bytes());
	tsbuildinfo_stamp.write_to(&mut out);
	out.extend_from_slice(&tsbuildinfo_sha256);
	write_mirror_str(&mut out, project_dir)?;
	out.push(u8::from(preserve_symlinks));
	write_mirror_str(&mut out, &manifest.salt)?;

	let str_count = u32::try_from(strings.len()).ok()?;
	out.extend_from_slice(&str_count.to_le_bytes());
	for text in strings {
		write_mirror_str(&mut out, text)?;
	}

	let file_count = u32::try_from(file_records.len()).ok()?;
	out.extend_from_slice(&file_count.to_le_bytes());
	for (key_id, hash, ref_ids) in file_records {
		out.extend_from_slice(&key_id.to_le_bytes());
		write_mirror_hash(&mut out, hash)?;
		let ref_count = u32::try_from(ref_ids.len()).ok()?;
		out.extend_from_slice(&ref_count.to_le_bytes());
		for ref_id in ref_ids {
			out.extend_from_slice(&ref_id.to_le_bytes());
		}
	}

	let out_count = u32::try_from(manifest.outputs.len()).ok()?;
	out.extend_from_slice(&out_count.to_le_bytes());
	for (key, hash) in &manifest.outputs {
		write_mirror_str(&mut out, key)?;
		write_mirror_hash(&mut out, hash)?;
	}
	Some(out)
}

fn decode_manifest_mirror(
	bytes: &[u8],
	expected_project_dir: &str,
	expected_preserve_symlinks: bool,
	current_stamp: FileStamp,
	mirror_mtime: i128,
	tsbuildinfo_path: &str,
) -> Option<IncrementalManifest> {
	if bytes.len() < 12 || &bytes[0..8] != MANIFEST_MIRROR_MAGIC {
		return None;
	}
	let version = u32::from_le_bytes(bytes[8..12].try_into().ok()?);
	if version != MANIFEST_MIRROR_VERSION {
		return None;
	}
	let mut cursor = &bytes[12..];
	let expected_stamp = FileStamp::read_from(&mut cursor)?;
	if current_stamp != expected_stamp || cursor.len() < 32 {
		return None;
	}
	let expected_sha256: [u8; 32] = cursor[0..32].try_into().ok()?;
	cursor = &cursor[32..];
	let project_dir = read_mirror_str(&mut cursor)?;
	if project_dir != expected_project_dir {
		return None;
	}
	let preserve_symlinks = *cursor.first()? != 0;
	cursor = &cursor[1..];
	if preserve_symlinks != expected_preserve_symlinks {
		return None;
	}
	if current_stamp.racy(mirror_mtime) {
		let data = std::fs::read(tsbuildinfo_path).ok()?;
		let actual: [u8; 32] = Sha256::digest(&data).into();
		if actual != expected_sha256 {
			return None;
		}
	}
	let salt = read_mirror_str(&mut cursor)?.to_owned();

	if cursor.len() < 4 {
		return None;
	}
	let str_count = u32::from_le_bytes(cursor[0..4].try_into().ok()?) as usize;
	cursor = &cursor[4..];
	let mut strings = Vec::with_capacity(str_count);
	for _ in 0..str_count {
		strings.push(read_mirror_str(&mut cursor)?.to_owned());
	}

	if cursor.len() < 4 {
		return None;
	}
	let file_count = u32::from_le_bytes(cursor[0..4].try_into().ok()?) as usize;
	cursor = &cursor[4..];
	let mut files = BTreeMap::new();
	for _ in 0..file_count {
		if cursor.len() < 4 {
			return None;
		}
		let key_id = u32::from_le_bytes(cursor[0..4].try_into().ok()?) as usize;
		cursor = &cursor[4..];
		let key = strings.get(key_id)?.clone();
		let hash = read_mirror_hash(&mut cursor)?;
		if cursor.len() < 4 {
			return None;
		}
		let ref_count = u32::from_le_bytes(cursor[0..4].try_into().ok()?) as usize;
		cursor = &cursor[4..];
		let mut refs = Vec::with_capacity(ref_count);
		for _ in 0..ref_count {
			if cursor.len() < 4 {
				return None;
			}
			let ref_id = u32::from_le_bytes(cursor[0..4].try_into().ok()?) as usize;
			cursor = &cursor[4..];
			refs.push(strings.get(ref_id)?.clone());
		}
		files.insert(key, IncrementalFileState { hash, refs });
	}

	if cursor.len() < 4 {
		return None;
	}
	let out_count = u32::from_le_bytes(cursor[0..4].try_into().ok()?) as usize;
	cursor = &cursor[4..];
	let mut outputs = BTreeMap::new();
	for _ in 0..out_count {
		let key = read_mirror_str(&mut cursor)?.to_owned();
		let hash = read_mirror_hash(&mut cursor)?;
		outputs.insert(key, hash);
	}
	if !cursor.is_empty() {
		return None;
	}
	Some(IncrementalManifest {
		version: 3,
		salt,
		files,
		outputs,
	})
}

fn try_read_manifest_mirror(tsbuildinfo_path: &str, program: &Program) -> Option<IncrementalManifest> {
	let current_meta = std::fs::symlink_metadata(tsbuildinfo_path).ok()?;
	if !current_meta.file_type().is_file() {
		return None;
	}
	let current_stamp = FileStamp::of(&current_meta)?;
	let project_dir = program.get_current_directory();
	let mirror_path = manifest_mirror_path(project_dir, tsbuildinfo_path);
	let mirror_meta = std::fs::metadata(&mirror_path).ok()?;
	let mirror_stamp = FileStamp::of(&mirror_meta)?;
	let bytes = std::fs::read(&mirror_path).ok()?;
	decode_manifest_mirror(
		&bytes,
		project_dir,
		program.options().preserve_symlinks.is_true(),
		current_stamp,
		mirror_stamp.mtime,
		tsbuildinfo_path,
	)
}

/// Persists a compact binary sidecar mirror for `tsbuildinfo_path` in `.rotor/cache/` so warm
/// rebuilds decode [`IncrementalManifest`] without parsing pretty-printed JSON (best-effort).
pub(crate) fn write_manifest_mirror(
	project_dir: &str,
	tsbuildinfo_path: &str,
	preserve_symlinks: bool,
	tsbuildinfo_stamp: FileStamp,
	tsbuildinfo_sha256: [u8; 32],
	manifest: &IncrementalManifest,
) {
	let Some(encoded) = encode_manifest_mirror(
		project_dir,
		preserve_symlinks,
		tsbuildinfo_stamp,
		tsbuildinfo_sha256,
		manifest,
	) else {
		return;
	};
	let mirror_path = manifest_mirror_path(project_dir, tsbuildinfo_path);
	let _ = std::fs::create_dir_all(gopath::dir(&mirror_path));
	if crate::envdecl::atomic_write_file(&mirror_path, &encoded).is_err() {
		let _ = std::fs::remove_file(&mirror_path);
	}
}

/// `mapIncrementalFiles`: converts names and refs, refs sorted again.
fn map_incremental_files(
	files: &BTreeMap<String, IncrementalFileState>,
	convert: &dyn Fn(&str) -> String,
) -> BTreeMap<String, IncrementalFileState> {
	files
		.iter()
		.map(|(name, state)| {
			let mut refs: Vec<String> = state.refs.iter().map(|reference| convert(reference)).collect();
			refs.sort();
			(
				convert(name),
				IncrementalFileState {
					hash: state.hash.clone(),
					refs,
				},
			)
		})
		.collect()
}

/// `sameIncrementalManifest`
pub(crate) fn same_incremental_manifest(a: Option<&IncrementalManifest>, b: Option<&IncrementalManifest>) -> bool {
	a == b
}

/// `resolvedNonCompiledInputs`: declarations and JSON inputs, which change an importer's output
/// without being compiled themselves.
fn resolved_non_compiled_inputs(program: &Program) -> Vec<P<SourceFile>> {
	program
		.source_files()
		.iter()
		.copied()
		.filter(|&file| {
			file.is_declaration_file()
				|| (tspath::has_json_file_extension(file.file_name())
					&& !program.is_source_from_project_reference(file.path()))
		})
		.collect()
}

/// One hashed input file together with its optional disk stamp + raw SHA-256 digest for
/// `.rotor/cache/input-stamps.bin`.
type HashedInputItem = (P<SourceFile>, String, String, Option<(FileStamp, [u8; 32])>);

fn hash_input_files(
	input_files: &[P<SourceFile>],
	stamps: Option<&InputStampCache>,
	record_stamps: bool,
) -> Vec<HashedInputItem> {
	let hash_one = |&file: &P<SourceFile>| -> HashedInputItem {
		let path = normalize_source_file_path(file.file_name());
		if let Some(cache) = stamps
			&& let Some((stamp, hex, digest)) = cache.lookup_matching(&path)
		{
			return (file, path, hex, Some((stamp, digest)));
		}
		let digest: [u8; 32] = Sha256::digest(file.text().as_bytes()).into();
		let hex = encode_hex(&digest);
		let stamped = if record_stamps {
			std::fs::metadata(&path)
				.ok()
				.filter(std::fs::Metadata::is_file)
				.and_then(|meta| FileStamp::of(&meta))
				.map(|stamp| (stamp, digest))
		} else {
			None
		};
		(file, path, hex, stamped)
	};
	let total_bytes: usize = input_files.iter().map(|file| file.text().len()).sum();
	let use_parallel =
		(input_files.len() >= 64 || total_bytes >= (1 << 20)) && rotor_tsrs::threads::worker_pool_threads() > 1;
	if use_parallel {
		rotor_tsrs::threads::install_worker_pool(|| input_files.par_iter().map(hash_one).collect())
	} else {
		input_files.iter().map(hash_one).collect()
	}
}

fn has_string_module_augmentations(program: &Program) -> bool {
	program.source_files().iter().any(|file| {
		file.module_augmentations()
			.iter()
			.any(|&module_name| ast::is_string_literal(module_name))
	})
}

fn file_needs_checker_for_manifest(file: P<SourceFile>, has_string_augmentations: bool) -> bool {
	(has_string_augmentations
		&& (!file.imports().is_empty()
			|| file
				.module_augmentations()
				.iter()
				.any(|&module_name| ast::is_string_literal(module_name))))
		|| file
			.imports()
			.iter()
			.any(|&import| !ast::is_string_literal_like(import))
}

/// Whether [`build_incremental_manifest_with_stamps`] for `program` and `source_files` will
/// request a type checker from `program`.
pub(crate) fn incremental_manifest_needs_checker(program: &Program, source_files: &[P<SourceFile>]) -> bool {
	let has_string_augmentations = has_string_module_augmentations(program);
	let mut has_non_json_input = false;
	for file in source_files
		.iter()
		.copied()
		.chain(resolved_non_compiled_inputs(program))
	{
		if tspath::has_json_file_extension(file.file_name()) {
			continue;
		}
		has_non_json_input = true;
		if file_needs_checker_for_manifest(file, has_string_augmentations) {
			return true;
		}
	}
	if !has_string_augmentations || !has_non_json_input {
		return false;
	}
	program
		.source_files()
		.iter()
		.any(|file| !file.ambient_module_names().is_empty() || !file.pattern_ambient_modules().is_empty())
}

/// `buildIncrementalManifest` with optional stat-gated input hashing via
/// `.rotor/cache/input-stamps.bin`. Returns the manifest and the collected disk stamps to persist
/// in `Stage::Persistence`.
pub(crate) fn build_incremental_manifest_with_stamps(
	program: &'static Program,
	source_files: &[P<SourceFile>],
	salt: &str,
	previous: Option<&IncrementalManifest>,
	project_dir: Option<&str>,
	has_overlays: bool,
) -> (IncrementalManifest, Vec<(String, FileStamp, [u8; 32])>) {
	let mut input_files = source_files.to_vec();
	input_files.extend(resolved_non_compiled_inputs(program));
	let mut manifest = IncrementalManifest::empty(salt.to_owned());
	let record_stamps = project_dir.is_some() && !has_overlays;
	let loaded_stamps = if record_stamps && previous.is_some() {
		project_dir.map(InputStampCache::load)
	} else {
		None
	};
	let items = hash_input_files(&input_files, loaded_stamps.as_ref(), record_stamps);
	let collected_stamps: Vec<(String, FileStamp, [u8; 32])> = if record_stamps {
		items
			.iter()
			.filter_map(|(_, path, _, stamped)| stamped.map(|(stamp, digest)| (path.clone(), stamp, digest)))
			.collect()
	} else {
		Vec::new()
	};
	let current_hashes: FxHashMap<&str, &str> = items
		.iter()
		.map(|(_, path, hash, _)| (path.as_str(), hash.as_str()))
		.collect();
	if let Some(previous) = previous
		&& previous.salt == salt
		&& previous.files.len() == current_hashes.len()
		&& current_hashes
			.iter()
			.all(|(path, hash)| previous.files.get(*path).is_some_and(|state| state.hash == *hash))
	{
		// No source changed: reuse the previous graph verbatim.
		manifest.files.clone_from(&previous.files);
		return (manifest, collected_stamps);
	}
	let source_set: FxHashSet<String> = items.iter().map(|(_, path, _, _)| path.clone()).collect();
	let global_declarations = global_declaration_paths(&items);
	let has_string_augmentations = has_string_module_augmentations(program);
	let ambient_module_paths =
		collect_ambient_module_paths(program, &input_files, &source_set, has_string_augmentations);

	let mut all_refs: Vec<Vec<String>> = vec![Vec::new(); items.len()];
	let mut checker_indices = Vec::new();
	for (index, (file, path, _, _)) in items.iter().enumerate() {
		if tspath::has_json_file_extension(file.file_name()) {
			continue;
		}
		if file_needs_checker_for_manifest(*file, has_string_augmentations) {
			checker_indices.push(index);
		} else {
			all_refs[index] =
				referenced_project_files_without_checker(program, *file, path, &source_set, &ambient_module_paths);
		}
	}

	if !checker_indices.is_empty() {
		resolve_checker_refs(
			program,
			&items,
			checker_indices,
			&source_set,
			&ambient_module_paths,
			&mut all_refs,
		);
	}

	for ((file, path, hash, _), mut refs) in items.into_iter().zip(all_refs) {
		if !tspath::has_json_file_extension(file.file_name()) && !file.is_declaration_file() {
			refs.extend(global_declarations.iter().cloned());
			refs.sort();
			refs.dedup();
		}
		manifest.files.insert(path, IncrementalFileState { hash, refs });
	}
	(manifest, collected_stamps)
}

fn resolve_checker_refs(
	program: &'static Program,
	items: &[HashedInputItem],
	checker_indices: Vec<usize>,
	source_set: &FxHashSet<String>,
	ambient_module_paths: &[String],
	all_refs: &mut [Vec<String>],
) {
	let context = Context::default();
	let mut groups_by_checker: FxHashMap<u32, usize> = FxHashMap::default();
	let mut groups: Vec<Vec<usize>> = Vec::new();
	for index in checker_indices {
		let key = program.get_type_checker_for_file_exclusive(&context, items[index].0).id;
		let group_index = *groups_by_checker.entry(key).or_insert_with(|| {
			groups.push(Vec::new());
			groups.len() - 1
		});
		groups[group_index].push(index);
	}
	let single_threaded = program.single_threaded() || groups.len() <= 1;
	let group_results = crate::project::run_work_group(single_threaded, groups.len(), |group_index| {
		groups[group_index]
			.iter()
			.map(|&index| {
				let (file, path, _, _) = &items[index];
				let refs = referenced_project_files(program, *file, path, source_set, ambient_module_paths);
				(index, refs)
			})
			.collect::<Vec<_>>()
	});
	for group_result in group_results {
		for (index, refs) in group_result {
			all_refs[index] = refs;
		}
	}
}

/// `globalDeclarationPaths`: declaration files that declare globals (scripts, or a global
/// augmentation).
fn global_declaration_paths(items: &[HashedInputItem]) -> Vec<String> {
	items
		.iter()
		.filter(|(file, _, _, _)| file.is_declaration_file())
		.filter(|(file, _, _, _)| {
			!ast::is_external_module(*file)
				|| file
					.module_augmentations()
					.iter()
					.any(|&augmentation| !ast::is_string_literal(augmentation))
		})
		.map(|(_, path, _, _)| path.clone())
		.collect()
}

/// `pruneMissingOutputs`
pub(crate) fn prune_missing_outputs(index: &OutputPresenceIndex, outputs: &mut BTreeMap<String, String>) {
	outputs.retain(|path, _| index.has_regular(path));
}

/// `selectIncrementalSourceFiles`: the changed files and their importer closure.
pub(crate) fn select_incremental_source_files(
	source_files: &[P<SourceFile>],
	current: &IncrementalManifest,
	previous: Option<&IncrementalManifest>,
) -> Vec<P<SourceFile>> {
	let Some(previous) = previous.filter(|previous| previous.salt == current.salt) else {
		return source_files.to_vec();
	};
	let mut changed: BTreeSet<String> = BTreeSet::new();
	for (path, state) in &current.files {
		if previous.files.get(path).is_none_or(|prev| prev.hash != state.hash) {
			changed.insert(path.clone());
		}
	}
	for path in previous.files.keys() {
		if !current.files.contains_key(path) {
			changed.insert(path.clone());
		}
	}
	if changed.is_empty() {
		return Vec::new();
	}
	let mut reverse: FxHashMap<String, Vec<String>> = FxHashMap::default();
	accumulate_reverse_deps(&mut reverse, Some(current));
	accumulate_reverse_deps(&mut reverse, Some(previous));

	let mut selected: FxHashSet<String> = FxHashSet::default();
	let mut queue: VecDeque<String> = VecDeque::new();
	for path in changed {
		if current.files.contains_key(&path) {
			selected.insert(path.clone());
		}
		queue.push_back(path);
	}
	while let Some(path) = queue.pop_front() {
		for importer in reverse.get(&path).into_iter().flatten() {
			if selected.insert(importer.clone()) {
				queue.push_back(importer.clone());
			}
		}
	}
	source_files
		.iter()
		.copied()
		.filter(|file| selected.contains(&normalize_source_file_path(file.file_name())))
		.collect()
}

/// `accumulateReverseDeps`
pub(crate) fn accumulate_reverse_deps<S: std::hash::BuildHasher>(
	reverse: &mut std::collections::HashMap<String, Vec<String>, S>,
	manifest: Option<&IncrementalManifest>,
) {
	let Some(manifest) = manifest else {
		return;
	};
	for (importer, state) in &manifest.files {
		for dependency in &state.refs {
			reverse.entry(dependency.clone()).or_default().push(importer.clone());
		}
	}
}

#[expect(
	clippy::significant_drop_tightening,
	reason = "checker borrows handle during ambient module walk"
)]
fn collect_ambient_module_paths(
	program: &'static Program,
	input_files: &[P<SourceFile>],
	source_set: &FxHashSet<String>,
	has_string_augmentations: bool,
) -> Vec<String> {
	let mut has_any_ambient = false;
	let mut paths = Vec::new();
	for &file in program.source_files() {
		if !file.ambient_module_names().is_empty() || !file.pattern_ambient_modules().is_empty() {
			has_any_ambient = true;
			let path = normalize_source_file_path(file.file_name());
			if source_set.contains(&path) {
				paths.push(path);
			}
		}
	}
	if !has_any_ambient {
		return Vec::new();
	}
	if !has_string_augmentations {
		paths.sort_unstable();
		paths.dedup();
		return paths;
	}
	input_files
		.iter()
		.copied()
		.find(|file| !tspath::has_json_file_extension(file.file_name()))
		.map_or_default(|first_file| {
			let context = Context::default();
			let mut handle = program.get_type_checker_for_file_exclusive(&context, first_file);
			let mut checker = TypeChecker::new(&mut handle);
			let mut checker_paths = Vec::new();
			for ambient_module in checker.get_ambient_modules() {
				for &declaration in ambient_module.declarations() {
					if let Some(source_file) = ast::get_source_file_of_node(declaration) {
						let path = normalize_source_file_path(source_file.file_name());
						if source_set.contains(&path) {
							checker_paths.push(path);
						}
					}
				}
			}
			checker_paths.sort_unstable();
			checker_paths.dedup();
			checker_paths
		})
}

fn add_non_checker_refs(
	program: &Program,
	file: P<SourceFile>,
	own: &str,
	source_set: &FxHashSet<String>,
	ambient_module_paths: &[String],
	referenced: &mut BTreeSet<String>,
) {
	let mut add = |path: &str| {
		let path = normalize_source_file_path(path);
		if path != own && source_set.contains(&path) {
			referenced.insert(path);
		}
	};
	let referenced_files = file.referenced_files();
	let type_refs = program.get_resolved_type_reference_directives().get(file.path());
	if !referenced_files.is_empty() || type_refs.is_some() {
		let source_file_directory = gopath::dir(&gopath::from_slash(file.file_name()));
		for reference in referenced_files {
			add(&resolve_referenced_file(
				program,
				&reference.file_name,
				&source_file_directory,
			));
		}
		if let Some(type_refs) = type_refs {
			let mut resolved: Vec<&str> = type_refs
				.values()
				.map(|type_ref| type_ref.resolved_file_name)
				.filter(|name| !name.is_empty())
				.collect();
			resolved.sort_unstable();
			for name in resolved {
				add(&resolve_referenced_file(program, name, &source_file_directory));
			}
		}
	}
	for path in ambient_module_paths {
		if *path != own {
			referenced.insert(path.clone());
		}
	}
}

fn referenced_project_files_without_checker(
	program: &Program,
	file: P<SourceFile>,
	own: &str,
	source_set: &FxHashSet<String>,
	ambient_module_paths: &[String],
) -> Vec<String> {
	let mut referenced: BTreeSet<String> = BTreeSet::new();
	if !file.imports().is_empty() {
		let source_file_directory = gopath::dir(&gopath::from_slash(file.file_name()));
		for &import in file.imports() {
			if let Some(resolved) = program.get_resolved_module_from_module_specifier(file, import)
				&& !resolved.resolved_file_name.is_empty()
			{
				let target = resolve_referenced_file(program, resolved.resolved_file_name, &source_file_directory);
				let path = normalize_source_file_path(&target);
				if path != own && source_set.contains(&path) {
					referenced.insert(path);
				}
			}
		}
	}
	add_non_checker_refs(program, file, own, source_set, ambient_module_paths, &mut referenced);
	referenced.into_iter().collect()
}

/// `referencedProjectFiles`: the project files `file` references through imports, triple-slash
/// references, type reference directives, module augmentations and ambient modules.
fn referenced_project_files(
	program: &'static Program,
	file: P<SourceFile>,
	own: &str,
	source_set: &FxHashSet<String>,
	ambient_module_paths: &[String],
) -> Vec<String> {
	let mut referenced: BTreeSet<String> = BTreeSet::new();
	let context = Context::default();
	let mut handle = program.get_type_checker_for_file_exclusive(&context, file);
	{
		let mut checker = TypeChecker::new(&mut handle);
		let add_symbol_decls =
			|checker: &mut TypeChecker<'_>, node: P<ast::Node>, referenced: &mut BTreeSet<String>| {
				if let Some(symbol) = checker.get_symbol_at_location(node) {
					for &declaration in symbol.declarations() {
						if let Some(source_file) = ast::get_source_file_of_node(declaration) {
							let path = normalize_source_file_path(source_file.file_name());
							if path != own && source_set.contains(&path) {
								referenced.insert(path);
							}
						}
					}
				}
			};
		for &import in file.imports() {
			add_symbol_decls(&mut checker, import, &mut referenced);
		}
		for &module_name in file.module_augmentations() {
			if ast::is_string_literal(module_name) {
				add_symbol_decls(&mut checker, module_name, &mut referenced);
			}
		}
	}
	drop(handle);
	add_non_checker_refs(program, file, own, source_set, ambient_module_paths, &mut referenced);
	referenced.into_iter().collect()
}

/// `resolveReferencedFile`
fn resolve_referenced_file(program: &Program, file_name: &str, source_file_directory: &str) -> String {
	let redirect = program.get_parse_file_redirect(file_name);
	if !redirect.is_empty() {
		return redirect;
	}
	let native = gopath::from_slash(file_name);
	if gopath::is_abs(&native) {
		return native.into_owned();
	}
	gopath::join(&[source_file_directory, &native])
}

#[cfg(test)]
mod tests {
	use super::*;

	fn reference_to_json(manifest: &IncrementalManifest) -> String {
		let mut files = gojson::Object::new();
		for (name, state) in &manifest.files {
			let mut object = gojson::Object::new().string("hash", &state.hash);
			if !state.refs.is_empty() {
				object = object.raw("refs", &gojson::string_array(&state.refs));
			}
			files = files.raw(name, &object.finish());
		}
		let compact = gojson::Object::new()
			.int("version", manifest.version)
			.string("salt", &manifest.salt)
			.raw("files", &files.finish())
			.raw("outputs", &gojson::string_map(&manifest.outputs))
			.finish();
		let mut text = gojson::indent(&compact, "", "\t");
		text.push('\n');
		text
	}

	#[test]
	fn to_json_matches_gojson_indent() {
		let empty = IncrementalManifest::empty("salt-1".to_owned());
		assert_eq!(empty.to_json(), reference_to_json(&empty));

		let mut multi = IncrementalManifest::empty("salt<2>&\"special\"".to_owned());
		multi.files.insert(
			"project://src/a.ts".to_owned(),
			IncrementalFileState {
				hash: "abc".to_owned(),
				refs: Vec::new(),
			},
		);
		multi.files.insert(
			"project://src/b<1>.ts".to_owned(),
			IncrementalFileState {
				hash: "def".to_owned(),
				refs: vec!["project://src/a.ts".to_owned(), "project://src/c&d.ts".to_owned()],
			},
		);
		multi.outputs.insert("out/a.luau".to_owned(), "hash1".to_owned());
		multi.outputs.insert("out/b<1>.luau".to_owned(), "hash2".to_owned());
		assert_eq!(multi.to_json(), reference_to_json(&multi));
	}

	#[test]
	fn binary_mirror_round_trip_and_fallbacks() {
		let temp = crate::tests::Temp::new();
		temp.write("out/tsconfig.tsbuildinfo", "{}\n");
		let tsbuildinfo = temp.join("out/tsconfig.tsbuildinfo").to_string_lossy().into_owned();
		let meta = std::fs::symlink_metadata(&tsbuildinfo).expect("tsbuildinfo meta");
		let stamp = FileStamp::of(&meta).expect("stamp");
		let digest: [u8; 32] = Sha256::digest(b"{}\n").into();

		let mut manifest = IncrementalManifest::empty("salt-mirror".to_owned());
		let abs_a = temp.join("src/a.ts").to_string_lossy().into_owned();
		let abs_b = temp.join("src/b.ts").to_string_lossy().into_owned();
		manifest.files.insert(
			abs_a,
			IncrementalFileState {
				hash: encode_hex(&[0x11; 32]),
				refs: vec![abs_b.clone()],
			},
		);
		manifest.files.insert(
			abs_b,
			IncrementalFileState {
				hash: encode_hex(&[0x22; 32]),
				refs: Vec::new(),
			},
		);
		manifest
			.outputs
			.insert("out/a.luau".to_owned(), encode_hex(&[0x33; 32]));

		let encoded = encode_manifest_mirror(&temp.dir(), false, stamp, digest, &manifest).expect("encode mirror");
		let decoded = decode_manifest_mirror(
			&encoded,
			&temp.dir(),
			false,
			stamp,
			stamp.mtime.saturating_add(1_000_000_000),
			&tsbuildinfo,
		)
		.expect("decode mirror");
		assert_eq!(decoded, manifest);

		// Mismatched project dir, preserve_symlinks, stamp, or corrupt payload returns None.
		assert!(
			decode_manifest_mirror(
				&encoded,
				"/other/dir",
				false,
				stamp,
				stamp.mtime.saturating_add(1_000_000_000),
				&tsbuildinfo
			)
			.is_none()
		);
		assert!(
			decode_manifest_mirror(
				&encoded,
				&temp.dir(),
				true,
				stamp,
				stamp.mtime.saturating_add(1_000_000_000),
				&tsbuildinfo
			)
			.is_none()
		);
		let mut other_stamp = stamp;
		other_stamp.len += 1;
		assert!(
			decode_manifest_mirror(
				&encoded,
				&temp.dir(),
				false,
				other_stamp,
				stamp.mtime.saturating_add(1_000_000_000),
				&tsbuildinfo
			)
			.is_none()
		);
		assert!(
			decode_manifest_mirror(
				b"corrupt",
				&temp.dir(),
				false,
				stamp,
				stamp.mtime.saturating_add(1_000_000_000),
				&tsbuildinfo
			)
			.is_none()
		);

		// When racy (`mirror_mtime <= stamp.mtime`), SHA-256 validates `tsbuildinfo` contents.
		assert_eq!(
			decode_manifest_mirror(&encoded, &temp.dir(), false, stamp, stamp.mtime, &tsbuildinfo),
			Some(manifest)
		);
		temp.write("out/tsconfig.tsbuildinfo", "{\"changed\":true}\n");
		assert!(decode_manifest_mirror(&encoded, &temp.dir(), false, stamp, stamp.mtime, &tsbuildinfo).is_none());
	}

	#[test]
	fn graph_reuse_handles_imports_dts_and_file_add_remove() {
		let temp = crate::tests::write_project("@scope/graph-reuse", "");
		crate::tests::output::enable_incremental_builds(&temp);
		temp.write("src/dep.ts", "export const DEP = 1;\n");
		temp.write("src/other.ts", "export const OTHER = 2;\n");
		temp.write("src/main.ts", "import { DEP } from \"./dep\";\nexport const X = DEP;\n");
		temp.write("src/types.d.ts", "declare const GLOBAL_TAG: string;\n");

		let opts = crate::ProjectOptions::default();
		let first = crate::tests::output::build(&temp.dir(), &opts);
		assert_eq!(first.emitted_files.len(), 3);

		// 1. Edit main.ts to also import `./other`; dep/other/types.d.ts keep their refs, main updates.
		temp.write(
			"src/main.ts",
			"import { DEP } from \"./dep\";\nimport { OTHER } from \"./other\";\nexport const X = DEP + OTHER;\n",
		);
		let second = crate::tests::output::build(&temp.dir(), &opts);
		assert_eq!(second.emitted_files.len(), 1);

		// 2. Edit `other.ts`: must re-emit both `other.ts` and `main.ts` (proving main's updated ref persisted).
		// Note: `main.luau` has identical bytes so `OutputWriter` may hash-skip the disk write; check `outputs`.
		temp.write("src/other.ts", "export const OTHER = 3;\n");
		let third = crate::tests::output::build(&temp.dir(), &opts);
		assert_eq!(third.outputs.len(), 2);
		assert!(third.outputs.keys().any(|k| k.ends_with("main.luau")));
		assert!(third.outputs.keys().any(|k| k.ends_with("other.luau")));

		// 3. Edit `src/types.d.ts`: global declaration change invalidates source files.
		temp.write("src/types.d.ts", "declare const GLOBAL_TAG: number;\n");
		let fourth = crate::tests::output::build(&temp.dir(), &opts);
		assert_eq!(fourth.outputs.len(), 3);

		// 4. Add a new file and delete it cleanly.
		temp.write("src/added.ts", "export const ADDED = 4;\n");
		let fifth = crate::tests::output::build(&temp.dir(), &opts);
		assert_eq!(fifth.outputs.len(), 1);
		std::fs::remove_file(temp.join("src/added.ts")).expect("remove added.ts");
		let sixth = crate::tests::output::build(&temp.dir(), &opts);
		assert!(sixth.outputs.is_empty());
	}
}
