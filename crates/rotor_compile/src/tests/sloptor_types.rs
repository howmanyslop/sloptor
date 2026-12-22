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

/// The output of `source` in one type mode with `compiler_types` as `@rbxts/compiler-types`.
fn compile_types(source: &str, compiler_types: &Path, mode: &str) -> String {
	let temp = Temp::new();
	copy_dir(Path::new(&testdata("sloptor_types_model")), &temp.join(""));
	copy_dir(compiler_types, &temp.join("node_modules/@rbxts/compiler-types"));
	copy_dir(
		&Path::new(&fixture_project_dir()).join("node_modules/@rbxts/types"),
		&temp.join("node_modules/@rbxts/types"),
	);
	temp.write("src/main.ts", source);
	temp.write("rotor.toml", format!("{mode} = true\n"));
	let files = expect_compiled(large_stack(|| compile_project(&temp.dir())));
	output(&files, "out/main.luau")
}

/// `packages/sloptor-types` adds a dispose member to `Instance` and `RBXScriptConnection`; the
/// type modes must not depend on it.
#[test]
fn type_modes_agree_between_types_packages() {
	let source = "//!native\n\
		interface Rig extends Folder {\n\tExtra: number;\n}\n\
		interface OmitRig extends Omit<Folder, \"Name\"> {\n\tExtra: number;\n}\n\
		interface Link extends RBXScriptConnection {\n\tLabel: string;\n}\n\
		interface Callable {\n\t(x: number): number;\n\ttag: number;\n}\n\
		interface Empty {}\n\
		interface Plain {\n\ta: number;\n}\n\
		interface Group extends CollisionGroupInfo {\n\tretries: number;\n}\n\
		export function rig(value: Rig, link?: Link): number {\n\treturn link ? 0 : value.Extra;\n}\n\
		export function mapped(value: OmitRig, other: Readonly<Rig>): number {\n\treturn value.Extra + other.Extra;\n}\n\
		export function iterable(value: IterableFunction<number>): number {\n\treturn value();\n}\n\
		export function callable(value: Callable): number {\n\treturn value(1) + value.tag;\n}\n\
		export function objects(a: object, b: defined, c: Empty, d: Object): boolean {\n\treturn a === b && c === d;\n}\n\
		export function plain(a: Plain, b: Group, c: Array<Rig>, d: object & Plain): number {\n\
		\treturn a.a + b.retries + c.size() + d.a;\n}\n";
	let compiler_types = Path::new(&fixture_project_dir()).join("node_modules/@rbxts/compiler-types");
	for (mode, expected) in [
		(
			"nativeTypes",
			[
				"local function rig(value, link): number\n",
				"local function mapped(value, other): number\n",
				"local function iterable(value: () -> number): number\n",
				"local function callable(value): number\n",
				"local function objects(a, b, c, d): boolean\n",
				"local function plain(a: Plain, b: Group, c: { any }, d: Plain): number\n",
			],
		),
		(
			"luauTypes",
			[
				"local function rig(value: Rig, link: Link?): number\n",
				"local function mapped(value: OmitRig, other: any): number\n",
				"local function iterable(value: IterableFunction<number>): number\n",
				"local function callable(value: Callable): number\n",
				"local function objects(a: any, b: defined, c: Empty, d: any): boolean\n",
				"local function plain(a: Plain, b: Group, c: { Rig }, d: Plain): number\n",
			],
		),
	] {
		let original = compile_types(source, &compiler_types, mode);
		let sloptor = compile_types(source, &package_dir(), mode);
		assert_eq!(original, sloptor, "{mode} depends on the types package");
		for line in expected {
			assert!(original.contains(line), "{mode}: missing {line:?} in:\n{original}");
		}
		for name in ["Rig", "OmitRig", "Link", "Callable", "Empty"] {
			let statement = original.contains(&format!("type {name} = "));
			assert_eq!(statement, mode == "luauTypes", "{mode}: {name} in:\n{original}");
			assert!(
				!statement || original.contains(&format!("type {name} = any\n")),
				"{mode}: {name} in:\n{original}"
			);
		}
	}
}

/// `Disposable` has only a symbol key, and an Instance satisfies it.
#[test]
fn disposable_parameters_accept_instances() {
	let source = "//!native\nexport function dispose(value: Disposable, other: Disposable & { a: number }): number {\n\
		\treturn value === other ? 0 : other.a;\n}\n";
	let native = compile_types(source, &package_dir(), "nativeTypes");
	assert!(
		native.contains("local function dispose(value, other: { a: number }): number\n"),
		"{native}"
	);
	let luau = compile_types(source, &package_dir(), "luauTypes");
	assert!(
		luau.contains("type Disposable = any\n")
			&& luau.contains("local function dispose(value: Disposable, other: { a: number }): number\n"),
		"{luau}"
	);
}
