use serde::{Deserialize, Serialize};

use crate::core::calibration::CalibrationParams;

/// Estimated words per page for non-PDF formats (EPUB, TXT).
pub const WORDS_PER_PAGE: usize = 275;

/// Default minimum and maximum reading speed in words per minute.
pub const MIN_WPM: u32 = 100;
pub const MAX_WPM: u32 = 1000;

/// Schema version for persisted book metadata (v2 adds em/en-dash word splitting).
pub const BOOK_SCHEMA_VERSION: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Font {
    Serif,
    Sans,
    Mono,
}

impl Font {
    pub fn as_str(self) -> &'static str {
        match self {
            Font::Serif => "serif",
            Font::Sans => "sans",
            Font::Mono => "mono",
        }
    }

    pub fn from_str_lossy(value: &str) -> Self {
        match value {
            "sans" => Font::Sans,
            "mono" => Font::Mono,
            _ => Font::Serif,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[serde(rename = "")]
    Auto,
    Light,
    Dark,
}

impl Theme {
    pub fn as_str(self) -> &'static str {
        match self {
            Theme::Auto => "",
            Theme::Light => "light",
            Theme::Dark => "dark",
        }
    }

    pub fn from_str_lossy(value: &str) -> Self {
        match value {
            "light" => Theme::Light,
            "dark" => Theme::Dark,
            _ => Theme::Auto,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub wpm: u32,
    pub size: u32,
    pub font: Font,
    pub theme: Theme,
    pub orp: bool,
    pub punct: bool,
    pub ramp: bool,
    pub pace: f64,
    pub imm: bool,
    /// Show subtle non-intrusive whisper chip when a dormant character returns.
    pub whisper: bool,
    /// Personal ACT-R memory calibration parameters.
    pub calibration: CalibrationParams,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            wpm: 350,
            size: 46,
            font: Font::Serif,
            theme: Theme::Auto,
            orp: true,
            punct: true,
            ramp: true,
            pace: 1.0,
            imm: true,
            whisper: true,
            calibration: CalibrationParams::default(),
        }
    }
}

impl Prefs {
    pub fn clamp_wpm(wpm: i64) -> u32 {
        wpm.clamp(MIN_WPM as i64, MAX_WPM as i64) as u32
    }
}

/// Raw imported chunk produced by a file importer (PDF page, EPUB section, or TXT body).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Part {
    pub label: String,
    #[serde(default)]
    pub pg: Option<usize>,
    pub text: String,
}

/// Collection of imported parts plus optional total PDF page count.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportedDocument {
    pub parts: Vec<Part>,
    #[serde(default)]
    pub pdf_pages: usize,
}

/// A chapter or PDF page boundary mapped to a word index.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Section {
    pub i: usize,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pg: Option<usize>,
}

/// Persisted book metadata stored in IndexedDB (`meta` object store).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BookMeta {
    pub id: String,
    pub name: String,
    pub n: usize,
    #[serde(rename = "pdfPages", default)]
    pub pdf_pages: usize,
    pub secs: Vec<Section>,
    #[serde(default)]
    pub paras: Vec<usize>,
    #[serde(default)]
    pub heads: Vec<usize>,
    #[serde(default)]
    pub v: u32,
    pub added: f64,
}

impl BookMeta {
    /// Returns the display title with known book file extensions stripped.
    pub fn display_title(&self) -> &str {
        strip_book_extension(&self.name)
    }
}

/// Fully parsed in-memory book ready for RSVP playback.
#[derive(Debug, Clone, Default)]
pub struct Book {
    pub id: String,
    pub name: String,
    pub words: Vec<String>,
    pub sentences: Vec<usize>,
    pub sections: Vec<Section>,
    pub paragraphs: Vec<usize>,
    pub headings: Vec<usize>,
    pub pdf_pages: usize,
    pub added: f64,
}

impl Book {
    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    pub fn display_title(&self) -> &str {
        strip_book_extension(&self.name)
    }

    pub fn storage_key(&self) -> String {
        format!("rsvp:{}", self.id)
    }

    pub fn timestamp_key(&self) -> String {
        format!("rsvpt:{}", self.id)
    }

    pub fn to_meta(&self) -> BookMeta {
        BookMeta {
            id: self.id.clone(),
            name: self.name.clone(),
            n: self.words.len(),
            pdf_pages: self.pdf_pages,
            secs: self.sections.clone(),
            paras: self.paragraphs.clone(),
            heads: self.headings.clone(),
            v: BOOK_SCHEMA_VERSION,
            added: self.added,
        }
    }

    pub fn serialized_text(&self) -> String {
        self.words.join(" ")
    }
}

/// Word split around its Optimal Recognition Point (pivot character).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WordSlice<'a> {
    pub left: &'a str,
    pub pivot: &'a str,
    pub right: &'a str,
}

/// Strips trailing `.pdf`, `.epub`, or `.txt` (case-insensitive).
pub fn strip_book_extension(name: &str) -> &str {
    for ext in [".pdf", ".epub", ".txt"] {
        if name.len() >= ext.len() && name[name.len() - ext.len()..].eq_ignore_ascii_case(ext) {
            return &name[..name.len() - ext.len()];
        }
    }
    name
}
