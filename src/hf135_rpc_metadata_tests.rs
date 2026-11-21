//! Offline rate-limit table tests; no sockets, credentials or chain state.
use super::*;

fn source(index: usize) -> IpAddr {
    IpAddr::V6(Ipv6Addr::from((1u128 << 64) + index as u128))
}

fn full_table() -> HashMap<IpAddr, RateWindow> {
    (0..HF135_RPC_MAX_RATE_WINDOWS)
        .map(|index| {
            (
                source(index),
                RateWindow {
                    start: Instant::now(),
                    count: 1,
                },
            )
        })
        .collect()
}

#[test]
fn hf135_bounded_rpc_metadata_rejects_new_sources_without_eviction() {
    let mut windows = full_table();
    let retained_start = windows[&source(0)].start;
    for index in HF135_RPC_MAX_RATE_WINDOWS..HF135_RPC_MAX_RATE_WINDOWS + 1_000 {
        assert!(!hf135_rate_window_allowed(&mut windows, source(index), 2));
    }
    assert_eq!(windows.len(), HF135_RPC_MAX_RATE_WINDOWS);
    assert_eq!(windows[&source(0)].start, retained_start);
    assert_eq!(windows[&source(0)].count, 1);
    assert!(hf135_rate_window_allowed(&mut windows, source(0), 2));
    assert!(!hf135_rate_window_allowed(&mut windows, source(0), 2));
    assert_eq!(windows[&source(0)].count, 2);
}

#[test]
fn hf135_bounded_rpc_metadata_expires_old_sources_before_capacity_check() {
    let mut windows = full_table();
    windows.get_mut(&source(0)).unwrap().start = Instant::now() - Duration::from_secs(121);
    let newcomer = source(HF135_RPC_MAX_RATE_WINDOWS);
    assert!(hf135_rate_window_allowed(&mut windows, newcomer, 2));
    assert_eq!(windows.len(), HF135_RPC_MAX_RATE_WINDOWS);
    assert!(!windows.contains_key(&source(0)));
    assert_eq!(windows[&newcomer].count, 1);
    assert_eq!(windows[&source(1)].count, 1);
}

#[test]
fn hf135_bounded_rpc_metadata_resets_only_elapsed_request_window() {
    let mut windows = full_table();
    let address = source(0);
    windows.get_mut(&address).unwrap().start = Instant::now() - Duration::from_secs(61);
    windows.get_mut(&address).unwrap().count = 10;
    assert!(hf135_rate_window_allowed(&mut windows, address, 1));
    assert!(!hf135_rate_window_allowed(&mut windows, address, 1));
    assert_eq!(windows[&address].count, 1);
    assert_eq!(windows.len(), HF135_RPC_MAX_RATE_WINDOWS);
}

#[test]
fn hf135_bounded_rpc_metadata_limit_zero_never_accepts() {
    let mut windows = HashMap::new();
    assert!(!hf135_rate_window_allowed(&mut windows, source(0), 0));
    assert!(!hf135_rate_window_allowed(&mut windows, source(0), 0));
    assert_eq!(windows[&source(0)].count, 0);
}
