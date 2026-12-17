//! Sidecar diagnostics as structured `DiagnosticInfo`s with a location.

use std::collections::HashMap;
use std::sync::Arc;

use super::sidecar::{SessionsGuard, set_repo_sidecar_path, write_sidecar_plugin_fixture};
use super::sidecar_declaration::sidecar_declaration_config;
use super::sidecar_small::parse_source_file;
use super::{large_stack, write_project};
use crate::compile::{DiagnosticInfo, format_located_diagnostic, line_col_in};
use crate::incremental_manifest::normalize_source_file_path;
use crate::output::build_project_with_options;
use crate::project::ProjectOptions;
use crate::sidecar::sidecar_diagnostic_info;
use crate::source_trace::{DiagnosticTraces, SourceTraceMap};
use crate::transformer_host::{TransformerDiagnostic, TransformerRebase, TransformerResponse};

const FILE: &str = "/project/src/main.ts";

fn diagnostic(file: &str, start: i64, length: i64) -> TransformerDiagnostic {
	TransformerDiagnostic {
		category: "error".to_owned(),
		code: "2339".to_owned(),
		file: file.to_owned(),
		start: Some(start),
		length,
		message: "Property 'x' does not exist.".to_owned(),
	}
}

fn utf16_index(text: &str, needle: &str) -> i64 {
	let byte = text.find(needle).expect("needle");
	i64::try_from(text[..byte].encode_utf16().count()).expect("fits")
}

fn info(diagnostic: &TransformerDiagnostic, text: Option<&str>) -> DiagnosticInfo {
	let source = text.map(|text| parse_source_file(FILE, text));
	sidecar_diagnostic_info(
		diagnostic,
		source.as_deref(),
		&HashMap::new(),
		&DiagnosticTraces::default(),
	)
}

#[test]
fn sidecar_diagnostic_info_locates_ascii_text() {
	let text = "const a = 1;\nconst value = a.x;\n";
	let got = info(&diagnostic(FILE, utf16_index(text, "x;"), 1), Some(text));
	let offset = text.find("x;").expect("x");
	assert_eq!(
		got,
		DiagnosticInfo {
			code: "TS2339".to_owned(),
			message: "Property 'x' does not exist.".to_owned(),
			file_name: FILE.to_owned(),
			offset,
			len: 1,
			line: 2,
			col: 17,
			..DiagnosticInfo::default()
		}
	);
}

#[test]
fn sidecar_diagnostic_info_converts_utf16_offsets_to_bytes() {
	let text = "const s = \"é😀\";\nconst value = a.missing;\n";
	let start = utf16_index(text, "missing");
	let got = info(&diagnostic(FILE, start, 7), Some(text));
	let offset = text.find("missing").expect("missing");
	assert_ne!(usize::try_from(start).expect("fits"), offset);
	assert_eq!((got.offset, got.len), (offset, 7));
	assert_eq!((got.line, got.col), line_col_in(text, offset));
	assert_eq!(&text[got.offset..got.offset + got.len], "missing");
}

#[test]
fn sidecar_diagnostic_info_spans_non_ascii_text() {
	let text = "const s = \"é😀\";\n";
	let start = utf16_index(text, "\"é");
	let got = info(&diagnostic(FILE, start, 4), Some(text));
	assert_eq!(&text[got.offset..got.offset + got.len], "\"é😀");
}

#[test]
fn sidecar_diagnostic_info_without_file_has_no_location() {
	let got = info(&diagnostic("", 4, 2), Some("const a = 1;\n"));
	assert_eq!(
		got,
		DiagnosticInfo {
			code: "TS2339".to_owned(),
			message: "Property 'x' does not exist.".to_owned(),
			..DiagnosticInfo::default()
		}
	);
}

#[test]
fn sidecar_diagnostic_info_keeps_file_without_start() {
	let text = "const a = 1;\n";
	for start in [-1, i64::MIN] {
		let got = info(&diagnostic(FILE, start, 2), Some(text));
		assert_eq!(got.file_name, FILE);
		assert_eq!((got.offset, got.len, got.line, got.col), (0, 0, 0, 0));
	}
}

