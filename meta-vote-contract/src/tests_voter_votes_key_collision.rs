// get_vote_position_for_address() used to derive each (voter_id, contract_address) pair's
// storage-trie prefix from `format!("{}-{}", voter_id, contract_address)` before hashing. NEAR
// account ids are allowed to contain '-', so this is ambiguous: a '-' that lands inside
// contract_address instead of between the two fields can make a completely different
// (voter_id, contract_address) pair join to the identical string -- and therefore collide on
// the same underlying storage prefix, corrupting or commingling two unrelated voters' (or one
// voter's two different contracts') vote-position data.
//
// generate_composite_hash_id() closes this by hashing each field to a fixed-length digest
// first, so the two fields can never be re-split differently.
use crate::*;
use near_sdk::test_utils::VMContextBuilder;
use near_sdk::testing_env;

fn acct(name: &str) -> AccountId {
    name.parse().unwrap()
}

fn setup() {
    testing_env!(VMContextBuilder::new()
        .current_account_id(acct("metavote.near"))
        .predecessor_account_id(acct("metavote.near"))
        .build());
}

#[test]
fn old_delimiter_joined_formula_really_did_let_two_different_pairs_collide() {
    // reproduces the exact pre-fix construction (format! + single keccak256) for direct
    // comparison -- this is not hypothetical, these are real, independently valid inputs
    let old_formula = |voter_id: &str, contract_address: &str| -> near_sdk::CryptoHash {
        let joined = format!("{}-{}", voter_id, contract_address);
        near_sdk::env::keccak256_array(joined.as_bytes())
    };

    // victim: an account that happens to contain '-' voting on a contract whose name also
    // contains '-' -- both are ordinary, permitted NEAR-account-like strings
    let victim_hash = old_formula("bob-my", "dao-v2");
    // attacker: a different, entirely unrelated pair that nonetheless joins to the same string
    let attacker_hash = old_formula("bob", "my-dao-v2");

    assert_eq!(
        victim_hash, attacker_hash,
        "the unfixed delimiter-joined formula must collide for these two different pairs \
         (both join to \"bob-my-dao-v2\"), proving the storage-prefix collision is real"
    );
}

// Not asserted as a normal #[test]: actually driving two UnorderedMaps built from the same
// (colliding) prefix through near-sdk's storage layer does not just return the wrong data --
// near-sdk's UnorderedMap detects the resulting inconsistency itself and calls
// env::panic_str("The collection is an inconsistent state..."), which near-sdk's mock
// implements as a non-unwinding process abort (matching real on-chain contract-panic
// semantics). That is independent confirmation the collision is real and reaches all the way
// into the collection's own storage layout, but it means whichever call discovers it is not a
// case of silently reading someone else's data -- it is an unrecoverable panic for that
// transaction, i.e. a griefing/DoS vector on top of the data-corruption risk: anyone who
// registers an account name that happens to collide with an existing voter's (voter_id,
// contract_address) pair can permanently break that voter's ability to read or write their
// own vote-position map for that contract.
#[test]
#[ignore = "aborts the whole test process (non-unwinding panic) rather than failing a single \
            test -- see the comment above; run manually with --ignored to reproduce"]
fn old_formula_collision_reaches_into_the_collection_and_aborts_the_process() {
    setup();
    let old_formula = |voter_id: &str, contract_address: &str| -> near_sdk::CryptoHash {
        let joined = format!("{}-{}", voter_id, contract_address);
        near_sdk::env::keccak256_array(joined.as_bytes())
    };

    let victim_hash = old_formula("bob-my", "dao-v2");
    let mut victim_map: UnorderedMap<VotableObjId, u128> =
        UnorderedMap::new(StorageKey::VoterVotes { hash_id: victim_hash });
    victim_map.insert(&"proposal-1".to_string(), &12345u128);

    let attacker_hash = old_formula("bob", "my-dao-v2");
    let attacker_map: UnorderedMap<VotableObjId, u128> =
        UnorderedMap::new(StorageKey::VoterVotes { hash_id: attacker_hash });

    // this line is what aborts the process under the unfixed formula
    let _ = attacker_map.get(&"proposal-1".to_string());
}

#[test]
fn fixed_composite_hash_keeps_the_same_two_pairs_fully_isolated() {
    setup();
    let victim_hash = generate_composite_hash_id(&"bob-my".to_string(), &"dao-v2".to_string());
    let mut victim_map: UnorderedMap<VotableObjId, u128> =
        UnorderedMap::new(StorageKey::VoterVotes { hash_id: victim_hash });
    victim_map.insert(&"proposal-1".to_string(), &12345u128);

    let attacker_hash =
        generate_composite_hash_id(&"bob".to_string(), &"my-dao-v2".to_string());
    let attacker_map: UnorderedMap<VotableObjId, u128> =
        UnorderedMap::new(StorageKey::VoterVotes { hash_id: attacker_hash });

    assert_eq!(
        attacker_map.get(&"proposal-1".to_string()),
        None,
        "with the fix, the same two pairs must no longer share a storage prefix"
    );
    assert_eq!(attacker_map.len(), 0);
    assert_eq!(victim_map.len(), 1);
}

#[test]
fn get_vote_position_for_address_uses_the_fixed_composite_hash_end_to_end() {
    setup();
    let mut victim = Voter::new(&"bob-my".to_string());
    let mut victim_votes =
        victim.get_vote_position_for_address(&"bob-my".to_string(), &"dao-v2".to_string());
    victim_votes.insert(&"proposal-1".to_string(), &999u128);
    victim.vote_positions.insert(&"dao-v2".to_string(), &victim_votes);

    let attacker = Voter::new(&"bob".to_string());
    let attacker_votes =
        attacker.get_vote_position_for_address(&"bob".to_string(), &"my-dao-v2".to_string());

    assert_eq!(
        attacker_votes.get(&"proposal-1".to_string()),
        None,
        "a freshly looked-up vote-position map for an unrelated (voter_id, contract_address) \
         pair must not see another voter's votes"
    );
}
