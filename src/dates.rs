use std::sync::LazyLock;

use chrono::{Datelike, Days, Local, Months, NaiveDate, TimeDelta, Weekday};
use regex::{Captures, Regex};
use tracing::instrument;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum ParsedDate {
    /// Found a date that is due
    Deadline(NaiveDate),
    /// Found another date
    Regular(NaiveDate),
}

impl ParsedDate {
    pub fn to_naive_date(self) -> NaiveDate {
        match self {
            ParsedDate::Deadline(date) => date,
            ParsedDate::Regular(date) => date,
        }
    }
}

#[instrument]
pub fn extract_dates(input: &str, today: Option<NaiveDate>) -> (String, Vec<ParsedDate>) {
    let today = today.unwrap_or_else(|| Local::now().date_naive());

    let re = get_date_regex();
    let mut result_str_components = vec![];
    let mut dates = vec![];
    let mut last_position = 0;
    for capture in re.captures_iter(input) {
        let is_deadline = capture.name("due").is_some();
        let full_match = capture.get(0).unwrap();
        let start = full_match.start();
        if start > last_position {
            // Append the part of the input that is not a date
            let component = input[last_position..start].trim();
            if !component.is_empty() {
                result_str_components.push(component);
            }
            // dbg!(last_position, start, input[last_position..start].trim());
        }
        last_position = full_match.end();

        let Some(date) = parse_date(&capture, today) else {
            // eprintln!("Failed to parse date from capture: {:#?}", capture);
            result_str_components.push(full_match.as_str().trim());
            continue;
        };

        // eprintln!("Found date: {:?} (is_deadline: {})", date, is_deadline);

        dates.push(if is_deadline {
            ParsedDate::Deadline(date)
        } else {
            ParsedDate::Regular(date)
        });
    }

    if input.len() > last_position {
        // Append the remaining part of the input that is not a date
        // eprintln!(
        //     "Appending remaining input from position {} (len = {}): {:?}",
        //     last_position,
        //     input.len(),
        //     input[last_position..].trim()
        // );
        result_str_components.push(input[last_position..].trim());
    }

    // dbg!(&result_str_components);

    (result_str_components.join(" "), dates)
}

#[instrument]
fn parse_date(capture: &Captures, today: NaiveDate) -> Option<NaiveDate> {
    // eprintln!("Parsing date from capture: {:#?}", capture);

    if let Some(xday) = capture.name("xday") {
        return match xday.as_str().to_ascii_lowercase().as_str() {
            "today" => Some(today),
            "tom" | "tomorrow" => today.checked_add_days(Days::new(1)),
            "yesterday" => today.checked_sub_days(Days::new(1)),
            _ => unreachable!(),
        };
    }

    if let Some(moment_str) = capture.name("moment") {
        let moment = parse_moment(moment_str.as_str().to_ascii_lowercase().as_str())
            .unwrap_or_else(|| panic!("{} is a valid moment", moment_str.as_str()));
        return Some(create_date_with_next_moment(moment, today));
    }

    if capture.name("next").is_some() {
        let when = capture.name("next_when").unwrap().as_str();
        let moment_or_unit = parse_moment_or_unit(when);

        return Some(create_date_with_next_moment_or_unit(moment_or_unit, today));
    }

    if capture.name("last").is_some() {
        let when = capture.name("last_when").unwrap().as_str();
        let moment_or_unit = parse_moment_or_unit(when);

        return Some(create_date_with_last_moment_or_unit(moment_or_unit, today));
    }

    if capture.name("in").is_some() {
        let count = capture.name("count").unwrap().as_str().parse().unwrap();
        let unit_str = capture.name("unit").unwrap().as_str();
        let unit = parse_unit(unit_str, count);

        return Some(create_date_with_delta(unit, today));
    }

    let dm = capture.name("dm").is_some();
    let md = capture.name("md").is_some();
    if dm || md {
        let d = if dm {
            capture
                .name("dm_day")
                .unwrap()
                .as_str()
                .parse::<u32>()
                .unwrap()
        } else {
            capture
                .name("md_day")
                .unwrap()
                .as_str()
                .parse::<u32>()
                .unwrap()
        };
        let m = if dm {
            capture
                .name("dm_month")
                .unwrap()
                .as_str()
                .to_ascii_lowercase()
        } else {
            capture
                .name("md_month")
                .unwrap()
                .as_str()
                .to_ascii_lowercase()
        };

        let y = if dm {
            capture
                .name("dm_year")
                .map(|year| year.as_str().parse().unwrap())
        } else {
            capture
                .name("md_year")
                .map(|year| year.as_str().parse().unwrap())
        };

        return create_from_date_components(y, &m, d, today);
    }

    todo!();
}

