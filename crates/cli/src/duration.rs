//! Durations as people write them: `30s`, `10m`, `2h` or `1h30m`.

use pinakin_daemon::protocol::MAX_PRIVATE_SECS;

const UNITS: [(char, u64); 3] = [('h', 3600), ('m', 60), ('s', 1)];

/// The seconds in `text`, from `1s` to `24h`.
pub fn parse(text: &str) -> Result<u64, String> {
    let secs = seconds(text).ok_or("write it like 30s, 10m, 2h or 1h30m")?;
    if (1..=MAX_PRIVATE_SECS).contains(&secs) { Ok(secs) } else { Err("it must be from 1s to 24h".into()) }
}

fn seconds(text: &str) -> Option<u64> {
    let mut rest = text;
    let mut secs = 0u64;
    for (unit, length) in UNITS {
        let Some((number, after)) = rest.split_once(unit) else { continue };
        // `u64` takes a plus sign too.
        if !number.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        secs = number.parse::<u64>().ok()?.checked_mul(length)?.checked_add(secs)?;
        rest = after;
    }
    (rest.is_empty() && !text.is_empty()).then_some(secs)
}

/// `1h30m`, `10m` or `9m41s`.
pub fn format(secs: u64) -> String {
    let mut rest = secs;
    let mut text = String::new();
    for (unit, length) in UNITS {
        if rest >= length {
            text += &format!("{}{unit}", rest / length);
            rest %= length;
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_are_read_and_written() {
        for (text, secs) in
            [("30s", 30), ("10m", 600), ("2h", 7200), ("1h30m", 5400), ("9m41s", 581), ("24h", 86400)]
        {
            assert_eq!(parse(text), Ok(secs), "{text}");
            assert_eq!(format(secs), text);
        }
        assert_eq!(parse("90m"), Ok(5400));
    }

    #[test]
    fn other_text_is_refused() {
        for text in [
            "",
            "10",
            "m",
            "10 m",
            "10min",
            "+5m",
            "-5m",
            "1.5h",
            "30m1h",
            "5m5m",
            "1d",
            "99999999999999999999h",
        ] {
            assert!(parse(text).unwrap_err().contains("10m"), "{text:?}");
        }
        for text in ["0s", "0h0m", "24h1s", "25h"] {
            assert!(parse(text).unwrap_err().contains("24h"), "{text:?}");
        }
    }
}
