//! The LLM surface for host tools: a prompt fragment for the map components and one source of
//! tool definitions, rendered for OpenAI, Anthropic and MCP.
//!
//! This crate holds no I/O. geo-server mounts it under `/v1/llm/*`.

pub mod prompt;
pub mod tools;

/// The component contract this build was made with: a byte-for-byte copy of
/// `packages/openui-geo/contract/components.schema.json`. A test fails when they differ.
pub const CONTRACT_JSON: &str = include_str!("../contract.json");

/// The contract version this build embeds: the `@predicta-markets/openui-geo` version's
/// major.minor (`"0.0"` for 0.0.z). A breaking schema change is a major bump; see
/// `docs/versioning.md`. `scripts/sync-contract-version.mjs` rewrites this line on every version
/// bump, and a test checks it against `packages/openui-geo/package.json`.
pub const CONTRACT_VERSION: &str = "0.0";
