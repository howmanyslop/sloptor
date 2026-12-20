function f() {
	outer: while (true) {
		for (using a = r; ; ) {
			break outer;
		}
	}
	inner: for (using x of rs) {
		continue inner;
	}
}
f();
