//! `com.canonical.dbusmenu` interface for the Linux tray menu.

use super::super::{Choice, Entry};
use super::label_text;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use zbus::OwnedVariant;

/// The menu's object path.
pub(in crate::startup::tray) const MENU_PATH: &str = "/MenuBar";

/// One row of the menu mapped from an [`Entry`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::startup::tray) struct MenuRow {
    /// The D-Bus menu item id; ids start at 1 (0 is the root).
    pub(in crate::startup::tray) id: i32,
    /// What kind of row it is.
    pub(in crate::startup::tray) kind: RowKind,
    /// Its label, without access-key markers.
    pub(in crate::startup::tray) label: Option<String>,
    /// Whether it can be chosen.
    pub(in crate::startup::tray) enabled: bool,
    /// Whether a check item is ticked.
    pub(in crate::startup::tray) checked: Option<bool>,
    /// The action it sends, when it is choosable.
    pub(in crate::startup::tray) choice: Option<Choice>,
}

/// The dbusmenu item types the tray uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::startup::tray) enum RowKind {
    /// A plain item.
    Standard,
    /// A checkmark item.
    Check,
    /// A separator.
    Separator,
}

/// The stable dbusmenu item id for `choice`.
const fn choice_id(choice: Choice) -> i32 {
    match choice {
        Choice::Workshop => 3,
        Choice::Settings => 4,
        Choice::LaunchAtLogin => 6,
        Choice::Quit => 8,
    }
}

/// Maps the platform-neutral menu [`Entry`] list to dbusmenu rows.
///
/// Item ids are fixed per semantic entry, not positional: when an error
/// `Note` row appears or vanishes, `Workshop`, `Settings`, `LaunchAtLogin`
/// and `Quit` keep their ids, so a racing click on a cached id cannot invoke
/// a different action.
pub(in crate::startup::tray) fn menu_rows(entries: &[Entry]) -> Vec<MenuRow> {
    let mut separators = 0_u8;
    entries
        .iter()
        .map(|entry| {
            let (id, kind, label, enabled, checked, choice) = match entry {
                Entry::Status(text) => (
                    1,
                    RowKind::Standard,
                    Some(label_text(text)),
                    false,
                    None,
                    None,
                ),
                Entry::Note(text) => (
                    2,
                    RowKind::Standard,
                    Some(label_text(text)),
                    false,
                    None,
                    None,
                ),
                Entry::Item {
                    choice,
                    text,
                    enabled,
                } => (
                    choice_id(*choice),
                    RowKind::Standard,
                    Some(label_text(text)),
                    *enabled,
                    None,
                    Some(*choice),
                ),
                Entry::Check {
                    choice,
                    text,
                    enabled,
                    checked,
                } => (
                    choice_id(*choice),
                    RowKind::Check,
                    Some(label_text(text)),
                    *enabled,
                    Some(*checked),
                    Some(*choice),
                ),
                Entry::Separator => {
                    separators = separators.saturating_add(1);
                    let id = if separators == 1 { 5 } else { 7 };
                    (id, RowKind::Separator, None, false, None, None)
                }
            };
            MenuRow {
                id,
                kind,
                label,
                enabled,
                checked,
                choice,
            }
        })
        .collect()
}

/// Builds a dbusmenu property dictionary from `row`.
pub(in crate::startup::tray) fn row_properties(
    row: &MenuRow,
) -> Result<HashMap<String, OwnedVariant>, zbus::fdo::Error> {
    let mut properties = HashMap::new();
    match row.kind {
        RowKind::Separator => {
            properties.insert("type".to_owned(), owned("separator".to_owned())?);
            properties.insert("visible".to_owned(), owned(true)?);
        }
        RowKind::Standard | RowKind::Check => {
            let label = row.label.clone().unwrap_or_default();
            properties.insert("label".to_owned(), owned(label)?);
            properties.insert("enabled".to_owned(), owned(row.enabled)?);
            properties.insert("visible".to_owned(), owned(true)?);
            if row.kind == RowKind::Check {
                properties.insert("toggle-type".to_owned(), owned("checkmark".to_owned())?);
                let state = i32::from(row.checked == Some(true));
                properties.insert("toggle-state".to_owned(), owned(state)?);
            }
        }
    }
    Ok(properties)
}