#[test]
fn sidecar_response_without_start_has_no_start() {
	let response = TransformerResponse::from_json(
		r#"{"diagnostics":[{"category":"error","code":"1","file":"/project/src/main.ts","message":"m"},{"category":"error","code":"1","file":"/project/src/main.ts","start":0,"length":2,"message":"m"}]}"#,
	)
	.expect("decodes");
	assert_eq!(response.diagnostics[0].start, None);
	assert_eq!(response.diagnostics[1].start, Some(0));
}

#[test]
fn sidecar_diagnostic_info_without_start_key_has_no_span() {
	let mut file_level = diagnostic(FILE, 0, 0);
	file_level.start = None;
	let got = info(&file_level, Some("const a = 1;\n"));
	assert_eq!(got.file_name, FILE);
	assert_eq!((got.offset, got.len, got.line, got.col), (0, 0, 0, 0));
}

#[test]
fn sidecar_diagnostic_info_drops_span_past_end_or_inside_pair() {
	let text = "const s = \"😀\";\n";
	let units = utf16_index(text, "\n") + 1;
	let inside_pair = utf16_index(text, "😀") + 1;
	for start in [units + 1, inside_pair] {
		let got = info(&diagnostic(FILE, start, 1), Some(text));
		assert_eq!(got.file_name, FILE);
		assert_eq!((got.offset, got.len, got.line, got.col), (0, 0, 0, 0), "start {start}");
	}
}

#[test]
fn sidecar_diagnostic_info_clamps_length_to_text() {
	let text = "const a = 1;";
	let got = info(&diagnostic(FILE, 6, 1000), Some(text));
	assert_eq!((got.offset, got.len), (6, text.len() - 6));
}

#[test]
fn sidecar_diagnostic_info_rounds_end_inside_pair_up() {
	let text = "a😀b;\nconst c = 1;\n";
	let got = info(&diagnostic(FILE, 0, 2), Some(text));
	assert_eq!(&text[got.offset..got.offset + got.len], "a😀");
}

#[test]
fn sidecar_diagnostic_info_keeps_file_outside_program() {
	let got = info(&diagnostic("/elsewhere/a.ts", 3, 1), None);
	assert_eq!(got.file_name, "/elsewhere/a.ts");
	assert_eq!((got.offset, got.len, got.line, got.col), (0, 0, 0, 0));
}

#[test]
fn sidecar_diagnostic_info_skips_span_of_rebased_file() {
	let text = "const a = 1;\nconst b = 2;\n";
	let source = parse_source_file(FILE, text);
	let mut rebases = HashMap::new();
	rebases.insert(
		normalize_source_file_path(FILE),
		Arc::new(TransformerRebase {
			text: text.to_owned(),
			ranges: Vec::new(),
		}),
	);
	let got = sidecar_diagnostic_info(
		&diagnostic(FILE, 13, 5),
		Some(&source),
		&rebases,
		&DiagnosticTraces::default(),
	);
	assert_eq!(got.file_name, FILE);
	assert_eq!((got.offset, got.len, got.line, got.col), (0, 0, 0, 0));
}

fn traced(authored: &str, mappings: &[(u32, u32, u32, u32)]) -> DiagnosticTraces {
	let mut traces = DiagnosticTraces::default();
	traces.0.insert(
		normalize_source_file_path(FILE),
		Arc::new(SourceTraceMap::for_test(FILE, authored, mappings)),
	);
	traces
}

#[test]
fn sidecar_diagnostic_info_remaps_through_incoming_traces() {
	let generated = "const a = 1;\nconst value = a.x;\n";
	let authored = "// header\n\nconst value = a.x;\n";
	let source = parse_source_file(FILE, generated);
	let traces = traced(authored, &[(0, 0, 0, 0), (1, 0, 2, 0)]);
	let got = sidecar_diagnostic_info(
		&diagnostic(FILE, utf16_index(generated, "value"), 5),
		Some(&source),
		&HashMap::new(),
		&traces,
	);
	let offset = authored.find("const value").expect("const");
	assert_eq!(got.file_name, FILE);
	assert_eq!((got.offset, got.len, got.line, got.col), (offset, 5, 3, 1));
}

