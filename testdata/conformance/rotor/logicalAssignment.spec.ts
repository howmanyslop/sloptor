// ROTOR-OWNED behavioral spec: rbxtsc 3.0.0 reads a property or element target
// of `&&=` and `||=` twice and stores on both paths, and re-reads the target of
// a used `??=`, so this spec has no byte-parity golden and is NOT part of the
// shared conformance corpus.
// It is staged into the Lune suite by stageRuntimeSuiteProject.
//
// ECMAScript evaluates the target reference once, reads it once, and stores
// only when it assigns: https://tc39.es/ecma262/#sec-assignment-operators-runtime-semantics-evaluation

interface Log {
	reads: number;
	writes: Array<defined>;
}

function probe(values: Array<defined>) {
	const log: Log = { reads: 0, writes: [] };
	const target = setmetatable(
		{},
		{
			__index: () => {
				log.reads += 1;
				return values[log.reads - 1];
			},
			__newindex: (_self, _key, value) => {
				log.writes.push(value as defined);
			},
		},
	) as Record<string, unknown>;
	return { log, target };
}

export = () => {
	it("should read a property once and store the right side for &&=", () => {
		const { log, target } = probe([7, false]);
		let calls = 0;
		const g = () => {
			calls++;
			return "g";
		};
		const result = (target.f &&= g());
		expect(log.reads).to.equal(1);
		expect(calls).to.equal(1);
		expect(log.writes.size()).to.equal(1);
		expect(log.writes[0]).to.equal("g");
		expect(result).to.equal("g");
	});

	it("should read a property once and store nothing for ||= on a truthy value", () => {
		const { log, target } = probe([7, false]);
		let calls = 0;
		const g = () => {
			calls++;
			return "g";
		};
		const result = (target.f ||= g());
		expect(log.reads).to.equal(1);
		expect(calls).to.equal(0);
		expect(log.writes.size()).to.equal(0);
		expect(result).to.equal(7);
	});

	it("should read a property once and store nothing for &&= on a falsy value", () => {
		const { log, target } = probe([false, 7]);
		let calls = 0;
		const g = () => {
			calls++;
			return "g";
		};
		const result = (target.f &&= g());
		expect(log.reads).to.equal(1);
		expect(calls).to.equal(0);
		expect(log.writes.size()).to.equal(0);
		expect(result).to.equal(false);
	});

	it("should read a property once and store the right side for ||= on a falsy value", () => {
		const { log, target } = probe([0, 7]);
		target.f ||= "g";
		expect(log.reads).to.equal(1);
		expect(log.writes.size()).to.equal(1);
		expect(log.writes[0]).to.equal("g");
	});

	it("should evaluate the object and key of an element target once", () => {
		const { log, target } = probe([7, false]);
		let objects = 0;
		let keys = 0;
		const getTarget = () => {
			objects++;
			return target;
		};
		const key = () => {
			keys++;
			return "f";
		};
		getTarget()[key()] &&= "g";
		expect(objects).to.equal(1);
		expect(keys).to.equal(1);
		expect(log.reads).to.equal(1);
		expect(log.writes.size()).to.equal(1);
		expect(log.writes[0]).to.equal("g");
	});

	it("should evaluate the object of a property target once", () => {
		const { log, target } = probe([7, false]);
		let objects = 0;
		const getTarget = () => {
			objects++;
			return target;
		};
		getTarget().f ||= "g";
		expect(objects).to.equal(1);
		expect(log.reads).to.equal(1);
		expect(log.writes.size()).to.equal(0);
	});

	it("should read a property once and yield the value read for a used ??=", () => {
		const { log, target } = probe([7, 8]);
		let calls = 0;
		const g = () => {
			calls++;
			return "g";
		};
		const result = (target.f ??= g());
		expect(log.reads).to.equal(1);
		expect(calls).to.equal(0);
		expect(log.writes.size()).to.equal(0);
		expect(result).to.equal(7);
	});

	it("should read a property once and yield the value assigned for a used ??=", () => {
		const { log, target } = probe([]);
		const result = (target.f ??= "g");
		expect(log.reads).to.equal(1);
		expect(log.writes.size()).to.equal(1);
		expect(log.writes[0]).to.equal("g");
		expect(result).to.equal("g");
	});

	it("should evaluate the object and key of a used ??= target once", () => {
		const { log, target } = probe([]);
		let objects = 0;
		let keys = 0;
		const getTarget = () => {
			objects++;
			return target;
		};
		const key = () => {
			keys++;
			return "f";
		};
		const result = (getTarget()[key()] ??= "g");
		expect(objects).to.equal(1);
		expect(keys).to.equal(1);
		expect(log.reads).to.equal(1);
		expect(log.writes.size()).to.equal(1);
		expect(result).to.equal("g");
	});

	it("should keep plain table targets working", () => {
		const t: Record<string, number | undefined> = { a: 1, b: 0 };
		t.a &&= 2;
		t.b ||= 3;
		t["c"] ||= 4;
		const d = (t.d ??= 5);
		expect(d).to.equal(5);
		expect(t.d).to.equal(5);
		expect(t.a).to.equal(2);
		expect(t.b).to.equal(3);
		expect(t.c).to.equal(4);
	});
};
