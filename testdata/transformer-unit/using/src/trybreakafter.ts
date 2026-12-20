for (const i of [1, 2]) {
	using a = r;
	try {
		break;
	} finally {
		print(i);
	}
}
for (const i of [1, 2]) {
	using a = r;
	try {
		continue;
	} finally {
		print(i);
	}
}
