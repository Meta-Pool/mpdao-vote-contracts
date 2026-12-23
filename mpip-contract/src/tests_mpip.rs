use crate::*;
use near_sdk::json_types::{U128, U64};
use near_sdk::test_utils::VMContextBuilder;
use near_sdk::{testing_env, PromiseResult, RuntimeFeesConfig, VMConfig};
use std::collections::HashMap;

const T0: u64 = 10 * 24 * 3600 * 1_000_000_000; // block timestamp in ns

fn acct(name: &str) -> AccountId {
    name.parse().unwrap()
}

fn builder(predecessor: &str) -> VMContextBuilder {
    let mut builder = VMContextBuilder::new();
    builder
        .current_account_id(acct("mpip.near"))
        .predecessor_account_id(acct(predecessor))
        .block_timestamp(T0);
    builder
}

fn new_contract() -> MpipContract {
    testing_env!(builder("admin.near").build());
    MpipContract::new(
        acct("admin.near"),
        acct("operator.near"),
        acct("meta.near"),
        acct("metavote.near"),
        U64(7 * 24 * 3600 * 1000),
        U128(1),
        U128(0),
        2500,
    )
}

fn contract_with_proposal() -> MpipContract {
    let mut contract = new_contract();
    contract.internal_create_proposal(
        0,
        acct("creator.near"),
        "title".to_string(),
        "short".to_string(),
        "body".to_string(),
        "data".to_string(),
        "extra".to_string(),
    );
    contract
}

/// runs a callback that reads one promise result holding a U128 (JSON string)
fn with_promise_result(value: &str) {
    with_promise_results(&[value]);
}

fn with_promise_results(values: &[&str]) {
    testing_env!(
        builder("mpip.near").build(),
        VMConfig::test(),
        RuntimeFeesConfig::test(),
        HashMap::default(),
        values
            .iter()
            .map(|value| PromiseResult::Successful(format!("\"{}\"", value).into_bytes()))
            .collect()
    );
}

#[test]
fn admin_check_uses_the_direct_caller() {
    let contract = new_contract();
    testing_env!(builder("admin.near").build());
    contract.assert_only_admin();
}

#[test]
#[should_panic(expected = "Only the admin can call this function.")]
fn admin_check_ignores_the_signer() {
    let contract = new_contract();
    // the admin signed the transaction, but a contract called us
    testing_env!(builder("attacker.near")
        .signer_account_id(acct("admin.near"))
        .build());
    contract.assert_only_admin();
}

#[test]
fn proposal_creator_is_the_proposer_not_the_callback_caller() {
    let contract = contract_with_proposal();
    assert_eq!(contract.internal_get_proposal(&0).creator_id, acct("creator.near"));
}

#[test]
#[should_panic(expected = "total voting power is zero")]
fn voting_period_cannot_start_with_zero_total_voting_power() {
    let mut contract = contract_with_proposal();
    with_promise_result("0");
    contract.start_voting_period_callback(0);
}

#[test]
fn voting_period_starts_with_voting_power() {
    let mut contract = contract_with_proposal();
    with_promise_result("1000");
    contract.start_voting_period_callback(0);
    assert_eq!(
        contract.internal_get_proposal(&0).v_power_quorum_to_reach,
        Some(250)
    );
}

#[test]
#[should_panic(expected = "Account has already voted")]
fn vote_callback_rejects_a_second_vote_from_the_same_voter() {
    let mut contract = contract_with_proposal();
    with_promise_result("1000");
    contract.start_voting_period_callback(0);

    with_promise_result("500");
    contract.vote_proposal_callback(0, acct("alice.near"), VoteType::For, U128(0), String::new());
    // a second vote transaction that passed the first-receipt check concurrently
    with_promise_result("500");
    contract.vote_proposal_callback(0, acct("alice.near"), VoteType::For, U128(0), String::new());
}

#[test]
fn vote_callback_counts_a_single_vote() {
    let mut contract = contract_with_proposal();
    with_promise_result("1000");
    contract.start_voting_period_callback(0);
    with_promise_result("500");
    contract.vote_proposal_callback(0, acct("alice.near"), VoteType::For, U128(0), String::new());
    assert_eq!(contract.internal_get_proposal_vote(0).for_votes, 500);
}

