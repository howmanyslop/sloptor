//! Pre-program binary fast-noop cache (`.rotor/cache/fast-noop-<hash>.bin`).
//!
//! When an incremental build finishes cleanly without overlays, external transformer plugins,
//! Flamework, or project references, it records a compact binary snapshot of every input, output,
//! config, include, copied file, environment variable, and watched directory. On the next build,
//! [`try_fast_noop_project`] validates those metadata stamps before creating a `tsrs` `Program` or
//! spawning a 512 MiB checker thread, returning immediately on a hit and falling back cleanly to the
//! full incremental pipeline on any mismatch, missing entry, or corruption.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use rotor_rojo::{PartitionInfo, PathTranslator, canonical_file_name};
use rotor_support::{gopath, logservice};
use rotor_tsrs::P;
use rotor_tsrs::ast::SourceFile;
use rotor_tsrs::compiler::Program;
use rustc_hash::FxHashMap;
use sha2::{Digest, Sha256};

use crate::compile::{Error, Failure};
use crate::copyfilesgate::{COPY_FILES_CACHE_FILENAME, CopyFilesGateOutputs, compiler_version};
use crate::incremental_manifest::IncrementalManifest;
use crate::input_stamps::decode_hex as decode_hex_sha256;
use crate::macro_inputs::collect_macro_inputs;
use crate::output::{BuildFailure, BuildResult};
use crate::output_record::OUTPUT_RECORD_FILENAME;
use crate::output_stamps::FileStamp;
use crate::package_layout::hex_sha256;
use crate::parallelwrite::write_workers;
use crate::project::{ProjectOptions, resolve_include_path};
use crate::rbxts_options::RbxtsOptions;

const MAGIC: &[u8; 8] = b"SLOPNOOP";
const FORMAT_VERSION: u32 = 3;

const KIND_INPUT: u8 = 0;
const KIND_OUTPUT: u8 = 1;
const KIND_MISSING: u8 = 2;

/// Parallel stat threshold on Unix (avoids thread dispatch overhead on small projects like `hello`).
#[cfg(not(windows))]
const PARALLEL_STAT_CUTOFF: usize = 256;

/// One watched file entry in the fast-noop snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FastNoopFileEntry {
	pub(crate) path: String,
	pub(crate) kind: u8,
	pub(crate) stamp: FileStamp,
	pub(crate) sha256: Option<[u8; 32]>,
}

/// Borrowed zero-copy view of one watched file entry inside an encoded `SLOPNOOP` buffer.
#[derive(Clone, Copy)]
struct FastNoopFileRef<'a> {
	path: &'a str,
	kind: u8,
	stamp: FileStamp,
	sha256: Option<&'a [u8; 32]>,
}

#[cfg(test)]
impl FastNoopFileEntry {
	fn as_ref(&self) -> FastNoopFileRef<'_> {
		FastNoopFileRef {
			path: &self.path,
			kind: self.kind,
			stamp: self.stamp,
			sha256: self.sha256.as_ref(),
		}
	}
}

/// One watched directory entry in the fast-noop snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FastNoopDirEntry {
	pub(crate) path: String,
	pub(crate) stamp: FileStamp,
	/// Directories created/updated by the build itself (`out/**`, `include/`) can legitimately
	/// fall inside Windows' 20 ms racily-clean window right after a build.
	pub(crate) is_build_output_dir: bool,
}

/// Decoded snapshot persisted to `.rotor/cache/fast-noop-<hash>.bin`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct FastNoopSnapshot {
	compiler_version: String,
	options_hash: [u8; 32],
	output_dir: String,
	total_sources: u32,
	uses_env_macro: bool,
	uses_macros: bool,
	owned_outputs: Vec<String>,
	rojo_warnings: Vec<String>,
	env_vars: Vec<(String, Option<String>)>,
	files: Vec<FastNoopFileEntry>,
	dirs: Vec<FastNoopDirEntry>,
}

/// Inputs collected at the end of a clean incremental build to persist a fast-noop snapshot.
pub(crate) struct FastNoopCapture<'a> {
	pub(crate) dir: &'a str,
	pub(crate) program: &'a Program,
	pub(crate) opts: &'a ProjectOptions,
	pub(crate) manifest: &'a IncrementalManifest,
	pub(crate) manifest_path: &'a str,
	pub(crate) path_translator: &'a PathTranslator,
	pub(crate) root_dirs: &'a [String],
	pub(crate) package_json_path: Option<&'a str>,
	pub(crate) rojo_config_path: Option<&'a str>,
	pub(crate) rojo_warnings: &'a [String],
	pub(crate) rojo_walked_configs: &'a [String],
	pub(crate) rojo_walked_directories: &'a [String],
	pub(crate) rojo_partitions: &'a [PartitionInfo],
	pub(crate) copy_files_gate: &'a CopyFilesGateOutputs,
	pub(crate) include_outputs: &'a [String],
	pub(crate) source_files: &'a [P<SourceFile>],
	pub(crate) result: &'a BuildResult,
	pub(crate) input_stamps: &'a [(String, FileStamp, [u8; 32])],
	pub(crate) output_stamps: &'a FxHashMap<String, (FileStamp, [u8; 32])>,
	pub(crate) manifest_stamp: Option<(FileStamp, [u8; 32])>,
	pub(crate) copy_cache_stamp: Option<(FileStamp, [u8; 32])>,
}

fn resolve_project_paths(project_dir: &str, ts_config_path: &str) -> Option<(String, String)> {
	let dir = gopath::abs(project_dir).ok()?;
	let dir = gopath::to_slash(&dir).into_owned();
	let config_path = if ts_config_path.is_empty() {
		format!("{dir}/tsconfig.json")
	} else {
		let abs = gopath::abs(ts_config_path).ok()?;
		gopath::to_slash(&abs).into_owned()
	};
	Some((dir, config_path))
}

fn cache_path(dir: &str, config_path: &str) -> String {
	let digest = hex_sha256(config_path.as_bytes());
	let prefix = &digest[..16];
	gopath::join(&[
		&gopath::from_slash(dir),
		".rotor",
		"cache",
		&format!("fast-noop-{prefix}.bin"),
	])
}

fn hash_opt_bool(hasher: &mut Sha256, value: Option<bool>) {
	let tag = match value {
		None => 0u8,
		Some(false) => 1u8,
		Some(true) => 2u8,
	};
	hasher.update([tag]);
}

fn hash_opt_str(hasher: &mut Sha256, value: Option<&str>) {
	match value {
		None => hasher.update([0u8]),
		Some(text) => {
			hasher.update([1u8]);
			hasher.update((text.len() as u64).to_le_bytes());
			hasher.update(text.as_bytes());
		}
	}
}

fn hash_rbxts_options(hasher: &mut Sha256, opts: Option<&RbxtsOptions>) {
	let Some(opts) = opts else {
		hasher.update([0u8]);
		return;
	};
	hasher.update([1u8]);
	hash_opt_str(hasher, opts.include_path.as_deref());
	hash_opt_str(hasher, opts.rojo.as_deref());
	hash_opt_str(hasher, opts.project_type.as_deref());
	hash_opt_bool(hasher, opts.no_include);
	hash_opt_bool(hasher, opts.log_truthy_changes);
	hash_opt_bool(hasher, opts.optimized_array_appends);
	hash_opt_bool(hasher, opts.native_types);
	hash_opt_bool(hasher, opts.luau_types);
	hash_opt_bool(hasher, opts.optimized_loops);
	hash_opt_bool(hasher, opts.allow_comment_directives);
	hash_opt_bool(hasher, opts.luau);
}

