//! `<outDir>/rbxts.outputs.tsbuildinfo`: the outputs that belong to each tsconfig that builds into
//! `outDir`, so a build can remove what its own tsconfig made before and no longer makes.
//!
//! `{"version":1,"projects":{"<tsconfig>":["<output>", …]}}`, every path relative to `outDir`.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::io;
use std::path::Path;

use rotor_rojo::{PathTranslator, canonical_file_name};
use rotor_support::{gopath, logservice};
use rotor_tsrs::P;
use rotor_tsrs::ast::SourceFile;
use rotor_tsrs::compiler::Program;
use rotor_tsrs::tsoptions::outputpaths;

use crate::compile::Error;
use crate::gojson::{self, Value};
use crate::incremental_manifest::write_incremental_manifest_data;
use crate::outputwriter::OutputWriter;

/// The record's file name in `outDir`. Rojo syncs `.json` files, and does not sync this extension.
pub(crate) const OUTPUT_RECORD_FILENAME: &str = "rbxts.outputs.tsbuildinfo";
const OUTPUT_RECORD_VERSION: &str = "1";

type Projects = BTreeMap<String, BTreeSet<String>>;

/// What a build emits.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Emit {
	All,
	DeclarationsOnly,
}

/// What [`sync_output_record`] did.
pub(crate) struct OutputSync {
	/// The absolute paths this tsconfig no longer makes.
	stale: Vec<String>,
	/// Whether a file was removed.
	pub(crate) removed: bool,
	/// Whether the record is complete: no removal has to be tried again, and the record is on disk.
	pub(crate) settled: bool,
}

impl OutputSync {
	/// Drops the stale paths from the `outputs` of `writer`.
	pub(crate) fn drop_stale(&self, writer: &OutputWriter, outputs: &mut BTreeMap<String, String>) {
		for path in &self.stale {
			outputs.remove(&writer.output_key(path));
		}
	}
}

/// The paths the program's sources compile to, and the helper module that the build writes with
/// them, absolute.
struct ProgramOutputs {
	luau: Vec<String>,
	declarations: Vec<String>,
}

fn program_outputs(
	program: &Program,
	path_translator: &PathTranslator,
	source_files: &[P<SourceFile>],
	helper_module: Option<&str>,
) -> ProgramOutputs {
	let options = program.options();
	let mut outputs = ProgramOutputs {
		luau: helper_module.into_iter().map(str::to_owned).collect(),
		declarations: Vec::new(),
	};
	for file in source_files {
		let luau = path_translator.get_output_path(file.file_name());
		if options.source_map.is_true() {
			outputs.luau.push(format!("{luau}.map"));
		}
		outputs.luau.push(luau);
		if options.get_emit_declarations() {
			let declaration = outputpaths::get_output_declaration_file_name_worker(file.file_name(), &options, program);
			if options.declaration_map.is_true() {
				outputs.declarations.push(format!("{declaration}.map"));
			}
			outputs.declarations.push(declaration);
		}
	}
	outputs
}

fn read_projects(path: &str) -> Projects {
	fs::read(path)
		.ok()
		.and_then(|data| parse_projects(&data))
		.unwrap_or_default()
}

fn parse_projects(data: &[u8]) -> Option<Projects> {
	let value = gojson::parse(data).ok()?;
	if *value.get("version")? != Value::Number(OUTPUT_RECORD_VERSION.to_owned()) {
		return None;
	}
	value
		.get("projects")?
		.as_object()?
		.iter()
		.map(|(config, outputs)| {
			let outputs = outputs
				.as_array()?
				.iter()
				.map(|output| output.as_str().map(str::to_owned))
				.collect::<Option<_>>()?;
			Some((config.clone(), outputs))
		})
		.collect()
}

