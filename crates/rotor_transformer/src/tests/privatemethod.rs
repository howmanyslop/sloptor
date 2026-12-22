//! A call to a `private` method names the class: `Class.method(receiver, ...args)`.

use super::{render_list, with_source_file};
use crate::sourcefile::transform_source_file;

/// The whole file's Luau.
fn render_source(source: &str) -> String {
	with_source_file(source, true, |state, _| {
		let statements = transform_source_file(state);
		let diagnostics = state.diags.flush();
		assert!(diagnostics.is_empty(), "unexpected diagnostics: {diagnostics:?}");
		assert!(
			state.internal_error().is_none(),
			"internal error: {:?}",
			state.internal_error()
		);
		render_list(state, statements)
	})
}

/// Asserts that the file's Luau holds `want`, whole lines with their indentation.
#[track_caller]
fn assert_emits(source: &str, want: &str) {
	let got = render_source(source);
	assert!(
		format!("\n{got}").contains(&format!("\n{want}")),
		"missing:\n{want}\nin:\n{got}"
	);
}

/// [`assert_emits`] for `members` next to the private members of a class `Foo`.
#[track_caller]
fn assert_foo_emits(members: &str, want: &str) {
	assert_emits(
		&format!(
			"class Foo {{
	private bar(x: number) {{ return x + 1; }}
	private static helper(x: number) {{ return x; }}
	{members}
}}
class Sub extends Foo {{}}
print(Foo, Sub);"
		),
		want,
	);
}

#[test]
fn self_and_other_instance() {
	assert_foo_emits(
		"baz(other: Foo) { return this.bar(1) + other.bar(2); }",
		"	function Foo:baz(other)
		return Foo.bar(self, 1) + Foo.bar(other, 2)
	end
",
	);
}

#[test]
fn string_literal_element_access() {
	assert_foo_emits(
		r#"baz(other: Foo) { return this["bar"](1) + other["bar"](2); }"#,
		"	function Foo:baz(other)
		return Foo.bar(self, 1) + Foo.bar(other, 2)
	end
",
	);
}

#[test]
fn element_access_evaluates_a_call_receiver_inline() {
	assert_foo_emits(
		r#"next() { return this; }
	baz() { return this.next()["bar"](1); }"#,
		"	function Foo:baz()
		return Foo.bar(self:next(), 1)
	end
",
	);
}

#[test]
fn computed_key_keeps_the_index() {
	assert_foo_emits(
		r#"baz(key: "bar") { return this[key](1); }"#,
		"	function Foo:baz(key)
		return self[key](self, 1)
	end
",
	);
}

#[test]
fn private_statics() {
	assert_foo_emits(
		"static viaThis() { return this.helper(1); }
	static viaClass() { return Foo.helper(1); }
	static viaSubclass() { return Sub.helper(1); }",
		"	function Foo:viaThis()
		return Foo.helper(self, 1)
	end
	function Foo:viaClass()
		return Foo.helper(Foo, 1)
	end
	function Foo:viaSubclass()
		return Foo.helper(Sub, 1)
	end
",
	);
}

#[test]
fn subclass_generic_and_polymorphic_receivers() {
	assert_foo_emits(
		"sub(other: Sub) { return other.bar(1); }
	generic<T extends Foo>(other: T) { return other.bar(1); }
	poly(other: this) { return other.bar(1); }
	union(other: Foo | Sub) { return other.bar(1); }",
		"	function Foo:sub(other)
		return Foo.bar(other, 1)
	end
	function Foo:generic(other)
		return Foo.bar(other, 1)
	end
	function Foo:poly(other)
		return Foo.bar(other, 1)
	end
	function Foo:union(other)
		return Foo.bar(other, 1)
	end
",
	);
}

