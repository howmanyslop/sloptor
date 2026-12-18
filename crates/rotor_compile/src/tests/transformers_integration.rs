//! `transformers_integration_test.go`: the real transformer packages of testdata/transformers.

use std::path::Path;

use super::sidecar::{SessionsGuard, build, must_build, output_text};
use super::{Temp, copy_dir, repo_root};
use crate::compile::Error;
use crate::project::ProjectOptions;
use crate::sidecar::set_test_env;

/// `transformersFixtureDir`: the fixture must be installed (`mise run testdata:install`); a
/// silently skipped real-package test would claim coverage it did not have, so the port fails
/// instead.
fn transformers_fixture_dir() -> std::path::PathBuf {
	let dir = repo_root().join("testdata/transformers/project");
	assert!(
		dir.join("node_modules/rbxts-transformer-flamework/package.json")
			.exists(),
		"transformers fixture dependencies not installed (run `mise run testdata:install`)"
	);
	dir
}

/// `legacyFlameworkFixture`: the fixture's sources and configs over its installed packages, with
/// the embedded worker (Go's empty `ROTOR_SIDECAR_PATH`) and the env transformer's variable.
pub fn legacy_flamework_fixture() -> (Temp, SessionsGuard) {
	let fixture = transformers_fixture_dir();
	let temp = Temp::new();
	copy_dir(&fixture.join("src"), &temp.join("src"));
	for name in ["default.project.json", "package.json", "tsconfig.json"] {
		std::fs::copy(fixture.join(name), temp.join(name)).expect("copy");
	}
	#[cfg(unix)]
	std::os::unix::fs::symlink(fixture.join("node_modules"), temp.join("node_modules")).expect("symlink");
	#[cfg(windows)]
	std::os::windows::fs::symlink_dir(fixture.join("node_modules"), temp.join("node_modules")).expect("symlink");
	let sessions = SessionsGuard::new();
	// The extraction lands in the user cache directory, which the port cannot redirect without
	// touching the process environment; it is the directory the CLI extracts to anyway.
	set_test_env("ROTOR_SIDECAR_PATH", "");
	set_test_env("ROTOR_FIXTURE_API_URL", "https://env.example");
	(temp, sessions)
}

