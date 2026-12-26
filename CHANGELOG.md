# Changelog

## 0.2.0

- Old toolchains are removed only when rustup names the active and default ones; overrides are kept. Before, a failing rustup meant every toolchain was removed.
- `target/` is removed only next to a `Cargo.toml`, and never through a link.
- HuggingFace cleanup keeps the login token and settings.
- Cache, session and toolchain folders that link elsewhere are refused.
- A session folder counts as stale only if nothing inside it changed.
- Failures are reported and set the exit code. A huge day count no longer panics.
- Large files are no longer counted in TOTAL CLEANABLE.
