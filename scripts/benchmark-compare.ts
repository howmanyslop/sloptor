#!/usr/bin/env bun

import { access, mkdir, mkdtemp, readdir, readFile, rm, writeFile } from "node:fs/promises";
import os from "node:os";
import nodePath from "node:path";
import process from "node:process";
import { EnumType } from "@cliffy/command";
import { type } from "arktype";

import { renderScenario, renderSummary, renderTitle } from "$utilities/benchmark-render-utilities";
import { getComparison, isHyperfineOutput, RIVALS, SCENARIOS } from "$utilities/benchmark-statistics-utilities";
import {
	compareDirectory,
	quoteForHyperfine,
	RBXTS_RS_TSCONFIG_NAME,
	resolveRivalsAsync,
	resolveSloptorAsync,
	runAsync,
} from "$utilities/benchmark-tool-utilities";
import { createScriptCommand, parseScriptArgumentsAsync } from "$utilities/command-utilities";

import type {
	BenchmarkSummary,
	HyperfineOutput,
	MachineInfo,
	ProjectComparison,
	ProjectSize,
	Scenario,
	ScenarioReport,
} from "$utilities/benchmark-statistics-utilities";
import type { BenchmarkTool } from "$utilities/benchmark-tool-utilities";

/** What a single hyperfine invocation needs. */
interface MeasureOptions {
	readonly checkers: number;
	readonly out: string;
	readonly reuse: boolean;
	readonly runs: number;
	readonly tools: ReadonlyArray<BenchmarkTool>;
	readonly warmup: number;
}

interface ScenarioOptions extends MeasureOptions {
	readonly projects: ReadonlyArray<string>;
}

interface SummaryOptions {
	readonly checkers: number;
	readonly file: string;
	readonly projects: ReadonlyArray<string>;
	readonly reports: ReadonlyArray<ScenarioReport>;
	readonly tools: ReadonlyArray<BenchmarkTool>;
	readonly warmup: number;
}

const DEFAULT_PROJECTS = ["hello", "algorithms", "containers", "async", "roblox-api", "obby", "wide"];

// Only the keys rewritten for rbxts-rs are declared; arktype keeps the rest.
const parseTsconfig = type("string.json.parse").to({
	"compilerOptions?": { "baseUrl?": "string" },
});

// Everything a build leaves behind, so a cold run starts from nothing.
const BUILD_OUTPUTS = ["out", "include", ".rotor"];

const { command, log } = createScriptCommand(
	"1.5.0",
	"Benchmarks sloptor against rivals on the fixtures in benchmarks/compare. Defaults to building and running the local release sloptor binary; pass --use-mise to opt into mise's sloptor. Needs hyperfine 2.x, mise for rbxtsgo, and `pnpm install --ignore-workspace` run once inside each fixture for rbxtsc. rbxtsc-rs has no releases, so it is cloned and built into ~/.cache/sloptor-benchmark unless you pass --rbxtsc-rs.",
);

async function cleanAsync(project: string): Promise<void> {
	await Promise.all(
		BUILD_OUTPUTS.map(async (name) => {
			await rm(nodePath.join(compareDirectory, project, name), { force: true, recursive: true });
		}),
	);
}

function getMachineInfo(): MachineInfo {
	const cpus = os.cpus();
	return {
		cores: cpus.length,
		cpu: cpus[0]?.model ?? "unknown",
		memoryGiB: Math.round(os.totalmem() / 2 ** 30),
	};
}

async function getProjectSizeAsync(name: string): Promise<ProjectSize> {
	const source = nodePath.join(compareDirectory, name, "src");
	const entries = await readdir(source, { recursive: true });
	const files = entries.filter((entry) => entry.endsWith(".ts") && !entry.endsWith(".d.ts"));
	const contents = await Promise.all(files.map(async (file) => readFile(nodePath.join(source, file), "utf8")));
	const lines = contents.reduce((total, text) => total + text.trimEnd().split("\n").length, 0);

	return { name, files: files.length, lines };
}