#[instrument]
fn create_date_with_next_moment_or_unit(moment: MomentOrUnit, today: NaiveDate) -> NaiveDate {
    match moment {
        MomentOrUnit::Moment(moment) => create_date_with_next_moment(moment, today),
        MomentOrUnit::Day => today.checked_add_days(Days::new(1)).unwrap(),
        MomentOrUnit::Week => {
            let today_weekday = today.weekday().number_from_monday();
            let days_to_add = 8 - today_weekday;

            // Monday next week
            today
                .checked_add_days(Days::new(days_to_add as u64))
                .unwrap()
        }
        MomentOrUnit::Month => {
            let next_month = today.checked_add_months(Months::new(1)).unwrap();
            next_month.with_day(1).unwrap()
        }
        MomentOrUnit::Year => {
            let next_year = today.with_year(today.year() + 1).unwrap();
            next_year.with_day(1).unwrap().with_month(1).unwrap()
        }
    }
}

#[instrument]
fn create_date_with_last_moment_or_unit(moment: MomentOrUnit, today: NaiveDate) -> NaiveDate {
    match moment {
        MomentOrUnit::Moment(moment) => create_date_with_last_moment(moment, today),
        MomentOrUnit::Day => today.checked_sub_days(Days::new(1)).unwrap(),
        MomentOrUnit::Week => {
            let today_weekday = today.weekday().number_from_monday();
            let days_to_sub = 6 + today_weekday;

            // Monday next week
            today
                .checked_sub_days(Days::new(days_to_sub as u64))
                .unwrap()
        }
        MomentOrUnit::Month => {
            let last_month = today.checked_sub_months(Months::new(1)).unwrap();
            last_month.with_day(1).unwrap()
        }
        MomentOrUnit::Year => {
            let last_year = today.with_year(today.year() - 1).unwrap();
            last_year.with_day(1).unwrap().with_month(1).unwrap()
        }
    }
}

#[instrument]
fn create_date_with_next_moment(moment: Moment, now: NaiveDate) -> NaiveDate {
    // eprintln!("Creating date with next moment: {:?}", moment);
    match moment {
        Moment::Weekday(weekday) => {
            let current_weekday = now.weekday();
            if current_weekday == weekday {
                now.checked_add_days(Days::new(7)).unwrap()
            } else {
                let days_until_weekday = (weekday.number_from_monday() as i32
                    - current_weekday.number_from_monday() as i32)
                    .rem_euclid(7);
                now.checked_add_days(Days::new(days_until_weekday as u64))
                    .unwrap()
            }
        }
        Moment::Month(month) => {
            let current_month = now.month();
            if current_month == month {
                let next_month = now.checked_add_months(Months::new(12)).unwrap();
                next_month.with_day(1).unwrap()
            } else {
                let next_month = now.with_month(month).unwrap().with_day(1).unwrap();
                if month < current_month {
                    next_month.checked_add_months(Months::new(12)).unwrap()
                } else {
                    next_month
                }
            }
        }
    }
}

#[instrument]
fn create_date_with_last_moment(moment: Moment, now: NaiveDate) -> NaiveDate {
    // eprintln!("Creating date with last moment: {:?}", moment);
    match moment {
        Moment::Weekday(weekday) => {
            let current_weekday = now.weekday();
            if current_weekday == weekday {
                now.checked_sub_days(Days::new(7)).unwrap()
            } else {
                let days_until_weekday = (weekday.number_from_monday() as i32
                    - current_weekday.number_from_monday() as i32)
                    .rem_euclid(7);
                now.checked_sub_days(Days::new(days_until_weekday as u64))
                    .unwrap()
            }
        }
        Moment::Month(month) => {
            let current_month = now.month();
            if current_month == month {
                let last_month = now.checked_sub_months(Months::new(12)).unwrap();
                last_month.with_day(1).unwrap()
            } else {
                let last_month = now.with_month(month).unwrap().with_day(1).unwrap();
                if month > current_month {
                    last_month.checked_sub_months(Months::new(12)).unwrap()
                } else {
                    last_month
                }
            }
        }
    }
}

