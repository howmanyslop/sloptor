//! Object types whose value need not be a table. Luau has no spelling for them but `any`.

use rotor_tsrs::ast::SymbolFlags;
use rotor_tsrs::checker::{ObjectFlags, TypeFlags};
use rotor_tsrs::types::TypeCheck;

use super::luautypes_builder::roblox_type_name;
use super::luautypes_class::is_symbol_keyed_member;
use crate::prelude::*;
use crate::types::symbol_is_ambient;

/// The prefix of the marker member `@rbxts/types` declares on its userdata types. Its interfaces
/// for plain dictionaries have no such member.
const NOMINAL_MEMBER_PREFIX: &str = "_nominal_";

/// An interface that extends, at any depth, a Roblox userdata type or the global `Function`.
/// Only the names of its bases decide, so members that a types package adds have no effect.
pub fn extends_opaque_value(state: &mut State<'_>, t: P<Type>) -> bool {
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
				if is_opaque_base(state, member) {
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
	if symbol_is_ambient(state, base, &["Function"]) {
		return true;
	}
	TypeCheck::Roblox.check(state, base)
		&& (!roblox_type_name(state, base).is_empty()
			|| state
				.ck()
				.get_properties_of_type(base)
				.iter()
				.any(|property| property.name().starts_with(NOMINAL_MEMBER_PREFIX)))
}

/// A callable type that also has members, so its value can be a table with `__call`. The
/// `prototype` that an interface gets from the global `Function` is not a member of the value.
pub fn callable_has_members(state: &mut State<'_>, t: P<Type>) -> bool {
	!state.ck().get_index_infos_of_type(t).is_empty()
		|| state
			.ck()
			.get_properties_of_type(t)
			.iter()
			.any(|property| property.name() != "prototype")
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
		|| [TypeCheck::Roblox, TypeCheck::Array, TypeCheck::Map, TypeCheck::Set]
			.iter()
			.any(|check| check.check(state, t))
		|| symbol_is_ambient(state, t, &["Function"])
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
		&& !extends_opaque_value(state, t)
}
