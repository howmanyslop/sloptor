//! `output.go`.
//!
//! The disk-writing build ([`build_project_with_options`]): cleanup, the include copy, the
//! non-compiled file copy, the compile, then the compiled outputs, source maps and declarations,
//! written in parallel, and the incremental manifest.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use rayon::prelude::*;
use rotor_rojo::{PathTranslator, RojoResolverCache};
use rotor_support::{fsutil, gopath, gostr, logservice};
use rotor_tsrs::ast::SourceFile;
use rotor_tsrs::compiler::EmitOnly;
use rotor_tsrs::compiler::Program;
use rotor_tsrs::{Context, P, tspath};
use rustc_hash::FxHashMap;

use crate::compile::{DiagnosticInfo, Error, Failure, diagnostic_info_messages, ts_diagnostic_infos};
use crate::copyfilesgate::{
	CopyFilesGateInputs, copy_files_changed_snapshot, is_protected_output_filename, load_copy_files_gate_pre_build,
};
use crate::declaration_prefetch::DeclarationPrefetch;
use crate::declmap::shift_declaration_map_columns;
use crate::declpaths::{DeclarationPathRewriter, TextEdit, apply_text_edits, non_overlapping_text_edits};
use crate::flamework_config::project_uses_legacy_flamework_transformer;
use crate::flamework_pipeline::{FlameworkPipeline, prepare_flamework_pipeline, run_compile_pipeline_with_options};
use crate::incremental_flamework::flamework_incremental_inputs;
use crate::incremental_manifest::{
	IncrementalManifest, build_incremental_manifest_with_stamps, encode_incremental_manifest,
	incremental_manifest_needs_checker, normalize_source_file_path, prune_missing_outputs, read_incremental_manifest,
	same_incremental_manifest, select_incremental_source_files, write_incremental_manifest,
	write_incremental_manifest_data, write_incremental_manifest_data_with_stamp, write_manifest_mirror,
};
use crate::incremental_salt::{incremental_salt_with_flamework, output_manifest_path};
use crate::incremental_signature::{
	PluginGlobOrigins, changed_source_paths, narrow_selection_by_declaration_signature, recovered_input_paths,
	unrecorded_input_paths,
};
use crate::luau_types::{helper_module_path, project_helper_module, write_helper_module};
use crate::macrodecl::source_uses_macros;
use crate::output_record::{Emit, other_config_makes, sync_output_record};
use crate::outputwriter::OutputWriter;
use crate::outputwriter::WriteOutcome;
use crate::package_layout::prepare_package_layout;
use crate::parallelwrite::{WRITE_SYNC_CUTOFF, parallel_fold_with_cutoff, write_workers, write_workers_for_dirs};
use crate::project::{
	ProjectOptions, create_path_translator, get_root_dirs, lock, new_project_context_with_import_context,
	new_project_program_with_options, project_is_package, project_is_package_cached, project_source_files,
	resolve_include_path, resolve_rojo_config_path, resolve_rojo_config_path_cached,
};
use crate::rotortypes::{ROTOR_TYPES_FILE_NAME, write_rotor_types};
use crate::sidecar::project_uses_transformer_plugins;
use crate::source_trace_sourcemap::rewrite_source_map;
use crate::timings::{Stage, start_stage};

/// `BuildResult`: what a build wrote and owns.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BuildResult {
	/// The compiled Luau, by project-relative output path.
	pub outputs: BTreeMap<String, Vec<u8>>,
	/// Every artifact the project owns: outputs, declarations, source maps and copies.
	pub owned_outputs: Vec<String>,
	/// The compiled outputs and declarations written this pass.
	pub emitted_files: Vec<String>,
	/// The output directory.
	pub output_dir: String,
	/// Whether any source references `$env`.
	pub uses_env_macro: bool,
	/// Whether any source references `$nameof`, `$keys` or `$file`.
	pub uses_macros: bool,
	/// Whether `rotor.d.ts` was written this pass.
	pub wrote_rotor_types: bool,
	/// The structured diagnostics; set even when the build fails on them.
	pub diagnostics: Vec<DiagnosticInfo>,
	/// Files read and probed during this build when [`ProjectOptions::track_reads`] is set.
	pub read_files: rotor_tsrs::BuildReads,
}

/// A failed build: the partial result Go returns beside its diagnostics and error.
#[derive(Debug)]
pub struct BuildFailure {
	/// The result Go returns with the error (its diagnostics), if any.
	pub result: Option<Box<BuildResult>>,
	/// The failure's diagnostics and error.
	pub failure: Failure,
}

impl From<Failure> for BuildFailure {
	fn from(failure: Failure) -> Self {
		Self { result: None, failure }
	}
}

impl From<Error> for BuildFailure {
	fn from(error: Error) -> Self {
		Self {
			result: None,
			failure: Failure::bare(error),
		}
	}
}

impl std::fmt::Display for BuildFailure {
	fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		self.failure.fmt(formatter)
	}
}

impl std::error::Error for BuildFailure {}

fn io_message(error: &std::io::Error) -> Error {
	Error::message(gostr::io_error_text(error))
}

/// `BuildProjectWithOptions`: the output pipeline of `rotor build`.
///
/// Must run on a large stack ([`rotor_tsrs::with_large_stack`]).
///
/// # Errors
///
/// A [`BuildFailure`] carrying the diagnostics and the error that stopped the build.
pub fn build_project_with_options(project_dir: &str, opts: &ProjectOptions) -> Result<BuildResult, BuildFailure> {
	if !opts.skip_fast_noop
		&& !opts.force_reemit
		&& let Some(hit) = crate::fast_noop::try_fast_noop_project(project_dir, opts)
	{
		return hit;
	}
	let result = build_project(project_dir, opts.clone());
	if let Some(timings) = &opts.timings {
		timings.finish();
	}
	result
}

/// `buildProject`: frees the build's programs when it ends, as Go drops them.
#[expect(unsafe_code, reason = "frees the build's programs once nothing borrows them")]
fn build_project(project_dir: &str, mut opts: ProjectOptions) -> Result<BuildResult, BuildFailure> {
	let tracker = opts.track_reads.then(|| Arc::new(rotor_tsrs::ReadTracker::default()));
	if let Some(tracker) = &tracker {
		opts.read_tracker = Some(Arc::clone(tracker));
	}
	let result = {
		// SAFETY: declared first, so it drops last; nothing this build derives from its programs
		// leaves the build. The result, the failure and the deferred persistence own their data
		// (the manifest is encoded before it is queued), and every thread that checks or emits is
		// scoped to the build.
		let _programs = (!opts.leak_program_on_exit).then(|| unsafe { rotor_tsrs::project::ProgramScope::enter() });
		build_project_in_scope(project_dir, opts)
	};
	let Some(tracker) = tracker else {
		return result;
	};
	let read_files = tracker.take_reads();
	match result {
		Ok(mut built) => {
			built.read_files = read_files;
			Ok(built)
		}
		Err(mut failure) => {
			let result = failure.result.get_or_insert_with(|| Box::new(BuildResult::default()));
			result.read_files = read_files;
			Err(failure)
		}
	}
}

