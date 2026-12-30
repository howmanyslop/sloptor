//! Object types whose value need not be a table. `luauTypes` spells them exactly; a wrong tag costs
//! speed in native code, so `nativeTypes` spells them `any`.

use rotor_tsrs::ast::SymbolFlags;
use rotor_tsrs::checker::{ObjectFlags, TypeFlags};
use rotor_tsrs::types::TypeCheck;

use super::luautypes_builder::{is_roblox_symbol, roblox_type_name};
use super::luautypes_class::is_symbol_keyed_member;
use crate::prelude::*;
use crate::types::symbol_is_ambient;

/// The prefix of the marker member `@rbxts/types` declares on its userdata types. Its interfaces
/// for plain dictionaries have no such member.
const NOMINAL_MEMBER_PREFIX: &str = "_nominal_";

/// The loss reason for `object` and `Object` in native code.
pub const EVERY_OBJECT_REASON: &str = "functions and userdata are objects too, and Luau has no type for all of them";

/// The loss reason for [`is_indexed_userdata`].
pub const INDEXED_USERDATA_REASON: &str = "Luau cannot read an indexer through an intersection with a class";

/// An object type whose value is userdata or a function. Either it has the marker member of a
/// Roblox userdata type, inherited and mapped members included, or it is an interface that
/// extends, at any depth, the global `Function` or a Roblox type that Luau can name: some of
/// those, such as `RaycastResult`, have no marker.
pub fn is_opaque_value(state: &mut State<'_>, t: P<Type>) -> bool {
	has_roblox_marker(state, t) || extends_opaque_base(state, t, is_opaque_base)
}

/// A single Roblox userdata type, an interface that extends one, or an intersection with one.
pub fn is_userdata(state: &mut State<'_>, t: P<Type>) -> bool {
	!t.is_union()
		&& (has_roblox_marker(state, t) || is_roblox_type(state, t) || extends_opaque_base(state, t, is_roblox_type))
}

/// A Roblox type with an index signature, such as `Folder & { [key: string]: unknown }`.
pub fn is_indexed_userdata(state: &mut State<'_>, t: P<Type>) -> bool {
	!state.ck().get_index_infos_of_type(t).is_empty() && is_userdata(state, t)
}

fn has_roblox_marker(state: &mut State<'_>, t: P<Type>) -> bool {
	state
		.ck()
		.get_properties_of_type(t)
		.iter()
		.any(|&property| is_roblox_marker(property))
}

fn extends_opaque_base(state: &mut State<'_>, t: P<Type>, is_opaque: impl Fn(&mut State<'_>, P<Type>) -> bool) -> bool {
	let mut pending: Vec<P<Symbol>> = t
		.symbol()
		.into_iter()
		.filter(|&symbol| is_interface_symbol(symbol))
		.collect();
	let mut next = 0;
	while let Some(&symbol) = pending.get(next) {
		next += 1;
		// A reference such as `Slot<number>` has no bases of its own: the declared type has them.
		let declared = state.ck().get_declared_type_of_symbol(symbol);
		for &base in state.ck().get_base_types(declared) {
			let members = if base.is_intersection() {
				base.types().to_vec()
			} else {
				vec![base]
			};
			for member in members {
				if is_opaque(state, member) {
					return true;
				}
				if let Some(symbol) = member.symbol()
					&& is_interface_symbol(symbol)
					&& !pending.contains(&symbol)
				{
					pending.push(symbol);
				}
			}
		}
	}
	false
}

fn is_interface_symbol(symbol: P<Symbol>) -> bool {
	symbol.flags().intersects(SymbolFlags::Interface) && !symbol.flags().intersects(SymbolFlags::Class)
}

fn is_opaque_base(state: &mut State<'_>, base: P<Type>) -> bool {
	symbol_is_ambient(state, base, &["Function"]) || is_roblox_type(state, base)
}

fn is_roblox_type(state: &mut State<'_>, t: P<Type>) -> bool {
	!roblox_type_name(state, t).is_empty()
}

/// Whether one of the declarations of `interface` has the member `name` itself.
pub fn is_own_member(interface: P<Symbol>, name: &str) -> bool {
	interface
		.members()
		.is_some_and(|members| members.lookup(name).is_some())
}

/// A property that marks a Roblox userdata type. Mapped types such as `Omit<Folder, "Name">` keep
/// the declarations of the properties they map, so the marker shows there too.
fn is_roblox_marker(property: P<Symbol>) -> bool {
	property.name().starts_with(NOMINAL_MEMBER_PREFIX) && is_roblox_symbol(property)
}

/// A callable type that also has members, so its value can be a table with `__call`. Symbol keys
/// do not count: `IterableFunction` has one and its value is a plain function. The `prototype`
/// that an interface gets from the global `Function` is not a member of the value either.
pub fn callable_has_members(state: &mut State<'_>, t: P<Type>) -> bool {
	!state.ck().get_index_infos_of_type(t).is_empty()
		|| state
			.ck()
			.get_properties_of_type(t)
			.iter()
			.any(|property| property.name() != "prototype" && !is_symbol_keyed_member(property.name()))
}

/// A type that every object satisfies: `object`, `Object`, and an object type without signatures
/// or members that Luau can name.
pub fn accepts_every_object(state: &mut State<'_>, t: P<Type>) -> bool {
	if t.flags().intersects(TypeFlags::NonPrimitive) {
		return true;
	}
	// The members of a mapped type can depend on a type parameter that is still free.
	if !t.flags().intersects(TypeFlags::Object) || t.object_flags().intersects(ObjectFlags::Mapped) {
		return false;
	}
	if symbol_is_ambient(state, t, &["Object"]) {
		return true;
	}
	if t.symbol()
		.is_some_and(|symbol| symbol.flags().intersects(SymbolFlags::Class))
		|| TypeCheck::Roblox.check(state, t)
	{
		return false;
	}
	state.ck().get_call_signatures(t).is_empty()
		&& state.ck().get_construct_signatures(t).is_empty()
		&& state
			.ck()
			.get_properties_of_type(t)
			.iter()
			.all(|property| is_symbol_keyed_member(property.name()))
		&& state
			.ck()
			.get_index_infos_of_type(t)
			.iter()
			.all(|info| info.key_type().flags().intersects(TypeFlags::ESSymbolLike))
}

/// Whether an intersection can leave out `member`, a type that every object satisfies, next to
/// any other type and not only next to tables: an unnamed `{}` in an alias body, or an unnamed
/// type with only symbol keys, is a brand.
pub fn is_brand_member(state: &mut State<'_>, member: P<Type>, named: bool, in_alias_body: bool) -> bool {
	!named
		&& member.flags().intersects(TypeFlags::Object)
		&& !symbol_is_ambient(state, member, &["Object"])
		&& (in_alias_body || !state.ck().get_properties_of_type(member).is_empty())
}
