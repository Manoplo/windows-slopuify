//! Dates and clocks: the calendar of a month, and what time it is somewhere else.

use windows::{
    Globalization::Calendar,
    Win32::{
        Globalization::{GetLocaleInfoEx, LOCALE_IFIRSTDAYOFWEEK},
        System::SystemInformation::GetLocalTime,
    },
    core::{HSTRING, PCWSTR, Result, h},
};

/// A date and an hour, as a clock on the wall would say them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moment {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    /// 0 is Sunday.
    pub weekday: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

impl Default for Moment {
    fn default() -> Self {
        Self::from_seconds(0)
    }
}

impl Moment {
    /// What the clock of this PC says.
    pub fn local() -> Self {
        // SAFETY: no parameters.
        let t = unsafe { GetLocalTime() };
        Self {
            year: t.wYear.into(),
            month: t.wMonth.into(),
            day: t.wDay.into(),
            weekday: t.wDayOfWeek.into(),
            hour: t.wHour.into(),
            minute: t.wMinute.into(),
            second: t.wSecond.into(),
        }
    }

    fn seconds(&self) -> i64 {
        let days = days_since_1970(self.year, self.month, self.day);
        days * 86400 + (self.hour * 3600 + self.minute * 60 + self.second) as i64
    }

    fn from_seconds(seconds: i64) -> Self {
        let (days, rest) = (seconds.div_euclid(86400), seconds.rem_euclid(86400) as u32);
        let (year, month, day) = date(days);
        Self {
            year,
            month,
            day,
            weekday: weekday(days),
            hour: rest / 3600,
            minute: rest / 60 % 60,
            second: rest % 60,
        }
    }

    pub fn plus_minutes(&self, minutes: i32) -> Self {
        Self::from_seconds(self.seconds() + minutes as i64 * 60)
    }

    /// Minutes since 1970: changes once a minute.
    pub fn minutes(&self) -> i64 {
        self.seconds().div_euclid(60)
    }

    /// Year and month, that many months from here.
    pub fn month_at(&self, months: i32) -> (i32, u32) {
        let n = self.year * 12 + self.month as i32 - 1 + months;
        (n.div_euclid(12), n.rem_euclid(12) as u32 + 1)
    }
}

/// Howard Hinnant's algorithm: years start in March, so the leap day goes last.
fn days_since_1970(year: i32, month: u32, day: u32) -> i64 {
    let y = year as i64 - (month <= 2) as i64;
    let era = y.div_euclid(400);
    let of_era = y.rem_euclid(400);
    let of_year = (153 * ((month as i64 + 9) % 12) + 2) / 5 + day as i64 - 1;
    era * 146097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719468
}

fn date(days: i64) -> (i32, u32, u32) {
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let n = z.rem_euclid(146097);
    let of_era = (n - n / 1460 + n / 36524 - n / 146096) / 365;
    let of_year = n - (365 * of_era + of_era / 4 - of_era / 100);
    let m = (5 * of_year + 2) / 153;
    let day = of_year - (153 * m + 2) / 5 + 1;
    let month = if m < 10 { m + 3 } else { m - 9 };
    let year = of_era + era * 400 + (month <= 2) as i64;
    (year as i32, month as u32, day as u32)
}

/// 0 is Sunday; 1970 began on a Thursday.
fn weekday(days: i64) -> u32 {
    (days + 4).rem_euclid(7) as u32
}

/// A day in the grid of a month.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Day {
    pub day: u32,
    /// 0 is Sunday.
    pub weekday: u32,
    /// It belongs to the month, and not to the one before or after.
    pub inside: bool,
}

/// Whole weeks, from the one with day 1. At least five, so that months look alike.
pub fn month_grid(year: i32, month: u32, first_weekday: u32) -> Vec<Day> {
    let first = days_since_1970(year, month, 1);
    let next = if month == 12 {
        days_since_1970(year + 1, 1, 1)
    } else {
        days_since_1970(year, month + 1, 1)
    };
    let before = (weekday(first) + 7 - first_weekday) % 7;
    let start = first - before as i64;
    let weeks = ((next - start + 6) / 7).max(5);
    (start..start + weeks * 7)
        .map(|n| Day {
            day: date(n).2,
            weekday: weekday(n),
            inside: (first..next).contains(&n),
        })
        .collect()
}

