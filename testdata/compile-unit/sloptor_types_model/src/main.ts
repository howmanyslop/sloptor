class Resource implements Disposable {
	[Symbol.dispose]() {
		print("disposed");
	}
}

class AsyncResource implements AsyncDisposable {
	async [Symbol.asyncDispose]() {
		print("disposed");
	}
}

function useResource() {
	using resource = new Resource();
	using part = new Instance("Part");
	print(resource, part.Name);
}

async function useAsyncResource() {
	await using resource = new AsyncResource();
	print(resource);
}

const characters = [..."abc"];
const entries = [...new Map<string, number>([["a", 1]])];
const values = [...new Set([1, 2])];
print(characters, entries, values, useResource, useAsyncResource);
