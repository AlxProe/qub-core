//! Offline metadata lifecycle tests; no peers, listener, or alternate network.
use super::*;

#[test]
fn hf135_bounded_peer_metadata_keeps_current_backoff_and_live_workers() {
    let deadline = Instant::now() + Duration::from_secs(55);
    let mut state = HashMap::new();
    for (addr, in_flight) in [("current", false), ("worker", true), ("forgotten", false)] {
        state.insert(
            addr.to_string(),
            Hf127OutboundDialEntry {
                in_flight,
                failures: 4,
                next_attempt: deadline,
            },
        );
    }
    hf135_prune_outbound_dial_state(&mut state, &["current".to_string()]);
    assert_eq!(state.len(), 2);
    assert!(!state.contains_key("forgotten"));
    assert!(state["worker"].in_flight);
    assert_eq!(state["current"].failures, 4);
    assert_eq!(state["current"].next_attempt, deadline);
    state.get_mut("worker").unwrap().in_flight = false;
    hf135_prune_outbound_dial_state(&mut state, &["current".to_string()]);
    assert_eq!(
        state.len(),
        1,
        "retired workers must not become permanent history"
    );
}

#[test]
fn hf135_bounded_peer_metadata_discards_rotating_discovery_history() {
    let mut state = HashMap::new();
    state.insert(
        "live-worker".to_string(),
        Hf127OutboundDialEntry {
            in_flight: true,
            failures: 0,
            next_attempt: Instant::now(),
        },
    );
    for index in 0..10_000 {
        let peer = format!("fixture-peer-{index}");
        state.insert(
            peer.clone(),
            Hf127OutboundDialEntry {
                in_flight: false,
                failures: 1,
                next_attempt: Instant::now(),
            },
        );
        hf135_prune_outbound_dial_state(&mut state, &[peer.clone()]);
        assert_eq!(state.len(), 2);
        assert!(state.contains_key(&peer));
    }
    state.get_mut("live-worker").unwrap().in_flight = false;
    hf135_prune_outbound_dial_state(&mut state, &[]);
    assert!(state.is_empty());
}
