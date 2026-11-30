//! `native_types.go`: the effective `nativeTypes` opt-in.

use crate::project::{CachedConfig, ProjectOptions};
use crate::rbxts_options::read_rbxts_options;

/// `effectiveNativeTypes`: tsconfig `rbxts.nativeTypes` (through `extends`), then rotor.toml's
/// `nativeTypes`, then `fallback`. A surface that does not declare the key is skipped, and
/// unreadable configuration counts as undeclared.
#[cfg(test)]
pub(crate) fn effective_native_types(dir: &str, ts_config_path: &str, fallback: bool) -> bool {
	if let Ok(Some(declared)) = read_rbxts_options(ts_config_path)
		&& let Some(value) = declared.native_types
	{
		return value;
	}
	if let Ok(config) = rotor_config::config::load(dir)
		&& let Some(value) = config.native_types
	{
		return value;
	}
	fallback
}

/// [`effective_native_types`], reusing per-build cached `tsconfig` and `rotor.toml` reads on
/// `opts` when available.
pub(crate) fn effective_native_types_cached(dir: &str, ts_config_path: &str, opts: &ProjectOptions) -> bool {
	match &opts.cached_rbxts_options {
		CachedConfig::Loaded(cached) => {
			if let Some(value) = cached.as_ref().and_then(|declared| declared.native_types) {
				return value;
			}
		}
		CachedConfig::Unloaded => {
			if let Ok(Some(declared)) = read_rbxts_options(ts_config_path)
				&& let Some(value) = declared.native_types
			{
				return value;
			}
		}
	}
	match &opts.cached_rotor_config {
		CachedConfig::Loaded(cached) => {
			if let Some(value) = cached.as_ref().and_then(|config| config.native_types) {
				return value;
			}
		}
		CachedConfig::Unloaded => {
			if let Ok(config) = rotor_config::config::load(dir)
				&& let Some(value) = config.native_types
			{
				return value;
			}
		}
	}
	opts.native_types
}
