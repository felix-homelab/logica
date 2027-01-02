//! Logica's engine (`docs/architecture.md`): sessions, the device manager and capture pipeline, decoder
//! orchestration, the command API with events, actors, undo history and device leases. Every
//! capability is a command first (ADR 0001); the window, MCP, the CLI and tests are clients.

pub mod analog;
pub mod cmd;
pub mod commands;
pub mod contract;
pub mod end;
pub mod engine;
pub mod gaps;
pub mod group;
pub mod guard;
mod intake;
pub mod leftovers;
pub mod live;
pub mod math;
pub mod render;
pub mod schema;
mod search;
pub mod stack;
pub mod starts;
pub mod state;

pub use contract::{Actor, CommandError, ErrorCode, Event, Invocation};
pub use end::{Ended, Ending, Kept, Underway};
pub use engine::{Engine, EngineConfig};

/// The pretend device that waits for firmware (tests of the firmware update, here and in the
/// window).
pub use logica_synthetic::waiting as waiting_device;
