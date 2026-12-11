//! What Clear keeps in a folder it empties (S-19.38, S-19.26, S-19.34):
//! worked out before anything is deleted, then asked of every entry on the
//! way and again where each is opened for deleting (`remove/erase.rs`).
//!
//! - **In use** (reported `<path> is in use`): the files of a model that is
//!   downloading, loading or loaded; the whole repo folder of such a model
//!   from Hugging Face and of a download job under way (its versions share a
//!   projector, and unfinished files cannot be told apart); the whole
//!   `.runvil-links` folder of such a model given by a pinned link (S-18.37);
//!   an Ollama tag's
//!   link folder while its model starts or runs (S-19.12); a processor-only
//!   copy (S-13.38) while the process its owner file names runs, as S-1.16
//!   judges it, or, without an owner file, while any model starts.
//! - **Kept quietly**: the places Remove from disk never deletes from
//!   (`remove/kept.rs`: the Hugging Face caches, LM Studio's, Ollama's and
//!   Hermes' folders, scan folders), remembered download folders
//!   (`download-folders.toml`, S-18.24), the files a `[[local_model]]` entry
//!   names by its path (decision 224), the program's other folders (S-2.16),
//!   the settings file and its companions (S-2.1), and everything directly in
//!   the state folder `<home>/.runvil` (S-19.34: the settings, `secret.key`,
//!   the remembered lists are never cleared).
//! - **Folder kept, contents cleared**: `runtime/llama-slots` while a model
//!   server starts or runs, since it was told to save there (S-11.11).
//!
//! A folder that is, or lies inside, one of those places (another app's
//! models folder, the Hugging Face cache, a scan or remembered download
//! folder) is refused whole ([`Keeper::refusal`]), and so is every folder
//! when a list of such places cannot be read. A kept or in-use path
//! is also kept as the walk meets it: each link or junction on its way as
//! written, and the path itself, located (the link not followed), so a link
//! leading to it is never deleted. The settings file is known by what it is
//! (its long name, and the same file), however it is spelled.
//!
//! Every path from text is judged (`may_touch`: another computer, a device,
//! a drive with no device, links on the way) before it is resolved.

use crate::download::pick::parse_source;
use crate::library::Known;
use crate::library::caches::measure::Own;
use crate::library::disk::Sources;
use crate::library::disk::json_object;
use crate::library::disk::read_judged;
use crate::library::remove::Kept;
use crate::library::remove::Owner;
use crate::library::remove::compared;
use crate::library::remove::is_inside;
use crate::library::remove::located;
use crate::library::remove::resolved;
use crate::llama::fallback::is_copy_name;
use crate::llama::fallback::owner;
use crate::llama::models::Models;
use crate::llama::models::State;
use std::collections::HashSet;
use std::path::Path;
use std::path::PathBuf;
/// The most remembered download folders read (S-18.24).
const REMEMBERED: usize = 64;

/// Why an entry is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Why {
    /// A model server or a download uses it: reported.
    InUse,
    /// Clear never empties it: kept quietly.
    Kept,
}

/// What a folder's clearing keeps; every path resolved.
#[derive(Debug, Default)]
pub(crate) struct Keeper {
    in_use: Vec<PathBuf>,
    /// Kept or in-use paths as the walk meets them: each link on their way
    /// as written, and the path itself, located (the link not followed).
    forms: Vec<(PathBuf, Why)>,
    places: Kept,
    /// Remembered download folders and earlier Hugging Face caches, with
    /// how a refusal names them.
    chosen: Vec<(PathBuf, &'static str)>,
    /// Why what to keep is not known (a list that cannot be read).
    unreadable: Option<String>,
    whole: Vec<PathBuf>,
    files: HashSet<String>,
    state: Option<PathBuf>,
    settings: Option<(PathBuf, String)>,
    settings_file: Option<PathBuf>,
    slots: Option<PathBuf>,
}

/// What a [`Keeper`] is worked out from.
pub(crate) struct Inputs<'a> {
    /// The folder being emptied, resolved.
    pub(crate) folder: &'a Path,
    /// The program's own folders and settings file.
    pub(crate) own: &'a Own,
    /// The models folder downloads go to.
    pub(crate) models_dir: &'a Path,
    /// The other places the library reads.
    pub(crate) sources: &'a Sources,
    /// The local models.
    pub(crate) known: &'a [Known],
    /// Their states.
    pub(crate) models: &'a Models,
    /// Whether a path from text may be looked at.
    pub(crate) may_touch: &'a dyn Fn(&Path) -> bool,
}

