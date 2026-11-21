//! Pure Buy JIN form tests: no GUI window, wallet, filesystem or network.
use super::*;

fn sale() -> JinSaleUiSnapshot {
    JinSaleUiSnapshot {
        chain_height: 119_977,
        active: true,
        activation_height: 10_720,
        offered_units: 43_000_000 * JIN_UNITS_PER_COIN,
        reserved_units: 42_000_000 * JIN_UNITS_PER_COIN,
        reserved_batches: 42,
        listings: vec![JinSaleUiListing {
            listing_id: 42,
            price_qub_per_jin: "0.05200000".into(),
            total_jin: "1000000".into(),
            sold_jin: "900000".into(),
            remaining_jin: "100000".into(),
            remaining_units: 100_000 * JIN_UNITS_PER_COIN,
        }],
    }
}

#[test]
fn hf135_sale_gui_unloaded_empty_and_inactive_states_do_not_enable_buy() {
    assert!(jin_sale_buy_form_check(None, 42, "1", "0")
        .unwrap_err()
        .contains("Load current"));
    let mut empty = sale();
    empty.listings.clear();
    assert!(jin_sale_buy_form_check(Some(&empty), 42, "1", "0")
        .unwrap_err()
        .contains("Select an available"));
    let mut inactive = sale();
    inactive.active = false;
    assert!(jin_sale_buy_form_check(Some(&inactive), 42, "1", "0")
        .unwrap_err()
        .contains("opens at block #10720"));
}

#[test]
fn hf135_sale_gui_reserved_selection_and_sold_out_batches_do_not_enable_buy() {
    let snapshot = sale();
    for id in 43..85 {
        assert!(jin_sale_buy_form_check(Some(&snapshot), id, "1", "0").is_err());
    }
    assert!(jin_sale_buy_form_check(Some(&snapshot), 42, "1", "0").is_ok());
    let mut sold_out = snapshot;
    sold_out.listings[0].remaining_units = 0;
    assert!(jin_sale_buy_form_check(Some(&sold_out), 42, "1", "0")
        .unwrap_err()
        .contains("sold out"));
}

#[test]
fn hf135_sale_gui_limits_whole_amount_fee_and_remaining_stock_before_dispatch() {
    let mut snapshot = sale();
    for amount in ["", "0", "-1", "0.1", "1.000000000000000001", "NaN", "50001"] {
        assert!(
            jin_sale_buy_form_check(Some(&snapshot), 42, amount, "0.00001").is_err(),
            "{amount}"
        );
    }
    for fee in ["", "-1", "NaN", "0.000000001"] {
        assert!(
            jin_sale_buy_form_check(Some(&snapshot), 42, "1", fee).is_err(),
            "{fee}"
        );
    }
    assert!(jin_sale_buy_form_check(Some(&snapshot), 42, "50000", "0").is_ok());
    snapshot.listings[0].remaining_units = 3 * JIN_UNITS_PER_COIN;
    assert!(jin_sale_buy_form_check(Some(&snapshot), 42, "4", "0")
        .unwrap_err()
        .contains("remaining JIN"));
    assert!(jin_sale_buy_form_check(Some(&snapshot), 42, "3", "0.00001").is_ok());
}
