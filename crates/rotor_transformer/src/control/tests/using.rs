//! `using` and `await using` declarations compile to `TS.usingBlock`; the top level and labels
//! across a `using` scope are rejected.

use super::{render_file, transform_expecting_diagnostics};

fn codes_and_messages(rel_path: &str) -> Vec<(&'static str, String)> {
	transform_expecting_diagnostics("using", rel_path)
		.into_iter()
		.map(|diagnostic| (diagnostic.code, diagnostic.message))
		.collect()
}

#[test]
fn using_statement_starts_a_using_block() {
	assert_eq!(
		render_file("using", "src/one.ts"),
		"local function f()
	print(\"before\")
	TS.usingBlock(function(_stack)
		local a = TS.using(_stack, r, false)
		print(a)
	end)
end
f()
"
	);
}

#[test]
fn later_usings_share_the_block_and_return_dispatches() {
	assert_eq!(
		render_file("using", "src/tworeturn.ts"),
		"local function f()
	local _exitType, _returns = TS.usingBlock(function(_stack)
		local a = TS.using(_stack, r, false)
		print(a)
		local b = TS.using(_stack, r, false)
		local c = TS.using(_stack, r, false)
		return TS.TRY_RETURN, { 1 }
	end)
	if _exitType then
		return unpack(_returns)
	end
end
f()
"
	);
}

#[test]
fn await_using_passes_is_async() {
	assert_eq!(
		render_file("using", "src/await.ts"),
		"local f = TS.async(function()
	TS.usingBlock(function(_stack)
		local a = TS.using(_stack, ar, true)
		local b = TS.using(_stack, r, true)
		print(a, b)
	end)
end)
f()
"
	);
}

#[test]
fn break_and_continue_leave_the_using_block() {
	assert_eq!(
		render_file("using", "src/loop.ts"),
		"local function f()
	while true do
		local _exitType, _returns = TS.usingBlock(function(_stack)
			local a = TS.using(_stack, r, false)
			if a then
				return TS.TRY_CONTINUE
			end
			return TS.TRY_BREAK
		end)
		if _exitType == TS.TRY_BREAK then
			break
		elseif _exitType then
			continue
		end
	end
end
f()
"
	);
}

#[test]
fn top_level_using_is_rejected() {
	assert_eq!(
		codes_and_messages("src/toplevel.ts"),
		[(
			"rotorNoTopLevelUsing",
			"rotor: `using` declarations are not supported at the top level of a file\nSuggestion: Move the declaration into a function or block.".to_owned()
		)]
	);
}

#[test]
fn labeled_break_across_using_is_rejected() {
	let codes: Vec<_> = codes_and_messages("src/labeled.ts")
		.into_iter()
		.map(|(code, _)| code)
		.collect();
	assert_eq!(codes, ["rotorNoLabeledStatementsWithinUsing"; 2]);
}

#[test]
fn using_for_head_wraps_the_whole_loop() {
	assert_eq!(
		render_file("using", "src/forinit.ts"),
		"TS.usingBlock(function(_stack)
	local x = TS.using(_stack, r, false)
	while true do
		print(x)
		break
	end
end)
"
	);
}

#[test]
fn await_using_for_head_passes_is_async() {
	assert_eq!(
		render_file("using", "src/awaitforinit.ts"),
		"local f = TS.async(function()
	TS.usingBlock(function(_stack)
		local x = TS.using(_stack, r, true)
		while true do
			print(x)
			break
		end
	end)
end)
f()
"
	);
}

#[test]
fn using_for_head_declarators_skip_the_iteration_copy() {
	assert_eq!(
		render_file("using", "src/forhead.ts"),
		"local function f()
	local i = 0
	local _exitType, _returns = TS.usingBlock(function(_stack)
		local a = TS.using(_stack, r, false)
		local b = TS.using(_stack, r, false)
		local _shouldIncrement = false
		while true do
			if _shouldIncrement then
				i += 1
			else
				_shouldIncrement = true
			end
			if not (i < 3) then
				break
			end
			if i == 1 then
				return TS.TRY_RETURN, { function()
					return a
				end }
			end
			print(b)
		end
	end)
	if _exitType then
		return unpack(_returns)
	end
end
f()
"
	);
}

#[test]
fn using_for_of_wraps_each_iteration() {
	assert_eq!(
		render_file("using", "src/forof.ts"),
		"for _, _x in rs do
	TS.usingBlock(function(_stack)
		local x = TS.using(_stack, _x, false)
		print(x)
	end)
end
"
	);
}