#[test]
fn sidecar_diagnostic_info_drops_span_it_cannot_remap() {
	let generated = "const a = 1;\nconst value = a.x;\n";
	let source = parse_source_file(FILE, generated);
	let traces = traced("const value = a.x;\n", &[(1, 0, 0, 0)]);
	let got = sidecar_diagnostic_info(&diagnostic(FILE, 6, 1), Some(&source), &HashMap::new(), &traces);
	assert_eq!(got.file_name, FILE);
	assert_eq!((got.offset, got.len, got.line, got.col), (0, 0, 0, 0));
}

#[test]
fn sidecar_diagnostic_info_keeps_string_codes_and_warnings() {
	let mut warning = diagnostic("", -1, 0);
	warning.category = "Warning".to_owned();
	warning.code = "transformer-not-found".to_owned();
	let got = info(&warning, None);
	assert!(got.warning);
	assert_eq!(got.code, "transformer-not-found");
}

const LOCATED_DIAGNOSTIC_PLUGIN: &str = r#"const ts = require("typescript");

module.exports = function () {
	return (context) => (sourceFile) => {
		const start = sourceFile.text.indexOf("missing");
		if (start >= 0) {
			context.addDiagnostic({
				category: ts.DiagnosticCategory.Error,
				code: 9001,
				file: sourceFile,
				start,
				length: "missing".length,
				messageText: "located plugin diagnostic",
			});
		}
		return sourceFile;
	};
};
"#;

/// A plugin diagnostic with a span reaches the failure with its file, line, column and length.
#[test]
fn sidecar_plugin_diagnostic_has_location() {
	set_repo_sidecar_path();
	let _sessions = SessionsGuard::new();
	let temp = write_project("@scope/located-diagnostic-fixture", "");
	let dir = temp.dir();
	write_sidecar_plugin_fixture(
		&dir,
		"",
		&sidecar_declaration_config(r#"[{ "transform": "./plugins/located.js" }]"#),
	);
	temp.write("plugins/located.js", LOCATED_DIAGNOSTIC_PLUGIN);
	let text = "export const s = \"é😀\";\nexport const missing = 1;\n";
	temp.write("src/main.ts", text);
	let failure = large_stack(|| build_project_with_options(&dir, &ProjectOptions::default()))
		.expect_err("the plugin diagnostic fails the build");
	let diagnostic = failure
		.failure
		.diagnostics
		.iter()
		.find(|diagnostic| diagnostic.message == "located plugin diagnostic")
		.unwrap_or_else(|| panic!("no plugin diagnostic: {:?}", failure.failure.diagnostics));
	let offset = text.find("missing").expect("missing");
	assert!(
		diagnostic.file_name.replace('\\', "/").ends_with("src/main.ts"),
		"file: {}",
		diagnostic.file_name
	);
	assert_eq!(diagnostic.code, "TS9001");
	assert_eq!((diagnostic.offset, diagnostic.len), (offset, "missing".len()));
	assert_eq!((diagnostic.line, diagnostic.col), (2, 14));
}

#[test]
fn format_located_diagnostic_names_file_and_span() {
	let mut info = DiagnosticInfo {
		message: "m".to_owned(),
		..DiagnosticInfo::default()
	};
	assert_eq!(format_located_diagnostic(&info), "m");
	info.file_name = "src/main.ts".to_owned();
	let file = rotor_support::gopath::from_slash("src/main.ts");
	assert_eq!(format_located_diagnostic(&info), format!("{file}: m"));
	(info.line, info.col) = (2, 5);
	assert_eq!(format_located_diagnostic(&info), format!("{file}:2:5: m"));
}
