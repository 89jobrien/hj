//! Prints the arm comparison table for a HANDOFF tree.

use std::path::Path;

use index_eval::corpus;
use index_eval::eval::{self, QuerySet};

fn main() {
    let root = std::env::args()
        .nth(1)
        .unwrap_or_else(|| format!("{}/dev", std::env::var("HOME").unwrap_or_default()));
    let queries: QuerySet = toml::from_str(
        &std::fs::read_to_string("queries.toml").expect("queries.toml next to the crate"),
    )
    .expect("parse queries");

    let chunks = corpus::load(Path::new(&root));
    println!("corpus: {} chunks from {}", chunks.len(), root);

    let rows = eval::run(&chunks, &queries, 5);
    let (ltmx_r1, sqlite_r1) = eval::recall(&rows, 1);
    let (ltmx_r3, sqlite_r3) = eval::recall(&rows, 3);

    println!();
    println!("| query | ltmx top-1 | sqlite top-1 | ltmx us | sqlite us |");
    println!("| --- | --- | --- | --- | --- |");
    for row in &rows {
        println!(
            "| {} | {} | {} | {} | {} |",
            row.query,
            row.ltmx_hits.first().map(String::as_str).unwrap_or("-"),
            row.sqlite_hits.first().map(String::as_str).unwrap_or("-"),
            row.ltmx_micros,
            row.sqlite_micros
        );
    }
    println!();
    println!("recall@1: ltmx {ltmx_r1:.2} sqlite {sqlite_r1:.2}");
    println!("recall@3: ltmx {ltmx_r3:.2} sqlite {sqlite_r3:.2}");
}
