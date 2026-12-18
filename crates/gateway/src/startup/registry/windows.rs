use std::io;

use windows_registry::{CURRENT_USER, Key, Type};

use super::{Registry, Value};

/// The current user's registry, through `windows-registry` (no unsafe
/// code here).
pub(super) struct CurrentUser;

/// `ERROR_FILE_NOT_FOUND` and `ERROR_PATH_NOT_FOUND` as HRESULTs: the
/// key or the value is not there.
const NOT_FOUND: [u32; 2] = [0x8007_0002, 0x8007_0003];

/// `result`, with "not there" as `None` and other errors as I/O errors.
fn found<T>(result: windows_registry::Result<T>) -> io::Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if NOT_FOUND.contains(&error.code().0.cast_unsigned()) => Ok(None),
        Err(error) => Err(io::Error::other(error.message())),
    }
}

fn read(key: &str) -> io::Result<Option<Key>> {
    found(CURRENT_USER.options().read().open(key))
}

impl Registry for CurrentUser {
    fn get(&self, key: &str, name: &str) -> io::Result<Option<Value>> {
        let Some(key) = read(key)? else {
            return Ok(None);
        };
        let Some(kind) = found(key.get_type(name))? else {
            return Ok(None);
        };
        let value = match kind {
            Type::String | Type::ExpandString => found(key.get_string(name))?.map(Value::Text),
            Type::U32 => found(key.get_u32(name))?.map(Value::Number),
            _ => Some(Value::Other),
        };
        Ok(value)
    }

    fn set_text(&self, key: &str, name: &str, text: &str) -> io::Result<()> {
        CURRENT_USER
            .create(key)
            .and_then(|key| key.set_string(name, text))
            .map_err(|error| io::Error::other(error.message()))
    }

    fn remove(&self, key: &str, name: &str) -> io::Result<()> {
        let opened = found(CURRENT_USER.options().read().write().open(key))?;
        let Some(key) = opened else {
            return Ok(());
        };
        found(key.remove_value(name)).map(drop)
    }
}
