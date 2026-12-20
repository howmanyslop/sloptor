class C {
	[Symbol.dispose]() {}
}
const o = {
	[Symbol.asyncDispose]: async () => {},
};
function g(Symbol: { dispose: number }) {
	return Symbol.dispose;
}
print(new C(), o, g({ dispose: 1 }));
r[Symbol.dispose]();
