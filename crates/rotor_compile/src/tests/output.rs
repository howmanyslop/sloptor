//! `output_test.go`

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use rotor_rojo::PathTranslator;

use super::packageexports::symlink_dir;
use super::{Temp, copy_dir, large_stack, set_compiler_options, testdata, write_project};
use crate::declpaths::apply_text_edits;
use crate::output::{
	build_project_with_options, is_output_file_orphaned, reject_duplicate_output_paths, type_reference_edits,
};
use crate::output_record::OUTPUT_RECORD_FILENAME;
use crate::rotortypes::ROTOR_TYPES_FILE_NAME;
use crate::timings::BuildTimings;
use crate::{BuildFailure, BuildResult, ProjectOptions};

pub fn try_build(dir: &str, opts: &ProjectOptions) -> Result<BuildResult, BuildFailure> {
	large_stack(|| build_project_with_options(dir, opts))
}

/// Builds after waiting out the racily-clean margin (10 ms on Linux, 20 ms on Windows), so the
/// fast-noop snapshot the build writes is not stamped inside the same window as the inputs the
/// test just wrote or touched, and can be hit straight away.
pub fn try_build_settled(dir: &str, opts: &ProjectOptions) -> Result<BuildResult, BuildFailure> {
	std::thread::sleep(Duration::from_millis(50));
	try_build(dir, opts)
}

pub fn build(dir: &str, opts: &ProjectOptions) -> BuildResult {
	match try_build(dir, opts) {
		Ok(result) => result,
		Err(failure) => panic!(
			"BuildProjectWithOptions: {} (diags: {:?})",
			failure.failure,
			failure.failure.messages()
		),
	}
}