fn write_projects(path: &str, projects: &Projects) -> Result<(), Error> {
	let mut entries = gojson::Object::new();
	for (config, outputs) in projects {
		entries = entries.raw(
			config,
			&gojson::array(outputs.iter().map(|output| gojson::string(output))),
		);
	}
	let data = gojson::Object::new()
		.raw("version", OUTPUT_RECORD_VERSION)
		.raw("projects", &entries.finish())
		.finish();
	write_incremental_manifest_data(path, &data)
}

/// The files the program reads: its sources, and the Luau module beside each declaration file.
fn program_inputs(program: &Program, path_translator: &PathTranslator) -> Vec<String> {
	let mut inputs = Vec::new();
	for file in program.source_files() {
		let name = file.file_name();
		if let Some(stem) = name.strip_suffix(".d.ts") {
			let module = path_translator.get_output_path(&format!("{stem}.ts"));
			inputs.push(gopath::join(&[&gopath::dir(name), &gopath::base(&module)]));
		}
		inputs.push(name.to_owned());
	}
	inputs
}

/// The outputs, absolute and canonical, that the record in `dir` lists for existing tsconfigs other
/// than `config`.
fn outputs_of_other_configs(dir: &str, config: &str, case_sensitive: bool) -> HashSet<String> {
	let canonical = |path: &str| canonical_file_name(&gopath::join(&[dir, path]), case_sensitive);
	read_projects(&gopath::join(&[dir, OUTPUT_RECORD_FILENAME]))
		.iter()
		.filter(|(other, _)| {
			canonical(other) != canonical_file_name(config, case_sensitive)
				&& Path::new(&gopath::join(&[dir, other])).is_file()
		})
		.flat_map(|(_, outputs)| outputs.iter().map(|path| canonical(path)))
		.collect()
}

/// Whether the record of `out_dir` lists `output` for an existing tsconfig other than `config`.
pub(crate) fn other_config_makes(out_dir: &str, config: &str, output: &str, case_sensitive: bool) -> bool {
	outputs_of_other_configs(&gopath::clean(out_dir), config, case_sensitive)
		.contains(&canonical_file_name(output, case_sensitive))
}

/// Whether the record of `out_dir` lists `output` for a tsconfig.
pub(crate) fn any_config_makes(out_dir: &str, output: &str, case_sensitive: bool) -> bool {
	let dir = gopath::clean(out_dir);
	read_projects(&gopath::join(&[&dir, OUTPUT_RECORD_FILENAME]))
		.values()
		.flatten()
		.any(|path| {
			canonical_file_name(&gopath::join(&[&dir, path]), case_sensitive)
				== canonical_file_name(output, case_sensitive)
		})
}

/// Removes `path` and the directories that this leaves empty. False when there is nothing to
/// remove: no such file, a directory, or a path that is outside `out_dir`.
fn remove_output(out_dir: &str, path: &str) -> io::Result<bool> {
	let absent = |error: io::Error| {
		if error.kind() == io::ErrorKind::PermissionDenied {
			Err(error)
		} else {
			Ok(false)
		}
	};
	let path = Path::new(path);
	let Some(parent) = path.parent() else {
		return Ok(false);
	};
	let (root, mut parent) = match (fs::canonicalize(out_dir), fs::canonicalize(parent)) {
		(Ok(root), Ok(parent)) => (root, parent),
		(Err(error), _) | (_, Err(error)) => return absent(error),
	};
	if !parent.starts_with(&root) {
		return Ok(false);
	}
	match fs::symlink_metadata(path) {
		Ok(metadata) if metadata.is_dir() => return Ok(false),
		Ok(_) => {}
		Err(error) => return absent(error),
	}
	fs::remove_file(path)?;
	while parent != root && fs::remove_dir(&parent).is_ok() && parent.pop() {}
	Ok(true)
}

