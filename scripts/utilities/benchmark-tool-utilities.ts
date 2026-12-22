import { access, mkdir } from "node:fs/promises";
import os from "node:os";
import nodePath from "node:path";
import process from "node:process";
import { regex } from "arktype";
import { exec } from "tinyexec";

import type { Rival } from "./benchmark-statistics-utilities";

/** One command to time, and what the report calls it. */
export interface BenchmarkTool {
	readonly name: string;
	/** The shell command hyperfine times to build one fixture. */
	readonly getCommand: (directory: string, checkers: number) => string;
	readonly version: string;
}

export interface ToolLog {
	readonly start: (message: string) => void;
	readonly success: (message: string) => void;
}

export interface ResolveSloptorOptions {
	readonly build: boolean;
	readonly log: ToolLog;
	readonly reuse: boolean;
	readonly sloptorPath: string | undefined;
	readonly useMise: boolean;
}

export interface ResolveRivalsOptions {
	/** Build tools that have to be built, instead of expecting them to exist. */
	readonly build: boolean;
	readonly log: ToolLog;
	/**
	 * Fixtures being measured. The first one hosts rbxtsc, which is installed
	 * per fixture.
	 */
	readonly projects: ReadonlyArray<string>;
	readonly rbxtscRsPath: string | undefined;
	readonly rbxtsRsPath: string | undefined;
	readonly reuse: boolean;
	/** How sloptor was resolved, so fast mode times the same binary. */
	readonly sloptor: ResolveSloptorOptions;
}

interface RunOptions {
	readonly cwd?: string;
}

export const repositoryRoot = nodePath.resolve(import.meta.dirname, "..", "..");
export const compareDirectory = nodePath.join(repositoryRoot, "benchmarks", "compare");

const RBXTSC_RS_REPOSITORY = "https://github.com/michaelmitchell-bit/rbxtsc-rs";

// The commit the documentation's figures were measured at. rbxtsc-rs has no
// releases, so bump this when you re-measure.
const RBXTSC_RS_COMMIT = "3f53d667153766a60958ec910210d4bf9ba75162";

// Outside the repository on purpose. Inside it, mise and mbx put paths with
// spaces into CC, TMPDIR and the target directory, and the autoconf script
// that rbxtsc-rs's jemalloc dependency builds with can't take any of them. So
// it isn't under the temp directory either.
const RBXTSC_RS_DIRECTORY = nodePath.join(os.homedir(), ".cache", "sloptor-benchmark", "rbxtsc-rs");
const RBXTSC_RS_BINARY = nodePath.join(RBXTSC_RS_DIRECTORY, "target", "rbxts", "rbxtsc-rs");

const RBXTS_RS_REPOSITORY = "https://github.com/rbxts-rs/rbxts-rs";
const RBXTS_RS_COMMIT = "1f83eba0d93dfef4bf984ec57cfc3be653df9b96";
const RBXTS_RS_DIRECTORY = nodePath.join(os.homedir(), ".cache", "sloptor-benchmark", "rbxts-rs");
const RBXTS_RS_BINARY = nodePath.join(
	RBXTS_RS_DIRECTORY,
	"target",
	"release",
	process.platform === "win32" ? "rbxtsc.exe" : "rbxtsc",
);
export const RBXTS_RS_TSCONFIG_NAME = "tsconfig.rbxts-rs.json";

const WHITESPACE_PATTERN = /\s/u;
const ESCAPED_DOUBLE_QUOTE = String.raw`\"`;

export function quoteForHyperfine(value: string): string {
	if (!WHITESPACE_PATTERN.test(value)) return value;
	return `"${value.replaceAll('"', () => ESCAPED_DOUBLE_QUOTE)}"`;
}

export async function runAsync(
	command: string,
	parameters: ReadonlyArray<string>,
	{ cwd = repositoryRoot }: RunOptions = {},
): Promise<string> {
	const result = await exec(command, [...parameters], {
		nodeOptions: { cwd },
		throwOnError: true,
	});

	return result.stdout.trim();
}

function getLocalSloptorBinary(): string {
	const configuredTarget = process.env.CARGO_TARGET_DIR;
	const targetDirectory =
		configuredTarget !== undefined && configuredTarget.length > 0
			? nodePath.resolve(repositoryRoot, configuredTarget)
			: nodePath.join(repositoryRoot, "target");
	const binaryName = process.platform === "win32" ? "sloptor.exe" : "sloptor";
	return nodePath.join(targetDirectory, "release", binaryName);
}

async function findSloptorBinaryAsync({
	build,
	log,
	reuse,
	sloptorPath,
	useMise,
}: ResolveSloptorOptions): Promise<string> {
	if (useMise && sloptorPath !== undefined) {
		throw new Error("Cannot combine --use-mise and --sloptor.");
	}

	if (sloptorPath !== undefined) return nodePath.resolve(repositoryRoot, sloptorPath);
	if (useMise) return runAsync("mise", ["which", "sloptor"]);

	if (!reuse && build) {
		log.start("building release sloptor");
		await runAsync("cargo", ["build", "--locked", "--release", "-p", "rotor_cli"]);
		log.success("built release sloptor");
	}

	return getLocalSloptorBinary();
}

