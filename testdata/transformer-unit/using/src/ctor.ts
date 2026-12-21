class A {
	constructor(public n: number) {}
}
class B extends A {
	field = 2;
	constructor() {
		super(1);
		using a = r;
		print(a, this.field);
	}
}
new B();
