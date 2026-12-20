//! Stage 4b slice (vi), JSX and the rest: `jsx.go`, `jsxtext.go`, `async.go`, `decorators.go`,
//! `trystatement.go`, `labeledstatement.go`, `imports.go`, `importexpr.go` and `sourcemap.go`.
//!
//! The functions here keep the signatures that core code and the other slices call and delegate
//! to one submodule per Go file. The two `trystatement.go` predicates core statements need live
//! here. `sourcemap.go`'s `RenderWithSourceMap` is [`State::render_with_source_map`].

mod async_;
mod decorators;
mod importexpr;
mod imports;
mod jsx;
mod jsxtext;
mod labeledstatement;
mod sourcemap;
mod trystatement;

pub use trystatement::transform_using_block;

#[cfg(test)]
mod tests;

use rotor_tsrs::ast as tsast;

use crate::prelude::*;

/// What makes a `return`, `break` or `continue` leave a callback instead of its own construct.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlowBlocker {
	/// A try statement.
	Try,
	/// A `using` statement earlier in an enclosing statement list (rotor extension).
	Using,
}

/// `isReturnBlockedByTryStatement` (`trystatement.go`; `util/isBlockedByTryStatement.ts`): a
/// try statement is reached before any function-like. Rotor extension: an earlier `using`
/// statement in an enclosing statement list blocks too.
#[must_use]
pub fn is_return_blocked_by_try_statement(node: P<Node>) -> bool {
	return_blocker(node).is_some()
}

/// `isBreakBlockedByTryStatement` (`trystatement.go`): a try statement is reached before any
/// loop or switch. Rotor extension: an earlier `using` statement in an enclosing statement list
/// blocks too.
#[must_use]
pub fn is_break_blocked_by_try_statement(node: P<Node>) -> bool {
	break_blocker(node).is_some()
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
/// statement list that holds a `using` statement before the child walked from blocks.
fn flow_blocker(node: P<Node>, stop: impl Fn(P<Node>) -> bool) -> Option<FlowBlocker> {
	let mut child = None;
	let mut current = Some(node);
	while let Some(ancestor) = current {
		if tsast::is_try_statement(ancestor) {
			return Some(FlowBlocker::Try);
		}
		if stop(ancestor) {
			return None;
		}
		if let Some(child) = child
			&& has_using_before(ancestor, child, false)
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
	tsast::is_variable_statement(statement)
		&& statement
			.as_variable_statement()
			.declaration_list
			.flags()
			.contains(tsast::NodeFlags::Using)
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

/// `transformImportExpression` (`importexpr.go`): `import("...")`.
pub fn transform_import_expression(state: &mut State<'_>, node: P<Node>) -> NodeId {
	importexpr::transform_import_expression(state, node)
}

/// `transformAwaitExpression` (`async.go`).
pub fn transform_await_expression(state: &mut State<'_>, node: P<Node>) -> NodeId {
	async_::transform_await_expression(state, node)
}

/// `transformYieldExpression` (`async.go`).
pub fn transform_yield_expression(state: &mut State<'_>, node: P<Node>) -> NodeId {
	async_::transform_yield_expression(state, node)
}

/// `transformJsxElement` (`jsx.go`).
pub fn transform_jsx_element(state: &mut State<'_>, node: P<Node>) -> NodeId {
	jsx::transform_jsx_element(state, node)
}

/// `transformJsxExpression` (`jsx.go`).
pub fn transform_jsx_expression(state: &mut State<'_>, node: P<Node>) -> NodeId {
	jsx::transform_jsx_expression(state, node)
}

/// `transformJsxFragment` (`jsx.go`).
pub fn transform_jsx_fragment(state: &mut State<'_>, node: P<Node>) -> NodeId {
	jsx::transform_jsx_fragment(state, node)
}

/// `transformJsxSelfClosingElement` (`jsx.go`).
pub fn transform_jsx_self_closing_element(state: &mut State<'_>, node: P<Node>) -> NodeId {
	jsx::transform_jsx_self_closing_element(state, node)
}

/// `transformExportAssignment` (`imports.go`): `export =` and `export default`.
pub fn transform_export_assignment(state: &mut State<'_>, node: P<Node>) -> Statements {
	imports::transform_export_assignment(state, node)
}

/// `transformExportDeclaration` (`imports.go`).
pub fn transform_export_declaration(state: &mut State<'_>, node: P<Node>) -> Statements {
	imports::transform_export_declaration(state, node)
}

/// `transformImportDeclaration` (`imports.go`).
pub fn transform_import_declaration(state: &mut State<'_>, node: P<Node>) -> Statements {
	imports::transform_import_declaration(state, node)
}

/// `transformImportEqualsDeclaration` (`imports.go`).
pub fn transform_import_equals_declaration(state: &mut State<'_>, node: P<Node>) -> Statements {
	imports::transform_import_equals_declaration(state, node)
}

/// `transformLabeledStatement` (`labeledstatement.go`).
pub fn transform_labeled_statement(state: &mut State<'_>, node: P<Node>) -> Statements {
	labeledstatement::transform_labeled_statement(state, node)
}

/// `transformTryStatement` (`trystatement.go`).
pub fn transform_try_statement(state: &mut State<'_>, node: P<Node>) -> Statements {
	trystatement::transform_try_statement(state, node)
}

/// `wrapStatementsAsGenerator` (`async.go`), called by the function port (slice ii).
pub fn wrap_statements_as_generator(state: &mut State<'_>, node: P<Node>, statements: Statements) -> Statements {
	async_::wrap_statements_as_generator(state, node, statements)
}

/// `transformDecorators` (`decorators.go`), called for every class by the class port (slice iii).
/// A class with no decorators anywhere gets no statements.
pub fn transform_decorators(state: &mut State<'_>, node: P<Node>, class_id: NodeId) -> Statements {
	decorators::transform_decorators(state, node, class_id)
}

/// `getModuleTreeImportParts` (`importexpr.go`), called by the `$getModuleTree` macro port
/// (slice iv): the import path parts with rotor's folder extension.
pub fn get_module_tree_import_parts(
	state: &mut State<'_>,
	source_file: P<SourceFile>,
	module_specifier: P<Node>,
) -> Vec<NodeId> {
	importexpr::get_module_tree_import_parts(state, source_file, module_specifier)
}