#[test]
fn generic_class_and_overloads() {
	assert_emits(
		"class Box<T> {
	constructor(private value: T) {}
	private get(): T;
	private get(fallback: T): T;
	private get(fallback?: T) { return this.value ?? fallback; }
	both(other: Box<string>) { return [this.get(), other.get(\"a\")]; }
}
print(Box);",
		"	function Box:both(other)
		return { Box.get(self), Box.get(other, \"a\") }
	end
",
	);
}

#[test]
fn method_without_a_body_keeps_the_method_call() {
	assert_emits(
		"class Foo {
	private bar?(x: number): number;
	constructor() { this.bar = function (this: Foo, x: number) { return x + 1; }; }
	baz() { return this.bar!(1); }
	element() { return this[\"bar\"]!(1); }
}
print(Foo);",
		"	function Foo:baz()
		return self:bar(1)
	end
	function Foo:element()
		return self.bar(self, 1)
	end
",
	);
}

#[test]
fn members_that_are_not_private_methods_keep_the_method_call() {
	assert_foo_emits(
		"protected prot() {}
	pub() {}
	private arrow = () => {};
	private callback(this: void) {}
	baz(other: { bar(x: number): number }) {
		this.prot();
		this.pub();
		this.arrow();
		this.callback();
		other.bar(1);
	}",
		"	function Foo:baz(other)
		self:prot()
		self:pub()
		self.arrow()
		self.callback()
		other:bar(1)
	end
",
	);
}

#[test]
fn hidden_class_name_keeps_the_method_call() {
	assert_foo_emits(
		"block() { const Foo = 1; print(Foo); return this.bar(1); }
	param(Foo: number) { return this.bar(Foo); }",
		"	function Foo:block()
		local Foo = 1
		print(Foo)
		return self:bar(1)
	end
	function Foo:param(Foo)
		return self:bar(Foo)
	end
",
	);
	assert_foo_emits(
		"inner() { class Foo {} print(Foo); return this.bar(1); }",
		"		print(Foo)
		return self:bar(1)
",
	);
	assert_foo_emits(
		"closure() { return (Foo: number) => this[\"bar\"](Foo); }",
		"	function Foo:closure()
		return function(Foo)
			return self.bar(self, Foo)
		end
	end
",
	);
}

#[test]
fn block_local_hides_the_class_only_in_its_block() {
	assert_foo_emits(
		"baz() {
		{ const Foo = 1; print(Foo, this.bar(1)); }
		type Foo = number;
		return this.bar(2);
	}",
		"	function Foo:baz()
		do
			local Foo = 1
			print(Foo, self:bar(1))
		end
		return Foo.bar(self, 2)
	end
",
	);
}

#[test]
fn constructor_locals_hide_the_class_from_property_initializers() {
	assert_emits(
		"class Foo {
	field = this.bar();
	constructor(Foo: number) { print(Foo); }
	private bar() { return 1; }
}
print(Foo);",
		"	function Foo:constructor(Foo)
		self.field = self:bar()
",
	);
	assert_emits(
		"class Outer {
	private priv() { return 1; }
	make(outer: Outer) {
		return class {
			field = outer.priv();
			constructor(Outer: number) { print(Outer); }
		};
	}
}
print(Outer);",
		"				self.field = outer:priv()
",
	);
}

#[test]
fn named_function_expression_argument_does_not_hide_the_class() {
	assert_emits(
		"class Foo {
	private bar(callback: () => void) { callback(); }
	baz() { this.bar(function Foo() {}); }
}
print(Foo);",
		"	function Foo:baz()
		local _self = self
		local function Foo_1()
		end
		Foo.bar(_self, Foo_1)
	end
",
	);
}

#[test]
fn every_part_of_the_class_body() {
	assert_foo_emits(
		"field = this.bar(1);
	constructor() { this.bar(3); }",
		"	function Foo:constructor()
		self.field = Foo.bar(self, 1)
		Foo.bar(self, 3)
	end
",
	);
	assert_foo_emits(
		"static count = this.helper(1);
	static { Foo.helper(2); }",
		"	Foo.count = Foo.helper(Foo, 1)
	do
		Foo.helper(Foo, 2)
	end
",
	);
	assert_foo_emits(
		"baz() { return () => this.bar(1); }",
		"	function Foo:baz()
		return function()
			return Foo.bar(self, 1)
		end
	end
",
	);
}

#[test]
fn class_expressions() {
	assert_emits(
		"const Alias = class Named {
	private bar() {}
	baz() { this.bar(); }
};
print(Alias);",
		"	function Named:baz()
		Named.bar(self)
	end
",
	);
	assert_emits(
		"const Alias = class {
	private bar() {}
	baz(Alias: number) { this.bar(); }
};
print(Alias);",
		"	function _class:baz(Alias)
		_class.bar(self)
	end
",
	);
}

