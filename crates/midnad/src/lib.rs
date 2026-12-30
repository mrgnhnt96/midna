//! midnad library: the daemon's modules, kept in a lib so they're testable.
//! See docs/ARCHITECTURE.md. Entry point: [`server::start`].
pub mod admit;
pub mod adopt;
pub mod agent_args;
pub mod agent_state;
pub mod agent_work;
pub mod auto_answer;
pub mod auto_close;
pub mod auto_name;
pub mod cleanup;
pub mod clock;
pub mod close_hold;
pub mod conn;
pub mod crons;
pub mod daemon;
pub mod ended;
pub mod engine;
pub mod eventlog;
pub mod fd_limit;
pub mod front;
pub mod git;
pub mod global_hooks;
pub mod guard;
pub mod headless;
pub mod hooks;
pub mod images;
pub mod insights;
#[cfg(unix)]
pub mod install;
#[cfg(windows)]
#[path = "install_windows.rs"]
pub mod install;
pub mod keep_awake;
#[cfg(target_os = "macos")]
pub mod lid;
/// Only a Mac is woken for scheduled work, so no other lid is asked about.
#[cfg(not(target_os = "macos"))]
#[path = "lid_none.rs"]
pub mod lid;
#[cfg(target_os = "macos")]
pub mod nearby;
/// Nearby is only on the Mac yet: the same calls, refusing.
#[cfg(not(target_os = "macos"))]
#[path = "nearby_none.rs"]
pub mod nearby;
pub mod links;
pub mod local;
pub mod monitor;
pub mod monitor_allow;
pub mod queue;
pub mod notify;
pub mod notify_media;
#[cfg(target_os = "linux")]
pub mod notify_linux;
#[cfg(windows)]
pub mod notify_windows;
pub mod panic;
pub mod peer;
#[cfg(target_os = "linux")]
pub mod peer_linux;
#[cfg(windows)]
pub mod peer_windows;
#[cfg(windows)]
pub mod terminal_jobs_windows;
pub mod policy;
pub mod procs;
pub mod producers;
pub mod prompt_images;
pub mod prompts;
pub mod pty;
pub mod question;
#[cfg(unix)]
pub mod reaper;
pub mod restart;
pub mod resume;
pub mod rpc;
pub mod scheduled_restart;
pub mod schemes;
pub mod server;
#[cfg(target_os = "linux")]
pub mod service;
pub mod state;
pub mod sys;
pub mod stream;
pub mod streams;
pub mod subagent_log;
pub mod summary;
pub mod term;
pub mod trust;
pub mod typed_by;
pub mod upgrade;
pub mod usage;
pub mod wake;
pub mod webhooks;
pub mod worktrees;

pub use daemon::Config;
pub use server::{Handle, start, start_with};
