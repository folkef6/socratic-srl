//! The notes folder: markdown files for subjects, areas, concepts and sessions
//! (design.md §5).
//!
//! The app owns file names and folders. They are derived from names ("useEffect
//! lifecycle" → `useeffect-lifecycle.md`), with a number added when a name is taken.
//! Paths are passed around relative to the folder's root, with '/' as separator, as
//! they are stored in the database.

use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Component, Path, PathBuf};

use crate::error::{Error, Result};
use crate::time::now_ms;

/// Where deleted notes go, inside the notes folder. Its dot keeps it out of the way of
/// editors such as Obsidian, and out of reach of slugs, which never contain dots.
pub const TRASH_DIR: &str = ".trash";

/// The longest slug, in characters. Keeps file names readable and well below limits.
const MAX_SLUG_CHARS: usize = 60;

pub struct NotesDir {
    root: PathBuf,
}

impl NotesDir {
    /// Opens the notes folder at `root`, creating it if needed.
    pub fn open(root: impl Into<PathBuf>) -> Result<NotesDir> {
        let root = root.into();
        fs::create_dir_all(&root).map_err(|e| Error::io(&root, e))?;
        Ok(NotesDir { root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The absolute path of a note, refusing anything that would point outside the
    /// notes folder (absolute paths, `..`).
    pub fn resolve(&self, rel: &str) -> Result<PathBuf> {
        let path = Path::new(rel);
        let inside = !rel.is_empty()
            && path
                .components()
                .all(|component| matches!(component, Component::Normal(_)));
        if !inside {
            return Err(Error::Invalid(format!(
                "not a path inside the notes folder: {rel}"
            )));
        }
        Ok(self.root.join(path))
    }

    pub fn read(&self, rel: &str) -> Result<String> {
        let path = self.resolve(rel)?;
        fs::read_to_string(&path).map_err(|e| match e.kind() {
            ErrorKind::NotFound => Error::NoteNotFound(rel.to_owned()),
            _ => Error::io(&path, e),
        })
    }

    /// Replaces the text of an existing note. Notes are only created by the app, along
    /// with their database rows, so writing to a path that doesn't exist is refused.
    ///
    /// The text goes to a temporary file first, which then replaces the note, so a
    /// crash midway never leaves half a note.
    pub fn write(&self, rel: &str, content: &str) -> Result<()> {
        let path = self.resolve(rel)?;
        if !path.is_file() {
            return Err(Error::NoteNotFound(rel.to_owned()));
        }
        let file_name = path
            .file_name()
            .expect("a resolved path ends in a name")
            .to_string_lossy();
        let temporary = path.with_file_name(format!(".{file_name}.tmp"));
        fs::write(&temporary, content).map_err(|e| Error::io(&temporary, e))?;
        fs::rename(&temporary, &path).map_err(|e| Error::io(&path, e))
    }

    /// Creates a new file at `rel` with `content`, refusing to replace an existing one.
    pub(crate) fn create_file(&self, rel: &str, content: &str) -> Result<()> {
        let path = self.resolve(rel)?;
        write_new(&path, content).map_err(|e| Error::io(&path, e))
    }

    /// Creates a folder in `parent` named after `name`, and returns its path.
    /// `reserved` lists slugs the folder must not take.
    pub(crate) fn create_dir_unique(
        &self,
        parent: &str,
        name: &str,
        reserved: &[&str],
    ) -> Result<String> {
        for slug in free_slugs(name, reserved) {
            let rel = join(parent, &slug);
            let path = self.resolve(&rel)?;
            match fs::create_dir(&path) {
                Ok(()) => return Ok(rel),
                Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(Error::io(&path, e)),
            }
        }
        unreachable!("free_slugs never ends")
    }

    /// Creates a markdown file in `dir` named after `name`, and returns its path.
    /// `reserved` lists slugs the file must not take.
    pub(crate) fn create_file_unique(
        &self,
        dir: &str,
        name: &str,
        reserved: &[&str],
        content: &str,
    ) -> Result<String> {
        for slug in free_slugs(name, reserved) {
            let rel = join(dir, &format!("{slug}.md"));
            let path = self.resolve(&rel)?;
            match write_new(&path, content) {
                Ok(()) => return Ok(rel),
                Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(Error::io(&path, e)),
            }
        }
        unreachable!("free_slugs never ends")
    }

    /// Moves the markdown file at `from` into `to_dir`, named after `name`, and returns
    /// its new path. A file that already has a fitting name in `to_dir` stays put.
    pub(crate) fn relocate_file(
        &self,
        from: &str,
        to_dir: &str,
        name: &str,
        reserved: &[&str],
    ) -> Result<String> {
        self.relocate(from, to_dir, name, reserved, ".md")
    }

    /// Moves the folder at `from` into `to_parent`, named after `name`, and returns its
    /// new path. A folder that already has a fitting name in `to_parent` stays put.
    pub(crate) fn relocate_dir(
        &self,
        from: &str,
        to_parent: &str,
        name: &str,
        reserved: &[&str],
    ) -> Result<String> {
        self.relocate(from, to_parent, name, reserved, "")
    }

    fn relocate(
        &self,
        from: &str,
        to_dir: &str,
        name: &str,
        reserved: &[&str],
        extension: &str,
    ) -> Result<String> {
        let source = self.resolve(from)?;
        for slug in free_slugs(name, reserved) {
            let rel = join(to_dir, &format!("{slug}{extension}"));
            if rel == from {
                return Ok(rel);
            }
            let target = self.resolve(&rel)?;
            // `rename` would silently replace an existing file, so look first. The
            // app is the only writer here, so nothing appears in between.
            if target.exists() {
                continue;
            }
            fs::rename(&source, &target).map_err(|e| Error::io(&source, e))?;
            return Ok(rel);
        }
        unreachable!("free_slugs never ends")
    }

    /// Moves a note or folder into the trash and returns its path there, or `None` if
    /// it was already gone (deleted by hand, for example).
    pub(crate) fn trash(&self, rel: &str) -> Result<Option<String>> {
        let source = self.resolve(rel)?;
        if !source.exists() {
            return Ok(None);
        }
        let trash = self.root.join(TRASH_DIR);
        fs::create_dir_all(&trash).map_err(|e| Error::io(&trash, e))?;

        let base = rel
            .rsplit('/')
            .next()
            .expect("split yields at least one part");
        let stamp = now_ms();
        for n in 1.. {
            let name = match n {
                1 => format!("{stamp}-{base}"),
                _ => format!("{stamp}-{n}-{base}"),
            };
            let target = trash.join(&name);
            if target.exists() {
                continue;
            }
            fs::rename(&source, &target).map_err(|e| Error::io(&source, e))?;
            return Ok(Some(format!("{TRASH_DIR}/{name}")));
        }
        unreachable!("the loop only ends by returning")
    }

    /// Moves `from` back to `to`. For undoing a change when the database refuses it.
    pub(crate) fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        fs::rename(self.root.join(from), self.root.join(to))
    }

    /// Removes a file the app just created. For undoing a change when the database
    /// refuses it.
    pub(crate) fn remove_file(&self, rel: &str) -> io::Result<()> {
        fs::remove_file(self.root.join(rel))
    }

    /// Removes a folder the app just created, with the files it put there. For undoing
    /// a change when the database refuses it.
    pub(crate) fn remove_new_dir(&self, rel: &str) -> io::Result<()> {
        fs::remove_dir_all(self.root.join(rel))
    }

    /// Creates the folder at `rel`, and any above it, if missing.
    pub(crate) fn ensure_dir(&self, rel: &str) -> Result<()> {
        let path = self.resolve(rel)?;
        fs::create_dir_all(&path).map_err(|e| Error::io(&path, e))
    }

    /// The note path of an absolute path inside the folder, or `None` if it is outside.
    /// Both are resolved through symlinks first, as the sidecar reports real paths.
    pub fn relative(&self, absolute: &Path) -> Option<String> {
        let root = self.root.canonicalize().ok()?;
        let path = absolute.canonicalize().ok()?;
        let rel = path.strip_prefix(&root).ok()?;
        let parts: Option<Vec<&str>> = rel.components().map(|c| c.as_os_str().to_str()).collect();
        Some(parts?.join("/")).filter(|rel| !rel.is_empty())
    }
}

/// A file name for a name: lowercase letters and digits, words joined by '-'.
/// "useEffect lifecycle" → `useeffect-lifecycle`. `+` and `#` become words, so that
/// "C", "C++" and "C#" stay apart.
pub fn slugify(name: &str) -> String {
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    for ch in name.chars() {
        if ch.is_alphanumeric() {
            word.extend(ch.to_lowercase());
            continue;
        }
        if !word.is_empty() {
            words.push(std::mem::take(&mut word));
        }
        match ch {
            '+' => words.push("plus".to_owned()),
            '#' => words.push("sharp".to_owned()),
            _ => {}
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    let slug: String = words.join("-").chars().take(MAX_SLUG_CHARS).collect();
    let slug = slug.trim_end_matches('-');
    if slug.is_empty() {
        "untitled".to_owned()
    } else {
        slug.to_owned()
    }
}

/// The folder part of a note path: `frontend/react/hooks.md` → `frontend/react`.
pub(crate) fn parent(rel: &str) -> &str {
    rel.rsplit_once('/').map_or("", |(dir, _)| dir)
}

pub(crate) fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_owned()
    } else {
        format!("{dir}/{name}")
    }
}

/// The slug for `name`, then `name-2`, `name-3` and so on, skipping reserved ones.
fn free_slugs<'a>(name: &str, reserved: &'a [&'a str]) -> impl Iterator<Item = String> + 'a {
    let base = slugify(name);
    (1..)
        .map(move |n| match n {
            1 => base.clone(),
            _ => format!("{base}-{n}"),
        })
        .filter(move |slug| !reserved.contains(&slug.as_str()))
}

fn write_new(path: &Path, content: &str) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(content.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notes() -> (tempfile::TempDir, NotesDir) {
        let dir = tempfile::tempdir().unwrap();
        let notes = NotesDir::open(dir.path().join("notes")).unwrap();
        (dir, notes)
    }

    #[test]
    fn slugs_are_lowercase_words_joined_by_dashes() {
        assert_eq!(slugify("useEffect lifecycle"), "useeffect-lifecycle");
        assert_eq!(slugify("  CSS: the box model!  "), "css-the-box-model");
        assert_eq!(slugify("C"), "c");
        assert_eq!(slugify("C++"), "c-plus-plus");
        assert_eq!(slugify("C#"), "c-sharp");
        assert_eq!(slugify("Över ån"), "över-ån");
        assert_eq!(slugify("?!"), "untitled");
        assert_eq!(slugify(&"long ".repeat(30)).chars().count(), 59);
        assert!(!slugify(&"long ".repeat(30)).ends_with('-'));
    }

    #[test]
    fn refuses_paths_outside_the_folder() {
        let (_dir, notes) = notes();
        assert!(notes.resolve("frontend/subject.md").is_ok());
        for bad in [
            "",
            "../outside.md",
            "frontend/../../x.md",
            "/etc/passwd",
            "./x.md",
        ] {
            assert!(
                matches!(notes.resolve(bad), Err(Error::Invalid(_))),
                "{bad}"
            );
        }
    }

    #[test]
    fn unique_files_get_a_number_and_skip_reserved_names() {
        let (_dir, notes) = notes();
        assert_eq!(
            notes.create_file_unique("", "Hooks", &[], "a").unwrap(),
            "hooks.md"
        );
        assert_eq!(
            notes.create_file_unique("", "hooks", &[], "b").unwrap(),
            "hooks-2.md"
        );
        assert_eq!(
            notes.create_file_unique("", "Area", &["area"], "").unwrap(),
            "area-2.md"
        );
        assert_eq!(notes.read("hooks.md").unwrap(), "a");
        assert_eq!(notes.read("hooks-2.md").unwrap(), "b");
    }

    #[test]
    fn writes_only_existing_notes() {
        let (_dir, notes) = notes();
        notes.create_file("note.md", "old").unwrap();
        notes.write("note.md", "new").unwrap();
        assert_eq!(notes.read("note.md").unwrap(), "new");
        assert!(matches!(
            notes.write("other.md", "x"),
            Err(Error::NoteNotFound(_))
        ));
        assert!(matches!(
            notes.read("other.md"),
            Err(Error::NoteNotFound(_))
        ));
    }

    #[test]
    fn relocating_keeps_a_fitting_name_and_never_overwrites() {
        let (_dir, notes) = notes();
        let a = notes.create_file_unique("", "Closures", &[], "a").unwrap();
        let b = notes.create_file_unique("", "Scope", &[], "b").unwrap();

        // Same slug: nothing moves.
        assert_eq!(
            notes.relocate_file(&a, "", "closures", &[]).unwrap(),
            "closures.md"
        );

        // Renaming onto a taken name gets a number instead of replacing the other file.
        let moved = notes.relocate_file(&b, "", "Closures", &[]).unwrap();
        assert_eq!(moved, "closures-2.md");
        assert_eq!(notes.read("closures.md").unwrap(), "a");
        assert_eq!(notes.read("closures-2.md").unwrap(), "b");
    }

    #[test]
    fn trash_keeps_deleted_notes() {
        let (_dir, notes) = notes();
        notes.create_file("gone.md", "keep me").unwrap();
        let trashed = notes.trash("gone.md").unwrap().unwrap();
        assert!(trashed.starts_with(".trash/") && trashed.ends_with("-gone.md"));
        assert_eq!(notes.read(&trashed).unwrap(), "keep me");
        assert!(matches!(notes.read("gone.md"), Err(Error::NoteNotFound(_))));

        // Something already removed by hand is not an error.
        assert_eq!(notes.trash("gone.md").unwrap(), None);
    }
}