/// [`build_project`] inside its program scope.
#[expect(clippy::too_many_lines, reason = "one function in Go")]
fn build_project_in_scope(project_dir: &str, mut opts: ProjectOptions) -> Result<BuildResult, BuildFailure> {
	opts.cached_package_info = None;
	opts.cached_rojo_config = None;
	opts.cached_rbxts_options = crate::project::CachedConfig::Unloaded;
	opts.cached_rotor_config = crate::project::CachedConfig::Unloaded;
	opts.skip_global_diagnostics = false;
	let mut writer = OutputWriter::new();
	if let Some(timings) = &opts.timings {
		timings.set_effective_write_workers(write_workers());
		let config_path = if opts.ts_config_path.is_empty() {
			gopath::join(&[project_dir, "tsconfig.json"])
		} else {
			opts.ts_config_path.clone()
		};
		timings.default_config_path(&config_path);
	}
	let timings = opts.timings.clone();
	let timings = timings.as_deref();

	if let Some(progress) = &opts.progress {
		progress.set_phase(crate::progress::Phase::Loading);
	}
	let stop_initial_program = start_stage(timings, Stage::InitialProgram);
	let program_result = new_project_program_with_options(project_dir, &opts.ts_config_path, &opts);
	stop_initial_program.stop();
	let (dir, mut program) = program_result?;
	// Loaded before the native Flamework project opens, which reads the same Rojo configuration
	// through it, and before the salt, which fingerprints the resolver. Declaration-only builds
	// never resolve Rojo paths.
	let rojo_cache: Option<Arc<RojoResolverCache>> = if opts.emit_declaration_only {
		None
	} else {
		if let Ok(resolved) = resolve_rojo_config_path(&dir, &opts.rojo_config_path) {
			if let (Some(rojo_path), _) = &resolved
				&& let Some(tracker) = &opts.read_tracker
			{
				tracker.record_read(&gopath::to_slash(rojo_path));
			}
			opts.cached_rojo_config = Some(resolved);
		}
		load_rojo_caches_pre_build(&dir, &opts).map(Arc::new)
	};
	opts.rojo_cache.clone_from(&rojo_cache);
	opts.cached_package_info = project_is_package(&dir).ok();
	if let Some(tracker) = &opts.read_tracker
		&& let Some((pkg_path, _)) = &opts.cached_package_info
		&& !pkg_path.is_empty()
	{
		tracker.record_read(&gopath::to_slash(pkg_path));
	}
	let preloaded_rbxts = opts.preloaded_rbxts_options.as_ref().and_then(|(path, loaded)| {
		let normalized = tspath::normalize_path(&program.options().config_file_path);
		(*path == normalized).then(|| loaded.clone())
	});
	opts.cached_rbxts_options = crate::project::CachedConfig::Loaded(preloaded_rbxts.unwrap_or_else(|| {
		crate::rbxts_options::read_rbxts_options(&program.options().config_file_path)
			.ok()
			.flatten()
			.map(Arc::new)
	}));
	opts.cached_rotor_config =
		crate::project::CachedConfig::Loaded(rotor_config::config::load(&dir).ok().map(Arc::new));
	let native_pipeline = prepare_flamework_pipeline(&dir, program, &opts)?;
	let flamework_inputs = flamework_incremental_inputs(native_pipeline.as_ref())
		.map_err(|error| Error::message(format!("compile: collect native Flamework incremental inputs: {error}")))?;
	let path_translator = create_path_translator(program, !opts.lua_extension);
	let source_files = project_source_files(program);
	if let Some(timings) = timings {
		timings.set_source_counts(source_files.len(), source_files.len());
	}

	let stop_manifest = start_stage(timings, Stage::IncrementalManifest);
	let mut manifest_path = path_translator.build_info_output_path.clone();
	if manifest_path.is_empty() {
		manifest_path = output_manifest_path(&gopath::from_slash(&dir), &program.options().config_file_path);
	}
	let previous_manifest = match read_incremental_manifest(&manifest_path, Some(program)) {
		Ok(previous) => previous,
		Err(error) => {
			stop_manifest.stop();
			return Err(error.into());
		}
	};
	if !opts.emit_declaration_only {
		match prepare_package_layout(&dir, &program.options(), &opts) {
			Ok(layout) => {
				if let Some(tracker) = &opts.read_tracker
					&& let Some(layout) = &layout
				{
					for manifest in &layout.manifests {
						tracker.record_read(&gopath::to_slash(manifest));
					}
					for project_path in layout.files.paths() {
						let slash = gopath::to_slash(&project_path);
						if std::path::Path::new(&project_path).exists() {
							tracker.record_read(&slash);
						} else {
							tracker.record_probed(&slash);
						}
					}
					for resolver in &layout.resolvers {
						for cfg in &resolver.state().walked_configs {
							tracker.record_read(&gopath::to_slash(cfg));
						}
					}
				}
				opts.package_layout = layout;
			}
			Err(error) => {
				stop_manifest.stop();
				return Err(error.into());
			}
		}
	}
	let salt = match incremental_salt_with_flamework(&dir, program, &opts, &manifest_path, flamework_inputs.as_ref()) {
		Ok(salt) => salt,
		Err(error) => {
			stop_manifest.stop();
			return Err(error.into());
		}
	};
	let incremental = program.options().is_incremental() && !path_translator.build_info_output_path.is_empty();
	// On a cold build (`previous_manifest.is_none()`), every source is selected and nothing reads
	// `current_manifest.files` until persistence; defer building it until after diagnostics pass
	// (and overlap it with writing compiled outputs).
	let defer_cold_manifest = incremental && previous_manifest.is_none() && !opts.emit_declaration_only;
	let (mut current_manifest, input_stamps) = if incremental && !defer_cold_manifest {
		let (mut current, stamps) = build_incremental_manifest_with_stamps(
			program,
			&source_files,
			&salt,
			previous_manifest.as_ref(),
			Some(&dir),
			!opts.overlays.is_empty(),
		);
		if let Some(previous) = &previous_manifest
			&& previous.salt == current.salt
		{
			current
				.outputs
				.extend(previous.outputs.iter().map(|(path, hash)| (path.clone(), hash.clone())));
		}
		(current, stamps)
	} else {
		(IncrementalManifest::empty(salt), Vec::new())
	};
	let previous_outputs: BTreeMap<String, String> = match &previous_manifest {
		Some(previous) if previous.salt == current_manifest.salt => previous.outputs.clone(),
		_ => BTreeMap::new(),
	};
	if let Err(error) = writer.use_hashes(
		&gopath::from_slash(&dir),
		&previous_outputs,
		std::mem::take(&mut current_manifest.outputs),
	) {
		stop_manifest.stop();
		return Err(error.into());
	}
	stop_manifest.stop();
	// rotor-rs: validation lstat'd every previous output a moment ago; Go reads their
	// directories again.
	let previous_presence = writer.validated_presence_index();

	if opts.emit_declaration_only {
		return build_declarations_only(
			&dir,
			program,
			&path_translator,
			&source_files,
			&opts,
			&writer,
			previous_manifest.as_ref(),
			current_manifest,
			&manifest_path,
			// Kept as the Luau of an earlier build is: when the record lists it, whatever
			// `luauTypes` says now.
			Some(&helper_module_path(&path_translator)),
		);
	}
	let helper_module = project_helper_module(&dir, program, &path_translator, &opts)?;

	let stop_selection = start_stage(timings, Stage::IncrementalSelection);
	let source_output_paths: Vec<String> = source_files
		.iter()
		.map(|file| output_path_relative_to_dir(&dir, &path_translator.get_output_path(file.file_name())))
		.collect();
	if let Err(error) = reject_duplicate_output_paths(&source_output_paths) {
		stop_selection.stop();
		return Err(error.into());
	}
	let mut selected_files = source_files.clone();
	// The declaration text the selection pass already emitted, so the build does not emit it
	// twice.
	let mut signature_declarations: Option<Vec<DeclarationEmitFile>> = None;
	if incremental {
		current_manifest.outputs = writer.current_outputs();
	}
	if incremental && !opts.force_reemit {
		selected_files = select_incremental_source_files(&source_files, &current_manifest, previous_manifest.as_ref());
		let mut recovered = recovered_input_paths(&dir, &path_translator, &previous_outputs, &previous_presence);
		let previous = previous_manifest
			.as_ref()
			.filter(|previous| previous.salt == current_manifest.salt);
		if previous.is_some() {
			recovered.extend(unrecorded_input_paths(
				&source_files,
				&source_output_paths,
				&previous_outputs,
			));
		}
		let changed = previous.map_or_default(|previous| changed_source_paths(&current_manifest, previous));
		let plugin_globs = if !(changed.is_empty() && recovered.is_empty())
			&& project_uses_legacy_flamework_transformer(Some(&program.command_line()))
		{
			PluginGlobOrigins::load(&dir)
		} else {
			PluginGlobOrigins::default()
		};
		let matched_origins = plugin_globs.matching(&changed);
		opts.plugin_glob_origins = Arc::new(plugin_globs.paths());
		let extra_seeds = &recovered | &matched_origins;
		match previous.and_then(|previous| {
			narrow_selection_by_declaration_signature(
				&dir,
				program,
				&source_files,
				&changed,
				&extra_seeds,
				&current_manifest,
				previous,
				&previous_outputs,
				timings,
			)
		}) {
			Some((narrowed, declarations)) => {
				selected_files = narrowed;
				signature_declarations = Some(declarations);
			}
			None if previous.is_some() => {
				let mut selected_paths: HashSet<String> = selected_files
					.iter()
					.map(|file| normalize_source_file_path(file.file_name()))
					.collect();
				selected_paths.extend(extra_seeds);
				selected_files = source_files
					.iter()
					.copied()
					.filter(|file| selected_paths.contains(&normalize_source_file_path(file.file_name())))
					.collect();
			}
			None => {}
		}
	}
	stop_selection.stop();
	if !selected_files.is_empty()
		&& let Some(on_compile_start) = &opts.on_compile_start
	{
		on_compile_start();
	}

	let root_dirs = get_root_dirs(program)?;
	let copy_files_gate = load_copy_files_gate_pre_build(&CopyFilesGateInputs {
		root_dirs: root_dirs.clone(),
		out_dir: path_translator.out_dir.clone(),
		declaration: program.options().declaration.is_true(),
		path_translator: &path_translator,
		snapshot: copy_files_changed_snapshot(program, &selected_files),
	});
	let stop_cleanup = start_stage(timings, Stage::Cleanup);
	if !copy_files_gate.skip_cleanup {
		// The helper module has no source: it stays while this tsconfig or another one makes it.
		let helper_path = helper_module_path(&path_translator);
		let kept_helper_module = (helper_module.is_some()
			|| other_config_makes(
				&path_translator.out_dir,
				&program.options().config_file_path,
				&helper_path,
				program.use_case_sensitive_file_names(),
			))
		.then_some(helper_path);
		cleanup_outputs(
			&path_translator,
			program.options().source_map.is_true(),
			kept_helper_module.as_deref(),
		);
	}
	stop_cleanup.stop();

	let stop_include_copy = start_stage(timings, Stage::IncludeCopy);
	let include_outputs = maybe_copy_include(&dir, &opts);
	stop_include_copy.stop();
	let include_outputs = include_outputs?;
	// rotor-rs: the Rojo cache trusts its entries for the build (`for_one_build`); Go checks each
	// one when it loads it, after cleanup and the include copy changed the tree.
	if let Some(cache) = &opts.rojo_cache {
		cache.revalidate();
	}

	// Copying the non-compiled files is disk work no compile stage reads, so it runs beside them;
	// every return waits for it. Skip spawning a thread when the gate already proved nothing needs
	// copying.
	if copy_files_gate.skip_copy_files {
		let mut noop = || Ok(());
		build_after_copy(
			&dir,
			native_pipeline.as_ref(),
			&mut program,
			&mut opts,
			&writer,
			&path_translator,
			&root_dirs,
			&source_files,
			&selected_files,
			signature_declarations,
			&mut current_manifest,
			previous_manifest.as_ref(),
			&previous_presence,
			&manifest_path,
			incremental,
			defer_cold_manifest,
			input_stamps,
			rojo_cache.clone(),
			&copy_files_gate,
			&include_outputs,
			helper_module.as_deref(),
			&mut noop,
		)
	} else {
		let copy_manifest = copy_files_gate.persist.as_ref().map(|(_, manifest)| manifest);
		rotor_tsrs::threads::scope_io(|scope| {
			let copy = scope.spawn(|| {
				let stop = start_stage(timings, Stage::NonCompiledCopy);
				let result = copy_manifest.map_or_else(
					|| copy_non_compiled_files(&path_translator, &root_dirs),
					|manifest| copy_non_compiled_from_manifest(&path_translator, manifest),
				);
				stop.stop();
				result
			});
			let mut join_copy = Some(copy);
			let mut join = move || -> Result<(), Error> {
				join_copy.take().map_or(Ok(()), |handle| {
					handle
						.join()
						.unwrap_or_else(|_| Err(Error::message("compile: copying non-compiled files panicked")))
				})
			};
			let result = build_after_copy(
				&dir,
				native_pipeline.as_ref(),
				&mut program,
				&mut opts,
				&writer,
				&path_translator,
				&root_dirs,
				&source_files,
				&selected_files,
				signature_declarations,
				&mut current_manifest,
				previous_manifest.as_ref(),
				&previous_presence,
				&manifest_path,
				incremental,
				defer_cold_manifest,
				input_stamps,
				rojo_cache.clone(),
				&copy_files_gate,
				&include_outputs,
				helper_module.as_deref(),
				&mut join,
			);
			let joined = join();
			match (result, joined) {
				(Err(error), _) => Err(error),
				(Ok(_), Err(error)) => Err(error.into()),
				(Ok(result), Ok(())) => Ok(result),
			}
		})
	}
}

