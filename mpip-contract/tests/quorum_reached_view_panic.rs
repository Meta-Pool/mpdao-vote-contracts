// get_quorum_reached takes `&self`, so NEAR always dispatches it as a view call -- which has
// no real signer: predecessor_account_id() reads back as the contract's own account, never a
// real caller's. The assert_only_operator() check that used to run first compares
// predecessor_account_id() against the admin/operator ids, which it can therefore never
// equal, so every call -- including the operator's own -- panicked with "Only the operator or
// admin can call this function." before ever reaching the real logic.
use mpip_contract::MpipContract;
use near_sdk::json_types::{U128, U64};
use near_sdk::test_utils::VMContextBuilder;
use near_sdk::testing_env;

fn setup() -> MpipContract {
    testing_env!(VMContextBuilder::new()
        .current_account_id("mpip.near".parse().unwrap())
        .predecessor_account_id("mpip.near".parse().unwrap()) // view-call semantics: predecessor == current
        .build());
    MpipContract::new(
        "admin.near".parse().unwrap(),
        "operator.near".parse().unwrap(),
        "meta-token.near".parse().unwrap(),
        "meta-vote.near".parse().unwrap(),
        U64(1_000_000_000),
        U128(1),
        U128(1),
        1000,
    )
}

#[test]
#[should_panic(expected = "MPIP Id does not exist")]
fn get_quorum_reached_no_longer_panics_on_the_operator_check_under_view_call_semantics() {
    let mp = setup();
    // predecessor is the contract's own account here, exactly as a real view call sees it --
    // not operator.near or admin.near. Before the fix this panicked with "Only the operator
    // or admin can call this function." Now it reaches the real lookup and panics only
    // because mpip 0 was never created in this test -- proving the operator gate is gone.
    let _ = mp.get_quorum_reached(0);
}
