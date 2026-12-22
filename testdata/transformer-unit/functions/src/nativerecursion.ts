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