#[expect(
	clippy::too_many_arguments,
	clippy::too_many_lines,
	reason = "the rest of Go's BuildProjectWithOptions"
)]
fn build_after_copy(
	dir: &str,
	native_pipeline: Option<&FlameworkPipeline>,
	program: &mut &'static Program,
	opts: &mut ProjectOptions,
	writer: &OutputWriter,
	path_translator: &PathTranslator,
	root_dirs: &[String],
	source_files: &[P<SourceFile>],
	selected_files: &[P<SourceFile>],
	signature_declarations: Option<Vec<DeclarationEmitFile>>,
	current_manifest: &mut IncrementalManifest,
	previous_manifest: Option<&IncrementalManifest>,
	previous_presence: &crate::outputwriter_manifest::OutputPresenceIndex,
	manifest_path: &str,
	incremental: bool,
	defer_cold_manifest: bool,
	mut input_stamps: Vec<(String, crate::output_stamps::FileStamp, [u8; 32])>,
	rojo_cache: Option<Arc<RojoResolverCache>>,
	copy_files_gate: &crate::copyfilesgate::CopyFilesGateOutputs,
	include_outputs: &[String],
	helper_module: Option<&str>,
	join_copy: &mut dyn FnMut() -> Result<(), Error>,
) -> Result<BuildResult, BuildFailure> {
	let timings_arc = opts.timings.clone();
	let timings = timings_arc.as_deref();
	if let Some(timings) = timings {
		timings.set_source_counts(source_files.len(), selected_files.len());
	}

	// rotor extension: $env and macro usage, by a substring scan of the loaded sources. Files that
	// import rbxts-transform-env use that plugin's `$env` export instead.
	let mut uses_env_macro = false;
	let mut uses_macros = false;
	for file in source_files {
		let text = file.text();
		if !text.as_bytes().contains(&b'$') {
			continue;
		}
		if !uses_env_macro && text.contains("$env") && !text.contains("rbxts-transform-env") {
			uses_env_macro = true;
		}
		if !uses_macros && source_uses_macros(text) {
			uses_macros = true;
		}
		if uses_env_macro && uses_macros {
			break;
		}
	}

	// Declarations describe the source the user wrote, not the source transformers produced.
	let original_program = *program;
	let selected_paths: HashSet<String> = selected_files
		.iter()
		.map(|file| normalize_source_file_path(file.file_name()))
		.collect();
	let mut pipeline_opts = opts.clone();
	if signature_declarations.is_none() {
		pipeline_opts.declaration_prefetch =
			DeclarationPrefetch::new(original_program, Some(&selected_paths), opts.timings.clone());
	}
	let pipeline = run_compile_pipeline_with_options(
		dir,
		program,
		selected_files,
		&opts.overlays,
		native_pipeline,
		&pipeline_opts,
	)?;
	let flamework_project = pipeline.flamework_project;
	let prepared = pipeline.prepared;
	if let Some(timings) = timings {
		timings.record_prepared_transformer_program(&prepared);
	}
	*program = prepared.program;
	let selected_files = prepared.source_files.clone();
	if prepared
		.flamework
		.as_ref()
		.is_some_and(|flamework| flamework.no_semantic_diagnostics)
	{
		opts.skip_semantic_diagnostics = true;
	}
	if let Some(native_pipeline) = native_pipeline {
		if native_pipeline.config.no_semantic_diagnostics {
			opts.skip_semantic_diagnostics = true;
		}
		// rotor-rs: with nothing selected the pipeline transformed nothing, so the inputs and the
		// salt are the ones the build started with; Go collects them again.
		if !selected_files.is_empty() {
			let final_inputs = flamework_incremental_inputs(Some(native_pipeline)).map_err(|error| {
				Error::message(format!("compile: refresh native Flamework incremental inputs: {error}"))
			})?;
			current_manifest.salt =
				incremental_salt_with_flamework(dir, program, opts, manifest_path, final_inputs.as_ref())?;
		}
	}
	if let Some(timings) = timings {
		timings.set_source_counts(source_files.len(), selected_files.len());
	}
	// rotor-rs: the original program is past its last check once a transform replaced it, its
	// declarations are emitted, and any deferred cold manifest does not need its checkers, so its
	// checkers go before the replacing program's fill up.
	let declarations_ready = !original_program.options().get_emit_declarations()
		|| signature_declarations.is_some()
		|| pipeline_opts
			.declaration_prefetch
			.as_ref()
			.is_some_and(|prefetch| prefetch.has_result());
	let manifest_needs_original_checkers =
		defer_cold_manifest && incremental_manifest_needs_checker(original_program, source_files);
	if declarations_ready && !manifest_needs_original_checkers && !std::ptr::eq(*program, original_program) {
		crate::flamework_pipeline::release_transformed_checkers(original_program);
	}

	let stop_project_context = start_stage(timings, Stage::ProjectContext);
	let pctx = new_project_context_with_import_context(dir, program, opts, !selected_files.is_empty());
	stop_project_context.stop();
	let mut pctx = pctx?;
	if let Some(tracker) = &opts.read_tracker {
		for cfg in &pctx.rojo_context.resolver.state().walked_configs {
			tracker.record_read(&gopath::to_slash(cfg));
		}
	}
	pctx.source_traces = prepared.source_traces.clone();
	opts.skip_global_diagnostics = incremental
		&& previous_manifest.is_some_and(|prev| prev.salt == current_manifest.salt)
		&& selected_files.is_empty();
	let compiled_files =
		match crate::project::compile_project_source_files_flat(dir, program, &pctx, &selected_files, opts) {
			Ok(compiled) => compiled,
			Err(failure) => {
				return Err(BuildFailure {
					result: Some(Box::new(BuildResult {
						diagnostics: failure.diagnostics.clone(),
						..BuildResult::default()
					})),
					failure,
				});
			}
		};

	join_copy()?;
	let prefetched = pipeline_opts
		.declaration_prefetch
		.as_ref()
		.and_then(|prefetch| prefetch.take_result());
	let declarations = match prefetched {
		Some(prefetched) => Some(prefetched.map_err(declaration_build_failure)?),
		None => signature_declarations,
	};

	if let Some(progress) = &opts.progress {
		progress.set_phase(crate::progress::Phase::Writing);
	}
	// Declarations, compiled outputs, and deferred cold manifest construction are independent, so
	// they overlap cleanly; a compiled output failure still reports first.
	let emit_declarations_flag = original_program.options().get_emit_declarations();
	let half_workers = (write_workers() / 2).max(1);
	let (write_result, declaration_result, deferred_manifest) = if emit_declarations_flag || defer_cold_manifest {
		rotor_tsrs::threads::scope(|scope| {
			let cold_manifest = defer_cold_manifest.then(|| {
				scope.spawn(|| {
					let stop = start_stage(timings, Stage::IncrementalManifest);
					let built = build_incremental_manifest_with_stamps(
						original_program,
						source_files,
						&current_manifest.salt,
						None,
						Some(dir),
						!opts.overlays.is_empty(),
					);
					stop.stop();
					built
				})
			});
			let (write_result, declaration_result) = if emit_declarations_flag {
				let declarations_written = scope.spawn(|| {
					let stop = start_stage(timings, Stage::DeclarationEmitWrites);
					let files = emit_declarations(
						original_program,
						Some(&selected_paths),
						declarations,
						opts.write_only_changed,
						writer,
						half_workers,
						timings,
					);
					stop.stop();
					files
				});
				let write_result = write_compiled_outputs(
					dir,
					&compiled_files,
					&prepared.source_traces,
					writer,
					Some(half_workers),
					timings,
				);
				let declaration_result = declarations_written
					.join()
					.unwrap_or_else(|_| Err(Error::message("compile: declaration writes panicked")));
				(write_result, declaration_result)
			} else {
				(
					write_compiled_outputs(dir, &compiled_files, &prepared.source_traces, writer, None, timings),
					Ok(Vec::new()),
				)
			};
			let deferred = cold_manifest.map(|handle| {
				handle
					.join()
					.unwrap_or_else(|payload| std::panic::resume_unwind(payload))
			});
			(write_result, declaration_result, deferred)
		})
	} else {
		(
			write_compiled_outputs(dir, &compiled_files, &prepared.source_traces, writer, None, timings),
			Ok(Vec::new()),
			None,
		)
	};
	if let Some((built_manifest, built_stamps)) = deferred_manifest {
		current_manifest.files = built_manifest.files;
		input_stamps = built_stamps;
	}
	let mut emitted_files = write_result?;
	if let Some(path) = helper_module
		&& write_helper_module(writer, path)?
	{
		emitted_files.push(path.to_owned());
	}
	if let Some(timings) = timings {
		timings.set_emitted_entries(emitted_files.len());
	}
	emitted_files.extend(declaration_result.map_err(declaration_build_failure)?);
	if let Some(timings) = timings {
		timings.set_hash_skips(writer.hash_skip_count());
	}

	let stop_persistence = start_stage(timings, Stage::Persistence);
	if let Some(project) = flamework_project {
		if let Some(pending) = &opts.pending_solution_dependency_persists {
			lock(pending).push(Box::new(move || {
				lock(&project)
					.persist()
					.map_err(|error| Error::message(error.to_string()))
			}));
		} else {
			let persisted = lock(&project).persist();
			if let Err(error) = persisted {
				stop_persistence.stop();
				return Err(Error::message(format!("compile: persist native Flamework artifacts: {error}")).into());
			}
		}
	}
	let output_sync = sync_output_record(
		original_program,
		path_translator,
		source_files,
		helper_module,
		Emit::All,
		&[&copy_files_gate.owned_outputs, include_outputs],
	);
	let mut current_outputs = writer.current_outputs();
	output_sync.drop_stale(writer, &mut current_outputs);
	if copy_files_gate.skip_cleanup {
		// No cleanup ran and nothing was selected: the pre-build index is still valid, except for
		// an output with no source that this build wrote.
		current_outputs.retain(|path, _| writer.is_confirmed(path) || previous_presence.has_regular(path));
	} else {
		let unconfirmed = writer.unconfirmed_keys(current_outputs.keys());
		if !unconfirmed.is_empty() {
			let current_presence = writer.new_output_presence_index(unconfirmed);
			current_outputs.retain(|path, _| writer.is_confirmed(path) || current_presence.has_regular(path));
		}
	}
	writer.set_current_outputs(current_outputs.clone());
	// rotor-rs: a build that wrote outputs refreshes, when it persists (after every project of a
	// solution wrote), the Rojo cache entries those writes invalidated, so the next build loads
	// them from disk (`RojoResolverCache::refresh`).
	let refresh_rojo_cache = output_sync.removed
		|| !(selected_files.is_empty() && copy_files_gate.skip_cleanup && copy_files_gate.skip_copy_files);
	if refresh_rojo_cache && let Some(cache) = &opts.compile_cache {
		cache.note_project_wrote();
	}
	current_manifest.outputs = current_outputs;
	// rotor extension: keep the rotor.d.ts editor companion fresh for macro users.
	let mut wrote_rotor_types = false;
	if uses_env_macro || uses_macros {
		match write_rotor_types(&gopath::from_slash(dir)) {
			Ok(wrote) => wrote_rotor_types = wrote,
			Err(error) => {
				stop_persistence.stop();
				return Err(Error::message(format!(
					"compile: writing {ROTOR_TYPES_FILE_NAME}: {}",
					gostr::io_error_text(&error)
				))
				.into());
			}
		}
	}

	let manifest = current_manifest.clone();
	let manifest_changed = !same_incremental_manifest(previous_manifest, Some(&manifest));
	let gate = crate::copyfilesgate::CopyFilesGateOutputs {
		persist: copy_files_gate.persist.clone(),
		..crate::copyfilesgate::CopyFilesGateOutputs::default()
	};
	let fast_noop_eligible = incremental
		&& output_sync.settled
		&& opts.overlays.is_empty()
		&& !opts.emit_declaration_only
		&& opts.census.is_none()
		&& native_pipeline.is_none()
		&& opts.pending_solution_persists.is_none()
		&& !source_files.is_empty()
		&& !project_uses_transformer_plugins(Some(&original_program.command_line()))
		&& original_program.get_resolved_project_references().is_empty();

	let (manifest_stamp, copy_cache_stamp, owned_outputs, output_stamps) =
		if let Some(pending) = &opts.pending_solution_persists {
			writer.persist_stamps();
			if !input_stamps.is_empty() {
				crate::input_stamps::InputStampCache::save(dir, &input_stamps);
			}
			let manifest_path_owned = manifest_path.to_owned();
			// Encoded now: a deferred write must not keep the program, which the build frees.
			// The graph describes original inputs: a transformer can replace their imports.
			let manifest_data = manifest_changed.then(|| encode_incremental_manifest(&manifest, original_program));
			let persist: crate::project::PendingPersist = Box::new(move || {
				if let Some(cache) = &rojo_cache {
					if refresh_rojo_cache {
						cache.refresh();
					}
					cache.persist();
				}
				gate.persist()?;
				if let Some(data) = &manifest_data {
					write_incremental_manifest_data(&manifest_path_owned, data)?;
				}
				Ok(())
			});
			lock(pending).push(persist);
			(
				None,
				None,
				collect_owned_output_paths(
					dir,
					&current_manifest.outputs,
					&[&copy_files_gate.owned_outputs, include_outputs],
				),
				FxHashMap::default(),
			)
		} else {
			type ManifestStampResult = Result<Option<(Option<crate::output_stamps::FileStamp>, [u8; 32])>, Error>;
			let has_rojo_or_gate = rojo_cache.is_some() || gate.persist.is_some();
			let input_stamps_ref = &input_stamps;
			let rojo_cache_ref = &rojo_cache;
			let gate_ref = &gate;
			let persist_stamps = || {
				writer.persist_stamps();
				if !input_stamps_ref.is_empty() {
					crate::input_stamps::InputStampCache::save(dir, input_stamps_ref);
				}
			};
			let persist_rojo_and_gate = || {
				if let Some(cache) = rojo_cache_ref {
					if refresh_rojo_cache {
						cache.refresh();
					}
					cache.persist();
				}
				if fast_noop_eligible {
					gate_ref.persist_with_stamp()
				} else {
					gate_ref.persist().map(|()| None)
				}
			};
			let persist_manifest = || -> ManifestStampResult {
				if !manifest_changed {
					return Ok(None);
				}
				let data = encode_incremental_manifest(&manifest, original_program);
				if incremental || fast_noop_eligible {
					let written = write_incremental_manifest_data_with_stamp(manifest_path, &data)?;
					if incremental
						&& !manifest.files.is_empty()
						&& let (Some(stamp), digest) = written
					{
						write_manifest_mirror(
							original_program.get_current_directory(),
							manifest_path,
							original_program.options().preserve_symlinks.is_true(),
							stamp,
							digest,
							&manifest,
						);
					}
					Ok(Some(written))
				} else {
					write_incremental_manifest_data(manifest_path, &data)?;
					Ok(None)
				}
			};
			let parallel_persist = rotor_tsrs::threads::worker_pool_threads() > 1
				&& !opts.single_threaded.unwrap_or(false)
				&& (has_rojo_or_gate || manifest_changed || fast_noop_eligible);
			let (stamps_ok, gate_result, manifest_result, owned_outputs, output_stamps) = if parallel_persist {
				rotor_tsrs::threads::scope_io(|scope| {
					let stamps_handle = scope.spawn(persist_stamps);
					let gate_handle = has_rojo_or_gate.then(|| scope.spawn(persist_rojo_and_gate));
					let manifest_result = persist_manifest();
					let owned_outputs = collect_owned_output_paths(
						dir,
						&current_manifest.outputs,
						&[&copy_files_gate.owned_outputs, include_outputs],
					);
					let output_stamps = if fast_noop_eligible {
						writer.known_output_stamps()
					} else {
						FxHashMap::default()
					};
					let stamps_ok = stamps_handle.join().is_ok();
					let gate_result = gate_handle.map_or(Ok(None), |handle| {
						handle
							.join()
							.unwrap_or_else(|_| Err(Error::message("compile: persist copy-files gate panicked")))
					});
					(stamps_ok, gate_result, manifest_result, owned_outputs, output_stamps)
				})
			} else {
				persist_stamps();
				let gate_result = if has_rojo_or_gate {
					persist_rojo_and_gate()
				} else {
					Ok(None)
				};
				let manifest_result = persist_manifest();
				let owned_outputs = collect_owned_output_paths(
					dir,
					&current_manifest.outputs,
					&[&copy_files_gate.owned_outputs, include_outputs],
				);
				let output_stamps = if fast_noop_eligible {
					writer.known_output_stamps()
				} else {
					FxHashMap::default()
				};
				(true, gate_result, manifest_result, owned_outputs, output_stamps)
			};
			if !stamps_ok {
				stop_persistence.stop();
				return Err(Error::message("compile: persist output stamps panicked").into());
			}
			let copy_cache_stamp = match gate_result {
				Ok(stamp) => stamp,
				Err(error) => {
					stop_persistence.stop();
					return Err(error.into());
				}
			};
			let manifest_stamp = match manifest_result {
				Ok(Some((Some(stamp), digest))) => Some((stamp, digest)),
				Ok(_) => None,
				Err(error) => {
					stop_persistence.stop();
					return Err(error.into());
				}
			};
			(manifest_stamp, copy_cache_stamp, owned_outputs, output_stamps)
		};
	let outputs: BTreeMap<String, Vec<u8>> = compiled_files
		.into_iter()
		.map(|entry| (entry.rel_out, entry.text))
		.collect();
	let build_result = BuildResult {
		owned_outputs,
		outputs,
		emitted_files,
		output_dir: path_translator.out_dir.clone(),
		uses_env_macro,
		uses_macros,
		wrote_rotor_types,
		diagnostics: Vec::new(),
		read_files: rotor_tsrs::BuildReads::default(),
	};
	if fast_noop_eligible {
		let package_json_path = opts.cached_package_info.as_ref().map(|(path, _)| path.as_str());
		let rojo_config_path = opts.cached_rojo_config.as_ref().and_then(|(path, _)| path.as_deref());
		let mut rojo_warnings = opts
			.cached_rojo_config
			.as_ref()
			.map_or_else(Vec::new, |(_, warnings)| warnings.clone());
		rojo_warnings.extend(pctx.rojo_context.resolver.warnings().iter().cloned());
		let rojo_state = pctx.rojo_context.resolver.state();
		crate::fast_noop::write_fast_noop_snapshot(&crate::fast_noop::FastNoopCapture {
			dir,
			program: original_program,
			opts,
			manifest: &manifest,
			manifest_path,
			path_translator,
			root_dirs,
			package_json_path,
			rojo_config_path,
			rojo_warnings: &rojo_warnings,
			rojo_walked_configs: &rojo_state.walked_configs,
			rojo_walked_directories: &rojo_state.walked_directories,
			rojo_partitions: pctx.rojo_context.resolver.partitions(),
			copy_files_gate,
			include_outputs,
			source_files,
			result: &build_result,
			input_stamps: &input_stamps,
			output_stamps: &output_stamps,
			manifest_stamp,
			copy_cache_stamp,
		});
	} else if opts.overlays.is_empty() && !opts.emit_declaration_only && opts.census.is_none() {
		crate::fast_noop::remove_fast_noop_snapshot(dir, &opts.ts_config_path);
	}
	stop_persistence.stop();
	if let Some(timings) = timings {
		timings.set_emitted_entries(build_result.emitted_files.len());
	}

	Ok(build_result)
}

