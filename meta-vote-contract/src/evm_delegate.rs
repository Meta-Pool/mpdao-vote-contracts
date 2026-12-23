use crate::*;
use near_sdk::{assert_one_yocto, near_bindgen, PromiseOrValue};

#[near_bindgen]
impl MetaVoteContract {
    // ************************
    // * Delegate EVM address *
    // ************************

    #[payable]
    /// New pre-delegations are refused. An entry already stored can still be
    /// confirmed or removed by the operator. There is no more mpDAO on Ethereum.
    pub fn pre_delegate_evm_address(&mut self, _evm_address: String, _signature: String) {
        require!(
            false,
            "EVM delegation is deprecated. New pre-delegations are not accepted."
        );
    }

    pub fn get_pre_delegate_evm_address(&self, evm_address: String) -> Option<&(String, String)> {
        self.evm_pre_delegation.get(&evm_address)
    }

    #[payable]
    pub fn operator_remove_pre_delegate_evm_address(&mut self, evm_address: String) {
        assert_one_yocto();
        self.assert_operator();
        self.evm_pre_delegation.remove(&evm_address);
    }

    #[payable]
    /// `expected_account_id` and `expected_signature` are the delegate and the signature the
    /// operator verified (off-chain). The pre-delegation can be overwritten by anyone between
    /// that check and this call, so it is only confirmed if it is still exactly that record.
    pub fn operator_confirm_delegated_evm_address(
        &mut self,
        evm_address: String,
        expected_account_id: String,
        expected_signature: String,
    ) {
        assert_one_yocto();
        self.assert_operator();
        if let Some(pre_delegation) = self.evm_pre_delegation.get(&evm_address) {
            assert!(
                pre_delegation.0 == expected_account_id,
                "Pre-delegation for {} belongs to {}, expected {}",
                evm_address,
                pre_delegation.0,
                expected_account_id
            );
            assert!(
                pre_delegation.1 == expected_signature,
                "Pre-delegation signature for {} is not the one that was verified",
                evm_address
            );
        }
        if let Some(pre_delegation) = self.evm_pre_delegation.remove(&evm_address) {
            let account_id = pre_delegation.0;
            let evm_signature = pre_delegation.1;
            if let Some(existing_delegation) = self.evm_delegation_signatures.get(&evm_address) {
                // this evm_address was already delegated
                if existing_delegation.0.eq(&account_id) {
                    // to the the same, nothing to do
                    // just removed the pre-delegation
                    return;
                } else {
                    // it was delegated to another near address, get the list of all delegations for that address
                    let mut previous_delegate_addresses =
                        self.evm_delegates.get(&existing_delegation.0).unwrap();
                    // remove evm_address from the previous account id list
                    previous_delegate_addresses.retain(|x| !x.eq(&evm_address));
                    // update the old delegate addresses list
                    if previous_delegate_addresses.len() == 0 {
                        self.evm_delegates.remove(&existing_delegation.0);
                    } else {
                        self.evm_delegates
                            .insert(&existing_delegation.0, &previous_delegate_addresses);
                    }
                }
            }
            // get current delegations for account_id
            let mut delegated_addresses = self.evm_delegates.get(&account_id).unwrap_or_default();
            // add this one
            delegated_addresses.push(evm_address.clone());
            // save
            self.evm_delegates.insert(&account_id, &delegated_addresses);
            // also save & keep the signature
            self.evm_delegation_signatures
                .insert(evm_address, (account_id, evm_signature));
        }
    }

    #[payable]
    pub fn delegated_claim_stnear(
        &mut self,
        evm_address: EvmAddress,
        amount: U128String,
    ) -> Promise {
        assert_one_yocto();
        // verify delegation and compose the pseudo near account
        let pseudo_account = self.verify_delegate(&evm_address);
        // claim
        self.claim_stnear_internal(
            &pseudo_account,
            &env::predecessor_account_id().clone(),
            amount.0,
        )

        // self.remove_claimable_stnear(&pseudo_account, amount.0);
        // // transfer to delegate
        // self.transfer_claimable_stnear_to_receiver(
        //     &pseudo_account,
        //     &env::predecessor_account_id().into(),
        //     amount.0,
        // )
    }

    #[payable]
    pub fn delegated_claim_and_bond_mpdao(
        &mut self,
        evm_address: EvmAddress,
        amount: U128String,
        locking_period: u16,
    ) {
        assert_one_yocto();
        // verify delegation and compose the pseudo near account
        let pseudo_account = self.verify_delegate(&evm_address);
        self.claim_and_bond_internal(
            &pseudo_account,
            &env::predecessor_account_id().to_string(),
            amount.0,
            locking_period,
        );
    }

    #[payable]
    pub fn delegated_claim_unlocked_mpdao(
        &mut self,
        evm_address: EvmAddress,
        amount: U128String,
        optional_unbond_days: Option<u16>,
    ) -> PromiseOrValue<u128> {
        assert_one_yocto();
        // verify delegation and compose the pseudo near account
        let pseudo_account = self.verify_delegate(&evm_address);
        self.claim_unlocked_mpdao_internal(
            &pseudo_account,
            &env::predecessor_account_id(),
            amount.0,
            optional_unbond_days,
        )
    }