/// The day a week starts on, as the person has it in Windows. 0 is Sunday.
pub fn first_weekday() -> u32 {
    let mut digit = [0u16; 2];
    // SAFETY: Windows writes one digit and the end of the text.
    let wrote =
        unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_IFIRSTDAYOFWEEK, Some(&mut digit)) };
    // Windows counts from Monday.
    match digit[0].checked_sub(b'0'.into()) {
        Some(day) if wrote > 0 => (day as u32 + 1) % 7,
        _ => 1,
    }
}

/// What time it is in a zone of the IANA list, such as «Asia/Tokyo».
fn there(zone: &str) -> Result<Moment> {
    let c = Calendar::new()?;
    c.ChangeCalendarSystem(h!("GregorianCalendar"))?;
    c.ChangeClock(h!("24HourClock"))?;
    c.ChangeTimeZone(&HSTRING::from(zone))?;
    Ok(Moment {
        year: c.Year()?,
        month: c.Month()? as u32,
        day: c.Day()? as u32,
        weekday: c.DayOfWeek()?.0 as u32,
        hour: c.Hour()? as u32,
        minute: c.Minute()? as u32,
        second: c.Second()? as u32,
    })
}

/// Minutes that zone is ahead of this PC now.
pub fn ahead(zone: &str) -> Result<i32> {
    let there = there(zone)?.seconds();
    // Both readings are an instant apart.
    let seconds = there - Moment::local().seconds();
    Ok((seconds as f64 / 60.0).round() as i32)
}

pub fn zone_exists(zone: &str) -> bool {
    there(zone).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_go_and_come_back() {
        for days in -200_000..200_000 {
            let (y, m, d) = date(days);
            assert_eq!(days_since_1970(y, m, d), days);
        }
        assert_eq!(date(days_since_1970(2028, 2, 29)), (2028, 2, 29));
        let now = Moment::local();
        assert_eq!(Moment::from_seconds(now.seconds()), now);
        let eve = Moment::from_seconds(days_since_1970(2026, 12, 31) * 86400 + 23 * 3600);
        let later = eve.plus_minutes(90);
        assert_eq!((later.year, later.month, later.day), (2027, 1, 1));
        assert_eq!((later.hour, later.minute, later.weekday), (0, 30, 5));
        assert_eq!(eve.month_at(2), (2027, 2));
        assert_eq!(eve.month_at(-12), (2025, 12));
    }

    #[test]
    fn months_fill_whole_weeks() {
        let inside = |g: &[Day]| g.iter().filter(|d| d.inside).count();
        // January 2027 starts on a Friday.
        let g = month_grid(2027, 1, 1);
        assert_eq!((g.len(), g[0].day, inside(&g)), (35, 28, 31));
        assert!(g[4].inside && g[4].day == 1 && g[4].weekday == 5);
        assert_eq!(month_grid(2027, 1, 0).len(), 42);
        // February 2027 fits in four weeks.
        let g = month_grid(2027, 2, 1);
        assert_eq!((g.len(), g[0].day, inside(&g)), (35, 1, 28));
        assert_eq!(inside(&month_grid(2028, 2, 1)), 29);
        // Six weeks.
        assert_eq!(month_grid(2026, 8, 1).len(), 42);
        assert!(first_weekday() < 7);
    }

    #[test]
    fn zones_come_from_windows() {
        for zone in [
            "Asia/Tokyo",
            "America/New_York",
            "Europe/London",
            "Asia/Kolkata",
            "America/Argentina/Buenos_Aires",
            "Australia/Sydney",
            "Pacific/Auckland",
            "Etc/UTC",
        ] {
            assert!(zone_exists(zone), "{zone}");
        }
        for zone in ["Asia/Tokio", "Tokyo", "", "Europa/Madrid"] {
            assert!(!zone_exists(zone), "{zone}");
        }
        // Neither of them changes the clock in summer.
        assert_eq!(
            ahead("Asia/Kolkata").unwrap() - ahead("Etc/UTC").unwrap(),
            330
        );
        assert_eq!(
            ahead("Asia/Tokyo").unwrap() - ahead("Etc/UTC").unwrap(),
            540
        );
    }
}
