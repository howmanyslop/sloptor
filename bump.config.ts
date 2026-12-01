import { defineConfig } from "bumpp";
import { exec } from "tinyexec";

function getTagNameFromPorcelainLine(line: string): string {
	const firstTab = line.indexOf("\t");
	if (firstTab === -1) return line;

	const secondTab = line.indexOf("\t", firstTab + 1);
	const refs = line.slice(firstTab + 1, secondTab === -1 ? undefined : secondTab);
	const colon = refs.indexOf(":");
	const source = colon === -1 ? refs : refs.slice(0, colon);

	return source.slice("refs/tags/".length);
}

async function getUnpushedTagsAsync(): Promise<ReadonlyArray<string>> {
	const { stdout } = await exec("git", ["push", "--tags", "--dry-run", "--porcelain"], {
		throwOnError: true,
	});

	const unpushedTags = new Array<string>();
	let size = 0;

	for (const line of stdout.split("\n")) {
		if (!line.startsWith("*\trefs/tags/")) continue;
		unpushedTags[size++] = getTagNameFromPorcelainLine(line);
	}

	// Same push target as bumpp's `git push --tags`. Porcelain marks refs the
	// remote doesn't have yet with a leading `*`.
	return unpushedTags;
}

const { stdout: dirtyFiles } = await exec("git", ["status", "--porcelain"], { throwOnError: true });

if (dirtyFiles.trim().length > 0) {
	throw new Error(`git working tree is not clean; commit or stash first:\n${dirtyFiles}`);
}

await exec("node", ["scripts/validate-release.cjs"], { throwOnError: true });

const strayTags = await getUnpushedTagsAsync();

if (strayTags.length > 0) {
	throw new Error(
		`local tags missing from the remote would be pushed with the release: ${strayTags.join(", ")}\n` +
			"push or delete them first (git tag -d <tag>)",
	);
}

const VERSION_RS = "crates/rotor_support/src/version.rs";

const configuration = defineConfig({
	all: true,
	commit: "chore(release): prepare v%s",
	async execute({ state }): Promise<void> {
		const { readFile } = await import("node:fs/promises");
		const { newVersion } = state;

		const versionRsText = await readFile(VERSION_RS, "utf8");

		if (!versionRsText.includes(`pub const VERSION: &str = "${newVersion}"`)) {
			throw new Error(`${VERSION_RS} was not bumped to ${newVersion}`);
		}

		await exec("node", ["scripts/sync-package-versions.cjs", newVersion], { throwOnError: true });
		await exec("bash", ["scripts/bump-header.sh"], { throwOnError: true });
		await exec("node", ["scripts/validate-release.cjs"], { throwOnError: true });
	},
	files: ["package.json", VERSION_RS],
	noGitCheck: false,
	printCommits: true,
	push: true,
	tag: "v%s",
});

export default configuration;
