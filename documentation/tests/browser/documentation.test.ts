import { expect as playwrightExpect, test as playwrightIt } from "@playwright/test";

import results from "../../src/data/benchmark-results.json" with { type: "json" };

const baseUrl = "http://127.0.0.1:4321/sloptor/";

function getLargestProjectColdMedian(): number {
	const [first] = results.projects;
	let largest = first;
	for (const project of results.projects) {
		if (largest === undefined || project.files > largest.files) {
			largest = project;
		}
	}

	const cold = results.scenarios.find(({ scenario }) => scenario === "cold");
	const comparison = cold?.comparisons.find(({ project }) => project === largest?.name);
	if (comparison === undefined) {
		throw new Error("The benchmark results have no cold build of the largest project.");
	}

	return comparison.sloptor.median;
}

// Catches the home page leading with a build time the current benchmark
// results don't contain, such as one left over from an older compiler, or
// losing its way into the guide.
playwrightIt("leads the home page with the measured cold-build time and a way in", async ({ page }) => {
	await page.goto(baseUrl);

	const overprint = page.locator(".overprint");
	await playwrightExpect(overprint).toHaveCount(1);

	const shown = Number(await overprint.textContent());
	playwrightExpect(Math.abs(shown - getLargestProjectColdMedian())).toBeLessThan(1);
	await playwrightExpect(page.getByRole("link", { name: "Read the guide" })).toHaveAttribute(
		"href",
		"/sloptor/guide/introduction/",
	);
});

// Catches Discord falling back to a bare title-and-description card.
playwrightIt("gives Discord a component embed and a card image", async ({ page, request }) => {
	await page.goto(`${baseUrl}guide/introduction/`);

	await playwrightExpect(page.locator('meta[name="theme-color"]')).toHaveAttribute("content", "#4f6b12");
	await playwrightExpect(page.locator('meta[property="og:image"]')).toHaveAttribute(
		"content",
		"https://docs.howmanysmall.com/sloptor/og/sloptor.png",
	);

	const json = await page.evaluate(
		() => document.querySelector(String.raw`#discord\:component-embed`)?.textContent ?? "",
	);

	playwrightExpect(JSON.parse(json)).toMatchObject({ component: { type: 17 } });

	const image = await request.get(`${baseUrl}og/sloptor.png`);
	playwrightExpect(image.ok()).toBe(true);
	playwrightExpect(image.headers()["content-type"]).toContain("image/png");
});

// Catches the command reference going missing or losing a command's flags.
playwrightIt("documents every flag of a command", async ({ page }) => {
	await page.goto(`${baseUrl}commands/build/`);

	await playwrightExpect(page.getByRole("heading", { level: 1 })).toHaveText("build");
	await playwrightExpect(page.getByRole("cell", { name: "-w, --watch" })).toBeVisible();
	await playwrightExpect(page.getByRole("cell", { name: "--checkers <n>" })).toBeVisible();
});

// Catches flags rendered with typographic dashes, which readers copy and the CLI
// rejects.
playwrightIt("keeps double hyphens in flag descriptions", async ({ page }) => {
	await page.goto(`${baseUrl}commands/build/`);

	await playwrightExpect(page.getByText("only with --build", { exact: false })).toBeVisible();
});

// Catches the header nav pointing nowhere or failing to show where the reader is.
playwrightIt("marks the current section in the header", async ({ page }) => {
	await page.goto(`${baseUrl}commands/build/`);

	const current = page.locator('.site-nav a[aria-current="page"]');
	await playwrightExpect(current).toHaveText("Commands");
	await playwrightExpect(current).toHaveAttribute("href", "/sloptor/commands/");
});

// Catches the deploy reference dropping the tables users name themselves.
playwrightIt("lists native Flamework configuration", async ({ page }) => {
	await page.goto(`${baseUrl}configuration/rotor-toml/`);

	await playwrightExpect(page.getByRole("heading", { name: "[flamework]" })).toBeVisible();

	const flamework = page.locator("section.schema-table").filter({
		has: page.getByRole("heading", { name: "[flamework]", exact: true }),
	});

	await playwrightExpect(flamework.getByRole("cell", { name: "idGenerationMode", exact: true })).toBeVisible();
});

// Catches "View as Markdown" serving an empty or HTML response.
playwrightIt("serves each page as Markdown", async ({ request }) => {
	const response = await request.get(`${baseUrl}guide/install/index.md`);

	playwrightExpect(response.ok()).toBe(true);
	playwrightExpect(response.headers()["content-type"]).toContain("text/markdown");
	playwrightExpect(await response.text()).toContain("@rotor-rbx/rotor");
});

// Catches the copy button copying nothing.
playwrightIt("copies a page as Markdown", async ({ page }) => {
	await page.context().grantPermissions(["clipboard-read", "clipboard-write"], { origin: baseUrl });
	await page.goto(`${baseUrl}guide/install/`);

	// The page actions show on hover where a pointer can hover.
	await page.getByRole("heading", { level: 1 }).hover();
	await page.getByRole("button", { name: "Copy page" }).click();
	await playwrightExpect(page.getByRole("button", { name: "Copied!" })).toBeVisible();
	playwrightExpect(await page.evaluate(async () => navigator.clipboard.readText())).toContain("## From npm");
});

// Catches the theme toggle leaving the page on the wrong palette.
playwrightIt("switches to the dark theme", async ({ page }) => {
	await page.goto(baseUrl);

	await page.locator("starlight-theme-select select").first().selectOption("dark");
	await playwrightExpect(page.locator("html")).toHaveAttribute("data-theme", "dark");
	await playwrightExpect(page.locator("body")).toHaveCSS("background-color", "rgb(17, 19, 21)");
});

// Catches the home page scrolling sideways on a phone.
playwrightIt("fits a phone screen without horizontal scroll", async ({ browser }) => {
	const context = await browser.newContext({
		hasTouch: true,
		isMobile: true,
		viewport: { height: 844, width: 390 },
	});
	const page = await context.newPage();
	await page.goto(baseUrl);

	playwrightExpect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(390);
	await context.close();
});

// Catches the search index being missing from the build.
playwrightIt("finds a command through search", async ({ page }) => {
	await page.goto(baseUrl);

	await page.getByRole("button", { name: "Search" }).click();
	await page.getByRole("dialog", { name: "Search" }).getByRole("textbox", { name: "Search" }).fill("sourcemap");
	// Pagefind falls back to the main thread when its worker is slow to start.
	await playwrightExpect(page.locator(".pagefind-ui__result-link").first()).toBeVisible({ timeout: 15_000 });
});
