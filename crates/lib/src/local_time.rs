#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct Day {
  year: i32,
  month: i32,
  day: i32,
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

/// How many weekdays each month's days stand behind the year's, counted from March on.
const MONTH_SHIFTS: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];

impl Day {
  pub fn short(self) -> String {
    format!("{} {}", MONTHS[self.month.rem_euclid(12) as usize], self.day)
  }

  pub fn weekday(self) -> &'static str {
    let year = self.year + 1900 - i32::from(self.month < 2);
    let leaps = year / 4 - year / 100 + year / 400;
    WEEKDAYS[(year + leaps + MONTH_SHIFTS[self.month.rem_euclid(12) as usize] + self.day).rem_euclid(7) as usize]
  }
}

const WRITTEN: usize = 16;

fn number(text: &str) -> Option<i32> {
  text.bytes().all(|byte| byte.is_ascii_digit()).then(|| text.parse().ok()).flatten()
}

fn days_of(year: i32, month: i32) -> i32 {
  let leaps = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
  match month {
    2 => 28 + i32::from(leaps),
    4 | 6 | 9 | 11 => 30,
    _ => 31,
  }
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub struct Moment {
  pub day: Day,
  pub hour: i32,
  minute: i32,
  second: i32,
}

impl Moment {
  pub fn at(millis: u64) -> Moment {
    let seconds = (millis / 1000) as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    #[cfg(unix)]
    unsafe {
      libc::localtime_r(&seconds, &mut tm)
    };
    #[cfg(windows)]
    unsafe {
      libc::localtime_s(&mut tm, &seconds)
    };
    let day = Day {
      year: tm.tm_year,
      month: tm.tm_mon,
      day: tm.tm_mday,
    };
    Moment {
      day,
      hour: tm.tm_hour,
      minute: tm.tm_min,
      second: tm.tm_sec,
    }
  }

  pub fn now() -> Moment {
    Moment::at(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|since| since.as_millis() as u64).unwrap_or_default())
  }

  /// Reads a date and time as `written` prints it, in local time.
  pub fn read(text: &str) -> Option<Moment> {
    let parted = [(4, "-"), (7, "-"), (10, " "), (13, ":")].iter().all(|(at, mark)| text.get(*at..at + 1) == Some(mark));
    if !text.is_ascii() || text.len() != WRITTEN || !parted {
      return None;
    }
    let part = |from: usize, to: usize| number(&text[from..to]);
    let (year, month, day, hour, minute) = (part(0, 4)?, part(5, 7)?, part(8, 10)?, part(11, 13)?, part(14, 16)?);
    let exists = (1..=12).contains(&month) && (1..=days_of(year, month)).contains(&day) && hour < 24 && minute < 60;
    exists.then_some(Moment {
      day: Day { year: year - 1900, month: month - 1, day },
      hour,
      minute,
      second: 0,
    })
  }

  /// The epoch milliseconds of this local time, 0 of one before them, and none of one the clocks skip. Of a time they go through twice it is one of both.
  #[cfg(unix)]
  pub fn millis(self) -> Option<u64> {
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    (tm.tm_year, tm.tm_mon, tm.tm_mday) = (self.day.year, self.day.month, self.day.day);
    (tm.tm_hour, tm.tm_min, tm.tm_sec, tm.tm_isdst) = (self.hour, self.minute, self.second, -1);
    let seconds = unsafe { libc::mktime(&mut tm) };
    let kept = (tm.tm_mday, tm.tm_hour, tm.tm_min) == (self.day.day, self.hour, self.minute);
    (kept && seconds != -1).then(|| u64::try_from(seconds).unwrap_or_default() * 1000)
  }

  /// A date and time to the minute, as `2026-12-28 09:00`.
  pub fn written(self) -> String {
    let Day { year, month, day } = self.day;
    format!("{:04}-{:02}-{:02} {}", year + 1900, month + 1, day, self.to_minute())
  }

  pub fn to_minute(self) -> String {
    format!("{:02}:{:02}", self.hour, self.minute)
  }

  pub fn to_second(self) -> String {
    format!("{}:{:02}", self.to_minute(), self.second)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  const AT: u64 = 1_796_745_418_008;

  fn digits(shown: &str) -> Vec<bool> {
    shown.split(':').map(|part| part.len() == 2 && part.bytes().all(|byte| byte.is_ascii_digit())).collect()
  }

  #[test]
  fn a_time_shows_to_the_minute_or_to_the_second() {
    let moment = Moment::at(AT);

    assert_eq!(digits(&moment.to_minute()), [true, true]);
    assert_eq!(digits(&moment.to_second()), [true, true, true]);
    assert!(moment.to_second().starts_with(&moment.to_minute()) && moment.to_second().ends_with(":58"), "{}", moment.to_second());
  }

  #[test]
  fn a_moment_is_written_as_its_date_and_time() {
    let day = Day { year: 126, month: 0, day: 3 };

    assert_eq!(Moment { day, hour: 9, minute: 5, second: 59 }.written(), "2026-01-03 09:05");
  }

  #[test]
  fn a_written_time_reads_back_as_the_same_moment() {
    let read = |text| Moment::read(text).map(Moment::written);

    for text in ["2026-12-28 09:00", "2028-02-29 23:59", "2000-02-29 00:00", "2026-04-30 12:30"] {
      assert_eq!(read(text).as_deref(), Some(text));
    }
    for text in [
      "",
      "2026-12-28",
      "2026-12-28T09:00",
      "2026-02-29 09:00",
      "2100-02-29 09:00",
      "2026-04-31 09:00",
      "2026-00-10 09:00",
      "2026-12-00 09:00",
      "+026-12-28 09:00",
      "2026-12-28 é9:0",
    ] {
      assert_eq!(read(text), None, "{text}");
    }
  }

  #[cfg(unix)]
  #[test]
  fn a_local_time_and_its_milliseconds_lead_to_each_other() {
    let moment = Moment::at(AT);
    let read = Moment::read(&moment.written()).unwrap();

    assert_eq!(read.millis(), Some(AT / 60_000 * 60_000));
    assert_eq!(Moment::read("1960-01-01 00:00").unwrap().millis(), Some(0));
  }

  #[test]
  fn a_day_knows_its_weekday() {
    let weekday = |year: i32, month, day| Day { year: year - 1900, month: month - 1, day }.weekday();

    let known = [(2026, 12, 27, "Sun"), (2027, 1, 1, "Fri"), (2028, 2, 29, "Tue"), (2028, 3, 1, "Wed"), (2000, 1, 1, "Sat"), (2100, 3, 1, "Mon")];
    for (year, month, day, name) in known {
      assert_eq!(weekday(year, month, day), name, "{year}-{month}-{day}");
    }
  }

  #[test]
  fn a_day_shows_as_its_short_month_and_number() {
    let day = |month, day| Day { year: 126, month, day };

    assert_eq!((day(0, 3).short(), day(11, 23).short()), (String::from("Jan 3"), String::from("Dec 23")));
  }
}
