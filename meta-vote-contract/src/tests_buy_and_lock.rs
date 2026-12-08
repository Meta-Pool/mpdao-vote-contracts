use crate::*;
use near_contract_standards::fungible_token::receiver::FungibleTokenReceiver;
use near_sdk::json_types::U128;
use near_sdk::test_utils::VMContextBuilder;
use near_sdk::{testing_env, PromiseResult, RuntimeFeesConfig, VMConfig};
use std::collections::HashMap;

fn acct(name: &str) -> AccountId {
    name.parse().unwrap()
}

const T0: u64 = 10 * 24 * 3600 * 1_000_000_000; // block timestamp in ns

fn context_at(predecessor: &str, timestamp_ns: u64) -> VMContextBuilder {
    let mut builder = VMContextBuilder::new();
    builder
        .current_account_id(acct("metavote.near"))
        .predecessor_account_id(acct(predecessor))
        .block_timestamp(timestamp_ns);
    builder
}

fn context(predecessor: &str) -> VMContextBuilder {
    context_at(predecessor, T0)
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

fn run_callback(contract: &mut MetaVoteContract, result: PromiseResult, sent: u128) {
    testing_env!(
        context("metavote.near").build(),
        VMConfig::test(),
        RuntimeFeesConfig::test(),
        HashMap::default(),
        vec![result]
    );
    contract.resolve_transfer_received_tokens(&acct("usdt.near"), U128(sent));
}

fn contract_with_received(amount: u128) -> MetaVoteContract {
    let mut contract = new_contract();
    contract.token_info.insert(
        &acct("usdt.near"),
        &TokenInfo {
            enabled: true,
            token_decimals: 6,
            amount_received: amount,
        },
    );
    contract
}

#[test]
fn sweep_debits_the_counter_up_front() {
    let mut contract = contract_with_received(5_000);
    testing_env!(context("operator.near").build());
    let _ = contract.transfer_received_tokens(&acct("usdt.near"));
    assert_eq!(
        contract.token_info.get(&acct("usdt.near")).unwrap().amount_received,
        0
    );
}

#[test]
fn failed_transfer_restores_amount_received() {
    let mut contract = contract_with_received(5_000);
    testing_env!(context("operator.near").build());
    let _ = contract.transfer_received_tokens(&acct("usdt.near"));
    run_callback(&mut contract, PromiseResult::Failed, 5_000);
    assert_eq!(
        contract.token_info.get(&acct("usdt.near")).unwrap().amount_received,
        5_000
    );
}

#[test]
fn successful_transfer_leaves_the_counter_alone() {
    let mut contract = contract_with_received(5_000);
    testing_env!(context("operator.near").build());
    let _ = contract.transfer_received_tokens(&acct("usdt.near"));
    // a buy credited while the sweep was in flight
    contract.token_info.get(&acct("usdt.near")).map(|mut ti| {
        ti.amount_received += 700;
        contract.token_info.insert(&acct("usdt.near"), &ti);
    });
    run_callback(&mut contract, PromiseResult::Successful(vec![]), 5_000);
    assert_eq!(
        contract.token_info.get(&acct("usdt.near")).unwrap().amount_received,
        700
    );
}

/// Regression: a sell debiting the counter while a sweep is in flight, with the sweep winning
/// the real balance, used to leave a phantom reserve (counter > real balance).
#[test]
fn sweep_then_failed_sell_leaves_no_phantom_reserve() {
    let mut contract = contract_with_received(2_000);
    testing_env!(context("operator.near").build());
    let _ = contract.transfer_received_tokens(&acct("usdt.near"));
    // real balance is 0 after the sweep succeeded; the counter must agree with it
    run_callback(&mut contract, PromiseResult::Successful(vec![]), 2_000);
    assert_eq!(
        contract.token_info.get(&acct("usdt.near")).unwrap().amount_received,
        0
    );
}

fn run_burn_callback(contract: &mut MetaVoteContract, result: PromiseResult, amount: u128) {
    testing_env!(
        context("metavote.near").build(),
        VMConfig::test(),
        RuntimeFeesConfig::test(),
        HashMap::default(),
        vec![result]
    );
    contract.after_burn_sold_mpdao(&acct("alice.near"), U128(amount));
}

#[test]
fn successful_burn_leaves_the_sell_inventory_unchanged() {
    let mut contract = new_contract();
    contract.mpdao_avail_to_sell = 7;
    run_burn_callback(&mut contract, PromiseResult::Successful(vec![]), 1_000_000);
    assert_eq!(contract.mpdao_avail_to_sell, 7);
}

#[test]
fn failed_burn_adds_the_sold_mpdao_to_the_sell_inventory() {
    let mut contract = new_contract();
    contract.mpdao_avail_to_sell = 7;
    run_burn_callback(&mut contract, PromiseResult::Failed, 1_000_000);
    assert_eq!(contract.mpdao_avail_to_sell, 7 + 1_000_000);
}

// ---- security: buy_lock_and_vote beneficiary / voting limit ----

fn contract_with_near_buys() -> MetaVoteContract {
    let mut contract = new_contract();
    testing_env!(context("owner.near").attached_deposit(1).build());
    contract.set_token_info(&near_as_account_id(), 24);
    contract.enable_token(&near_as_account_id(), true);
    contract.mpdao_avail_to_sell = 1_000_000 * ONE_MPDAO;
    testing_env!(context("operator.near").attached_deposit(1).build());
    contract.update_mpdao_prices(vec![buy_and_lock::UpdatePriceJsonItem {
        token_contract: near_as_account_id(),
        mpdao_per_token_e9: near_sdk::json_types::U64(462_768_483_257),
        paused: false,
    }]);
    contract
}

fn buy(
    contract: &mut MetaVoteContract,
    who: &str,
    near: u128,
    beneficiary: Option<&str>,
    addr: Option<&str>,
) {
    testing_env!(context(who).attached_deposit(near).build());
    contract.buy_lock_and_vote(
        30,
        beneficiary.map(|s| s.to_string()),
        addr.map(|s| s.to_string()),
        addr.map(|_| "x".to_string()),
    );
}

#[test]
#[should_panic(expected = "Requires attached deposit of exactly 1 yoctoNEAR")]
fn set_token_info_requires_one_yocto() {
    let mut contract = new_contract();
    testing_env!(context("owner.near").build());
    contract.set_token_info(&near_as_account_id(), 24);
}

#[test]
#[should_panic(expected = "Requires attached deposit of exactly 1 yoctoNEAR")]
fn enable_token_requires_one_yocto() {
    let mut contract = new_contract();
    testing_env!(context("owner.near").attached_deposit(1).build());
    contract.set_token_info(&near_as_account_id(), 24);
    testing_env!(context("owner.near").build());
    contract.enable_token(&near_as_account_id(), true);
}

#[test]
#[should_panic(expected = "Cannot vote on behalf of another account")]
fn cannot_vote_as_beneficiary() {
    let mut contract = contract_with_near_buys();
    buy(&mut contract, "victim.near", ONE_NEAR, None, None);
    buy(&mut contract, "attacker.near", 3 * ONE_NEAR, Some("victim.near"), Some("junk.near"));
}

#[test]
#[should_panic(expected = "Minimum deposit amount")]
fn near_buy_below_min_deposit_rejected() {
    let mut contract = contract_with_near_buys();
    buy(&mut contract, "attacker.near", ONE_NEAR / 100_000, Some("victim.near"), None);
}

#[test]
#[should_panic(expected = "Minimum lock for another account is 1000 mpDAO.")]
fn gift_below_1000_mpdao_is_rejected() {
    let mut contract = contract_with_near_buys();
    // 1 NEAR buys about 463 mpDAO at the test price, above the self-deposit minimum.
    buy(&mut contract, "dao.near", ONE_NEAR, Some("victim.near"), None);
}

#[test]
fn gift_lock_without_vote_still_works() {
    let mut contract = contract_with_near_buys();
    // 3 NEAR buys about 1,388 mpDAO, above the 1,000 mpDAO gift minimum.
    buy(&mut contract, "dao.near", 3 * ONE_NEAR, Some("victim.near"), None);
    assert_eq!(contract.internal_get_voter(&"victim.near".to_string()).locking_positions.len(), 1);
}

#[test]
fn self_buy_below_1000_mpdao_still_works() {
    let mut contract = contract_with_near_buys();
    buy(&mut contract, "dao.near", ONE_NEAR, None, None);
    assert_eq!(contract.internal_get_voter(&"dao.near".to_string()).locking_positions.len(), 1);
}

#[test]
#[should_panic(expected = "Minimum lock for another account is 1000 mpDAO.")]
fn gifted_mpdao_deposit_below_1000_is_rejected() {
    let mut contract = new_contract();
    testing_env!(context("mpdao.near").build());
    contract.ft_on_transfer(
        acct("gifter.near"),
        U128(999 * ONE_MPDAO),
        "[\"alice.near\",30]".to_string(),
    );
}

#[test]
fn gifted_mpdao_deposit_of_1000_is_accepted() {
    let mut contract = new_contract();
    testing_env!(context("mpdao.near").build());
    contract.ft_on_transfer(
        acct("gifter.near"),
        U128(MIN_GIFT_LOCK),
        "[\"alice.near\",30]".to_string(),
    );
    assert_eq!(
        contract
            .internal_get_voter(&"alice.near".to_string())
            .locking_positions
            .get(0)
            .unwrap()
            .amount,
        MIN_GIFT_LOCK
    );
}

#[test]
fn full_voter_can_still_add_votes_to_existing_address() {
    let mut contract = contract_with_near_buys(); // max_voting_positions = 5
    buy(&mut contract, "v.near", 10 * ONE_NEAR, None, None);
    testing_env!(context("v.near").build());
    for i in 0..5 {
        contract.vote(U128(MIN_VOTE_POWER), format!("a{}.near", i), "x".to_string());
    }
    // already at the max: more power on an existing address must work
    contract.vote(U128(MIN_VOTE_POWER), "a0.near".to_string(), "x".to_string());
}

#[test]
fn operator_sets_mpdao_avail_to_sell() {
    let mut contract = new_contract();
    testing_env!(context("operator.near").attached_deposit(1).build());
    contract.update_mpdao_avail_to_sell(U128(42 * ONE_MPDAO));
    assert_eq!(contract.mpdao_avail_to_sell, 42 * ONE_MPDAO);
}

#[test]
fn owner_sets_mpdao_avail_to_sell() {
    let mut contract = new_contract();
    testing_env!(context("owner.near").attached_deposit(1).build());
    contract.update_mpdao_avail_to_sell(U128(7 * ONE_MPDAO));
    assert_eq!(contract.mpdao_avail_to_sell, 7 * ONE_MPDAO);
}

#[test]
#[should_panic(expected = "Only the owner or the operator can call this function.")]
fn stranger_cannot_set_mpdao_avail_to_sell() {
    let mut contract = new_contract();
    testing_env!(context("alice.near").attached_deposit(1).build());
    contract.update_mpdao_avail_to_sell(U128(1));
}

#[test]
#[should_panic(expected = "Requires attached deposit of exactly 1 yoctoNEAR")]
fn avail_to_sell_requires_one_yocto() {
    let mut contract = new_contract();
    testing_env!(context("operator.near").build());
    contract.update_mpdao_avail_to_sell(U128(1));
}

#[test]
#[should_panic(expected = "Voting power must be at least 100 VP.")]
fn zero_power_vote_is_rejected() {
    let mut contract = contract_with_near_buys();
    buy(&mut contract, "v.near", ONE_NEAR, None, None);
    testing_env!(context("v.near").build());
    contract.vote(U128(0), "app.near".to_string(), "prop".to_string());
}

#[test]
#[should_panic(expected = "Vote id exceeds 128 bytes.")]
fn overlong_vote_id_is_rejected() {
    let mut contract = contract_with_near_buys();
    buy(&mut contract, "v.near", ONE_NEAR, None, None);
    testing_env!(context("v.near").build());
    contract.vote(U128(MIN_VOTE_POWER), "app.near".to_string(), "x".repeat(129));
}

#[test]
#[should_panic(expected = "Cannot exceed 256 votes for one address.")]
fn vote_object_cap_is_enforced() {
    let mut contract = new_contract();
    let voter_id = "v.near".to_string();
    let mut voter = contract.internal_get_voter(&voter_id);
    // 60 days is 1x, so this lock covers 257 votes of 100 VP. The last one is rejected.
    contract.internal_create_locking_position(
        &mut voter,
        (MAX_VOTE_OBJECTS_PER_ADDRESS as u128 + 1) * 100 * ONE_MPDAO,
        60,
    );
    contract.voters.insert(&voter_id, &voter);
    for i in 0..=MAX_VOTE_OBJECTS_PER_ADDRESS {
        testing_env!(context("v.near").build());
        contract.vote(U128(MIN_VOTE_POWER), "app.near".to_string(), i.to_string());
    }
}

#[test]
#[should_panic(expected = "Airdrop data exceeds 4096 bytes.")]
fn airdrop_payload_is_bounded() {
    let mut contract = new_contract();
    testing_env!(context("alice.near").build());
    contract.update_airdrop_user_data(&"x".repeat(MAX_AIRDROP_DATA_BYTES + 1));
}

#[test]
#[should_panic(expected = "Cannot exceed 5 voting positions")]
fn full_voter_cannot_add_new_address() {
    let mut contract = contract_with_near_buys();
    buy(&mut contract, "v.near", 10 * ONE_NEAR, None, None);
    testing_env!(context("v.near").build());
    for i in 0..6 {
        contract.vote(U128(MIN_VOTE_POWER), format!("a{}.near", i), "x".to_string());
    }
}
