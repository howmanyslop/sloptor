//! The `luauTypes` helper module of a package: `<outDir>/__luauTypes.luau` holds the prelude type
//! functions once, and each file that uses one requires it.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

use super::output::{build, patch_config, set_mtime, try_build, try_build_settled};
use super::{Temp, fixture_project_dir, large_stack, set_compiler_options};
use crate::ProjectOptions;
use crate::project::compile_project_with_options;

const HELPER_MODULE: &str = "out/__luauTypes.luau";

fn luau_types() -> ProjectOptions {
	ProjectOptions {
		luau_types: true,
		..ProjectOptions::default()
	}
}

/// An empty project named `pkg_name`, with the types of the differential fixture project.
fn typed_project(pkg_name: &str) -> Temp {
	let temp = Temp::new();
	let type_roots = format!("{}/node_modules/@rbxts", fixture_project_dir().replace('\\', "/"));
	temp.write(
		"tsconfig.json",
		serde_json::json!({
			"compilerOptions": {
				"allowSyntheticDefaultImports": true,
				"module": "commonjs",
				"moduleResolution": "Node",
				"noLib": true,
				"moduleDetection": "force",
				"strict": true,
				"target": "ESNext",
				"typeRoots": [type_roots],
				"rootDir": "src",
				"outDir": "out",
			},
			"include": ["src"],
		})
		.to_string(),
	);
	temp.write("package.json", format!(r#"{{"name":"{pkg_name}"}}"#));
	temp
}

/// A project whose `store.ts`, `a.ts` and `b.ts` each use `Partial<T>` generically.
fn store_project(pkg_name: &str) -> Temp {
	let temp = typed_project(pkg_name);
	temp.write(
		"src/store.ts",
		"export interface Store<T> {\n\tload(state: Partial<T>): void;\n}\n",
	);
	for name in ["a", "b"] {
		temp.write(
			&format!("src/{name}.ts"),
			format!(
				"import type {{ Store }} from \"./store\";\n\n\
				export function {name}<T>(store: Store<T>, state: Partial<T>): void {{\n\tstore.load(state);\n}}\n"
			),
		);
	}
	temp
}

fn read(temp: &Temp, rel: &str) -> String {
	fs::read_to_string(temp.join(rel)).unwrap_or_else(|error| panic!("{rel}: {error}"))
}

#[test]
fn a_package_declares_partial_once() {
	let temp = store_project("@scope/helper-fixture");
	build(&temp.dir(), &luau_types());

	let module = read(&temp, HELPER_MODULE);
	assert_eq!(
		module.matches("export type function Partial(T: type)\n").count(),
		1,
		"{module}"
	);
	assert!(module.ends_with("\nreturn {}\n"), "{module}");
	for name in ["store", "a", "b"] {
		let text = read(&temp, &format!("out/{name}.luau"));
		assert!(!text.contains("type function"), "{name}:\n{text}");
		assert!(
			text.contains("\nlocal __luauTypes = require(\"./__luauTypes\")\n"),
			"{name}:\n{text}"
		);
		assert!(text.contains("state: __luauTypes.Partial<T>"), "{name}:\n{text}");
	}
}

#[test]
fn the_lua_extension_names_the_helper_module_lua() {
	let lua = ProjectOptions {
		lua_extension: true,
		..luau_types()
	};
	let temp = store_project("@scope/helper-fixture");
	build(&temp.dir(), &lua);
	assert!(read(&temp, "out/__luauTypes.lua").contains("export type function Partial(T: type)\n"));
	assert!(!temp.join(HELPER_MODULE).exists());
	assert!(read(&temp, "out/a.lua").contains("\nlocal __luauTypes = require(\"./__luauTypes\")\n"));

	temp.write("src/__luauTypes.ts", "export const taken = 1;\n");
	let messages = try_build(&temp.dir(), &lua)
		.expect_err("the build fails")
		.failure
		.messages();
	assert_eq!(messages.len(), 1, "{messages:?}");
	assert!(
		messages[0].starts_with("File or folder takes the name of `__luauTypes.lua`,"),
		"{messages:?}"
	);
}

/// The in-memory API returns the module with the files that require it.
#[test]
fn compile_project_returns_the_helper_module() {
	let temp = store_project("@scope/helper-fixture");
	let compile = |opts: &ProjectOptions| {
		large_stack(|| compile_project_with_options(&temp.dir(), opts)).expect("the project compiles")
	};
	let outputs = compile(&luau_types());
	assert_eq!(
		outputs.keys().collect::<Vec<_>>(),
		[HELPER_MODULE, "out/a.luau", "out/b.luau", "out/store.luau"]
	);
	let module = String::from_utf8_lossy(&outputs[HELPER_MODULE]);
	assert_eq!(module.matches("export type function ").count(), 11, "{module}");
	assert!(!temp.join("out").exists(), "the in-memory API writes nothing");

	let outputs = compile(&ProjectOptions::default());
	assert!(!outputs.contains_key(HELPER_MODULE), "{:?}", outputs.keys());
}

/// Every Luau file under `out`, by its path.
fn out_dir_files(temp: &Temp) -> BTreeMap<String, String> {
	fn walk(dir: &Path, prefix: &str, files: &mut BTreeMap<String, String>) {
		for entry in fs::read_dir(dir).expect("the directory reads") {
			let entry = entry.expect("a directory entry");
			let name = entry.file_name().to_string_lossy().into_owned();
			let path = entry.path();
			if path.is_dir() {
				walk(&path, &format!("{prefix}{name}/"), files);
			} else if path.extension().is_some_and(|extension| extension == "luau") {
				files.insert(
					format!("{prefix}{name}"),
					fs::read_to_string(&path).expect("the output reads"),
				);
			}
		}
	}
	let mut files = BTreeMap::new();
	walk(&temp.join("out"), "", &mut files);
	files
}

fn make_incremental(temp: &Temp) {
	set_compiler_options(
		&temp.join("tsconfig.json"),
		&serde_json::json!({ "incremental": true, "tsBuildInfoFile": "out/cache.tsbuildinfo" }),
	);
}

const NEW_A: &str = "export function a<T>(state: Partial<T>): Partial<T> {\n\treturn state;\n}\n";

#[test]
fn an_incremental_build_keeps_the_helper_module() {
	let temp = store_project("@scope/helper-fixture");
	make_incremental(&temp);
	try_build_settled(&temp.dir(), &luau_types()).expect("the first build");

	temp.write("src/a.ts", NEW_A);
	let result = build(&temp.dir(), &luau_types());
	assert_eq!(
		result.outputs.keys().collect::<Vec<_>>(),
		["out/a.luau"],
		"one file compiles"
	);
	assert!(temp.join(HELPER_MODULE).exists());

	let full = store_project("@scope/helper-fixture");
	full.write("src/a.ts", NEW_A);
	build(&full.dir(), &luau_types());
	assert_eq!(out_dir_files(&temp), out_dir_files(&full));
}

#[test]
fn an_unchanged_build_does_not_write_the_helper_module_again() {
	for incremental in [true, false] {
		let temp = store_project("@scope/helper-fixture");
		if incremental {
			make_incremental(&temp);
		}
		let first = try_build_settled(&temp.dir(), &luau_types()).expect("the first build");
		assert!(
			first
				.emitted_files
				.iter()
				.any(|path| path.ends_with("__luauTypes.luau")),
			"incremental {incremental}: {:?}",
			first.emitted_files
		);
		assert!(
			first.owned_outputs.iter().any(|path| path == HELPER_MODULE),
			"incremental {incremental}: {:?}",
			first.owned_outputs
		);

		let old = SystemTime::now() - Duration::from_secs(3600);
		set_mtime(&temp.join(HELPER_MODULE), old);
		let modified = || {
			fs::metadata(temp.join(HELPER_MODULE))
				.and_then(|info| info.modified())
				.expect("the helper module")
		};
		let before = modified();
		let second = build(&temp.dir(), &luau_types());
		assert_eq!(modified(), before, "incremental {incremental}");
		assert!(
			!second
				.emitted_files
				.iter()
				.any(|path| path.ends_with("__luauTypes.luau")),
			"incremental {incremental}: {:?}",
			second.emitted_files
		);
	}
}

/// A module that a build writes again is in the incremental manifest, so the build after it
/// still checks the text.
#[test]
fn a_helper_module_that_was_deleted_is_checked_again() {
	let temp = store_project("@scope/helper-fixture");
	make_incremental(&temp);
	try_build_settled(&temp.dir(), &luau_types()).expect("the first build");
	let module = read(&temp, HELPER_MODULE);

	fs::remove_file(temp.join(HELPER_MODULE)).expect("the module deletes");
	try_build_settled(&temp.dir(), &luau_types()).expect("the second build");
	assert!(
		read(&temp, HELPER_MODULE) == module,
		"the second build writes the module"
	);

	temp.write(HELPER_MODULE, "junk\n");
	try_build_settled(&temp.dir(), &luau_types()).expect("the third build");
	assert!(
		read(&temp, HELPER_MODULE) == module,
		"the third build writes the module"
	);
}

#[test]
fn turning_luau_types_off_removes_the_helper_module() {
	for incremental in [true, false] {
		let temp = store_project("@scope/helper-fixture");
		if incremental {
			make_incremental(&temp);
		}
		try_build_settled(&temp.dir(), &luau_types()).expect("the first build");
		assert!(temp.join(HELPER_MODULE).exists(), "incremental {incremental}");

		let result = build(&temp.dir(), &ProjectOptions::default());
		assert!(!temp.join(HELPER_MODULE).exists(), "incremental {incremental}");
		assert!(
			!result.owned_outputs.iter().any(|path| path == HELPER_MODULE),
			"incremental {incremental}: {:?}",
			result.owned_outputs
		);
		assert!(!read(&temp, "out/a.luau").contains("__luauTypes"));
	}
}

/// A declarations-only build makes no Luau and keeps the Luau of the build before it, which
/// requires the module.
#[test]
fn a_declarations_only_build_keeps_the_helper_module() {
	for incremental in [true, false] {
		let temp = store_project("@scope/helper-fixture");
		set_compiler_options(&temp.join("tsconfig.json"), &serde_json::json!({ "declaration": true }));
		if incremental {
			make_incremental(&temp);
		}
		try_build_settled(&temp.dir(), &luau_types()).expect("the first build");

		for luau_types in [false, true, false] {
			let declarations_only = ProjectOptions {
				emit_declaration_only: true,
				luau_types,
				..ProjectOptions::default()
			};
			build(&temp.dir(), &declarations_only);
			let case = format!("incremental {incremental}, luauTypes {luau_types}");
			assert!(temp.join(HELPER_MODULE).exists(), "{case}");
			assert!(
				read(&temp, "out/a.luau").contains("require(\"./__luauTypes\")"),
				"{case}"
			);
		}

		build(&temp.dir(), &ProjectOptions::default());
		assert!(!temp.join(HELPER_MODULE).exists(), "incremental {incremental}");
	}
}

/// A config named `name` that shares the project's `out`, with `luauTypes` as given.
fn write_shared_config(temp: &Temp, name: &str, include: &[&str], luau_types: bool) -> ProjectOptions {
	temp.write(
		&format!("{name}.json"),
		serde_json::json!({
			"extends": "./tsconfig.json",
			"compilerOptions": { "incremental": true, "tsBuildInfoFile": format!("out/{name}.tsbuildinfo") },
			"include": include,
			"rbxts": { "luauTypes": luau_types },
		})
		.to_string(),
	);
	ProjectOptions {
		ts_config_path: temp.join(&format!("{name}.json")).to_string_lossy().into_owned(),
		..ProjectOptions::default()
	}
}

#[test]
fn configs_with_one_out_dir_keep_the_helper_module() {
	for library_first in [true, false] {
		let temp = store_project("@scope/helper-fixture");
		temp.write("src/a.spec.ts", "export function spec<T>(state: Partial<T>): void {}\n");
		let library = write_shared_config(&temp, "library", &["src/store.ts", "src/a.ts", "src/b.ts"], true);
		let spec = write_shared_config(&temp, "spec", &["src/a.spec.ts"], true);
		let order = if library_first {
			[&library, &spec]
		} else {
			[&spec, &library]
		};
		for round in 0..2 {
			for opts in order {
				build(&temp.dir(), opts);
				assert!(
					temp.join(HELPER_MODULE).exists(),
					"library first {library_first}, round {round}"
				);
			}
		}

		// The spec config stops: the library config still makes the module.
		write_shared_config(&temp, "spec", &["src/a.spec.ts"], false);
		for opts in order {
			build(&temp.dir(), opts);
			assert!(temp.join(HELPER_MODULE).exists(), "library first {library_first}");
		}
		assert!(!read(&temp, "out/a.spec.luau").contains("__luauTypes"));

		write_shared_config(&temp, "library", &["src/store.ts", "src/a.ts", "src/b.ts"], false);
		build(&temp.dir(), &library);
		assert!(!temp.join(HELPER_MODULE).exists(), "library first {library_first}");
	}
}

/// The messages of a build of `temp` with `luauTypes` that fails.
fn collision_messages(temp: &Temp, input: &str) -> Vec<String> {
	try_build(&temp.dir(), &luau_types())
		.err()
		.unwrap_or_else(|| panic!("{input}: the build passes"))
		.failure
		.messages()
}

fn collision_message(temp: &Temp, path: &str) -> String {
	format!(
		"File or folder takes the name of `__luauTypes.luau`, the module that `luauTypes` writes for a package!\n\
		Full path: {}\n\
		Suggestion: Rename it.",
		temp.join(path).to_string_lossy()
	)
}

#[test]
fn an_input_that_takes_the_name_of_the_helper_module_fails_the_build() {
	const SOURCE: &str = "export const taken = 1;\n";
	// Each input, its text, and the path that the diagnostic names.
	for (input, text, named) in [
		("src/__luauTypes.ts", SOURCE, "src/__luauTypes.ts"),
		("src/__luauTypes.tsx", SOURCE, "src/__luauTypes.tsx"),
		("src/__luauTypes/index.ts", SOURCE, "src/__luauTypes"),
		("src/__luauTypes/foo.ts", SOURCE, "src/__luauTypes"),
		(
			"src/__luauTypes/types.d.ts",
			"export type Taken = 1;\n",
			"src/__luauTypes",
		),
		("src/__luauTypes.server.ts", SOURCE, "src/__luauTypes.server.ts"),
		("src/__luauTypes.luau", "return \"by hand\"\n", "src/__luauTypes.luau"),
		("src/__luauTypes.json", "{}\n", "src/__luauTypes.json"),
	] {
		let temp = store_project("@scope/helper-fixture");
		temp.write(input, text);
		assert_eq!(
			collision_messages(&temp, input),
			[collision_message(&temp, named)],
			"{input}"
		);
		assert_eq!(read(&temp, input), text, "{input}");
		if input != "src/__luauTypes.luau" {
			assert!(!temp.join(HELPER_MODULE).exists(), "{input}");
		}

		// The name is free without the helper module.
		build(&temp.dir(), &ProjectOptions::default());
	}
}

/// [`store_project`] with `src` as its `outDir`.
fn in_place_project() -> Temp {
	let temp = store_project("@scope/helper-fixture");
	set_compiler_options(&temp.join("tsconfig.json"), &serde_json::json!({ "outDir": "src" }));
	patch_config(&temp, &serde_json::json!({ "exclude": [] }));
	temp
}

/// A hand-written file is never replaced by the module, in `outDir` or in a build in place.
#[test]
fn a_hand_written_file_with_the_name_of_the_helper_module_stays() {
	const BY_HAND: &str = "return \"by hand\"\n";
	let temp = store_project("@scope/helper-fixture");
	build(&temp.dir(), &luau_types());
	temp.write("src/__luauTypes.luau", BY_HAND);
	assert_eq!(
		collision_messages(&temp, "after a build"),
		[collision_message(&temp, "src/__luauTypes.luau")]
	);
	assert_eq!(read(&temp, "src/__luauTypes.luau"), BY_HAND);

	let in_place = in_place_project();
	in_place.write("src/__luauTypes.luau", BY_HAND);
	assert_eq!(
		collision_messages(&in_place, "in place"),
		[collision_message(&in_place, "src/__luauTypes.luau")]
	);
	assert_eq!(read(&in_place, "src/__luauTypes.luau"), BY_HAND);
}

/// A build in place finds the module of the build before it among its inputs: it is not a
/// collision.
#[test]
fn a_build_in_place_accepts_its_own_helper_module() {
	let temp = in_place_project();
	for _ in 0..2 {
		build(&temp.dir(), &luau_types());
		assert!(read(&temp, "src/__luauTypes.luau").contains("export type function Partial(T: type)\n"));
		assert!(read(&temp, "src/a.luau").contains("require(\"./__luauTypes\")"));
	}
}

#[test]
fn the_local_of_the_helper_module_is_reserved() {
	let temp = store_project("@scope/helper-fixture");
	temp.write("src/taken.ts", "export const __luauTypes = 1;\n");
	let failure = try_build(&temp.dir(), &luau_types()).expect_err("the build fails");
	let messages = failure.failure.messages();
	assert_eq!(messages.len(), 1, "{messages:?}");
	assert!(
		messages[0].contains("Cannot use identifier reserved for compiler internal usage."),
		"{messages:?}"
	);

	build(&temp.dir(), &ProjectOptions::default());
	assert!(read(&temp, "out/taken.luau").contains("local __luauTypes = 1\n"));
}

const GAME_ROJO: &str = r#"{"name":"x","tree":{"$className":"DataModel","ReplicatedStorage":{"out":{"$path":"out"},"include":{"$path":"include"}}}}"#;
const MODEL_ROJO: &str =
	r#"{"name":"x","tree":{"$className":"Folder","out":{"$path":"out"},"include":{"$path":"include"}}}"#;

#[test]
fn a_game_and_a_model_declare_the_helpers_in_each_file() {
	for rojo in [GAME_ROJO, MODEL_ROJO] {
		let temp = store_project("helper-fixture");
		temp.write("default.project.json", rojo);
		for _ in 0..2 {
			build(&temp.dir(), &luau_types());
			assert!(!temp.join(HELPER_MODULE).exists(), "{rojo}");
			for name in ["store", "a", "b"] {
				let text = read(&temp, &format!("out/{name}.luau"));
				assert_eq!(
					text.matches("\ntype function __Partial(T: type)\n").count(),
					1,
					"{text}"
				);
				assert!(!text.contains("__luauTypes"), "{text}");
			}
		}
	}
}

#[test]
fn a_package_without_luau_types_has_no_helper_module() {
	let temp = store_project("@scope/helper-fixture");
	temp.write(
		"src/native.ts",
		"//!native\nexport function native<T>(state: Partial<T>, count: number): number {\n\treturn count;\n}\n",
	);
	let native_types = ProjectOptions {
		native_types: true,
		..ProjectOptions::default()
	};
	for opts in [ProjectOptions::default(), native_types] {
		build(&temp.dir(), &opts);
		assert!(!temp.join(HELPER_MODULE).exists(), "nativeTypes {}", opts.native_types);
		for name in ["store", "a", "b", "native"] {
			let text = read(&temp, &format!("out/{name}.luau"));
			assert!(
				!text.contains("__luauTypes"),
				"nativeTypes {}:\n{text}",
				opts.native_types
			);
		}
	}
}

/// `nativeTypes` annotates the signatures of a `//!native` file the same way in a package and in
/// a model, with `luauTypes` on.
#[test]
fn native_signatures_do_not_change_in_a_package() {
	const NATIVE: &str =
		"//!native\nexport function native<T>(state: Partial<T>, count: number): number {\n\treturn count;\n}\n";
	let both = ProjectOptions {
		native_types: true,
		..luau_types()
	};
	let package = store_project("@scope/helper-fixture");
	package.write("src/native.ts", NATIVE);
	build(&package.dir(), &both);
	let model = store_project("helper-fixture");
	model.write("default.project.json", MODEL_ROJO);
	model.write("src/native.ts", NATIVE);
	build(&model.dir(), &both);
	let native = read(&package, "out/native.luau");
	assert!(
		native.contains("\nlocal function native<T>(state, count: number): number\n"),
		"{native}"
	);
	assert!(!native.contains("__luauTypes"), "{native}");
	assert_eq!(native, read(&model, "out/native.luau"));
}