/// `a` and `b` are the same resolved place.
fn same(a: &Path, b: &Path) -> bool {
    compared(a) == compared(b)
}

/// `path` is `folder` or inside it, both resolved.
fn at_or_inside(folder: &Path, path: &Path) -> bool {
    same(folder, path) || is_inside(folder, path)
}

impl Keeper {
    /// Why the resolved `real` is kept, if it is.
    pub(crate) fn why(&self, real: &Path) -> Option<Why> {
        if self.in_use.iter().any(|place| at_or_inside(place, real)) {
            return Some(Why::InUse);
        }
        if let Some((_, why)) = self.forms.iter().find(|(form, _)| same(form, real)) {
            return Some(*why);
        }
        let parent = real.parent();
        // The settings file by what it is, however it is spelled.
        let settings_file = self.settings_file.as_deref().is_some_and(|file| {
            file.parent()
                .zip(parent)
                .is_some_and(|(folder, parent)| same(folder, parent))
                && crate::llama::links::same_file(real, file)
        });
        let in_state = self
            .state
            .as_deref()
            .zip(parent)
            .is_some_and(|(state, parent)| same(state, parent));
        let companion =
            self.settings
                .as_ref()
                .zip(parent)
                .is_some_and(|((folder, stem), parent)| {
                    let name = real
                        .file_name()
                        .map_or_else(String::new, |name| compared(Path::new(name)));
                    same(folder, parent) && (name.starts_with(stem.as_str()) || name == ".env")
                });
        let kept = self.places.at_or_holding(real).is_some()
            || self
                .chosen
                .iter()
                .any(|(place, _)| at_or_inside(place, real))
            || self.whole.iter().any(|place| at_or_inside(place, real))
            || self.files.contains(&compared(real))
            || settings_file
            || in_state
            || companion;
        kept.then_some(Why::Kept)
    }

    /// Why the resolved `folder`, written `written`, is refused whole, if it
    /// is: what to keep is not known (a list of kept places cannot be
    /// read), or it is, or lies inside, a place Clear never empties
    /// (S-19.26).
    pub(crate) fn refusal(&self, folder: &Path, written: &Path) -> Option<String> {
        let shown = written.display();
        if let Some(why) = &self.unreadable {
            return Some(format!(
                "{shown} is not cleared: {why}, so what it must keep is not known"
            ));
        }
        let place = self
            .places
            .at_or_holding(folder)
            .map(described)
            .or_else(|| {
                self.chosen
                    .iter()
                    .find(|(place, _)| at_or_inside(place, folder))
                    .map(|(_, named)| (*named).to_owned())
            })?;
        Some(format!(
            "{shown} is or lies inside {place}; it is not cleared"
        ))
    }

    /// Whether the resolved folder `real` stays itself, its contents
    /// cleared (`llama-slots` while a model server starts or runs).
    pub(crate) fn keeps_folder(&self, real: &Path) -> bool {
        self.slots.as_deref().is_some_and(|slots| same(slots, real))
    }
}

/// The folders the Gateway's own list file `file` names under `key` (a list
/// of at most `most` absolute paths), as written: none when there is no
/// such file. When it is there but cannot be read so (not to be looked at,
/// over 64 KiB, not text, not TOML, `key` missing or not such a list), why:
/// then what Clear must keep is not known, and it clears nothing.
fn listed(
    file: &Path,
    key: &str,
    most: usize,
    may_touch: &dyn Fn(&Path) -> bool,
) -> Result<Vec<PathBuf>, String> {
    let why = |reason: &str| format!("{} could not be read ({reason})", file.display());
    match std::fs::symlink_metadata(file) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(why(&error.to_string())),
        Ok(_) => {}
    }
    if !may_touch(file) {
        return Err(why("it may not be looked at"));
    }
    let bytes = read_judged(file, 64 * 1024).ok_or_else(|| why("over 64 KiB, or unreadable"))?;
    let text = String::from_utf8(bytes).map_err(|_| why("not UTF-8 text"))?;
    let table = text.parse::<toml::Table>().map_err(|_| why("not TOML"))?;
    let items = table
        .get(key)
        .and_then(toml::Value::as_array)
        .ok_or_else(|| why(&format!("`{key}` is not a list")))?;
    if items.len() > most {
        return Err(why(&format!("`{key}` names over {most} folders")));
    }
    items
        .iter()
        .map(|item| {
            item.as_str()
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .ok_or_else(|| why(&format!("`{key}` holds something not an absolute path")))
        })
        .collect()
}

