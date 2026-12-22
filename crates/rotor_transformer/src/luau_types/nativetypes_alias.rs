//! `nativetypes_alias.go`: what the `//!native` spelling decides about the shared alias
//! registry: which symbols are aliased at all, and where a statement is emitted.
//!
//! Only interfaces and non-generic type aliases of object types are aliased; library types are
//! never aliased: they are spelled structurally, or by name for the Roblox allowlist.

use std::collections::{HashMap, HashSet};

use rotor_luau::{TypeAlias, TypeFunction, TypeGeneric, TypeReference, is_valid_identifier};
use rotor_tsrs::ast::{self as tsast, SymbolFlags};
use rotor_tsrs::checker::TypeFlags;
use rotor_tsrs::types::TypeCheck;

use super::luautypes::{AliasPlacement, EntryId, SymKey, TypeBuilder, clone_type, native_types, types};
use super::luautypes_alias::{luau_first_declaration, walk_type_node};
use crate::prelude::*;
use crate::types::get_recursive_base_types;

/// `nativeReservedTypeAliasNames`: names Luau already reads as something else.
pub const NATIVE_RESERVED_TYPE_ALIAS_NAMES: &[&str] = &[
	"number", "string", "boolean", "any", "nil", "never", "unknown", "vector", "Vector3", "buffer", "thread", "table",
	"typeof",
];

/// `isNativeVectorTypeName`
#[must_use]
pub fn is_native_vector_type_name(name: &str) -> bool {
	name == "vector" || name == "Vector3"
}

/// `isNativeAliasableSymbol`: the `//!native` alias policy.
pub fn is_native_aliasable_symbol(state: &mut State<'_>, symbol: P<Symbol>, declaration: Option<P<Node>>) -> bool {
	let Some(declaration) = declaration else {
		return false;
	};
	if is_native_library_symbol(state, symbol) {
		return false;
	}
	let declared = state.ck().get_declared_type_of_symbol(symbol);
	if TypeCheck::LuaTuple.check(state, declared) {
		return false;
	}
	let flags = symbol.flags();
	if flags.intersects(SymbolFlags::Interface) && !flags.intersects(SymbolFlags::Class) {
		return get_native_aliasable_declaration(symbol, tsast::is_interface_declaration)
			&& state.ck().get_call_signatures(declared).is_empty();
	}
	if flags.intersects(SymbolFlags::TypeAlias) {
		if !get_native_aliasable_declaration(symbol, tsast::is_type_alias_declaration)
			|| !tsast::is_type_alias_declaration(declaration)
		{
			return false;
		}
		// A generic type alias is expanded inline.
		return declaration.type_parameters().is_empty() && declared.flags().intersects(TypeFlags::Object);
	}
	false
}

/// `getNativeAliasableDeclaration`: the symbol has a declaration of the expected kind whose type
/// parameters Luau can all spell.
fn get_native_aliasable_declaration(symbol: P<Symbol>, is_kind: fn(P<Node>) -> bool) -> bool {
	let Some(&declaration) = symbol.declarations().iter().find(|&&declaration| is_kind(declaration)) else {
		return false;
	};
	declaration
		.type_parameters()
		.iter()
		.all(|parameter| parameter.name().is_some_and(|name| is_valid_identifier(name.text())))
}

/// `nativeDeclarationAlias`: the `type` statement to emit at a top-level interface or type
/// alias declaration of this file, or an empty list.
pub fn native_declaration_alias(state: &mut State<'_>, node: P<Node>) -> Statements {
	let statements = state.ast.new_list();
	if !state.is_native {
		return statements;
	}
	let Some(name) = node.name() else {
		return statements;
	};
	let Some(symbol) = state.ck().get_symbol_at_location(name) else {
		return statements;
	};
	if luau_first_declaration(state, symbol) != Some(node) {
		return statements;
	}
	let mut builder = types(state);
	let Some(entry) = builder.alias_for(Some(SymKey::Real(symbol))) else {
		return statements;
	};
	let data = builder.b().entry(entry);
	let Some(statement) = data.statement else {
		return statements;
	};
	if data.placement != AliasPlacement::AtDeclaration || data.placed {
		return statements;
	}
	builder.b().entry_mut(entry).placed = true;
	state.ast.list_push(statements, statement);
	statements
}