export async function resolveSloptorAsync(options: ResolveSloptorOptions): Promise<BenchmarkTool> {
	const binary = await findSloptorBinaryAsync(options);

	return {
		name: "sloptor",
		getCommand: (directory, checkers) =>
			`${quoteForHyperfine(binary)} build -p ${quoteForHyperfine(directory)} --checkers ${checkers}`,
		version: await runAsync(binary, ["--version"]),
	};
}

async function resolveSloptorFastAsync({ sloptor }: ResolveRivalsOptions): Promise<BenchmarkTool> {
	// The baseline has already been built, so don't build it twice.
	const { getCommand, version } = await resolveSloptorAsync({ ...sloptor, build: false });

	return {
		name: "sloptor-fast",
		getCommand: (directory, checkers) => `${getCommand(directory, checkers)} --fast`,
		version,
	};
}

async function resolveRbxtscAsync({ projects }: ResolveRivalsOptions): Promise<BenchmarkTool> {
	const [project] = projects;
	if (project === undefined) {
		throw new Error("rbxtsc is installed per fixture, so --projects can't be empty.");
	}

	return {
		name: "rbxtsc",
		getCommand: (directory) =>
			`${quoteForHyperfine(nodePath.join(directory, "node_modules", ".bin", "rbxtsc"))} -p ${quoteForHyperfine(directory)}`,
		version: await runAsync(nodePath.join(compareDirectory, project, "node_modules", ".bin", "rbxtsc"), [
			"--version",
		]),
	};
}

async function resolveRbxtsgoAsync(): Promise<BenchmarkTool> {
	const binary = await runAsync("mise", ["which", "rbxtsgo"]);

	return {
		name: "rbxtsgo",
		getCommand: (directory, checkers) =>
			`${quoteForHyperfine(binary)} -p ${quoteForHyperfine(directory)} -checkers ${checkers}`,

		// mise installs each version in a directory named after it.
		version: nodePath.basename(nodePath.dirname(binary)),
	};
}

async function checkPathExistsAsync(path: string): Promise<boolean> {
	try {
		await access(path);
		return true;
	} catch {
		return false;
	}
}

async function buildRbxtscRsAsync(log: ToolLog): Promise<string> {
	if (WHITESPACE_PATTERN.test(RBXTSC_RS_DIRECTORY)) {
		throw new Error(
			`rbxtsc-rs can't be built in ${RBXTSC_RS_DIRECTORY}, because its jemalloc dependency rejects paths with spaces. Build it somewhere else and pass --rbxtsc-rs <path>.`,
		);
	}

	if (!(await checkPathExistsAsync(nodePath.join(RBXTSC_RS_DIRECTORY, ".git")))) {
		log.start("cloning rbxtsc-rs");
		await mkdir(nodePath.dirname(RBXTSC_RS_DIRECTORY), { recursive: true });
		await runAsync("git", ["clone", RBXTSC_RS_REPOSITORY, RBXTSC_RS_DIRECTORY]);
	}

	const checkout = ["-C", RBXTSC_RS_DIRECTORY, "checkout", "--detach", RBXTSC_RS_COMMIT];
	try {
		await runAsync("git", checkout);
	} catch {
		// An older clone doesn't have the pinned commit yet.
		await runAsync("git", ["-C", RBXTSC_RS_DIRECTORY, "fetch", "origin"]);
		await runAsync("git", checkout);
	}

	log.start(`building rbxtsc-rs ${RBXTSC_RS_COMMIT.slice(0, 7)}`);

	// A flag, not CARGO_TARGET_DIR, so a CARGO_TARGET_DIR inherited from the
	// repository's environment can't redirect the build.
	await runAsync(
		"cargo",
		["build", "--locked", "--profile", "rbxts", "--target-dir", nodePath.join(RBXTSC_RS_DIRECTORY, "target")],
		{ cwd: RBXTSC_RS_DIRECTORY },
	);
	log.success("built rbxtsc-rs");

	return RBXTSC_RS_BINARY;
}

/**
 * Rbxtsc-rs has no releases and no `--version`, so a build is identified by
 * the commit of the checkout it was built from..
 *
 * @param binary - Path to a binary built inside an rbxtsc-rs checkout.
 * @returns The checkout's short commit hash, or `unknown` outside a checkout.
 */
async function getRbxtscRsVersionAsync(binary: string): Promise<string> {
	try {
		return await runAsync("git", ["rev-parse", "--short", "HEAD"], { cwd: nodePath.dirname(binary) });
	} catch {
		return "unknown";
	}
}

