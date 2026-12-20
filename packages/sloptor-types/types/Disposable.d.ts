/// <reference no-default-lib="true"/>
/// <reference types="@rbxts/types"/>

interface Disposable {
	[Symbol.dispose](): void;
}

interface AsyncDisposable {
	[Symbol.asyncDispose](): Promise<void>;
}

interface SuppressedError {
	/** The error thrown by the dispose method. */
	error: unknown;
	/** The error that was being thrown when the dispose method threw. */
	suppressed: unknown;
	message: string;
}

interface SuppressedErrorConstructor {
	new (error: unknown, suppressed: unknown, message?: string): SuppressedError;
	readonly prototype: SuppressedError;
}
declare const SuppressedError: SuppressedErrorConstructor;

interface Instance {
	/** Destroys the instance. */
	[Symbol.dispose](): void;
}

interface RBXScriptConnection {
	/** Disconnects the connection. */
	[Symbol.dispose](): void;
}