fn compute_options_hash(dir: &str, config_path: &str, opts: &ProjectOptions) -> [u8; 32] {
	let mut hasher = Sha256::new();
	hash_opt_str(&mut hasher, Some(dir));
	hash_opt_str(&mut hasher, Some(config_path));
	hash_opt_str(&mut hasher, Some(&opts.include_path));
	hasher.update([u8::from(opts.emit_include_files)]);
	hash_opt_str(
		&mut hasher,
		opts.project_type.map(rotor_transformer::ProjectType::as_str),
	);
	hash_opt_str(&mut hasher, Some(&opts.rojo_config_path));
	hasher.update([
		u8::from(opts.log_truthy_changes),
		u8::from(opts.allow_comment_directives),
		u8::from(opts.skip_semantic_diagnostics),
		u8::from(opts.optimized_array_appends),
		u8::from(opts.native_types),
		u8::from(opts.luau_types),
		u8::from(opts.no_optimized_loops),
		u8::from(opts.lua_extension),
		u8::from(opts.write_only_changed),
		u8::from(opts.emit_declaration_only),
	]);
	hash_rbxts_options(&mut hasher, opts.solution_argv.as_ref());
	hasher.finalize().into()
}

fn sha256_file(path: &str) -> Option<[u8; 32]> {
	let data = fs::read(path).ok()?;
	Some(Sha256::digest(&data).into())
}

fn write_str(out: &mut Vec<u8>, text: &str) -> Option<()> {
	let len = u32::try_from(text.len()).ok()?;
	out.extend_from_slice(&len.to_le_bytes());
	out.extend_from_slice(text.as_bytes());
	Some(())
}

fn read_str<'a>(input: &mut &'a [u8]) -> Option<&'a str> {
	if input.len() < 4 {
		return None;
	}
	let len = u32::from_le_bytes(input[0..4].try_into().ok()?) as usize;
	*input = &input[4..];
	if input.len() < len {
		return None;
	}
	let text = std::str::from_utf8(&input[..len]).ok()?;
	*input = &input[len..];
	Some(text)
}

fn write_str_vec(out: &mut Vec<u8>, items: &[String]) -> Option<()> {
	let count = u32::try_from(items.len()).ok()?;
	out.extend_from_slice(&count.to_le_bytes());
	for item in items {
		write_str(out, item)?;
	}
	Some(())
}

fn skip_str_vec<'a>(input: &mut &'a [u8]) -> Option<&'a [u8]> {
	let start = *input;
	if input.len() < 4 {
		return None;
	}
	let count = u32::from_le_bytes(input[0..4].try_into().ok()?) as usize;
	*input = &input[4..];
	for _ in 0..count {
		let _ = read_str(input)?;
	}
	let consumed = start.len() - input.len();
	Some(&start[..consumed])
}

fn read_str_vec(input: &mut &[u8]) -> Option<Vec<String>> {
	if input.len() < 4 {
		return None;
	}
	let count = u32::from_le_bytes(input[0..4].try_into().ok()?) as usize;
	*input = &input[4..];
	let mut items = Vec::with_capacity(count);
	for _ in 0..count {
		items.push(read_str(input)?.to_owned());
	}
	Some(items)
}

impl FastNoopSnapshot {
	fn encode(&self) -> Option<Vec<u8>> {
		let mut out = Vec::with_capacity(256 + self.files.len() * 128 + self.dirs.len() * 96);
		out.extend_from_slice(MAGIC);
		out.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
		write_str(&mut out, &self.compiler_version)?;
		out.extend_from_slice(&self.options_hash);
		write_str(&mut out, &self.output_dir)?;
		out.extend_from_slice(&self.total_sources.to_le_bytes());
		out.push(u8::from(self.uses_env_macro));
		out.push(u8::from(self.uses_macros));
		write_str_vec(&mut out, &self.owned_outputs)?;
		write_str_vec(&mut out, &self.rojo_warnings)?;

		let env_count = u32::try_from(self.env_vars.len()).ok()?;
		out.extend_from_slice(&env_count.to_le_bytes());
		for (key, value) in &self.env_vars {
			write_str(&mut out, key)?;
			match value {
				None => out.push(0),
				Some(val) => {
					out.push(1);
					write_str(&mut out, val)?;
				}
			}
		}

		let file_count = u32::try_from(self.files.len()).ok()?;
		out.extend_from_slice(&file_count.to_le_bytes());
		for entry in &self.files {
			write_str(&mut out, &entry.path)?;
			out.push(entry.kind);
			entry.stamp.write_to(&mut out);
			match &entry.sha256 {
				None => out.push(0),
				Some(digest) => {
					out.push(1);
					out.extend_from_slice(digest);
				}
			}
		}

		let dir_count = u32::try_from(self.dirs.len()).ok()?;
		out.extend_from_slice(&dir_count.to_le_bytes());
		for entry in &self.dirs {
			write_str(&mut out, &entry.path)?;
			entry.stamp.write_to(&mut out);
			out.push(u8::from(entry.is_build_output_dir));
		}
		Some(out)
	}

	#[cfg(test)]
	fn decode(bytes: &[u8]) -> Option<Self> {
		if bytes.len() < 12 || &bytes[0..8] != MAGIC {
			return None;
		}
		let version = u32::from_le_bytes(bytes[8..12].try_into().ok()?);
		if version != FORMAT_VERSION {
			return None;
		}
		let mut cursor = &bytes[12..];
		let compiler_version = read_str(&mut cursor)?.to_owned();
		if cursor.len() < 32 {
			return None;
		}
		let options_hash: [u8; 32] = cursor[0..32].try_into().ok()?;
		cursor = &cursor[32..];
		let output_dir = read_str(&mut cursor)?.to_owned();
		if cursor.len() < 6 {
			return None;
		}
		let total_sources = u32::from_le_bytes(cursor[0..4].try_into().ok()?);
		let uses_env_macro = cursor[4] != 0;
		let uses_macros = cursor[5] != 0;
		cursor = &cursor[6..];
		let owned_outputs = read_str_vec(&mut cursor)?;
		let rojo_warnings = read_str_vec(&mut cursor)?;

		let env_vars = decode_env_vars(&mut cursor)?;
		let files = decode_file_entries(&mut cursor)?;
		let dirs = decode_dir_entries(&mut cursor)?;
		if !cursor.is_empty() {
			return None;
		}
		Some(Self {
			compiler_version,
			options_hash,
			output_dir,
			total_sources,
			uses_env_macro,
			uses_macros,
			owned_outputs,
			rojo_warnings,
			env_vars,
			files,
			dirs,
		})
	}
}

#[cfg(test)]
fn decode_env_vars(cursor: &mut &[u8]) -> Option<Vec<(String, Option<String>)>> {
	if cursor.len() < 4 {
		return None;
	}
	let env_count = u32::from_le_bytes(cursor[0..4].try_into().ok()?) as usize;
	*cursor = &cursor[4..];
	let mut env_vars = Vec::with_capacity(env_count);
	for _ in 0..env_count {
		let key = read_str(cursor)?.to_owned();
		let tag = *cursor.first()?;
		*cursor = &cursor[1..];
		let value = match tag {
			0 => None,
			1 => Some(read_str(cursor)?.to_owned()),
			_ => return None,
		};
		env_vars.push((key, value));
	}
	Some(env_vars)
}

#[cfg(test)]
fn decode_file_entries(cursor: &mut &[u8]) -> Option<Vec<FastNoopFileEntry>> {
	if cursor.len() < 4 {
		return None;
	}
	let file_count = u32::from_le_bytes(cursor[0..4].try_into().ok()?) as usize;
	*cursor = &cursor[4..];
	let mut files = Vec::with_capacity(file_count);
	for _ in 0..file_count {
		let path = read_str(cursor)?.to_owned();
		let kind = *cursor.first()?;
		*cursor = &cursor[1..];
		let stamp = FileStamp::read_from(cursor)?;
		let has_hash = *cursor.first()?;
		*cursor = &cursor[1..];
		let sha256 = match has_hash {
			0 => None,
			1 => {
				if cursor.len() < 32 {
					return None;
				}
				let digest: [u8; 32] = cursor[0..32].try_into().ok()?;
				*cursor = &cursor[32..];
				Some(digest)
			}
			_ => return None,
		};
		files.push(FastNoopFileEntry {
			path,
			kind,
			stamp,
			sha256,
		});
	}
	Some(files)
}

