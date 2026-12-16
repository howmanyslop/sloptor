//! Not a Go test file: the alias walk behind `incrementalPathEncoder`, which reverses package
//! links to the spellings the incremental manifest persists.

use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use rustc_hash::FxHashMap;

use crate::incremental_manifest::normalize_source_file_path;
use crate::incremental_paths::alias_spellings;

/// Alias keys added to every walk. The walk's depth bound is the number of alias keys, and real
/// programs have many.
const UNRELATED_ALIAS_KEYS: usize = 40;

fn spellings(pairs: &[(&str, &str)], name: &str) -> Vec<String> {
	walk(pairs, name, normalize_source_file_path)
}

/// Runs the walk on a thread so a walk that never ends fails instead of hanging the suite.
fn walk(pairs: &[(&str, &str)], name: &str, canonical: fn(&str) -> String) -> Vec<String> {
	let unrelated = (0..UNRELATED_ALIAS_KEYS).map(|index| {
		(
			format!("/unrelated/real/file{index}.ts"),
			format!("/unrelated/link/file{index}.ts"),
		)
	});
	let mut aliases: FxHashMap<String, Vec<String>> = FxHashMap::default();
	for (real, link) in pairs
		.iter()
		.map(|(real, link)| ((*real).to_owned(), (*link).to_owned()))
		.chain(unrelated)
	{
		aliases
			.entry(canonical(&real))
			.or_default()
			.push(normalize_source_file_path(&link));
	}
	let name = name.to_owned();
	let (send, receive) = mpsc::channel();
	thread::spawn(move || {
		let _ = send.send(alias_spellings(&aliases, &canonical, &name));
	});
	receive
		.recv_timeout(Duration::from_secs(10))
		.expect("the alias walk ends")
}

fn normalized(paths: &[&str]) -> Vec<String> {
	paths.iter().map(|path| normalize_source_file_path(path)).collect()
}

#[test]
fn alias_spellings_reverse_pnpm_store_links() {
	let store = "/repo/node_modules/.pnpm/@rbxts+lib@1.0.0/node_modules/@rbxts/lib";
	let pairs = [
		(store, "/repo/app/node_modules/@rbxts/lib"),
		(store, "/repo/node_modules/@rbxts/lib"),
	];
	assert_eq!(
		spellings(&pairs, &format!("{store}/out/index.d.ts")),
		normalized(&[
			"/repo/app/node_modules/@rbxts/lib/out/index.d.ts",
			"/repo/node_modules/@rbxts/lib/out/index.d.ts",
		]),
	);
}

#[test]
fn alias_spellings_map_a_link_inside_its_target_once() {
	let pairs = [("/repo/core", "/repo/core/consumer/node_modules/@repro/core")];
	assert_eq!(
		spellings(&pairs, "/repo/core/src/index.ts"),
		normalized(&["/repo/core/consumer/node_modules/@repro/core/src/index.ts"]),
	);
}

#[test]
fn alias_spellings_end_for_two_links_inside_their_target() {
	let pairs = [
		("/repo/core", "/repo/core/consumer/node_modules/@repro/core"),
		("/repo/core", "/repo/core/consumer/node_modules/@repro/core-alias-1"),
	];
	assert_eq!(
		spellings(&pairs, "/repo/core/src/index.ts"),
		normalized(&[
			"/repo/core/consumer/node_modules/@repro/core/src/index.ts",
			"/repo/core/consumer/node_modules/@repro/core-alias-1/src/index.ts",
			"/repo/core/consumer/node_modules/@repro/core-alias-1/consumer/node_modules/@repro/core/src/index.ts",
			"/repo/core/consumer/node_modules/@repro/core/consumer/node_modules/@repro/core-alias-1/src/index.ts",
		]),
	);
}

#[test]
fn alias_spellings_end_for_inner_links_of_nested_targets() {
	let pairs = [
		("/repo/core", "/repo/core/consumer/node_modules/@repro/core"),
		("/repo/core", "/repo/core/consumer/node_modules/@repro/core-alias-1"),
		(
			"/repo/core/consumer",
			"/repo/core/consumer/node_modules/@repro/consumer",
		),
	];
	let found = spellings(&pairs, "/repo/core/src/index.ts");
	assert_eq!(
		found[..2],
		normalized(&[
			"/repo/core/consumer/node_modules/@repro/core/src/index.ts",
			"/repo/core/consumer/node_modules/@repro/core-alias-1/src/index.ts",
		]),
	);
	assert_eq!(found.len(), 10);
}

#[test]
fn alias_spellings_end_for_a_package_cycle() {
	let pairs = [
		("/repo/a", "/repo/b/node_modules/a"),
		("/repo/a", "/repo/b/node_modules/a2"),
		("/repo/b", "/repo/a/node_modules/b"),
		("/repo/b", "/repo/a/node_modules/b2"),
	];
	let found = spellings(&pairs, "/repo/a/src/index.ts");
	assert_eq!(
		found[..2],
		normalized(&[
			"/repo/b/node_modules/a/src/index.ts",
			"/repo/b/node_modules/a2/src/index.ts"
		]),
	);
	assert_eq!(found.len(), 14);
}

#[test]
fn alias_spellings_end_for_links_inside_a_root_target() {
	let roots: &[&str] = if cfg!(windows) { &["/", "d:/"] } else { &["/"] };
	for root in roots {
		let first = format!("{root}a/node_modules/x");
		let second = format!("{root}a/node_modules/y");
		let pairs = [(*root, first.as_str()), (*root, second.as_str())];
		assert_eq!(
			spellings(&pairs, &format!("{root}src/index.ts")),
			normalized(&[
				&format!("{root}a/node_modules/x/src/index.ts"),
				&format!("{root}a/node_modules/y/src/index.ts"),
				&format!("{root}a/node_modules/y/a/node_modules/x/src/index.ts"),
				&format!("{root}a/node_modules/x/a/node_modules/y/src/index.ts"),
			]),
		);
	}
}

#[test]
fn alias_spellings_map_an_outer_link_after_an_inner_link() {
	let pairs = [
		("/repo/core", "/repo/core/consumer/node_modules/@repro/core"),
		("/repo/core", "/repo/app/node_modules/@repro/core"),
	];
	assert_eq!(
		spellings(&pairs, "/repo/core/src/index.ts"),
		normalized(&[
			"/repo/core/consumer/node_modules/@repro/core/src/index.ts",
			"/repo/app/node_modules/@repro/core/src/index.ts",
			"/repo/app/node_modules/@repro/core/consumer/node_modules/@repro/core/src/index.ts",
		]),
	);
}

#[test]
fn alias_spellings_follow_a_link_once_in_any_case() {
	fn lowercase(path: &str) -> String {
		normalize_source_file_path(path).to_lowercase()
	}
	let pairs = [
		("/Repo/Core", "/repo/core/consumer/node_modules/@repro/core"),
		("/repo/core", "/Repo/Core/Consumer/node_modules/@repro/Core"),
	];
	assert_eq!(
		walk(&pairs, "/REPO/core/src/index.ts", lowercase),
		normalized(&[
			"/repo/core/consumer/node_modules/@repro/core/src/index.ts",
			"/Repo/Core/Consumer/node_modules/@repro/Core/src/index.ts",
		]),
	);
}
