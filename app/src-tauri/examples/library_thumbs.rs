//! Times Library thumbnails for every file in a folder, all asked for at once:
//!
//!     cargo build --release -p pinakin-app --example library_thumbs
//!     /usr/bin/time -v target/release/examples/library_thumbs FOLDER CACHE
//!
//! A second run with the same CACHE times cache hits.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use pinakin_app::library_thumbs::{LibraryThumbs, Limits};
use pinakin_core::Config;
use pinakin_core::config::Library;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1).map(PathBuf::from);
    let (Some(folder), Some(cache)) = (args.next(), args.next()) else {
        return Err("usage: library_thumbs FOLDER CACHE".into());
    };
    let config = Config { library: Library { folders: vec![folder.clone()] }, ..Config::default() };
    let thumbs = Arc::new(LibraryThumbs::new(cache.clone(), None, Limits::default()));

    let start = Instant::now();
    let mut requests = tokio::task::JoinSet::new();
    for item in std::fs::read_dir(&folder)? {
        requests.spawn(thumbs.clone().request(item?.path(), config.clone()));
    }
    let results = requests.join_all().await;
    let elapsed = start.elapsed();

    let failed = results.iter().filter(|r| r.is_err()).count();
    let mut bytes = 0;
    for item in std::fs::read_dir(&cache)? {
        bytes += item?.metadata()?.len();
    }
    println!("{} thumbnails in {elapsed:?}, {failed} failed, cache {bytes} bytes", results.len() - failed);
    Ok(())
}
