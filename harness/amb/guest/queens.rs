//! N queens on a board of N by N, none attacking another. What is known of the search is with the operating system alone:
//! each queen is a process, and holds a file for its column and for each of its two diagonals. A file that is there
//! already means that the queen is attacked. Nothing is ever taken back here: no file is removed and no process ended.
//! `fail` does that.
//!
//!   queens N             the search, by the two calls
//!   queens N litter      a control: something is left over from the beginning, and has to be noticed
//!   queens N served      no search of its own: does what it is asked through a pipe, for the baseline

mod amb;

use std::fs::OpenOptions;
use std::io::{PipeWriter, Read, Write};
use std::process::Command;

const BOARD: &str = "/tmp/board";

unsafe extern "C" {
    fn fork() -> std::ffi::c_int;
}

/// A queen: takes its files, says whether it got all of them, and stays.
fn queen(row: u32, column: u32, n: u32, mut out: PipeWriter) -> ! {
    let lines = [
        format!("column-{column}"),
        format!("up-{}", row + column),
        format!("down-{}", row + n - column),
    ];
    let safe = lines.iter().all(|line| {
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(format!("{BOARD}/{line}"));
        file.is_ok_and(|mut file| write!(file, "{row}").is_ok())
    });
    out.write_all(&[safe.into()]).expect("the answer is told");
    loop {
        std::thread::park();
    }
}

/// Puts a queen there: whether no other attacks it.
fn place(row: u32, column: u32, n: u32) -> bool {
    let (mut told, tell) = std::io::pipe().expect("a pipe");
    // SAFETY: this process has one thread.
    match unsafe { fork() } {
        0 => queen(row, column, n, tell),
        child => assert!(child > 0, "a queen starts"),
    }
    let mut safe = [0];
    told.read_exact(&mut safe).expect("the queen answers");
    safe == [1]
}

/// The processes that this one started and that are still there.
fn queens() -> usize {
    let me = std::process::id().to_string();
    let all = std::fs::read_dir("/proc").expect("/proc is read");
    all.filter_map(|entry| std::fs::read_to_string(entry.ok()?.path().join("stat")).ok())
        .filter(|stat| {
            // After the name, which ends in the last bracket: the state and the parent.
            let after = stat.rsplit_once(") ").map_or("", |(_, after)| after);
            after.split(' ').nth(1) == Some(&me)
        })
        .count()
}

fn files() -> usize {
    std::fs::read_dir(BOARD).expect("the board").count()
}

/// Ends the search if more is there than the queens of `rows` rows: something of a branch that failed.
fn nothing_left_over(rows: u32) {
    let (files, queens) = (files(), queens());
    if (files, queens) != (3 * rows as usize, rows as usize) {
        println!("queens: LEFT OVER: {files} files and {queens} processes, of {rows} queens");
        std::process::exit(1);
    }
}

/// The column of each row's queen, as the files have it.
fn solution(n: u32) -> String {
    let mut columns = vec![String::new(); n as usize];
    for column in 0..n {
        let row = std::fs::read_to_string(format!("{BOARD}/column-{column}"));
        if let Some(row) = row.ok().and_then(|row| row.parse::<usize>().ok()) {
            columns[row] = column.to_string();
        }
    }
    format!(
        "queens: solution {}; {} files, {} processes",
        columns.join(" "),
        files(),
        queens()
    )
}

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let n: u32 = words[0].parse().expect("N");
    std::fs::create_dir(BOARD).expect("a new board");
    match words.get(1).map(String::as_str) {
        Some("served") => serve(n),
        Some("litter") => drop(place(0, 0, n)),
        _ => {}
    }

    for row in 0..n {
        let column = amb::guess(n);
        nothing_left_over(row);
        if !place(row, column, n) {
            amb::fail();
        }
    }
    println!("{}", solution(n));
}

/// Takes `ROW COLUMN` at one pipe and answers at the other: `attacked`, `safe`, or the solution with the last queen.
fn serve(n: u32) -> ! {
    let made = Command::new("mkfifo")
        .args(["/tmp/order", "/tmp/answer"])
        .status();
    assert!(made.is_ok_and(|made| made.success()), "the pipes are made");
    loop {
        let order = std::fs::read_to_string("/tmp/order").expect("an order");
        let mut words = order
            .split_whitespace()
            .map(|word| word.parse().expect("a number"));
        let (row, column) = (
            words.next().expect("a row"),
            words.next().expect("a column"),
        );
        nothing_left_over(row);
        let answer = match place(row, column, n) {
            false => "attacked".to_owned(),
            true if row + 1 == n => solution(n),
            true => "safe".to_owned(),
        };
        std::fs::write("/tmp/answer", answer).expect("the answer is waited for");
    }
}
