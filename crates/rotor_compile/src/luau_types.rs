//! `luau_types.go`: the effective experimental `luauTypes` opt-in, and the helper module that a
//! package build with it writes into `outDir`.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use rotor_rojo::{PathTranslator, canonical_file_name};
use rotor_support::gopath;
use rotor_transformer::{LUAU_TYPES_HELPER_MODULE, ProjectType, luau_types_helper_module_source};
use rotor_tsrs::compiler::Program;

use crate::compile::Error;
use crate::output::copies_file;
use crate::output_record::any_config_makes;
use crate::outputwriter::OutputWriter;
use crate::project::{CachedConfig, ProjectOptions, project_is_package_cached, project_source_files};
#[cfg(test)]
use crate::rbxts_options::RbxtsOptions;
use crate::rbxts_options::read_rbxts_options;

/// `effectiveLuauTypes`: `--luauTypes` (the argv layer), then tsconfig `rbxts.luauTypes`, then
/// rotor.toml's `luauTypes`, then `fallback`. A surface that does not declare the key is skipped,
/// and unreadable configuration counts as undeclared.
#[cfg(test)]
pub(crate) fn effective_luau_types(
	dir: &str,
	ts_config_path: &str,
	argv: Option<&RbxtsOptions>,
	fallback: bool,
) -> bool {
	if let Some(value) = argv.and_then(|argv| argv.luau_types) {
		return value;
	}
	if let Ok(Some(declared)) = read_rbxts_options(ts_config_path)
		&& let Some(value) = declared.luau_types
	{
		return value;
	}
	if let Ok(config) = rotor_config::config::load(dir)
		&& let Some(value) = config.luau_types
	{
		return value;
	}
	fallback
}

/// [`effective_luau_types`], reusing per-build cached `tsconfig` and `rotor.toml` reads on `opts`
/// when available.
pub(crate) fn effective_luau_types_cached(dir: &str, ts_config_path: &str, opts: &ProjectOptions) -> bool {
	if let Some(value) = opts.solution_argv.as_ref().and_then(|argv| argv.luau_types) {
		return value;
	}
	match &opts.cached_rbxts_options {
		CachedConfig::Loaded(cached) => {
			if let Some(value) = cached.as_ref().and_then(|declared| declared.luau_types) {
				return value;
			}
		}
		CachedConfig::Unloaded => {
			if let Ok(Some(declared)) = read_rbxts_options(ts_config_path)
				&& let Some(value) = declared.luau_types
			{
				return value;
			}
		}
	}
	match &opts.cached_rotor_config {
		CachedConfig::Loaded(cached) => {
			if let Some(value) = cached.as_ref().and_then(|config| config.luau_types) {
				return value;
			}
		}
		CachedConfig::Unloaded => {
			if let Ok(config) = rotor_config::config::load(dir)
				&& let Some(value) = config.luau_types
			{
				return value;
			}
		}
	}
	opts.luau_types
}

fn helper_module_file_name(path_translator: &PathTranslator) -> String {
	let extension = if path_translator.use_luau_extension {
		"luau"
	} else {
		"lua"
	};
	format!("{LUAU_TYPES_HELPER_MODULE}.{extension}")
}

/// The absolute path of the `luauTypes` helper module in `outDir`.
pub(crate) fn helper_module_path(path_translator: &PathTranslator) -> String {
	gopath::join(&[&path_translator.out_dir, &helper_module_file_name(path_translator)])
}

/// Whether a build writes the helper module: only a package with `luauTypes` on reads it.
pub(crate) fn makes_helper_module(project_type: ProjectType, luau_types: bool) -> bool {
	luau_types && project_type == ProjectType::Package
}

/// [`helper_module_path`] when a build of this project writes the module. The project type is
/// the one `new_project_context` infers.
pub(crate) fn project_helper_module(
	dir: &str,
	program: &Program,
	path_translator: &PathTranslator,
	opts: &ProjectOptions,
) -> Option<String> {
	let is_package = match opts.project_type {
		Some(project_type) => project_type == ProjectType::Package,
		None => project_is_package_cached(dir, opts).ok()?.1,
	};
	(is_package && effective_luau_types_cached(dir, &program.options().config_file_path, opts))
		.then(|| helper_module_path(path_translator))
}

