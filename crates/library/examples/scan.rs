//! Times a scan, for checking its cost on a large folder:
//!
//!     cargo build --release -p pinakin-library --example scan
//!     /usr/bin/time -v target/release/examples/scan FOLDER...

use std::hint::black_box;
use std::time::Instant;

use pinakin_library::{Sort, scan};

fn main() {
    let folders: Vec<_> = std::env::args_os().skip(1).collect();
    let start = Instant::now();
    let mut found = scan(&folders);
    println!("scan: {:?}, {} entries, {} unreadable", start.elapsed(), found.len(), found.unreadable.len());

    for order in [Sort::Folder, Sort::Date] {
        let start = Instant::now();
        found.sort(order);
        println!("sort by {order:?}: {:?}", start.elapsed());
    }
    let start = Instant::now();
    for offset in (0..found.len()).step_by(200) {
        black_box(found.page(offset, 200));
    }
    println!("all pages of 200: {:?}", start.elapsed());
}
