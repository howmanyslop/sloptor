//!native
type TwoMethods<T> = {
	a: <R>(f: (value: T) => R) => TwoMethods<R>;
	b: <R>(f: (value: T) => R) => TwoMethods<R>;
};

export function twoMethods(x: TwoMethods<number>): void {}

type TwoCallbacks<T> = (a: TwoCallbacks<T[]>, b: TwoCallbacks<T[]>) => TwoCallbacks<T[]>;

export function twoCallbacks(x: { f: TwoCallbacks<number> }): void {}

type ClassValue<T> = { new (): { a: ClassValue<T[]>; b: ClassValue<T[]> }; s: number };

export function classValue(x: ClassValue<number>): void {}

type LinearData<T> = { v: T; a: LinearData<T[]> };

export function linearData(x: LinearData<number>): void {}

type Rotation<A, B, C, D, E, F> = { v: A; n: Rotation<B, C, D, E, F, A> };

export function rotation(x: Rotation<1, "b", 3, "d", 5, "f">): void {}

type BranchingData<T> = { v: T; a: BranchingData<T[]>; b: BranchingData<T[]> };

export function branchingData(x: BranchingData<number>): void {}

type Box<T> = { v: T; get: () => T; map: (f: (v: T) => T) => void };

export function nestedBoxes(x: Box<Box<number>>): void {}

type Resolved<T> = T extends unknown ? { v: T; a: () => Resolved<T[]>; b: () => Resolved<T[]> } : never;

export function resolvedConditional(x: Resolved<number>): void {}

type Swap<A, B> = { a: A; swap: () => Swap<B, A> };

export function deepSwap(x: { p: { q: { r: { t: { s: Swap<number, string> } } } } }): void {}

type DeepSwap<A, B> = { deep: { l2: { l3: { l4: { l5: { v: A } } } } }; swap: () => DeepSwap<B, A> };

export function deepField(x: DeepSwap<number, string>): void {}

type Toggle<T> = {
	deep: { l2: { l3: { l4: { l5: { v: T } } } } };
	other: () => Toggle<T extends number ? string : number>;
};

export function toggle(x: Toggle<number>): void {}

type Rotation7<A, B, C, D, E, F, G> = { v: A; n: Rotation7<B, C, D, E, F, G, A> };

export function sharedLimit(x: {
	a: LinearData<number>;
	b: LinearData<string>;
	c: LinearData<boolean>;
	d: LinearData<undefined>;
	e: LinearData<unknown>;
	r: Rotation7<1, "b", 3, "d", 5, "f", 7>;
}): void {}

type Rotation9<A, B, C, D, E, F, G, H, I> = {
	v: A;
	n: Rotation9<B, C, D, E, F, G, H, I, A>;
	m: Rotation9<B, C, D, E, F, G, H, I, A>;
};

export function branchingRotation(x: Rotation9<1, "b", 3, "d", 5, "f", 7, "h", 9>): void {}

type CycleA<T> = { x: CycleB<T[]>; y: CycleB<T[]> };
type CycleB<T> = { x: CycleC<T[]>; y: CycleC<T[]> };
type CycleC<T> = { x: CycleD<T[]>; y: CycleD<T[]> };
type CycleD<T> = { x: CycleE<T[]>; y: CycleE<T[]> };
type CycleE<T> = { x: CycleA<T[]>; y: CycleA<T[]> };

export function branchingCycle(x: CycleA<number>): void {}
