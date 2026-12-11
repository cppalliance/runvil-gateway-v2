use super::Manage;
use crate::llama::find::Source;
use std::time::Duration;
/// OVERNIGHT-DECISIONS.md 186: past the update check's overall limit, the
/// answer is the one when GitHub cannot be reached.
#[tokio::test]
async fn s13_24_the_update_check_stops_at_its_overall_limit() {
    // Connections are taken by the system but never answered.
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let mut manage = Manage::for_tests().with_update_limit(Duration::from_millis(300));
    manage.environment.github_api = Some(format!("http://{}", silent.local_addr().unwrap()));
    manage.found(Some(Source::Own));
    let check = tokio::time::timeout(Duration::from_secs(10), manage.update_check(false))
        .await
        .expect("the update check did not stop at its limit");
    let error = check.error.unwrap();
    assert!(error.starts_with("cannot reach GitHub ("), "{error}");
    assert_eq!(check.latest_tag, None);
    assert!(!check.update_available);
    drop(silent);
}
