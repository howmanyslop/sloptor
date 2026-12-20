//! Rotor extension: a `using` statement runs the rest of its statement list inside a
//! `TS.usingBlock` callback, so it blocks `return`, `break` and `continue` like a try statement.
//! A `for` loop with a `using` head runs inside one callback, and a `for-of` loop with a `using`
//! head runs each iteration body inside one.

use rotor_tsrs::ast as tsast;

use crate::prelude::*;

/// What makes a `return`, `break` or `continue` leave a callback instead of its own construct.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlowBlocker {
	/// A try statement.
	Try,
	/// A `using` statement earlier in an enclosing statement list, or a loop with a `using` head
	/// (rotor extension).
	Using,
}

/// What blocks a `return` from `node`, walking up to the nearest function-like.
#[must_use]
pub fn return_blocker(node: P<Node>) -> Option<FlowBlocker> {
	let blocker = flow_blocker(node, tsast::is_function_like_declaration);
	// The returned expression is the start node, so `return () => x` stops at once, inside a try
	// as upstream does. A `using` scope must still block it.
	if blocker.is_none() && tsast::is_function_like_declaration(node) {
		return node
			.parent()
			.and_then(|parent| flow_blocker(parent, tsast::is_function_like_declaration))
			.filter(|&blocker| blocker == FlowBlocker::Using);
	}
	blocker
}

/// What blocks a `break` or `continue` from `node`, walking up to the nearest loop or switch.
#[must_use]
pub fn break_blocker(node: P<Node>) -> Option<FlowBlocker> {
	flow_blocker(node, |ancestor| {
		tsast::is_iteration_statement(ancestor, false) || tsast::is_switch_statement(ancestor)
	})
}

/// Whether a labeled `break` or `continue` at `node` leaves a `using` scope on its way to the
/// statement labeled `label`. A try statement on the way is left to [`break_blocker`].
#[must_use]
pub fn label_crosses_using(node: P<Node>, label: &str) -> bool {
	flow_blocker(node, |ancestor| {
		tsast::is_function_like_declaration(ancestor)
			|| (tsast::is_labeled_statement(ancestor) && ancestor.as_labeled_statement().label.text() == label)
	}) == Some(FlowBlocker::Using)
}

/// Walks from `node` itself up: a try statement blocks, `stop` ends the walk unblocked, and a
/// `using` scope around the child walked from blocks. A `for-of` body's scope blocks before `stop`
/// sees the loop, as a `break` targeting that loop must leave the iteration's callback too.
fn flow_blocker(node: P<Node>, stop: impl Fn(P<Node>) -> bool) -> Option<FlowBlocker> {
	let mut child = None;
	let mut current = Some(node);
	while let Some(ancestor) = current {
		if tsast::is_try_statement(ancestor) {
			return Some(FlowBlocker::Try);
		}
		if child.is_some_and(|child| is_using_for_of_body(ancestor, child)) {
			return Some(FlowBlocker::Using);
		}
		if stop(ancestor) {
			return None;
		}
		if let Some(child) = child
			&& (has_using_before(ancestor, child, false) || is_using_for(ancestor))
		{
			return Some(FlowBlocker::Using);
		}
		child = Some(ancestor);
		current = ancestor.parent();
	}
	None
}

/// Whether `statement` is a `using` or `await using` variable statement.
#[must_use]
pub fn is_using_statement(statement: P<Node>) -> bool {
	tsast::is_variable_statement(statement) && is_using_list(statement.as_variable_statement().declaration_list)
}

/// Whether `initializer`, a loop head or a variable statement's list, is a `using` or
/// `await using` declaration list.
#[must_use]
pub fn is_using_list(initializer: P<Node>) -> bool {
	tsast::is_variable_declaration_list(initializer) && initializer.flags().contains(tsast::NodeFlags::Using)
}

/// Whether `node` is a `for` statement with a `using` head: the whole loop runs in the callback.
#[must_use]
pub fn is_using_for(node: P<Node>) -> bool {
	tsast::is_for_statement(node) && node.as_for_statement().initializer.is_some_and(is_using_list)
}

/// Whether `child` is the body of `node`, a `for-of` statement with a `using` head: each
/// iteration body runs in a callback.
fn is_using_for_of_body(node: P<Node>, child: P<Node>) -> bool {
	tsast::is_for_of_statement(node) && {
		let for_of = node.as_for_in_or_of_statement();
		for_of.statement() == child && is_using_list(for_of.initializer)
	}
}

/// Whether code at `child`, a direct child of `node`, runs inside a `TS.usingBlock` callback that
/// `node` opens.
#[must_use]
pub fn opens_using_scope(node: P<Node>, child: P<Node>) -> bool {
	has_using_before(node, child, true) || is_using_for(node) || is_using_for_of_body(node, child)
}

/// Whether the statement list `list` holds a `using` statement before `child` (or at `child`,
/// when `inclusive`). Code there runs inside the `TS.usingBlock` callback.
#[must_use]
pub fn has_using_before(list: P<Node>, child: P<Node>, inclusive: bool) -> bool {
	if !matches!(
		list.kind(),
		Kind::Block | Kind::ModuleBlock | Kind::CaseClause | Kind::DefaultClause | Kind::SourceFile
	) {
		return false;
	}
	let statements = list.statements();
	let Some(index) = statements.iter().position(|&statement| statement == child) else {
		return false;
	};
	let end = if inclusive { index + 1 } else { index };
	statements[..end].iter().any(|&statement| is_using_statement(statement))
}
