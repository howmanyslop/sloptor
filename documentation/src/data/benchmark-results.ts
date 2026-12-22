import summary from "./benchmark-results.json";

export type BenchmarkSummary = typeof summary;

export type ScenarioReport = BenchmarkSummary["scenarios"][number];

export type ProjectComparison = ScenarioReport["comparisons"][number];

export type ToolStatistics = ProjectComparison["sloptor"];

const KNOWN_RIVAL_NAMES = ["sloptor-fast", "rbxtsgo", "rbxtsc-rs", "rbxts-rs", "rbxtsc"] as const;

export type RivalName = (typeof KNOWN_RIVAL_NAMES)[number];

/** The rivals that every scenario and project in the results has a run for. */
export const RIVAL_NAMES: ReadonlyArray<RivalName> = KNOWN_RIVAL_NAMES.filter((name) =>
	summary.scenarios.every(({ comparisons }) =>
		comparisons.every(({ rivals }) => rivals.some((rival) => rival.name === name)),
	),
);

export const HAS_FAST_MODE = RIVAL_NAMES.includes("sloptor-fast");

export const SCENARIO_NAMES = ["cold", "edit", "incremental"] as const;

export type ScenarioName = (typeof SCENARIO_NAMES)[number];

export const SCENARIO_LABELS: Readonly<Record<ScenarioName, string>> = {
	cold: "Cold build",
	edit: "One-file edit",
	incremental: "No-op rebuild",
};

const SCENARIO_NAME_LIST: ReadonlyArray<string> = SCENARIO_NAMES;

export function isScenarioName(value: string): value is ScenarioName {
	return SCENARIO_NAME_LIST.includes(value);
}

export const BENCHMARK_RESULTS: BenchmarkSummary = summary;

export function getReport(scenario: ScenarioName): ScenarioReport {
	const report = summary.scenarios.find((candidate) => candidate.scenario === scenario);
	if (report === undefined) {
		throw new Error(`benchmark-results.json has no "${scenario}" scenario.`);
	}

	return report;
}

export function getRival({ project, rivals }: ProjectComparison, name: RivalName): ToolStatistics {
	const rival = rivals.find((candidate) => candidate.name === name);
	if (rival === undefined) {
		throw new Error(`benchmark-results.json has no ${name} result for ${project}.`);
	}

	return rival;
}

/**
 * A tool that exited non-zero never built the project, so its timing is how
 * fast it gave up and says nothing about building.
 *
 * @param tool - The measured tool.
 * @returns Whether every run succeeded.
 */
export function hasTiming(tool: ToolStatistics): boolean {
	return tool.failed === 0;
}

/**
 * Lists the projects a tool failed to build in a scenario.
 *
 * @param scenario - The scenario to look in.
 * @param name - The rival to look for.
 * @returns The project names, in benchmark order.
 */
export function getFailedProjects(scenario: ScenarioName, name: RivalName): ReadonlyArray<string> {
	return getReport(scenario).comparisons.flatMap((comparison) =>
		hasTiming(getRival(comparison, name)) ? [] : [comparison.project],
	);
}

export function getToolVersion(name: string): string {
	return summary.tools.find((tool) => tool.name === name)?.version ?? "unknown";
}

export function formatMilliseconds(milliseconds: number): string {
	return milliseconds >= 100 ? milliseconds.toFixed(0) : milliseconds.toFixed(1);
}

export function formatRatio(ratio: number): string {
	return ratio >= 10 ? ratio.toFixed(1) : ratio.toFixed(2);
}
