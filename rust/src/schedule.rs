//! "Start at" times, in the PC's local time.

use crate::history;

#[repr(C)]
#[derive(Default)]
struct SystemTime {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    milliseconds: u16,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLocalTime(time: *mut SystemTime);
}

fn seconds_today() -> u64 {
    let mut time = SystemTime::default();
    // SAFETY: the pointer is to a SYSTEMTIME-shaped struct that lives through the call.
    unsafe { GetLocalTime(&mut time) };
    u64::from(time.hour) * 3600 + u64::from(time.minute) * 60 + u64::from(time.second)
}

/// Reads "23:30" as seconds after midnight.
fn parse(text: &str) -> Option<u64> {
    let (hours, minutes) = text.trim().split_once(':')?;
    let (hours, minutes): (u64, u64) = (hours.parse().ok()?, minutes.parse().ok()?);
    (hours < 24 && minutes < 60).then_some(hours * 3600 + minutes * 60)
}

/// Seconds from `now` to the next time the clock shows `target`.
fn wait(now: u64, target: u64) -> u64 {
    (target + 86_400 - now) % 86_400
}

/// When a download may start, as seconds since 1970. An empty box means now (0).
pub fn start_time(text: &str) -> Result<u64, String> {
    if text.trim().is_empty() {
        return Ok(0);
    }
    let target = parse(text)
        .ok_or_else(|| format!("'{}' is not a time. Use 24-hour hh:mm, such as 23:30.", text.trim()))?;
    Ok(history::now() + wait(seconds_today(), target))
}

/// The clock time of a start time, for the list.
pub fn clock(at: u64) -> String {
    let seconds = (seconds_today() + at.saturating_sub(history::now())) % 86_400;
    format!("{:02}:{:02}", seconds / 3600, seconds / 60 % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times() {
        assert_eq!(parse("23:30"), Some(84_600));
        for bad in ["24:00", "1:60", "noon", "12", ""] {
            assert_eq!(parse(bad), None, "{bad}");
        }
        assert_eq!(wait(3600, 7200), 3600);
        // A time already past means tomorrow.
        assert_eq!(wait(7200, 3600), 82_800);
        assert_eq!(start_time(""), Ok(0));
        assert!(start_time("x").is_err());
    }
}
