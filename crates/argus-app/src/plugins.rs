//! Language plugins on this computer: adding, listing, reading and removing
//! them. What a plugin may be is `argus_plugin`'s to say; this module only
//! brings it bytes, and checks a file in full whenever it is read.
//!
//! They are kept in `plugins/language` below Argus's local data folder, each
//! under a name made from its id, so that nothing a plugin says becomes a
//! path. Nothing here goes to the network.
use argus_core::i18n::{Locale, Overlay};
use argus_plugin::{Catalog, Coverage, Manifest, PluginError, Report};
use sha2::{Digest, Sha256};
use std::fmt::Write as _;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

mod folder;

use folder::Folder;

/// The extension of a plugin file, here and where the user keeps theirs.
pub const EXTENSION: &str = "argusplugin";
/// The most plugins kept.
pub const MAX_PLUGINS: usize = 64;
/// One byte more than a plugin may have tells one that is too large.
const READ_LIMIT: u64 = argus_plugin::MAX_BYTES as u64 + 1;
/// How long a file only half written stays, in case it is being written.
const STALE: std::time::Duration = std::time::Duration::from_secs(10 * 60);

/// Why a plugin cannot be used, added or removed.
#[derive(Debug)]
pub enum PluginFailure {
    /// The file breaks the format.
    Invalid(PluginError),
    /// No plugin of that id is kept.
    Missing,
    /// There are [`MAX_PLUGINS`] already.
    Full,
    /// A link stands in the place of the folder or the file.
    Linked,
    Io(io::Error),
}

impl PluginFailure {
    /// For logs: what happened, without a name, a path or a text.
    pub fn code(&self) -> String {
        match self {
            Self::Invalid(PluginError::Field(field)) => format!("field {}", field.name()),
            Self::Invalid(error) => error.code().to_owned(),
            Self::Missing => "missing".into(),
            Self::Full => "full".into(),
            Self::Linked => "linked".into(),
            Self::Io(error) => format!("io, {}", argus_core::diagnostics::io(error)),
        }
    }
}

impl From<io::Error> for PluginFailure {
    fn from(error: io::Error) -> Self {
        if folder::is_link_error(&error) {
            Self::Linked
        } else {
            Self::Io(error)
        }
    }
}

impl From<PluginError> for PluginFailure {
    fn from(error: PluginError) -> Self {
        Self::Invalid(error)
    }
}

/// A plugin that has been read and checked, ready to be shown.
pub struct Plugin {
    pub manifest: Manifest,
    pub report: Report,
    /// The built-in language for what the plugin leaves out.
    pub fallback: Locale,
    pub overlay: Arc<Overlay>,
}

impl std::fmt::Debug for Plugin {
    /// Without its texts or its name: this may end up in a log.
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_struct("Plugin")
            .field("tag", &self.manifest.tag.as_str())
            .field("used", &self.report.used)
            .finish_non_exhaustive()
    }
}

impl Plugin {
    /// Checks the bytes of a plugin file.
    pub fn read(bytes: &[u8], host: &dyn Catalog) -> Result<Self, PluginFailure> {
        let (language, report) = argus_plugin::load_language(bytes, host)?;
        let fallback = Locale::ALL
            .into_iter()
            .find(|locale| locale.tag() == language.manifest.fallback)
            .ok_or(PluginError::Field(argus_plugin::Field::Fallback))?;
        let plural = language.plural;
        Ok(Self {
            overlay: Arc::new(Overlay::new(
                language.manifest.tag.as_str(),
                language.texts,
                move |count| plural.form(count),
            )),
            manifest: language.manifest,
            report,
            fallback,
        })
    }

    pub fn summary(&self) -> Summary {
        Summary {
            manifest: self.manifest.clone(),
            coverage: self.report.coverage,
            refused: self.report.refused.len(),
            stale: self.report.stale.len(),
        }
    }
}

/// What a list says of a plugin, without its texts.
#[derive(Debug, Clone)]
pub struct Summary {
    pub manifest: Manifest,
    pub coverage: Coverage,
    /// How many of its texts break a rule and are not used.
    pub refused: usize,
    /// How many are used though the English text has changed since.
    pub stale: usize,
}

