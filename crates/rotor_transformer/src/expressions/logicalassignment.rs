//! `logicalassignment.go`: `nodes/transformLogicalOrCoalescingAssignmentExpression.ts`.

use crate::assignment::transform_writable_expression;
use crate::dispatch::transform_expression;
use crate::logical::tag_condition_operator;
use crate::prelude::*;
use crate::truthiness::create_truthiness_checks;

/// `transformCoalescingAssignmentExpression` (L8-36): `a ??= b` is a pure
/// `if a == nil then a = b end`, with no truthiness checks and the right side's prereqs inside
/// the if. Identifier and id-rooted targets need no temps.
///
/// When the value is `used`, a property or element target is a correction to upstream, which
/// re-reads the target for the value: capture a `_condition` temp, test and assign it, store it
/// inside the if, and yield it.
fn transform_coalescing_assignment_expression(
	state: &mut State<'_>,
	left: P<Node>,
	right: P<Node>,
	operator: P<Node>,
	used: bool,
) -> NodeId {
	let writable = transform_writable_expression(state, left, true);
	let (value, value_prereqs) = state.capture(|state| transform_expression(state, right));

	if used && !state.ast.kind(writable).is_any_identifier() {
		let condition_id = state.push_to_var(Some(writable), "condition");
		let if_statements = state.ast.new_list();
		state.ast.list_push_list(if_statements, value_prereqs);
		let assignment = state.ast.assignment(condition_id, AssignmentOperator::Assign, value);
		state.ast.list_push(if_statements, assignment);
		let store = state.ast.assignment(writable, AssignmentOperator::Assign, condition_id);
		state.ast.list_push(if_statements, store);

		let nil = state.ast.nil();
		let condition = state.ast.binary(condition_id, BinaryOperator::Equal, nil);
		let condition = tag_condition_operator(state, condition, Some(operator));
		let else_body = state.ast.new_list::<element::Statement>();
		let statement = state.ast.if_statement(condition, if_statements, Some(else_body.into()));
		state.prereq(statement);
		return condition_id;
	}

	let if_statements = state.ast.new_list();
	state.ast.list_push_list(if_statements, value_prereqs);
	let assignment = state.ast.assignment(writable, AssignmentOperator::Assign, value);
	state.ast.list_push(if_statements, assignment);

	let nil = state.ast.nil();
	let condition = state.ast.binary(writable, BinaryOperator::Equal, nil);
	let condition = tag_condition_operator(state, condition, Some(operator));
	let else_body = state.ast.new_list::<element::Statement>();
	let statement = state.ast.if_statement(condition, if_statements, Some(else_body.into()));
	state.prereq(statement);

	writable
}

/// `transformLogicalAndAssignmentExpression` (L38-76) and
/// `transformLogicalOrAssignmentExpression` (L78-116): capture a `_condition` temp from the
/// writable and assign the right side to the temp inside the if. `||=` negates the test.
///
/// An identifier target keeps upstream's shape: test the identifier, then write the temp back
/// unconditionally. A property or element target is a correction to upstream, which reads it
/// twice and stores on both paths: test the temp, store inside the if, and yield the temp, so
/// the target is read once and stored only when assigned.
fn transform_logical_and_or_assignment_expression(
	state: &mut State<'_>,
	left: P<Node>,
	right: P<Node>,
	operator: P<Node>,
	negate: bool,
) -> NodeId {
	let writable = transform_writable_expression(state, left, true);
	let (value, value_prereqs) = state.capture(|state| transform_expression(state, right));

	let condition_id = state.push_to_var(Some(writable), "condition");
	let member_target = !state.ast.kind(writable).is_any_identifier();

	let if_statements = state.ast.new_list();
	state.ast.list_push_list(if_statements, value_prereqs);
	let assignment = state.ast.assignment(condition_id, AssignmentOperator::Assign, value);
	state.ast.list_push(if_statements, assignment);
	if member_target {
		let store = state.ast.assignment(writable, AssignmentOperator::Assign, condition_id);
		state.ast.list_push(if_statements, store);
	}

	let left_type = state.get_type(left);
	let tested = if member_target { condition_id } else { writable };
	let mut condition = create_truthiness_checks(state, tested, left, left_type);
	if negate {
		condition = state.ast.unary(UnaryOperator::Not, condition);
	}
	let condition = tag_condition_operator(state, condition, Some(operator));
	let else_body = state.ast.new_list::<element::Statement>();
	let statement = state.ast.if_statement(condition, if_statements, Some(else_body.into()));
	state.prereq(statement);

	if member_target {
		return condition_id;
	}
	let write_back = state.ast.assignment(writable, AssignmentOperator::Assign, condition_id);
	state.prereq(write_back);

	writable
}

/// `transformLogicalOrCoalescingAssignmentExpression` (L118-130): operator-token dispatch; the
/// returned node is the expression's value.
pub fn transform_logical_or_coalescing_assignment_expression(state: &mut State<'_>, node: P<Node>) -> NodeId {
	transform_logical_assignment(state, node, true)
}

fn transform_logical_assignment(state: &mut State<'_>, node: P<Node>, used: bool) -> NodeId {
	let expression = node.as_binary_expression();
	let (left, right, operator) = (expression.left, expression.right(), expression.operator_token);
	match operator.kind() {
		Kind::QuestionQuestionEqualsToken => {
			transform_coalescing_assignment_expression(state, left, right, operator, used)
		}
		Kind::AmpersandAmpersandEqualsToken => {
			transform_logical_and_or_assignment_expression(state, left, right, operator, false)
		}
		_ => transform_logical_and_or_assignment_expression(state, left, right, operator, true),
	}
}

/// `transformLogicalOrCoalescingAssignmentExpressionStatement` (L132-137): statement position
/// discards the writable and keeps only the prereqs.
pub fn transform_logical_or_coalescing_assignment_expression_statement(
	state: &mut State<'_>,
	node: P<Node>,
) -> Statements {
	state.capture_statements(|state| {
		transform_logical_assignment(state, node, false);
	})
}