/// The compiled output and source map writes, fanned out across the write workers.
type PlannedOutputEntry<'a> = (
	&'a str,
	String,
	&'a [u8],
	Option<&'a str>,
	Option<Arc<crate::source_trace::SourceTraceMap>>,
);
type PlannedOutputJobs<'a> = (Vec<String>, Vec<PlannedOutputEntry<'a>>);

fn prepare_compiled_output_jobs<'a>(
	dir: &str,
	compiled_files: &'a [crate::project::CompiledFileOutput],
	source_traces: &crate::source_trace::DiagnosticTraces,
	timings: Option<&crate::timings::BuildTimings>,
) -> PlannedOutputJobs<'a> {
	let native_dir = gopath::from_slash(dir);
	let mut write_paths = Vec::with_capacity(compiled_files.len() * 2);
	let mut planned: Vec<PlannedOutputEntry<'a>> = Vec::with_capacity(compiled_files.len());
	for entry in compiled_files {
		let abs_out = gopath::join(&[&native_dir, &gopath::from_slash(&entry.rel_out)]);
		let raw_source_map = entry.source_map.as_deref();
		let trace = if raw_source_map.is_some() {
			if let Some(timings) = timings {
				timings.add_scheduled_source_map_write();
			}
			source_traces.get(entry.source_file.file_name()).cloned()
		} else {
			None
		};
		write_paths.push(abs_out.clone());
		if raw_source_map.is_some() {
			write_paths.push(format!("{abs_out}.map"));
		}
		planned.push((
			entry.rel_out.as_str(),
			abs_out,
			entry.text.as_slice(),
			raw_source_map,
			trace,
		));
	}
	(write_paths, planned)
}