/// A plugin file the user chose, checked and not yet kept. Adding it keeps
/// these bytes: the file is not opened again.
pub struct Candidate {
    pub plugin: Arc<Plugin>,
    bytes: Vec<u8>,
}

impl std::fmt::Debug for Candidate {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        self.plugin.fmt(f)
    }
}

impl Candidate {
    /// The file with the texts of this version of Argus, `catalog`
    /// (`argus_plugin::sync`).
    pub fn updated(
        &self,
        catalog: &str,
        host: &dyn Catalog,
        accept: bool,
    ) -> Result<String, PluginFailure> {
        Ok(argus_plugin::sync(&self.bytes, host, catalog, accept)?)
    }
}

/// Reads and checks a plugin file from wherever the user keeps it.
pub fn read_file(path: &Path, host: &dyn Catalog) -> Result<Candidate, PluginFailure> {
    let bytes = folder::read_chosen(path, READ_LIMIT)?;
    let plugin = Arc::new(Plugin::read(&bytes, host)?);
    Ok(Candidate { plugin, bytes })
}

/// An empty plugin for `tag`, to be filled in: its texts are those of this
/// version of Argus, `catalog`.
pub fn template(tag: &argus_plugin::LanguageTag, catalog: &str, host: &dyn Catalog) -> String {
    let id = format!("local.{}", tag.as_str().to_ascii_lowercase());
    argus_plugin::template(
        host,
        &argus_plugin::Header {
            id: &id,
            name: tag.as_str(),
            author: "Unnamed",
            catalog,
            tag: tag.as_str(),
            fallback: Locale::EnUs.tag(),
        },
    )
}

/// Writes a plugin file where the user chose, whole or not at all.
pub fn write_file(path: &Path, text: &str) -> Result<(), PluginFailure> {
    use std::io::Write;
    let (partial, mut file) = crate::staging::create(path)?;
    let written = file
        .write_all(text.as_bytes())
        .and_then(|()| file.sync_all());
    drop(file);
    let placed = written.and_then(|()| std::fs::rename(&partial, path));
    if placed.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    Ok(placed?)
}

/// A plugin file that is kept.
#[derive(Debug)]
pub struct Installed {
    /// Its name in the folder, to remove it by.
    pub file: String,
    pub plugin: Result<Summary, PluginFailure>,
}

impl Installed {
    /// Whether this is where the plugin with this id is kept.
    pub fn is(&self, id: &str) -> bool {
        self.file == kept_name(id)
    }
}

/// Where plugins are kept.
#[derive(Debug, Clone)]
pub struct PluginStore {
    /// The user's local data folder.
    base: PathBuf,
    /// Argus's folder in it.
    own: String,
}

impl PluginStore {
    /// For Argus's local data folder.
    pub fn new(local_data: &Path) -> Option<Self> {
        Some(Self {
            base: local_data.parent()?.to_owned(),
            own: local_data.file_name()?.to_str()?.to_owned(),
        })
    }

    fn folder(&self, create: bool) -> io::Result<Option<Folder>> {
        Folder::open(&self.base, &[&self.own, "plugins", "language"], create)
    }

    /// The plugins kept, by name, those that cannot be used last. A file
    /// whose id is not the one it is named after is not listed: it was not
    /// put there by Argus.
    pub fn list(&self, host: &dyn Catalog) -> Result<Vec<Installed>, PluginFailure> {
        let Some(folder) = self.folder(false)? else {
            return Ok(Vec::new());
        };
        let mut files: Vec<_> = folder
            .names()?
            .into_iter()
            .filter(|name| is_kept_name(name))
            .collect();
        files.sort_unstable();
        files.truncate(MAX_PLUGINS);
        let mut plugins: Vec<_> = files
            .into_iter()
            .filter_map(|file| {
                let plugin = load(&folder, &file, host);
                let foreign =
                    matches!(&plugin, Ok(plugin) if kept_name(&plugin.manifest.id) != file);
                (!foreign).then(|| Installed {
                    file,
                    plugin: plugin.map(|plugin| plugin.summary()),
                })
            })
            .collect();
        plugins.sort_by_cached_key(|installed| {
            installed
                .plugin
                .as_ref()
                .map_or((true, String::new()), |plugin| {
                    (false, plugin.manifest.name.to_lowercase())
                })
        });
        Ok(plugins)
    }

