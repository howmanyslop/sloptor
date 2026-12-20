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
declare const r: Disposable;
declare const ar: AsyncDisposable;
declare const rs: Array<Disposable>;
declare const ars: Array<AsyncDisposable>;
interface Instance {
	[Symbol.dispose](): void;
}
interface RBXScriptConnection {
	[Symbol.dispose](): void;
}