/// LM Studio's settings files of `sources` that are there but cannot be
/// read as a JSON object (S-19.10): why, for the first.
fn unreadable_settings(sources: &Sources, may_touch: &dyn Fn(&Path) -> bool) -> Option<String> {
    sources.apps.lm_studio_settings.iter().find_map(|file| {
        let there = std::fs::symlink_metadata(file).is_ok();
        let read = there
            && may_touch(file)
            && read_judged(file, 4 * 1024 * 1024)
                .and_then(|bytes| json_object(&bytes))
                .is_some();
        (there && !read).then(|| format!("{} could not be read", file.display()))
    })
}

/// The folders a kept place's list names that may be looked at, resolved.
fn resolved_all(folders: &[PathBuf], may_touch: &dyn Fn(&Path) -> bool) -> Vec<PathBuf> {
    folders
        .iter()
        .filter(|path| may_touch(path))
        .filter_map(|path| resolved(path).ok())
        .collect()
}

/// Whether `name`'s model is downloading, loading or loaded.
fn active(models: &Models, name: &str) -> bool {
    matches!(
        models.state(name).map(|(state, _)| state),
        Some(State::Downloading | State::Loading | State::Ready)
    )
}

/// The places in use (S-19.38): resolved where they exist, and as written.
fn in_use(inputs: &Inputs<'_>) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let Inputs {
        own,
        models_dir,
        sources,
        known,
        models,
        ..
    } = inputs;
    let repo_folder = |repo: &str| {
        parse_source(repo)
            .ok()
            .map(|source| models_dir.join(&source.org).join(&source.repo))
    };
    let links = crate::llama::links::folder(&own.runtime);
    let mut places: Vec<PathBuf> = Vec::new();
    for model in known.iter().filter(|model| active(models, &model.name)) {
        places.extend(model.files.iter().flatten().cloned());
        places.extend(model.repo.as_deref().and_then(repo_folder));
        // A pinned link's whole folder: its `.part` and the pin it was
        // begun for too (S-18.37).
        places.extend(model.link_folder.clone());
        if let Some(tag) = &model.ollama {
            places.push(crate::llama::links::tag_folder(&links, tag));
        }
    }
    for job in sources.jobs.iter().flat_map(crate::downloads::Jobs::active) {
        places.push(models_dir.join(&job.parsed.org).join(&job.parsed.repo));
    }
    // Processor-only copies, judged as S-1.16 judges leftovers.
    let starting = !models.loading_names().is_empty();
    if let Ok(entries) = std::fs::read_dir(&own.runtime) {
        for entry in entries.flatten() {
            let folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
            if !folder || !is_copy_name(&entry.file_name().to_string_lossy()) {
                continue;
            }
            let path = entry.path();
            let used = match owner(&path) {
                Some(pid) => crate::llama::children::is_running(pid),
                None => starting,
            };
            if used {
                places.push(path);
            }
        }
    }
    let real = places
        .iter()
        .filter_map(|place| resolved(place).ok())
        .collect();
    (real, places)
}

/// Each link or junction on the way to `path` as written, and `path`
/// itself, where it sits (its folder resolved, the link itself not
/// followed): what the walk meets before what they lead to.
fn link_forms(path: &Path, may_touch: &dyn Fn(&Path) -> bool) -> Vec<PathBuf> {
    if !path.is_absolute() || !may_touch(path) {
        return Vec::new();
    }
    let is_link = |place: &Path| {
        std::fs::symlink_metadata(place).is_ok_and(|meta| meta.file_type().is_symlink())
    };
    path.ancestors()
        .filter(|place| place.parent().is_some() && is_link(place))
        .chain(std::iter::once(path))
        .filter_map(|place| located(place).ok())
        .collect()
}

/// How a kept place is named in Clear's refusal of a folder that is or lies
/// inside it.
fn described(owner: Owner) -> String {
    match owner {
        Owner::HfCache => "the Hugging Face cache".to_owned(),
        Owner::App("Hermes") => "Hermes' models folder".to_owned(),
        Owner::App(app) => format!("{app}'s models folder"),
        Owner::Chosen => "a scan folder".to_owned(),
    }
}