async function findRbxtscRsBinaryAsync({ build, log, rbxtscRsPath, reuse }: ResolveRivalsOptions): Promise<string> {
	if (rbxtscRsPath !== undefined) return nodePath.resolve(repositoryRoot, rbxtscRsPath);
	if (reuse || !build) return RBXTSC_RS_BINARY;

	return buildRbxtscRsAsync(log);
}

async function resolveRbxtscRsAsync(options: ResolveRivalsOptions): Promise<BenchmarkTool> {
	const binary = await findRbxtscRsBinaryAsync(options);

	return {
		name: "rbxtsc-rs",
		getCommand: (directory, checkers) =>
			`${quoteForHyperfine(binary)} -p ${quoteForHyperfine(directory)} -j ${checkers}`,
		version: await getRbxtscRsVersionAsync(binary),
	};
}

async function buildRbxtsRsAsync(log: ToolLog): Promise<string> {
	if (!(await checkPathExistsAsync(nodePath.join(RBXTS_RS_DIRECTORY, ".git")))) {
		log.start("cloning rbxts-rs");
		await mkdir(nodePath.dirname(RBXTS_RS_DIRECTORY), { recursive: true });
		await runAsync("git", ["clone", RBXTS_RS_REPOSITORY, RBXTS_RS_DIRECTORY]);
	}

	const checkout = ["-C", RBXTS_RS_DIRECTORY, "checkout", "--detach", RBXTS_RS_COMMIT];
	try {
		await runAsync("git", checkout);
	} catch {
		await runAsync("git", ["-C", RBXTS_RS_DIRECTORY, "fetch", "origin"]);
		await runAsync("git", checkout);
	}

	log.start(`building rbxts-rs ${RBXTS_RS_COMMIT.slice(0, 7)}`);

	const cargoArguments = [
		"build",
		"--release",
		"-p",
		"rbxts_cli",
		"--target-dir",
		nodePath.join(RBXTS_RS_DIRECTORY, "target"),
	];

	if (process.platform === "darwin") {
		cargoArguments.push("--features", "notify/macos_kqueue");
	} else {
		cargoArguments.push("--locked");
	}

	await runAsync("cargo", cargoArguments, { cwd: RBXTS_RS_DIRECTORY });
	log.success("built rbxts-rs");

	return RBXTS_RS_BINARY;
}

// oxlint-disable-next-line unicorn/prefer-string-raw -- arkregex
const RBXTS_RS_VERSION_REGEXP = regex("^rbxts-rs-version:\\s*(?<version>\\S+)", "mu");

async function getRbxtsRsVersionAsync(binary: string): Promise<string> {
	try {
		const info = await runAsync(binary, ["--build-info"]);
		const match = RBXTS_RS_VERSION_REGEXP.exec(info);
		if (match?.groups.version !== undefined) return match.groups.version;
	} catch {
		// Fall through to git hash.
	}

	try {
		return await runAsync("git", ["rev-parse", "--short", "HEAD"], { cwd: nodePath.dirname(binary) });
	} catch {
		return "unknown";
	}
}

async function findRbxtsRsBinaryAsync({ build, log, rbxtsRsPath, reuse }: ResolveRivalsOptions): Promise<string> {
	if (rbxtsRsPath !== undefined) return nodePath.resolve(repositoryRoot, rbxtsRsPath);
	if (reuse || !build) return RBXTS_RS_BINARY;

	return buildRbxtsRsAsync(log);
}

async function resolveRbxtsRsAsync(options: ResolveRivalsOptions): Promise<BenchmarkTool> {
	const binary = await findRbxtsRsBinaryAsync(options);

	return {
		name: "rbxts-rs",
		getCommand: (directory, checkers) =>
			`${quoteForHyperfine(binary)} -p ${quoteForHyperfine(nodePath.join(directory, RBXTS_RS_TSCONFIG_NAME))} --checkers ${checkers}`,
		version: await getRbxtsRsVersionAsync(binary),
	};
}

/**
 * Adding a rival means adding it to `RIVALS` and writing its resolver here. The
 * record type makes a missing entry a compile error.
 */
const RIVAL_RESOLVERS: Readonly<Record<Rival, (options: ResolveRivalsOptions) => Promise<BenchmarkTool>>> = {
	"rbxts-rs": resolveRbxtsRsAsync,
	rbxtsc: resolveRbxtscAsync,
	"rbxtsc-rs": resolveRbxtscRsAsync,
	rbxtsgo: resolveRbxtsgoAsync,
	"sloptor-fast": resolveSloptorFastAsync,
};

export async function resolveRivalsAsync(
	rivals: ReadonlyArray<Rival>,
	options: ResolveRivalsOptions,
): Promise<ReadonlyArray<BenchmarkTool>> {
	return Promise.all(rivals.map(async (rival) => RIVAL_RESOLVERS[rival](options)));
}
