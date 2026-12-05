//! `incremental_plugin_salt.go`: each effective transformer plugin's identity (its config, its
//! package version, and its entry file's hash), so upgrading a transformer invalidates the
//! incremental manifest.

use rotor_support::gopath;

use crate::compile::Error;
use crate::gojson::{self, Value};
use crate::package_layout::hex_sha256;
use crate::packageexports::read_package_manifest;
use crate::project::resolve_against;
use crate::transformer_order::{TransformerPluginConfig, effective_transformer_plugins};

/// `transformerPluginFingerprint`
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct TransformerPluginFingerprint {
	pub(crate) transform: String,
	pub(crate) config: String,
	pub(crate) version: String,
	pub(crate) entry_hash: String,
	pub(crate) unresolved: String,
}

impl TransformerPluginFingerprint {
	/// Go's `json.Marshal`.
	pub(crate) fn to_json(&self) -> String {
		let mut object = gojson::Object::new().string("transform", &self.transform);
		if !self.config.is_empty() {
			object = object.raw("config", &self.config);
		}
		object
			.string_omitempty("version", &self.version)
			.string_omitempty("entryHash", &self.entry_hash)
			.string_omitempty("unresolved", &self.unresolved)
			.finish()
	}
}

/// `transformerPluginFingerprints`
pub(crate) fn transformer_plugin_fingerprints(
	project_dir: &str,
	config_path: &str,
) -> Result<Vec<TransformerPluginFingerprint>, Error> {
	if config_path.is_empty() {
		return Ok(Vec::new());
	}
	let plugins = effective_transformer_plugins(config_path)?;
	Ok(plugins
		.iter()
		.map(|plugin| fingerprint_transformer_plugin(project_dir, plugin))
		.collect())
}

/// `fingerprintTransformerPlugin`
fn fingerprint_transformer_plugin(project_dir: &str, plugin: &TransformerPluginConfig) -> TransformerPluginFingerprint {
	let mut fingerprint = TransformerPluginFingerprint {
		transform: plugin.transform.clone(),
		config: plugin.marshal_json(),
		..TransformerPluginFingerprint::default()
	};
	match resolve_transformer_plugin_entry(project_dir, &plugin.transform) {
		Err(reason) => reason.clone_into(&mut fingerprint.unresolved),
		Ok((entry_path, version)) => {
			fingerprint.version = version;
			match std::fs::read(&entry_path) {
				Ok(contents) => fingerprint.entry_hash = hex_sha256(&contents),
				Err(_) => "entry unreadable".clone_into(&mut fingerprint.unresolved),
			}
		}
	}
	fingerprint
}

/// `resolveTransformerPluginEntry`: the plugin's entry file and package version, or why it does
/// not resolve.
pub(crate) fn resolve_transformer_plugin_entry(
	project_dir: &str,
	transform: &str,
) -> Result<(String, String), &'static str> {
	let project_dir = gopath::clean(&gopath::from_slash(project_dir));
	if transform.is_empty() {
		return Err("empty transform");
	}
	if transform.starts_with('.') || gopath::is_abs(&gopath::from_slash(transform)) {
		let mut candidate = gopath::from_slash(transform).into_owned();
		if !gopath::is_abs(&candidate) {
			candidate = gopath::join(&[&project_dir, &candidate]);
		}
		return resolve_module_file(&candidate)
			.map(|resolved| (resolved, String::new()))
			.ok_or("entry not found");
	}

	let (package_name, subpath) = split_package_specifier(transform);
	let package_dir = find_package_directory(&project_dir, &package_name).ok_or("package not installed")?;
	let manifest = read_package_manifest(&package_dir).map_err(|_| "package.json unreadable")?;
	if let Some(exports) = manifest.exports.as_ref().filter(|exports| **exports != Value::Null) {
		let entry = package_require_export(exports, &subpath).ok_or("entry not exported")?;
		let entry = decode_package_export_path(entry).ok_or("invalid export path")?;
		let path = gopath::join(&[&package_dir, &gopath::from_slash(&entry)]);
		return std::fs::metadata(&path)
			.is_ok_and(|metadata| metadata.is_file())
			.then_some((path, manifest.version))
			.ok_or("entry not found");
	}
	let entry = if subpath.is_empty() {
		resolve_directory_main(&package_dir, &manifest.main).or_else(|| resolve_as_index(&package_dir))
	} else {
		resolve_module_file(&resolve_against(&package_dir, &subpath))
	};
	entry.map(|path| (path, manifest.version)).ok_or("entry not found")
}