/// The text of the helper module.
pub(crate) fn helper_module_source() -> Result<Vec<u8>, Error> {
	luau_types_helper_module_source()
		.map(String::into_bytes)
		.map_err(|error| {
			Error::message(format!(
				"compile: render the luauTypes helper module: {}",
				error.message()
			))
		})
}

/// Writes the helper module to `path`, unless it already holds the text. True when it wrote.
pub(crate) fn write_helper_module(writer: &OutputWriter, path: &str) -> Result<bool, Error> {
	let source = helper_module_source()?;
	writer.prepare_returning_fresh(&[path.to_owned()])?;
	let outcome = writer.write_prepared_keyed_with_fresh(path, &writer.output_key(path), &source, false)?;
	let wrote = outcome.wrote;
	writer.apply_write_outcomes([outcome]);
	Ok(wrote)
}

/// How many folders `output` is below the entry in the root of `outDir` that takes the name of the
/// helper module: the folder `__luauTypes`, or a file `__luauTypes.<anything>`. `None` for an
/// output that does not take the name.
fn depth_below_helper_module_name(
	path_translator: &PathTranslator,
	output: &str,
	case_sensitive: bool,
) -> Option<usize> {
	let relative = gopath::rel(&path_translator.out_dir, output).ok()?;
	let relative = gopath::to_slash(&relative);
	let mut components = relative.split('/');
	let entry = canonical_file_name(components.next()?, case_sensitive);
	let depth = components.count();
	let rest = entry.strip_prefix(&canonical_file_name(LUAU_TYPES_HELPER_MODULE, case_sensitive))?;
	(rest.is_empty() || (depth == 0 && rest.starts_with('.'))).then_some(depth)
}

/// The `luauTypesHelperModuleCollision` message of each input, compiled or copied, whose output
/// takes the name of the helper module in the root of `outDir`: a file there named
/// `__luauTypes.<anything>`, or the folder `__luauTypes`. A folder is one input.
pub(crate) fn check_helper_module_collisions(
	program: &Program,
	path_translator: &PathTranslator,
	root_dirs: &[String],
) -> Vec<String> {
	let case_sensitive = program.use_case_sensitive_file_names();
	let depth = |input: &str| {
		depth_below_helper_module_name(path_translator, &path_translator.get_output_path(input), case_sensitive)
	};
	let mut inputs = BTreeSet::new();
	for file in project_source_files(program) {
		let mut input = gopath::from_slash(file.file_name()).into_owned();
		if let Some(depth) = depth(&input) {
			for _ in 0..depth {
				input = gopath::dir(&input);
			}
			inputs.insert(input);
		}
	}

	// In a build in place, the module that an earlier build wrote is among the inputs.
	let module = helper_module_path(path_translator);
	let is_own_module = |input: &str| {
		canonical_file_name(input, case_sensitive) == canonical_file_name(&module, case_sensitive)
			&& any_config_makes(&path_translator.out_dir, &module, case_sensitive)
	};
	for root_dir in root_dirs {
		let root_dir = gopath::from_slash(root_dir).into_owned();
		let entries = fs::read_dir(&root_dir)
			.into_iter()
			.flatten()
			.filter_map(Result::ok)
			.map(|entry| gopath::join(&[&root_dir, &entry.file_name().to_string_lossy()]));
		for input in std::iter::once(root_dir.clone()).chain(entries) {
			let copied = Path::new(&input).is_dir() || copies_file(path_translator, &input);
			if copied && depth(&input).is_some() && !is_own_module(&input) {
				inputs.insert(input);
			}
		}
	}

	let file_name = helper_module_file_name(path_translator);
	inputs
		.iter()
		.map(|input| rotor_transformer::diagnostics::luau_types_helper_module_collision(&file_name, input).message)
		.collect()
}
