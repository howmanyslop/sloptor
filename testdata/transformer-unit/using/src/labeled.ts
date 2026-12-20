function f() {
	outer: while (true) {
		using a = r;
		while (true) {
			break outer;
		}
	}
}
f();
function g() {
	outer: while (true) {
		using a = r;
		break outer;
	}
}
g();