async function readHyperfineOutputAsync(path: string): Promise<HyperfineOutput> {
	const parsed = isHyperfineOutput(JSON.parse(await readFile(path, "utf8")));
	if (parsed instanceof type.errors) {
		throw new TypeError(`Unexpected hyperfine output in ${path}: ${parsed.summary}`);
	}

	return parsed;
}

/**
 * Preferred leaf entrypoint paths checked in order for the one-file-edit
 * scenario.
 */
const LEAF_EDIT_CANDIDATES = [
	nodePath.join("src", "main.ts"),
	nodePath.join("src", "client", "main.ts"),
	nodePath.join("src", "client", "main.client.ts"),
];

async function checkFileExistsAsync(path: string): Promise<boolean> {
	try {
		await access(path);
		return true;
	} catch {
		return false;
	}
}

async function resolveEditTargetAsync(directory: string): Promise<string> {
	for (const relative of LEAF_EDIT_CANDIDATES) {
		const candidate = nodePath.join(directory, relative);
		// oxlint-disable-next-line no-await-in-loop -- checking 3 preferred paths in priority order
		if (await checkFileExistsAsync(candidate)) return candidate;
	}

	const source = nodePath.join(directory, "src");
	const entries = await readdir(source, { recursive: true });
	const [first] = entries
		.filter((entry) => entry.endsWith(".ts") && !entry.endsWith(".d.ts"))
		.toSorted((left, right) => left.localeCompare(right));

	if (first === undefined) {
		throw new Error(`No TypeScript source file found under ${source}`);
	}

	return nodePath.join(source, first);
}

interface EditFixtureState {
	readonly originalContent: string;
	readonly prepareCommand: string;
	readonly targetFile: string;
	readonly tempDirectory: string;
}

async function setupEditFixtureAsync(directory: string): Promise<EditFixtureState> {
	const targetFile = await resolveEditTargetAsync(directory);
	const originalContent = await readFile(targetFile, "utf8");
	const temporaryDirectory = await mkdtemp(nodePath.join(os.tmpdir(), "sloptor-bench-edit-"));
	const baseFile = nodePath.join(temporaryDirectory, "base.ts");
	const tickFile = nodePath.join(temporaryDirectory, "tick");

	await writeFile(baseFile, originalContent, "utf8");
	await writeFile(tickFile, "0", "utf8");

	const quotedBase = quoteForHyperfine(baseFile);
	const quotedTick = quoteForHyperfine(tickFile);
	const quotedTarget = quoteForHyperfine(targetFile);

	const prepareCommand =
		process.platform === "win32"
			? `bun -e ${quoteForHyperfine(
					`const fs=require("node:fs");const t=Number(fs.readFileSync(${JSON.stringify(tickFile)},"utf8"))+1;fs.writeFileSync(${JSON.stringify(tickFile)},String(t));fs.writeFileSync(${JSON.stringify(targetFile)},fs.readFileSync(${JSON.stringify(baseFile)},"utf8")+"\\nconst __benchmarkEditTick = "+t+";\\n");`,
				)}`
			: `t=$(( $(cat ${quotedTick}) + 1 )); printf '%s' "$t" > ${quotedTick}; { cat ${quotedBase}; printf '\\nconst __benchmarkEditTick = %s;\\n' "$t"; } > ${quotedTarget}`;

	return { originalContent, prepareCommand, targetFile, tempDirectory: temporaryDirectory };
}

/**
 * A cold build starts from nothing, so each run wipes the build outputs first.
 * A one-file-edit rebuild mutates a single leaf source file before every run.
 * A no-op rebuild leaves the previous run's outputs where they are.
 *
 * @param scenario - The scenario being measured.
 * @param directory - The fixture's directory.
 * @param editPrepare - The prepare command for the `edit` scenario, when active.
 * @returns The hyperfine flags that prepare each run.
 */
function getPrepareParameters(scenario: Scenario, directory: string, editPrepare?: string): ReadonlyArray<string> {
	if (scenario === "cold") {
		const paths = BUILD_OUTPUTS.map((name) => quoteForHyperfine(nodePath.join(directory, name)));
		return ["--prepare", `rm -rf ${paths.join(" ")}`];
	}

	if (scenario === "edit" && editPrepare !== undefined) {
		return ["--prepare", editPrepare];
	}

	return [];
}