fn contract_with_alice_vote() -> MpipContract {
    let mut contract = contract_with_proposal();
    with_promise_result("1000");
    contract.start_voting_period_callback(0);
    with_promise_result("500");
    contract.vote_proposal_callback(0, acct("alice.near"), VoteType::For, U128(0), String::new());
    contract
}

#[test]
fn adjust_lowers_the_tally_when_the_voter_sold() {
    let mut contract = contract_with_alice_vote();
    with_promise_result("200");
    contract.adjust_vote_tally_callback(0, acct("alice.near"));
    assert_eq!(contract.internal_get_proposal_vote(0).for_votes, 200);
    assert_eq!(
        contract.internal_get_voter_vote(&0, &acct("alice.near")).voting_power,
        200
    );
}

#[test]
fn adjust_does_not_raise_the_tally_when_power_grew() {
    let mut contract = contract_with_alice_vote();
    with_promise_result("900");
    contract.adjust_vote_tally_callback(0, acct("alice.near"));
    assert_eq!(contract.internal_get_proposal_vote(0).for_votes, 500);
    assert_eq!(
        contract.internal_get_voter_vote(&0, &acct("alice.near")).voting_power,
        500
    );
}

fn after_the_ballot(predecessor: &str) {
    let end_ms = T0 / 1_000_000 + 7 * 24 * 3600 * 1000;
    testing_env!(builder(predecessor)
        .block_timestamp((end_ms + 1) * 1_000_000)
        .build());
}

#[test]
fn close_lowers_a_sold_vote_and_does_not_execute_without_quorum() {
    let mut contract = contract_with_alice_vote();
    after_the_ballot("mpip.near");
    with_promise_result("0");
    contract.reconcile_votes_for_close_callback(0, vec![acct("alice.near")], 1);
    assert_eq!(contract.internal_get_proposal_vote(0).for_votes, 0);
    assert!(!contract.internal_get_proposal(&0).executed);
}

#[test]
fn close_does_not_execute_when_abstain_meets_quorum_and_for_loses() {
    let mut contract = contract_with_proposal();
    with_promise_result("1000");
    contract.start_voting_period_callback(0);
    with_promise_result("100");
    contract.vote_proposal_callback(0, acct("alice.near"), VoteType::For, U128(0), String::new());
    with_promise_result("200");
    contract.vote_proposal_callback(0, acct("bob.near"), VoteType::Against, U128(0), String::new());
    with_promise_result("200");
    contract.vote_proposal_callback(0, acct("carol.near"), VoteType::Abstain, U128(0), String::new());
    after_the_ballot("mpip.near");
    with_promise_results(&["100", "200", "200"]);
    contract.reconcile_votes_for_close_callback(
        0,
        vec![acct("alice.near"), acct("bob.near"), acct("carol.near")],
        3,
    );
    let vote = contract.internal_get_proposal_vote(0);
    assert_eq!(vote.for_votes, 100);
    assert_eq!(vote.against_votes, 200);
    assert_eq!(vote.abstain_votes, 200);
    assert!(!contract.internal_get_proposal(&0).executed);
    after_the_ballot("mpip.near");
    assert!(matches!(
        contract.get_proposal_state(0),
        MpipState::Rejected
    ));
}

#[test]
fn close_executes_when_the_voter_still_has_the_recorded_power() {
    let mut contract = contract_with_alice_vote();
    after_the_ballot("mpip.near");
    with_promise_result("500");
    contract.reconcile_votes_for_close_callback(0, vec![acct("alice.near")], 1);
    assert!(contract.internal_get_proposal(&0).executed);
    assert_eq!(contract.internal_get_proposal_vote(0).for_votes, 500);
}

#[test]
fn close_waits_for_the_next_batch_before_executing() {
    let mut contract = contract_with_alice_vote();
    with_promise_result("400");
    contract.vote_proposal_callback(0, acct("bob.near"), VoteType::For, U128(0), String::new());
    after_the_ballot("mpip.near");
    with_promise_result("500");
    contract.reconcile_votes_for_close_callback(0, vec![acct("alice.near")], 1);
    assert!(!contract.internal_get_proposal(&0).executed);
}

