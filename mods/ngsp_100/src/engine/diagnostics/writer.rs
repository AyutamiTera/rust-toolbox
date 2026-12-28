//! Files that are written one after the other. The oldest one is written over when all are full.
use anyhow::Result;
use std::{fs, io::Write, path::PathBuf};

pub(super) struct Writer {
    folder: PathBuf,
    name: &'static str,
    files: u32,
    most: u64,
    at: u32,
    size: u64,
}

impl Writer {
    /// Goes on in the file that was written last.
    pub(super) fn open(folder: PathBuf, name: &'static str, files: u32, most: u64) -> Result<Self> {
        fs::create_dir_all(&folder)?;
        let mut writer = Self { folder, name, files, most, at: 1, size: 0 };
        let last = (1..=files)
            .filter_map(|at| {
                let file = fs::metadata(writer.path(at)).ok()?;
                Some((file.modified().ok()?, at, file.len()))
            })
            .max();
        if let Some((_, at, size)) = last {
            (writer.at, writer.size) = (at, size);
        }
        Ok(writer)
    }

    fn path(&self, at: u32) -> PathBuf {
        self.folder.join(format!("{}-{at}.jsonl", self.name))
    }

    pub(super) fn write(&mut self, text: &str) -> Result<()> {
        if text.is_empty() {
            return Ok(());
        }
        let mut options = fs::OpenOptions::new();
        options.create(true);
        if self.size + text.len() as u64 > self.most && self.size > 0 {
            self.at = self.at % self.files + 1;
            self.size = 0;
            options.write(true).truncate(true);
        } else {
            options.append(true);
        }
        options.open(self.path(self.at))?.write_all(text.as_bytes())?;
        self.size += text.len() as u64;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_files_are_written_over_in_turn_and_the_last_one_goes_on() {
        let folder = tempfile::tempdir().unwrap();
        let open = || Writer::open(folder.path().join("logs"), "x", 2, 10).unwrap();
        let read = |at: u32| fs::read_to_string(folder.path().join(format!("logs/x-{at}.jsonl"))).unwrap();
        let mut writer = open();
        writer.write("12345678\n").unwrap();
        writer.write("second\n").unwrap();
        assert_eq!((read(1).as_str(), read(2).as_str()), ("12345678\n", "second\n"));
        writer.write("third\n").unwrap();
        assert_eq!(read(1), "third\n");
        // Opened again, it finds the end of the newest file.
        std::thread::sleep(std::time::Duration::from_millis(30));
        writer.write("4\n").unwrap();
        open().write("5\n").unwrap();
        assert_eq!((read(1).as_str(), read(2).as_str()), ("third\n4\n5\n", "second\n"));
    }
}
