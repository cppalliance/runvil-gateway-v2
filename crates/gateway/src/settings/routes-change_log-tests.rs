//! E-1.19: reading the change log never waits for an edit running.

use std::sync::Arc;
use std::time::Duration;

use super::read_now;
use crate::settings::apply::test_home::{BASE, Home};
use crate::settings::change_log::ChangeLog;
use crate::settings::live::Live;
use crate::settings::view::{Staging, View};

#[tokio::test]
async fn e1_19_reading_the_log_does_not_wait_for_an_apply() {
    let home = Home::new("log-no-wait", BASE);
    let settings = crate::settings::parse(&home.settings_file, BASE).unwrap();
    let view = Arc::new(View::new(&home.settings_file).with_staging(Staging {
        store: home.store.clone(),
        state_file: home.settings_file.with_file_name("gateway.state.toml"),
        places: home.places.clone(),
        live: Arc::new(Live::new(settings)),
        secrets: home.secrets.clone(),
        change_log: Arc::new(ChangeLog::new(home.places.config_log())),
    }));
    // An edit (an apply) holds the lock.
    let held = view.edits().try_hold().unwrap();
    let read = tokio::time::timeout(Duration::from_secs(3), read_now(Arc::clone(&view), 10));
    let entries = read.await.expect("waited for the edit lock");
    assert!(entries.unwrap().unwrap().unwrap().is_empty());
    drop(held);
}