/// Removes the outputs that this tsconfig's entry lists, that the program no longer makes or
/// reads, and that no other existing tsconfig's entry lists, in the record of `outDir` or of another
/// directory above the output. Then records what the program makes now in `outDir`.
///
/// `helper_module` is the `luauTypes` helper module that the build of this tsconfig writes, which
/// has no source. `copied` holds the files this build copied, which stay.
pub(crate) fn sync_output_record(
	program: &Program,
	path_translator: &PathTranslator,
	source_files: &[P<SourceFile>],
	helper_module: Option<&str>,
	emit: Emit,
	copied: &[&[String]],
) -> OutputSync {
	let mut sync = OutputSync {
		stale: Vec::new(),
		removed: false,
		settled: true,
	};
	let out_dir = gopath::clean(&path_translator.out_dir);
	let relative = |path: &str| {
		gopath::rel(&out_dir, &gopath::from_slash(path))
			.ok()
			.map(|relative| gopath::to_slash(&relative).into_owned())
	};
	let inside = |path: &String| relative(path).filter(|relative| gopath::is_local(relative));
	let absolute = |path: &str| gopath::join(&[&out_dir, &gopath::from_slash(path)]);
	let case_sensitive = program.use_case_sensitive_file_names();
	let canonical = |path: &str| canonical_file_name(path, case_sensitive);
	let Some(config) = relative(&program.options().config_file_path) else {
		return sync;
	};

	let record_path = gopath::join(&[&out_dir, OUTPUT_RECORD_FILENAME]);
	let mut projects = read_projects(&record_path);
	let config = projects
		.keys()
		.find(|recorded| canonical(recorded) == canonical(&config))
		.cloned()
		.unwrap_or(config);
	let previous = projects.get(&config).cloned();
	let outputs = program_outputs(program, path_translator, source_files, helper_module);
	let mut current: BTreeSet<String> = outputs.declarations.iter().filter_map(inside).collect();
	let luau = outputs.luau.iter().filter_map(inside);
	match emit {
		Emit::All => current.extend(luau),
		// This build made no Luau, so only the Luau that an earlier build made is this tsconfig's.
		Emit::DeclarationsOnly => {
			current.extend(luau.filter(|path| previous.as_ref().is_some_and(|previous| previous.contains(path))));
		}
	}

	let made: HashSet<String> = current.iter().map(|path| canonical(path)).collect();
	let stale: Vec<&String> = previous
		.iter()
		.flatten()
		.filter(|path| !made.contains(&canonical(path)))
		.collect();
	if !stale.is_empty() {
		let kept: HashSet<String> = program_inputs(program, path_translator)
			.iter()
			.chain(copied.iter().copied().flatten())
			.map(|path| canonical(path))
			.collect();
		let config_path = absolute(&config);
		let mut others: HashMap<String, HashSet<String>> = HashMap::new();
		let mut other_config_makes = |output: &str| {
			let file = canonical(output);
			Path::new(output).ancestors().skip(1).any(|dir| {
				let dir = dir.to_string_lossy();
				others
					.entry(dir.to_string())
					.or_insert_with(|| outputs_of_other_configs(&dir, &config_path, case_sensitive))
					.contains(&file)
			})
		};
		for path in stale {
			let output = absolute(path);
			if !kept.contains(&canonical(&output)) && !other_config_makes(&output) {
				match remove_output(&out_dir, &output) {
					Ok(false) => {}
					Ok(true) => {
						sync.removed = true;
						logservice::write_line_if_verbose(&[&format!("remove {output}")]);
					}
					Err(error) => {
						sync.settled = false;
						current.insert(path.clone());
						logservice::write_line_if_verbose(&[&format!("cannot remove {output}: {error}")]);
					}
				}
			}
			sync.stale.push(output);
		}
	}

	if previous.unwrap_or_default() != current {
		projects.insert(config, current);
		if let Err(error) = write_projects(&record_path, &projects) {
			sync.settled = false;
			logservice::write_line_if_verbose(&[&format!("cannot write {record_path}: {error}")]);
		}
	}
	sync
}
