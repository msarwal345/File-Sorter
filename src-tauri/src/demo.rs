//! Safe demo: a throwaway folder of small sample files covering every category.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const SAMPLES: &[&str] = &[
    "Quarterly report.pdf", "notes.txt", "Resume.DOCX", "README.md", "budget.xlsx", "contacts.csv",
    "pitch.pptx", "holiday.JPG", "screenshot.png", "logo.svg", "IMG_2041.heic", "clip.mp4",
    "screen-recording.mov", "podcast.mp3", "voice memo.m4a", "photos.zip", "backup.tar.gz",
    "script.py", "index.html", "config.yaml", "setup.exe", "installer.dmg", "ubuntu.iso",
    "Inter.ttf", "bracket.stl", "novel.epub", "comic.mobi", "mystery-file.xyz", "no_extension",
    "nested/another photo.jpeg", "nested/deeper/song.flac", "nested/report.pdf",
];

pub fn create(dir: &Path) -> io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    for name in SAMPLES {
        let p = dir.join(name);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&p, format!("File Sorter demo file: {name}\n"))?;
    }
    // A pre-existing file to demonstrate conflict handling.
    fs::create_dir_all(dir.join("Documents"))?;
    fs::write(dir.join("Documents/notes.txt"), "Already here before sorting\n")?;
    fs::canonicalize(dir)
}
