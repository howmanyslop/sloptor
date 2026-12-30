//! The `luauTypes` helper module of a package: one module in the root of `outDir` that exports
//! every prelude type function, and the `require` that binds it in a file that uses one.
//!
//! A game maps the folders of `outDir` to different services, so one module is not at the same
//! relative path from each file there; game and model projects declare the prelude in each file.

use rotor_luau::TypeFunctionDeclaration;
use rotor_luau::render::{RenderError, render_ast};
use rotor_support::gopath::{self, RelError};

use super::luautypes::{AliasPlacement, Builder, EntryId};
use super::luautypes_typefunction_prelude::{LUAU_TYPES_PRELUDE_NAMES, luau_types_prelude};
use crate::prelude::*;
use crate::sourcefile::header_comment;
use crate::state::ProjectType;

/// The name of the helper module, without its extension, and of the local that binds it in a file.
pub const LUAU_TYPES_HELPER_MODULE: &str = "__luauTypes";

/// The names of an `init` file, without the extension. In one, `./` of a string `require` is the
/// folder that holds the folder of the file.
const INIT_NAMES: &[&str] = &["init", "init.server", "init.client"];

/// Whether this file reads the prelude type functions from the helper module.
pub fn uses_helper_module(state: &State<'_>) -> bool {
	state.luau_types && state.project_type == Some(ProjectType::Package) && state.rojo.is_some()
}

/// The text of the helper module: every prelude type function, exported under its TypeScript
/// name. It is the same for every project.
///
/// # Errors
///
/// When a type function does not render.
pub fn luau_types_helper_module_source() -> Result<String, RenderError> {
	let mut ast = Ast::new();
	let statements = ast.new_list();
	let header = ast.comment(header_comment());
	ast.list_push(statements, header);
	for name in LUAU_TYPES_PRELUDE_NAMES {
		let declaration = luau_types_prelude(&mut ast, name, name);
		if let Some(payload) = ast.get_mut::<TypeFunctionDeclaration>(declaration) {
			payload.export = true;
		}
		ast.list_push(statements, declaration);
	}
	let exports = ast.new_list();
	let exports = ast.map(exports);
	let ret = ast.return_statement(exports);
	ast.list_push(statements, ret);
	render_ast(&ast, statements)
}

impl Builder<'_, '_> {
	/// `Name<arguments>` for the alias of `entry`, read through the helper module's local when the
	/// alias is declared there.
	pub fn entry_reference(&mut self, entry: EntryId, arguments: Option<List<element::TypeNode>>) -> NodeId {
		let (name, placement) = {
			let data = self.b().entry(entry);
			(data.name.clone(), data.placement)
		};
		if placement == AliasPlacement::HelperModule {
			self.s.slices.luau_types.requires_helper_module = true;
			return self
				.ast()
				.type_qualified_reference(LUAU_TYPES_HELPER_MODULE, name, arguments);
		}
		self.ast().type_reference(name, arguments)
	}
}

/// `local __luauTypes = require("<path>")` when a type of this file reads the helper module.
pub fn helper_module_import(state: &mut State<'_>) -> Option<NodeId> {
	if !state.slices.luau_types.requires_helper_module {
		return None;
	}
	let out_dir = &state.rojo?.path_translator.out_dir;
	let path = match helper_module_require_path(out_dir, &state.source_out_path) {
		Ok(path) => path,
		Err(error) => {
			state.ice(format!("transformer: helperModuleImport: {error}"));
			return None;
		}
	};
	let local = state.ast.id(LUAU_TYPES_HELPER_MODULE);
	let require = state.ast.global_id("require");
	let path = state.ast.str(path);
	let args = state.ast.list_from([path]);
	let call = state.ast.call(require, args);
	Some(state.ast.variable_declaration(local, Some(call.into())))
}

/// The string `require` path of the helper module in `out_dir`, from the output file `out_path`.
///
/// # Errors
///
/// When `out_dir` cannot be made relative to the folder of `out_path`.
pub fn helper_module_require_path(out_dir: &str, out_path: &str) -> Result<String, RelError> {
	let up_from = |folder: &str| gopath::rel(folder, out_dir).map(|up| gopath::to_slash(&up).into_owned());
	let base = gopath::base(out_path);
	let stem = base
		.strip_suffix(".luau")
		.or_else(|| base.strip_suffix(".lua"))
		.unwrap_or(&base);
	let mut folder = gopath::dir(out_path);
	if INIT_NAMES.contains(&stem) {
		if up_from(&folder)? == "." {
			return Ok(format!("@self/{LUAU_TYPES_HELPER_MODULE}"));
		}
		folder = gopath::dir(&folder);
	}
	Ok(match up_from(&folder)?.as_str() {
		"." => format!("./{LUAU_TYPES_HELPER_MODULE}"),
		up => format!("{up}/{LUAU_TYPES_HELPER_MODULE}"),
	})
}
