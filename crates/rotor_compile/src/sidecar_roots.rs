//! `sidecar_roots.go`: the root set an incremental round trip asks the worker for.
//!
//! The files being compiled, plus every file that can change the checker's answers about them
//! without being imported. TypeScript pulls each root's import closure in on its own, so a
//! per-file transformer sees the same answers it would in a full build.
//!
//! HAZARD: a transformer that enumerates `program.getSourceFiles()` sees fewer files than in a
//! full build. A round trip that compiles a glob origin, whose output can depend on files it
//! does not import, gets the full program; the other known plugins are all per-file.

use std::collections::HashSet;
use std::sync::Arc;

use rotor_support::gopath;
use rotor_tsrs::ast::{self, SourceFile};
use rotor_tsrs::{P, tspath};

use crate::compile::Error;
use crate::incremental_manifest::normalize_source_file_path;
use crate::project::Cancellation;
use crate::sidecar::SidecarCallStats;
use crate::transformer_host::{TransformerCall, TransformerHost, TransformerResponse};

/// `narrowedSidecarRoots`: empty for a full build, which leaves the worker's roots alone, and for
/// a call that compiles one of `glob_origins`, the normalized paths of the files that call
/// `addPathsGlob`.
pub(crate) fn narrowed_sidecar_roots(
	compile_files: &[P<SourceFile>],
	project_files: &[P<SourceFile>],
	glob_origins: &HashSet<String>,
) -> Vec<String> {
	if compile_files.is_empty()
		|| compile_files.len() >= project_files.len()
		|| !glob_origins.is_empty()
			&& compile_files
				.iter()
				.any(|file| glob_origins.contains(&normalize_source_file_path(file.file_name())))
	{
		return Vec::new();
	}
	let mut roots = Vec::with_capacity(compile_files.len());
	let mut seen = HashSet::with_capacity(compile_files.len());
	let mut add = |name: &str| {
		let path = gopath::from_slash(name).into_owned();
		if seen.insert(path.clone()) {
			roots.push(path);
		}
	};
	for file in compile_files {
		add(file.file_name());
	}
	for file in project_files {
		if contributes_ambient_declarations(*file) {
			add(file.file_name());
		}
	}
	roots
}

/// `contributesAmbientDeclarations`: a declaration file, a global script, or a module that opens
/// `declare global`.
pub(crate) fn contributes_ambient_declarations(source_file: P<SourceFile>) -> bool {
	if tspath::is_declaration_file_name(source_file.file_name()) {
		return true;
	}
	if !ast::is_external_module(source_file) {
		return true;
	}
	// A string-literal name augments a named module, which only an importer sees; an identifier
	// name is `global`.
	source_file
		.module_augmentations()
		.iter()
		.any(|augmentation| !ast::is_string_literal(*augmentation))
}

/// A host that hands each call the project's glob origins for
/// [`narrowed_sidecar_roots`].
pub(crate) struct GlobOriginTransformerHost<'a> {
	inner: &'a dyn TransformerHost,
	glob_origins: Arc<HashSet<String>>,
}

impl<'a> GlobOriginTransformerHost<'a> {
	pub(crate) const fn new(inner: &'a dyn TransformerHost, glob_origins: Arc<HashSet<String>>) -> Self {
		Self { inner, glob_origins }
	}
}

impl TransformerHost for GlobOriginTransformerHost<'_> {
	fn transform(
		&self,
		cancel: Option<&Cancellation>,
		call: TransformerCall,
	) -> Result<(TransformerResponse, SidecarCallStats), Error> {
		self.inner.transform(
			cancel,
			TransformerCall {
				glob_origins: Arc::clone(&self.glob_origins),
				..call
			},
		)
	}

	fn validate(
		&self,
		cancel: Option<&Cancellation>,
		dir: &str,
		config_path: &str,
	) -> Result<(TransformerResponse, SidecarCallStats), Error> {
		self.inner.validate(cancel, dir, config_path)
	}

	fn uses_subprocess_sidecar(&self) -> bool {
		self.inner.uses_subprocess_sidecar()
	}
}
