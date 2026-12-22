//! `nativeTypes` and `luauTypes` together: each `//!native` signature uses only type names that
//! the file declares, and declares one time.

use super::emit::require_clean;
use crate::sourcefile::transform_source_file;
use crate::tests::{render_list, repo_root, with_state};

/// `src/main.ts` rendered with the options as given, in a project that also holds `modules`.
fn render(main: &str, modules: &[(&str, &str)], native_types: bool, luau_types: bool) -> String {
	let directory = tempfile::tempdir().expect("a temporary directory");
	let root = rotor_support::fsutil::real_path(directory.path()).expect("the directory resolves");
	let type_roots = rotor_support::fsutil::real_path(repo_root().join("testdata/diff/project/node_modules/@rbxts"))
		.expect("the type roots exist");
	let tsconfig = format!(
		r#"{{
	"compilerOptions": {{
		"module": "commonjs",
		"moduleResolution": "Node",
		"noLib": true,
		"moduleDetection": "force",
		"strict": true,
		"target": "ESNext",
		"typeRoots": ["{}"],
		"rootDir": "src"
	}},
	"include": ["src"]
}}"#,
		type_roots.to_string_lossy().replace('\\', "/")
	);
	std::fs::write(root.join("tsconfig.json"), tsconfig).expect("the tsconfig writes");
	std::fs::create_dir(root.join("src")).expect("the source directory");
	for (name, source) in modules.iter().chain(&[("main.ts", main)]) {
		std::fs::write(root.join("src").join(name), source).expect("the source writes");
	}
	with_state(&root, "src/main.ts", |state| {
		state.native_types = native_types;
		state.luau_types = luau_types;
		let statements = transform_source_file(state);
		let diagnostics = state.diags.flush();
		assert!(diagnostics.is_empty(), "unexpected diagnostics: {diagnostics:?}");
		render_list(state, statements)
	})
}

/// Both options on: the lines that declare a type or a function, and the annotated locals. The
/// whole file must analyze clean.
fn render_types(main: &str, modules: &[(&str, &str)]) -> Vec<String> {
	let rendered = render(main, modules, true, true);
	require_clean(&rendered);
	rendered
		.lines()
		.filter(|line| {
			["type ", "export type ", "local function "]
				.iter()
				.any(|prefix| line.starts_with(prefix))
				|| (line.starts_with("local ") && line.contains(": "))
				|| line.starts_with("-- luauTypes")
		})
		.map(str::to_owned)
		.collect()
}

const DEP: (&str, &str) = ("dep.ts", "export interface Shallow {\n\tshallow: number;\n}\n");

const ISSUE: &str = r#"//!native
import type { Shallow } from "./dep";

type List<T> = { value: T; next?: List<T> };

export function first(list: List<number>): number {
	return list.value;
}

export function use(x: Shallow): void {
	print(x);
}
"#;

#[test]
fn native_luau_declares_imported_and_recursive_aliases() {
	assert_eq!(
		render_types(ISSUE, &[DEP]),
		[
			"type Anonymous_1 = { value: number, next: Anonymous_1? }",
			"type Shallow = { shallow: number }",
			"type List<T> = { value: T, next: List<T>? }",
			"local function first(list: Anonymous_1): number",
			"local function use(x: Shallow): ()",
		]
	);
}

/// The output with one of the options on, as it was before both together were fixed.
#[test]
fn native_luau_single_options_keep_their_output() {
	let native = render(ISSUE, &[DEP], true, false);
	assert!(
		native.contains(
			"type Anonymous_1 = { value: number, next: Anonymous_1? }\ntype Shallow = { shallow: number }\nlocal function first(list: Anonymous_1): number\n"
		),
		"{native}"
	);
	let luau = render(ISSUE, &[DEP], false, true);
	assert!(
		luau.contains(
			"type Shallow = { shallow: number }\ntype List<T> = { value: T, next: List<T>? }\nlocal function first(list: List<number>): number\n"
		),
		"{luau}"
	);
}

/// The declaration of `luauTypes` stands for both, under its name, also where the native policy
/// rebuilt the type around the reference and where generics carry arguments.
#[test]
fn native_luau_declares_a_shared_type_once() {
	let modules = [(
		"dep.ts",
		"export interface Shape {\n\tsize: number;\n}\nexport interface Box<T> {\n\titem: T;\n}\n",
	)];
	let main = r#"//!native
import type { Shape as Local, Box as Container } from "./dep";

export function before(x: Local, y: { readonly a: Local | string; readonly b: Container<Local> }): Local {
	return x;
}

let shape: Local;
let box: Container<number>;

export function after(x: Local, y: Container<number>, z?: Local): Array<Local | number> {
	shape = x;
	box = y;
	print(z);
	return [shape, box.item];
}
"#;
	assert_eq!(
		render_types(main, &modules),
		[
			"type Local = { size: number }",
			"type Container<T> = { item: T }",
			"local function before(x: Local, y: { a: string | Local, b: Container<Local> }): Local",
			"local shape: Local",
			"local box: Container<number>",
			"local function after(x: Local, y: Container<number>, z: Local?): { number | Local }",
		]
	);
}

const SAME_NAMES: [(&str, &str); 2] = [
	("a.ts", "export interface Foo {\n\ta: number;\n}\n"),
	("b.ts", "export interface Foo {\n\tb: number;\n}\n"),
];