#[test]
fn close_reads_metavote_after_the_ballot_ends() {
    let mut contract = contract_with_alice_vote();
    after_the_ballot("operator.near");
    contract.process_voting_status(0);
    let receipts = near_sdk::test_utils::get_created_receipts();
    match &receipts[0].actions[0] {
        near_sdk::mock::VmAction::FunctionCall { function_name, args, .. } => {
            assert_eq!(function_name, "get_mpip_voting_power");
            let args = String::from_utf8(args.clone()).unwrap();
            assert!(args.contains("alice.near"), "{}", args);
        }
        other => panic!("unexpected action {:?}", other),
    }
    assert!(!contract.internal_get_proposal(&0).executed);
}

#[test]
fn close_does_nothing_while_the_ballot_is_open() {
    let mut contract = contract_with_alice_vote();
    testing_env!(builder("operator.near").build());
    contract.process_voting_status(0);
    assert!(near_sdk::test_utils::get_created_receipts().is_empty());
    assert!(!contract.internal_get_proposal(&0).executed);
}

#[test]
fn adjust_reads_the_voters_current_power_from_metavote() {
    let mut contract = contract_with_alice_vote();
    testing_env!(builder("bot.near").build());
    contract.adjust_vote_tally(0, acct("alice.near"));
    let receipts = near_sdk::test_utils::get_created_receipts();
    let first = &receipts[0];
    assert_eq!(first.receiver_id, acct("metavote.near"));
    match &first.actions[0] {
        near_sdk::mock::VmAction::FunctionCall { function_name, args, .. } => {
            assert_eq!(function_name, "get_mpip_voting_power");
            let args = String::from_utf8(args.clone()).unwrap();
            assert!(args.contains("alice.near"), "{}", args);
        }
        other => panic!("unexpected action {:?}", other),
    }
}

#[test]
#[should_panic(expected = "body is too long")]
fn update_proposal_rejects_oversized_body() {
    let mut contract = contract_with_proposal();
    testing_env!(builder("creator.near").build());
    contract.update_proposal(
        0,
        "t".to_string(),
        "s".to_string(),
        "x".repeat(MAX_BODY_LEN + 1),
        "d".to_string(),
        "e".to_string(),
    );
}

#[test]
#[should_panic(expected = "title is too long")]
fn create_proposal_rejects_oversized_title() {
    let mut contract = new_contract();
    testing_env!(builder("creator.near").attached_deposit(10).build());
    contract.create_proposal(
        "x".repeat(MAX_TITLE_LEN + 1),
        "s".to_string(),
        "b".to_string(),
        "d".to_string(),
        "e".to_string(),
    );
}

#[test]
#[should_panic(expected = "memo is too long")]
fn vote_rejects_oversized_memo() {
    let mut contract = contract_with_proposal();
    testing_env!(builder("voter.near").build());
    contract.vote_proposal(0, VoteType::Against, "x".repeat(MAX_MEMO_LEN + 1));
}

#[test]
fn update_proposal_accepts_max_sized_fields() {
    let mut contract = contract_with_proposal();
    testing_env!(builder("creator.near").build());
    contract.update_proposal(
        0,
        "x".repeat(MAX_TITLE_LEN),
        "s".to_string(),
        "x".repeat(MAX_BODY_LEN),
        "d".to_string(),
        "e".to_string(),
    );
}

fn run_create_callback(contract: &mut MpipContract, result: PromiseResult) -> Option<MpipId> {
    testing_env!(
        builder("mpip.near").build(),
        VMConfig::test(),
        RuntimeFeesConfig::test(),
        HashMap::default(),
        vec![result]
    );
    contract.create_proposal_callback(
        acct("creator.near"),
        U128(5),
        "t".to_string(),
        "s".to_string(),
        "b".to_string(),
        "d".to_string(),
        "e".to_string(),
    )
}

#[test]
fn create_proposal_callback_creates_when_threshold_is_met() {
    let mut contract = new_contract();
    let id = run_create_callback(
        &mut contract,
        PromiseResult::Successful("\"1000000\"".to_string().into_bytes()),
    );
    assert_eq!(id, Some(0));
    assert_eq!(contract.proposals.len(), 1);
    assert!(near_sdk::test_utils::get_created_receipts().is_empty());
}

