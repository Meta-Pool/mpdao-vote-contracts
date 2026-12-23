use crate::*;
use near_contract_standards::fungible_token::receiver::FungibleTokenReceiver;
use near_sdk::json_types::U128;
use near_sdk::test_utils::VMContextBuilder;
use near_sdk::testing_env;

fn acct(name: &str) -> AccountId {
    name.parse().unwrap()
}

const E20: u128 = 100_000_000_000_000_000_000;
const T0: u64 = 10 * 24 * 3600 * 1_000_000_000;

fn context(predecessor: &str) -> VMContextBuilder {
    let mut builder = VMContextBuilder::new();
    builder
        .current_account_id(acct("metavote.near"))
        .predecessor_account_id(acct(predecessor))
        .block_timestamp(T0);
    builder
}

fn new_contract() -> MetaVoteContract {
    testing_env!(context("owner.near").build());
    MetaVoteContract::new(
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
    )
}

/// Reproduces the reported storage-exhaustion DoS: any caller could send a tiny amount of
/// stNEAR with a `for-claims:` msg naming an arbitrarily long, made-up "account" string.
/// ft_on_transfer takes no attached deposit, so nothing billed the caller for the storage
/// that key permanently consumes in claimable_stnear.
#[test]
#[should_panic(expected = "is not a valid NEAR account id")]
fn an_overlong_bogus_for_claims_key_is_rejected() {
    let mut contract = new_contract();
    testing_env!(context("stnear.near").build());
    let bogus_key = "x".repeat(2_000);
    let msg = format!(
        "for-claims:{{\"bpu\":10000,\"data\":[[\"{}\",1]]}}",
        bogus_key
    );
    contract.ft_on_transfer(acct("attacker.near"), U128(E20), msg);
}

/// Even a well-formed but non-existent account id is accepted today (it just can never be
/// claimed), but the entry count per call must still be bounded so one call cannot grow
/// the map without limit.
#[test]
#[should_panic(expected = "Cannot distribute to more than")]
fn too_many_entries_in_one_for_claims_call_is_rejected() {
    let mut contract = new_contract();
    testing_env!(context("stnear.near").build());
    let data: Vec<String> = (0..(MAX_FOR_CLAIMS_ENTRIES + 1))
        .map(|i| format!("[\"acct{}.near\",1]", i))
        .collect();
    let msg = format!(
        "for-claims:{{\"bpu\":10000,\"data\":[{}]}}",
        data.join(",")
    );
    contract.ft_on_transfer(
        acct("attacker.near"),
        U128(E20 * (MAX_FOR_CLAIMS_ENTRIES as u128 + 1)),
        msg,
    );
}

/// A legitimate batch distribution to real account ids, at or under the cap, still works.
#[test]
fn a_normal_for_claims_batch_to_real_accounts_still_works() {
    let mut contract = new_contract();
    testing_env!(context("stnear.near").build());
    let msg = "for-claims:{\"bpu\":10000,\"data\":[[\"alice.near\",1],[\"bob.near\",2]]}".to_string();
    contract.ft_on_transfer(acct("dao.near"), U128(3 * E20), msg);
    assert_eq!(
        contract.get_claimable_stnear(&"alice.near".to_string()).0,
        E20
    );
    assert_eq!(
        contract.get_claimable_stnear(&"bob.near".to_string()).0,
        2 * E20
    );
}

/// Mirrored Ethereum holders are paid under `{eth address}.evmp.near`, and a checksummed
/// address has uppercase letters. One of them in a batch must not reject the whole transfer.
#[test]
fn a_batch_with_a_checksummed_evm_pseudo_account_is_accepted() {
    let mut contract = new_contract();
    testing_env!(context("stnear.near").build());
    let plain = "f1552d1d7CD279A7B766F431c5FaC49A2fb6e361.evmp.near".to_string();
    let prefixed = "0x0B438De1DCa9FBa6D14F17c1F0969ECc73C8186F.evmp.near".to_string();
    let msg = format!(
        "for-claims:{{\"bpu\":10000,\"data\":[[\"alice.near\",1],[\"{plain}\",2],[\"{prefixed}\",3]]}}"
    );
    contract.ft_on_transfer(acct("dao.near"), U128(6 * E20), msg);
    assert_eq!(contract.get_claimable_stnear(&plain).0, 2 * E20);
    assert_eq!(contract.get_claimable_stnear(&prefixed).0, 3 * E20);
}

#[test]
fn only_a_40_digit_hex_address_counts_as_a_pseudo_account() {
    assert!(!utils::is_pseudo_near_address("Alice.evmp.near"));
    assert!(!utils::is_pseudo_near_address(&format!("{}.evmp.near", "A".repeat(2_000))));
    assert!(!utils::is_pseudo_near_address(&format!("{}.near", "A".repeat(40))));
}
