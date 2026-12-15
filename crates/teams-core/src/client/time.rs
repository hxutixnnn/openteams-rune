#[allow(unused_imports)]
use super::*;

/// Milliseconds for a Teams arrival value: ISO text or a numeric string in
/// seconds or milliseconds, mirroring the original's resolveArrivalDate.
pub fn arrival_ms(value: &str) -> Option<u64> {
    if let Ok(n) = value.parse::<f64>() {
        if n <= 0.0 {
            return None;
        }
        let ms = if n > 100_000_000_000.0 { n } else { n * 1000.0 };
        return Some(ms as u64);
    }
    // ISO 8601: YYYY-MM-DDTHH:MM:SS(.fff)(Z|+HH:MM|-HH:MM), days-from-civil.
    let b = value.as_bytes();
    if b.len() < 19 {
        return None;
    }
    let num = |a: usize, z: usize| value.get(a..z)?.parse::<i64>().ok();
    let (y, mo, d, h, mi, sec) = (
        num(0, 4)?,
        num(5, 7)?,
        num(8, 10)?,
        num(11, 13)?,
        num(14, 16)?,
        num(17, 19)?,
    );
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || sec > 60 {
        return None;
    }
    let yy = if mo <= 2 { y - 1 } else { y };
    let era = if yy >= 0 { yy } else { yy - 399 } / 400;
    let yoe = yy - era * 400;
    let mp = (mo + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    let mut ms = (((days * 24 + h) * 60 + mi) * 60 + sec) * 1000;
    let mut idx = 19;
    if b.get(idx) == Some(&b'.') {
        let start = idx + 1;
        let mut end = start;
        while b.get(end).is_some_and(|c| c.is_ascii_digit()) {
            end += 1;
        }
        let frac = &value[start..end];
        let scaled = format!("{frac:0<3}")[..3].to_string();
        ms += scaled.parse::<i64>().ok()?;
        idx = end;
    }
    match b.get(idx) {
        Some(b'Z') => Some(ms.max(0) as u64),
        Some(sign @ (b'+' | b'-')) => {
            let oh = num(idx + 1, idx + 3)? * 60 + num(idx + 4, idx + 6)?;
            let off = oh * 60_000;
            Some(if *sign == b'+' { ms - off } else { ms + off }.max(0) as u64)
        }
        _ => None,
    }
}

#[cfg(unix)]
pub(super) fn local_parts(ms: u64) -> Option<(i64, u32, u32)> {
    let secs = (ms / 1000) as libc::time_t;
    let mut tm = std::mem::MaybeUninit::<libc::tm>::uninit();
    let got = unsafe { libc::localtime_r(&secs, tm.as_mut_ptr()) };
    if got.is_null() {
        return None;
    }
    let tm = unsafe { tm.assume_init() };
    let days = ((ms as i64) + tm.tm_gmtoff * 1000).div_euclid(86_400_000);
    Some((days, tm.tm_hour.max(0) as u32, tm.tm_min.max(0) as u32))
}

#[cfg(not(unix))]
pub(super) fn local_parts(ms: u64) -> Option<(i64, u32, u32)> {
    let days = (ms / 86_400_000) as i64;
    let secs = (ms / 1000) % 86_400;
    Some((days, (secs / 3600) as u32, ((secs % 3600) / 60) as u32))
}

pub fn local_day(ms: u64) -> i64 {
    local_parts(ms).map(|(days, _, _)| days).unwrap_or((ms / 86_400_000) as i64)
}

pub fn local_time_label(ms: u64) -> String {
    let (_, hour, minute) = local_parts(ms).unwrap_or((0, 0, 0));
    let suffix = if hour >= 12 { "PM" } else { "AM" };
    let hour12 = match hour % 12 {
        0 => 12,
        h => h,
    };
    format!("{hour12}:{minute:02} {suffix}")
}
