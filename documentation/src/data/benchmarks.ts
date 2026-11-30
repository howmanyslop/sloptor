/**
 * The handful of benchmark numbers the home page and the social card print,
 * read from benchmark-results.json so they can't drift from the benchmarks
 * page.
 *
 * This file imports the JSON with an import attribute and nothing else, so
 * scripts/generate-og-image.ts can load it under plain Node.
 */
import results from "./benchmark-results.json" with { type: "json" };

export interface HeadlineTiming {
	readonly name: string;
	readonly milliseconds: number;
}

/** The largest benchmark project, the one closest to a real game. */
export const HEADLINE_PROJECT = "wide";

const coldReport = results.scenarios.find(({ scenario }) => scenario === "cold");

if (coldReport === undefined) {
	throw new Error('benchmark-results.json has no "cold" scenario.');
}

const coldComparisons = coldReport.comparisons;
const headline = coldComparisons.find(({ project }) => project === HEADLINE_PROJECT);
const headlineSize = results.projects.find(({ name }) => name === HEADLINE_PROJECT);

if (headline === undefined || headlineSize === undefined) {
	throw new Error(`benchmark-results.json has no cold "${HEADLINE_PROJECT}" result.`);
}

/** How many source files the headline project has. */
export const HEADLINE_FILES = headlineSize.files;

const headlineTimings = new Array<HeadlineTiming>();

for (const { name, failed, median } of [headline.sloptor, ...headline.rivals]) {
	if (failed > 0) continue;
	headlineTimings.push({ name, milliseconds: Math.round(median) });
}

/**
 * Every tool that built the headline project from cold, sloptor first, as
 * rounded medians.
 */
export const HEADLINE_TIMINGS: ReadonlyArray<HeadlineTiming> = headlineTimings;

/**
 * The median sloptor cold build of the headline project, in whole
 * milliseconds.
 */
export const HEADLINE_MILLISECONDS = Math.round(headline.sloptor.median);

/** How many runs each median covers. */
export const HEADLINE_RUNS = coldReport.runs;

/** How many benchmark projects there are. */
export const PROJECT_COUNT = results.projects.length;

function getColdSpeedup(rival: string): number {
	let logSum = 0;
	let count = 0;
	for (const { rivals, sloptor } of coldComparisons) {
		const tool = rivals.find(({ name }) => name === rival);
		if (tool === undefined || tool.failed > 0) continue;
		logSum += Math.log(tool.median / sloptor.median);
		count += 1;
	}

	return Math.exp(logSum / count);
}

/**
 * The geometric mean of rbxtsc's cold build time over sloptor's, across every
 * project, rounded.
 */
export const RBXTSC_SPEEDUP = Math.round(getColdSpeedup("rbxtsc"));