/// Resolves the subpath and `CommonJS` conditions used by the transformer loader.
fn package_require_export(exports: &Value, subpath: &str) -> Option<String> {
	let request = if subpath.is_empty() {
		".".to_owned()
	} else {
		format!("./{subpath}")
	};
	if let Value::Object(entries) = exports
		&& entries.iter().any(|(key, _)| key.starts_with('.'))
	{
		if let Some(target) = exports.get(&request).filter(|_| !request.contains('*')) {
			return require_export_target(target).map(str::to_owned);
		}
		let (_, target, matched) = entries
			.iter()
			.filter_map(|(key, target)| {
				let (prefix, suffix) = key.split_once('*')?;
				let matched = request.strip_prefix(prefix)?.strip_suffix(suffix)?;
				(!matched.is_empty()).then_some(((prefix.len(), key.len()), target, matched))
			})
			.max_by_key(|(specificity, _, _)| *specificity)?;
		return require_export_target(target).map(|entry| entry.replace('*', matched));
	}
	if subpath.is_empty() {
		return require_export_target(exports).map(str::to_owned);
	}
	None
}

fn require_export_target(target: &Value) -> Option<&str> {
	match target {
		Value::String(path) if path.starts_with("./") => Some(path),
		Value::Array(targets) => targets.iter().find_map(require_export_target),
		Value::Object(conditions) => conditions
			.iter()
			.find_map(|(condition, target)| match condition.as_str() {
				"node" | "node-addons" | "require" | "module-sync" | "default" => require_export_target(target),
				_ => None,
			}),
		_ => None,
	}
}

fn decode_package_export_path(entry: String) -> Option<String> {
	if !entry.contains('%') {
		return Some(entry);
	}
	let mut bytes = entry.bytes();
	let mut decoded = Vec::with_capacity(entry.len());
	while let Some(byte) = bytes.next() {
		if byte != b'%' {
			decoded.push(byte);
			continue;
		}
		let digits = [bytes.next()?, bytes.next()?];
		if !digits.iter().all(u8::is_ascii_hexdigit) {
			return None;
		}
		let byte = u8::from_str_radix(std::str::from_utf8(&digits).ok()?, 16).ok()?;
		// Node resolves exports as file URLs and rejects encoded path separators.
		if matches!(byte, b'/' | b'\\' | 0) {
			return None;
		}
		decoded.push(byte);
	}
	let decoded = String::from_utf8(decoded).ok()?;
	let valid = decoded
		.strip_prefix("./")?
		.split('/')
		.all(|part| !matches!(part, "." | "..") && !part.eq_ignore_ascii_case("node_modules"));
	valid.then_some(decoded)
}

/// `splitPackageSpecifier`
pub(crate) fn split_package_specifier(specifier: &str) -> (String, String) {
	let parts: Vec<&str> = specifier.split('/').collect();
	let take = if specifier.starts_with('@') && parts.len() > 1 {
		2
	} else {
		1
	};
	if parts.len() <= take {
		return (specifier.to_owned(), String::new());
	}
	(parts[..take].join("/"), parts[take..].join("/"))
}

/// `findPackageDirectory`: `node_modules/<name>` with a `package.json`, walking up.
pub(crate) fn find_package_directory(start_dir: &str, package_name: &str) -> Option<String> {
	let mut directory = start_dir.to_owned();
	loop {
		let candidate = gopath::join(&[&directory, "node_modules", &gopath::from_slash(package_name)]);
		if std::fs::metadata(gopath::join(&[&candidate, "package.json"])).is_ok_and(|info| !info.is_dir()) {
			return Some(candidate);
		}
		let parent = gopath::dir(&directory);
		if parent == directory {
			return None;
		}
		directory = parent;
	}
}

/// Resolves a file before trying a directory's manifest and fallback index.
fn resolve_module_file(candidate: &str) -> Option<String> {
	resolve_as_file(candidate)
		.or_else(|| {
			let manifest = read_package_manifest(candidate).ok()?;
			resolve_directory_main(candidate, &manifest.main)
		})
		.or_else(|| resolve_as_index(candidate))
}

fn resolve_directory_main(directory: &str, main: &str) -> Option<String> {
	if main.is_empty() {
		return None;
	}
	let entry = resolve_against(directory, main);
	// Node probes the main target as a file or an index, without following another manifest.
	resolve_as_file(&entry).or_else(|| resolve_as_index(&entry))
}

fn is_file(path: &str) -> bool {
	std::fs::metadata(path).is_ok_and(|info| !info.is_dir())
}

fn resolve_as_file(candidate: &str) -> Option<String> {
	if is_file(candidate) {
		return Some(candidate.to_owned());
	}
	for extension in [".js", ".cjs", ".mjs", ".ts"] {
		let with_extension = format!("{candidate}{extension}");
		if is_file(&with_extension) {
			return Some(with_extension);
		}
	}
	None
}

fn resolve_as_index(directory: &str) -> Option<String> {
	["index.js", "index.cjs", "index.mjs"]
		.into_iter()
		.map(|index| gopath::join(&[directory, index]))
		.find(|entry| is_file(entry))
}