#[instrument]
fn create_date_with_delta(delta: UnitDelta, now: NaiveDate) -> NaiveDate {
    // eprintln!("Creating date with delta: {:?}", delta);
    match delta {
        UnitDelta::Regular(delta) => now + delta,
        UnitDelta::Months(months) => now.checked_add_months(months).unwrap(),
        UnitDelta::Years(years) => now.with_year(now.year() + years as i32).unwrap(),
    }
}

#[instrument]
fn create_from_date_components(
    y: Option<i32>,
    m: &str,
    d: u32,
    today: NaiveDate,
) -> Option<NaiveDate> {
    let Some(Moment::Month(month)) = parse_moment(m) else {
        panic!("{} is not a valid month", m);
    };

    let Some(new_date) = today.with_day(d).and_then(|date| date.with_month(month)) else {
        // eprintln!(
        //     "Failed to create date with day: {}, month: {}, today: {}",
        //     d, m, today
        // );
        return None;
    };

    match y {
        Some(y) => {
            if y < 100 {
                new_date.with_year(2000 + y)
            } else {
                new_date.with_year(y)
            }
        }
        None => {
            if new_date < today {
                // If the date is in the past, assume it's next year
                new_date.with_year(today.year() + 1)
            } else {
                Some(new_date)
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Moment {
    Weekday(Weekday),
    Month(u32),
}

#[instrument]
fn parse_moment(text: &str) -> Option<Moment> {
    Some(match text {
        "monday" | "mon" => Moment::Weekday(Weekday::Mon),
        "tuesday" | "tue" => Moment::Weekday(Weekday::Tue),
        "wednesday" | "wed" => Moment::Weekday(Weekday::Wed),
        "thursday" | "thu" => Moment::Weekday(Weekday::Thu),
        "friday" | "fri" => Moment::Weekday(Weekday::Fri),
        "saturday" | "sat" => Moment::Weekday(Weekday::Sat),
        "sunday" | "sun" => Moment::Weekday(Weekday::Sun),
        "january" | "jan" => Moment::Month(1),
        "february" | "feb" => Moment::Month(2),
        "march" | "mar" => Moment::Month(3),
        "april" | "apr" => Moment::Month(4),
        "may" => Moment::Month(5),
        "june" | "jun" => Moment::Month(6),
        "july" | "jul" => Moment::Month(7),
        "august" | "aug" => Moment::Month(8),
        "september" | "sept" | "sep" => Moment::Month(9),
        "october" | "oct" => Moment::Month(10),
        "november" | "nov" => Moment::Month(11),
        "december" | "dec" => Moment::Month(12),
        _ => return None,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MomentOrUnit {
    Moment(Moment),
    Day,
    Week,
    Month,
    Year,
}

#[instrument]
fn parse_moment_or_unit(text: &str) -> MomentOrUnit {
    if let Some(moment) = parse_moment(text) {
        return MomentOrUnit::Moment(moment);
    }

    match text {
        "day" => MomentOrUnit::Day,
        "week" => MomentOrUnit::Week,
        "month" => MomentOrUnit::Month,
        "year" => MomentOrUnit::Year,
        _ => unreachable!(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UnitDelta {
    Regular(TimeDelta),
    Months(Months),
    Years(usize),
}

#[instrument]
fn parse_unit(text: &str, n: usize) -> UnitDelta {
    match text {
        "day" | "days" => UnitDelta::Regular(TimeDelta::days(n as i64)),
        "week" | "weeks" => UnitDelta::Regular(TimeDelta::weeks(n as i64)),
        "month" | "months" => UnitDelta::Months(Months::new(n as u32)),
        "year" | "years" => UnitDelta::Years(n),
        _ => unreachable!(),
    }
}

#[instrument]
fn get_date_regex() -> &'static Regex {
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        let month = [
            "january",
            "jan",
            "february",
            "feb",
            "march",
            "mar",
            "april",
            "apr",
            "may",
            "june",
            "jun",
            "july",
            "jul",
            "august",
            "aug",
            "september",
            "sept",
            "sep",
            "october",
            "oct",
            "november",
            "nov",
            "december",
            "dec",
        ];
        let moment = [
            // days of the week
            "monday",
            "mon",
            "tuesday",
            "tue",
            "wednesday",
            "wed",
            "thursday",
            "thu",
            "friday",
            "fri",
            "saturday",
            "sat",
            "sunday",
            "sun",
        ];
        let unit_singular = ["day", "week", "month", "year"];
        let unit_plural = ["days", "weeks", "months", "years"];
        let moment_str = moment.join("|");
        let month_str = month.join("|");
        let moment_str = format!("{moment_str}|{month_str}");
        let unit_singular_str = unit_singular.join("|");
        let unit_plural_str = unit_plural.join("|");
        let unit_str = format!("{unit_plural_str}|{unit_singular_str}");
        let moment_or_unit_str = format!("{unit_singular_str}|{moment_str}");

        Regex::new(&format!(
        r"(?xi-u)
        # only on word boundaries
        \b
        # optional deadline prefix
        (?<due>due\s+)?
        (
            # today, tomorrow, yesterday
            (?<xday>today|tom(orrow)?|yesterday)|
            # date formats
            (?<dm>(?<dm_day>[12][0-9]?|3[01]?|[4-9])(st|nd|th)?(\s+of)?\s+(?<dm_month>{month_str})(,?\s+(?<dm_year>\d{{4}}|\d{{2}}))?)|
            (?<md>(?<md_month>{month_str})\s+(?<md_day>[12][0-9]?|3[01]?|[4-9])(st|nd|th)?(,?\s+(?<md_year>\d{{4}}|\d{{2}}))?)|
            # monday, january, day, week, etc
            (?<moment>{moment_str})|
            # 1st monday, 15th january, etc
            #((?<day>\d{{1,2}})\s+{moment_or_unit_str})|
            # this week, this saturday, etc
            (?<this>this\s+(?<this_when>{moment_or_unit_str}))|
            # next week, next saturday, etc
            (?<next>next\s+(?<next_when>{moment_or_unit_str}))|
            # last month, last april, etc
            (?<last>last\s+(?<last_when>{moment_or_unit_str}))|
            # in <x> weeks
            (?<in>in\s+(?<count>\d+)\s+(?<unit>{unit_str}))
        )
        # ending on a word boundary
        \b
    ",
    ))
    .unwrap()
    });

    &*RE
}

#[test]
fn test_extract_dates() {
    let today = NaiveDate::from_ymd_opt(2020, 5, 12).unwrap(); // Tuesday
    let input = "do some task Tuesday due in 3 weeks trailing";

    let (remaining, dates) = extract_dates(input, Some(today));
    assert_eq!(remaining, "do some task trailing");
    assert_eq!(
        dates,
        vec![
            ParsedDate::Regular(NaiveDate::from_ymd_opt(2020, 5, 19).unwrap()), // Next Tuesday
            ParsedDate::Deadline(
                NaiveDate::from_ymd_opt(2020, 6, 2).unwrap() // 3 weeks from today
            )
        ]
    );
}

#[test]
fn test_date_formats() {
    let today = NaiveDate::from_ymd_opt(2020, 5, 12).unwrap(); // Tuesday

    // Try to cover all patterns from the regex above
    for (input, expected) in [
        // today, tomorrow, yesterday
        ("today", today),
        ("tom", today.checked_add_days(Days::new(1)).unwrap()),
        ("yesterday", today.checked_sub_days(Days::new(1)).unwrap()),
        // moment
        // days of the week
        ("wednesday", today.checked_add_days(Days::new(1)).unwrap()), // Next Wednesday = tomorrow
        ("monday", today.checked_add_days(Days::new(6)).unwrap()),    // Last Monday
        ("tue", today.checked_add_days(Days::new(7)).unwrap()),       // Next Tuesday
        // months of the year
        ("june", NaiveDate::from_ymd_opt(2020, 6, 1).unwrap()),
        ("jan", NaiveDate::from_ymd_opt(2021, 1, 1).unwrap()),
        ("feb", NaiveDate::from_ymd_opt(2021, 2, 1).unwrap()),
        ("mar", NaiveDate::from_ymd_opt(2021, 3, 1).unwrap()),
        ("apr", NaiveDate::from_ymd_opt(2021, 4, 1).unwrap()),
        ("may", NaiveDate::from_ymd_opt(2021, 5, 1).unwrap()),
        ("friday", today.checked_add_days(Days::new(3)).unwrap()), // Next Friday
        ("saturday", today.checked_add_days(Days::new(4)).unwrap()), // Next Saturday
        ("sunday", today.checked_add_days(Days::new(5)).unwrap()), // Next Sunday
        // TODO: 1st monday, 15th january, etc
        // TODO: 1st of january, etc
        // TODO: this week, this saturday, etc
        // next <x>
        ("next friday", today.checked_add_days(Days::new(3)).unwrap()), // Next Friday
        ("next week", today.checked_add_days(Days::new(6)).unwrap()),   // Start of next week
        ("next month", NaiveDate::from_ymd_opt(2020, 6, 1).unwrap()),   // Start of next month
        ("next march", NaiveDate::from_ymd_opt(2021, 3, 1).unwrap()),   // Start of next March
        ("next year", NaiveDate::from_ymd_opt(2021, 1, 1).unwrap()),    // Start of next year
        // last <x>
        ("last friday", today.checked_sub_days(Days::new(3)).unwrap()), // Last Friday
        ("last week", today.checked_sub_days(Days::new(8)).unwrap()),   // Start of last week
        ("last month", NaiveDate::from_ymd_opt(2020, 4, 1).unwrap()),   // Start of last month
        ("last march", NaiveDate::from_ymd_opt(2020, 3, 1).unwrap()),   // Start of last March
        ("last june", NaiveDate::from_ymd_opt(2019, 6, 1).unwrap()),    // Start of last June
        ("last year", NaiveDate::from_ymd_opt(2019, 1, 1).unwrap()),    // Start of last year
        // date month
        ("15 june", NaiveDate::from_ymd_opt(2020, 6, 15).unwrap()), // 15th June this year
        ("1 january", NaiveDate::from_ymd_opt(2021, 1, 1).unwrap()), // 1st January next year
        (
            "31st december",
            NaiveDate::from_ymd_opt(2020, 12, 31).unwrap(),
        ), // Last day of this year
        ("2nd of july", NaiveDate::from_ymd_opt(2020, 7, 2).unwrap()), // 2nd of July this year
        ("4th mar 28", NaiveDate::from_ymd_opt(2028, 3, 4).unwrap()), // 4th March 2028
        (
            "1st of january, 2021",
            NaiveDate::from_ymd_opt(2021, 1, 1).unwrap(),
        ), // 1st January 2021
        (
            "15 feb, 2022",
            NaiveDate::from_ymd_opt(2022, 2, 15).unwrap(),
        ), // 15th February 2022
        // month date
        ("june 15", NaiveDate::from_ymd_opt(2020, 6, 15).unwrap()), // 15th June this year
        ("january 1", NaiveDate::from_ymd_opt(2021, 1, 1).unwrap()), // 1st January next year
        (
            "december 31st",
            NaiveDate::from_ymd_opt(2020, 12, 31).unwrap(),
        ), // Last day of this year
        ("July 2nd", NaiveDate::from_ymd_opt(2020, 7, 2).unwrap()), // 2nd of July this year
        ("mar 4th, 28", NaiveDate::from_ymd_opt(2028, 3, 4).unwrap()), // 4th March 2028
        (
            "January 1st, 2021",
            NaiveDate::from_ymd_opt(2021, 1, 1).unwrap(),
        ), // 1st January 2021
        (
            "feb 15, 2022",
            NaiveDate::from_ymd_opt(2022, 2, 15).unwrap(),
        ), // 15th February 2022
        // in x <unit>
        ("in 3 weeks", NaiveDate::from_ymd_opt(2020, 6, 2).unwrap()), // 3 weeks from today
        ("in 2 months", NaiveDate::from_ymd_opt(2020, 7, 12).unwrap()), // 2 months from today
        ("in 1 year", NaiveDate::from_ymd_opt(2021, 5, 12).unwrap()), // Same day next year
    ] {
        let (remaining, dates) = extract_dates(input, Some(today));
        assert_eq!(remaining, "", "{input} should result in no remaining input");
        assert_eq!(dates.len(), 1, "{input} should result in one date");
        assert_eq!(
            dates[0],
            ParsedDate::Regular(expected),
            "{input} should result in the expected date"
        );
    }
}