#[expect(clippy::too_many_lines, reason = "the write half of Go's BuildProjectWithOptions")]
fn write_compiled_outputs(
	dir: &str,
	compiled_files: &[crate::project::CompiledFileOutput],
	source_traces: &crate::source_trace::DiagnosticTraces,
	writer: &OutputWriter,
	write_concurrency: Option<usize>,
	timings: Option<&crate::timings::BuildTimings>,
) -> Result<Vec<String>, Error> {
	let stop = start_stage(timings, Stage::CompiledOutputWrites);
	let result = (|| {
		let (write_paths, planned) = prepare_compiled_output_jobs(dir, compiled_files, source_traces, timings);
		let fresh_dirs = writer.prepare_returning_fresh(&write_paths)?;
		// Group writes by parent directory so workers do not contend on the same directory
		// inode lock (APFS); for single-directory projects, fall back to per-file fan-out.
		let mut by_dir: FxHashMap<String, (bool, Vec<usize>)> = FxHashMap::default();
		for (index, (_, abs_out, _, _, _)) in planned.iter().enumerate() {
			let parent = gopath::dir(abs_out);
			by_dir
				.entry(parent)
				.or_insert_with_key(|parent_dir| (fresh_dirs.contains(&writer.dir_key(parent_dir)), Vec::new()))
				.1
				.push(index);
		}
		let write_concurrency =
			write_concurrency.unwrap_or_else(|| write_workers_for_dirs(by_dir.len(), planned.len()));
		let write_one = |index: usize,
		                 parent_fresh: bool|
		 -> Result<(usize, bool, Vec<WriteOutcome>, Vec<String>), Error> {
			let (rel_out, abs_out, text, raw_source_map, trace) = &planned[index];
			assert_local_output_path(rel_out)?;
			let mut outcomes = Vec::with_capacity(1 + usize::from(raw_source_map.is_some()));
			let mut recorded_paths = Vec::with_capacity(1 + usize::from(raw_source_map.is_some()));
			let main_outcome = writer.write_prepared_keyed_with_fresh(abs_out, rel_out, text, parent_fresh)?;
			let main_wrote = main_outcome.wrote;
			if main_wrote && timings.is_some() {
				recorded_paths.push(abs_out.clone());
			}
			outcomes.push(main_outcome);
			if let Some(raw_map) = raw_source_map {
				let rewritten = rewrite_source_map(raw_map, trace.as_deref(), abs_out).map_err(Error::Message)?;
				let map_path = format!("{abs_out}.map");
				let map_key = format!("{rel_out}.map");
				let map_outcome =
					writer.write_prepared_keyed_with_fresh(&map_path, &map_key, rewritten.as_bytes(), parent_fresh)?;
				if map_outcome.wrote && timings.is_some() {
					recorded_paths.push(map_path);
				}
				outcomes.push(map_outcome);
			}
			Ok((index, main_wrote, outcomes, recorded_paths))
		};
		let mut wrote = vec![false; planned.len()];
		let mut all_outcomes = Vec::with_capacity(write_paths.len());
		let mut recorded_paths = Vec::new();
		if cfg!(windows) {
			let items: Vec<(usize, bool)> = planned
				.iter()
				.enumerate()
				.map(|(index, (_, abs_out, _, _, _))| {
					let parent = gopath::dir(abs_out);
					let parent_fresh = by_dir.get(&parent).is_some_and(|(fresh, _)| *fresh);
					(index, parent_fresh)
				})
				.collect();
			let chunks = parallel_fold_with_cutoff(
				write_concurrency,
				WRITE_SYNC_CUTOFF,
				&items,
				|acc: &mut Vec<(usize, bool, Vec<WriteOutcome>, Vec<String>)>, &(index, parent_fresh)| {
					acc.push(write_one(index, parent_fresh)?);
					Ok(())
				},
			)?;
			for chunk in chunks {
				for (index, main_wrote, outcomes, paths) in chunk {
					wrote[index] = main_wrote;
					all_outcomes.extend(outcomes);
					recorded_paths.extend(paths);
				}
			}
		} else if by_dir.len() >= 2 {
			let groups = balance_dir_write_groups(by_dir.into_values().collect(), write_concurrency);
			let chunks = parallel_fold_with_cutoff(
				write_concurrency,
				1,
				&groups,
				|acc: &mut Vec<(usize, bool, Vec<WriteOutcome>, Vec<String>)>, (parent_fresh, group)| {
					for &index in group {
						acc.push(write_one(index, *parent_fresh)?);
					}
					Ok(())
				},
			)?;
			for chunk in chunks {
				for (index, main_wrote, outcomes, paths) in chunk {
					wrote[index] = main_wrote;
					all_outcomes.extend(outcomes);
					recorded_paths.extend(paths);
				}
			}
		} else {
			let single_parent_fresh = by_dir.values().next().is_some_and(|(fresh, _)| *fresh);
			let indices: Vec<usize> = (0..planned.len()).collect();
			let chunks = parallel_fold_with_cutoff(
				write_concurrency.min(4),
				WRITE_SYNC_CUTOFF,
				&indices,
				|acc: &mut Vec<(usize, bool, Vec<WriteOutcome>, Vec<String>)>, &index| {
					acc.push(write_one(index, single_parent_fresh)?);
					Ok(())
				},
			)?;
			for chunk in chunks {
				for (index, main_wrote, outcomes, paths) in chunk {
					wrote[index] = main_wrote;
					all_outcomes.extend(outcomes);
					recorded_paths.extend(paths);
				}
			}
		}
		writer.apply_write_outcomes(all_outcomes);
		if let Some(timings) = timings {
			for path in recorded_paths {
				timings.record_output_write(&path, true);
			}
		}
		Ok(planned
			.into_iter()
			.zip(wrote)
			.filter(|(_, wrote)| *wrote)
			.map(|((_, abs_out, _, _, _), _)| abs_out)
			.collect())
	})();
	stop.stop();
	result
}

/// The `emitDeclarationOnly` route of `BuildProjectWithOptions`.
#[expect(clippy::too_many_arguments, reason = "the build's state, passed by reference")]
fn build_declarations_only(
	dir: &str,
	program: &'static Program,
	path_translator: &PathTranslator,
	source_files: &[P<SourceFile>],
	opts: &ProjectOptions,
	writer: &OutputWriter,
	previous_manifest: Option<&IncrementalManifest>,
	mut current_manifest: IncrementalManifest,
	manifest_path: &str,
	helper_module: Option<&str>,
) -> Result<BuildResult, BuildFailure> {
	let timings = opts.timings();
	if !program.options().get_emit_declarations() {
		let message = "Option 'emitDeclarationOnly' cannot be specified without specifying option 'declaration' or option 'composite'.";
		return Err(Failure::strings(
			vec![message.to_owned()],
			Error::message("compile: TypeScript diagnostics"),
		)
		.into());
	}
	// Declarations come from the original program. Configured transformer modules are validated
	// without running their factories: transformed text cannot affect declarations.
	if project_uses_transformer_plugins(Some(&program.command_line())) {
		crate::sidecar::validate_transformer_host(
			opts.context.as_ref(),
			crate::sidecar::transformer_host_for(opts),
			dir,
			program,
		)?;
	}
	let stop = start_stage(timings, Stage::DeclarationEmitWrites);
	let emitted = emit_declarations(
		program,
		None,
		None,
		opts.write_only_changed,
		writer,
		write_workers(),
		timings,
	);
	stop.stop();
	let emitted = emitted.map_err(declaration_build_failure)?;
	if let Some(timings) = timings {
		timings.set_hash_skips(writer.hash_skip_count());
	}
	let stop_persistence = start_stage(timings, Stage::Persistence);
	let output_sync = sync_output_record(
		program,
		path_translator,
		source_files,
		helper_module,
		Emit::DeclarationsOnly,
		&[],
	);
	let mut outputs = writer.current_outputs();
	output_sync.drop_stale(writer, &mut outputs);
	let presence = writer.new_output_presence_index(outputs.keys());
	prune_missing_outputs(&presence, &mut outputs);
	writer.set_current_outputs(outputs.clone());
	writer.persist_stamps();
	current_manifest.outputs = outputs;
	if !same_incremental_manifest(previous_manifest, Some(&current_manifest))
		&& let Err(error) = write_incremental_manifest(manifest_path, &current_manifest, program)
	{
		stop_persistence.stop();
		return Err(error.into());
	}
	stop_persistence.stop();
	if let Some(timings) = timings {
		timings.set_emitted_entries(emitted.len());
	}
	Ok(BuildResult {
		owned_outputs: collect_owned_output_paths(dir, &current_manifest.outputs, &[]),
		emitted_files: emitted,
		..BuildResult::default()
	})
}