#[test]
fn exported_classes() {
	for head in ["export class Foo", "export default class Foo"] {
		assert_emits(
			&format!("{head} {{ private bar() {{}} baz() {{ this.bar(); }} hidden(Foo: number) {{ this.bar(); }} }}"),
			"	function Foo:baz()
		Foo.bar(self)
	end
	function Foo:hidden(Foo)
		self:bar()
	end
",
		);
	}
	assert_emits(
		"export default class { private bar() {} baz() { this.bar(); } }",
		"	function default:baz()
		default.bar(self)
	end
",
	);
}

#[test]
fn class_in_a_namespace() {
	assert_emits(
		"namespace Space {
	export class Foo { private bar() {} baz() { this.bar(); } }
}
print(Space);",
		"		function Foo:baz()
			Foo.bar(self)
		end
",
	);
}

#[test]
fn nested_class_calls_the_private_method_of_the_outer_class() {
	assert_emits(
		"class Outer {
	private priv() {}
	make() {
		class Inner { run(outer: Outer) { outer.priv(); } }
		return Inner;
	}
}
print(Outer);",
		"			function Inner:run(outer)
				Outer.priv(outer)
			end
",
	);
}

const FOO: &str = "class Foo { private bar() {} baz(other: Foo) { this.bar(); other.bar(); } }";

#[test]
fn class_that_can_run_again_keeps_the_method_call() {
	for source in [
		format!("function make() {{ return {FOO}; }} print(make);"),
		format!("const make = () => {FOO}; print(make);"),
		format!("class Outer {{ make() {{ return {FOO}; }} }} print(Outer);"),
		format!("class Outer {{ constructor() {{ {FOO} print(Foo); }} }} print(Outer);"),
		format!("class Outer {{ made = {FOO}; }} print(Outer);"),
		format!("for (const i of [1, 2]) {{ {FOO} print(Foo, i); }}"),
		format!("for (let i = 0; i < 2; i++) {{ {FOO} print(Foo); }}"),
		format!("while (true) {{ {FOO} print(Foo); }}"),
		format!("do {{ {FOO} print(Foo); }} while (true);"),
	] {
		let got = render_source(&source);
		assert!(
			got.contains("self:bar()") && got.contains("other:bar()"),
			"{source}\n{got}"
		);
	}
}

#[test]
fn class_that_runs_once_names_the_class() {
	for source in [
		format!("{{ {FOO} print(Foo); }}"),
		format!("if (print !== undefined) {{ {FOO} print(Foo); }}"),
		format!("class Outer {{ static {{ {FOO} print(Foo); }} }} print(Outer);"),
		format!("class Outer {{ static made = {FOO}; }} print(Outer);"),
	] {
		let got = render_source(&source);
		assert!(
			got.contains("Foo.bar(self)") && got.contains("Foo.bar(other)"),
			"{source}\n{got}"
		);
	}
}