async function writeRbxtsRsTsconfigAsync(directory: string): Promise<string> {
	const path = nodePath.join(directory, "tsconfig.json");
	const config = parseTsconfig(await readFile(path, "utf8"));
	if (config instanceof type.errors) {
		throw new TypeError(`Unexpected tsconfig in ${path}: ${config.summary}`);
	}

	const baseUrl = config.compilerOptions?.baseUrl;
	// JSON.stringify drops undefined properties, removing them from the file.
	const compilerOptions = {
		...config.compilerOptions,
		baseUrl: undefined,
		downlevelIteration: undefined,
		module: "preserve",
		moduleResolution: "bundler",
		...(baseUrl === undefined ? undefined : { paths: { "*": [`./${baseUrl}/*`] } }),
	};

	const targetPath = nodePath.join(directory, RBXTS_RS_TSCONFIG_NAME);
	await writeFile(targetPath, `${JSON.stringify({ ...config, compilerOptions }, undefined, "\t")}\n`, "utf8");
	return targetPath;
}

async function measureAsync(
	project: string,
	scenario: Scenario,
	{ checkers, out, reuse, runs, tools, warmup }: MeasureOptions,
): Promise<HyperfineOutput> {
	const directory = nodePath.join(compareDirectory, project);
	const output = nodePath.join(out, `${scenario}-${project}.json`);
	if (reuse) return readHyperfineOutputAsync(output);

	const editFixture = scenario === "edit" ? await setupEditFixtureAsync(directory) : undefined;
	const rbxtsRsTsconfig = tools.some((tool) => tool.name === "rbxts-rs")
		? await writeRbxtsRsTsconfigAsync(directory)
		: undefined;

	const parameters = [
		"-N",
		"--warmup",
		String(warmup),
		"--runs",
		String(runs),

		// A rival that rejects a fixture exits 1 on every run. Keep timing, and
		// the exit codes land in the export as `failed`.
		"--ignore-failure=1",
		"--export-json",
		output,
		...getPrepareParameters(scenario, directory, editFixture?.prepareCommand),
		...tools.flatMap((tool) => ["-n", tool.name, tool.getCommand(directory, checkers)]),
	];

	await cleanAsync(project);

	try {
		await runAsync("hyperfine", parameters);
	} finally {
		if (editFixture !== undefined) {
			await writeFile(editFixture.targetFile, editFixture.originalContent, "utf8");
			await rm(editFixture.tempDirectory, { force: true, recursive: true });
		}

		if (rbxtsRsTsconfig !== undefined) {
			await rm(rbxtsRsTsconfig, { force: true });
		}

		await cleanAsync(project);
	}

	return readHyperfineOutputAsync(output);
}

async function runScenarioAsync(
	scenario: Scenario,
	{ projects, ...options }: ScenarioOptions,
): Promise<ScenarioReport> {
	const comparisons = new Array<ProjectComparison>();

	for (const project of projects) {
		log.start(`${project} · ${scenario}`);

		// oxlint-disable-next-line no-await-in-loop -- benchmarks must run one at a time or they skew each other
		const output = await measureAsync(project, scenario, options);
		comparisons.push(getComparison(project, output));
	}

	// A reused export may hold a different run count than the flag.
	return {
		checkers: options.checkers,
		comparisons,
		runs: comparisons[0]?.sloptor.runs ?? options.runs,
		scenario,
	};
}

async function writeSummaryAsync({ checkers, file, projects, reports, tools, warmup }: SummaryOptions): Promise<void> {
	const summary: BenchmarkSummary = {
		checkers,
		hyperfine: await runAsync("hyperfine", ["--version"]),
		machine: getMachineInfo(),
		projects: await Promise.all(projects.map(async (project) => getProjectSizeAsync(project))),
		scenarios: reports,
		tools: tools.map(({ name, version }) => ({ name, version })),
		warmup,
	};

	await mkdir(nodePath.dirname(file), { recursive: true });
	await writeFile(file, `${JSON.stringify(summary, undefined, "\t")}\n`);
}