#[test]
fn await_using_for_of_passes_is_async() {
	assert_eq!(
		render_file("using", "src/awaitforof.ts"),
		"local f = TS.async(function()
	for _, _x in ars do
		TS.usingBlock(function(_stack)
			local x = TS.using(_stack, _x, true)
			print(x)
		end)
	end
end)
f()
"
	);
}

#[test]
fn using_for_of_over_optimized_varargs() {
	assert_eq!(
		render_file("using", "src/forofvarargs.ts"),
		"local function f(...)
	for _i = 1, select(\"#\", ...) do
		local _x = (select(_i, ...))
		TS.usingBlock(function(_stack)
			local x = TS.using(_stack, _x, false)
			print(x)
		end)
	end
end
f(r, r)
"
	);
}

#[test]
fn using_for_of_routes_break_continue_and_return() {
	assert_eq!(
		render_file("using", "src/forofflow.ts"),
		"local function f()
	for _, _x in rs do
		local _exitType, _returns = TS.usingBlock(function(_stack)
			local x = TS.using(_stack, _x, false)
			if x then
				return TS.TRY_CONTINUE
			end
			return TS.TRY_BREAK
		end)
		if _exitType == TS.TRY_BREAK then
			break
		elseif _exitType then
			continue
		end
	end
	for _, _x in rs do
		local _exitType, _returns = TS.usingBlock(function(_stack)
			local x = TS.using(_stack, _x, false)
			return TS.TRY_RETURN, { function()
				return x
			end }
		end)
		if _exitType then
			return unpack(_returns)
		end
	end
end
f()
"
	);
}

#[test]
fn labels_across_using_loop_heads_are_rejected() {
	let codes: Vec<_> = codes_and_messages("src/labeledfor.ts")
		.into_iter()
		.map(|(code, _)| code)
		.collect();
	assert_eq!(codes, ["rotorNoLabeledStatementsWithinUsing"; 2]);
}

#[test]
fn var_still_reports_no_var() {
	let codes: Vec<_> = codes_and_messages("src/var.ts")
		.into_iter()
		.map(|(code, _)| code)
		.collect();
	assert_eq!(codes, ["noVar"]);
}

#[test]
fn rest_parameter_used_after_using_is_packed() {
	assert_eq!(
		render_file("using", "src/varargs.ts"),
		"local function f(...)
	local args = { ... }
	print(args[1])
	TS.usingBlock(function(_stack)
		local a = TS.using(_stack, r, false)
		print(args[2])
	end)
end
f(1, 2)
"
	);
}

#[test]
fn constructor_keeps_field_initializers_after_super() {
	assert_eq!(
		render_file("using", "src/ctor.ts"),
		"local A
do
	A = setmetatable({}, {
		__tostring = function()
			return \"A\"
		end,
	})
	A.__index = A
	function A.new(...)
		local self = setmetatable({}, A)
		return self:constructor(...) or self
	end
	function A:constructor(n)
		self.n = n
	end
end
local B
do
	local super = A
	B = setmetatable({}, {
		__tostring = function()
			return \"B\"
		end,
		__index = super,
	})
	B.__index = B
	function B.new(...)
		local self = setmetatable({}, B)
		return self:constructor(...) or self
	end
	function B:constructor()
		super.constructor(self, 1)
		self.field = 2
		TS.usingBlock(function(_stack)
			local a = TS.using(_stack, r, false)
			print(a, self.field)
		end)
	end
end
B.new()
"
	);
}

#[test]
fn namespace_body_using() {
	assert_eq!(
		render_file("using", "src/namespace.ts"),
		"local N = {}
do
	local _container = N
	TS.usingBlock(function(_stack)
		local a = TS.using(_stack, r, false)
		local x = 1
		_container.x = x
		print(a, x)
	end)
end
print(N.x)
"
	);
}

#[test]
fn global_symbol_dispose_maps_to_runtime() {
	assert_eq!(
		render_file("using", "src/symbol.ts"),
		"local C
do
	C = setmetatable({}, {
		__tostring = function()
			return \"C\"
		end,
	})
	C.__index = C
	function C.new(...)
		local self = setmetatable({}, C)
		return self:constructor(...) or self
	end
	function C:constructor()
	end
	C[TS.Symbol_dispose] = function(self) end
end
local o = {
	[TS.Symbol_asyncDispose] = TS.async(function() end),
}
local function g(Symbol)
	return Symbol.dispose
end
print(C.new(), o, g({
	dispose = 1,
}))
r[TS.Symbol_dispose](r)
"
	);
}

#[test]
fn dispose_call_on_roblox_types_calls_destroy_or_disconnect() {
	let rendered = render_file("using", "src/robloxdispose.ts");
	let calls = rendered
		.lines()
		.skip_while(|line| !line.starts_with("local c "))
		.collect::<Vec<_>>();
	assert_eq!(
		calls,
		[
			"local c = C.new()",
			"part:Destroy()",
			"connection:Disconnect()",
			"local _result = maybe",
			"if _result ~= nil then",
			"\t_result:Destroy()",
			"end",
			"c[TS.Symbol_dispose](c)",
		]
	);
}

#[test]
fn other_dispose_uses_on_roblox_types_are_not_yet_supported() {
	let codes = codes_and_messages("src/robloxdisposemixed.ts")
		.into_iter()
		.map(|(code, _)| code)
		.collect::<Vec<_>>();
	assert_eq!(codes, ["rotorNotYetSupported"; 5]);
}

#[test]
fn nested_using_block_returns_through_the_outer_block() {
	assert_eq!(
		render_file("using", "src/nested.ts"),
		"local function f()
	local _exitType, _returns = TS.usingBlock(function(_stack)
		local a = TS.using(_stack, r, false)
		do
			local _exitType_1, _returns_1 = TS.usingBlock(function(_stack_1)
				local b = TS.using(_stack_1, r, false)
				return TS.TRY_RETURN, { 1 }
			end)
			if _exitType_1 then
				return _exitType_1, _returns_1
			end
		end
	end)
	if _exitType then
		return unpack(_returns)
	end
end
f()
"
	);
}

#[test]
fn break_in_a_loop_inside_try_keeps_its_try_dispatch() {
	assert_eq!(
		render_file("using", "src/trybreak.ts"),
		"local function f()
	TS.try(function()
		for _, i in { 1 } do
			local _exitType, _returns = TS.try(function()
				return TS.TRY_BREAK
			end, nil, function()
				print(i)
			end)
			break
		end
	end, nil, function()
		print(0)
	end)
end
f()
"
	);
}

#[test]
fn returned_function_expression_leaves_the_using_block() {
	assert_eq!(
		render_file("using", "src/closure.ts"),
		"local function f()
	local _exitType, _returns = TS.usingBlock(function(_stack)
		local a = TS.using(_stack, r, false)
		return TS.TRY_RETURN, { function()
			return a
		end }
	end)
	if _exitType then
		return unpack(_returns)
	end
end
f()
"
	);
}

#[test]
fn return_in_a_try_after_using_leaves_the_using_block() {
	assert_eq!(
		render_file("using", "src/tryreturn.ts"),
		"local function f()
	local _exitType, _returns = TS.usingBlock(function(_stack)
		local a = TS.using(_stack, r, false)
		local _exitType_1, _returns_1 = TS.try(function()
			return TS.TRY_RETURN, { 1 }
		end, nil, function()
			print(\"f\")
		end)
		return _exitType_1, _returns_1
	end)
	if _exitType then
		return unpack(_returns)
	end
end
f()
"
	);
}

#[test]
fn conditional_return_in_a_try_after_using_leaves_the_using_block() {
	assert_eq!(
		render_file("using", "src/tryreturnafter.ts"),
		"local function g(c)
	local _exitType, _returns = TS.usingBlock(function(_stack)
		local a = TS.using(_stack, r, false)
		local _exitType_1, _returns_1 = TS.try(function()
			if c then
				return TS.TRY_RETURN, { 1 }
			end
		end, nil, function() end)
		if _exitType_1 then
			return _exitType_1, _returns_1
		end
		print(\"after\")
		return TS.TRY_RETURN, { 2 }
	end)
	if _exitType then
		return unpack(_returns)
	end
end
g(true)
"
	);
}

#[test]
fn break_and_continue_in_a_try_after_using_leave_the_using_block() {
	assert_eq!(
		render_file("using", "src/trybreakafter.ts"),
		"for _, i in { 1, 2 } do
	local _exitType, _returns = TS.usingBlock(function(_stack)
		local a = TS.using(_stack, r, false)
		local _exitType_1, _returns_1 = TS.try(function()
			return TS.TRY_BREAK
		end, nil, function()
			print(i)
		end)
		return _exitType_1
	end)
	if _exitType then
		break
	end
end
for _, i in { 1, 2 } do
	local _exitType, _returns = TS.usingBlock(function(_stack)
		local a = TS.using(_stack, r, false)
		local _exitType_1, _returns_1 = TS.try(function()
			return TS.TRY_CONTINUE
		end, nil, function()
			print(i)
		end)
		return _exitType_1
	end)
	if _exitType then
		continue
	end
end
"
	);
}