fn owned<T>(value: T) -> zbus::fdo::Result<OwnedVariant>
where
    T: serde::Serialize + zbus::Type,
{
    zbus::as_variant::to_owned_variant(&value)
        .map_err(|error| zbus::fdo::Error::Failed(error.to_string()))
}

/// A dbusmenu layout node: `(ia{sv}av)`.
#[derive(Debug, Serialize, zbus::Type, serde::Deserialize)]
pub(in crate::startup::tray) struct MenuLayout {
    id: i32,
    properties: HashMap<String, OwnedVariant>,
    children: Vec<OwnedVariant>,
}

#[cfg(test)]
impl MenuLayout {
    /// The layout node's menu item id.
    pub(in crate::startup::tray) fn id(&self) -> i32 {
        self.id
    }

    /// How many child menu items the layout node has.
    pub(in crate::startup::tray) fn children_len(&self) -> usize {
        self.children.len()
    }
}

/// The state behind the menu's D-Bus object.
#[derive(Debug)]
pub(in crate::startup::tray) struct MenuState {
    entries: Vec<Entry>,
    revision: u32,
    choices: std::sync::mpsc::Sender<Choice>,
}

impl MenuState {
    fn rows(&self) -> Vec<MenuRow> {
        menu_rows(&self.entries)
    }

    fn click(&self, id: i32) -> zbus::fdo::Result<()> {
        let rows = self.rows();
        let row = rows
            .iter()
            .find(|row| row.id == id)
            .ok_or_else(|| zbus::fdo::Error::InvalidArgs(format!("menu item {id} not found")))?;
        if !row.enabled {
            return Ok(());
        }
        if let Some(choice) = row.choice {
            let _ = self.choices.send(choice);
        }
        Ok(())
    }
}

/// A handle the tray's loop uses to replace the menu's entries.
#[derive(Debug, Clone)]
pub(in crate::startup::tray) struct MenuHandle {
    state: Arc<Mutex<MenuState>>,
}

impl MenuHandle {
    /// Replaces the menu's entries and returns the new layout revision.
    pub(in crate::startup::tray) fn set_entries(&self, entries: Vec<Entry>) -> u32 {
        let mut state = self.lock();
        state.entries = entries;
        state.revision = state.revision.wrapping_add(1);
        state.revision
    }

    fn lock(&self) -> MutexGuard<'_, MenuState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Sends the action for menu item `id`, as a dbusmenu click does.
    #[cfg(test)]
    pub(in crate::startup::tray) fn click(&self, id: i32) -> zbus::fdo::Result<()> {
        self.lock().click(id)
    }
}

/// The `com.canonical.dbusmenu` object registered on the session bus.
#[derive(Debug)]
pub(in crate::startup::tray) struct DbusMenu {
    state: Arc<Mutex<MenuState>>,
}

/// Builds the menu object and a handle to update it.
pub(in crate::startup::tray) fn create(
    entries: Vec<Entry>,
    choices: std::sync::mpsc::Sender<Choice>,
) -> (DbusMenu, MenuHandle) {
    let state = Arc::new(Mutex::new(MenuState {
        entries,
        revision: 1,
        choices,
    }));
    (
        DbusMenu {
            state: Arc::clone(&state),
        },
        MenuHandle { state },
    )
}

