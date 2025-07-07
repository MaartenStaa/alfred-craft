mod block;
mod database;
mod spaces;

use database::Database;
use spaces::*;

fn main() -> anyhow::Result<()> {
    let spaces = match get_spaces() {
        Ok(spaces) => spaces,
        Err(e) => {
            eprintln!("Error retrieving spaces: {}", e);
            std::process::exit(1);
        }
    };

    for space in spaces {
        dbg!(&space);
        let database = Database::open(&space)?;
        let terms = std::env::args().skip(1).collect::<Vec<_>>();
        let blocks = database.search_blocks(terms.first().map(|a| a.as_str()))?;

        dbg!(&blocks);
    }

    Ok(())
}
