// ROTOR-OWNED behavioral spec: `using` and `await using` are a rotor extension (rbxtsc 3.0.0
// does not compile them), so this spec has no byte-parity golden.
//
// Ported from the TypeScript conformance cases in
// tests/cases/conformance/statements/VariableStatements/usingDeclarations/ (branch release-6.0)
// and src/testRunner/unittests/evaluation/{usingDeclarations,awaitUsingDeclarations}.ts.
// Errors are tables, as Luau adds a position prefix to string errors.

declare global {
	interface SymbolConstructor {
		readonly dispose: unique symbol;
		readonly asyncDispose: unique symbol;
	}
	interface Disposable {
		[Symbol.dispose](): void;
	}
	interface AsyncDisposable {
		[Symbol.asyncDispose](): Promise<void>;
	}
}

interface Resource extends Disposable {
	readonly name: string;
}

function resource(log: Array<string>, name: string): Resource {
	return {
		name,
		[Symbol.dispose]() {
			log.push(`dispose ${name}`);
		},
	};
}

function failingResource(log: Array<string>, name: string, thrown: object): Disposable {
	return {
		[Symbol.dispose]() {
			log.push(`dispose ${name}`);
			throw thrown;
		},
	};
}

function catchError(callback: () => void): unknown {
	try {
		callback();
	} catch (caught) {
		return caught;
	}
	return undefined;
}

const namespaceLog = new Array<string>();

namespace UsingNamespace {
	using a = resource(namespaceLog, "a");
	export const value = a.name;
	namespaceLog.push("body");
}

class Base {
	readonly log: Array<string>;
	constructor(log: Array<string>) {
		this.log = log;
		log.push("super");
	}
}

class Derived extends Base {
	readonly field = this.log.push("field");
	constructor(log: Array<string>) {
		super(log);
		using a = resource(log, "a");
		log.push("body");
	}
}