/// Rewrites the config's `"outDir": "out"` to `"outDir": "out"` plus `extra`.
pub fn patch_out_dir(temp: &Temp, extra: &str) {
	let config = fs::read_to_string(temp.join("tsconfig.json")).expect("the config reads");
	let patched = config.replacen(r#""outDir": "out""#, &format!(r#""outDir": "out"{extra}"#), 1);
	assert_ne!(patched, config, "the config has no outDir to patch");
	temp.write("tsconfig.json", patched);
}

/// `enableIncrementalBuilds`
pub fn enable_incremental_builds(temp: &Temp) {
	patch_out_dir(
		temp,
		",\n\t\t\"incremental\": true,\n\t\t\"tsBuildInfoFile\": \"out/cache.tsbuildinfo\"",
	);
}

pub fn set_mtime(path: &Path, time: SystemTime) {
	let file = fs::File::options().write(true).open(path).expect("the file opens");
	file.set_times(fs::FileTimes::new().set_accessed(time).set_modified(time))
		.expect("the times set");
}

fn base_name(path: &str) -> &str {
	Path::new(path).file_name().and_then(|name| name.to_str()).unwrap_or("")
}

#[test]
fn build_project_output_pipeline() {
	let temp = write_project("@scope/output-fixture", "");
	enable_incremental_builds(&temp);
	temp.write("src/data.json", "{\"ok\":true}\n");
	temp.write("src/script.luau", "print(\"copied\")\n");
	temp.write("src/types.d.ts", "declare const TAG: string;\n");
	fs::create_dir_all(temp.join("out/.git")).expect("out/.git");
	for (path, text) in [
		("out/stale.luau", "-- stale\n"),
		("out/nested/old.json", "{}\n"),
		("out/.git/keep", "keep\n"),
		("out/cache.rbxtsc.tsbuildinfo", "{}\n"),
	] {
		temp.write(path, text);
	}

	let result = build(&temp.dir(), &ProjectOptions::default());
	assert!(result.diagnostics.is_empty(), "diagnostics: {:?}", result.diagnostics);

	for rel in ["out/main.luau", "out/data.json", "out/script.luau"] {
		assert!(temp.join(rel).exists(), "{rel} missing after build");
	}
	assert!(
		!temp.join("out/types.d.ts").exists(),
		"out/types.d.ts exists, want not-exist"
	);
	assert!(
		!temp.join("out/stale.luau").exists(),
		"stale output exists, want removed"
	);
	assert!(
		!temp.join("out/nested/old.json").exists(),
		"nested orphan exists, want removed"
	);
	assert!(temp.join("out/.git/keep").exists(), ".git sentinel missing");
	assert!(temp.join("out/cache.rbxtsc.tsbuildinfo").exists(), "build info missing");
	assert!(
		result.emitted_files.len() == 1 && base_name(&result.emitted_files[0]) == "main.luau",
		"EmittedFiles = {:?}, want only compiled main.luau",
		result.emitted_files
	);
}

#[test]
fn build_project_reports_complete_owned_outputs_across_no_change_builds() {
	let temp = write_project("@scope/owned-outputs-fixture", "");
	patch_out_dir(
		&temp,
		r#", "declaration": true, "declarationMap": true, "incremental": true, "sourceMap": true, "tsBuildInfoFile": "out/cache.tsbuildinfo""#,
	);
	temp.write("src/data.json", "{\"ok\":true}\n");

	let want = [
		"out/data.json",
		"out/globals.d.ts",
		"out/main.d.ts",
		"out/main.d.ts.map",
		"out/main.luau",
		"out/main.luau.map",
	];
	for attempt in 1..=2 {
		let result = build(&temp.dir(), &ProjectOptions::default());
		assert_eq!(result.owned_outputs, want, "build {attempt} OwnedOutputs");
	}
}

#[test]
fn source_map_emission_enabled() {
	let temp = write_project("@scope/source-map-fixture", "");
	let source = "export const answer = 42;\n";
	temp.write("src/main.ts", source);
	patch_out_dir(&temp, r#", "sourceMap": true"#);

	let result = build(&temp.dir(), &ProjectOptions::default());

	let map_path = temp.join("out/main.luau.map");
	let map_bytes = fs::read(&map_path).expect("read emitted source map");
	let fields: serde_json::Map<String, serde_json::Value> =
		serde_json::from_slice(&map_bytes).expect("unmarshal source map fields");
	assert_eq!(
		fields.len(),
		5,
		"source map fields = {fields:?}, want exactly version, file, sources, sourcesContent, mappings"
	);
	assert_eq!(fields["version"], 3, "version");
	assert_eq!(fields["file"], "main.luau", "file");
	assert_eq!(fields["sources"], serde_json::json!(["../src/main.ts"]), "sources");
	assert_eq!(fields["sourcesContent"], serde_json::json!([source]), "sourcesContent");
	assert!(
		fields["mappings"].as_str().is_some_and(|mappings| !mappings.is_empty()),
		"mappings is empty"
	);
	for emitted in &result.emitted_files {
		assert!(
			Path::new(emitted)
				.extension()
				.is_none_or(|extension| extension != "map"),
			"EmittedFiles includes source map {emitted:?}"
		);
	}

	let src_dir = temp.join("src");
	let src_mtime = fs::metadata(&src_dir)
		.and_then(|meta| meta.modified())
		.expect("src mtime");
	fs::remove_file(src_dir.join("main.ts")).expect("main.ts removes");
	super::set_directory_modified(&src_dir, src_mtime).expect("src mtime restores");
	build(&temp.dir(), &ProjectOptions::default());
	assert!(!map_path.exists(), "orphaned source map exists, want not-exist");
}

#[test]
fn source_map_emission_is_independent_of_the_checkout_path() {
	let build_map = |name: &str| {
		let temp = write_project(name, "");
		temp.write("src/main.ts", "export const answer = 42;\n");
		patch_out_dir(&temp, r#", "sourceMap": true"#);
		build(&temp.dir(), &ProjectOptions::default());
		fs::read(temp.join("out/main.luau.map")).expect("the map reads")
	};
	let first = build_map("@scope/source-map-portable-one");
	let second = build_map("@scope/source-map-portable-two");
	assert_eq!(
		String::from_utf8_lossy(&first),
		String::from_utf8_lossy(&second),
		"source maps differ across checkout paths"
	);
}

#[test]
fn source_map_emission_disabled() {
	let temp = write_project("@scope/source-map-disabled-fixture", "");
	build(&temp.dir(), &ProjectOptions::default());
	assert!(
		!temp.join("out/main.luau.map").exists(),
		"source map with sourceMap disabled exists, want not-exist"
	);
}

#[test]
fn rbxtsc_build_info_path() {
	let temp = write_project("@scope/rbxtsc-build-info-fixture", "");
	enable_incremental_builds(&temp);
	build(&temp.dir(), &ProjectOptions::default());
	assert!(
		temp.join("out/cache.rbxtsc.tsbuildinfo").exists(),
		"suffixed build info missing"
	);
	assert!(
		!temp.join("out/cache.tsbuildinfo").exists(),
		"unsuffixed build info exists, want not-exist"
	);
}

#[test]
fn build_info_failure_rollback() {
	let temp = write_project("@scope/build-info-rollback-fixture", "");
	enable_incremental_builds(&temp);
	build(&temp.dir(), &ProjectOptions::default());

	let build_info_path = temp.join("out/cache.rbxtsc.tsbuildinfo");
	let prior = fs::read(&build_info_path).expect("read prior build info");
	let output_path = temp.join("out/main.luau");
	fs::remove_file(&output_path).expect("remove output");
	fs::create_dir(&output_path).expect("make output directory");
	temp.write("src/main.ts", "export const value = 2;\n");

	assert!(
		try_build(&temp.dir(), &ProjectOptions::default()).is_err(),
		"expected emit failure"
	);
	let after = fs::read(&build_info_path).expect("read rolled-back build info");
	assert_eq!(after, prior, "build info changed after failed emit");
}

#[test]
fn build_info_failure_after_output_persistence_rollback() {
	let temp = write_project("@scope/build-info-persistence-rollback-fixture", "");
	enable_incremental_builds(&temp);
	build(&temp.dir(), &ProjectOptions::default());

	let build_info_path = temp.join("out/cache.rbxtsc.tsbuildinfo");
	let prior = fs::read(&build_info_path).expect("read prior build info");
	temp.write(
		"src/main.ts",
		"export const value = 1;\nexport const name = $nameof(value);\n",
	);
	fs::create_dir(temp.join(ROTOR_TYPES_FILE_NAME)).expect("a directory where rotor.d.ts goes");

	assert!(
		try_build(&temp.dir(), &ProjectOptions::default()).is_err(),
		"expected rotor types persistence failure"
	);
	let after = fs::read(&build_info_path).expect("read build info");
	assert_eq!(after, prior, "build info changed after post-output persistence failure");
}

#[test]
fn duplicate_output_guard() {
	let temp = Temp::new();
	let first = temp.join("out/same.luau").to_string_lossy().into_owned();
	let second = temp.join("out/./same.luau").to_string_lossy().into_owned();
	assert!(
		reject_duplicate_output_paths(&[first, second]).is_err(),
		"expected duplicate output error"
	);
	assert!(!temp.join("out").exists(), "output directory exists, want not-exist");
}

#[test]
fn build_project_write_only_changed_skips_unchanged_outputs() {
	let temp = write_project("@scope/write-only-fixture", "");
	temp.write("src/data.json", "{\"same\":true}\n");

	let opts = ProjectOptions {
		write_only_changed: true,
		..ProjectOptions::default()
	};
	let result = build(&temp.dir(), &opts);
	assert!(
		result.diagnostics.is_empty(),
		"first build diagnostics: {:?}",
		result.diagnostics
	);
	assert_eq!(
		result.emitted_files.len(),
		1,
		"first build EmittedFiles = {:?}",
		result.emitted_files
	);

	let old = SystemTime::UNIX_EPOCH + Duration::from_secs(100);
	let main_out = temp.join("out/main.luau");
	let json_out = temp.join("out/data.json");
	for path in [&main_out, &json_out] {
		set_mtime(path, old);
	}

	let result = build(&temp.dir(), &opts);
	assert!(
		result.diagnostics.is_empty(),
		"second build diagnostics: {:?}",
		result.diagnostics
	);
	assert!(
		result.emitted_files.is_empty(),
		"second build EmittedFiles = {:?}, want none",
		result.emitted_files
	);
	for path in [&main_out, &json_out] {
		let modified = fs::metadata(path)
			.and_then(|meta| meta.modified())
			.expect("the output's mtime");
		assert_eq!(modified, old, "{} modtime, want preserved", path.display());
	}
}

#[test]
fn build_project_hash_match_recreates_missing_output() {
	let temp = write_project("@scope/missing-output-fixture", "");
	build(&temp.dir(), &ProjectOptions::default());
	let output_path = temp.join("out/main.luau");
	fs::remove_file(&output_path).expect("the output removes");

	let result = build(&temp.dir(), &ProjectOptions::default());
	assert_eq!(
		result.emitted_files,
		[output_path.to_string_lossy().into_owned()],
		"emitted files"
	);
	assert!(output_path.exists(), "recreated output missing");
}

/// Moves `source` off the disk after the program has read it, builds, and moves it back unchanged.
fn build_while_source_is_gone(temp: &Temp, source: &str) {
	let path = temp.join(source);
	let away = temp.join("away.ts");
	let (from, to) = (path.clone(), away.clone());
	build(
		&temp.dir(),
		&ProjectOptions {
			on_compile_start: Some(Arc::new(move || fs::rename(&from, &to).expect("the source moves away"))),
			..ProjectOptions::default()
		},
	);
	fs::rename(&away, &path).expect("the source moves back");
}

#[test]
fn source_gone_during_a_build_gets_its_output_back() {
	let temp = write_project("@scope/source-gone-fixture", "");
	enable_incremental_builds(&temp);
	temp.write("src/extra.ts", "export const extra = 1;\n");
	temp.write("src/touched.ts", "export const touched = 1;\n");
	build(&temp.dir(), &ProjectOptions::default());

	temp.write("src/touched.ts", "export const touched = 2;\n");
	build_while_source_is_gone(&temp, "src/extra.ts");
	let output_path = temp.join("out/extra.luau");
	assert!(
		!output_path.exists(),
		"cleanup kept the output of a source that is gone"
	);

	let result = build(&temp.dir(), &ProjectOptions::default());
	assert_eq!(
		result.emitted_files,
		[output_path.to_string_lossy().into_owned()],
		"emitted files"
	);
	assert!(output_path.exists(), "recreated output missing");

	let result = build(&temp.dir(), &ProjectOptions::default());
	assert!(
		result.emitted_files.is_empty(),
		"emitted files: {:?}",
		result.emitted_files
	);
}

#[test]
fn build_project_lua_extension() {
	let temp = write_project("@scope/lua-ext-fixture", "");
	patch_out_dir(&temp, r#", "sourceMap": true"#);

	let result = build(
		&temp.dir(),
		&ProjectOptions {
			lua_extension: true,
			..ProjectOptions::default()
		},
	);
	assert!(result.diagnostics.is_empty(), "diagnostics: {:?}", result.diagnostics);
	assert!(temp.join("out/main.lua").exists(), "out/main.lua missing");
	assert!(
		!temp.join("out/main.luau").exists(),
		"out/main.luau exists, want not-exist"
	);
	let map: serde_json::Value =
		serde_json::from_slice(&fs::read(temp.join("out/main.lua.map")).expect("read source map"))
			.expect("unmarshal source map");
	assert_eq!(map["file"], "main.lua", "source map file");
}

#[test]
fn build_project_emits_declarations_for_package() {
	let temp = write_project("@scope/declaration-fixture", "");
	patch_out_dir(&temp, ",\n\t\t\"declaration\": true,\n\t\t\"types\": [\"types\"]");
	temp.write(
		"node_modules/@rbxts/types/package.json",
		"{\"name\":\"@rbxts/types\",\"types\":\"index.d.ts\"}\n",
	);
	temp.write(
		"node_modules/@rbxts/types/index.d.ts",
		"interface TypesBox {\n\tmarker: string;\n}\n",
	);
	temp.write(
		"src/main.ts",
		"export interface Box {\n\tvalue: TypesBox;\n}\nexport const value = undefined as unknown as TypesBox;\n",
	);

	let result = build(&temp.dir(), &ProjectOptions::default());
	assert!(result.diagnostics.is_empty(), "diagnostics: {:?}", result.diagnostics);

	let decl_text = fs::read_to_string(temp.join("out/main.d.ts")).expect("read declaration output");
	assert!(
		decl_text.contains("export interface Box") && decl_text.contains("export declare const value: TypesBox;"),
		"unexpected declaration output:\n{decl_text}"
	);
	assert_eq!(
		result.emitted_files.len(),
		2,
		"EmittedFiles = {:?}, want compiled file + declaration",
		result.emitted_files
	);

	let timings = Arc::new(BuildTimings::new());
	let warm = build(
		&temp.dir(),
		&ProjectOptions {
			timings: Some(Arc::clone(&timings)),
			..ProjectOptions::default()
		},
	);
	let counts = timings.report().counts;
	assert!(
		warm.emitted_files.is_empty() && counts.actual_writes == 0 && counts.hash_skips >= 2,
		"warm emitted={:?} counts={counts:?}",
		warm.emitted_files
	);
}

#[test]
fn build_project_declaration_only_emits_declarations() {
	let temp = write_project("@scope/declaration-only-fixture", "");
	patch_out_dir(&temp, r#", "declaration": true"#);

	let result = build(
		&temp.dir(),
		&ProjectOptions {
			emit_declaration_only: true,
			..ProjectOptions::default()
		},
	);
	assert!(
		result.emitted_files.len() == 1 && base_name(&result.emitted_files[0]) == "main.d.ts",
		"EmittedFiles = {:?}, want main.d.ts",
		result.emitted_files
	);
	assert!(temp.join("out/main.d.ts").exists(), "declaration output missing");
	assert!(
		!temp.join("out/main.luau").exists(),
		"Luau output exists, want not exists"
	);
}

#[test]
fn build_result_carries_structured_diagnostics() {
	let Err(failure) = try_build(&testdata("env_diag_model"), &ProjectOptions::default()) else {
		panic!("expected a diagnostic error");
	};
	let result = failure.result.expect("BuildResult with the diagnostics");
	assert!(!result.diagnostics.is_empty(), "BuildResult.Diagnostics empty");
	assert_eq!(
		failure.failure.messages().len(),
		result.diagnostics.len(),
		"msgs and structured diags length mismatch"
	);
	assert!(
		result
			.diagnostics
			.iter()
			.any(|info| !info.file_name.is_empty() && info.len > 0),
		"no structured diagnostic carried a location: {:?}",
		result.diagnostics
	);
}

#[test]
fn rewrite_declaration_type_references() {
	let input = "/// <reference types=\"types\" />\n/// <reference types=\"other\" />\n";
	let got = apply_text_edits(input, &type_reference_edits(input));
	assert!(
		got.contains("/// <reference types=\"@rbxts/types\" />"),
		"got {got:?}, want rewritten @rbxts/types reference"
	);
	assert!(
		got.contains("/// <reference types=\"other\" />"),
		"got {got:?}, want unrelated reference preserved"
	);
	assert!(
		!got.contains("/// <reference types=\"types\" />"),
		"got {got:?}, want raw types reference removed"
	);
}

#[test]
fn is_output_file_orphaned_dts_map() {
	let temp = Temp::new();
	let src_dir = temp.join("src").to_string_lossy().into_owned();
	let out_dir = temp.join("out").to_string_lossy().into_owned();
	temp.write("src/foo.ts", "export {};\n");
	temp.write("out/foo.d.ts.map", "{}");
	let map_path = temp.join("out/foo.d.ts.map").to_string_lossy().into_owned();
	let translator = PathTranslator::new(&src_dir, &out_dir, "", true, true);

	assert!(
		!is_output_file_orphaned(&translator, &map_path),
		"expected .d.ts.map to be preserved when its source exists"
	);
	fs::remove_file(temp.join("src/foo.ts")).expect("the source removes");
	assert!(
		is_output_file_orphaned(&translator, &map_path),
		"expected .d.ts.map to be orphaned when its source was deleted"
	);
}

/// Cleanup removes a copied nested Rojo project whose source is gone. The build's Rojo cache,
/// loaded before cleanup and trusted for the build, must see the tree without it by project
/// context, as Go's load there does; otherwise an import into the old partition keeps its path.
#[test]
fn cleanup_of_a_copied_rojo_project_reaches_project_context() {
	let temp = write_project(
		"cleanup-rojo-project",
		r#"{"name":"game","tree":{"$className":"DataModel","ReplicatedStorage":{"out":{"$path":"out"},"include":{"$path":"include"}}}}"#,
	);
	enable_incremental_builds(&temp);
	temp.write(
		"src/sub/default.project.json",
		r#"{"name":"inner","tree":{"$path":"code"}}"#,
	);
	temp.write("src/sub/code/x.ts", "export const x = 1;\n");
	temp.write(
		"src/main.ts",
		"import { x } from \"./sub/code/x\";\nexport const y = x;\n",
	);
	build(&temp.dir(), &ProjectOptions::default());
	let first = fs::read_to_string(temp.join("out/main.luau")).expect("main.luau");
	assert!(
		temp.join("out/sub/default.project.json").exists(),
		"the nested project was not copied"
	);

	fs::remove_file(temp.join("src/sub/default.project.json")).expect("remove the nested project");
	temp.write(
		"src/main.ts",
		"import { x } from \"./sub/code/x\";\nexport const y = x;\nexport const z = x;\n",
	);
	build(&temp.dir(), &ProjectOptions::default());
	let second = fs::read_to_string(temp.join("out/main.luau")).expect("main.luau");

	assert!(
		!temp.join("out/sub/default.project.json").exists(),
		"cleanup kept the orphaned nested project"
	);
	let import = |text: &str| text.lines().find(|line| line.contains("TS.import")).map(str::to_owned);
	assert_eq!(
		import(&second),
		import(&first),
		"the import resolved through the removed nested project:\n{second}"
	);
}

/// The outputs of `src/old/gone.ts`, the source the tests exclude.
const GONE_OUTPUTS: [&str; 4] = [
	"out/old/gone.luau",
	"out/old/gone.luau.map",
	"out/old/gone.d.ts",
	"out/old/gone.d.ts.map",
];

const NONE: [&str; 0] = [];

/// Merges `overrides` into the top level of `tsconfig.json`.
pub fn patch_config(temp: &Temp, overrides: &serde_json::Value) {
	let mut config: serde_json::Value =
		serde_json::from_slice(&fs::read(temp.join("tsconfig.json")).expect("the config reads"))
			.expect("the config parses");
	let members = config.as_object_mut().expect("the config is an object");
	for (key, value) in overrides.as_object().expect("the overrides are an object") {
		members.insert(key.clone(), value.clone());
	}
	temp.write("tsconfig.json", config.to_string());
}

fn exclude_gone(temp: &Temp) {
	patch_config(temp, &serde_json::json!({ "exclude": ["src/old"] }));
}

fn existing<'a>(temp: &Temp, paths: &[&'a str]) -> Vec<&'a str> {
	paths.iter().copied().filter(|path| temp.join(path).exists()).collect()
}

/// A project with every kind of compiled output, and `src/old/gone.ts` to exclude.
fn excludable_project(incremental: bool) -> Temp {
	let temp = write_project("@scope/exclude-fixture", "");
	set_compiler_options(
		&temp.join("tsconfig.json"),
		&serde_json::json!({ "declaration": true, "declarationMap": true, "sourceMap": true }),
	);
	if incremental {
		set_compiler_options(
			&temp.join("tsconfig.json"),
			&serde_json::json!({ "incremental": true, "tsBuildInfoFile": "out/cache.tsbuildinfo" }),
		);
	}
	temp.write("src/main.ts", "export const main = 1;\n");
	temp.write("src/old/gone.ts", "export const gone = 1;\n");
	temp
}

/// A config that shares the project's options and `out`, and compiles `include`.
fn write_shared_config(temp: &Temp, name: &str, include: &[&str]) -> ProjectOptions {
	let include = [&["src/globals.d.ts"], include].concat();
	temp.write(
		&format!("{name}.json"),
		serde_json::json!({
			"extends": "./tsconfig.json",
			"compilerOptions": { "incremental": true, "tsBuildInfoFile": format!("out/{name}.tsbuildinfo") },
			"include": include,
		})
		.to_string(),
	);
	ProjectOptions {
		ts_config_path: temp.join(&format!("{name}.json")).to_string_lossy().into_owned(),
		..ProjectOptions::default()
	}
}

#[test]
fn excluding_a_source_removes_its_outputs() {
	for incremental in [true, false] {
		let temp = excludable_project(incremental);
		let opts = ProjectOptions::default();
		try_build_settled(&temp.dir(), &opts).expect("the first build");
		assert_eq!(
			existing(&temp, &GONE_OUTPUTS),
			GONE_OUTPUTS,
			"incremental {incremental}"
		);

		exclude_gone(&temp);
		let result = build(&temp.dir(), &opts);
		assert!(
			existing(&temp, &GONE_OUTPUTS).is_empty(),
			"incremental {incremental}: {:?} left",
			existing(&temp, &GONE_OUTPUTS)
		);
		assert!(!temp.join("out/old").exists(), "the empty directory is left");
		assert!(temp.join("out/main.luau").exists());
		assert!(
			!result.owned_outputs.iter().any(|path| path.contains("gone")),
			"owned outputs: {:?}",
			result.owned_outputs
		);

		patch_config(&temp, &serde_json::json!({ "exclude": [] }));
		build(&temp.dir(), &opts);
		assert_eq!(
			existing(&temp, &GONE_OUTPUTS),
			GONE_OUTPUTS,
			"incremental {incremental}: included again"
		);
	}
}

#[test]
fn an_excluded_source_that_is_imported_keeps_its_outputs() {
	let temp = excludable_project(true);
	temp.write(
		"src/main.ts",
		"import { gone } from \"./old/gone\";\nexport const main = gone;\n",
	);
	temp.write(
		"default.project.json",
		r#"{"name":"x","tree":{"$className":"DataModel","ReplicatedStorage":{"out":{"$path":"out"},"include":{"$path":"include"}}}}"#,
	);
	build(&temp.dir(), &ProjectOptions::default());
	exclude_gone(&temp);
	for _ in 0..2 {
		build(&temp.dir(), &ProjectOptions::default());
		assert_eq!(existing(&temp, &GONE_OUTPUTS), GONE_OUTPUTS);
	}
}

#[test]
fn configs_with_one_out_dir_keep_each_others_outputs() {
	let temp = excludable_project(false);
	let main = write_shared_config(&temp, "a", &["src/main.ts"]);
	let gone = write_shared_config(&temp, "b", &["src/old"]);
	for round in 0..3 {
		for opts in [&main, &gone] {
			build(&temp.dir(), opts);
		}
		assert!(temp.join("out/main.luau").exists(), "round {round}");
		assert_eq!(existing(&temp, &GONE_OUTPUTS), GONE_OUTPUTS, "round {round}");
	}
}

#[test]
fn a_source_that_moves_between_configs_keeps_its_outputs() {
	for old_owner_first in [true, false] {
		let temp = excludable_project(false);
		temp.write("src/other.ts", "export const other = 1;\n");
		let from = write_shared_config(&temp, "a", &["src/main.ts", "src/old"]);
		let to = write_shared_config(&temp, "b", &["src/other.ts"]);
		build(&temp.dir(), &from);
		build(&temp.dir(), &to);

		write_shared_config(&temp, "a", &["src/main.ts"]);
		write_shared_config(&temp, "b", &["src/other.ts", "src/old"]);
		let order = if old_owner_first { [&from, &to] } else { [&to, &from] };
		for round in 0..2 {
			for opts in order {
				build(&temp.dir(), opts);
			}
			assert_eq!(
				existing(&temp, &GONE_OUTPUTS),
				GONE_OUTPUTS,
				"old owner first {old_owner_first}, round {round}"
			);
		}

		write_shared_config(&temp, "b", &["src/other.ts"]);
		build(&temp.dir(), &from);
		build(&temp.dir(), &to);
		assert_eq!(existing(&temp, &GONE_OUTPUTS), NONE, "the new owner dropped it");
	}
}

#[test]
fn the_record_of_a_deleted_config_keeps_no_output() {
	let temp = excludable_project(false);
	let old = write_shared_config(&temp, "old", &["src/old"]);
	build(&temp.dir(), &old);
	build(&temp.dir(), &ProjectOptions::default());
	fs::remove_file(temp.join("old.json")).expect("the config deletes");
	exclude_gone(&temp);
	build(&temp.dir(), &ProjectOptions::default());
	assert_eq!(existing(&temp, &GONE_OUTPUTS), NONE);
}

#[test]
fn a_failed_build_keeps_the_outputs_of_an_excluded_source() {
	let temp = excludable_project(true);
	build(&temp.dir(), &ProjectOptions::default());
	exclude_gone(&temp);
	temp.write("src/main.ts", "export const main: string = 1;\n");
	assert!(try_build(&temp.dir(), &ProjectOptions::default()).is_err());
	assert_eq!(existing(&temp, &GONE_OUTPUTS), GONE_OUTPUTS);

	temp.write("src/main.ts", "export const main = 2;\n");
	build(&temp.dir(), &ProjectOptions::default());
	assert_eq!(existing(&temp, &GONE_OUTPUTS), NONE);
}

#[test]
fn an_option_change_in_the_same_edit_still_removes_excluded_outputs() {
	let temp = excludable_project(true);
	build(&temp.dir(), &ProjectOptions::default());
	exclude_gone(&temp);
	set_compiler_options(
		&temp.join("tsconfig.json"),
		&serde_json::json!({ "declarationMap": false, "removeComments": true }),
	);
	build(&temp.dir(), &ProjectOptions::default());
	assert_eq!(existing(&temp, &GONE_OUTPUTS), NONE);
	assert!(temp.join("out/main.d.ts").exists());
	assert!(!temp.join("out/main.d.ts.map").exists(), "no longer an output");
}

#[test]
fn excluding_a_source_removes_its_declarations_from_the_declaration_dir() {
	let temp = excludable_project(true);
	set_compiler_options(
		&temp.join("tsconfig.json"),
		&serde_json::json!({ "declarationDir": "out/types" }),
	);
	build(&temp.dir(), &ProjectOptions::default());
	assert!(temp.join("out/types/old/gone.d.ts").exists());
	exclude_gone(&temp);
	build(&temp.dir(), &ProjectOptions::default());
	assert!(!temp.join("out/types/old").exists());
	assert!(!temp.join("out/old").exists());
	assert!(temp.join("out/types/main.d.ts.map").exists());
}

#[test]
fn a_declaration_dir_outside_the_out_dir_keeps_its_files() {
	let temp = excludable_project(false);
	let configs = ["a", "b"].map(|name| {
		let opts = write_shared_config(&temp, name, &["src/main.ts", "src/old"]);
		set_compiler_options(
			&temp.join(&format!("{name}.json")),
			&serde_json::json!({
				"outDir": format!("out-{name}"),
				"declarationDir": "types",
				"tsBuildInfoFile": format!("out-{name}/cache.tsbuildinfo"),
			}),
		);
		opts
	});
	for opts in &configs {
		build(&temp.dir(), opts);
	}
	let declarations = ["types/old/gone.d.ts", "types/old/gone.d.ts.map"];
	assert_eq!(existing(&temp, &declarations), declarations);

	let config = fs::read_to_string(temp.join("a.json")).expect("the config reads");
	temp.write("a.json", config.replace(r#","src/old""#, ""));
	build(&temp.dir(), &configs[0]);
	assert!(!temp.join("out-a/old").exists());
	assert!(temp.join("out-b/old/gone.luau").exists());
	assert_eq!(existing(&temp, &declarations), declarations);
}

#[test]
fn a_hand_written_module_that_replaces_a_source_in_place_stays() {
	for emit_declaration_only in [false, true] {
		let temp = excludable_project(true);
		set_compiler_options(
			&temp.join("tsconfig.json"),
			&serde_json::json!({ "outDir": "src", "tsBuildInfoFile": "cache.tsbuildinfo" }),
		);
		patch_config(&temp, &serde_json::json!({ "exclude": [] }));
		temp.write("src/util.ts", "export const util = 1;\n");
		temp.write(
			"src/main.ts",
			"import { util } from \"./util\";\nexport const main = util;\n",
		);
		build(&temp.dir(), &ProjectOptions::default());
		let module = [
			("src/util.d.ts", "export declare const util: number;\n// by hand\n"),
			("src/util.luau", "return { util = 2 }\n"),
		];
		for (path, _) in module {
			assert!(temp.join(path).exists(), "{path} is not an output");
		}

		fs::remove_file(temp.join("src/util.ts")).expect("the source deletes");
		for (path, text) in module {
			temp.write(path, text);
		}
		let opts = ProjectOptions {
			emit_declaration_only,
			..ProjectOptions::default()
		};
		build(&temp.dir(), &opts);
		for (path, text) in module {
			assert_eq!(
				fs::read_to_string(temp.join(path)).ok().as_deref(),
				Some(text),
				"{path}, declarations only {emit_declaration_only}"
			);
		}
	}
}

/// A config that builds `include` from `src/old` to `out/old`, inside the `out` of the others.
fn write_nested_config(temp: &Temp, name: &str, include: &[&str]) -> ProjectOptions {
	let opts = write_shared_config(temp, name, include);
	set_compiler_options(
		&temp.join(&format!("{name}.json")),
		&serde_json::json!({
			"rootDir": "src/old",
			"outDir": "out/old",
			"tsBuildInfoFile": format!("out/old/{name}.tsbuildinfo"),
		}),
	);
	opts
}

#[test]
fn a_source_that_moves_to_a_nested_out_dir_keeps_its_outputs() {
	let temp = excludable_project(false);
	temp.write("src/old/stay.ts", "export const stay = 1;\n");
	let outer = write_shared_config(&temp, "a", &["src/main.ts", "src/old/gone.ts"]);
	let nested = write_nested_config(&temp, "b", &["src/old/stay.ts"]);
	build(&temp.dir(), &outer);
	build(&temp.dir(), &nested);

	write_shared_config(&temp, "a", &["src/main.ts"]);
	write_nested_config(&temp, "b", &["src/old"]);
	build(&temp.dir(), &nested);
	build(&temp.dir(), &outer);
	assert_eq!(existing(&temp, &GONE_OUTPUTS), GONE_OUTPUTS);

	write_nested_config(&temp, "b", &["src/old/stay.ts"]);
	build(&temp.dir(), &nested);
	assert_eq!(existing(&temp, &GONE_OUTPUTS), NONE, "the new owner dropped it");
}

#[test]
fn a_source_that_moves_from_a_nested_out_dir_keeps_its_outputs() {
	let temp = excludable_project(false);
	temp.write("src/old/stay.ts", "export const stay = 1;\n");
	let outer = write_shared_config(&temp, "a", &["src/main.ts"]);
	let nested = write_nested_config(&temp, "b", &["src/old"]);
	build(&temp.dir(), &outer);
	build(&temp.dir(), &nested);

	write_shared_config(&temp, "a", &["src/main.ts", "src/old/gone.ts"]);
	write_nested_config(&temp, "b", &["src/old/stay.ts"]);
	build(&temp.dir(), &outer);
	build(&temp.dir(), &nested);
	assert_eq!(existing(&temp, &GONE_OUTPUTS), GONE_OUTPUTS);

	write_shared_config(&temp, "a", &["src/main.ts"]);
	build(&temp.dir(), &outer);
	assert_eq!(existing(&temp, &GONE_OUTPUTS), NONE, "the new owner dropped it");
}

#[test]
fn a_declaration_only_build_keeps_the_luau_of_program_sources() {
	let temp = excludable_project(true);
	build(&temp.dir(), &ProjectOptions::default());
	let declarations = ProjectOptions {
		emit_declaration_only: true,
		..ProjectOptions::default()
	};
	build(&temp.dir(), &declarations);
	assert_eq!(existing(&temp, &GONE_OUTPUTS), GONE_OUTPUTS);

	exclude_gone(&temp);
	build(&temp.dir(), &declarations);
	assert_eq!(existing(&temp, &GONE_OUTPUTS), NONE);
	assert!(temp.join("out/main.luau").exists());
	assert!(temp.join("out/main.luau.map").exists());
}

#[test]
fn a_file_copied_over_an_excluded_output_stays() {
	let temp = excludable_project(true);
	build(&temp.dir(), &ProjectOptions::default());
	exclude_gone(&temp);
	temp.write("src/old/gone.luau", "return \"copied\"\n");
	temp.write("out/old/placed.luau", "return \"placed\"\n");
	temp.write("src/old/placed.ts", "export const placed = 1;\n");
	for _ in 0..2 {
		build(&temp.dir(), &ProjectOptions::default());
		assert_eq!(
			fs::read_to_string(temp.join("out/old/gone.luau")).expect("the copy reads"),
			"return \"copied\"\n"
		);
		assert!(temp.join("out/old/placed.luau").exists(), "a hand-placed file stays");
		assert!(!temp.join("out/old/gone.d.ts").exists());
	}
}

#[test]
fn an_unchanged_build_does_not_write_the_output_record() {
	let temp = excludable_project(false);
	build(&temp.dir(), &ProjectOptions::default());
	let record = temp.join("out").join(OUTPUT_RECORD_FILENAME);
	let old = SystemTime::now() - Duration::from_secs(3600);
	set_mtime(&record, old);
	let before = fs::metadata(&record)
		.and_then(|info| info.modified())
		.expect("the record");
	build(&temp.dir(), &ProjectOptions::default());
	let after = fs::metadata(&record)
		.and_then(|info| info.modified())
		.expect("the record");
	assert_eq!(before, after);
}

#[test]
fn an_unreadable_output_record_counts_as_empty() {
	for text in [
		"",
		"{",
		"[]",
		r#"{"version":99,"projects":{}}"#,
		r#"{"version":1,"projects":{"../tsconfig.json":[1]}}"#,
	] {
		let temp = excludable_project(true);
		build(&temp.dir(), &ProjectOptions::default());
		let record = format!("out/{OUTPUT_RECORD_FILENAME}");
		temp.write(&record, text);
		build(&temp.dir(), &ProjectOptions::default());
		assert_eq!(existing(&temp, &GONE_OUTPUTS), GONE_OUTPUTS, "record {text:?}");
		exclude_gone(&temp);
		build(&temp.dir(), &ProjectOptions::default());
		assert_eq!(existing(&temp, &GONE_OUTPUTS), NONE, "record {text:?}");
	}
}

#[test]
fn a_moved_checkout_still_removes_excluded_outputs() {
	let temp = excludable_project(true);
	build(&temp.dir(), &ProjectOptions::default());
	let moved = Temp::new();
	copy_dir(&temp.join(""), &moved.join(""));
	exclude_gone(&moved);
	build(&moved.dir(), &ProjectOptions::default());
	assert_eq!(existing(&moved, &GONE_OUTPUTS), NONE);
	assert_eq!(existing(&temp, &GONE_OUTPUTS), GONE_OUTPUTS);
}

#[test]
fn the_output_record_never_removes_a_file_outside_the_output_directories() {
	let temp = excludable_project(true);
	build(&temp.dir(), &ProjectOptions::default());
	let outside = Temp::new();
	outside.write("linked.luau", "outside\n");
	let linked = symlink_dir(
		&outside.join("").to_string_lossy(),
		&temp.join("out/link").to_string_lossy(),
	)
	.is_ok();
	temp.write("keep.luau", "keep\n");
	let absolute = outside.join("linked.luau").to_string_lossy().into_owned();
	temp.write(
		&format!("out/{OUTPUT_RECORD_FILENAME}"),
		serde_json::json!({
			"version": 1,
			"projects": { "../tsconfig.json": ["../keep.luau", "../src/main.ts", "old/../../keep.luau", "link/linked.luau", "", ".", "old", absolute] },
		})
		.to_string(),
	);
	build(&temp.dir(), &ProjectOptions::default());
	assert!(temp.join("keep.luau").exists());
	assert!(temp.join("src/main.ts").exists());
	assert_eq!(existing(&temp, &GONE_OUTPUTS), GONE_OUTPUTS);
	assert!(outside.join("linked.luau").exists(), "linked {linked}");
}

#[test]
fn a_failed_removal_is_tried_again_by_the_next_build() {
	let temp = excludable_project(true);
	let opts = ProjectOptions::default();
	try_build_settled(&temp.dir(), &opts).expect("the first build");
	exclude_gone(&temp);
	{
		#[cfg(windows)]
		let _held = {
			use std::os::windows::fs::OpenOptionsExt as _;
			const FILE_SHARE_READ: u32 = 1;
			fs::File::options()
				.read(true)
				.share_mode(FILE_SHARE_READ)
				.open(temp.join("out/old/gone.luau"))
				.expect("the output opens")
		};
		#[cfg(unix)]
		set_mode(&temp.join("out/old"), 0o555);
		try_build_settled(&temp.dir(), &opts).expect("a failed removal does not fail the build");
		try_build_settled(&temp.dir(), &opts).expect("the settling build");
		assert!(temp.join("out/old/gone.luau").exists());
		#[cfg(unix)]
		set_mode(&temp.join("out/old"), 0o755);
	}
	build(&temp.dir(), &opts);
	assert!(!temp.join("out/old").exists());
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) {
	use std::os::unix::fs::PermissionsExt as _;
	fs::set_permissions(path, fs::Permissions::from_mode(mode)).expect("the mode sets");
}

#[cfg(windows)]
#[test]
fn a_change_of_case_keeps_the_outputs_and_the_record_entry() {
	let temp = excludable_project(true);
	build(&temp.dir(), &ProjectOptions::default());
	fs::rename(temp.join("src/main.ts"), temp.join("src/Main.ts")).expect("the source renames");
	let upper = ProjectOptions {
		ts_config_path: temp.join("TSCONFIG.json").to_string_lossy().into_owned(),
		..ProjectOptions::default()
	};
	build(&temp.dir(), &upper);
	assert!(temp.join("out/main.luau").exists());
	exclude_gone(&temp);
	build(&temp.dir(), &upper);
	assert_eq!(existing(&temp, &GONE_OUTPUTS), NONE);
}

#[test]
fn a_declaration_only_config_does_not_own_luau() {
	let temp = excludable_project(false);
	let luau = write_shared_config(&temp, "luau", &["src/main.ts", "src/old"]);
	let declarations = ProjectOptions {
		emit_declaration_only: true,
		..write_shared_config(&temp, "types", &["src/main.ts", "src/old"])
	};
	build(&temp.dir(), &luau);
	build(&temp.dir(), &declarations);
	write_shared_config(&temp, "luau", &["src/main.ts"]);
	build(&temp.dir(), &luau);
	assert_eq!(
		existing(&temp, &GONE_OUTPUTS),
		["out/old/gone.d.ts", "out/old/gone.d.ts.map"]
	);
}

#[test]
fn removing_excluded_outputs_refreshes_the_rojo_cache() {
	let temp = excludable_project(true);
	temp.write(
		"default.project.json",
		r#"{"name":"@scope/exclude-fixture","tree":{"$path":"out"}}"#,
	);
	let opts = ProjectOptions::default();
	let cache_names_old = || {
		let cache = super::solution_drain::only_cache_file(&temp.join(".rotor/cache/rojo").to_string_lossy());
		let text = fs::read_to_string(cache).expect("the cache reads");
		text.replace("\\\\", "/").contains("/out/old")
	};
	build(&temp.dir(), &opts);
	assert!(cache_names_old());
	exclude_gone(&temp);
	build(&temp.dir(), &opts);
	assert!(!cache_names_old());
}
