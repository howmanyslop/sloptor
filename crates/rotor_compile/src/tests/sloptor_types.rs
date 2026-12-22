//! `packages/sloptor-types` installed as `@rbxts/compiler-types`, the way the npm alias installs
//! it: the `using` declarations and the iteration arity come from the files on disk.

use std::fs;
use std::path::Path;

use super::{Temp, copy_dir, expect_compiled, fixture_project_dir, large_stack, output, repo_root, testdata};
use crate::project::compile_project;
use crate::sanitize::rewrite_iterable_arity;

fn package_dir() -> std::path::PathBuf {
	repo_root().join("packages/sloptor-types")
}

#[test]
fn aliased_package_type_checks_using_and_spreads() {
	let temp = Temp::new();
	copy_dir(Path::new(&testdata("sloptor_types_model")), &temp.join(""));
	copy_dir(&package_dir(), &temp.join("node_modules/@rbxts/compiler-types"));
	copy_dir(
		&Path::new(&fixture_project_dir()).join("node_modules/@rbxts/types"),
		&temp.join("node_modules/@rbxts/types"),
	);

	let files = expect_compiled(large_stack(|| compile_project(&temp.dir())));
	assert!(files.contains_key("out/main.luau"), "no output: {:?}", files.keys());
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