#[test]
fn native_luau_separates_imported_interfaces_with_one_name() {
	let main = r#"//!native
import type { Foo } from "./a";
import type { Foo as Other } from "./b";

export function both(x: Other, y: Foo): void {
	print(x, y);
}
"#;
	assert_eq!(
		render_types(main, &SAME_NAMES),
		[
			"type Foo = { b: number }",
			"type Foo_2 = { a: number }",
			"local function both(x: Foo, y: Foo_2): ()",
		]
	);
}

/// One `Foo` is only in a signature, the other only on a local: the local keeps its name in
/// either order.
#[test]
fn native_luau_separates_a_signature_type_from_a_local_type() {
	let imports = "//!native\nimport type { Foo } from \"./a\";\nimport type { Foo as Other } from \"./b\";\n";
	let local = "let foo: Foo;\nexport function set(): void {\n\tfoo = { a: 1 };\n\tprint(foo);\n}\n";
	let signature = "export function use(x: Other): void {\n\tprint(x);\n}\n";
	for body in [format!("{local}{signature}"), format!("{signature}{local}")] {
		let mut lines = render_types(&format!("{imports}{body}"), &SAME_NAMES);
		lines.sort_unstable();
		assert_eq!(
			lines,
			[
				"local foo: Foo",
				"local function set(): ()",
				"local function use(x: Foo_2): ()",
				"type Foo = { a: number }",
				"type Foo_2 = { b: number }",
			]
		);
	}
}

const LIST: &str = "type List<T> = { value: T; next?: List<T> };\n";

#[test]
fn native_luau_keeps_the_files_own_anonymous_name() {
	let own = "export interface Anonymous_1 {\n\town: string;\n}\n";
	let functions = "export function first(list: List<number>, x: Anonymous_1): number {\n\treturn list.value;\n}\n";
	for main in [
		format!("//!native\n{LIST}{own}{functions}"),
		format!("//!native\n{LIST}{functions}{own}"),
	] {
		let mut lines = render_types(&main, &[]);
		lines.sort_unstable();
		assert_eq!(
			lines,
			[
				"export type Anonymous_1 = { own: string }",
				"local function first(list: Anonymous_1_2, x: Anonymous_1): number",
				"type Anonymous_1_2 = { value: number, next: Anonymous_1_2? }",
				"type List<T> = { value: T, next: List<T>? }",
			]
		);
	}
}

/// Both builders number their recursive types from one, and `typeof node` is in both.
#[test]
fn native_luau_separates_recursive_types_of_both_builders() {
	let main = format!(
		r"//!native
{LIST}declare const node: {{ readonly id: number; readonly parent?: typeof node }};

export function first(list: List<number>, x: typeof node): number {{
	return list.value + x.id;
}}

export interface Holder {{
	item: typeof node;
}}
"
	);
	let lines = render_types(&main, &[]);
	assert_eq!(
		lines,
		[
			"type Anonymous_1 = { read id: number, read parent: Anonymous_1? }",
			"type Anonymous_2 = { value: number, next: Anonymous_2? }",
			"type List<T> = { value: T, next: List<T>? }",
			"local function first(list: Anonymous_2, x: Anonymous_1): number",
			"export type Holder = { item: Anonymous_1 }",
		]
	);
}

/// A generic of a method hides an alias with its name, so the alias's new name must not reach it.
#[test]
fn native_luau_keeps_generics_that_hide_a_renamed_alias() {
	let modules = [
		(
			"a.ts",
			"export interface Foo {\n\ta: number;\n}\nexport interface Maker {\n\tmake: <Foo>(x: Foo) => Foo;\n}\n",
		),
		SAME_NAMES[1],
	];
	let main = r#"//!native
import type { Foo, Maker } from "./a";
import type { Foo as Other } from "./b";

let other: Other;
let foo: Foo;

export function use(x: Other, y: Foo, z: { readonly m: Maker["make"] }): void {
	other = x;
	foo = y;
	print(other, foo, z);
}
"#;
	let lines = render_types(main, &modules);
	assert!(
		lines.contains(&"local function use(x: Other, y: Foo, z: { m: <Foo>(x: Foo) -> Foo }): ()".to_owned()),
		"{lines:#?}"
	);
}

/// An alias of an alias is declared too, without an export marker or a fidelity comment.
#[test]
fn native_luau_declares_the_aliases_an_alias_uses() {
	let modules = [(
		"dep.ts",
		"export interface Leaf {\n\tid: number;\n}\nexport interface Tree {\n\tleaves: Array<Leaf>;\n\tflags: { [K in \"a\"]?: boolean };\n}\n",
	)];
	let main = r#"//!native
import type { Tree } from "./dep";

export type { Tree };
export function use(x: Tree): void {
	print(x);
}
"#;
	assert_eq!(
		render_types(main, &modules),
		[
			"type Tree = { leaves: { Leaf }, flags: { a: boolean? } }",
			"type Leaf = { id: number }",
			"local function use(x: Tree): ()",
		]
	);
}

/// The policy drops the annotation of a mixed union, so nothing uses `Shallow` and it stays
/// undeclared, as before.
#[test]
fn native_luau_leaves_unused_aliases_out() {
	let main = r#"//!native
import type { Shallow } from "./dep";

export function use(x: Shallow | string): void {
	print(x);
}
"#;
	assert_eq!(render_types(main, &[DEP]), ["local function use(x): ()"]);
}
