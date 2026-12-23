use crate::*;
use near_sdk::json_types::U128;
use near_sdk::test_utils::VMContextBuilder;
use near_sdk::testing_env;

fn acct(name: &str) -> AccountId {
    name.parse().unwrap()
}

const T0: u64 = 10 * 24 * 3600 * 1_000_000_000;
const ETH: &str = "aabbccddeeff00112233445566778899aabbccdd";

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

fn store_pre_delegate(contract: &mut MetaVoteContract, account: &str, signature: &str) {
    contract
        .evm_pre_delegation
        .insert(ETH.to_string(), (account.to_string(), signature.to_string()));
}

#[test]
#[should_panic(expected = "EVM delegation is deprecated. New pre-delegations are not accepted.")]
fn new_pre_delegation_is_rejected() {
    let mut contract = new_contract();
    testing_env!(context("alice.near").attached_deposit(1).build());
    contract.pre_delegate_evm_address(ETH.to_string(), "sig".to_string());
}

#[test]
fn operator_confirms_expected_account() {
    let mut contract = new_contract();
    store_pre_delegate(&mut contract, "alice.near", "sig-alice.near");
    testing_env!(context("operator.near").attached_deposit(1).build());
    contract.operator_confirm_delegated_evm_address(ETH.to_string(), "alice.near".to_string(), "sig-alice.near".to_string());
    assert_eq!(
        contract.evm_delegates.get(&"alice.near".to_string()).unwrap(),
        vec![ETH.to_string()]
    );
}

#[test]
#[should_panic(expected = "belongs to mallory.near, expected alice.near")]
fn overwritten_pre_delegation_is_not_confirmed() {
    let mut contract = new_contract();
    store_pre_delegate(&mut contract, "alice.near", "sig-alice.near");
    // the entry was replaced after the operator verified alice's signature
    store_pre_delegate(&mut contract, "mallory.near", "sig-mallory.near");
    testing_env!(context("operator.near").attached_deposit(1).build());
    contract.operator_confirm_delegated_evm_address(
        ETH.to_string(),
        "alice.near".to_string(),
        "sig-alice.near".to_string(),
    );
}

#[test]
#[should_panic(expected = "is not the one that was verified")]
fn same_account_with_swapped_signature_is_not_confirmed() {
    let mut contract = new_contract();
    // the verified account's signature was replaced after the operator checked it
    store_pre_delegate(&mut contract, "alice.near", "invalid-sig");
    testing_env!(context("operator.near").attached_deposit(1).build());
    contract.operator_confirm_delegated_evm_address(
        ETH.to_string(),
        "alice.near".to_string(),
        "sig-alice.near".to_string(),
    );
}

fn confirmed_delegation() -> (MetaVoteContract, String) {
    let mut contract = new_contract();
    contract
        .evm_delegates
        .insert(&"alice.near".to_string(), &vec![ETH.to_string()]);
    contract
        .evm_delegation_signatures
        .insert(ETH.to_string(), ("alice.near".to_string(), "sig".to_string()));
    (contract, format!("{ETH}.evmp.near"))
}

#[test]
fn an_empty_pseudo_account_can_drop_its_delegation() {
    let (mut contract, _) = confirmed_delegation();
    testing_env!(context("alice.near").attached_deposit(1).build());
    contract.remove_delegated_evm_address(ETH.to_string());
    assert!(contract.get_delegate(ETH.to_string()).is_none());
}

#[test]
#[should_panic(expected = "Claim the pending rewards before removing the delegation.")]
fn delegation_with_unclaimed_rewards_cannot_be_removed() {
    let (mut contract, pseudo) = confirmed_delegation();
    contract.add_claimable_stnear(&pseudo, 1);
    testing_env!(context("alice.near").attached_deposit(1).build());
    contract.remove_delegated_evm_address(ETH.to_string());
}

#[test]
#[should_panic(expected = "Remove the votes and have the mirrored locks realized")]
fn delegation_with_mirrored_locks_cannot_be_removed() {
    let (mut contract, _) = confirmed_delegation();
    testing_env!(context("operator.near").build());
    contract.operator_mirror_lps(ETH.to_string(), vec![(30, U128(ONE_MPDAO))]);
    testing_env!(context("alice.near").attached_deposit(1).build());
    contract.remove_delegated_evm_address(ETH.to_string());
}
