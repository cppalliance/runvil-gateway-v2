//! Settings, staging, applying and saved keys (feature 26),
//! checked from outside, one module per part. In `config/saved_keys.rs`
//! (part 26a): a settings file with no key gets one of the Gateway's own,
//! saved encrypted and kept across restarts, a key written in the file
//! later wins, and saved keys that cannot be read never stop the start
//! (S-2.13 to S-2.15). Every Gateway runs in a temporary home, so
//! `secret.key` and `gateway.secrets.toml` land there. In `config/env.rs`
//! (part 26b): `GET /admin/env` lists variables by name, never values,
//! and `PUT /admin/env` is 405 (S-2.3). In `config/view.rs` (part 26b):
//! `GET /admin/config` answers the file with secrets as `"***"` and every
//! setting's entry (S-2.6). In `config/model_checks.rs` (part 26c): a
//! model's hand-written `extra_args` get only the file-path check at
//! start-up (S-11.16), and `chat_template`'s own checks (S-11.18). In
//! `config/staging.rs` (part 26d): staging an edit, its refusals, the
//! review and the revert (S-2.7, S-2.8, S-2.10). In `config/apply.rs`
//! (part 26e): applying writes the files, keeps the owner's layout and
//! saves keys encrypted, and an apply cut short is finished or undone at
//! the next start (S-2.9, S-2.13). In `config/revisions.rs` (feature 37a,
//! part 37a-a): the settings' revision and the revision checks on writes
//! (E-1.1, E-1.2). In `config/errors.rs` (part 37a-b): the structured list
//! of a refused settings write (E-1.5). In `config/change_set.rs` (part
//! 37a-c): dry runs, who staged each change and the apply after a hand
//! edit (E-1.4, E-1.15, E-1.3). In `config/hidden_values.rs` (milestone
//! 14.1): header and `env` values show only as `"***"`, and `"***"` sent
//! back keeps them (S-2.6, S-2.7). In
//! `config/references.rs` (milestone 14.2): a staged write may not add a
//! `${NAME}` reference as a key or move one to a new place (S-2.7;
//! decision 398). In `config/change_log.rs` (milestone 14.3, part 37a-d):
//! the change log and `GET /admin/config-log` (E-1.19). In
//! `config/import.rs` (milestone 14.3): export and import (E-1.21). In
//! `config/sections.rs` (milestone 14.4, part 37a-e): the settings section
//! routes and the rules every resource route shares (E-1.6, E-1.7). In
//! `config/log_level.rs` (milestone 14.4): the log level as a setting
//! (E-1.23). In `config/local_models.rs` (milestone 14.5, part 37a-f):
//! the local model entry routes (E-1.8). In `config/endpoints.rs`
//! (milestone 15.4): the endpoint routes (S-16.26 to S-16.28). In
//! `config/online_models.rs` (milestone 16.11): the online model entry
//! routes (E-1.9). In `config/one_endpoint.rs` (milestone 16.11): reading
//! and changing one connection (E-1.10). In `config/secrets.rs`
//! (milestone 16.12): every key in one place, `/admin/secrets` (E-1.14),
//! with its refusals in `config/secret_refusals.rs`.

#[cfg(test)]
#[path = "config/saved_keys.rs"]
mod saved_keys;

#[cfg(test)]
#[path = "config/model_checks.rs"]
mod model_checks;

#[cfg(test)]
#[path = "config/env.rs"]
mod env;

#[cfg(test)]
#[path = "config/view.rs"]
mod view;

#[cfg(test)]
#[path = "config/staging.rs"]
mod staging;

#[cfg(test)]
#[path = "config/apply.rs"]
mod apply;

#[cfg(test)]
#[path = "config/revisions.rs"]
mod revisions;

#[cfg(test)]
#[path = "config/errors.rs"]
mod errors;

#[cfg(test)]
#[path = "config/change_set.rs"]
mod change_set;

#[cfg(test)]
#[path = "config/hidden_values.rs"]
mod hidden_values;

#[cfg(test)]
#[path = "config/references.rs"]
mod references;

#[cfg(test)]
#[path = "config/change_log.rs"]
mod change_log;

#[cfg(test)]
#[path = "config/import.rs"]
mod import;

#[cfg(test)]
#[path = "config/sections.rs"]
mod sections;

#[cfg(test)]
#[path = "config/log_level.rs"]
mod log_level;

#[cfg(test)]
#[path = "config/sheet_address.rs"]
mod sheet_address;

#[cfg(test)]
#[path = "config/local_models.rs"]
mod local_models;

#[cfg(test)]
#[path = "config/aliases.rs"]
mod aliases;

#[cfg(test)]
#[path = "config/profile_entries.rs"]
mod profile_entries;

#[cfg(test)]
#[path = "config/endpoints.rs"]
mod endpoints;

#[cfg(test)]
#[path = "config/online_models.rs"]
mod online_models;

#[cfg(test)]
#[path = "config/stt_models.rs"]
mod stt_models;

#[cfg(test)]
#[path = "config/one_endpoint.rs"]
mod one_endpoint;

#[cfg(test)]
#[path = "config/secrets.rs"]
mod secrets;

#[cfg(test)]
#[path = "config/secret_refusals.rs"]
mod secret_refusals;

#[cfg(test)]
#[path = "config/profile_screen.rs"]
mod profile_screen;
