//! Members' uploads of past plays in `<data_dir>/imports/`, from the upload
//! until the import is through: one file each, under a random name made
//! here, readable for Starr's user only. The web process writes and checks
//! them, the worker reads them.
//!
//! Which file belongs to whom is in the database. Blocking file IO: call
//! from `spawn_blocking`; creating and deleting one file is quick.

use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind};
use std::path::PathBuf;
use std::time::Duration;

/// The directory of uploads.
#[derive(Debug, Clone)]
pub struct PlayUploads {
    dir: PathBuf,
}

/// A new upload. Its file is deleted when this is dropped, unless
/// [`Upload::keep`] was called: an upload broken off leaves nothing behind.
#[derive(Debug)]
pub struct Upload {
    uploads: PlayUploads,
    name: String,
    keep: bool,
}

impl PlayUploads {
    #[must_use]
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// Create an empty file, open for writing.
    pub fn create(&self) -> io::Result<(Upload, File)> {
        let mut dir = fs::DirBuilder::new();
        dir.recursive(true);
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            std::os::unix::fs::DirBuilderExt::mode(&mut dir, 0o700);
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        }
        dir.create(&self.dir)?;
        let name = uuid::Uuid::new_v4().simple().to_string();
        let file = options.open(self.path(&name)?)?;
        let upload = Upload {
            uploads: self.clone(),
            name,
            keep: false,
        };
        Ok((upload, file))
    }

    pub fn open(&self, name: &str) -> io::Result<File> {
        File::open(self.path(name)?)
    }

    /// Delete an upload; trouble is logged, and housekeeping tries again.
    pub fn delete(&self, name: &str) {
        match self.path(name).and_then(fs::remove_file) {
            Err(err) if err.kind() != ErrorKind::NotFound => {
                tracing::warn!(name, error = %err, "cannot delete an upload of past plays");
            }
            _ => {}
        }
    }

    /// The size of all uploads together, those still arriving included.
    pub fn total_bytes(&self) -> io::Result<u64> {
        let mut total = 0;
        for entry in fs::read_dir(&self.dir)? {
            match entry?.metadata() {
                // Deleted meanwhile.
                Err(err) if err.kind() == ErrorKind::NotFound => {}
                other => total += other?.len(),
            }
        }
        Ok(total)
    }

    /// The files nothing was written to for `idle`.
    pub fn idle(&self, idle: Duration) -> io::Result<Vec<String>> {
        let entries = match fs::read_dir(&self.dir) {
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            other => other?,
        };
        let mut names = Vec::new();
        for entry in entries {
            let entry = entry?;
            let modified = match entry.metadata().and_then(|meta| meta.modified()) {
                // Deleted meanwhile.
                Err(err) if err.kind() == ErrorKind::NotFound => continue,
                other => other?,
            };
            if modified.elapsed().is_ok_and(|age| age >= idle)
                && let Ok(name) = entry.file_name().into_string()
            {
                names.push(name);
            }
        }
        Ok(names)
    }

    /// Names are made here and stored in the database; nothing else names a
    /// path.
    fn path(&self, name: &str) -> io::Result<PathBuf> {
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "not the name of an upload",
            ));
        }
        Ok(self.dir.join(name))
    }
}

impl Upload {
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Open the file for reading.
    pub fn open(&self) -> io::Result<File> {
        self.uploads.open(&self.name)
    }

    /// Leave the file in place: the database knows it now.
    pub fn keep(mut self) {
        self.keep = true;
    }
}

impl Drop for Upload {
    fn drop(&mut self) {
        if !self.keep {
            self.uploads.delete(&self.name);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};

    use super::*;
    use crate::services_tests::TempDir;

    #[test]
    fn an_upload_is_private_and_goes_unless_kept() {
        let dir = TempDir::new("play-uploads");
        let uploads = PlayUploads::new(dir.0.join("imports"));
        assert_eq!(uploads.idle(Duration::ZERO).unwrap().len(), 0);
        let (dropped, _file) = uploads.create().unwrap();
        let (kept, mut file) = uploads.create().unwrap();
        file.write_all(b"plays").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |path: PathBuf| fs::metadata(path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(uploads.dir.clone()), 0o700);
            assert_eq!(mode(uploads.path(kept.name()).unwrap()), 0o600);
        }
        let name = kept.name().to_owned();
        drop(dropped);
        kept.keep();
        assert_eq!(uploads.idle(Duration::ZERO).unwrap(), [name.as_str()]);
        assert_eq!(uploads.idle(Duration::from_mins(1)).unwrap().len(), 0);
        let mut content = String::new();
        uploads
            .open(&name)
            .unwrap()
            .read_to_string(&mut content)
            .unwrap();
        assert_eq!(content, "plays");
        uploads.delete(&name);
        uploads.delete(&name);
        assert_eq!(uploads.idle(Duration::ZERO).unwrap().len(), 0);
    }

    #[test]
    fn no_name_leads_out_of_the_directory() {
        let dir = TempDir::new("play-uploads-names");
        fs::write(dir.0.join("starr.db"), "precious").unwrap();
        let uploads = PlayUploads::new(dir.0.join("imports"));
        for name in ["", "..", "../starr.db", "/etc/hosts", "a/b"] {
            assert!(uploads.open(name).is_err(), "{name}");
            uploads.delete(name);
        }
        assert!(dir.0.join("starr.db").exists());
    }
}
