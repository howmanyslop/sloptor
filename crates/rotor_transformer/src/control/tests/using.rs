//! `using` and `await using` declarations: rotor rejects each declaration list with one
//! `rotorNotYetSupported` diagnostic instead of compiling it without dispose calls.

use super::transform_expecting_diagnostics;

fn codes_and_messages(rel_path: &str) -> Vec<(&'static str, String)> {
	transform_expecting_diagnostics("using", rel_path)
		.into_iter()
		.map(|diagnostic| (diagnostic.code, diagnostic.message))
		.collect()
}

fn assert_not_yet_supported(rel_path: &str, what: &str) {
	assert_eq!(
		codes_and_messages(rel_path),
		[("rotorNotYetSupported", format!("rotor: {what} not yet supported"))],
		"{rel_path}"
	);
}

#[test]
fn using_statement_is_not_yet_supported() {
	assert_not_yet_supported("src/statement.ts", "`using` declarations");
}

#[test]
fn await_using_statement_is_not_yet_supported() {
	assert_not_yet_supported("src/awaitstatement.ts", "`await using` declarations");
}

#[test]
fn using_for_initializer_is_not_yet_supported() {
	assert_not_yet_supported("src/forinit.ts", "`using` declarations");
}

#[test]
fn await_using_for_initializer_is_not_yet_supported() {
	assert_not_yet_supported("src/awaitforinit.ts", "`await using` declarations");
}

#[test]
fn using_for_of_is_not_yet_supported() {
	assert_not_yet_supported("src/forof.ts", "`using` declarations");
}

#[test]
fn await_using_for_of_is_not_yet_supported() {
	assert_not_yet_supported("src/awaitforof.ts", "`await using` declarations");
}

#[test]
fn var_still_reports_no_var() {
	let codes: Vec<_> = codes_and_messages("src/var.ts")
		.into_iter()
		.map(|(code, _)| code)
		.collect();
	assert_eq!(codes, ["noVar"]);
}