#[test]
fn class_decorator_keeps_the_method_call() {
	assert_emits(
		"declare function decorate(target: unknown): void;
@decorate
class Foo { private bar() {} baz() { this.bar(); this[\"bar\"](); } }
print(Foo);",
		"	function Foo:baz()
		self:bar()
		self.bar(self)
	end
",
	);
}

#[test]
fn method_decorator_still_names_the_class() {
	assert_emits(
		"declare function decorate(target: unknown, key: string, descriptor: unknown): void;
class Foo { @decorate private bar() {} baz() { this.bar(); } }
print(Foo);",
		"	function Foo:baz()
		Foo.bar(self)
	end
",
	);
}

#[test]
fn decorators_and_computed_names_keep_the_method_call() {
	assert_emits(
		"declare function decorate(value: number): (target: unknown, key: string, descriptor: unknown) => void;
class Foo {
	private static helper() { return 1; }
	@decorate(Foo.helper()) run() {}
}
print(Foo);",
		"	local _descriptor = decorate(Foo:helper())(Foo, \"run\", {
",
	);
	assert_emits(
		"declare function decorate(value: number): (target: unknown, key: string, index: number) => void;
class Foo {
	private static helper() { return 1; }
	run(@decorate(Foo.helper()) value: number) {}
}
print(Foo);",
		"	decorate(Foo:helper())(Foo, \"run\", 0)
",
	);
}

#[test]
fn heritage_clause_keeps_the_method_call() {
	assert_emits(
		"declare function base(callback: (foo: Foo) => void): new () => object;
class Foo extends base((foo) => foo.bar()) { private bar() {} }
print(Foo);",
		"	local super = base(function(foo)
		return foo:bar()
	end)
",
	);
}

#[test]
fn computed_object_key_in_a_method_names_the_class() {
	assert_foo_emits(
		"baz() { return { [this.bar(1)]: true }; }",
		"			[Foo.bar(self, 1)] = true,
",
	);
}

#[test]
fn optional_calls() {
	assert_foo_emits(
		"baz(other?: Foo) { return other?.bar(1); }
	element(other?: Foo) { other?.[\"bar\"](1); }",
		"	function Foo:baz(other)
		local _result = other
		if _result ~= nil then
			_result = Foo.bar(_result, 1)
		end
		return _result
	end
	function Foo:element(other)
		local _result = other
		if _result ~= nil then
			Foo.bar(_result, 1)
		end
	end
",
	);
	assert_foo_emits(
		"baz() { return this.bar?.(1); }",
		"	function Foo:baz()
		local _self = self
		local _result = _self.bar
		if _result ~= nil then
			_result = _result(_self, 1)
		end
		return _result
	end
",
	);
}

#[test]
fn argument_prerequisites_run_after_the_receiver() {
	assert_foo_emits(
		"next() { return this; }
	baz(i: number) { return this.next().bar(i++); }
	element(i: number) { return this.next()[\"bar\"](i++); }",
		"	function Foo:baz(i)
		local _ = self:next()
		local _original = i
		i += 1
		return Foo.bar(_, _original)
	end
	function Foo:element(i)
		local _ = self:next()
		local _original = i
		i += 1
		return Foo.bar(_, _original)
	end
",
	);
}

#[test]
fn lua_tuple_returns() {
	assert_emits(
		"class Foo {
	private pair() { return $tuple(1, 2); }
	baz() {
		const [a, b] = this.pair();
		const packed = this.pair();
		return [a, b, packed];
	}
}
print(Foo);",
		"	function Foo:baz()
		local a, b = Foo.pair(self)
		local packed = { Foo.pair(self) }
",
	);
}

#[test]
fn spread_arguments() {
	assert_emits(
		"class Foo {
	private bar(...values: Array<number>) { return values.size(); }
	baz(values: Array<number>) { return this.bar(0, ...values); }
}
print(Foo);",
		"		return Foo.bar(self, 0, unpack(values))
",
	);
}

#[test]
fn async_and_generator_methods() {
	assert_emits(
		"class Foo {
	private async load() { return 1; }
	private *items() { yield 1; }
	async baz() { return (await this.load()) + this.items().next().value!; }
}
print(Foo);",
		"		return (TS.await(Foo.load(self))) + Foo.items(self).next().value
",
	);
}

#[test]
fn luau_keyword_name() {
	assert_emits(
		"class Foo {
	private end() {}
	next() { return this; }
	baz() { this.end(); this.next().end(); }
}
print(Foo);",
		"	function Foo:baz()
		Foo[\"end\"](self)
		Foo[\"end\"](self:next())
	end
",
	);
}

#[test]
fn call_outside_the_class_keeps_the_method_call() {
	assert_emits(
		"class Foo { private bar() {} }
const foo = new Foo();
foo[\"bar\"]();",
		"foo.bar(foo)
",
	);
	assert_emits(
		"class Foo { private static bar() { return Foo; } }
class Sub extends Foo {}
class Baz extends Sub[\"bar\"]() {}
print(Baz);",
		"	local super = Sub.bar(Sub)
",
	);
}