/// `loadRojoCachesPreBuild`
fn load_rojo_caches_pre_build(dir: &str, opts: &ProjectOptions) -> Option<RojoResolverCache> {
	let (Some(rojo_config_path), _) = resolve_rojo_config_path_cached(dir, opts).ok()? else {
		return None;
	};
	let cache = RojoResolverCache::with_deferred_persist(
		&gopath::join(&[&gopath::from_slash(dir), ".rotor", "cache", "rojo"]),
		// Go keys this cache by tsgo's `core.Version()`; rotor-rs keys it by its own compiler
		// version, so Go-written and Rust-written caches never pass for each other.
		&crate::copyfilesgate::compiler_version(),
		opts.defer_rojo_cache_persist,
	)
	.for_one_build();
	let _ = cache.load(&rojo_config_path);
	Some(cache)
}

/// `declarationEmitFile`: one file the declaration emit produced (`.d.ts` or `.d.ts.map`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeclarationEmitFile {
	/// The output path.
	pub file_name: String,
	/// The text, with rotor's rewrites applied.
	pub text: String,
}

/// `declarationBuildFailure`: a declaration diagnostics error keeps its diagnostics on the result.
fn declaration_build_failure(error: Error) -> BuildFailure {
	if let Error::DeclarationEmitDiagnostics(diagnostics) = &error {
		let diagnostics = diagnostics.clone();
		return BuildFailure {
			result: Some(Box::new(BuildResult {
				diagnostics: diagnostics.clone(),
				..BuildResult::default()
			})),
			failure: Failure { diagnostics, error },
		};
	}
	error.into()
}

/// `emitDeclarationTexts`: the declaration seam. One entry per emitted artifact with rotor's
/// rewrites applied, files in the order given. `program` must be the original program.
pub(crate) fn emit_declaration_texts(
	program: &'static Program,
	files: &[P<SourceFile>],
) -> Result<Vec<DeclarationEmitFile>, Error> {
	emit_declaration_texts_until(program, files, None)
}

/// `errDeclarationEmitAbandoned`
pub(crate) const DECLARATION_EMIT_ABANDONED: &str = "compile: declaration emit abandoned";

fn abandoned(abandon: Option<&AtomicBool>) -> bool {
	abandon.is_some_and(|abandon| abandon.load(Ordering::Relaxed))
}

/// `emitDeclarationTextsUntil`: setting `abandon` stops it between chunks.
///
/// Batches `program.emit` so `tsrs`'s internal checker-group / print pipeline runs once across all
/// target files instead of spawning a nested Rayon scope per file.
pub(crate) fn emit_declaration_texts_until(
	program: &'static Program,
	files: &[P<SourceFile>],
	abandon: Option<&AtomicBool>,
) -> Result<Vec<DeclarationEmitFile>, Error> {
	if !program.options().get_emit_declarations() || files.is_empty() {
		return Ok(Vec::new());
	}
	let rewriter = DeclarationPathRewriter::new(program);
	let order = declaration_emit_order(program, files);
	let ordered: Vec<P<SourceFile>> = order.iter().map(|&index| files[index]).collect();
	let mut index_by_source: FxHashMap<P<SourceFile>, usize> =
		FxHashMap::with_capacity_and_hasher(files.len(), rustc_hash::FxBuildHasher);
	for (index, &file) in files.iter().enumerate() {
		index_by_source.insert(file, index);
	}
	let per_file_outputs: Vec<Mutex<Vec<DeclarationEmitFile>>> =
		(0..files.len()).map(|_| Mutex::new(Vec::new())).collect();
	let chunk_size = if abandon.is_some() { 128 } else { ordered.len().max(1) };
	let context = Context::default();
	let mut diagnostics: Vec<DiagnosticInfo> = Vec::new();
	for chunk in ordered.chunks(chunk_size) {
		if abandoned(abandon) {
			break;
		}
		let write_file = |file_name: &str, text: &str, data: &mut rotor_tsrs::compiler::WriteFileData| {
			let Some(source_file) = data.source_file else {
				return Err("compile: declaration write callback missing source file".to_owned());
			};
			let Some(&file_index) = index_by_source.get(&source_file) else {
				return Err("compile: declaration write callback received unexpected source file".to_owned());
			};
			lock(&per_file_outputs[file_index]).push(DeclarationEmitFile {
				file_name: file_name.to_owned(),
				text: text.to_owned(),
			});
			Ok(())
		};
		let result = program.emit(
			&context,
			&rotor_tsrs::compiler::EmitOptions {
				target_source_files: Some(chunk.to_vec()),
				emit_only: EmitOnly::EmitOnlyDts,
				force_emit: false,
				write_file: Some(&write_file),
			},
		);
		// `None` only for a canceled context, which this background context never is.
		if let Some(result) = result
			&& !result.diagnostics.is_empty()
		{
			diagnostics.extend(ts_diagnostic_infos(
				&result.diagnostics,
				&crate::source_trace::DiagnosticTraces::default(),
			));
		}
	}
	if abandoned(abandon) {
		return Err(Error::message(DECLARATION_EMIT_ABANDONED));
	}
	if !diagnostics.is_empty() {
		return Err(Error::DeclarationEmitDiagnostics(diagnostics));
	}
	let mut per_file: Vec<Vec<DeclarationEmitFile>> = per_file_outputs
		.into_iter()
		.map(|slot| slot.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner))
		.collect();
	if files.len() >= 32 && !program.single_threaded() && rotor_tsrs::threads::worker_pool_threads() > 1 {
		let rewriter = rewriter.as_ref();
		rotor_tsrs::threads::install_worker_pool(|| {
			per_file
				.par_iter_mut()
				.enumerate()
				.for_each(|(index, emitted)| rewrite_declaration_emit(rewriter, files[index], emitted));
		});
	} else {
		for (index, emitted) in per_file.iter_mut().enumerate() {
			rewrite_declaration_emit(rewriter.as_ref(), files[index], emitted);
		}
	}
	Ok(per_file.into_iter().flatten().collect())
}

/// `declarationEmitOrder`: indices of `files` sorted stably by their position in the program.
fn declaration_emit_order(program: &Program, files: &[P<SourceFile>]) -> Vec<usize> {
	let position: HashMap<P<SourceFile>, usize> = program
		.source_files()
		.iter()
		.enumerate()
		.map(|(index, &file)| (file, index))
		.collect();
	let mut order: Vec<usize> = (0..files.len()).collect();
	order.sort_by_key(|&index| position.get(&files[index]).copied().unwrap_or(0));
	order
}

/// `rewriteDeclarationEmit`: the `@rbxts/types` reference rescope and the `paths` specifier
/// rewrite, with the matching `.d.ts.map` column fixup.
fn rewrite_declaration_emit(
	rewriter: Option<&DeclarationPathRewriter>,
	source_file: P<SourceFile>,
	emitted: &mut [DeclarationEmitFile],
) {
	for entry in emitted.iter_mut() {
		if entry.file_name.ends_with(".d.ts.map") {
			entry.text = crate::declmap::restore_empty_source_root(&entry.text);
		}
	}
	for index in 0..emitted.len() {
		if !emitted[index].file_name.ends_with(tspath::EXTENSION_DTS) {
			continue;
		}
		let mut edits = type_reference_edits(&emitted[index].text);
		if let Some(rewriter) = rewriter {
			edits.extend(rewriter.specifier_edits(source_file, &emitted[index].file_name, &emitted[index].text));
		}
		let edits = non_overlapping_text_edits(edits);
		if edits.is_empty() {
			continue;
		}
		let rewritten = apply_text_edits(&emitted[index].text, &edits);
		let original = std::mem::replace(&mut emitted[index].text, rewritten);
		let map_name = format!("{}.map", emitted[index].file_name);
		for entry in emitted.iter_mut() {
			if entry.file_name == map_name {
				entry.text = shift_declaration_map_columns(&entry.text, &original, &edits);
			}
		}
	}
}

/// `emitsDeclarationOutput`
pub(crate) fn emits_declaration_output(source_file: P<SourceFile>) -> bool {
	!source_file.is_declaration_file() && is_compilable_file_extension(source_file.file_name())
}

/// `declarationEmitSourceFiles`: the compilable sources, narrowed to `selected_paths`.
pub(crate) fn declaration_emit_source_files(
	program: &Program,
	selected_paths: Option<&HashSet<String>>,
) -> Vec<P<SourceFile>> {
	program
		.source_files()
		.iter()
		.copied()
		.filter(|&file| emits_declaration_output(file))
		.filter(|file| selected_paths.is_none_or(|paths| paths.contains(&normalize_source_file_path(file.file_name()))))
		.collect()
}

