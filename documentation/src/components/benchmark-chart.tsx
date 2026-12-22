import { Predicate } from "effect";
import { Bar, BarChart, CartesianGrid, LabelList, ResponsiveContainer, Tooltip, XAxis, YAxis } from "recharts";

import { formatRatio, HAS_FAST_MODE } from "$data/benchmark-results";

import { BenchmarkProjectTick } from "./benchmark-project-tick";
import { BenchmarkTooltip } from "./benchmark-tooltip";

import type { ReactNode } from "react";
import type { RenderableText } from "recharts";

import type { ChartRow } from "$data/benchmark-metrics";

interface BenchmarkChartProperties {
	animate: boolean;
	rows: ReadonlyArray<ChartRow>;
}

interface Series {
	readonly name: "rbxts-rs" | "rbxtsc" | "rbxtsc-rs" | "rbxtsgo" | "sloptor" | "sloptor-fast";
	readonly color: string;
	readonly dash: string | undefined;
	readonly delay: number;
}

const SERIES: ReadonlyArray<Series> = [
	{ name: "sloptor", color: "var(--data-1)", dash: undefined, delay: 0 },
	{ name: "sloptor-fast", color: "var(--data-1)", dash: "2 2", delay: 30 },
	{ name: "rbxtsgo", color: "var(--data-3)", dash: "0.5 3.5", delay: 60 },
	{ name: "rbxtsc-rs", color: "var(--data-4)", dash: "6 3 1 3", delay: 120 },
	{ name: "rbxts-rs", color: "var(--data-5)", dash: "3 2", delay: 150 },
	{ name: "rbxtsc", color: "var(--data-2)", dash: "6 3", delay: 180 },
];

const VISIBLE_SERIES = SERIES.filter(({ name }) => name !== "sloptor-fast" || HAS_FAST_MODE);

// A log axis has no zero, so every bar starts half a step below sloptor's 1×.
// That gives sloptor a bar of its own instead of a line.
const AXIS_FLOOR = 0.5;
const MINIMUM_AXIS_CEILING = 32;
const DENSE_TICK_CEILING = 128;
const ROW_HEIGHT = 96;
const AXIS_HEIGHT = 56;
const ANIMATION_DURATION = 320;
const MONO = "var(--font-mono)";

const CHART_MARGIN = { bottom: 4, left: 0, right: 56, top: 8 };
const AXIS_TICK = { fill: "var(--ink-3)", fontFamily: MONO, fontSize: 12 };
const HOVER_CURSOR = { fill: "var(--marker)", opacity: 0.6 };
const PROJECT_TICK = <BenchmarkProjectTick />;

interface AxisScale {
	readonly domain: [number, number];
	readonly ticks: Array<number>;
}

function getAxisScale(rows: ReadonlyArray<ChartRow>): AxisScale {
	let largest = 1;
	for (const row of rows) {
		largest = Math.max(
			largest,
			row.sloptor,
			row["sloptor-fast"] ?? 0,
			row.rbxtsgo ?? 0,
			row["rbxtsc-rs"] ?? 0,
			row["rbxts-rs"] ?? 0,
			row.rbxtsc ?? 0,
		);
	}

	const ceiling = Math.max(MINIMUM_AXIS_CEILING, 2 ** Math.ceil(Math.log2(largest)));
	const ticks = [AXIS_FLOOR];
	const factor = ceiling <= DENSE_TICK_CEILING ? 2 : 4;
	for (let tick = 1; tick <= ceiling; tick *= factor) {
		ticks.push(tick);
	}

	if (ticks.at(-1) !== ceiling) {
		ticks.push(ceiling);
	}

	return { domain: [AXIS_FLOOR, ceiling], ticks };
}

function formatAxisTick(value: number): string {
	return `${value}×`;
}

function formatBarLabel(value: RenderableText): string {
	if (!Predicate.isNumber(value)) return "";
	return value === 1 ? "1×" : `${formatRatio(value)}×`;
}

export function BenchmarkChart({ animate, rows }: Readonly<BenchmarkChartProperties>): ReactNode {
	const height = rows.length * ROW_HEIGHT + AXIS_HEIGHT;
	const { domain, ticks } = getAxisScale(rows);
	const series = VISIBLE_SERIES.map(({ name, color, dash, delay }) => (
		<Bar
			key={name}
			animationBegin={delay}
			animationDuration={ANIMATION_DURATION}
			animationEasing="ease-out"
			barSize={12}
			dataKey={name}
			fill={color}
			fillOpacity={0.16}
			isAnimationActive={animate}
			stroke={color}
			strokeDasharray={dash}
			strokeLinecap="round"
			strokeWidth={1.5}
		>
			<LabelList
				dataKey={name}
				fill="var(--ink-2)"
				fontFamily={MONO}
				fontSize={12}
				formatter={formatBarLabel}
				position="right"
			/>
		</Bar>
	));

	return (
		<ResponsiveContainer height={height} initialDimension={{ height, width: 720 }} width="100%">
			<BarChart
				accessibilityLayer={false}
				barCategoryGap="26%"
				barGap={3}
				data={rows}
				layout="vertical"
				margin={CHART_MARGIN}
			>
				<CartesianGrid horizontal={false} stroke="var(--rule)" />
				<XAxis
					axisLine={false}
					domain={domain}
					scale="log"
					tick={AXIS_TICK}
					tickFormatter={formatAxisTick}
					tickLine={false}
					ticks={ticks}
					type="number"
				/>
				<YAxis
					axisLine={false}
					dataKey="name"
					tick={PROJECT_TICK}
					tickLine={false}
					type="category"
					width={112}
				/>
				<Tooltip content={BenchmarkTooltip} cursor={HOVER_CURSOR} isAnimationActive={false} />
				{series}
			</BarChart>
		</ResponsiveContainer>
	);
}