#[cfg(test)]
fn decode_dir_entries(cursor: &mut &[u8]) -> Option<Vec<FastNoopDirEntry>> {
	if cursor.len() < 4 {
		return None;
	}
	let dir_count = u32::from_le_bytes(cursor[0..4].try_into().ok()?) as usize;
	*cursor = &cursor[4..];
	let mut dirs = Vec::with_capacity(dir_count);
	for _ in 0..dir_count {
		let path = read_str(cursor)?.to_owned();
		let stamp = FileStamp::read_from(cursor)?;
		let is_build_output_dir = *cursor.first()? != 0;
		*cursor = &cursor[1..];
		dirs.push(FastNoopDirEntry {
			path,
			stamp,
			is_build_output_dir,
		});
	}
	Some(dirs)
}

fn validate_env_vars_zero_copy(cursor: &mut &[u8]) -> Option<()> {
	if cursor.len() < 4 {
		return None;
	}
	let env_count = u32::from_le_bytes(cursor[0..4].try_into().ok()?) as usize;
	*cursor = &cursor[4..];
	for _ in 0..env_count {
		let key = read_str(cursor)?;
		let tag = *cursor.first()?;
		*cursor = &cursor[1..];
		match tag {
			0 => {
				if std::env::var_os(key).is_some() {
					return None;
				}
			}
			1 => {
				let expected = read_str(cursor)?;
				if std::env::var(key).ok().as_deref() != Some(expected) {
					return None;
				}
			}
			_ => return None,
		}
	}
	Some(())
}

fn decode_file_refs<'a>(cursor: &mut &'a [u8]) -> Option<Vec<FastNoopFileRef<'a>>> {
	if cursor.len() < 4 {
		return None;
	}
	let file_count = u32::from_le_bytes(cursor[0..4].try_into().ok()?) as usize;
	*cursor = &cursor[4..];
	let mut files = Vec::with_capacity(file_count);
	for _ in 0..file_count {
		let path = read_str(cursor)?;
		let kind = *cursor.first()?;
		*cursor = &cursor[1..];
		let stamp = FileStamp::read_from(cursor)?;
		let has_hash = *cursor.first()?;
		*cursor = &cursor[1..];
		let sha256 = match has_hash {
			0 => None,
			1 => {
				if cursor.len() < 32 {
					return None;
				}
				let digest: &'a [u8; 32] = cursor[0..32].try_into().ok()?;
				*cursor = &cursor[32..];
				Some(digest)
			}
			_ => return None,
		};
		files.push(FastNoopFileRef {
			path,
			kind,
			stamp,
			sha256,
		});
	}
	Some(files)
}

fn validate_dirs_zero_copy(cursor: &mut &[u8], written_mtime: i128) -> Option<usize> {
	if cursor.len() < 4 {
		return None;
	}
	let dir_count = u32::from_le_bytes(cursor[0..4].try_into().ok()?) as usize;
	*cursor = &cursor[4..];
	for _ in 0..dir_count {
		let path = read_str(cursor)?;
		let stamp = FileStamp::read_from(cursor)?;
		let is_build_output_dir = *cursor.first()? != 0;
		*cursor = &cursor[1..];
		let meta = fs::metadata(path).ok()?;
		if !meta.is_dir() {
			return None;
		}
		let current = FileStamp::of(&meta)?;
		if !current.dir_matches(&stamp) {
			return None;
		}
		if current.racy(written_mtime) && !is_build_output_dir {
			return None;
		}
	}
	if !cursor.is_empty() {
		return None;
	}
	Some(dir_count)
}

/// Attempts to satisfy a single-project build directly from the binary fast-noop cache without
/// parsing the TypeScript program or spawning a 512 MiB checker thread.
///
/// Returns `None` on any cache miss, stale/missing file, or ineligible options so the caller
/// proceeds with the full incremental build.
#[must_use]
pub fn try_fast_noop_project(project_dir: &str, opts: &ProjectOptions) -> Option<Result<BuildResult, BuildFailure>> {
	if !opts.overlays.is_empty() || opts.emit_declaration_only || opts.census.is_some() {
		return None;
	}
	let (dir, config_path) = resolve_project_paths(project_dir, &opts.ts_config_path)?;
	let path = cache_path(&dir, &config_path);
	let written = fs::metadata(&path).ok().and_then(|meta| FileStamp::of(&meta))?;
	let bytes = fs::read(&path).ok()?;
	if bytes.len() < 12 || &bytes[0..8] != MAGIC {
		return None;
	}
	let version = u32::from_le_bytes(bytes[8..12].try_into().ok()?);
	if version != FORMAT_VERSION {
		return None;
	}
	let mut cursor = &bytes[12..];
	if read_str(&mut cursor)? != compiler_version() {
		return None;
	}
	if cursor.len() < 32 {
		return None;
	}
	let expected_hash = compute_options_hash(&dir, &config_path, opts);
	if cursor[0..32] != expected_hash {
		return None;
	}
	cursor = &cursor[32..];
	let output_dir = read_str(&mut cursor)?;
	if cursor.len() < 6 {
		return None;
	}
	let total_sources = u32::from_le_bytes(cursor[0..4].try_into().ok()?);
	let uses_env_macro = cursor[4] != 0;
	let uses_macros = cursor[5] != 0;
	cursor = &cursor[6..];
	let mut owned_outputs_raw = skip_str_vec(&mut cursor)?;
	let mut rojo_warnings_raw = skip_str_vec(&mut cursor)?;

	validate_env_vars_zero_copy(&mut cursor)?;
	let files = decode_file_refs(&mut cursor)?;
	let dir_count = validate_dirs_zero_copy(&mut cursor, written.mtime)?;
	let had_racy = validate_file_refs(&files, dir_count, written.mtime)?;
	if had_racy {
		maybe_graduate_cache_mtime(&path, written.mtime);
	}

	let owned_outputs = read_str_vec(&mut owned_outputs_raw)?;
	let rojo_warnings = read_str_vec(&mut rojo_warnings_raw)?;

	if let Some(timings) = &opts.timings {
		timings.set_effective_write_workers(write_workers());
		timings.default_config_path(&config_path);
		timings.set_source_counts(total_sources as usize, 0);
	}
	if opts.cancelled() {
		if let Some(timings) = &opts.timings {
			timings.finish();
		}
		return Some(Err(Failure::bare(Error::message("compile: context canceled")).into()));
	}
	for warning in &rojo_warnings {
		logservice::warn(warning);
	}
	if let Some(timings) = &opts.timings {
		timings.finish();
	}
	Some(Ok(BuildResult {
		owned_outputs,
		output_dir: output_dir.to_owned(),
		uses_env_macro,
		uses_macros,
		..BuildResult::default()
	}))
}

