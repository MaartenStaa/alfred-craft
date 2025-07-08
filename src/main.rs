mod block;
use alfred::ItemBuilder;
mod database;
mod spaces;

use std::io::stdout;

use database::Database;
use spaces::*;

use clap::{Parser, Subcommand};

use crate::block::Block;

#[derive(Debug, Parser)]
#[command(about = "Integrates with Craft docs, for use in Alfred.")]
struct Args {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// List recently used pages.
    Recent,
    /// Go to daily notes.
    Daily {
        /// An optional date in the format YYYY-MM-DD, or a filter for the default
        /// today/yesterday/tomorrow.
        date: Option<String>,
    },
    /// Search inside blocks.
    Search {
        /// Text to search for.
        terms: String,
    },
    /// Navigate to a specific space.
    Space,
}

fn main() -> anyhow::Result<()> {
    let Args { command } = Args::parse();

    let result = match command {
        Command::Recent => recent(),
        Command::Daily { date } => daily(date),
        Command::Search { terms } => search(terms),
        Command::Space => spaces(),
    }?;

    dbg!(&result);

    alfred::json::write_items(stdout(), &result)?;

    Ok(())
}

fn recent() -> anyhow::Result<Vec<alfred::Item<'static>>> {
    todo!();
}

fn daily(date: Option<String>) -> anyhow::Result<Vec<alfred::Item<'static>>> {
    let spaces = get_spaces()?;

    let date_regex = regex::Regex::new(r"^\d{4}-\d{2}-\d{2}$")?;
    let mut queries = vec![];
    let default_queries = ["today", "yesterday", "tomorrow"];
    match date.as_deref() {
        Some(date) if date_regex.is_match(date) => {
            queries.push(date);
        }
        Some(filter) => {
            for q in &default_queries {
                if q.contains(filter) {
                    queries.push(q);
                }
            }

            if queries.is_empty() {
                // If no default matches, just add all defaults
                queries.extend(&default_queries);
            }
        }
        _ => {
            // Default to today, yesterday, and tomorrow
            queries.extend(&default_queries);
        }
    }

    let mut items = vec![];
    for space in spaces {
        for date in &queries {
            items.push(
                ItemBuilder::new(format!("Daily note for {date}"))
                    .subtitle(format!(
                        "Open daily note for {date} in {}",
                        space.details.name
                    ))
                    .arg(format!(
                        "craftdocs://openByQuery?query={}&spaceId={}",
                        date, space.space_id
                    ))
                    .uid(format!("daily-note-{}-{}", space.space_id, date))
                    // .icon(alfred::Icon::U)
                    .into_item(),
            );
        }
    }

    Ok(items)
}

fn search(terms: String) -> anyhow::Result<Vec<alfred::Item<'static>>> {
    let spaces = match get_spaces() {
        Ok(spaces) => spaces,
        Err(e) => {
            eprintln!("Error retrieving spaces: {}", e);
            std::process::exit(1);
        }
    };

    let mut blocks = vec![];
    for space in spaces {
        dbg!(&space);
        let database = Database::open(&space)?;
        // let blocks = database.search_blocks(&terms)?;
        blocks.extend(database.search_blocks(&terms)?);
    }

    dbg!(&blocks);

    Ok(blocks.into_iter().map(Block::into_alfred_item).collect())
}

fn spaces() -> anyhow::Result<Vec<alfred::Item<'static>>> {
    let spaces = get_spaces()?;
    let tabs = ["calendar", "search", "documents"];

    Ok(spaces
        .into_iter()
        .flat_map(|space| {
            std::iter::once(space.as_alfred_item(None))
                .chain(tabs.iter().map(move |tab| space.as_alfred_item(Some(tab))))
        })
        .collect())
}
