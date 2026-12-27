//! Finds an album's folder in the music folder.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::Path;

use uuid::Uuid;

use crate::album::{Album, credit_line};
use crate::child::{ChildError, Tagger};
use crate::clues::{AudioFile, Clues, Likeness, compare_titles};
use crate::disk::{self, ListError};
use crate::names::{album_folder, artist_folder, key};
use crate::plan::{Shelf, is_cover};
use crate::report::Problem;

/// Extensions of the formats Starr sorts.
pub fn is_audio(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    !name.starts_with('.')
        && name.rsplit_once('.').is_some_and(|(_, extension)| {
            ["flac", "mp3", "m4a", "ogg", "oga", "opus"]
                .contains(&extension.to_ascii_lowercase().as_str())
        })
}

/// Audio Starr does not sort, but must not overlook beside an album.
fn is_other_audio(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    !name.starts_with('.')
        && name.rsplit_once('.').is_some_and(|(_, extension)| {
            [
                "aac", "aif", "aiff", "alac", "ape", "dff", "dsf", "mka", "mpc", "tta", "wav",
                "wma", "wv",
            ]
            .contains(&extension.to_ascii_lowercase().as_str())
        })
}

/// Where the album is, or where it will be.
pub fn find(music: &Path, tagger: &Tagger, album: &Album) -> Result<Shelf, Problem> {
    let artist = artist_folder(&credit_line(&album.artists), album.is_compilation());
    let artist = same_name(folders(music)?, &artist)
        .map(|found| real(&found.0, &found))
        .transpose()?
        .unwrap_or(artist);
    let inside = match folders(&music.join(&artist)) {
        Ok(inside) => inside,
        Err(err) if err.kind() == ErrorKind::NotFound => Vec::new(),
        Err(err) => return Err(err.into()),
    };
    let year = album.first_release.map(crate::album::ReleaseDate::year);
    let name = album_folder(&album.title, year, None);
    let look = |folder: &str| look(music, tagger, &format!("{artist}/{folder}"), album.id);

    // The place it would get, under whatever spelling; then folders another
    // program or an earlier title or year named.
    let mut other_album = false;
    if let Some(found) = same_name(inside.clone(), &name) {
        let shelf = look(&real(&format!("{artist}/{}", found.0), &found)?)?;
        if !shelf.shelf.files.is_empty() || !shelf.other_album {
            return Ok(shelf.shelf);
        }
        other_album = true;
    }
    for (folder, _) in inside
        .iter()
        .filter(|(folder, link)| !link && !folder.starts_with('.'))
        .filter(|(folder, _)| {
            let title = folder.split(" (").next().unwrap_or(folder);
            // Generous: the tags inside decide.
            let (one, other) = (key(title), key(&album.title));
            one.contains(&other)
                || other.contains(&one)
                || compare_titles(title, &album.title, &[]) != Likeness::Different
        })
    {
        let shelf = look(folder)?;
        if !shelf.shelf.files.is_empty() {
            return Ok(shelf.shelf);
        }
    }
    let name = if other_album {
        let apart = album.id.simple().to_string();
        album_folder(&album.title, year, apart.get(..8))
    } else {
        name
    };
    let folder = format!("{artist}/{name}");
    if other_album && same_name(inside, &name).is_some() {
        return Err(Problem::NameTaken { path: folder });
    }
    Ok(Shelf {
        folder,
        ..Shelf::default()
    })
}

/// Folders and links directly in `path`, sorted; `true` marks a link.
fn folders(path: &Path) -> io::Result<Vec<(String, bool)>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if let Ok(name) = entry.file_name().into_string()
            && !kind.is_file()
        {
            found.push((name, !kind.is_dir()));
        }
    }
    found.sort();
    Ok(found)
}

/// The folder a file system without case would take for `name`; the exact
/// name first.
fn same_name(folders: Vec<(String, bool)>, name: &str) -> Option<(String, bool)> {
    let wanted = key(name);
    let mut same: Vec<_> = folders
        .into_iter()
        .filter(|(folder, _)| key(folder) == wanted)
        .collect();
    let at = same.iter().position(|(folder, _)| folder == name);
    (!same.is_empty()).then(|| same.swap_remove(at.unwrap_or(0)))
}

/// Starr does not follow a link out of the music folder.
fn real(path: &str, (name, link): &(String, bool)) -> Result<String, Problem> {
    if *link {
        return Err(Problem::NameTaken {
            path: path.to_owned(),
        });
    }
    Ok(name.clone())
}

struct Look {
    shelf: Shelf,
    /// It holds audio, and all of it belongs to other albums.
    other_album: bool,
}

fn look(music: &Path, tagger: &Tagger, folder: &str, album: Uuid) -> Result<Look, Problem> {
    let path = music.join(folder);
    let listing = disk::list(&path).map_err(|err| match err {
        ListError::TooMuch => Problem::NameTaken {
            path: folder.to_owned(),
        },
        ListError::Io(err) => err.into(),
    })?;
    let mut shelf = Shelf {
        folder: folder.to_owned(),
        exists: true,
        ..Shelf::default()
    };
    let mut others = 0;
    for entry in listing.files.iter().filter(|file| is_audio(&file.path)) {
        let (file, _) = disk::open_below(&path, &entry.path)?;
        let facts = match tagger.read(file) {
            Ok(facts) => Some(facts),
            Err(ChildError::Failed(detail)) => return Err(Problem::Disk { detail }),
            Err(_) => None,
        };
        let file = facts.map(|facts| AudioFile {
            path: entry.path.clone(),
            facts,
        });
        match file.map(|file| (Clues::new(&file).release_group, file)) {
            Some((Some(group), file)) if group == album => shelf.files.push(file),
            Some((Some(_), _)) => others += 1,
            _ => shelf.unknown.push(entry.path.clone()),
        }
    }
    let files = listing.files.iter().map(|file| &file.path);
    shelf
        .unknown
        .extend(files.clone().filter(|path| is_other_audio(path)).cloned());
    shelf.covers = files
        .filter(|path| !path.contains('/') && is_cover(path))
        .cloned()
        .collect();
    shelf.names = listing
        .files
        .iter()
        .map(|file| &file.path)
        .chain(&listing.folders)
        .chain(&listing.odd)
        .filter(|path| !path.contains('/'))
        .cloned()
        .collect();
    Ok(Look {
        other_album: others > 0 && shelf.files.is_empty() && shelf.unknown.is_empty(),
        shelf,
    })
}