fn validate_file_refs(files: &[FastNoopFileRef<'_>], dir_count: usize, written_mtime: i128) -> Option<bool> {
	let had_racy = AtomicBool::new(false);

	#[cfg(windows)]
	{
		let _ = dir_count;
		if !validate_files_windows_refs(files, written_mtime, &had_racy) {
			return None;
		}
	}
	#[cfg(not(windows))]
	{
		if files.len() + dir_count >= PARALLEL_STAT_CUTOFF {
			let failed = AtomicBool::new(false);
			let workers = write_workers().min(4);
			let chunk_size = files.len().div_ceil(workers).max(1);
			rotor_tsrs::threads::scope_io(|scope| {
				let chunks: Vec<&[FastNoopFileRef<'_>]> = files.chunks(chunk_size).collect();
				let mut handles = Vec::with_capacity(chunks.len().saturating_sub(1));
				for chunk in chunks.iter().skip(1) {
					let chunk = *chunk;
					let failed = &failed;
					let had_racy = &had_racy;
					handles.push(scope.spawn(move || {
						for entry in chunk {
							if failed.load(Ordering::Relaxed) {
								return;
							}
							if !validate_file_ref(*entry, written_mtime, had_racy) {
								failed.store(true, Ordering::Relaxed);
								return;
							}
						}
					}));
				}
				if let Some(first) = chunks.first() {
					for entry in *first {
						if failed.load(Ordering::Relaxed) {
							break;
						}
						if !validate_file_ref(*entry, written_mtime, &had_racy) {
							failed.store(true, Ordering::Relaxed);
							break;
						}
					}
				}
				for handle in handles {
					let _ = handle.join();
				}
			});
			if failed.load(Ordering::Relaxed) {
				return None;
			}
		} else {
			for entry in files {
				if !validate_file_ref(*entry, written_mtime, &had_racy) {
					return None;
				}
			}
		}
	}

	Some(had_racy.load(Ordering::Relaxed))
}

fn validate_file_ref(entry: FastNoopFileRef<'_>, written_mtime: i128, had_racy: &AtomicBool) -> bool {
	if entry.kind == KIND_MISSING {
		return fs::symlink_metadata(entry.path).is_err();
	}
	let meta = if entry.kind == KIND_OUTPUT {
		let Ok(meta) = fs::symlink_metadata(entry.path) else {
			return false;
		};
		if !meta.file_type().is_file() {
			return false;
		}
		meta
	} else {
		let Ok(meta) = fs::metadata(entry.path) else {
			return false;
		};
		if !meta.is_file() {
			return false;
		}
		meta
	};
	validate_metadata_against_ref(&meta, entry, written_mtime, had_racy)
}

fn validate_metadata_against_ref(
	meta: &fs::Metadata,
	entry: FastNoopFileRef<'_>,
	written_mtime: i128,
	had_racy: &AtomicBool,
) -> bool {
	let Some(current) = FileStamp::of(meta) else {
		return false;
	};
	if current != entry.stamp {
		return false;
	}
	if current.racy(written_mtime) {
		// Racily-clean graduation: verify content hash instead of bailing to a full Program parse.
		let Some(expected_hash) = entry.sha256 else {
			return false;
		};
		let Some(actual_hash) = sha256_file(entry.path) else {
			return false;
		};
		if actual_hash != *expected_hash {
			return false;
		}
		had_racy.store(true, Ordering::Relaxed);
	}
	true
}

/// Validates a directory batch via a single `fs::read_dir` scan. On Windows, `DirEntry::metadata`
/// reads cached `WIN32_FIND_DATAW` with zero extra `CreateFileW` syscalls, avoiding per-file
/// NTFS/Defender overhead while also handling reparse points (junctions/symlinks).
#[cfg(test)]
pub(crate) fn validate_dir_batch(
	parent: &str,
	entries: &[&FastNoopFileEntry],
	written_mtime: i128,
	had_racy: &AtomicBool,
	case_insensitive: bool,
) -> bool {
	let refs: Vec<FastNoopFileRef<'_>> = entries.iter().map(|entry| entry.as_ref()).collect();
	validate_dir_batch_refs(parent, &refs, written_mtime, had_racy, case_insensitive)
}

#[cfg(any(windows, test))]
fn validate_dir_batch_refs(
	parent: &str,
	entries: &[FastNoopFileRef<'_>],
	written_mtime: i128,
	had_racy: &AtomicBool,
	case_insensitive: bool,
) -> bool {
	let Ok(read_dir) = fs::read_dir(parent) else {
		return false;
	};
	let mut dir_entries: FxHashMap<String, fs::DirEntry> = FxHashMap::default();
	for item in read_dir {
		let Ok(item) = item else {
			return false;
		};
		let name = item.file_name().to_string_lossy().into_owned();
		let key = if case_insensitive {
			name.to_ascii_lowercase()
		} else {
			name
		};
		dir_entries.insert(key, item);
	}
	for &entry in entries {
		let base = gopath::base(entry.path);
		let key = if case_insensitive {
			base.to_ascii_lowercase()
		} else {
			base
		};
		if entry.kind == KIND_MISSING {
			if dir_entries.contains_key(&key) {
				return false;
			}
			continue;
		}
		let Some(found) = dir_entries.get(&key) else {
			return false;
		};
		let Ok(ft) = found.file_type() else {
			return false;
		};
		let is_reparse_or_link = ft.is_symlink() || !(ft.is_file() || ft.is_dir());
		if is_reparse_or_link {
			if entry.kind == KIND_OUTPUT {
				return false;
			}
			if !validate_file_ref(entry, written_mtime, had_racy) {
				return false;
			}
			continue;
		}
		if !ft.is_file() {
			return false;
		}
		let Ok(meta) = found.metadata() else {
			return false;
		};
		if !validate_metadata_against_ref(&meta, entry, written_mtime, had_racy) {
			return false;
		}
	}
	true
}

#[cfg(windows)]
fn validate_files_windows_refs(files: &[FastNoopFileRef<'_>], written_mtime: i128, had_racy: &AtomicBool) -> bool {
	let mut by_parent: FxHashMap<String, Vec<FastNoopFileRef<'_>>> = FxHashMap::default();
	for &entry in files {
		by_parent.entry(gopath::dir(entry.path)).or_default().push(entry);
	}
	let mut batches: Vec<(String, Vec<FastNoopFileRef<'_>>)> = Vec::new();
	let mut standalone: Vec<FastNoopFileRef<'_>> = Vec::new();
	for (parent, group) in by_parent {
		if group.len() >= 4 {
			batches.push((parent, group));
		} else {
			standalone.extend(group);
		}
	}
	let failed = AtomicBool::new(false);
	let workers = write_workers().min(4);
	if batches.len() >= 2 && workers > 1 {
		let chunk_size = batches.len().div_ceil(workers).max(1);
		rotor_tsrs::threads::scope_io(|scope| {
			let chunks: Vec<&[(String, Vec<FastNoopFileRef<'_>>)]> = batches.chunks(chunk_size).collect();
			let mut handles = Vec::with_capacity(chunks.len().saturating_sub(1));
			for chunk in chunks.iter().skip(1) {
				let chunk = *chunk;
				let failed = &failed;
				let had_racy = &had_racy;
				handles.push(scope.spawn(move || {
					for (parent, group) in chunk {
						if failed.load(Ordering::Relaxed) {
							return;
						}
						if !validate_dir_batch_refs(parent, group, written_mtime, had_racy, true) {
							failed.store(true, Ordering::Relaxed);
							return;
						}
					}
				}));
			}
			if let Some(first) = chunks.first() {
				for (parent, group) in *first {
					if failed.load(Ordering::Relaxed) {
						break;
					}
					if !validate_dir_batch_refs(parent, group, written_mtime, had_racy, true) {
						failed.store(true, Ordering::Relaxed);
						break;
					}
				}
			}
			for handle in handles {
				let _ = handle.join();
			}
		});
		if failed.load(Ordering::Relaxed) {
			return false;
		}
	} else {
		for (parent, group) in &batches {
			if !validate_dir_batch_refs(parent, group, written_mtime, had_racy, true) {
				return false;
			}
		}
	}
	for entry in standalone {
		if !validate_file_ref(entry, written_mtime, had_racy) {
			return false;
		}
	}
	true
}

/// Advances the fast-noop file's mtime once enough wall-clock time has elapsed past `written_mtime`
/// so previously racily-clean outputs graduate to pure zero-read stat hits on future rebuilds.
fn maybe_graduate_cache_mtime(path: &str, written_mtime: i128) {
	let now = SystemTime::now();
	// Require a 25 ms margin on both Windows (15.625 ms timer tick) and Unix (Linux 4-10 ms
	// `CLOCK_REALTIME_COARSE` jiffies) so a userspace `set_modified(SystemTime::now())` can never
	// race ahead of the kernel's filesystem clock. On 1-second-granularity filesystems (subsec
	// nanoseconds == 0), wait a full 1.1 s before graduating.
	let min_advance = if cfg!(windows) {
		Duration::from_millis(25)
	} else if written_mtime % 1_000_000_000 == 0 {
		Duration::from_millis(1100)
	} else {
		Duration::from_millis(25)
	};
	let Ok(now_since_epoch) = now.duration_since(SystemTime::UNIX_EPOCH) else {
		return;
	};
	let now_units = if cfg!(windows) {
		// 100-ns FILETIME ticks since 1601-01-01 = Unix epoch + 11644473600s.
		i128::from(now_since_epoch.as_secs().saturating_add(11_644_473_600)) * 10_000_000
			+ i128::from(now_since_epoch.subsec_nanos() / 100)
	} else {
		i128::try_from(now_since_epoch.as_nanos()).unwrap_or(i128::MAX)
	};
	let margin = if cfg!(windows) {
		i128::try_from(min_advance.as_nanos() / 100).unwrap_or(250_000)
	} else {
		i128::try_from(min_advance.as_nanos()).unwrap_or(25_000_000)
	};
	if now_units >= written_mtime.saturating_add(margin)
		&& let Ok(file) = fs::File::options().write(true).open(path)
	{
		let _ = file.set_modified(now);
	}
}

/// Captures and persists a binary fast-noop snapshot after a clean incremental build.
///
/// Best-effort: any failure (e.g. transient Windows Defender handle lock) removes/leaves the
/// accelerator without failing the build.
#[expect(
	clippy::too_many_lines,
	reason = "collects all watched files and dirs for a sound snapshot"
)]
pub(crate) fn write_fast_noop_snapshot(capture: &FastNoopCapture<'_>) {
	let Some((dir, config_path)) = resolve_project_paths(capture.dir, &capture.opts.ts_config_path) else {
		return;
	};
	let Ok(total_sources) = u32::try_from(capture.source_files.len()) else {
		return;
	};
	let native_dir = gopath::from_slash(&dir).into_owned();
	let native_config = gopath::from_slash(&config_path).into_owned();

	let mut file_map: BTreeMap<String, FastNoopFileEntry> = BTreeMap::new();
	let mut dir_map: BTreeMap<String, FastNoopDirEntry> = BTreeMap::new();

	let record_input = |file_map: &mut BTreeMap<String, FastNoopFileEntry>, path: &str, sha256: Option<[u8; 32]>| {
		let cleaned = gopath::clean(&gopath::from_slash(path));
		if let Ok(meta) = fs::metadata(&cleaned)
			&& meta.is_file()
			&& let Some(stamp) = FileStamp::of(&meta)
		{
			file_map.insert(
				cleaned.clone(),
				FastNoopFileEntry {
					path: cleaned,
					kind: KIND_INPUT,
					stamp,
					sha256,
				},
			);
			return true;
		}
		false
	};
	let record_output = |file_map: &mut BTreeMap<String, FastNoopFileEntry>, path: &str, sha256: Option<[u8; 32]>| {
		let cleaned = gopath::clean(&gopath::from_slash(path));
		if let Ok(meta) = fs::symlink_metadata(&cleaned)
			&& meta.file_type().is_file()
			&& let Some(stamp) = FileStamp::of(&meta)
		{
			file_map.insert(
				cleaned.clone(),
				FastNoopFileEntry {
					path: cleaned,
					kind: KIND_OUTPUT,
					stamp,
					sha256,
				},
			);
			return true;
		}
		false
	};
	let record_missing = |file_map: &mut BTreeMap<String, FastNoopFileEntry>, path: &str| {
		let cleaned = gopath::clean(&gopath::from_slash(path));
		file_map.entry(cleaned.clone()).or_insert_with(|| FastNoopFileEntry {
			path: cleaned,
			kind: KIND_MISSING,
			stamp: FileStamp::default(),
			sha256: None,
		});
	};
	let record_dir = |dir_map: &mut BTreeMap<String, FastNoopDirEntry>, path: &str, is_build_output_dir: bool| {
		let cleaned = gopath::clean(&gopath::from_slash(path));
		if let Ok(meta) = fs::metadata(&cleaned)
			&& meta.is_dir()
			&& let Some(stamp) = FileStamp::of(&meta)
		{
			dir_map
				.entry(cleaned.clone())
				.and_modify(|existing| existing.is_build_output_dir |= is_build_output_dir)
				.or_insert(FastNoopDirEntry {
					path: cleaned,
					stamp,
					is_build_output_dir,
				});
		}
	};

	// 1. Config files: tsconfig + extends chain, package.json, rotor.toml, Rojo configs.
	if !record_input(&mut file_map, &native_config, sha256_file(&native_config)) {
		return;
	}
	for link in rotor_tsrs::tsconfig::extends_chain(&native_config) {
		if !record_input(&mut file_map, &link, sha256_file(&link)) {
			return;
		}
	}
	if let Some(pkg) = capture.package_json_path
		&& !pkg.is_empty()
		&& !record_input(&mut file_map, pkg, sha256_file(pkg))
	{
		return;
	}
	let rotor_toml = gopath::join(&[&native_dir, "rotor.toml"]);
	if !record_input(&mut file_map, &rotor_toml, sha256_file(&rotor_toml)) {
		record_missing(&mut file_map, &rotor_toml);
	}
	if let Some(rojo_cfg) = capture.rojo_config_path {
		if !record_input(&mut file_map, rojo_cfg, sha256_file(rojo_cfg)) {
			return;
		}
	} else {
		record_missing(&mut file_map, &gopath::join(&[&native_dir, "default.project.json"]));
	}
	for cfg in capture.rojo_walked_configs {
		if !record_input(&mut file_map, cfg, sha256_file(cfg)) {
			return;
		}
	}

	// 1b. Package layout inputs (manifests, candidate default.project.json files, resolver walks).
	if let Some(layout) = capture.opts.package_layout.as_ref() {
		for manifest in &layout.manifests {
			if !record_input(&mut file_map, manifest, sha256_file(manifest)) {
				record_missing(&mut file_map, manifest);
			}
		}
		for project_path in layout.files.paths() {
			if Path::new(&project_path).exists() {
				if !record_input(&mut file_map, &project_path, sha256_file(&project_path)) {
					return;
				}
			} else {
				record_missing(&mut file_map, &project_path);
			}
		}
		for resolver in &layout.resolvers {
			let state = resolver.state();
			for cfg in &state.walked_configs {
				if !record_input(&mut file_map, cfg, sha256_file(cfg)) {
					record_missing(&mut file_map, cfg);
				}
			}
			for walked_dir in &state.walked_directories {
				record_dir(&mut dir_map, walked_dir, false);
			}
		}
	}

	// 2. Manifest and copy-files gate files.
	if let Some((stamp, digest)) = capture.manifest_stamp {
		let cleaned = gopath::clean(&gopath::from_slash(capture.manifest_path));
		file_map.insert(
			cleaned.clone(),
			FastNoopFileEntry {
				path: cleaned,
				kind: KIND_OUTPUT,
				stamp,
				sha256: Some(digest),
			},
		);
	} else {
		let manifest_hash = sha256_file(capture.manifest_path);
		if !record_output(&mut file_map, capture.manifest_path, manifest_hash) {
			return;
		}
	}
	let copy_cache_path = gopath::join(&[&capture.path_translator.out_dir, COPY_FILES_CACHE_FILENAME]);
	if let Some((stamp, digest)) = capture.copy_cache_stamp {
		let cleaned = gopath::clean(&gopath::from_slash(&copy_cache_path));
		file_map.insert(
			cleaned.clone(),
			FastNoopFileEntry {
				path: cleaned,
				kind: KIND_OUTPUT,
				stamp,
				sha256: Some(digest),
			},
		);
	} else {
		let copy_cache_hash = sha256_file(&copy_cache_path);
		if !record_output(&mut file_map, &copy_cache_path, copy_cache_hash) {
			record_missing(&mut file_map, &copy_cache_path);
		}
	}

	let output_record_path = gopath::join(&[&capture.path_translator.out_dir, OUTPUT_RECORD_FILENAME]);
	if !record_output(&mut file_map, &output_record_path, sha256_file(&output_record_path)) {
		return;
	}

	// 3. All input files in the incremental manifest (skip synthetic in-memory files).
	let config_dir = gopath::dir(&native_config);
	let env_synthetic = gopath::clean(&gopath::join(&[&config_dir, rotor_tsrs::project::ENV_DECL_FILE_NAME]));
	let macro_synthetic = gopath::clean(&gopath::join(&[&config_dir, rotor_tsrs::project::MACRO_DECL_FILE_NAME]));
	let input_stamp_map: FxHashMap<&str, (FileStamp, [u8; 32])> = capture
		.input_stamps
		.iter()
		.map(|(path, stamp, digest)| (path.as_str(), (*stamp, *digest)))
		.collect();
	for (path, state) in &capture.manifest.files {
		let cleaned = gopath::clean(&gopath::from_slash(path));
		if cleaned == env_synthetic || cleaned == macro_synthetic {
			continue;
		}
		if let Some(&(stamp, digest)) = input_stamp_map.get(cleaned.as_str()) {
			file_map.insert(
				cleaned.clone(),
				FastNoopFileEntry {
					path: cleaned,
					kind: KIND_INPUT,
					stamp,
					sha256: Some(digest),
				},
			);
			continue;
		}
		if !record_input(&mut file_map, &cleaned, decode_hex_sha256(&state.hash)) {
			return;
		}
	}
	for companion in [
		rotor_tsrs::project::ROTOR_TYPES_FILE_NAME,
		rotor_tsrs::project::ENV_DECL_COMPANION,
		rotor_tsrs::project::MACRO_DECL_COMPANION,
	] {
		let companion_path = gopath::join(&[&native_dir, companion]);
		if !Path::new(&companion_path).exists() {
			record_missing(&mut file_map, &companion_path);
		}
	}

	// 4. All outputs, include files, and copied non-compiled files.
	let mut output_parents: BTreeSet<String> = BTreeSet::new();
	for (rel_out, hash) in &capture.manifest.outputs {
		let abs = gopath::join(&[&native_dir, &gopath::from_slash(rel_out)]);
		if let Some(&(stamp, digest)) = capture.output_stamps.get(rel_out.as_str()) {
			let cleaned = gopath::clean(&gopath::from_slash(&abs));
			file_map.insert(
				cleaned.clone(),
				FastNoopFileEntry {
					path: cleaned,
					kind: KIND_OUTPUT,
					stamp,
					sha256: Some(digest),
				},
			);
			output_parents.insert(gopath::dir(&abs));
			continue;
		}
		if !record_output(&mut file_map, &abs, decode_hex_sha256(hash)) {
			return;
		}
		output_parents.insert(gopath::dir(&abs));
	}
	for include_file in capture.include_outputs {
		let hash = sha256_file(include_file);
		if !record_output(&mut file_map, include_file, hash) {
			return;
		}
		output_parents.insert(gopath::dir(include_file));
	}
	for (src, dest) in &capture.copy_files_gate.watched_files {
		if !record_input(&mut file_map, src, None) {
			return;
		}
		let hash = sha256_file(dest);
		if !record_output(&mut file_map, dest, hash) {
			return;
		}
		output_parents.insert(gopath::dir(dest));
	}

	// 5. Macro inputs ($env process variables + .env* files + $file targets).
	let mut env_vars = Vec::new();
	if capture.result.uses_env_macro || capture.result.uses_macros {
		let env_dir_owned;
		let env_dir = if capture.program.options().config_file_path.is_empty() {
			native_dir.as_str()
		} else {
			env_dir_owned = gopath::dir(&gopath::from_slash(&capture.program.options().config_file_path));
			env_dir_owned.as_str()
		};
		let macro_inputs = collect_macro_inputs(env_dir, capture.source_files);
		for key in macro_inputs.values.keys() {
			if let Some(env_name) = key.strip_prefix("env:") {
				env_vars.push((env_name.to_owned(), std::env::var(env_name).ok()));
			}
		}
		for macro_file in &macro_inputs.files {
			if !record_input(&mut file_map, macro_file, sha256_file(macro_file)) {
				record_missing(&mut file_map, macro_file);
			}
		}
	}

	// Ensure `.rotor/cache` exists before recording `native_dir`'s directory stamp so a fresh
	// cold build does not mutate `native_dir`'s mtime after capturing it.
	let path = cache_path(&dir, &config_path);
	let _ = fs::create_dir_all(gopath::dir(&path));

	// 6. Watched directories (catches added/removed/renamed files and symlink retargets).
	record_dir(&mut dir_map, &native_dir, false);
	if config_dir != native_dir {
		record_dir(&mut dir_map, &config_dir, false);
	}
	for root_dir in capture.root_dirs {
		record_dir(&mut dir_map, root_dir, false);
	}
	for walked in &capture.copy_files_gate.watched_dirs {
		record_dir(&mut dir_map, walked, false);
	}
	record_dir(&mut dir_map, &capture.path_translator.out_dir, true);
	for parent in output_parents {
		record_dir(&mut dir_map, &parent, true);
	}
	if capture.opts.emit_include_files
		&& let Ok(include_dir) = resolve_include_path(&dir, &capture.opts.include_path)
	{
		record_dir(&mut dir_map, &include_dir, true);
	}
	for walked in capture.rojo_walked_directories {
		let is_out = crate::project::is_path_descendant_of(walked, &capture.path_translator.out_dir);
		record_dir(&mut dir_map, walked, is_out);
	}
	// Resolver walks record physical directories. Watch the lexical ancestors of aliases as
	// well, since retargeting a nested link can leave its old target and the project root intact.
	let case_sensitive = capture.program.use_case_sensitive_file_names();
	for partition in capture.rojo_partitions {
		let mut path = partition.fs_path.clone();
		if fs::metadata(&path).is_err() {
			// A dangling link makes the missing-path check miss until its target is resolved.
			record_missing(&mut file_map, &path);
			continue;
		}
		while canonical_file_name(&crate::sidecar::realpath_or(&path), case_sensitive)
			!= canonical_file_name(&path, case_sensitive)
		{
			record_dir(&mut dir_map, &path, false);
			let parent = gopath::dir(&path);
			if parent == path {
				break;
			}
			record_dir(&mut dir_map, &parent, false);
			path = parent;
		}
	}
	if let Some(type_roots) = &capture.program.options().type_roots {
		for root in type_roots {
			record_dir(&mut dir_map, root, false);
		}
	}

	let snapshot = FastNoopSnapshot {
		compiler_version: compiler_version(),
		options_hash: compute_options_hash(&dir, &config_path, capture.opts),
		output_dir: capture.result.output_dir.clone(),
		total_sources,
		uses_env_macro: capture.result.uses_env_macro,
		uses_macros: capture.result.uses_macros,
		owned_outputs: capture.result.owned_outputs.clone(),
		rojo_warnings: capture.rojo_warnings.to_vec(),
		env_vars,
		files: file_map.into_values().collect(),
		dirs: dir_map.into_values().collect(),
	};
	let Some(encoded) = snapshot.encode() else {
		return;
	};
	if crate::envdecl::atomic_write_file(&path, &encoded).is_err() {
		let _ = fs::remove_file(&path);
	}
}

/// Removes any previously persisted fast-noop snapshot for the project (best-effort).
pub(crate) fn remove_fast_noop_snapshot(project_dir: &str, ts_config_path: &str) {
	if let Some((dir, config_path)) = resolve_project_paths(project_dir, ts_config_path) {
		let _ = fs::remove_file(cache_path(&dir, &config_path));
	}
}

#[cfg(test)]
mod tests {
	use std::sync::atomic::AtomicBool;
	use std::time::{Duration, SystemTime};

	use super::*;

	#[test]
	fn snapshot_binary_round_trip() {
		let snapshot = FastNoopSnapshot {
			compiler_version: "sloptor test".to_owned(),
			options_hash: [0xAB; 32],
			output_dir: "/tmp/proj/out".to_owned(),
			total_sources: 42,
			uses_env_macro: true,
			uses_macros: false,
			owned_outputs: vec!["out/main.luau".to_owned(), "include/RuntimeLib.lua".to_owned()],
			rojo_warnings: vec!["Compiler Warning: test".to_owned()],
			env_vars: vec![("FOO".to_owned(), Some("bar".to_owned())), ("UNSET".to_owned(), None)],
			files: vec![
				FastNoopFileEntry {
					path: "/tmp/proj/src/main.ts".to_owned(),
					kind: KIND_INPUT,
					stamp: FileStamp {
						len: 123,
						mtime: 1_000_000,
						ctime: 1_000_000,
						ino: 7,
						dev: 3,
					},
					sha256: Some([0x11; 32]),
				},
				FastNoopFileEntry {
					path: "/tmp/proj/rotor.toml".to_owned(),
					kind: KIND_MISSING,
					stamp: FileStamp::default(),
					sha256: None,
				},
			],
			dirs: vec![FastNoopDirEntry {
				path: "/tmp/proj/src".to_owned(),
				stamp: FileStamp {
					len: 0,
					mtime: 2_000_000,
					ctime: 2_000_000,
					ino: 9,
					dev: 3,
				},
				is_build_output_dir: false,
			}],
		};
		let encoded = snapshot.encode().expect("encode");
		let decoded = FastNoopSnapshot::decode(&encoded).expect("decode");
		assert_eq!(decoded, snapshot);
		assert!(FastNoopSnapshot::decode(b"not a valid snapshot").is_none());
	}

	#[test]
	fn validate_dir_batch_matches_and_detects_missing_or_modified() {
		let temp = crate::tests::Temp::new();
		temp.write("a.luau", "local a = 1\n");
		temp.write("b.luau", "local b = 2\n");
		let a_path = temp.join("a.luau").to_string_lossy().into_owned();
		let b_path = temp.join("b.luau").to_string_lossy().into_owned();
		let c_path = temp.join("c.luau").to_string_lossy().into_owned();
		let a_meta = fs::symlink_metadata(&a_path).expect("a meta");
		let b_meta = fs::symlink_metadata(&b_path).expect("b meta");
		let entries = [
			FastNoopFileEntry {
				path: a_path.clone(),
				kind: KIND_OUTPUT,
				stamp: FileStamp::of(&a_meta).expect("a stamp"),
				sha256: sha256_file(&a_path),
			},
			FastNoopFileEntry {
				path: b_path,
				kind: KIND_OUTPUT,
				stamp: FileStamp::of(&b_meta).expect("b stamp"),
				sha256: None,
			},
			FastNoopFileEntry {
				path: c_path.clone(),
				kind: KIND_MISSING,
				stamp: FileStamp::default(),
				sha256: None,
			},
		];
		let refs: Vec<&FastNoopFileEntry> = entries.iter().collect();
		let had_racy = AtomicBool::new(false);
		let future_written = entries[0]
			.stamp
			.mtime
			.max(entries[1].stamp.mtime)
			.saturating_add(1_000_000_000);
		assert!(validate_dir_batch(&temp.dir(), &refs, future_written, &had_racy, false));
		assert!(!had_racy.load(Ordering::Relaxed));

		// Racily-clean entry with sha256 graduates without failing.
		let racy_written = entries[0].stamp.mtime;
		let refs_a = [&entries[0]];
		assert!(validate_dir_batch(&temp.dir(), &refs_a, racy_written, &had_racy, false));
		assert!(had_racy.load(Ordering::Relaxed));

		// Creating a previously missing file invalidates the batch.
		temp.write("c.luau", "new\n");
		assert!(!validate_dir_batch(
			&temp.dir(),
			&refs,
			future_written,
			&had_racy,
			false
		));
		let _ = (c_path, Duration::from_secs(1), SystemTime::UNIX_EPOCH);
	}

	#[test]
	fn fast_noop_hits_and_invalidates_on_every_mutation() {
		let temp = crate::tests::write_project(
			"fast-noop-fixture",
			r#"{"name":"fast-noop","tree":{"$className":"DataModel","ReplicatedStorage":{"out":{"$path":"out"},"include":{"$path":"include"}}}}"#,
		);
		crate::tests::output::enable_incremental_builds(&temp);
		let dir = temp.dir();
		let opts = ProjectOptions {
			emit_include_files: true,
			..ProjectOptions::default()
		};

		let seed = crate::tests::output::try_build_settled(&dir, &opts).expect("seed build");
		assert_eq!(seed.emitted_files.len(), 1);
		// The seed build creates directories in the project root, which stay racily clean against
		// the snapshot it wrote; a second build rewrites the snapshot once they have aged out.
		crate::tests::output::try_build_settled(&dir, &opts).expect("settling build");

		// Immediate no-op hits fast_noop directly without creating a Program.
		let hit = try_fast_noop_project(&dir, &opts)
			.expect("fast-noop hit")
			.expect("fast-noop ok");
		assert_eq!(hit.owned_outputs, seed.owned_outputs);
		assert_eq!(hit.output_dir, seed.output_dir);
		assert_eq!(hit.emitted_files.len(), 0);

		// Cancellation is respected on fast-noop hit.
		let cancel = crate::project::Cancellation::default();
		cancel.cancel();
		let cancel_opts = ProjectOptions {
			context: Some(cancel),
			..opts.clone()
		};
		let err = try_fast_noop_project(&dir, &cancel_opts)
			.expect("fast-noop cancel hit")
			.expect_err("fast-noop cancel err");
		assert!(err.failure.to_string().contains("context canceled"));

		// 1. Deleting an output file invalidates fast-noop.
		fs::remove_file(temp.join("out/main.luau")).expect("remove out/main.luau");
		assert!(try_fast_noop_project(&dir, &opts).is_none());
		crate::tests::output::try_build_settled(&dir, &opts).expect("rebuild after output delete");
		assert!(try_fast_noop_project(&dir, &opts).is_some());

		// 2. Deleting an include file invalidates fast-noop.
		fs::remove_file(temp.join("include/RuntimeLib.lua")).expect("remove RuntimeLib.lua");
		assert!(try_fast_noop_project(&dir, &opts).is_none());
		crate::tests::output::try_build_settled(&dir, &opts).expect("rebuild after include delete");
		assert!(try_fast_noop_project(&dir, &opts).is_some());

		// 3. Adding a new source file in src/ invalidates fast-noop via directory mtime.
		temp.write("src/extra.ts", "export const x = 1;\n");
		assert!(try_fast_noop_project(&dir, &opts).is_none());
		crate::tests::output::try_build_settled(&dir, &opts).expect("rebuild after add");
		assert!(try_fast_noop_project(&dir, &opts).is_some());

		// 4. Editing a source file invalidates fast-noop.
		temp.write("src/extra.ts", "export const x = 2;\n");
		assert!(try_fast_noop_project(&dir, &opts).is_none());
		crate::tests::output::try_build_settled(&dir, &opts).expect("rebuild after edit");
		assert!(try_fast_noop_project(&dir, &opts).is_some());

		// 5. Editing default.project.json invalidates fast-noop.
		temp.write(
			"default.project.json",
			r#"{"name":"fast-noop-2","tree":{"$className":"DataModel","ReplicatedStorage":{"out":{"$path":"out"},"include":{"$path":"include"}}}}"#,
		);
		assert!(try_fast_noop_project(&dir, &opts).is_none());
		crate::tests::output::try_build_settled(&dir, &opts).expect("rebuild after rojo edit");
		assert!(try_fast_noop_project(&dir, &opts).is_some());

		// 6. Creating rotor.toml invalidates fast-noop.
		temp.write("rotor.toml", "# empty\n");
		assert!(try_fast_noop_project(&dir, &opts).is_none());
	}

	#[test]
	fn fast_noop_needs_the_output_record() {
		let temp = crate::tests::write_project(
			"fast-noop-record",
			r#"{"name":"fast-noop-record","tree":{"$className":"DataModel","ReplicatedStorage":{"out":{"$path":"out"},"include":{"$path":"include"}}}}"#,
		);
		crate::tests::output::enable_incremental_builds(&temp);
		temp.write("src/old/gone.ts", "export const gone = 1;\n");
		let dir = temp.dir();
		let opts = ProjectOptions::default();
		crate::tests::output::try_build_settled(&dir, &opts).expect("seed build");
		crate::tests::output::try_build_settled(&dir, &opts).expect("settling build");
		assert!(try_fast_noop_project(&dir, &opts).is_some());

		// The state an older version leaves: its snapshot format, and no record.
		let config_path = gopath::to_slash(&temp.join("tsconfig.json").to_string_lossy()).into_owned();
		let snapshot = cache_path(&gopath::to_slash(&dir), &config_path);
		let mut bytes = fs::read(&snapshot).expect("the snapshot reads");
		bytes[8..12].copy_from_slice(&2u32.to_le_bytes());
		fs::write(&snapshot, bytes).expect("the snapshot writes");
		assert!(try_fast_noop_project(&dir, &opts).is_none(), "an older format");

		crate::tests::output::try_build_settled(&dir, &opts).expect("rebuild after the format change");
		assert!(try_fast_noop_project(&dir, &opts).is_some());
		let record = temp.join("out").join(crate::output_record::OUTPUT_RECORD_FILENAME);
		fs::remove_file(&record).expect("the record deletes");
		assert!(try_fast_noop_project(&dir, &opts).is_none(), "no record");

		crate::tests::output::try_build_settled(&dir, &opts).expect("the upgrade build");
		assert!(record.exists());
		let config = fs::read_to_string(temp.join("tsconfig.json")).expect("the config reads");
		temp.write(
			"tsconfig.json",
			config.replacen("\"include\"", "\"exclude\": [\"src/old\"],\n\t\"include\"", 1),
		);
		crate::tests::output::try_build_settled(&dir, &opts).expect("the exclude build");
		assert!(!temp.join("out/old").exists());
	}

	#[test]
	fn fast_noop_catches_same_size_same_mtime_and_edit_revert_within_second() {
		let temp = crate::tests::write_project(
			"fast-noop-same-mtime",
			r#"{"name":"fast-noop-mtime","tree":{"$className":"DataModel","ReplicatedStorage":{"out":{"$path":"out"},"include":{"$path":"include"}}}}"#,
		);
		crate::tests::output::enable_incremental_builds(&temp);
		let original = "export const v = 111;\n";
		let mutated = "export const v = 222;\n";
		assert_eq!(original.len(), mutated.len());
		temp.write("src/main.ts", original);
		let main_path = temp.join("src/main.ts");
		let old_time = SystemTime::now() - Duration::from_secs(60);
		crate::tests::output::set_mtime(&main_path, old_time);

		let dir = temp.dir();
		let opts = ProjectOptions {
			emit_include_files: true,
			..ProjectOptions::default()
		};

		crate::tests::output::try_build_settled(&dir, &opts).expect("seed build");
		// The seed build creates directories in the project root, which stay racily clean against
		// the snapshot it wrote; a second build rewrites the snapshot once they have aged out.
		crate::tests::output::try_build_settled(&dir, &opts).expect("settling build");
		assert!(try_fast_noop_project(&dir, &opts).is_some());

		// 1. Overwrite with same byte length and restore exact original mtime (Unix ctime catches
		//    it even outside the racily-clean window). Windows stamps carry the creation time, not
		//    a change time, so there the restore would be undetectable and is skipped.
		temp.write("src/main.ts", mutated);
		#[cfg(unix)]
		crate::tests::output::set_mtime(&main_path, old_time);
		assert!(
			try_fast_noop_project(&dir, &opts).is_none(),
			"same-size same-mtime edit must invalidate fast-noop"
		);
		crate::tests::output::try_build_settled(&dir, &opts).expect("rebuild after same-mtime edit");
		let out = fs::read_to_string(temp.join("out/main.luau")).expect("read out/main.luau");
		assert!(out.contains("222"), "expected rebuilt output with 222, got:\n{out}");

		// 2. Immediately revert within the same second: must invalidate fast-noop and restore 111.
		temp.write("src/main.ts", original);
		assert!(
			try_fast_noop_project(&dir, &opts).is_none(),
			"revert within the same second must invalidate fast-noop"
		);
		crate::tests::output::try_build_settled(&dir, &opts).expect("rebuild after revert");
		let reverted = fs::read_to_string(temp.join("out/main.luau")).expect("read out/main.luau");
		assert!(
			reverted.contains("111"),
			"expected reverted output with 111, got:\n{reverted}"
		);

		// 3. Racily-clean unit proof: when mtime/ctime match `written_mtime` (same tick), a
		//    content change with identical stamp is caught by the mandatory SHA-256 check.
		let meta = fs::metadata(&main_path).expect("meta");
		let stamp = FileStamp::of(&meta).expect("stamp");
		let wrong_entry = FastNoopFileEntry {
			path: main_path.to_string_lossy().into_owned(),
			kind: KIND_INPUT,
			stamp,
			sha256: Some([0xFF; 32]),
		};
		let had_racy = AtomicBool::new(false);
		assert!(
			!validate_metadata_against_ref(&meta, wrong_entry.as_ref(), stamp.mtime, &had_racy),
			"racily-clean entry with mismatched SHA-256 must fail validation"
		);
	}

	#[test]
	fn fast_noop_catches_tsconfig_and_node_modules_dts_changes() {
		let temp = crate::tests::write_project(
			"fast-noop-deps",
			r#"{"name":"fast-noop-deps","tree":{"$className":"DataModel","ReplicatedStorage":{"out":{"$path":"out"},"include":{"$path":"include"},"rbxts_include":{"node_modules":{"$path":"node_modules"}}}}}"#,
		);
		crate::tests::output::enable_incremental_builds(&temp);
		temp.write(
			"node_modules/@rbxts/dep/package.json",
			r#"{"name":"@rbxts/dep","types":"index.d.ts","main":"init.luau"}"#,
		);
		temp.write(
			"node_modules/@rbxts/dep/index.d.ts",
			"export declare const depVal: number;\n",
		);
		temp.write("node_modules/@rbxts/dep/init.luau", "return { depVal = 1 }\n");
		temp.write(
			"src/main.ts",
			"import { depVal } from \"@rbxts/dep\";\nexport const doubled: number = depVal * 2;\n",
		);

		let dir = temp.dir();
		let opts = ProjectOptions {
			emit_include_files: true,
			..ProjectOptions::default()
		};

		crate::tests::output::try_build_settled(&dir, &opts).expect("seed build");
		// The seed build creates directories in the project root, which stay racily clean against
		// the snapshot it wrote; a second build rewrites the snapshot once they have aged out.
		crate::tests::output::try_build_settled(&dir, &opts).expect("settling build");
		assert!(try_fast_noop_project(&dir, &opts).is_some());

		// 1. Editing tsconfig.json (enabling sourceMap) invalidates fast-noop and emits .map.
		let tsconfig_path = temp.join("tsconfig.json");
		let tsconfig = fs::read_to_string(&tsconfig_path).expect("read tsconfig");
		let updated_tsconfig = tsconfig.replacen(
			"\"outDir\": \"out\"",
			"\"outDir\": \"out\",\n\t\t\"sourceMap\": true",
			1,
		);
		assert_ne!(tsconfig, updated_tsconfig);
		temp.write("tsconfig.json", updated_tsconfig);
		assert!(
			try_fast_noop_project(&dir, &opts).is_none(),
			"editing tsconfig.json must invalidate fast-noop"
		);
		crate::tests::output::try_build_settled(&dir, &opts).expect("rebuild after tsconfig edit");
		assert!(temp.join("out/main.luau.map").exists());
		assert!(try_fast_noop_project(&dir, &opts).is_some());

		// 2. Editing a dependency's .d.ts in node_modules invalidates fast-noop and surfaces the
		//    resulting TypeScript type error.
		temp.write(
			"node_modules/@rbxts/dep/index.d.ts",
			"export declare const depVal: string;\n",
		);
		assert!(
			try_fast_noop_project(&dir, &opts).is_none(),
			"editing node_modules .d.ts must invalidate fast-noop"
		);
		let failed = crate::tests::output::try_build_settled(&dir, &opts);
		assert!(
			failed.is_err(),
			"changing depVal from number to string must fail typechecking on rebuild"
		);
	}
}
