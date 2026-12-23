use crate::*;
use near_sdk::json_types::U128;
use near_sdk::test_utils::VMContextBuilder;
use near_sdk::{testing_env, Gas};

const APP: &str = "metastaking.app";

fn acct(name: &str) -> AccountId {
    name.parse().unwrap()
}

fn context() {
    testing_env!(VMContextBuilder::new()
        .current_account_id(acct("metavote.near"))
        .predecessor_account_id(acct("owner.near"))
        .prepaid_gas(Gas(300_000_000_000_000))
        .build());
}

fn contract_with_votes(count: u32) -> MetaVoteContract {
    context();
    let mut contract = MetaVoteContract::new(
        acct("owner.near"),
        acct("operator.near"),
        30,
        300,
        U128(ONE_MPDAO),
        5,
        5,
        acct("mpdao.near"),
        acct("stnear.near"),
        U128(0),
        "prev.near".to_string(),
    );
    for i in 0..count {
        // reset the mocked gas counter, the setup is not what is being tested
        context();
        // descending power, so sorting by votes reverses the storage order
        contract.internal_increase_total_votes(
            u128::from(count - i),
            &APP.to_string(),
            &format!("v{:05}", i),
        );
    }
    context();
    contract
}

fn ids(page: Vec<(String, U128)>) -> Vec<String> {
    page.into_iter().map(|(id, _)| id).collect()
}

fn expected(range: std::ops::Range<u32>) -> Vec<String> {
    range.map(|i| format!("v{:05}", i)).collect()
}

#[test]
fn without_paging_arguments_the_whole_list_is_returned() {
    let contract = contract_with_votes(7);
    assert_eq!(
        ids(contract.get_votes_by_app(APP.into(), None, None)),
        expected(0..7)
    );
    assert_eq!(
        contract.get_votes_by_contract(APP.into(), None, None).len(),
        7
    );
}

#[test]
fn pages_cover_the_list_once() {
    let contract = contract_with_votes(7);
    let page = |from, limit| ids(contract.get_votes_by_app(APP.into(), Some(from), Some(limit)));
    assert_eq!(page(0, 3), expected(0..3));
    assert_eq!(page(3, 3), expected(3..6));
    assert_eq!(page(6, 3), expected(6..7));
}

#[test]
fn page_bounds() {
    let contract = contract_with_votes(7);
    let len = |from, limit| contract.get_votes_by_app(APP.into(), from, limit).len();
    assert_eq!(len(Some(7), Some(3)), 0);
    assert_eq!(len(Some(100), None), 0);
    assert_eq!(len(Some(5), None), 2);
    assert_eq!(len(None, Some(0)), 0);
    assert_eq!(len(Some(u32::MAX), Some(u32::MAX)), 0);
    assert!(contract
        .get_votes_by_contract("unknown".into(), Some(0), Some(10))
        .is_empty());
}

#[test]
fn by_contract_sorts_inside_the_page() {
    let contract = contract_with_votes(7);
    let page = contract.get_votes_by_contract(APP.into(), Some(2), Some(3));
    let got: Vec<(String, u128)> = page
        .into_iter()
        .map(|v| (v.id, v.current_votes.0))
        .collect();
    assert_eq!(
        got,
        vec![
            ("v00004".into(), 3),
            ("v00003".into(), 4),
            ("v00002".into(), 5)
        ]
    );
}

/// The mocked VM charges host calls (storage reads) only, which is what grows with the list.
#[test]
fn a_late_page_costs_about_the_same_as_the_first() {
    let contract = contract_with_votes(2_000);
    let gas_for = |from: u32| {
        context();
        let before = env::used_gas().0;
        assert_eq!(
            contract
                .get_votes_by_app(APP.into(), Some(from), Some(100))
                .len(),
            100
        );
        env::used_gas().0 - before
    };
    let first = gas_for(0);
    let last = gas_for(1_900);
    println!("gas for 100 entries: first page {first}, last page {last}");
    assert!(last < first + first / 10);
}
