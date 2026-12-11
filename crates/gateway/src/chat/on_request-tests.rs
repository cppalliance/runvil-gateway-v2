use super::needs_load;
use crate::llama::models::Found;
use crate::llama::models::State;
fn found(state: State, started_up: bool, waiting: bool) -> Found {
    Found {
        state,
        upstream: None,
        download: None,
        waiting,
        parallel_tool_calls: None,
        started_up,
    }
}

#[test]
fn s10_2_a_request_loads_a_model_that_is_not_ready_when_load_on_request_is_on() {
    for state in [State::Unloaded, State::Failed] {
        let model = found(state, false, false);
        assert!(needs_load(Some(&model), false, true), "{state:?}");
        assert!(!needs_load(Some(&model), false, false), "{state:?}");
    }
    // A model the library knows that the states have not met yet.
    assert!(needs_load(None, false, true));
    assert!(!needs_load(None, false, false));
    // Ready: nothing to load.
    let ready = found(State::Ready, false, false);
    assert!(!needs_load(Some(&ready), false, true));
}

#[test]
fn s10_3_s10_4_a_load_by_a_route_or_a_request_is_waited_for_only_with_the_setting_on() {
    for state in [State::Loading, State::Downloading] {
        let model = found(state, false, false);
        assert!(needs_load(Some(&model), false, true), "{state:?}");
        assert!(!needs_load(Some(&model), false, false), "{state:?}");
    }
}

#[test]
fn s10_3_the_start_up_profiles_load_and_turn_are_never_joined_or_started() {
    for state in [State::Loading, State::Downloading] {
        let model = found(state, true, false);
        assert!(!needs_load(Some(&model), false, true), "{state:?}");
    }
    let waiting = found(State::Unloaded, true, true);
    assert!(!needs_load(Some(&waiting), false, true));
}

#[test]
fn s1_17_a_model_whose_server_died_is_started_again_with_the_setting_either_way() {
    let model = found(State::Failed, true, false);
    assert!(needs_load(Some(&model), true, false));
    assert!(needs_load(Some(&model), true, true));
}
