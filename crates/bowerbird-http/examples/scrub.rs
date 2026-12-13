//! Scrubs recorded answers into a Fixtures folder by its `SCRUB_RULES` entry. From the
//! repo root:
//!
//! ```text
//! cargo run -p bowerbird-http --features testing --example scrub -- <folder> <answer.json>...
//! ```
//!
//! Each answer lands in the folder under its own file name. Prints only names and sizes:
//! a key in an answer must never reach a transcript.

use std::error::Error;
use std::path::Path;

use bowerbird_http::testing::{rules_for, scrub};
use serde_json::Value;

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let folder = args
        .next()
        .ok_or("usage: scrub <folder> <answer.json>...")?;
    let rules = rules_for(&folder)
        .ok_or_else(|| format!("{folder}: not in SCRUB_RULES; add its rules first"))?;
    for answer in args {
        let answer = Path::new(&answer);
        let name = answer.file_name().ok_or("an answer names no file")?;
        let value: Value = serde_json::from_slice(&std::fs::read(answer)?)?;
        let bytes = serde_json::to_vec(&scrub(value, rules))?;
        std::fs::write(Path::new(&folder).join(name), &bytes)?;
        eprintln!("{}: {} bytes", name.display(), bytes.len());
    }
    Ok(())
}
