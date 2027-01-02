//! What the daemon does with the bytes of a request, on every system.

use pinakin_daemon::protocol::{MAX_REQUEST_BYTES, Request};
use pinakin_daemon::server::read_request;

/// The code of the answer, or `ok`, or `hangs up`.
async fn read(bytes: &[u8]) -> String {
    match read_request(bytes).await {
        Ok(Ok(_)) => "ok".into(),
        Ok(Err(refused)) => refused.code,
        Err(_) => "hangs up".into(),
    }
}

/// The fuzzer's seeds, one request each.
fn seeds() -> Vec<Vec<u8>> {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fuzz/corpus/request");
    let files = std::fs::read_dir(dir).unwrap().map(|entry| entry.unwrap());
    let ours = files.filter(|file| file.file_name().to_string_lossy().starts_with("seed-"));
    ours.map(|file| std::fs::read(file.path()).unwrap()).collect()
}

#[tokio::test]
async fn one_line_is_read_up_to_the_limit() {
    let limit = MAX_REQUEST_BYTES as usize;
    let status = |len: usize| format!("{:1$}}}\n", r#"{"cmd":"status""#, len - 2).into_bytes();
    assert_eq!(status(limit).len(), limit);
    assert_eq!(read(&status(limit)).await, "ok");
    assert_eq!(read(&status(limit + 1)).await, "invalid_request");

    let two = read_request(&b"{\"cmd\":\"status\"}\n{\"cmd\":\"record_stop\"}\n"[..]).await;
    assert_eq!(two.unwrap().unwrap().request, Request::Status, "the first line counts");
}

#[tokio::test]
async fn anything_else_is_refused() {
    let deep = "[".repeat(10_000) + "\n";
    for text in ["", "\n", "{}\n", r#"{"cmd":"status"}"#, "{\"cmd\":\"nope\"}\n", "null\n", &deep] {
        assert_eq!(read(text.as_bytes()).await, "invalid_request", "{text:.40}");
    }
    assert_eq!(read(b"{\"cmd\":\"\xff\"}\n").await, "hangs up", "not UTF-8");
}

/// The fuzzer itself needs nightly and isn't part of CI. This is a small
/// version of it: broken copies of its seeds, the same ones on every run.
#[tokio::test]
async fn no_broken_request_makes_it_panic() {
    let seeds = seeds();
    assert!(seeds.len() >= 11, "at least one for each command");
    for seed in &seeds {
        assert_eq!(read(seed).await, "ok", "{}", String::from_utf8_lossy(seed));
    }

    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    let mut random = move |below: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % below as u64) as usize
    };
    let parts: [&[u8]; 9] = [b"{", b"}", b"[", b"\"", b",", b":null", b"1e999", b"\\ud800", b"\xff"];
    for _ in 0..20_000 {
        let mut bytes = seeds[random(seeds.len())].clone();
        for _ in 0..=random(4) {
            let at = random(bytes.len());
            match random(4) {
                0 => bytes[at] = random(256) as u8,
                1 => drop(bytes.drain(at..(at + random(9)).min(bytes.len()))),
                2 => bytes.extend_from_within(at..),
                _ => drop(bytes.splice(at..at, parts[random(parts.len())].iter().copied())),
            }
            bytes.push(b'\n');
        }
        read(&bytes).await;
    }
}
