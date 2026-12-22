import {
	BENCHMARK_RESULTS,
	formatMilliseconds,
	getReport,
	getRival,
	hasTiming,
	RIVAL_NAMES,
} from "./benchmark-results";

import type { ProjectComparison, RivalName, ScenarioName, ToolStatistics } from "./benchmark-results";

export const METRIC_NAMES = ["time", "cpu", "memory", "instructions"] as const;

export type MetricName = (typeof METRIC_NAMES)[number];

export interface Metric {
	readonly format: (value: number) => string;
	readonly label: string;
	readonly noun: string;
	readonly read: (tool: ToolStatistics) => number;
}

export interface SizeLabel {
	readonly meta: string;
	readonly size: string;
}

export interface ToolDetail {
	readonly name: string;

	/** Undefined when the tool failed the project. */
	readonly ratio: number | undefined;
	readonly value: string;
}

export interface ChartRow {
	readonly name: string;
	readonly details: ReadonlyArray<ToolDetail>;
	readonly meta: string;
	readonly "rbxts-rs": number | undefined;
	readonly rbxtsc: number | undefined;
	readonly "rbxtsc-rs": number | undefined;
	readonly rbxtsgo: number | undefined;
	readonly size: string;
	readonly sloptor: number;
	readonly "sloptor-fast": number | undefined;
}

export interface Average {
	/** How many projects the tool built, and so how many the figures cover. */
	readonly count: number;
	readonly high: number;
	readonly low: number;
	readonly mean: number;
}

export const METRICS: Readonly<Record<MetricName, Metric>> = {
	cpu: {
		format: (value) => `${formatMilliseconds(value)} ms`,
		label: "CPU",
		noun: "CPU time",
		read: (tool) => tool.cpu,
	},
	instructions: {
		format: (value) => `${Math.round(value).toLocaleString("en-US")} M`,
		label: "Instructions",
		noun: "instructions",
		read: (tool) => tool.instructions,
	},
	memory: {
		format: (value) => `${value.toFixed(0)} MB`,
		label: "Memory",
		noun: "peak memory",
		read: (tool) => tool.memory,
	},
	time: {
		format: (value) => `${formatMilliseconds(value)} ms`,
		label: "Time",
		noun: "wall time",
		read: (tool) => tool.median,
	},
};

const METRIC_NAME_LIST: ReadonlyArray<string> = METRIC_NAMES;

export function isMetricName(value: string): value is MetricName {
	return METRIC_NAME_LIST.includes(value);
}

function pluralizeFiles(files: number): string {
	return `${files} ${files === 1 ? "file" : "files"}`;
}

export function getSizeLabel(project: string): SizeLabel {
	const size = BENCHMARK_RESULTS.projects.find((candidate) => candidate.name === project);
	if (size === undefined) {
		return { meta: "", size: "" };
	}

	const lines = size.lines >= 1000 ? `${(size.lines / 1000).toFixed(1)}k` : String(size.lines);
	return { meta: pluralizeFiles(size.files), size: `${pluralizeFiles(size.files)} · ${lines} lines` };
}

function getDetail(comparison: ProjectComparison, name: RivalName, metric: Metric): ToolDetail {
	const tool = getRival(comparison, name);
	if (!hasTiming(tool)) {
		return { name, ratio: undefined, value: "failed" };
	}

	return {
		name,
		ratio: metric.read(tool) / metric.read(comparison.sloptor),
		value: metric.format(metric.read(tool)),
	};
}

export function getRows(scenario: ScenarioName, metric: Metric): Array<ChartRow> {
	return getReport(scenario).comparisons.map((comparison) => {
		const label = getSizeLabel(comparison.project);
		const rivals = RIVAL_NAMES.map((name) => getDetail(comparison, name, metric));

		function getRatio(name: RivalName): number | undefined {
			return rivals.find((detail) => detail.name === name)?.ratio;
		}

		return {
			name: comparison.project,
			details: [{ name: "sloptor", ratio: 1, value: metric.format(metric.read(comparison.sloptor)) }, ...rivals],
			meta: label.meta,
			"rbxts-rs": getRatio("rbxts-rs"),
			rbxtsc: getRatio("rbxtsc"),
			"rbxtsc-rs": getRatio("rbxtsc-rs"),
			rbxtsgo: getRatio("rbxtsgo"),
			size: label.size,
			sloptor: 1,
			"sloptor-fast": getRatio("sloptor-fast"),
		};
	});
}

export function getAverage(scenario: ScenarioName, metric: Metric, rival: RivalName): Average {
	const ratios = getReport(scenario)
		.comparisons.flatMap((comparison) => {
			const tool = getRival(comparison, rival);
			return hasTiming(tool) ? [metric.read(tool) / metric.read(comparison.sloptor)] : [];
		})
		.toSorted((left, right) => left - right);

	let logSum = 0;
	for (const ratio of ratios) {
		logSum += Math.log(ratio);
	}

	return {
		count: ratios.length,
		high: ratios.at(-1) ?? 1,
		low: ratios[0] ?? 1,
		mean: Math.exp(logSum / ratios.length),
	};
}
