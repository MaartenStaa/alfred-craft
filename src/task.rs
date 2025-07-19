use std::fmt::Debug;

use alfred::{Item, ItemBuilder};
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
