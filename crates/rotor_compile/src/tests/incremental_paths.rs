//! Not a Go test file: the alias walk behind `incrementalPathEncoder`, which reverses package
//! links to the spellings the incremental manifest persists.

use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use rustc_hash::FxHashMap;

use crate::incremental_manifest::normalize_source_file_path;
use crate::incremental_paths::alias_spellings;

/// Runs the walk on a thread so a walk that never ends fails instead of hanging the suite.
fn spellings(pairs: &[(&str, &str)], name: &str) -> Vec<String> {
	let mut aliases: FxHashMap<String, Vec<String>> = FxHashMap::default();
	for (real, link) in pairs {
		aliases
			.entry(normalize_source_file_path(real))
			.or_default()
			.push(normalize_source_file_path(link));
	}
	let name = name.to_owned();
	let (send, receive) = mpsc::channel();
	thread::spawn(move || {
		let _ = send.send(alias_spellings(&aliases, &normalize_source_file_path, &name));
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