/// The settings file `settings` by where it really is (its long name,
/// through `real`), and its folder with the start its companions' names
/// share (S-2.1).
fn settings_of(
    settings: &Path,
    real: &dyn Fn(&Path) -> Option<PathBuf>,
) -> (Option<PathBuf>, Option<(PathBuf, String)>) {
    let file = real(settings);
    let named = file.as_deref().unwrap_or(settings);
    let companions = named.parent().and_then(|parent| {
        let stem = named.file_stem()?;
        let stem = format!("{}.", compared(Path::new(stem)));
        Some((real(parent)?, stem))
    });
    (file, companions)
}

/// What clearing `inputs.folder` keeps.
pub(crate) fn keeper(inputs: &Inputs<'_>) -> Keeper {
    let folder = inputs.folder;
    let may_touch = inputs.may_touch;
    let real = |path: &Path| may_touch(path).then(|| resolved(path).ok()).flatten();
    let own = inputs.own;
    // The program's other folders, unless one is the folder or holds it.
    let whole: Vec<PathBuf> = own
        .all()
        .iter()
        .filter_map(|place| real(place))
        .filter(|place| !at_or_inside(place, folder))
        .collect();
    let entry_files: Vec<&PathBuf> = inputs
        .known
        .iter()
        .filter(|model| model.added_by == "config" && model.repo.is_none())
        .flat_map(|model| model.files.iter().flatten())
        .collect();
    let files = entry_files
        .iter()
        .filter_map(|file| resolved(file).ok())
        .map(|file| compared(&file))
        .collect();
    let (in_use, in_use_written) = in_use(inputs);
    let mut forms: Vec<(PathBuf, Why)> = in_use_written
        .iter()
        .flat_map(|place| link_forms(place, may_touch))
        .map(|form| (form, Why::InUse))
        .collect();
    forms.extend(
        entry_files
            .iter()
            .flat_map(|file| link_forms(file, may_touch))
            .map(|form| (form, Why::Kept)),
    );
    let (settings_file, settings) = settings_of(&own.settings, &real);
    let any_active = inputs
        .models
        .names()
        .iter()
        .any(|name| active(inputs.models, name));
    // The places are judged with the Gateway's own link folder named, also
    // where the library was made without other apps (an empty link folder
    // would let no place count, so none would be kept).
    let mut sources = inputs.sources.clone();
    if sources.apps.links.as_os_str().is_empty() {
        sources.apps.links = crate::llama::links::folder(&own.runtime);
    }
    // The lists of places the Gateway keeps itself: remembered download
    // folders (S-18.24) and earlier Hugging Face cache locations (S-2.17).
    // One that is there but cannot be read stops Clear (`unreadable`).
    let remembered = listed(
        &own.state.join("download-folders.toml"),
        "folders",
        REMEMBERED,
        may_touch,
    );
    let earlier = listed(
        &own.state.join("hf-cache-history.toml"),
        "locations",
        1024,
        may_touch,
    );
    let unreadable = [&remembered, &earlier]
        .into_iter()
        .find_map(|list| list.as_ref().err().cloned())
        .or_else(|| unreadable_settings(&sources, may_touch));
    let remembered = remembered.unwrap_or_default();
    let earlier = earlier.unwrap_or_default();
    // Each kept place also as the walk meets it: links on its way kept.
    let written = crate::library::remove::written(&sources);
    forms.extend(
        written
            .iter()
            .flat_map(|(folders, _)| folders)
            .chain(&remembered)
            .chain(&earlier)
            .flat_map(|place| link_forms(place, may_touch))
            .map(|form| (form, Why::Kept)),
    );
    let mut chosen: Vec<(PathBuf, &'static str)> = resolved_all(&remembered, may_touch)
        .into_iter()
        .map(|place| (place, "a remembered download folder"))
        .collect();
    chosen.extend(
        resolved_all(&earlier, may_touch)
            .into_iter()
            .map(|place| (place, "the Hugging Face cache")),
    );
    Keeper {
        in_use,
        forms,
        places: Kept::all(&sources),
        chosen,
        unreadable,
        whole,
        files,
        state: real(&own.state),
        settings,
        settings_file,
        slots: any_active
            .then(|| real(&own.runtime.join("llama-slots")))
            .flatten(),
    }
}
