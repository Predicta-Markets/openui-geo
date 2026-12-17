//! Build-time helper: downloads the spatial extension for this DuckDB build into the directory
//! given as the first argument. Not used at run time (the server only runs `LOAD`).
fn main() {
    let dir = std::env::args()
        .nth(1)
        .expect("usage: install_spatial <dir>");
    let c = duckdb::Connection::open_in_memory().unwrap();
    c.execute_batch(&format!(
        "SET extension_directory='{}'; INSTALL spatial;",
        dir.replace('\'', "''")
    ))
    .unwrap();
    let v: String = c.query_row("SELECT version()", [], |r| r.get(0)).unwrap();
    println!("installed spatial for DuckDB {v} into {dir}");
}
