use chrono::{Datelike, NaiveDate};

pub fn date_to_text(date: NaiveDate, now: NaiveDate) -> String {
    if date == now {
        return "today".to_string();
    } else if Some(date) == now.pred_opt() {
        return "yesterday".to_string();
    } else if Some(date) == now.succ_opt() {
        return "tomorrow".to_string();
    }

    // Enough space for the longest possible string (`September 31st, 2020`)
    let mut result = String::with_capacity(20);
    result.push_str(&date.format("%B %-d").to_string());
    let day = date.day();
    result.push_str(if day % 10 == 1 && day != 11 {
        "st"
    } else if day % 10 == 2 && day != 12 {
        "nd"
    } else if day % 10 == 3 && day != 13 {
        "rd"
    } else {
        "th"
    });

    if date.year() != now.year() || date < now {
        result.push_str(&format!(", {}", date.year()));
    }

    result
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;

    #[test]
    fn test_date_to_text_todayish() {
        let today = NaiveDate::from_ymd_opt(2023, 10, 1).unwrap();

        assert_eq!(super::date_to_text(today, today), "today".to_string());
        assert_eq!(
            super::date_to_text(NaiveDate::from_ymd_opt(2023, 9, 30).unwrap(), today),
            "yesterday".to_string()
        );
        assert_eq!(
            super::date_to_text(NaiveDate::from_ymd_opt(2023, 10, 2).unwrap(), today),
            "tomorrow".to_string()
        );
    }

    #[test]
    fn test_date_to_text_same_year() {
        let today = NaiveDate::from_ymd_opt(2023, 5, 1).unwrap();

        assert_eq!(
            super::date_to_text(NaiveDate::from_ymd_opt(2023, 9, 29).unwrap(), today),
            "September 29th".to_string()
        );
        assert_eq!(
            super::date_to_text(NaiveDate::from_ymd_opt(2023, 12, 2).unwrap(), today),
            "December 2nd".to_string()
        );
        assert_eq!(
            super::date_to_text(NaiveDate::from_ymd_opt(2023, 10, 1).unwrap(), today),
            "October 1st".to_string()
        );
    }

    #[test]
    fn test_date_to_text_same_year_before_today() {
        let today = NaiveDate::from_ymd_opt(2023, 5, 1).unwrap();

        assert_eq!(
            super::date_to_text(NaiveDate::from_ymd_opt(2023, 4, 29).unwrap(), today),
            "April 29th, 2023".to_string()
        );
        assert_eq!(
            super::date_to_text(NaiveDate::from_ymd_opt(2023, 1, 1).unwrap(), today),
            "January 1st, 2023".to_string()
        );
    }

    #[test]
    fn test_date_to_text_different_year() {
        let today = NaiveDate::from_ymd_opt(2023, 10, 1).unwrap();

        assert_eq!(
            super::date_to_text(NaiveDate::from_ymd_opt(2020, 9, 30).unwrap(), today),
            "September 30th, 2020".to_string()
        );
        assert_eq!(
            super::date_to_text(NaiveDate::from_ymd_opt(2022, 12, 2).unwrap(), today),
            "December 2nd, 2022".to_string()
        );
        assert_eq!(
            super::date_to_text(NaiveDate::from_ymd_opt(2021, 10, 1).unwrap(), today),
            "October 1st, 2021".to_string()
        );
    }

    #[test]
    fn test_date_to_text_ordinals() {
        let today = NaiveDate::from_ymd_opt(2023, 5, 1).unwrap();

        for (day, expected) in [
            (1, "st"),
            (11, "th"),
            (21, "st"),
            (31, "st"),
            (2, "nd"),
            (12, "th"),
            (22, "nd"),
            (3, "rd"),
            (13, "th"),
            (23, "rd"),
            (4, "th"),
            (14, "th"),
            (24, "th"),
            (5, "th"),
            (15, "th"),
            (25, "th"),
            (6, "th"),
            (16, "th"),
            (26, "th"),
            (7, "th"),
            (17, "th"),
            (27, "th"),
            (8, "th"),
            (18, "th"),
            (28, "th"),
            (9, "th"),
            (19, "th"),
            (29, "th"),
            (10, "th"),
            (20, "th"),
            (30, "th"),
        ] {
            let date = NaiveDate::from_ymd_opt(2023, 10, day).unwrap();
            let expected_text = format!("October {}{}", day, expected);
            assert_eq!(super::date_to_text(date, today), expected_text);
        }
    }
}
