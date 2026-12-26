#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct Day {
  year: i32,
  month: i32,
  day: i32,
}

const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

impl Day {
  /// The day that comes `number` days after January 1, 1970.
  pub fn numbered(number: i32) -> Day {
    let shifted = number + 719_468;
    let era = shifted.div_euclid(146_097);
    let of_era = shifted.rem_euclid(146_097);
    let year = (of_era - of_era / 1_460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let from_march = (5 * of_year + 2) / 153;
    let month = (from_march + 2) % 12;
    Day {
      year: year + era * 400 + i32::from(month < 2) - 1_900,
      month,
      day: of_year - (153 * from_march + 2) / 5 + 1,
    }
  }

  /// How many days it comes after January 1, 1970.
  pub fn number(self) -> i32 {
    let year = self.year + 1_900 - i32::from(self.month < 2);
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let of_year = (153 * ((self.month + 10) % 12) + 2) / 5 + self.day - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
  }

  /// The number of the Sunday its week begins on.
  pub fn week(self) -> i32 {
    self.number() - (self.number() + 4).rem_euclid(7)
  }

  pub fn weekday(self) -> &'static str {
    WEEKDAYS[(self.number() + 4).rem_euclid(7) as usize]
  }

  pub fn month(self) -> &'static str {
    MONTHS[self.month.rem_euclid(12) as usize]
  }

  pub fn of_month(self) -> i32 {
    self.day
  }

  pub fn short(self) -> String {
    format!("{} {}", &self.month()[..3], self.day)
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
  fn a_day_keeps_its_number_its_weekday_and_the_sunday_its_week_begins_on() {
    let day = |year: i32, month: i32, day: i32| Day { year: year - 1_900, month: month - 1, day };
    for (shown, number, weekday, week) in [
      (day(1970, 1, 1), 0, "Thu", -4),
      (day(2024, 2, 29), 19_782, "Thu", 19_778),
      (day(2024, 3, 1), 19_783, "Fri", 19_778),
      (day(2026, 12, 20), 20_807, "Sun", 20_807),
      (day(2027, 1, 1), 20_819, "Fri", 20_814),
    ] {
      assert_eq!((shown.number(), shown.weekday(), shown.week()), (number, weekday, week), "{shown:?}");
      assert_eq!(Day::numbered(number), shown);
    }
  }

  #[test]
  fn a_day_shows_as_its_short_month_and_number() {
    let day = |month, day| Day { year: 126, month, day };

    assert_eq!((day(0, 3).short(), day(11, 23).short()), (String::from("Jan 3"), String::from("Dec 23")));
  }
}
