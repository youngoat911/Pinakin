//! Any bytes on the daemon's socket, up to where a request is understood.
//! The daemon must answer or hang up, and never panic.

#![no_main]

use std::sync::LazyLock;

use libfuzzer_sys::fuzz_target;
use pinakin_daemon::server::read_request;
use tokio::runtime::{Builder, Runtime};

static RUNTIME: LazyLock<Runtime> = LazyLock::new(|| Builder::new_current_thread().build().unwrap());

fuzz_target!(|bytes: &[u8]| {
    let _ = RUNTIME.block_on(read_request(bytes));
});