export = () => {
	it("should dispose in reverse order at the end of the block", () => {
		const log = new Array<string>();
		{
			using a = resource(log, "a");
			log.push("between");
			using b = resource(log, "b"),
				c = resource(log, "c");
			log.push("body");
		}
		log.push("after");
		expect(log.join(",")).to.equal("between,body,dispose c,dispose b,dispose a,after");
	});

	it("should keep statements before the first using outside the block", () => {
		const log = new Array<string>();
		function f() {
			log.push("before");
			using a = resource(log, "a");
			log.push("body");
		}
		f();
		expect(log.join(",")).to.equal("before,body,dispose a");
	});

	it("should return a value after disposing", () => {
		const log = new Array<string>();
		function f() {
			using a = resource(log, "a");
			log.push("body");
			return a.name;
		}
		expect(f()).to.equal("a");
		expect(log.join(",")).to.equal("body,dispose a");
	});

	it("should return from after a second using in the same list", () => {
		const log = new Array<string>();
		function f(early: boolean) {
			using a = resource(log, "a");
			if (early) {
				return 1;
			}
			log.push("between");
			using b = resource(log, "b");
			return 2;
		}
		expect(f(false)).to.equal(2);
		expect(f(true)).to.equal(1);
		expect(log.join(",")).to.equal("between,dispose b,dispose a,dispose a");
	});

	it("should return through nested using blocks", () => {
		const log = new Array<string>();
		function f() {
			using a = resource(log, "a");
			{
				using b = resource(log, "b");
				return 3;
			}
		}
		expect(f()).to.equal(3);
		expect(log.join(",")).to.equal("dispose b,dispose a");
	});

	it("should break out of a loop after disposing", () => {
		const log = new Array<string>();
		let i = 0;
		while (true) {
			i++;
			using a = resource(log, `a${i}`);
			if (i === 2) {
				break;
			}
		}
		log.push("after");
		expect(log.join(",")).to.equal("dispose a1,dispose a2,after");
	});

	it("should continue a loop after disposing", () => {
		const log = new Array<string>();
		for (const i of [1, 2, 3]) {
			using a = resource(log, `a${i}`);
			if (i === 2) {
				continue;
			}
			log.push(`body ${i}`);
		}
		expect(log.join(",")).to.equal("body 1,dispose a1,dispose a2,body 3,dispose a3");
	});

	it("should return from a try after a using in the same list", () => {
		const log = new Array<string>();
		function f() {
			using a = resource(log, "a");
			try {
				return 1;
			} finally {
				log.push("finally");
			}
		}
		expect(f()).to.equal(1);
		expect(log.join(",")).to.equal("finally,dispose a");
	});

	it("should return conditionally from a try after a using in the same list", () => {
		const log = new Array<string>();
		function g(c: boolean) {
			using a = resource(log, "a");
			try {
				if (c) return 1;
			} finally {
				log.push("finally");
			}
			log.push("after");
			return 2;
		}
		expect(g(true)).to.equal(1);
		expect(g(false)).to.equal(2);
		expect(log.join(",")).to.equal("finally,dispose a,finally,after,dispose a");
	});

	it("should break and continue from a try after a using in the same list", () => {
		const log = new Array<string>();
		for (const i of [1, 2]) {
			using a = resource(log, `a${i}`);
			try {
				break;
			} finally {
				log.push(`finally ${i}`);
			}
		}
		for (const i of [1, 2]) {
			using b = resource(log, `b${i}`);
			try {
				continue;
			} finally {
				log.push(`finally ${i}`);
			}
		}
		expect(log.join(",")).to.equal(
			"finally 1,dispose a1,finally 1,dispose b1,finally 2,dispose b2",
		);
	});

	it("should dispose when the block throws and rethrow the same error", () => {
		const log = new Array<string>();
		const thrown = { code: 1 };
		const caught = catchError(() => {
			using a = resource(log, "a");
			throw thrown;
		});
		expect(caught).to.equal(thrown);
		expect(log.join(",")).to.equal("dispose a");
	});

	it("should skip an undefined resource", () => {
		const log = new Array<string>();
		{
			using a = resource(log, "a");
			using b = undefined as Disposable | undefined;
			log.push(b === undefined ? "undefined" : "defined");
		}
		expect(log.join(",")).to.equal("undefined,dispose a");
	});

	it("should dispose earlier resources when an initializer throws", () => {
		const log = new Array<string>();
		const thrown = { code: 2 };
		function fail(): Disposable {
			throw thrown;
		}
		const caught = catchError(() => {
			using a = resource(log, "a");
			using b = fail();
			log.push("unreached");
		});
		expect(caught).to.equal(thrown);
		expect(log.join(",")).to.equal("dispose a");
	});

	it("should suppress the body error when disposal throws", () => {
		const log = new Array<string>();
		const bodyError = { code: 3 };
		const disposeError = { code: 4 };
		const caught = catchError(() => {
			using a = failingResource(log, "a", disposeError);
			throw bodyError;
		}) as { error: unknown; suppressed: unknown };
		expect(caught.error).to.equal(disposeError);
		expect(caught.suppressed).to.equal(bodyError);
		expect(log.join(",")).to.equal("dispose a");
	});

	it("should dispose in a switch case and leave the switch", () => {
		const log = new Array<string>();
		function f(x: number) {
			switch (x) {
				case 1: {
					using a = resource(log, "a");
					log.push("case 1");
					break;
				}
				default: {
					using b = resource(log, "b");
					log.push("default");
				}
			}
			log.push("after");
		}
		f(1);
		f(2);
		expect(log.join(",")).to.equal("case 1,dispose a,after,default,dispose b,after");
	});

	it("should dispose a generator's resource after it finishes", () => {
		const log = new Array<string>();
		function* g() {
			using a = resource(log, "a");
			yield 1;
			log.push("resumed");
			yield 2;
		}
		const values = new Array<number>();
		for (const value of g()) {
			values.push(value);
			log.push(`got ${value}`);
		}
		expect(values.join(",")).to.equal("1,2");
		expect(log.join(",")).to.equal("got 1,resumed,got 2,dispose a");
	});

	it("should read a rest parameter inside the using block", () => {
		const log = new Array<string>();
		function f(...args: Array<number>) {
			using a = resource(log, "a");
			return args[0] + args[1];
		}
		expect(f(2, 3)).to.equal(5);
		expect(log.join(",")).to.equal("dispose a");
	});

	it("should let a closure keep the resource after disposal", () => {
		const log = new Array<string>();
		function f() {
			using a = resource(log, "a");
			return () => a.name;
		}
		const read = f();
		expect(log.join(",")).to.equal("dispose a");
		expect(read()).to.equal("a");
	});

	it("should run field initializers right after super()", () => {
		const log = new Array<string>();
		new Derived(log);
		expect(log.join(",")).to.equal("super,field,body,dispose a");
	});

	it("should dispose at the end of a namespace body and keep its exports", () => {
		expect(UsingNamespace.value).to.equal("a");
		expect(namespaceLog.join(",")).to.equal("body,dispose a");
	});

	it("should await async disposal and fall back to sync disposal", () => {
		const log = new Array<string>();
		async function f() {
			await using a = {
				async [Symbol.asyncDispose]() {
					log.push("async dispose a");
				},
			};
			await using b = resource(log, "b");
			using c = resource(log, "c");
			log.push("body");
		}
		const [success] = f().await();
		expect(success).to.equal(true);
		expect(log.join(",")).to.equal("body,dispose c,dispose b,async dispose a");
	});

	it("should keep a sync using in an async function across await", () => {
		const log = new Array<string>();
		async function step() {
			log.push("step");
		}
		async function f() {
			using a = resource(log, "a");
			await step();
			log.push("body");
		}
		const [success] = f().await();
		expect(success).to.equal(true);
		expect(log.join(",")).to.equal("step,body,dispose a");
	});
};