    // local fn: nothing left in the pseudo account that only its delegate can move
    fn assert_pseudo_account_is_empty(&self, evm_address: &EvmAddress) {
        let pseudo_account = utils::pseudo_near_address(evm_address);
        let voter = self.internal_get_voter(&pseudo_account);
        require!(
            voter.locking_positions.is_empty() && voter.vote_positions.is_empty(),
            "Remove the votes and have the mirrored locks realized before removing the delegation."
        );
        require!(
            self.claimable_stnear.get(&pseudo_account).unwrap_or_default() == 0
                && self.claimable_mpdao.get(&pseudo_account).unwrap_or_default() == 0
                && self.claimable_unlocked_mpdao.get(&pseudo_account).unwrap_or_default() == 0,
            "Claim the pending rewards before removing the delegation."
        );
    }

    // local fn: verify delegation and compose pseudo account
    fn verify_delegate(&self, evm_address: &EvmAddress) -> String {
        // get delegations for predecessor_account_id
        let delegations = self
            .evm_delegates
            .get(&env::predecessor_account_id().into())
            .unwrap_or_default();
        // make sure predecessor_account_id() is the delegate
        assert!(
            delegations.contains(&evm_address),
            "{} is not delegated to {}",
            &evm_address,
            &env::predecessor_account_id()
        );
        // compose the pseudo near account
        utils::pseudo_near_address(&evm_address)
    }

    pub fn vote_delegated(
        &mut self,
        evm_address: EvmAddress,
        voting_power: U128String,
        contract_address: ContractAddress,
        votable_object_id: VotableObjId,
    ) {
        // verify delegation and compose the pseudo near account
        let pseudo_account = self.verify_delegate(&evm_address);
        self.internal_vote(
            &pseudo_account,
            voting_power,
            contract_address,
            votable_object_id,
        )
    }

    pub fn unvote_delegated(
        &mut self,
        evm_address: EvmAddress,
        contract_address: ContractAddress,
        votable_object_id: VotableObjId,
    ) {
        // verify delegation and compose the pseudo near account
        let pseudo_account = self.verify_delegate(&evm_address);
        log!(
            "UNVOTE: delegate {} unvoted object {} at address {} as {}.",
            &env::predecessor_account_id(),
            &votable_object_id,
            contract_address.as_str(),
            pseudo_account
        );
        self.internal_unvote(
            &pseudo_account,
            &contract_address,
            &votable_object_id,
            false,
        )
    }

    #[payable]
    pub fn remove_delegated_evm_address(&mut self, evm_address: String) {
        assert_one_yocto();
        if let Some(existing_delegation) = self.evm_delegation_signatures.get(&evm_address) {
            let predecessor = env::predecessor_account_id().as_str().to_string();
            // this evm_address is delegated
            if existing_delegation.0.eq(&predecessor) {
                // New pre-delegations are refused, so this removal cannot be undone. The delegate
                // is the only account that can claim, unvote or realize for the pseudo account,
                // so anything still in it would be stuck for good.
                self.assert_pseudo_account_is_empty(&evm_address);
                // remove from signatures
                self.evm_delegation_signatures.remove(&evm_address);
                // remove from delegate's vector
                let mut delegated_addresses = self.evm_delegates.get(&predecessor).unwrap();
                // remove this one
                delegated_addresses.retain(|x| !x.eq(&evm_address));
                // save
                self.evm_delegates
                    .insert(&predecessor, &delegated_addresses);
            } else {
                panic!("note delegated to you");
            }
        } else {
            panic!("note delegated");
        }
    }

    // --------
    // view fns
    // --------

    /// get delegated evm addresses for a near account
    pub fn get_delegating_evm_addresses(&self, account_id: AccountId) -> Vec<EvmAddress> {
        self.evm_delegates
            .get(&account_id.into())
            .unwrap_or_default()
    }

    /// batch get all delegates
    /// get all registered near account delegates and their evm addresses
    pub fn get_delegates(&self, from_index: u32, limit: u32) -> Vec<(String, Vec<EvmAddress>)> {
        let keys = self.evm_delegates.keys_as_vector();
        let keys_len = keys.len() as u32;
        assert!(
            from_index < keys_len,
            "from_index >= keys_len, {} >= {}",
            from_index,
            keys_len
        );
        let after_last = std::cmp::min(from_index + limit, keys_len);

        let mut results = vec![];
        for index in from_index..after_last {
            let account_id = keys.get(index as u64).unwrap();
            let delegated_addresses = self.evm_delegates.get(&account_id).unwrap();
            results.push((account_id, delegated_addresses));
        }
        results
    }

    // return the delegate (near account) for an specific evm address or null
    pub fn get_delegate(&self, evm_address: EvmAddress) -> Option<String> {
        if let Some(delegation) = self.evm_delegation_signatures.get(&evm_address) {
            Some(delegation.0.to_string())
        } else {
            None
        }
    }

    /// returns [near_account, delegation_signature], e.g: ["alice.near”, ”xxxxxxxxxxxxxxxx”]
    /// for external verification of the validity of delegations
    /// The message to validate against the signature is: “delegate to alice.near”
    pub fn get_delegation_signature(&self, evm_address: String) -> &(String, String) {
        self.evm_delegation_signatures.get(&evm_address).unwrap()
    }
}
