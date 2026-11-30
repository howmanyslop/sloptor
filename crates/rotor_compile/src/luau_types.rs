//! `luau_types.go`: the effective experimental `luauTypes` opt-in.

use crate::project::{CachedConfig, ProjectOptions};
#[cfg(test)]
use crate::rbxts_options::RbxtsOptions;
use crate::rbxts_options::read_rbxts_options;

/// `effectiveLuauTypes`: `--luauTypes` (the argv layer), then tsconfig `rbxts.luauTypes`, then
/// rotor.toml's `luauTypes`, then `fallback`. A surface that does not declare the key is skipped,
/// and unreadable configuration counts as undeclared.
#[cfg(test)]
pub(crate) fn effective_luau_types(
	dir: &str,
	ts_config_path: &str,
	argv: Option<&RbxtsOptions>,
	fallback: bool,
) -> bool {
	if let Some(value) = argv.and_then(|argv| argv.luau_types) {
		return value;
	}
	if let Ok(Some(declared)) = read_rbxts_options(ts_config_path)
		&& let Some(value) = declared.luau_types
	{
		return value;
	}
	if let Ok(config) = rotor_config::config::load(dir)
		&& let Some(value) = config.luau_types
	{
		return value;
	}
	fallback
}

/// [`effective_luau_types`], reusing per-build cached `tsconfig` and `rotor.toml` reads on `opts`
/// when available.
pub(crate) fn effective_luau_types_cached(dir: &str, ts_config_path: &str, opts: &ProjectOptions) -> bool {
	if let Some(value) = opts.solution_argv.as_ref().and_then(|argv| argv.luau_types) {
		return value;
	}
	match &opts.cached_rbxts_options {
		CachedConfig::Loaded(cached) => {
			if let Some(value) = cached.as_ref().and_then(|declared| declared.luau_types) {
				return value;
			}
		}
		CachedConfig::Unloaded => {
			if let Ok(Some(declared)) = read_rbxts_options(ts_config_path)
				&& let Some(value) = declared.luau_types
			{
				return value;
			}
		}
	}
	match &opts.cached_rotor_config {
		CachedConfig::Loaded(cached) => {
			if let Some(value) = cached.as_ref().and_then(|config| config.luau_types) {
				return value;
			}
		}
		CachedConfig::Unloaded => {
			if let Ok(config) = rotor_config::config::load(dir)
				&& let Some(value) = config.luau_types
			{
				return value;
			}
		}
	}
	opts.luau_types
}
