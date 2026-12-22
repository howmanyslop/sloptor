//! `packages/sloptor-types` installed as `@rbxts/compiler-types`, the way the npm alias installs
//! it: the `using` declarations and the iteration arity come from the files on disk. The native
//! `Promise` test also runs against the stock `@rbxts/compiler-types`.

use std::fs;
use std::path::Path;

use super::{Temp, copy_dir, expect_compiled, fixture_project_dir, large_stack, output, repo_root, testdata};
use crate::project::{ProjectOptions, compile_project, compile_project_with_options};
use crate::sanitize::rewrite_iterable_arity;

fn package_dir() -> std::path::PathBuf {
	repo_root().join("packages/sloptor-types")
}

/// `testdata/compile-unit/sloptor_types_model` with `compiler_types` installed as
/// `@rbxts/compiler-types`.
fn model_project(compiler_types: &Path) -> Temp {
	let temp = Temp::new();
	copy_dir(Path::new(&testdata("sloptor_types_model")), &temp.join(""));
	copy_dir(compiler_types, &temp.join("node_modules/@rbxts/compiler-types"));
	copy_dir(
		&Path::new(&fixture_project_dir()).join("node_modules/@rbxts/types"),
		&temp.join("node_modules/@rbxts/types"),
	);
	temp
}

#[test]
fn aliased_package_type_checks_using_and_spreads() {
	let temp = model_project(&package_dir());

	let files = expect_compiled(large_stack(|| compile_project(&temp.dir())));
	assert!(files.contains_key("out/main.luau"), "no output: {:?}", files.keys());
}

/// Asserts that a `//!native` file with `Promise` in a parameter and in a return type compiles,
/// that each `Promise` gets a table alias, and that the output stays small. `Promise` is written
/// in place there, and each of its generic methods returns a new instantiation of it.
fn assert_native_promises_compile(compiler_types: &Path) {
	let temp = model_project(compiler_types);
	temp.write(
		"src/main.ts",
		"//!native
export function use(d: Promise<unknown>): void {
	print(d);
}

export function make(n: number): Promise<number> {
	return Promise.resolve(n);
}
",
	);
	let options = ProjectOptions {
		native_types: true,
		..ProjectOptions::default()
	};

	let files = expect_compiled(large_stack(|| compile_project_with_options(&temp.dir(), &options)));
	let main = output(&files, "out/main.luau");
	for want in [
		"type Anonymous_1 = { ",
		"local function use(d: Anonymous_1): ()\n",
		"type Anonymous_2 = { ",
		"local function make(n: number): Anonymous_2\n",
	] {
		assert!(main.contains(want), "missing {want:?} in:\n{main}");
	}
	assert!(main.len() < 10_000, "{} bytes of output:\n{main}", main.len());
}

#[test]
fn native_promises_compile_with_compiler_types() {
	assert_native_promises_compile(&Path::new(&fixture_project_dir()).join("node_modules/@rbxts/compiler-types"));
}

#[test]
fn native_promises_compile_with_the_aliased_package() {
	assert_native_promises_compile(&package_dir());
}

#[test]
fn in_memory_arity_rewrite_leaves_package_files_unchanged() {
	let types = package_dir().join("types");
	let mut checked = 0;
	for entry in fs::read_dir(&types).expect("the types directory reads") {
		let path = entry.expect("a directory entry").path();
		let text = fs::read_to_string(&path).expect("the declaration file reads");
		assert_eq!(
			rewrite_iterable_arity(&text),
			text,
			"{} still needs the in-memory arity rewrite",
			path.display()
		);
		checked += 1;
	}
	assert!(checked > 0, "no declaration files in {}", types.display());
}
