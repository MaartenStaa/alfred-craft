use std::fmt::Debug;

use alfred::{Item, ItemBuilder};
use chrono::{Datelike, Duration, Local, Month, Months, TimeDelta, Weekday};
use tracing::instrument;

use crate::{dates, spaces::Space};

#[derive(Debug)]
pub struct TaskInput {
    title: String,
    schedule: Option<chrono::NaiveDate>,
    deadline: Option<chrono::NaiveDate>,
}

impl TaskInput {
    #[instrument]
    pub fn from_parsed_input(title: String, dates: Vec<dates::ParsedDate>) -> Self {
        let mut schedule = None;
        let mut deadline = None;
        for date in dates {
            match date {
                dates::ParsedDate::Regular(date_value) => {
                    schedule = Some(date_value);
                }
                dates::ParsedDate::Deadline(date_value) => {
                    deadline = Some(date_value);
                }
            }
        }

        TaskInput {
            title,
            schedule,
            deadline,
        }
    }

    #[instrument]
    pub fn from_input(input: String) -> Self {
        // We'll tokenize the input, and extract the schedule and deadline
        // if given. The schedule is given as `@<date-like>`, and the
        // deadline as `!<date-like>`.
        let tokens: Vec<_> = input.split_whitespace().collect();
        let mut title_parts = vec![];
        let mut schedule = None;
        let mut deadline = None;

        let mut tokens = tokens.iter();
        while let Some(token) = tokens.next() {
            if token.starts_with('@') {
                if let Some(date_result) =
                    DateLike::try_parse(token.trim_start_matches('@'), tokens.clone().copied())
                {
                    schedule = Some(date_result.date);
                    for _ in 0..date_result.tokens_used {
                        tokens.next(); // Consume the tokens used for the date
                    }

                    continue;
                }
            }
            if token.starts_with('!') {
                if let Some(date_result) =
                    DateLike::try_parse(token.trim_start_matches('!'), tokens.clone().copied())
                {
                    deadline = Some(date_result.date);
                    for _ in 0..date_result.tokens_used {
                        tokens.next(); // Consume the tokens used for the date
                    }

                    continue;
                }
            }

            title_parts.push(*token);
        }

        TaskInput {
            title: title_parts.join(" "),
            schedule,
            deadline,
        }
    }

    #[instrument]
    pub fn as_alfred_item(&self, space: &Space) -> Item<'static> {
        let mut arg = format!("craftdocs://createTask?title={}", self.title);
        if let Some(schedule) = self.schedule {
            arg.push_str(&format!("&schedule={}", schedule));
        }
        if let Some(deadline) = self.deadline {
            arg.push_str(&format!("&deadline={}", deadline));
        }

        let mut subtitle = space.details.name.clone();
        if let Some(schedule) = self.schedule {
            subtitle.push_str(&format!(" ⏺ Scheduled for {}", schedule.format("%Y-%m-%d")));
        }
        if let Some(deadline) = self.deadline {
            subtitle.push_str(&format!(" ⏺ Deadline {}", deadline.format("%Y-%m-%d")));
        }

        ItemBuilder::new(self.title.clone())
            .subtitle(subtitle)
            .arg(arg)
            .uid(format!("task-{}-{}", space.space_id, self.title))
            .into_item()
    }
}

#[derive(Debug)]
struct DateLike {
    date: chrono::NaiveDate,
    tokens_used: usize,
}

#[derive(Debug)]
enum ParseState {
    /// Starting state.
    Default,
    /// Saw `next`, expecting time scale.
    Next,
    /// Saw `in`, expecting number.
    In,
    /// Saw a number, expecting time scale.
    InNumber(usize),
}

#[derive(Debug)]
enum MomentOrUnit {
    Moment(Moment),
    Day,
    Week,
    Month,
    Year,
}

#[derive(Debug)]
enum Moment {
    Weekday(Weekday),
    Month(Month),
}

#[derive(Debug)]
enum UnitDelta {
    Regular(TimeDelta),
    Months(Months),
    Years(usize),
}

