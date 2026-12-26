//! The four storage choices, and which one applies to a file.
//! What they mean is in docs/feats/keep-choices/design-keep-choices.md.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const DAY: u64 = 24 * 60 * 60;
/// How long Keep for 30 days keeps a file nobody opens, in seconds.
pub const THIRTY: u64 = 30 * DAY;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Policy {
    Keep,
    Thirty,
    Auto,
    Cloud,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub policy: Policy,
    /// Made by Policy for new files, not by a person.
    #[serde(default)]
    pub by_default: bool,
}

/// A path and every folder it is in, nearest first. The drive itself is not included.
pub fn upwards(path: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(path), |p| p.rfind('/').map(|i| &p[..i]))
}

/// The choice that applies to `path`, and the item it was made on.
pub fn applies<'a>(choices: &BTreeMap<String, Choice>, path: &'a str) -> (Policy, Option<&'a str>) {
    upwards(path).find_map(|p| choices.get(p).map(|c| (c.policy, Some(p)))).unwrap_or((Policy::Auto, None))
}

pub fn is_in(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// Lock and temporary files that apps make. Nobody is waiting to hear about them, or wants
/// them kept.
pub fn is_temporary(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    (name.starts_with(".~lock.") && name.ends_with('#'))
        || name.starts_with("~$")
        || name.starts_with(".goutputstream-")
        || (name.starts_with('.') && name.ends_with(".swp"))
}

/// Milliseconds since 1970 from a time such as `2026-12-26T05:59:35.449722237Z`.
pub fn millis(time: &str) -> Option<i64> {
    let digits = |range: std::ops::Range<usize>| {
        let s = time.get(range)?;
        if s.bytes().all(|b| b.is_ascii_digit()) { s.parse::<i64>().ok() } else { None }
    };
    let marks: Vec<u8> = [4, 7, 10, 13, 16].iter().filter_map(|i| time.as_bytes().get(*i).copied()).collect();
    if marks != *b"--T::" {
        return None;
    }
    let (y, m, d) = (digits(0..4)?, digits(5..7)?, digits(8..10)?);
    let seconds = digits(11..13)? * 3600 + digits(14..16)? * 60 + digits(17..19)?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let rest = &time[19..];
    let zone = rest.find(['Z', '+', '-'])?;
    let part = match rest[..zone].strip_prefix('.') {
        Some(f) if !f.is_empty() && f.bytes().all(|b| b.is_ascii_digit()) => format!("{f:0<3}")[..3].parse().ok()?,
        None if zone == 0 => 0,
        _ => return None,
    };
    let offset = match &rest[zone..] {
        "Z" => 0,
        z if z.len() == 6 && z.as_bytes()[3] == b':' => {
            let minutes = z[1..3].parse::<i64>().ok()? * 60 + z[4..6].parse::<i64>().ok()?;
            if z.starts_with('-') { -minutes } else { minutes }
        }
        _ => return None,
    };
    // Days since 1970, counting years from March so that a leap day comes last.
    let (year, month) = if m > 2 { (y, m - 3) } else { (y - 1, m + 9) };
    let days = year * 365 + year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400) + (month * 153 + 2) / 5 + d - 1 - 719_468;
    Some((days * 86_400 + seconds - offset * 60) * 1000 + part)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nearest_choice_wins() {
        let choices = BTreeMap::from([("a", Policy::Keep), ("a/b", Policy::Cloud), ("a/b/c", Policy::Thirty)]
            .map(|(p, policy)| (p.to_string(), Choice { policy, by_default: false })));
        for (path, expected) in [
            ("a", (Policy::Keep, Some("a"))),
            ("a/x/y", (Policy::Keep, Some("a"))),
            ("a/b/x", (Policy::Cloud, Some("a/b"))),
            ("a/b/c", (Policy::Thirty, Some("a/b/c"))),
            ("ab", (Policy::Auto, None)),
            ("x/a", (Policy::Auto, None)),
        ] {
            assert_eq!(applies(&choices, path), expected, "{path}");
        }
        assert!(is_in("a/b", "a") && is_in("a", "a") && !is_in("ab", "a"));
    }

    #[test]
    fn reads_times() {
        for (time, expected) in [
            ("1970-01-01T00:00:00Z", Some(0)),
            ("2026-12-26T05:59:35.449722237Z", Some(1_798_264_775_449)),
            ("2024-02-29T12:00:00.5+01:30", Some(1_709_202_600_500)),
            ("2024-02-29T12:00:00-00:30", Some(1_709_209_800_000)),
            ("0001-01-01T00:00:00Z", Some(-62_135_596_800_000)),
            ("", None),
            ("2026-13-01T00:00:00Z", None),
            ("2026-12-26 05:59:35Z", None),
            ("2026-12-26T05:59:35", None),
            ("2026-12-26T05:59:35.Z", None),
            ("nonsense-é-nonsense-nonsense", None),
        ] {
            assert_eq!(millis(time), expected, "{time}");
        }
    }
}
