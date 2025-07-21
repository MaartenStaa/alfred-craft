#![no_main]

use std::sync::{Arc, OnceLock};

use alfred_craft::database::Database;
use libfuzzer_sys::fuzz_target;

static DATABASE: OnceLock<alfred_craft::database::Database> = OnceLock::new();

fuzz_target!(
    init: {
        let spaces = alfred_craft::spaces::get_spaces().unwrap();
        let primary_space = spaces.into_iter().find(|s| s.primary).unwrap();
        let db = Database::open(Arc::new(primary_space)).unwrap();
        DATABASE.set(db).unwrap();
    },
    |data: &str| {
        let connection = DATABASE.get().unwrap().get_connection().unwrap();
        connection.search_blocks(Some(data)).unwrap();
    }
);