#[test]
fn build_project_legacy_flamework_uses_sidecar() {
	let (temp, _sessions) = legacy_flamework_fixture();
	let result = must_build(&temp.dir(), &ProjectOptions::default(), "BuildProjectWithOptions");
	let env_out = output_text(&result, "out/shared/env.luau");
	assert!(
		env_out.contains("https://env.example"),
		"rbxts-transform-env did not inline ROTOR_FIXTURE_API_URL:\n{env_out}"
	);
	assert!(
		!env_out.contains("$env"),
		"rbxts-transform-env left $env macros in output:\n{env_out}"
	);
	let service_out = output_text(&result, "out/server/services/test.service.luau");
	assert!(
		service_out.contains("identifier") && service_out.contains("defineMetadata"),
		"rbxts-transformer-flamework did not inject identifier metadata:\n{service_out}"
	);
	let main_out = output_text(&result, "out/server/main.server.luau");
	assert!(
		!main_out.contains(r#""src/server/services""#),
		"Flamework.addPaths was not rewritten:\n{main_out}"
	);
}

#[test]
fn build_project_legacy_flamework_uses_sidecar_without_active_native_profile() {
	let (temp, _sessions) = legacy_flamework_fixture();
	temp.write("rotor.toml", "[flamework.profiles.\"tsconfig.other.json\"]\n");
	must_build(&temp.dir(), &ProjectOptions::default(), "BuildProjectWithOptions");
	assert!(
		Path::new(&temp.join("out/server/main.server.luau")).exists(),
		"no output"
	);
}

/// `nativeFlameworkFixtureDir`: Go links the legacy fixture's packages into
/// testdata/transformers/native/project and builds there; nextest runs tests in concurrent
/// processes that would race on that link and its outputs, so the port copies the fixture into a
/// temporary directory with the packages linked, as Go's add-paths test does.
fn native_flamework_fixture() -> Temp {
	let fixture_root = repo_root().join("testdata/transformers");
	let legacy_node_modules = fixture_root.join("project/node_modules");
	assert!(
		legacy_node_modules.join("@flamework/core/package.json").exists(),
		"Flamework fixture dependencies not installed (run `mise run testdata:install`)"
	);
	let fixture = fixture_root.join("native/project");
	let temp = Temp::new();
	copy_dir(&fixture.join("src"), &temp.join("src"));
	for name in ["default.project.json", "package.json", "tsconfig.json", "rotor.toml"] {
		std::fs::copy(fixture.join(name), temp.join(name)).expect("copy");
	}
	super::solution_flamework_integration::symlink(&legacy_node_modules, &temp.join("node_modules"));
	temp
}

#[test]
fn flamework_native_fixture_emits_service_metadata() {
	// Given: a native-mode fixture with no rbxts-transformer-flamework plugin.
	let temp = native_flamework_fixture();

	// When: the real build pipeline compiles the [flamework]-enabled project.
	let result = must_build(&temp.dir(), &ProjectOptions::default(), "BuildProjectWithOptions");

	// Then: native output contains the observable Flamework metadata emitted by the legacy
	// transformer.
	let service_out = output_text(&result, "out/server/services/test.service.luau");
	assert!(
		service_out.contains("identifier") && service_out.contains("defineMetadata"),
		"native [flamework] mode did not inject identifier metadata:\n{service_out}"
	);
	// addPaths expands to a static import so bundlers can follow it.
	let main_out = output_text(&result, "out/server/main.server.luau");
	let import_line = r#"TS.import(script, game:GetService("ServerScriptService"), "TS", "services", "test.service")"#;
	let before = main_out.find(r#"print("before addPaths")"#);
	let import_at = main_out.find(import_line);
	let after = main_out.find(r#"print("after addPaths")"#);
	let ordered = matches!((before, import_at, after), (Some(before), Some(import_at), Some(after)) if import_at > before && after > import_at);
	assert!(
		ordered && !main_out.contains("_addPaths") && !main_out.contains("TS.Promise.new"),
		"native addPaths did not expand to a static import:\n{main_out}"
	);
}

#[test]
fn flamework_native_add_paths_rebuilds_on_added_and_removed_module() {
	let temp = native_flamework_fixture();
	let dir = temp.dir();
	let build = || -> String {
		let result = must_build(&dir, &ProjectOptions::default(), "BuildProjectWithOptions");
		output_text(&result, "out/server/main.server.luau")
	};
	let module = temp.join("src/server/services/added.ts");
	let output = build();
	assert!(
		!output.contains(r#""added""#),
		"initial build imported nonexistent module:\n{output}"
	);
	std::fs::write(&module, "export {};\n").expect("write");
	let output = build();
	assert!(
		output.contains(r#""services", "added""#),
		"added module did not invalidate addPaths:\n{output}"
	);
	std::fs::remove_file(&module).expect("remove");
	let output = build();
	assert!(
		!output.contains(r#""services", "added""#),
		"removed module survived addPaths rebuild:\n{output}"
	);
	let build_info = std::fs::read_to_string(temp.join("flamework.build")).expect("read flamework.build");
	assert!(
		!build_info.contains(r#""globs""#),
		"plain addPaths changed runtime glob metadata: {build_info}"
	);
}

const FEATURE_GLOB: &str = "src/server/features/*/component.ts";

/// The fixture with `main.server.ts` calling `Flamework.addPathsGlob` on [`FEATURE_GLOB`] and one
/// matching file, and with the tsconfig's `tsBuildInfoFile` kept or removed.
fn legacy_flamework_glob_fixture(ts_build_info_file: bool) -> (Temp, SessionsGuard) {
	let (temp, sessions) = legacy_flamework_fixture();
	if !ts_build_info_file {
		let config = std::fs::read_to_string(temp.join("tsconfig.json")).expect("read tsconfig");
		let config = config.replace("\"tsBuildInfoFile\": \"out/tsconfig.tsbuildinfo\",", "");
		temp.write("tsconfig.json", config);
	}
	temp.write(
		"src/server/main.server.ts",
		format!(
			"import {{ Flamework }} from \"@flamework/core\";\n\nFlamework.addPathsGlob(\"{FEATURE_GLOB}\");\nFlamework.ignite();\n"
		),
	);
	temp.write("src/server/features/a/component.ts", "export const feature = \"a\";\n");
	(temp, sessions)
}

/// One CLI build, which runs in a new worker, as each CLI build does.
fn build_in_new_worker(dir: &str) -> (Vec<String>, Option<Error>) {
	let opts = ProjectOptions {
		emit_include_files: true,
		..ProjectOptions::default()
	};
	let (_, diags, error) = build(dir, &opts);
	crate::sidecar::close_sidecar_sessions();
	(diags, error)
}

/// Checks that `flamework.build` and `globs.json` list exactly the features in `want`.
fn check_feature_globs(temp: &Temp, step: &str, want: &[&str]) {
	let build_info = std::fs::read_to_string(temp.join("flamework.build")).expect("read flamework.build");
	let build_info: serde_json::Value = serde_json::from_str(&build_info).expect("parse flamework.build");
	let mut matches: Vec<String> = build_info["metadata"]["globs"]["paths"][FEATURE_GLOB]
		.as_array()
		.into_iter()
		.flatten()
		.filter_map(|path| path.as_str().map(str::to_owned))
		.collect();
	matches.sort();
	let want_matches: Vec<String> = want
		.iter()
		.map(|feature| format!("out/server/features/{feature}/component.lua"))
		.collect();
	assert_eq!(matches, want_matches, "{step}: flamework.build glob matches");
	let globs = std::fs::read_to_string(temp.join("include/flamework/globs.json")).unwrap_or_default();
	for feature in ["a", "b", "c"] {
		let listed = globs.contains(&format!(r#""features","{feature}","component""#));
		assert_eq!(
			listed,
			want.contains(&feature),
			"{step}: globs.json lists {feature}: {globs}"
		);
	}
}

/// Catches a warm build that drops the plugin's recorded globs when the tsconfig sets
/// `tsBuildInfoFile`, and a missing `flamework.build` that the plugin does not reject.
#[test]
fn legacy_flamework_globs_survive_incremental_builds_with_ts_build_info_file() {
	let (temp, _sessions) = legacy_flamework_glob_fixture(true);
	let dir = temp.dir();
	let step = |step: &str, want: &[&str]| {
		let (diags, error) = build_in_new_worker(&dir);
		assert!(error.is_none() && diags.is_empty(), "{step}: {error:?} {diags:?}");
		check_feature_globs(&temp, step, want);
	};

	step("initial build", &["a"]);
	temp.write("src/shared/unrelated.ts", "export const unrelated = 1;\n");
	step("unrelated edit", &["a"]);
	temp.write("src/server/features/b/component.ts", "export const feature = \"b\";\n");
	step("add", &["a", "b"]);
	std::fs::create_dir_all(temp.join("src/server/features/c")).expect("mkdir");
	std::fs::rename(
		temp.join("src/server/features/b/component.ts"),
		temp.join("src/server/features/c/component.ts"),
	)
	.expect("rename");
	step("rename", &["a", "c"]);
	std::fs::remove_file(temp.join("src/server/features/a/component.ts")).expect("remove");
	step("delete", &["c"]);

	std::fs::remove_file(temp.join("flamework.build")).expect("remove flamework.build");
	temp.write("src/shared/unrelated.ts", "export const unrelated = 2;\n");
	let (diags, error) = build_in_new_worker(&dir);
	assert!(
		error.is_some() && diags.iter().any(|diag| diag.contains("dirty environment")),
		"missing flamework.build with build info: {error:?} {diags:?}"
	);
}

/// Catches a warm build with `declaration` on that narrows by declaration signature and drops the
/// file that calls `addPathsGlob` when a build only deletes a matching file.
#[test]
fn legacy_flamework_globs_drop_deleted_match_with_declaration() {
	let (temp, _sessions) = legacy_flamework_glob_fixture(true);
	let config = std::fs::read_to_string(temp.join("tsconfig.json")).expect("read tsconfig");
	temp.write(
		"tsconfig.json",
		config.replace(
			"\"incremental\": true,",
			"\"incremental\": true,\n\t\t\"declaration\": true,",
		),
	);
	temp.write("src/server/features/b/component.ts", "export const feature = \"b\";\n");
	let dir = temp.dir();
	let step = |step: &str, want: &[&str]| {
		let (diags, error) = build_in_new_worker(&dir);
		assert!(error.is_none() && diags.is_empty(), "{step}: {error:?} {diags:?}");
		check_feature_globs(&temp, step, want);
	};

	step("initial build", &["a", "b"]);
	std::fs::remove_file(temp.join("src/server/features/b/component.ts")).expect("remove");
	step("delete", &["a"]);
}

/// A transformer that replaces the string `"__FEATURES__"` with the sorted names of the feature
/// folders whose files are in the program.
const FEATURES_PLUGIN: &str = r#"const ts = require("typescript");
module.exports = (program) => (context) => (file) => {
	const names = program
		.getSourceFiles()
		.map((sf) => sf.fileName.replace(/\\/g, "/"))
		.filter((name) => name.includes("/src/server/features/"))
		.map((name) => name.split("/").at(-2))
		.sort()
		.join(",");
	const visit = (node) =>
		ts.isStringLiteral(node) && node.text === "__FEATURES__"
			? context.factory.createStringLiteral(names)
			: ts.visitEachChild(node, visit, context);
	return ts.visitNode(file, visit);
};
"#;

/// Catches a warm build that hands the transformers of the file calling `addPathsGlob` only the
/// files it compiles, so a transformer that reads the files the glob matches from the program
/// misses the unchanged ones.
#[test]
fn legacy_flamework_globs_give_the_origin_the_full_program_on_warm_builds() {
	let (temp, _sessions) = legacy_flamework_glob_fixture(true);
	let config = std::fs::read_to_string(temp.join("tsconfig.json")).expect("read tsconfig");
	temp.write(
		"tsconfig.json",
		config.replace(
			"{ \"transform\": \"rbxts-transform-env\" }",
			"{ \"transform\": \"rbxts-transform-env\" },\n\t\t\t{ \"transform\": \"./plugins/features.js\" }",
		),
	);
	temp.write("plugins/features.js", FEATURES_PLUGIN);
	let main = std::fs::read_to_string(temp.join("src/server/main.server.ts")).expect("read main");
	temp.write(
		"src/server/main.server.ts",
		format!("{main}export const features = \"__FEATURES__\";\n"),
	);
	temp.write("src/server/features/b/component.ts", "export const feature = \"b\";\n");
	let dir = temp.dir();
	let step = |step: &str| {
		let (diags, error) = build_in_new_worker(&dir);
		assert!(error.is_none() && diags.is_empty(), "{step}: {error:?} {diags:?}");
		let main = std::fs::read_to_string(temp.join("out/server/main.server.luau")).expect("read main output");
		assert!(main.contains(r#""a,b""#), "{step}: main lists every feature:\n{main}");
	};

	step("initial build");
	temp.write("src/server/features/b/component.ts", "export const feature = \"b2\";\n");
	step("edit a match");
	let main = std::fs::read_to_string(temp.join("src/server/main.server.ts")).expect("read main");
	temp.write("src/server/main.server.ts", format!("{main}print(\"edited\");\n"));
	step("edit the origin");
	std::fs::remove_file(temp.join("out/server/main.server.luau")).expect("remove main output");
	step("recover the origin's output");
}

/// Catches the plugin rejecting a missing `flamework.build` when the tsconfig does not set
/// `tsBuildInfoFile`, which rbxtsc and native Flamework accept.
#[test]
fn legacy_flamework_accepts_missing_build_without_ts_build_info_file() {
	let (temp, _sessions) = legacy_flamework_glob_fixture(false);
	let dir = temp.dir();
	let (diags, error) = build_in_new_worker(&dir);
	assert!(
		error.is_none() && diags.is_empty(),
		"initial build: {error:?} {diags:?}"
	);
	assert!(
		temp.join("tsconfig.rbxtsc.tsbuildinfo").exists(),
		"initial build wrote no build info"
	);
	std::fs::remove_file(temp.join("flamework.build")).expect("remove flamework.build");
	temp.write("src/shared/unrelated.ts", "export const unrelated = 1;\n");
	let (diags, error) = build_in_new_worker(&dir);
	assert!(
		error.is_none() && diags.is_empty(),
		"missing flamework.build: {error:?} {diags:?}"
	);
}
