function f() {
	for (using x of rs) {
		if (x) {
			continue;
		}
		break;
	}
	for (using x of rs) {
		return () => x;
	}
}
f();
