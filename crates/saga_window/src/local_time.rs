#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(crate) struct Day {
  year: i32,
  month: i32,
  day: i32,
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

impl Day {
  pub(crate) fn short(self) -> String {
    format!("{} {}", MONTHS[self.month.rem_euclid(12) as usize], self.day)
  }
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub(crate) struct Moment {
  pub(crate) day: Day,
  pub(crate) hour: i32,
  minute: i32,
  second: i32,
}

impl Moment {
  pub(crate) fn at(millis: u64) -> Moment {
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

  pub(crate) fn now() -> Moment {
    Moment::at(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|since| since.as_millis() as u64).unwrap_or_default())
  }

  pub(crate) fn to_minute(self) -> String {
    format!("{:02}:{:02}", self.hour, self.minute)
  }

  pub(crate) fn to_second(self) -> String {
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
  fn a_day_shows_as_its_short_month_and_number() {
    let day = |month, day| Day { year: 126, month, day };

    assert_eq!((day(0, 3).short(), day(11, 23).short()), (String::from("Jan 3"), String::from("Dec 23")));
  }
}
