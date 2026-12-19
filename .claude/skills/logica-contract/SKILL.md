---
name: logica-contract
description: Change a command's input or output in the Logica engine API - regenerate the contract and TypeScript types, judge whether it is breaking, and add a new command correctly (undo inverse, device lease). Use for "add a command", "change the API", "regenerate the contract".
---

# The command API contract

Commands, inputs, outputs and events are defined once in Rust (`crates/engine/src/contract.rs`,
`schema.rs`); the JSON Schema `packages/api/schema/contract.json` and the TypeScript
(`packages/api/src/commands.gen.ts`, `contract.gen.ts`) are generated, never edited by hand. A test
fails when they are out of date. Every capability is a command first (ADR 0001); UI and MCP are clients.

## After changing an input or output type

1. `LOGICA_UPDATE_CONTRACT=1 cargo test -p logica-engine --test contract`
2. `npm run generate -w packages/api`
3. Commit both generated files with the change. Then `cargo test -p logica-engine`,
   `npm run build`, `npm test`.
4. Update `docs/architecture.md` (command groups) and `docs/user/mcp.md` if a tool or the
   `run_command` surface changed. The MCP tool schemas are snapshot-tested: update the snapshot on
   purpose, read the diff.

## Breaking or not (`RELEASING.md`, "Versioning")

Stable interfaces: `.lacap` files, the command API and MCP, the `logica` command line.
- **Breaking:** a command, MCP tool or CLI flag removed or renamed; an input made required; an
  output field removed or its meaning changed; a new major of `API_VERSION`.
- **Not breaking:** a new command, tool, optional input or output field.
Breaking: `!` in the commit header and PR title, a `BREAKING CHANGE:` footer with what users must
do, a `**Breaking:**` CHANGELOG entry. Before 1.0.0 a minor release may break, but it is still marked.

## A new command

- Name it in its group (`session.*`, `device.*`, `capture.*`, `decoder.*`, `history.*`, ...). Give it
  a safety class: `read`, `capture`, `output` or `firmware`.
- **Mutating commands define their inverse** for the undo history (ADR 0008), or say plainly that
  they are not undoable (captured data, hardware actions, file writes). Test that undo restores the
  state and redo reapplies it; the model test `crates/engine/tests/undo_model.rs` should know the command.
- **Hardware commands need the device lease** (busy errors, take-over, release on disconnect).
  `output` class: off by default, confirmed by the person in the app, never through MCP elicitation.
  `firmware` class: only the person in the app, only to a device waiting in our own bootloader (ADR 0016).
- An optional output field keeps older files and clients working: for example a capture's `failure`
  (why it ended in failure) is present only when set and is saved as an optional `.lacap` index key
  (`docs/formats/lacap.md`).
- The engine validates every input against the contract; add tests for invalid input and edge cases.
- Time is the sample index; seconds only at the edges.
- Slice by layer if large: engine command, then MCP tool, then window; keep slices inert until the
  feature is complete (`no-changelog` on the inert ones).