/// `emitDeclarations`: produces and writes the build's declarations. `pre_emitted` is text the
/// signature selection or a prefetch already produced for exactly `selected_paths`.
pub(crate) fn emit_declarations(
	program: &'static Program,
	selected_paths: Option<&HashSet<String>>,
	pre_emitted: Option<Vec<DeclarationEmitFile>>,
	write_only_changed: bool,
	writer: &OutputWriter,
	write_concurrency: usize,
	timings: Option<&crate::timings::BuildTimings>,
) -> Result<Vec<String>, Error> {
	// Checked before the stage timer so a project without declarations reports no stage.
	if !program.options().get_emit_declarations() {
		return Ok(Vec::new());
	}
	let emitted = if let Some(emitted) = pre_emitted {
		emitted
	} else {
		let files = declaration_emit_source_files(program, selected_paths);
		if files.is_empty() {
			return Ok(Vec::new());
		}
		let stop = start_stage(timings, Stage::DeclarationEmit);
		let emitted = logservice::benchmark_if_verbose("declaration emit", || emit_declaration_texts(program, &files));
		stop.stop();
		emitted?
	};
	write_declaration_files(&emitted, write_only_changed, writer, write_concurrency, timings)
}

/// `writeDeclarationFiles`: the write half of the declaration emit. tsrs's write callback data
/// lives only for the emit, so a skipped write is not flagged on it (Go's `SkippedDtsWrite`,
/// which nothing reads after the emit).
#[expect(clippy::too_many_lines, reason = "platform-aware write dispatch")]
fn write_declaration_files(
	emitted: &[DeclarationEmitFile],
	_write_only_changed: bool,
	writer: &OutputWriter,
	write_concurrency: usize,
	timings: Option<&crate::timings::BuildTimings>,
) -> Result<Vec<String>, Error> {
	if emitted.is_empty() {
		return Ok(Vec::new());
	}
	let paths: Vec<String> = emitted
		.iter()
		.map(|file| gopath::from_slash(&file.file_name).into_owned())
		.collect();
	reject_duplicate_output_paths(&paths)?;
	if let Some(timings) = timings {
		timings.add_scheduled_declaration_writes(emitted.len());
	}
	let keys: Vec<String> = paths.iter().map(|path| writer.output_key(path)).collect();
	let fresh_dirs = writer.prepare_returning_fresh(&paths)?;
	let mut by_dir: FxHashMap<String, (bool, Vec<usize>)> = FxHashMap::default();
	for (index, path) in paths.iter().enumerate() {
		let parent = gopath::dir(path);
		by_dir
			.entry(parent)
			.or_insert_with_key(|parent_dir| (fresh_dirs.contains(&writer.dir_key(parent_dir)), Vec::new()))
			.1
			.push(index);
	}
	let write_one = |index: usize, parent_fresh: bool| -> Result<(usize, bool, WriteOutcome), Error> {
		let path = &paths[index];
		let key = &keys[index];
		let outcome =
			writer.write_prepared_keyed_with_fresh(path, key, emitted[index].text.as_bytes(), parent_fresh)?;
		let wrote = outcome.wrote;
		Ok((index, wrote, outcome))
	};
	let mut wrote = vec![false; emitted.len()];
	let mut all_outcomes = Vec::with_capacity(emitted.len());
	if cfg!(windows) {
		let items: Vec<(usize, bool)> = paths
			.iter()
			.enumerate()
			.map(|(index, path)| {
				let parent = gopath::dir(path);
				let parent_fresh = by_dir.get(&parent).is_some_and(|(fresh, _)| *fresh);
				(index, parent_fresh)
			})
			.collect();
		let chunks = parallel_fold_with_cutoff(
			write_concurrency,
			WRITE_SYNC_CUTOFF,
			&items,
			|acc: &mut Vec<(usize, bool, WriteOutcome)>, &(index, parent_fresh)| {
				acc.push(write_one(index, parent_fresh)?);
				Ok(())
			},
		)?;
		for chunk in chunks {
			for (index, file_wrote, outcome) in chunk {
				wrote[index] = file_wrote;
				all_outcomes.push(outcome);
			}
		}
	} else if by_dir.len() >= 2 {
		let groups = balance_dir_write_groups(by_dir.into_values().collect(), write_concurrency);
		let chunks = parallel_fold_with_cutoff(
			write_concurrency,
			1,
			&groups,
			|acc: &mut Vec<(usize, bool, WriteOutcome)>, (parent_fresh, group)| {
				for &index in group {
					acc.push(write_one(index, *parent_fresh)?);
				}
				Ok(())
			},
		)?;
		for chunk in chunks {
			for (index, file_wrote, outcome) in chunk {
				wrote[index] = file_wrote;
				all_outcomes.push(outcome);
			}
		}
	} else {
		let single_parent_fresh = by_dir.values().next().is_some_and(|(fresh, _)| *fresh);
		let indices: Vec<usize> = (0..emitted.len()).collect();
		let chunks = parallel_fold_with_cutoff(
			write_concurrency.min(4),
			WRITE_SYNC_CUTOFF,
			&indices,
			|acc: &mut Vec<(usize, bool, WriteOutcome)>, &index| {
				acc.push(write_one(index, single_parent_fresh)?);
				Ok(())
			},
		)?;
		for chunk in chunks {
			for (index, file_wrote, outcome) in chunk {
				wrote[index] = file_wrote;
				all_outcomes.push(outcome);
			}
		}
	}
	writer.apply_write_outcomes(all_outcomes);
	if let Some(timings) = timings {
		for (path, &file_wrote) in paths.iter().zip(&wrote) {
			timings.record_output_write(path, file_wrote);
		}
	}
	Ok(paths
		.into_iter()
		.zip(wrote)
		.filter(|(_, file_wrote)| *file_wrote)
		.map(|(path, _)| path)
		.collect())
}

/// `typeReferenceEdits`: rescopes the bare `types` triple-slash reference to `@rbxts/types`.
pub(crate) fn type_reference_edits(text: &str) -> Vec<TextEdit> {
	const BARE: &str = "types=\"types\"";
	const SCOPED: &str = "types=\"@rbxts/types\"";
	text.match_indices(BARE)
		.map(|(index, _)| TextEdit {
			start: index,
			end: index + BARE.len(),
			text: SCOPED.to_owned(),
		})
		.collect()
}

/// `assertLocalOutputPath`: rejects absolute or escaping project-relative output paths.
pub(crate) fn assert_local_output_path(rel_out: &str) -> Result<(), Error> {
	if !gopath::is_local(&gopath::from_slash(rel_out)) {
		return Err(Error::message(format!(
			"compile: refusing to write output outside the project directory: {}",
			gostr::quote(rel_out)
		)));
	}
	Ok(())
}

/// `outputPathRelativeToDir`
pub(crate) fn output_path_relative_to_dir(dir: &str, path: &str) -> String {
	let native = gopath::from_slash(path);
	let relative = gopath::rel(&gopath::from_slash(dir), &native).unwrap_or_else(|_| native.into_owned());
	gopath::to_slash(&relative).into_owned()
}

/// `rejectDuplicateOutputPaths`: two inputs that would write the same output.
pub(crate) fn reject_duplicate_output_paths(paths: &[String]) -> Result<(), Error> {
	let case_sensitive = rotor_tsrs::vfs::osvfs::fs().use_case_sensitive_file_names();
	let mut seen: FxHashMap<String, &String> =
		FxHashMap::with_capacity_and_hasher(paths.len(), rustc_hash::FxBuildHasher);
	let mut cwd: Option<String> = None;
	for path in paths {
		let native = gopath::from_slash(path);
		let mut key = if gopath::is_abs(&native) {
			gopath::clean(&native)
		} else {
			let base = if let Some(base) = &cwd {
				base.as_str()
			} else {
				let resolved = gopath::abs(".").map_err(|error| {
					Error::message(format!(
						"compile: resolving output path {}: {error}",
						gostr::quote(path)
					))
				})?;
				cwd.insert(resolved).as_str()
			};
			gopath::join(&[base, &native])
		};
		if !case_sensitive {
			key = key.to_lowercase();
		}
		if let Some(previous) = seen.get(&key) {
			return Err(Error::message(format!(
				"compile: duplicate output path detected: {previous} and {path}"
			)));
		}
		seen.insert(key, path);
	}
	Ok(())
}

/// `maybeCopyInclude` (`copyInclude.ts`): writes the runtime library unless disabled or a
/// package.
pub(crate) fn maybe_copy_include(dir: &str, opts: &ProjectOptions) -> Result<Vec<String>, Error> {
	use rotor_transformer::ProjectType;
	if !opts.emit_include_files || opts.project_type == Some(ProjectType::Package) {
		return Ok(Vec::new());
	}
	let (_, is_package) = project_is_package_cached(dir, opts)?;
	if opts.project_type.is_none() && is_package {
		return Ok(Vec::new());
	}
	let include_path = resolve_include_path(dir, &opts.include_path)?;
	logservice::benchmark_if_verbose("copy include files", || rotor_config::includefiles::copy(&include_path))
		.map_err(|error| io_message(&error))?;
	Ok(rotor_config::includefiles::names()
		.into_iter()
		.map(|name| gopath::join(&[&include_path, name]))
		.collect())
}

/// `collectOwnedOutputPaths`: the manifest outputs and the given absolute outputs, project
/// relative, sorted and unique.
pub(crate) fn collect_owned_output_paths(
	project_dir: &str,
	manifest_outputs: &BTreeMap<String, String>,
	absolute_outputs: &[&[String]],
) -> Vec<String> {
	let mut owned: BTreeSet<String> = manifest_outputs
		.keys()
		.map(|path| gopath::to_slash(&gopath::clean(&gopath::from_slash(path))).into_owned())
		.collect();
	for outputs in absolute_outputs {
		for path in *outputs {
			let native = gopath::from_slash(path);
			let relative =
				gopath::rel(&gopath::from_slash(project_dir), &native).unwrap_or_else(|_| native.into_owned());
			owned.insert(gopath::to_slash(&relative).into_owned());
		}
	}
	owned.into_iter().collect()
}

