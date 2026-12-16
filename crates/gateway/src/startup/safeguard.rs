//! Debug-build test safeguard, delegating to [`gateway_platform`].

use crate::startup::places::Place;
#[cfg(test)]
pub(crate) use gateway_platform::test_support::{
    SAFEGUARD_MESSAGE_START as MESSAGE_START, SafeguardJudged as Judged, safeguard_judge as judge,
    safeguard_lexical as lexical,
};
pub(crate) use gateway_platform::{SafeguardRefusal as Refusal, SafeguardSystem as System};

/// Checks every [`Place`] at once.
pub(crate) fn check(places: &[Place], system: &System) -> Result<(), Refusal> {
    let mapped: Vec<gateway_platform::SafeguardPlace> = places
        .iter()
        .map(|place| gateway_platform::SafeguardPlace {
            name: place.name,
            path: place.path.clone(),
        })
        .collect();
    gateway_platform::check_safeguard(&mapped, system)
}

#[cfg(test)]
#[path = "safeguard-tests.rs"]
mod tests;
