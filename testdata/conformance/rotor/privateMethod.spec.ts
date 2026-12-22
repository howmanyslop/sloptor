// ROTOR-OWNED behavioral spec: a call to a `private` method compiles to
// `Class.method(receiver, ...)`, where rbxtsc 3.0.0 writes `receiver:method(...)`, so this spec
// has no byte-parity golden.

class Counter {
	private static total = 0;
	private count = 0;
	readonly first = this.add(1);

	constructor(readonly log: Array<string> = []) {}

	static bump(by: number) {
		return this.addTotal(by) + Counter.addTotal(by);
	}
	static bumpSubclass(by: number) {
		return SubCounter.addTotal(by);
	}
	static getTotal() {
		return Counter.total;
	}
	private static addTotal(by: number) {
		this.total += by;
		return this.total;
	}

	addTo(other: Counter, by: number) {
		return other.add(by);
	}
	addToGeneric<T extends Counter>(other: T, by: number) {
		return other["add"](by);
	}
	addToOptional(other: Counter | undefined, by: number) {
		return other?.add(by);
	}
	addLater(by: number) {
		return () => this.add(by);
	}
	addHidden(by: number) {
		const Counter = by;
		return this.add(Counter);
	}
	private add(by: number) {
		this.count += by;
		return this.count;
	}

	receiver(name: string) {
		this.log.push(name);
		return this;
	}
	ordered() {
		let i = 0;
		this.receiver("a").record((this.log.push("b"), i++), i++);
		this.receiver("c")["record"](this.log.push("d"), i);
	}
	private record(first: number, second: number) {
		this.log.push(`${first},${second}`);
	}

	sum(...values: Array<number>) {
		const [total, size] = this.pair(...values);
		const packed = this.pair(1, 2);
		return [total, size, packed[0], packed[1]];
	}
	private pair(...values: Array<number>) {
		let total = 0;
		for (const value of values) {
			total += value;
		}
		return $tuple(total, values.size());
	}

	async load() {
		return (await this.loadAsync(2)) + 1;
	}
	private async loadAsync(value: number) {
		return value * 2;
	}
	list() {
		const values = new Array<number>();
		for (const value of this.items()) {
			values.push(value);
		}
		return values;
	}
	private *items() {
		yield 1;
		yield 2;
	}

	keyword() {
		return this.end() + this["end"]();
	}
	private end() {
		return "end";
	}
}

class SubCounter extends Counter {}

class Hidden {
	readonly field = this.secret();
	constructor(readonly Hidden: string) {}
	private secret() {
		return "secret";
	}
}

class Outer {
	open(callback: (inner: { peek(outer: Outer): string }) => void) {
		class Inner {
			peek(outer: Outer) {
				return `${this.name()} ${outer.name()}`;
			}
			private name() {
				return "inner";
			}
		}
		callback(new Inner());
	}
	private name() {
		return "outer";
	}
}

const Unnamed = class {
	call() {
		return this.secret();
	}
	private secret() {
		return "unnamed";
	}
};

function replace(_target: object, _key: string, descriptor: { value: Callback }) {
	const original = descriptor.value;
	descriptor.value = (...args: Array<unknown>) => `replaced ${original(...args)}`;
	return descriptor as never;
}

class Decorated {
	call() {
		return this.secret();
	}
	@replace
	private secret() {
		return "secret";
	}
}

class Assigned {
	private bar?(x: number): number;
	constructor() {
		this.bar = function (this: Assigned, x: number) {
			return x + 1;
		};
	}
	baz() {
		return this.bar!(1);
	}
}

function makeTagged(tag: string) {
	return class Tagged {
		same(other: Tagged) {
			return other.id();
		}
		private id() {
			return tag;
		}
	};
}

class Base {}

function mixTag<T extends new (...args: Array<any>) => object>(base: T, tag: string, tags: Array<string>) {
	return class Mixed extends base {
		readonly size = this.push();
		private push() {
			return tags.push(tag);
		}
	};
}

export = () => {
	it("should call on self, another instance and a subclass instance", () => {
		const counter = new Counter();
		const other = new SubCounter();
		expect(counter.first).to.equal(1);
		expect(counter.addTo(counter, 2)).to.equal(3);
		expect(counter.addTo(other, 5)).to.equal(6);
		expect(other.addTo(counter, 1)).to.equal(4);
		expect(counter.addToGeneric(other, 1)).to.equal(7);
		expect(counter.addLater(1)()).to.equal(5);
	});

	it("should call an optional receiver only when it exists", () => {
		const counter = new Counter();
		expect(counter.addToOptional(counter, 1)).to.equal(2);
		expect(counter.addToOptional(undefined, 1)).to.equal(undefined);
	});

	it("should pass the receiver of a static call", () => {
		expect(Counter.bump(1)).to.equal(3);
		expect(Counter.bumpSubclass(10)).to.equal(12);
		expect(Counter.getTotal()).to.equal(2);
	});

	it("should call the method where another value hides the class name", () => {
		expect(new Counter().addHidden(4)).to.equal(5);
		expect(new Hidden("parameter").field).to.equal("secret");
	});

	it("should call each class's own method when the names are equal", () => {
		const outer = new Outer();
		let got = "";
		outer.open((inner) => {
			got = inner.peek(outer);
		});
		expect(got).to.equal("inner outer");
	});

	it("should evaluate the receiver once, before the arguments", () => {
		const log = new Array<string>();
		new Counter(log).ordered();
		expect(log.join(" ")).to.equal("a b 0,1 c d 5,2");
	});

	it("should keep spread arguments and LuaTuple returns", () => {
		expect(new Counter().sum(1, 2, 3).join(",")).to.equal("6,3,3,2");
	});

	it("should call async and generator methods", () => {
		expect(new Counter().load().expect()).to.equal(5);
		expect(new Counter().list().join(",")).to.equal("1,2");
	});

	it("should call a method whose name is a Luau keyword", () => {
		expect(new Counter().keyword()).to.equal("endend");
	});

	it("should call the method of an unnamed class expression", () => {
		expect(new Unnamed().call()).to.equal("unnamed");
	});

	it("should call the function assigned to an optional method", () => {
		expect(new Assigned().baz()).to.equal(2);
	});

	it("should call the method of the receiver's class when a factory makes several classes", () => {
		const first = new (makeTagged("a"))();
		const second = new (makeTagged("b"))();
		expect(first.same(second)).to.equal("b");
		expect(second.same(first)).to.equal("a");
	});

	it("should call the method that the receiver finds when a mixin is applied twice", () => {
		const tags = new Array<string>();
		new (mixTag(mixTag(Base, "inner", tags), "outer", tags))();
		expect(tags.join(",")).to.equal("outer,outer");
	});

	it("should call the method that a method decorator installs", () => {
		expect(new Decorated().call()).to.equal("replaced secret");
	});
};
