//! The helper module of a package: the fixtures under `testdata/luautypes-package` rendered as a
//! package with `luauTypes` on, each at its place in `out`, beside the module. The analyzer and
//! the Luau runtime load the folder, so a wrong `require` path fails here.

use std::path::Path;
use std::process::Command;

use super::super::luautypes_helper_module::{helper_module_require_path, luau_types_helper_module_source};
use super::analyze::{analyze_luau_files_strict, find_luau_analyzer, lookup_luau_tool};
use super::typefunction::{prelude_blocks, type_function_blocks};
use super::{luau_types_rojo_context, render_luau_types};
use crate::sourcefile::transform_source_file;
use crate::state::ProjectType;
use crate::tests::{render_list, transformer_testdata, with_state};

const HELPER_MODULE_FILE: &str = "__luauTypes.luau";

/// Each fixture that reads the helper module: its source, its output, and its `require` path.
const USERS: &[(&str, &str, &str)] = &[
	// Beside the module.
	("src/store.ts", "store.luau", "./__luauTypes"),
	("src/a.ts", "a.luau", "./__luauTypes"),
	("src/b.ts", "b.luau", "./__luauTypes"),
	// The root `init` file.
	("src/index.ts", "init.luau", "@self/__luauTypes"),
	// In a folder, and the `init` file of that folder.
	("src/nested/user.ts", "nested/user.luau", "../__luauTypes"),
	("src/nested/index.ts", "nested/init.luau", "./__luauTypes"),
	// One folder deeper.
	("src/nested/deep/user.ts", "nested/deep/user.luau", "../../__luauTypes"),
	("src/nested/deep/index.ts", "nested/deep/init.luau", "../__luauTypes"),
];

/// A `testdata/luautypes-package` fixture through `TransformSourceFile` as a file of a project of
/// `project_type`, with `luauTypes` on, rendered. No diagnostics are allowed.
fn render_as(rel_path: &str, project_type: ProjectType) -> String {
	let project = transformer_testdata("luautypes-package");
	let rojo = luau_types_rojo_context(&project);
	with_state(&project, rel_path, |state| {
		state.luau_types = true;
		state.set_rojo_context(rojo, Some(project_type));
		let statements = transform_source_file(state);
		let diagnostics = state.diags.flush();
		assert!(diagnostics.is_empty(), "unexpected diagnostics: {diagnostics:?}");
		render_list(state, statements)
	})
}

/// Writes `out` under `directory`: every user, rendered as a package, and the helper module.
/// Returns the names of the files, relative to `out`.
fn write_package_out(directory: &Path) -> Vec<&'static str> {
	let out = directory.join("out");
	let mut names = vec![HELPER_MODULE_FILE];
	std::fs::create_dir_all(&out).expect("the output directory");
	let module = luau_types_helper_module_source().expect("the module renders");
	std::fs::write(out.join(HELPER_MODULE_FILE), module).expect("the module writes");
	for &(source, output, _) in USERS {
		let path = out.join(output);
		std::fs::create_dir_all(path.parent().expect("a parent")).expect("the folder");
		std::fs::write(path, render_as(source, ProjectType::Package)).expect("the output writes");
		names.push(output);
	}
	names
}

#[test]
fn luau_types_helper_module_holds_every_prelude_function_once() {
	let module = luau_types_helper_module_source().expect("the module renders");
	let (header, _) = module.split_once('\n').expect("a header");
	assert!(header.starts_with("-- Compiled with sloptor v"), "{header}");
	assert!(module.ends_with("\nend\nreturn {}\n"), "{module}");

	// The body is the one a file of a game declares: only the name changes, and `export`.
	let declared = type_function_blocks(&prelude_blocks());
	let exported = type_function_blocks(&module);
	assert_eq!(exported.len(), 11);
	assert_eq!(module.matches("type function ").count(), 11);
	for (name, block) in &exported {
		let want = declared
			.get(&format!("__{name}"))
			.unwrap_or_else(|| panic!("the module exports {name}, which is not a prelude function"));
		assert_eq!(
			*block,
			format!("export {}", want.replace(&format!("__{name}("), &format!("{name}("))),
			"{name}"
		);
	}
}

#[test]
fn luau_types_helper_module_require_paths() {
	for (out_path, want) in [
		("/project/out/a.luau", "./__luauTypes"),
		("/project/out/a.server.luau", "./__luauTypes"),
		("/project/out/x/a.luau", "../__luauTypes"),
		("/project/out/x/y/a.luau", "../../__luauTypes"),
		("/project/out/init.luau", "@self/__luauTypes"),
		("/project/out/init.server.luau", "@self/__luauTypes"),
		("/project/out/init.client.luau", "@self/__luauTypes"),
		("/project/out/x/init.luau", "./__luauTypes"),
		("/project/out/x/init.client.luau", "./__luauTypes"),
		("/project/out/x/y/init.luau", "../__luauTypes"),
		("/project/out/x/y/z/init.server.luau", "../../__luauTypes"),
		("/project/out/x/initial.luau", "../__luauTypes"),
		("/project/out/init.lua", "@self/__luauTypes"),
		("/project/out/x/a.lua", "../__luauTypes"),
	] {
		assert_eq!(
			helper_module_require_path("/project/out", out_path).as_deref().ok(),
			Some(want),
			"{out_path}"
		);
	}
	assert!(helper_module_require_path("/project/out", "elsewhere/a.luau").is_err());
}