#[test]
fn create_proposal_callback_refunds_when_below_threshold() {
    let mut contract = new_contract();
    contract.min_voting_power_amount = 1_000;
    let id = run_create_callback(
        &mut contract,
        PromiseResult::Successful("\"999\"".to_string().into_bytes()),
    );
    assert_eq!(id, None);
    assert_eq!(contract.proposals.len(), 0);
    let receipts = near_sdk::test_utils::get_created_receipts();
    assert_eq!(receipts.len(), 1);
    assert_eq!(receipts[0].receiver_id, acct("creator.near"));
}

#[test]
fn create_proposal_callback_refunds_when_meta_vote_fails() {
    let mut contract = new_contract();
    let id = run_create_callback(&mut contract, PromiseResult::Failed);
    assert_eq!(id, None);
    assert_eq!(near_sdk::test_utils::get_created_receipts().len(), 1);
}

/// alice votes for with 500, then bob votes with `bob_vote` and 400
fn contract_with_two_votes(bob_vote: VoteType) -> MpipContract {
    let mut contract = contract_with_alice_vote();
    with_promise_result("400");
    contract.vote_proposal_callback(0, acct("bob.near"), bob_vote, U128(0), String::new());
    contract
}

#[test]
#[should_panic(expected = "is not the next voter to reconcile")]
fn close_cannot_skip_a_batch() {
    let mut contract = contract_with_two_votes(VoteType::For);
    after_the_ballot("operator.near");
    // alice (index 0) sold; starting at bob would leave her full power in the tally
    contract.process_voting_status_from(0, 1);
}

#[test]
fn close_continues_where_the_last_batch_ended() {
    let mut contract = contract_with_two_votes(VoteType::For);
    after_the_ballot("mpip.near");
    with_promise_result("0");
    contract.reconcile_votes_for_close_callback(0, vec![acct("alice.near")], 1);
    assert_eq!(contract.get_close_next_index(0), Some(1));

    after_the_ballot("operator.near");
    contract.process_voting_status(0);
    let receipts = near_sdk::test_utils::get_created_receipts();
    match &receipts[0].actions[0] {
        near_sdk::mock::VmAction::FunctionCall { args, .. } => {
            assert!(String::from_utf8(args.clone()).unwrap().contains("bob.near"));
        }
        other => panic!("unexpected action {:?}", other),
    }
}

#[test]
fn a_rejected_proposal_cannot_be_executed_by_closing_it_again() {
    let mut contract = contract_with_two_votes(VoteType::Against);
    // the ballot is lost 300 to 400
    with_promise_result("300");
    contract.adjust_vote_tally_callback(0, acct("alice.near"));
    after_the_ballot("mpip.near");
    with_promise_results(&["300", "400"]);
    contract.reconcile_votes_for_close_callback(0, vec![acct("alice.near"), acct("bob.near")], 2);
    assert!(!contract.internal_get_proposal(&0).executed);

    // bob unlocks weeks later; neither a new close nor an adjust may change the result
    with_promise_results(&["300", "0"]);
    contract.reconcile_votes_for_close_callback(0, vec![acct("alice.near"), acct("bob.near")], 2);
    with_promise_result("0");
    contract.adjust_vote_tally_callback(0, acct("bob.near"));
    assert!(!contract.internal_get_proposal(&0).executed);
    assert_eq!(contract.internal_get_proposal_vote(0).against_votes, 400);
    after_the_ballot("operator.near");
    contract.process_voting_status(0);
    assert!(near_sdk::test_utils::get_created_receipts().is_empty());
    assert!(matches!(contract.get_proposal_state(0), MpipState::Rejected));
}

#[test]
fn a_repeated_batch_does_not_move_the_progress() {
    let mut contract = contract_with_two_votes(VoteType::For);
    after_the_ballot("mpip.near");
    with_promise_result("500");
    contract.reconcile_votes_for_close_callback(0, vec![acct("alice.near")], 1);
    with_promise_result("500");
    contract.reconcile_votes_for_close_callback(0, vec![acct("alice.near")], 1);
    assert_eq!(contract.get_close_next_index(0), Some(1));
    assert!(!contract.internal_get_proposal(&0).executed);
}