/// `nativeHoistedTypeStatements`: the `type` statements registered while annotations were built
/// that no declaration placed, in registration order, without export markers or comments.
pub fn native_hoisted_type_statements(state: &mut State<'_>) -> Statements {
	let statements = state.ast.new_list();
	if state.is_luau_typed || state.slices.luau_types.shared.is_none() {
		return statements;
	}
	let mut builder = types(state);
	for entry in builder.aliases() {
		let data = builder.b().entry(entry);
		let Some(statement) = data.statement else {
			continue;
		};
		if data.placed {
			continue;
		}
		builder.b().entry_mut(entry).placed = true;
		builder.ast().list_push(statements, statement);
	}
	statements
}

/// Remembers a signature annotation for [`declare_native_aliases`] and returns the node to emit.
pub fn track_signature_annotation(state: &mut State<'_>, node: NodeId) -> NodeId {
	if !state.is_luau_typed {
		return node;
	}
	// A constructor clones a node that already has a parent, and would emit a node other than the
	// tracked one.
	let node = clone_type(&mut state.ast, node);
	native_types(state).b().signature_annotations.push(node);
	node
}

/// With `luauTypes` on as well, the signatures of a `//!native` file have their own registry,
/// whose names say nothing about the names in the shared one. This gives each alias that a
/// signature uses its final name, and returns the statements of those that the shared registry
/// does not declare, without export markers or comments.
///
/// The shared registry must be complete, so that its names do not depend on the signatures.
pub fn declare_native_aliases(state: &mut State<'_>) -> Statements {
	let statements = state.ast.new_list();
	let Some(native) = state.slices.luau_types.native.take() else {
		return statements;
	};
	let entries: HashMap<&str, EntryId> = native
		.alias_order
		.iter()
		.map(|&entry| (native.entry(entry).name.as_str(), entry))
		.collect();
	let mut names: HashMap<EntryId, String> = HashMap::new();
	let mut seen = HashSet::new();
	let mut references = Vec::new();
	for &annotation in &native.signature_annotations {
		collect_alias_references(&state.ast, annotation, &[], &mut seen, &mut references);
	}
	let mut next = 0;
	while let Some(&reference) = references.get(next) {
		next += 1;
		let Some(&entry) = state
			.ast
			.get::<TypeReference>(reference)
			.and_then(|reference| entries.get(reference.name.as_str()))
		else {
			continue;
		};
		let name = if let Some(name) = names.get(&entry) {
			name.clone()
		} else {
			let shared = shared_alias_name(state, &native, entry);
			let declared = shared.is_some();
			let name = shared.unwrap_or_else(|| new_shared_name(state, native.entry(entry).symbol));
			names.insert(entry, name.clone());
			if !declared
				&& let Some(statement) = native.entry(entry).statement
				&& let Some(alias) = state.ast.get_mut::<TypeAlias>(statement)
			{
				alias.name.clone_from(&name);
				let (generics, body) = (alias.generics.clone(), alias.body);
				state.ast.list_push(statements, statement);
				if let Some(body) = body {
					collect_alias_references(&state.ast, body, &generics, &mut seen, &mut references);
				}
			}
			name
		};
		if let Some(reference) = state.ast.get_mut::<TypeReference>(reference) {
			reference.name = name;
		}
	}
	statements
}

/// The name of the shared registry's alias for the type that `entry` of `native` names.
fn shared_alias_name(state: &mut State<'_>, native: &TypeBuilder, entry: EntryId) -> Option<String> {
	let mut builder = types(state);
	let shared = builder.b();
	let shared_entry = match native.entry(entry).symbol {
		symbol @ SymKey::Real(_) => shared.alias_entry(symbol),
		SymKey::Synthetic(..) => native
			.anonymous
			.iter()
			.find(|&(_, &anonymous)| anonymous == entry)
			.and_then(|(t, _)| shared.anonymous.get(t).copied()),
	}?;
	Some(shared.entry(shared_entry).name.clone())
}