#[test]
fn luau_types_package_files_read_the_helper_module() {
	for &(source, _, path) in USERS {
		let rendered = render_as(source, ProjectType::Package);
		assert!(!rendered.contains("type function"), "{source}:\n{rendered}");
		let import = format!("local __luauTypes = require(\"{path}\")\n");
		let (before, after) = rendered
			.split_once(&import)
			.unwrap_or_else(|| panic!("{source}: no {import:?} in:\n{rendered}"));
		assert!(
			!before.contains("__luauTypes"),
			"{source}: a use before the require:\n{rendered}"
		);
		assert!(after.contains("__luauTypes."), "{source}:\n{rendered}");
	}

	let plain = render_as("src/plain.ts", ProjectType::Package);
	assert!(!plain.contains("__luauTypes"), "{plain}");
}

/// A game and a model keep the output of a file without a project type, which the goldens of
/// `testdata/luautypes` pin: the prelude in each file.
#[test]
fn luau_types_game_and_model_files_declare_the_prelude() {
	let project = transformer_testdata("luautypes-package");
	let rojo = luau_types_rojo_context(&project);
	for &(source, _, _) in USERS {
		let untyped = with_state(&project, source, |state| {
			state.luau_types = true;
			state.set_rojo_context(rojo, None);
			let statements = transform_source_file(state);
			render_list(state, statements)
		});
		assert!(untyped.contains("\ntype function __"), "{source}:\n{untyped}");
		assert!(!untyped.contains("__luauTypes"), "{source}:\n{untyped}");
		for project_type in [ProjectType::Game, ProjectType::Model] {
			assert_eq!(render_as(source, project_type), untyped, "{source} as {project_type:?}");
		}
	}
}

/// The fixtures of `testdata/luautypes` are files of no project: none reads a helper module.
#[test]
fn luau_types_files_without_a_project_type_declare_the_prelude() {
	let rendered = render_luau_types("src/typefunctions.ts", true);
	assert!(rendered.contains("\ntype function __Partial(T: type)\n"), "{rendered}");
	assert!(!rendered.contains("__luauTypes"), "{rendered}");
}

#[test]
fn luau_types_package_analyzes_clean_through_the_helper_module() {
	let Some(analyzer) = find_luau_analyzer() else {
		return;
	};
	let directory = tempfile::tempdir().expect("a temporary directory");
	let names = write_package_out(directory.path());
	let findings = analyze_luau_files_strict(&analyzer, &directory.path().join("out"), &names, false)
		.expect("no fixture reaches a stubbed global");
	assert!(findings.is_empty(), "{}", findings.join("\n"));
}

/// `Partial<{ x: number }>` through the module: the analyzer accepts `{}` and `{ x = 1 }`, and
/// rejects `{ x = "no" }`.
#[test]
fn luau_types_helper_module_partial_probe() {
	let Some(analyzer) = find_luau_analyzer() else {
		return;
	};
	let directory = tempfile::tempdir().expect("a temporary directory");
	write_package_out(directory.path());
	let out = directory.path().join("out");
	let rendered = std::fs::read_to_string(out.join("a.luau")).expect("the output reads");
	let (body, _) = rendered.rsplit_once("\nreturn {\n").expect("the module's return");
	let probe = format!(
		"{body}\n\
		local empty: __luauTypes.Partial<{{ x: number }}> = {{}}\n\
		local full: __luauTypes.Partial<{{ x: number }}> = {{ x = 1 }}\n\
		local wrong: __luauTypes.Partial<{{ x: number }}> = {{ x = \"no\" }}\n\
		return {{ empty, full, wrong }}\n"
	);
	let wrong_line = probe
		.lines()
		.position(|line| line.starts_with("local wrong"))
		.expect("the wrong line")
		+ 1;
	std::fs::write(out.join("a.luau"), &probe).expect("the probe writes");

	let findings =
		analyze_luau_files_strict(&analyzer, &out, &["a.luau"], false).expect("the probe reaches no stubbed global");
	assert_eq!(findings.len(), 1, "{}\n--- probe ---\n{probe}", findings.join("\n"));
	assert!(
		findings[0].contains(&format!("a.luau({wrong_line},")) && findings[0].contains("TypeError"),
		"{}\n--- probe ---\n{probe}",
		findings[0]
	);
}

/// The helper module and each file that requires it load in the Luau runtime.
#[test]
fn luau_types_helper_module_loads_in_the_luau_runtime() {
	let Some(luau) = lookup_luau_tool("luau") else {
		println!("no Luau runtime found; install one with `mise install luau`");
		return;
	};
	let directory = tempfile::tempdir().expect("a temporary directory");
	let names = write_package_out(directory.path());
	let mut script: String = names
		.iter()
		.map(|name| {
			let module = name.strip_suffix(".luau").expect("a Luau file");
			let module = module.strip_suffix("/init").unwrap_or(module);
			if module == "init" {
				"require(\"./out\")\n".to_owned()
			} else {
				format!("require(\"./out/{module}\")\n")
			}
		})
		.collect();
	script.push_str("print(\"loaded\")\n");
	std::fs::write(directory.path().join("run.luau"), &script).expect("the script writes");

	let output = Command::new(&luau)
		.arg("run.luau")
		.current_dir(directory.path())
		.output()
		.expect("the runtime runs");
	let stdout = String::from_utf8_lossy(&output.stdout);
	assert!(
		output.status.success() && stdout.trim() == "loaded",
		"{}: {:?}\n{stdout}{}\n--- run.luau ---\n{script}",
		luau.display(),
		output.status,
		String::from_utf8_lossy(&output.stderr)
	);
}