/// `cleanupOutputs`: removes the orphaned outputs under `outDir`, except for `kept`.
pub(crate) fn cleanup_outputs(path_translator: &PathTranslator, source_maps_enabled: bool, kept: Option<&str>) {
	cleanup_dir_recursively(path_translator, &path_translator.out_dir, source_maps_enabled, kept);
}

/// `cleanupDirRecursively`
fn cleanup_dir_recursively(path_translator: &PathTranslator, dir: &str, source_maps_enabled: bool, kept: Option<&str>) {
	let Ok(mut entries) = fs::read_dir(dir).map(|entries| entries.filter_map(Result::ok).collect::<Vec<_>>()) else {
		return;
	};
	entries.sort_by_key(fs::DirEntry::file_name);
	for entry in entries {
		let name = entry.file_name().to_string_lossy().into_owned();
		let item_path = gopath::join(&[dir, &name]);
		if entry.file_type().is_ok_and(|file_type| file_type.is_dir()) {
			if name == ".git" {
				continue;
			}
			cleanup_dir_recursively(path_translator, &item_path, source_maps_enabled, kept);
		}
		if kept == Some(item_path.as_str()) {
			continue;
		}
		try_remove_output(path_translator, &item_path, source_maps_enabled);
	}
}

/// `tryRemoveOutput`
pub(crate) fn try_remove_output(path_translator: &PathTranslator, out_path: &str, source_maps_enabled: bool) {
	if !is_output_file_orphaned_with_source_maps(path_translator, out_path, source_maps_enabled) {
		return;
	}
	let removed = match fs::symlink_metadata(out_path) {
		Ok(metadata) if metadata.is_dir() => fs::remove_dir_all(out_path),
		Ok(_) => fs::remove_file(out_path),
		Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
		Err(error) => Err(error),
	};
	if removed.is_ok() {
		logservice::write_line_if_verbose(&[&format!("remove {out_path}")]);
	}
}

/// `isOutputFileOrphaned`
#[must_use]
pub fn is_output_file_orphaned(path_translator: &PathTranslator, out_path: &str) -> bool {
	is_output_file_orphaned_with_source_maps(path_translator, out_path, false)
}

fn any_input_exists(path_translator: &PathTranslator, out_path: &str) -> bool {
	path_translator
		.get_input_paths(out_path)
		.iter()
		.any(|input_path| fs::metadata(input_path).is_ok())
}

/// `isOutputFileOrphanedWithSourceMaps`: an output whose inputs are gone.
pub(crate) fn is_output_file_orphaned_with_source_maps(
	path_translator: &PathTranslator,
	out_path: &str,
	source_maps_enabled: bool,
) -> bool {
	if is_protected_output_filename(&gopath::base(out_path)) {
		return false;
	}
	if let Some(output) = out_path.strip_suffix(".luau.map") {
		if !source_maps_enabled {
			return true;
		}
		return !any_input_exists(path_translator, &format!("{output}.luau"));
	}
	if out_path.ends_with(".d.ts") && !path_translator.declaration {
		return true;
	}
	if any_input_exists(path_translator, out_path) {
		return false;
	}
	if let Some(output) = out_path.strip_suffix(".map")
		&& any_input_exists(path_translator, output)
	{
		return false;
	}
	path_translator.build_info_output_path != out_path
}

/// Balances directory-grouped write batches across `workers` on Unix/macOS using LPT ordering and
/// splitting oversized directories when the group count doesn't divide evenly across workers,
/// avoiding 2x straggler tails while keeping same-directory writes mostly together for APFS.
fn balance_dir_write_groups(mut groups: Vec<(bool, Vec<usize>)>, workers: usize) -> Vec<(bool, Vec<usize>)> {
	if workers <= 1 || groups.len() <= 1 {
		return groups;
	}
	let total: usize = groups.iter().map(|(_, items)| items.len()).sum();
	let max_chunk = (total / (workers * 2)).clamp(16, 32);
	let needs_split = groups.len() < workers * 2 || !groups.len().is_multiple_of(workers);
	if needs_split && groups.iter().any(|(_, items)| items.len() > max_chunk) {
		let mut balanced = Vec::with_capacity(groups.len() * 2);
		for (fresh, items) in groups {
			if items.len() > max_chunk {
				for chunk in items.chunks(max_chunk) {
					balanced.push((fresh, chunk.to_vec()));
				}
			} else {
				balanced.push((fresh, items));
			}
		}
		groups = balanced;
	}
	groups.sort_by_key(|group| std::cmp::Reverse(group.1.len()));
	groups
}

/// Copies non-compiled files and ensures output directories exist using the manifest already
/// walked by `load_copy_files_gate_pre_build`, avoiding a duplicate directory walk of `root_dirs`.
fn copy_non_compiled_from_manifest(
	path_translator: &PathTranslator,
	manifest: &crate::copyfilesgate::CopyFilesManifest,
) -> Result<(), Error> {
	for dir in &manifest.dirs {
		if !path_contains(&dir.path, &path_translator.out_dir) {
			let out_dir = path_translator.get_output_path(&dir.path);
			fsutil::mkdir_all(&out_dir, 0o755).map_err(|error| io_message(&error))?;
		}
	}
	for entry in &manifest.files {
		let data =
			fs::read(&entry.src).map_err(|error| Error::message(gostr::path_error("open", &entry.src, &error)))?;
		fsutil::mkdir_all(gopath::dir(&entry.dest), 0o755).map_err(|error| io_message(&error))?;
		fsutil::write_file_if_changed(&entry.dest, &data, 0o644).map_err(|error| io_message(&error))?;
	}
	Ok(())
}

/// `copyNonCompiledFiles`: copies the root dirs' non-compiled files into `outDir`.
pub(crate) fn copy_non_compiled_files(path_translator: &PathTranslator, root_dirs: &[String]) -> Result<(), Error> {
	for root_dir in root_dirs {
		let root_dir = gopath::from_slash(root_dir);
		if fs::metadata(root_dir.as_ref()).is_err() {
			continue;
		}
		copy_item(path_translator, &root_dir)?;
	}
	Ok(())
}

/// `copyItem`
pub(crate) fn copy_item(path_translator: &PathTranslator, item_path: &str) -> Result<(), Error> {
	let info = fs::metadata(item_path).map_err(|error| Error::message(gostr::path_error("stat", item_path, &error)))?;
	if info.is_dir() {
		return copy_dir(path_translator, item_path);
	}
	copy_file(path_translator, item_path)
}

fn copy_dir(path_translator: &PathTranslator, item_path: &str) -> Result<(), Error> {
	let mut entries: Vec<(String, std::io::Result<fs::FileType>)> = fs::read_dir(item_path)
		.map_err(|error| Error::message(gostr::path_error("open", item_path, &error)))?
		.filter_map(Result::ok)
		.map(|entry| (entry.file_name().to_string_lossy().into_owned(), entry.file_type()))
		.collect();
	entries.sort_by(|left, right| left.0.cmp(&right.0));
	let out_dir_inside = path_contains(item_path, &path_translator.out_dir);
	if !out_dir_inside {
		let out_dir = path_translator.get_output_path(item_path);
		fsutil::mkdir_all(&out_dir, 0o755).map_err(|error| io_message(&error))?;
	}
	let clean_out = out_dir_inside.then(|| gopath::clean(&path_translator.out_dir));
	for (name, file_type) in entries {
		if out_dir_inside && name == "node_modules" {
			continue;
		}
		let child_path = gopath::join(&[item_path, &name]);
		if let Some(clean_out) = &clean_out
			&& gopath::clean(&child_path) == *clean_out
		{
			continue;
		}
		match file_type {
			Ok(ft) if ft.is_dir() => copy_dir(path_translator, &child_path)?,
			Ok(ft) if ft.is_file() => copy_file(path_translator, &child_path)?,
			_ => copy_item(path_translator, &child_path)?,
		}
	}
	Ok(())
}

/// Whether the build copies the file at `item_path` into `outDir`: not a source, and a declaration
/// file only when the project emits declarations.
pub(crate) fn copies_file(path_translator: &PathTranslator, item_path: &str) -> bool {
	if item_path.ends_with(".d.ts") {
		path_translator.declaration
	} else {
		!is_compilable_file_extension(item_path)
	}
}

fn copy_file(path_translator: &PathTranslator, item_path: &str) -> Result<(), Error> {
	if !copies_file(path_translator, item_path) {
		return Ok(());
	}

	let dest = path_translator.get_output_path(item_path);
	let data = fs::read(item_path).map_err(|error| Error::message(gostr::path_error("open", item_path, &error)))?;
	fsutil::mkdir_all(gopath::dir(&dest), 0o755).map_err(|error| io_message(&error))?;
	fsutil::write_file_if_changed(&dest, &data, 0o644).map_err(|error| io_message(&error))?;
	Ok(())
}

/// `pathContains`
fn path_contains(parent: &str, child: &str) -> bool {
	let Ok(rel) = gopath::rel(&gopath::clean(parent), &gopath::clean(child)) else {
		return false;
	};
	rel == "." || (rel != ".." && !rel.starts_with(&format!("..{}", gopath::NATIVE.separator())))
}

/// Whether `path` has a compilable `.ts`/`.tsx` extension (and is not `.d.ts`).
#[expect(
	clippy::case_sensitive_file_extension_comparisons,
	reason = "Go's isCompilableFile matches the extensions case-sensitively"
)]
pub(crate) fn is_compilable_file_extension(path: &str) -> bool {
	!path.ends_with(".d.ts") && (path.ends_with(".ts") || path.ends_with(".tsx"))
}

/// Go's diagnostics-as-strings view of a failed build.
#[must_use]
pub fn build_failure_messages(failure: &BuildFailure) -> Vec<String> {
	diagnostic_info_messages(&failure.failure.diagnostics)
}
