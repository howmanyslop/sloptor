function g(c: boolean) {
	using a = r;
	try {
		if (c) return 1;
	} finally {
	}
	print("after");
	return 2;
}
g(true);