/// A name that is free in the shared registry, for an alias of `symbol`.
fn new_shared_name(state: &mut State<'_>, symbol: SymKey) -> String {
	let mut builder = types(state);
	match symbol {
		SymKey::Real(symbol) => builder.unique_name(symbol.name()),
		SymKey::Synthetic(..) => builder.unique_anonymous_name(),
	}
}

/// Adds the bare references under `node` that can name an alias to `references`, each node once.
/// `generics` and the generics of the function types under `node` hide an alias with their name.
fn collect_alias_references(
	ast: &Ast,
	node: NodeId,
	generics: &[TypeGeneric],
	seen: &mut HashSet<NodeId>,
	references: &mut Vec<NodeId>,
) {
	let hide = |node: NodeId, generics: &[TypeGeneric], seen: &mut HashSet<NodeId>| {
		if generics.is_empty() {
			return;
		}
		walk_type_node(ast, Some(node), &mut |child| {
			if let Some(reference) = ast.get::<TypeReference>(child)
				&& generics.iter().any(|generic| generic.name == reference.name)
			{
				seen.insert(child);
			}
		});
	};
	hide(node, generics, seen);
	walk_type_node(ast, Some(node), &mut |child| {
		if let Some(function) = ast.get::<TypeFunction>(child) {
			hide(child, &function.generics, seen);
		} else if ast
			.get::<TypeReference>(child)
			.is_some_and(|reference| reference.module.is_empty())
			&& seen.insert(child)
		{
			references.push(child);
		}
	});
}

/// `isNativeLibrarySymbol`: a declaration of `symbol` lives in a library file.
fn is_native_library_symbol(state: &State<'_>, symbol: P<Symbol>) -> bool {
	symbol.declarations().iter().any(|&declaration| {
		tsast::get_source_file_of_node(declaration).is_some_and(|file| is_native_library_file(state, file))
	})
}

fn is_native_library_file(state: &State<'_>, file: P<SourceFile>) -> bool {
	let name = file.file_name().replace('\\', "/");
	if name.contains("node_modules/@rbxts/") || name.contains("node_modules/typescript/") {
		return true;
	}
	state.program.is_lib_file(file)
}

/// `nativeRobloxTypeAllowlist`: the Roblox datatypes that name a real type in Luau, plus
/// `Instance`.
const NATIVE_ROBLOX_TYPE_ALLOWLIST: &[&str] = &[
	"Axes",
	"BrickColor",
	"CFrame",
	"Color3",
	"ColorSequence",
	"ColorSequenceKeypoint",
	"DateTime",
	"Faces",
	"FloatCurveKey",
	"Font",
	"Instance",
	"NumberRange",
	"NumberSequence",
	"NumberSequenceKeypoint",
	"OverlapParams",
	"PathWaypoint",
	"PhysicalProperties",
	"Random",
	"Ray",
	"RaycastParams",
	"RaycastResult",
	"RBXScriptConnection",
	"RBXScriptSignal",
	"Rect",
	"Region3",
	"Region3int16",
	"TweenInfo",
	"UDim",
	"UDim2",
	"Vector2",
	"Vector2int16",
	"Vector3",
	"Vector3int16",
	"vector",
];

/// `getNativeRobloxTypeName`: the Luau name of an allowlisted Roblox type, `""` for anything
/// else.
pub fn get_native_roblox_type_name(state: &mut State<'_>, t: P<Type>) -> String {
	if !TypeCheck::Roblox.check(state, t) {
		return String::new();
	}
	let Some(symbol) = t.symbol() else {
		return String::new();
	};
	if !is_valid_identifier(symbol.name()) {
		return String::new();
	}
	if NATIVE_ROBLOX_TYPE_ALLOWLIST.contains(&symbol.name()) {
		return symbol.name().to_owned();
	}
	for base in get_recursive_base_types(state, t) {
		if let Some(base_symbol) = base.symbol()
			&& base_symbol.name() == "Instance"
			&& TypeCheck::Roblox.check(state, base)
		{
			return symbol.name().to_owned();
		}
	}
	String::new()
}
