//! A map of guest-physical memory with the written pages on it and a table beside it: for a terminal, or as one SVG
//! image of 1920 by 1080.

use std::fmt::Write as _;

const COLUMNS: usize = 128;
const ROWS: usize = 64;
type Colour = [u8; 3];
const BACK: Colour = [13, 17, 23];
const EMPTY: Colour = [27, 33, 42];

/// A line of the table: a class's own, or a region's of the class above it.
pub struct Row {
    pub class: bool,
    /// The class's colour, where the map shows classes.
    pub colour: Option<Colour>,
    pub name: String,
    pub counts: Vec<u64>,
}

pub struct Picture {
    pub title: String,
    pub about: String,
    /// The colour of each group.
    pub groups: Vec<Colour>,
    /// The pages, each with its group.
    pub pages: Vec<(u64, usize)>,
    pub total: u64,
    /// The names of the counts, with the colour where the map shows them.
    pub heads: Vec<(String, Option<Colour>)>,
    pub rows: Vec<Row>,
    pub notes: Vec<String>,
}

impl Picture {
    /// How many pages one cell is.
    fn cell(&self) -> u64 {
        self.total.div_ceil((COLUMNS * ROWS) as u64)
    }

    fn legend(&self) -> String {
        let cell = self.cell();
        format!(
            "One cell is {cell} pages ({} KiB) next to each other in guest-physical memory; a row is {} MiB. Its colour is \
             that of most of its written pages. Brighter: more of them, from 1 to {cell}.",
            cell * 4,
            cell * 4 * COLUMNS as u64 / 1024,
        )
    }

    /// The colour of each cell; none where nothing was written.
    fn cells(&self) -> Vec<Option<Colour>> {
        let cell = self.cell();
        let mut counts = vec![vec![0u64; self.groups.len()]; COLUMNS * ROWS];
        for (page, group) in &self.pages {
            counts[(page / cell) as usize][*group] += 1;
        }
        let shade = |groups: &Vec<u64>| {
            let written: u64 = groups.iter().sum();
            // The first of the groups with the most.
            let most = (0..groups.len()).rev().max_by_key(|group| groups[*group])?;
            let bright = 0.6 + 0.4 * (written as f64).ln() / (cell.max(2) as f64).ln();
            let mix = |of: usize| {
                let (from, to) = (f64::from(EMPTY[of]), f64::from(self.groups[most][of]));
                (from + (to - from) * bright) as u8
            };
            (written != 0).then(|| [mix(0), mix(1), mix(2)])
        };
        counts.iter().map(shade).collect()
    }

    pub fn terminal(&self) -> String {
        let mut out = format!("\x1b[1m{}\x1b[0m\n{}\n\n", self.title, self.about);
        let cells = self.cells();
        let colour = |[red, green, blue]: Colour| format!("{red};{green};{blue}");
        for (row, pair) in cells.chunks(COLUMNS * 2).enumerate() {
            let at = row as u64 * 2 * COLUMNS as u64 * self.cell() / 256;
            let _ = match row % 4 {
                0 => write!(out, "{at:>5} MiB "),
                _ => write!(out, "{:10}", ""),
            };
            let (upper, lower) = pair.split_at(COLUMNS);
            for (upper, lower) in upper.iter().zip(lower) {
                let (upper, lower) = (upper.unwrap_or(EMPTY), lower.unwrap_or(EMPTY));
                let _ = write!(
                    out,
                    "\x1b[38;2;{};48;2;{}m\u{2580}",
                    colour(upper),
                    colour(lower)
                );
            }
            out.push_str("\x1b[0m\n");
        }
        let _ = writeln!(out, "\n{}\n", self.legend());
        let square = |shown: Option<Colour>| match shown {
            Some(shown) => format!("\x1b[38;2;{}m\u{2588}\u{2588}\x1b[0m", colour(shown)),
            None => "  ".into(),
        };
        let _ = write!(out, "{:<62}", "    whose at the mark");
        for (head, shown) in &self.heads {
            let _ = write!(
                out,
                "{}{} {head}",
                " ".repeat(13 - head.len()),
                square(*shown)
            );
        }
        out.push('\n');
        for row in &self.rows {
            let name = format!("{}{}", if row.class { "" } else { "  " }, row.name);
            let _ = write!(out, "{}  {name:<58}", square(row.colour));
            row.counts.iter().for_each(|count| {
                let _ = write!(out, "{count:>16}");
            });
            out.push('\n');
        }
        out.push('\n');
        self.notes.iter().for_each(|note| {
            let _ = writeln!(out, "{note}");
        });
        out
    }