command
	.type("scenario", new EnumType(SCENARIOS))
	.type("rival", new EnumType(RIVALS))
	.option("--projects <projects:string[]>", "Fixtures to benchmark.", { default: DEFAULT_PROJECTS })
	.option(
		"--against <rivals:rival[]>",
		"What to measure sloptor against; sloptor-fast is sloptor --fast. rbxtsc is much slower, so drop it for quick runs.",
		{
			default: [...RIVALS],
		},
	)
	.option(
		"--scenarios <scenarios:scenario[]>",
		"Cold builds wipe outputs first; edit mutates one leaf file per run; incremental changes nothing.",
		{
			default: [...SCENARIOS],
		},
	)
	.option("--runs <runs:integer>", "Timed runs per command.", { default: 40 })
	.option("--warmup <warmup:integer>", "Untimed warmup runs per command.", { default: 5 })
	.option(
		"--checkers <checkers:integer>",
		"Checker count handed to sloptor, rbxtsgo, and rbxtsc-rs. rbxtsc has no such flag.",
		{
			default: 4,
		},
	)
	.option("--out <directory:string>", "Where the raw hyperfine JSON goes.", {
		default: nodePath.join(compareDirectory, "results"),
	})
	.option("--reuse", "Read the hyperfine JSON already in --out instead of running anything.")
	.option("--use-mise", "Resolve sloptor through `mise which sloptor` instead of the local release binary.")
	.option("--sloptor <path:string>", "Explicit path to a sloptor binary (overrides local build and --use-mise).")
	.option(
		"--rbxtsc-rs <path:string>",
		"Explicit path to an rbxtsc-rs binary. Without it, the pinned commit is cloned into ~/.cache/sloptor-benchmark and built.",
	)
	.option(
		"--rbxts-rs <path:string>",
		"Explicit path to an rbxts-rs binary. Without it, the pinned commit is cloned into ~/.cache/sloptor-benchmark and built.",
	)
	.option("--no-build", "Don't build sloptor, rbxtsc-rs, or rbxts-rs. Use whatever binary is already there.")
	.option("--summary <file:string>", "Also write the documentation site's data to this file.")
	.action(
		async ({
			against,
			build,
			checkers,
			out,
			projects,
			rbxtscRs: rbxtscRsPath,
			rbxtsRs: rbxtsRsPath,
			reuse,
			runs,
			scenarios,
			sloptor: sloptorPath,
			summary,
			useMise,
			warmup,
		}) => {
			try {
				const isReuse = reuse === true;
				// An inherited TSRS_FAST would turn the baseline into fast mode.
				delete process.env.TSRS_FAST;

				const sloptorOptions = { build, log, reuse: isReuse, sloptorPath, useMise: useMise === true };
				const sloptor = await resolveSloptorAsync(sloptorOptions);
				const rivals = await resolveRivalsAsync(against, {
					build,
					log,
					projects,
					rbxtscRsPath,
					rbxtsRsPath,
					reuse: isReuse,
					sloptor: sloptorOptions,
				});
				const tools = [sloptor, ...rivals];

				await mkdir(out, { recursive: true });
				console.log(`${renderTitle(tools)}\n`);

				const reports = new Array<ScenarioReport>();
				for (const scenario of scenarios) {
					// oxlint-disable-next-line no-await-in-loop -- scenarios share the machine, so they can't overlap either
					const report = await runScenarioAsync(scenario, {
						checkers,
						out,
						projects,
						reuse: isReuse,
						runs,
						tools,
						warmup,
					});

					reports.push(report);
					console.log(`\n${renderScenario(report)}\n`);
				}

				console.log(renderSummary(reports));

				if (summary !== undefined) {
					await writeSummaryAsync({ checkers, file: summary, projects, reports, tools, warmup });
					log.success(`Wrote ${summary}`);
				}
			} catch (error) {
				log.fail(error instanceof Error ? error.message : String(error));
				process.exitCode = 1;
			}
		},
	);

await parseScriptArgumentsAsync(command);
