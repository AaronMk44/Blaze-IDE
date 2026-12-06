//! A Word or PowerPoint file as a readable outline: its text, tables and pictures in order,
//! without the page layout.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Outline {
    Document(Vec<Block>),
    Slides(Vec<Slide>),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Slide {
    pub title: Vec<Run>,
    pub body: Vec<Block>,
    pub notes: Vec<Block>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Block {
    Heading {
        level: u8,
        runs: Vec<Run>,
    },
    Paragraph {
        runs: Vec<Run>,
        list_level: Option<u8>,
    },
    Table {
        rows: Vec<Vec<String>>,
    },
    /// `entry` is the picture's path inside the zip; `size_pt` its shown size, if known.
    Picture {
        entry: String,
        size_pt: Option<[f32; 2]>,
    },
    /// Something only Office can draw: "[chart]", "[diagram]".
    Placeholder(String),
}

/// A piece of text with one style.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
}

impl Outline {
    /// Words in all the text, titles and notes included.
    pub fn word_count(&self) -> usize {
        match self {
            Outline::Document(blocks) => words_in(blocks),
            Outline::Slides(slides) => slides
                .iter()
                .map(|s| words_in_runs(&s.title) + words_in(&s.body) + words_in(&s.notes))
                .sum(),
        }
    }
}

fn words_in(blocks: &[Block]) -> usize {
    blocks
        .iter()
        .map(|b| match b {
            Block::Heading { runs, .. } | Block::Paragraph { runs, .. } => words_in_runs(runs),
            Block::Table { rows } => rows
                .iter()
                .flatten()
                .map(|cell| cell.split_whitespace().count())
                .sum(),
            Block::Picture { .. } | Block::Placeholder(_) => 0,
        })
        .sum()
}

/// Runs are joined first: one word can be split across runs ("bo" + "ld").
fn words_in_runs(runs: &[Run]) -> usize {
    let text: String = runs.iter().map(|r| r.text.as_str()).collect();
    text.split_whitespace().count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str) -> Run {
        Run {
            text: text.into(),
            bold: false,
            italic: false,
        }
    }

    #[test]
    fn word_count_counts_words_in_every_block() {
        let doc = Outline::Document(vec![
            Block::Heading {
                level: 1,
                runs: vec![run("Hello world")],
            },
            Block::Paragraph {
                runs: vec![run("a b "), run("c")],
                list_level: None,
            },
            Block::Table {
                rows: vec![vec!["x y".into()]],
            },
        ]);
        assert_eq!(doc.word_count(), 7);
    }
}