impl DbusMenu {
    fn lock(&self) -> MutexGuard<'_, MenuState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

fn root_properties() -> zbus::fdo::Result<HashMap<String, OwnedVariant>> {
    let mut properties = HashMap::new();
    properties.insert("children-display".to_owned(), owned("submenu".to_owned())?);
    Ok(properties)
}

fn filter(
    mut properties: HashMap<String, OwnedVariant>,
    names: &[String],
) -> HashMap<String, OwnedVariant> {
    if !names.is_empty() {
        properties.retain(|name, _| names.iter().any(|wanted| wanted == name));
    }
    properties
}

fn item_layout(row: &MenuRow, property_names: &[String]) -> zbus::fdo::Result<OwnedVariant> {
    let layout = MenuLayout {
        id: row.id,
        properties: filter(row_properties(row)?, property_names),
        children: Vec::new(),
    };
    owned(&layout)
}

#[expect(
    clippy::unused_self,
    clippy::needless_pass_by_value,
    reason = "the zbus interface macro requires these exact D-Bus method signatures"
)]
#[zbus::interface(name = "com.canonical.dbusmenu")]
impl DbusMenu {
    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }

    #[zbus(property)]
    fn text_direction(&self) -> String {
        "ltr".to_owned()
    }

    #[zbus(property)]
    fn status(&self) -> String {
        "normal".to_owned()
    }

    #[zbus(property)]
    fn icon_theme_path(&self) -> Vec<String> {
        Vec::new()
    }

    fn get_layout(
        &self,
        parent_id: i32,
        recursion_depth: i32,
        property_names: Vec<String>,
    ) -> zbus::fdo::Result<(u32, MenuLayout)> {
        let (revision, rows) = {
            let state = self.lock();
            (state.revision, state.rows())
        };
        if parent_id == 0 {
            let children = if recursion_depth == 0 {
                Vec::new()
            } else {
                rows.iter()
                    .map(|row| item_layout(row, &property_names))
                    .collect::<zbus::fdo::Result<Vec<_>>>()?
            };
            Ok((
                revision,
                MenuLayout {
                    id: 0,
                    properties: filter(root_properties()?, &property_names),
                    children,
                },
            ))
        } else {
            let row = rows.iter().find(|row| row.id == parent_id).ok_or_else(|| {
                zbus::fdo::Error::InvalidArgs(format!("menu item {parent_id} not found"))
            })?;
            Ok((
                revision,
                MenuLayout {
                    id: row.id,
                    properties: filter(row_properties(row)?, &property_names),
                    children: Vec::new(),
                },
            ))
        }
    }

    fn get_group_properties(
        &self,
        ids: Vec<i32>,
        property_names: Vec<String>,
    ) -> zbus::fdo::Result<Vec<(i32, HashMap<String, OwnedVariant>)>> {
        let rows = self.lock().rows();
        let mut result = Vec::new();
        let all = ids.is_empty();
        if all || ids.contains(&0) {
            result.push((0, filter(root_properties()?, &property_names)));
        }
        for row in rows {
            if all || ids.contains(&row.id) {
                result.push((row.id, filter(row_properties(&row)?, &property_names)));
            }
        }
        if result.is_empty() {
            return Err(zbus::fdo::Error::InvalidArgs(
                "no menu items found".to_owned(),
            ));
        }
        Ok(result)
    }

    fn get_property(&self, id: i32, name: String) -> zbus::fdo::Result<OwnedVariant> {
        let rows = self.lock().rows();
        let properties = if id == 0 {
            root_properties()?
        } else {
            let row = rows.iter().find(|row| row.id == id).ok_or_else(|| {
                zbus::fdo::Error::InvalidArgs(format!("menu item {id} not found"))
            })?;
            row_properties(row)?
        };
        properties
            .get(&name)
            .cloned()
            .ok_or_else(|| zbus::fdo::Error::InvalidArgs(format!("property {name} not found")))
    }

    fn event(
        &self,
        id: i32,
        event_id: String,
        data: OwnedVariant,
        timestamp: u32,
    ) -> zbus::fdo::Result<()> {
        let _ = (data, timestamp);
        if event_id == "clicked" {
            self.lock().click(id)
        } else {
            Ok(())
        }
    }

    fn event_group(
        &self,
        events: Vec<(i32, String, OwnedVariant, u32)>,
    ) -> zbus::fdo::Result<Vec<i32>> {
        let mut not_found = Vec::new();
        let state = self.lock();
        let rows = state.rows();
        for (id, event_id, _, _) in events {
            if rows.iter().any(|row| row.id == id) {
                if event_id == "clicked" {
                    state.click(id)?;
                }
            } else {
                not_found.push(id);
            }
        }
        Ok(not_found)
    }

    fn about_to_show(&self, id: i32) -> zbus::fdo::Result<bool> {
        let rows = self.lock().rows();
        if id == 0 || rows.iter().any(|row| row.id == id) {
            Ok(false)
        } else {
            Err(zbus::fdo::Error::InvalidArgs(format!(
                "menu item {id} not found"
            )))
        }
    }

    fn about_to_show_group(&self, ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
        let rows = self.lock().rows();
        let not_found: Vec<i32> = ids
            .into_iter()
            .filter(|id| *id != 0 && !rows.iter().any(|row| row.id == *id))
            .collect();
        (Vec::new(), not_found)
    }

    #[zbus(signal)]
    async fn layout_updated(
        emitter: &zbus::object_server::SignalEmitter<'_>,
        revision: u32,
        parent: i32,
    ) -> zbus::Result<()>;
}
