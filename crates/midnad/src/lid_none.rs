//! `lid.rs` where nothing wakes the machine for scheduled work: the lid counts as open.
use crate::daemon::Daemon;
use std::sync::Arc;

pub fn closed() -> bool {
    false
}

pub fn watch(_d: &Arc<Daemon>) {}
