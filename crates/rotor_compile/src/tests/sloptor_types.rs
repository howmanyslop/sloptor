//! `packages/sloptor-types` installed as `@rbxts/compiler-types`, the way the npm alias installs
//! it: the `using` declarations and the iteration arity come from the files on disk.

use std::fs;
use std::path::Path;

use super::{Temp, copy_dir, expect_compiled, fixture_project_dir, large_stack, repo_root, testdata};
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