impl DateLike {
    /// Try to parse a date-like string, returning the parsed date and the number of tokens used.
    ///
    /// Inputs allowed are both literal dates in the format `YYYY-MM-DD` and relative dates like
    /// `today`, `yesterday`, or `tomorrow`. Or even `tuesday`, `next month`, `in 2 weeks`, and so
    /// forth.
    #[instrument]
    fn try_parse<'a>(
        initial: &'a str,
        mut tokens: impl Iterator<Item = &'a str> + Debug,
    ) -> Option<Self> {
        let mut tokens_used = 0;
        let mut token = initial.to_ascii_lowercase();
        let mut state = ParseState::Default;
        loop {
            match state {
                ParseState::Default => match token.as_str() {
                    "today" => return Some(Self::create_with_days_offset(0, tokens_used)),
                    "yesterday" => return Some(Self::create_with_days_offset(-1, tokens_used)),
                    "tomorrow" => return Some(Self::create_with_days_offset(1, tokens_used)),
                    "next" => state = ParseState::Next,
                    "in" => state = ParseState::In,
                    text => {
                        if let Some(moment) = Self::parse_moment(text) {
                            return Some(Self::create_with_next_moment(moment, tokens_used));
                        }

                        break;
                    }
                },
                ParseState::Next => {
                    if let Some(moment) = Self::parse_moment_or_unit(&token) {
                        return Some(Self::create_with_next_moment_or_unit(moment, tokens_used));
                    }
                }
                ParseState::In => {
                    if let Ok(n) = token.parse() {
                        state = ParseState::InNumber(n);
                    } else {
                        break;
                    }
                }
                ParseState::InNumber(n) => {
                    if let Some(delta) = Self::parse_unit(&token, n) {
                        return Some(Self::create_with_delta(delta, tokens_used));
                    }

                    break;
                }
            }

            if let Some(next_token) = tokens.next() {
                token = next_token.to_ascii_lowercase();
                tokens_used += 1;
            } else {
                break;
            }
        }

        None
    }

    #[instrument]
    fn create_with_days_offset(offset: i64, tokens_used: usize) -> Self {
        Self::create_with_delta(UnitDelta::Regular(Duration::days(offset)), tokens_used)
    }

    #[instrument]
    fn create_with_delta(delta: UnitDelta, tokens_used: usize) -> Self {
        let today = Local::now().date_naive();
        let date = match delta {
            UnitDelta::Regular(delta) => today + delta,
            UnitDelta::Months(months) => {
                today.checked_add_months(months).expect("next month exists")
            }
            UnitDelta::Years(years) => today
                .with_year(today.year() + years as i32)
                .expect("next year exists"),
        };

        Self { date, tokens_used }
    }

    #[instrument]
    fn create_with_next_moment_or_unit(moment: MomentOrUnit, tokens_used: usize) -> Self {
        match moment {
            MomentOrUnit::Moment(moment) => Self::create_with_next_moment(moment, tokens_used),
            MomentOrUnit::Day => Self::create_with_days_offset(1, tokens_used),
            MomentOrUnit::Week => {
                let mut date = Local::now().date_naive();
                let week_number = date.iso_week().week();
                let day = Duration::days(1);
                date += day;

                while date.iso_week().week() == week_number {
                    date += day;
                }

                Self { date, tokens_used }
            }
            MomentOrUnit::Month => {
                // Reset to 1st of this month, and then find the next month.
                let date = Local::now()
                    .date_naive()
                    .with_day(1)
                    .expect("every month has a 1st")
                    .checked_add_months(Months::new(1))
                    .expect("next month exists");

                Self { date, tokens_used }
            }
            MomentOrUnit::Year => {
                // Reset to 1st of January this year, and then find the next year.
                let mut date = Local::now()
                    .date_naive()
                    .with_month(1)
                    .expect("every year has a January")
                    .with_day(1)
                    .expect("every month has a 1st");
                date = date.with_year(date.year() + 1).expect("next year exists");

                Self { date, tokens_used }
            }
        }
    }

    #[instrument]
    fn create_with_next_moment(moment: Moment, tokens_used: usize) -> Self {
        // We find the next occurrence of the moment, and return the date.
        // For example, if the moment is `Moment::Tuesday`, and today is
        // Monday, we return tomorrow's date. If today is Tuesday, we return
        // next Tuesday's date.

        let mut date = Local::now().date_naive();

        match moment {
            Moment::Weekday(weekday) => {
                if date.weekday() == weekday {
                    date += Duration::days(1);
                }

                while date.weekday() != weekday {
                    date += Duration::days(1);
                }
            }
            Moment::Month(month) => {
                let month = month.number_from_month();

                if date.month() == month {
                    date += Duration::days(1);
                }

                while date.month() != month {
                    date += Duration::days(1);
                }
            }
        }

        Self { date, tokens_used }
    }

    #[instrument]
    fn parse_unit(text: &str, n: usize) -> Option<UnitDelta> {
        match text {
            "days" | "day" => Some(UnitDelta::Regular(Duration::days(n as i64))),
            "weeks" | "week" => Some(UnitDelta::Regular(Duration::weeks(n as i64))),
            "months" | "month" => Some(UnitDelta::Months(Months::new(n as u32))),
            "years" | "year" => Some(UnitDelta::Years(n)),
            _ => None,
        }
    }

    #[instrument]
    fn parse_moment_or_unit(text: &str) -> Option<MomentOrUnit> {
        if let Some(moment) = Self::parse_moment(text) {
            return Some(MomentOrUnit::Moment(moment));
        }

        match text {
            "day" => Some(MomentOrUnit::Day),
            "week" => Some(MomentOrUnit::Week),
            "month" => Some(MomentOrUnit::Month),
            "year" => Some(MomentOrUnit::Year),
            _ => None,
        }
    }

    #[instrument]
    fn parse_moment(text: &str) -> Option<Moment> {
        match text {
            // Days of the week
            "monday" | "mon" => Some(Moment::Weekday(Weekday::Mon)),
            "tuesday" | "tue" => Some(Moment::Weekday(Weekday::Tue)),
            "wednesday" | "wed" => Some(Moment::Weekday(Weekday::Wed)),
            "thursday" | "thu" => Some(Moment::Weekday(Weekday::Thu)),
            "friday" | "fri" => Some(Moment::Weekday(Weekday::Fri)),
            "saturday" | "sat" => Some(Moment::Weekday(Weekday::Sat)),
            "sunday" | "sun" => Some(Moment::Weekday(Weekday::Sun)),

            // Months of the year
            "january" | "jan" => Some(Moment::Month(Month::January)),
            "february" | "feb" => Some(Moment::Month(Month::February)),
            "march" | "mar" => Some(Moment::Month(Month::March)),
            "april" | "apr" => Some(Moment::Month(Month::April)),
            "may" => Some(Moment::Month(Month::May)),
            "june" | "jun" => Some(Moment::Month(Month::June)),
            "july" | "jul" => Some(Moment::Month(Month::July)),
            "august" | "aug" => Some(Moment::Month(Month::August)),
            "september" | "sep" => Some(Moment::Month(Month::September)),
            "october" | "oct" => Some(Moment::Month(Month::October)),
            "november" | "nov" => Some(Moment::Month(Month::November)),
            "december" | "dec" => Some(Moment::Month(Month::December)),

            _ => None,
        }
    }
}