    /// Reads and checks the plugin with this id.
    pub fn load(&self, id: &str, host: &dyn Catalog) -> Result<Plugin, PluginFailure> {
        // An id from the settings file, which anyone may have written.
        if !argus_plugin::is_id(id) {
            return Err(PluginFailure::Missing);
        }
        let folder = self.folder(false)?.ok_or(PluginFailure::Missing)?;
        let plugin = load(&folder, &kept_name(id), host)?;
        if plugin.manifest.id != id {
            return Err(PluginFailure::Missing);
        }
        Ok(plugin)
    }

    /// The plugin with this id as a file for whoever translates it, with the
    /// texts of this version of Argus, `catalog` (`argus_plugin::sync`).
    pub fn updated(
        &self,
        id: &str,
        catalog: &str,
        host: &dyn Catalog,
    ) -> Result<String, PluginFailure> {
        if !argus_plugin::is_id(id) {
            return Err(PluginFailure::Missing);
        }
        let folder = self.folder(false)?.ok_or(PluginFailure::Missing)?;
        let bytes = folder
            .read(&kept_name(id), READ_LIMIT)?
            .ok_or(PluginFailure::Missing)?;
        Ok(argus_plugin::sync(&bytes, host, catalog, false)?)
    }

    /// Keeps a plugin, in place of an earlier version of it.
    pub fn add(&self, candidate: &Candidate) -> Result<(), PluginFailure> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = kept_name(&candidate.plugin.manifest.id);
        let folder = self.folder(true)?.ok_or(PluginFailure::Missing)?;
        let names = folder.names()?;
        self.sweep(&folder, &names);
        let others = names
            .iter()
            .filter(|other| is_kept_name(other) && **other != name);
        if others.count() >= MAX_PLUGINS {
            return Err(PluginFailure::Full);
        }
        let partial = format!(
            "{name}.{}-{}.tmp",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        folder.write(&name, &partial, &candidate.bytes)?;
        Ok(())
    }

    /// Removes a plugin by the name [`PluginStore::list`] gave.
    pub fn remove(&self, file: &str) -> Result<(), PluginFailure> {
        if !is_kept_name(file) {
            return Err(PluginFailure::Missing);
        }
        if let Some(folder) = self.folder(false)? {
            folder.remove(file)?;
        }
        Ok(())
    }

    /// Removes what a write cut short left.
    fn sweep(&self, folder: &Folder, names: &[String]) {
        let path = self.base.join(&self.own).join("plugins").join("language");
        for name in names {
            let Some((kept, _)) = name
                .strip_suffix(".tmp")
                .and_then(|name| name.rsplit_once('.'))
            else {
                continue;
            };
            let old = || {
                std::fs::symlink_metadata(path.join(name))
                    .and_then(|meta| meta.modified())
                    .ok()
                    .and_then(|modified| modified.elapsed().ok())
                    .is_some_and(|age| age > STALE)
            };
            if is_kept_name(kept) && old() {
                let _ = folder.remove(name);
            }
        }
    }
}

fn load(folder: &Folder, file: &str, host: &dyn Catalog) -> Result<Plugin, PluginFailure> {
    let bytes = folder
        .read(file, READ_LIMIT)?
        .ok_or(PluginFailure::Missing)?;
    Plugin::read(&bytes, host)
}

/// The name a plugin is kept under: the start of its id's SHA-256.
fn kept_name(id: &str) -> String {
    let digest = Sha256::digest(id.as_bytes());
    let mut name = String::with_capacity(32 + 1 + EXTENSION.len());
    for byte in &digest[..16] {
        let _ = write!(name, "{byte:02x}");
    }
    name.push('.');
    name.push_str(EXTENSION);
    name
}

fn is_kept_name(name: &str) -> bool {
    name.split_once('.').is_some_and(|(hash, extension)| {
        extension == EXTENSION
            && hash.len() == 32
            && hash
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

#[cfg(test)]
mod tests;
