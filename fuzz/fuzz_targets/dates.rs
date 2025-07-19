#![no_main]

use std::sync::LazyLock;

use chrono::{Local, NaiveDate};
use libfuzzer_sys::fuzz_target;

static NOW: LazyLock<NaiveDate> = LazyLock::new(|| Local::now().date_naive());

fuzz_target!(|data: String| {
    alfred_craft::dates::extract_dates(&data, Some(*NOW));
});