    pub fn svg(&self) -> String {
        const PITCH: usize = 10;
        const LEFT: usize = 115;
        const TOP: usize = 150;
        const TABLE: usize = 1420;
        const RIGHT: usize = 1900;
        const COLUMN: usize = 80;
        let colour = |[red, green, blue]: Colour| format!("#{red:02x}{green:02x}{blue:02x}");
        let mut out = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1920 1080\" width=\"1920\" height=\"1080\" \
             font-family=\"ui-monospace,Menlo,Consolas,monospace\" font-size=\"20\" fill=\"#c9d1d9\">\n\
             <rect width=\"1920\" height=\"1080\" fill=\"{}\"/>\n",
            colour(BACK)
        );
        let text = |out: &mut String, x: usize, y: usize, more: &str, words: &str| {
            let words = words
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;");
            let _ = writeln!(out, "<text x=\"{x}\" y=\"{y}\" {more}>{words}</text>");
        };
        text(
            &mut out,
            40,
            62,
            "font-size=\"40\" font-weight=\"bold\" fill=\"#ffffff\"",
            &self.title,
        );
        text(&mut out, 40, 108, "font-size=\"25\"", &self.about);
        // The empty cells are one pattern, so that the file stays small.
        let _ = writeln!(
            out,
            "<pattern id=\"empty\" x=\"{LEFT}\" y=\"{TOP}\" width=\"{PITCH}\" height=\"{PITCH}\" \
             patternUnits=\"userSpaceOnUse\"><rect width=\"9\" height=\"9\" fill=\"{}\"/></pattern>\n\
             <rect x=\"{LEFT}\" y=\"{TOP}\" width=\"{}\" height=\"{}\" fill=\"url(#empty)\"/>",
            colour(EMPTY),
            COLUMNS * PITCH,
            ROWS * PITCH
        );
        for (at, cell) in self.cells().into_iter().enumerate() {
            let (x, y) = (LEFT + at % COLUMNS * PITCH, TOP + at / COLUMNS * PITCH);
            if at % (COLUMNS * 8) == 0 {
                let mib = at as u64 * self.cell() / 256;
                text(
                    &mut out,
                    LEFT - 12,
                    y + 16,
                    "text-anchor=\"end\" font-size=\"18\"",
                    &format!("{mib} MiB"),
                );
            }
            if let Some(shown) = cell {
                let fill = colour(shown);
                let _ = writeln!(
                    out,
                    "<rect x=\"{x}\" y=\"{y}\" width=\"9\" height=\"9\" fill=\"{fill}\"/>"
                );
            }
        }
        let columns = |at: usize| RIGHT - (self.heads.len() - 1 - at) * COLUMN;
        for (at, (head, shown)) in self.heads.iter().enumerate() {
            let fill = colour(shown.unwrap_or([201, 209, 217]));
            text(
                &mut out,
                columns(at),
                TOP + 10,
                &format!("text-anchor=\"end\" font-size=\"18\" fill=\"{fill}\""),
                head,
            );
        }
        let mut y = TOP + 14;
        for row in &self.rows {
            y += if row.class { 38 } else { 25 };
            if let Some(shown) = row.colour {
                let (y, fill) = (y - 16, colour(shown));
                let _ = writeln!(
                    out,
                    "<rect x=\"{TABLE}\" y=\"{y}\" width=\"18\" height=\"18\" fill=\"{fill}\"/>"
                );
            }
            let more = match row.class {
                true => "font-size=\"22\" font-weight=\"bold\" fill=\"#ffffff\"",
                false => "font-size=\"17\"",
            };
            // A letter of a region's name is 10.2 wide.
            let room = (RIGHT - TABLE - 28 - self.heads.len() * COLUMN) * 10 / 102;
            let name = match row.name.char_indices().nth(room) {
                Some((end, _)) if !row.class => format!("{}\u{2026}", &row.name[..end - 1]),
                _ => row.name.clone(),
            };
            text(&mut out, TABLE + 28, y, more, &name);
            for (at, count) in row.counts.iter().enumerate() {
                text(
                    &mut out,
                    columns(at),
                    y,
                    &format!("text-anchor=\"end\" {more}"),
                    &count.to_string(),
                );
            }
        }
        let mut y = TOP + ROWS * PITCH + 45;
        for words in std::iter::once(&self.legend()).chain(&self.notes) {
            let mut line = String::new();
            for word in words.split(' ') {
                if line.len() + word.len() > 106 {
                    text(&mut out, LEFT, y, "", &line);
                    line.clear();
                    y += 27;
                }
                line.push_str(word);
                line.push(' ');
            }
            text(&mut out, LEFT, y, "", &line);
            y += 37;
        }
        out.push_str("</svg>\n");
        out
    }
}
