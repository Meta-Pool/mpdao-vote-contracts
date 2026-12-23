use crate::constants::*;
use crate::interface::*;
use mpip::{Mpip, MpipJSON, MpipState};
use near_sdk::borsh::{self, BorshDeserialize, BorshSerialize};
use near_sdk::collections::unordered_map::UnorderedMap;
use near_sdk::json_types::U128;
use near_sdk::json_types::U64;
use near_sdk::{
    env, log, near_bindgen, require, AccountId, Balance, PanicOnDefault, Promise, PromiseResult,
};
use types::*;
use utils::get_current_epoch_millis;
use vote::{Vote, VoteJson, VoteType};
use vote_counting::{ProposalVote, ProposalVoteJson};
use voter::{Voter, VoterJson};

mod constants;
mod interface;
mod internal;
mod mpip;
mod types;
mod utils;
mod vote;
mod vote_counting;
mod voter;
#[cfg(test)]
mod tests_mpip;

#[near_bindgen]
#[derive(BorshDeserialize, BorshSerialize, PanicOnDefault)]
pub struct MpipContract {
    pub admin_id: AccountId,
    pub operator_id: AccountId,
    pub meta_token_contract_address: ContractAddress,
    pub meta_vote_contract_address: ContractAddress,
    pub proposals: UnorderedMap<MpipId, Mpip>,
    pub votes: UnorderedMap<MpipId, ProposalVote>,
    pub voters: UnorderedMap<AccountId, Voter>,
    pub proposers: UnorderedMap<AccountId, Vec<MpipId>>,
    /// Duration of the voting period.
    pub voting_period: EpochMillis,

    /// Not in use.
    // // Delay in milliseconds between the proposal is Active (reviewed and accepted by manager)
    // // an the vote starts.
    // // This can be increased to leave time for users to buy voting power, or delegate it, before the voting of a proposal starts.
    // pub voting_delay_millis: EpochMillis,

    /// Parameters to allow an Account to create a new MPIP. (proposal threshold)
    pub min_meta_amount: Balance,
    pub min_st_near_amount: Balance,
    pub min_voting_power_amount: VotingPower,

    /// Cost of committing a new MPIP. Meta is burned. Near is for storage.
    pub mpip_cost_in_meta: Balance,
    pub mpip_storage_near: Balance,

    /// The creation of new MPIPs could be stopped.
    pub open_for_new_mpips: bool,

    /// Minimum number of $mpDAO circulating supply required for a governing body to approve a proposal.
    /// If a quorum is set to 50%, this means that 50% of all circulating $mpDAO need to vote yes for the proposal to pass.
    // Percent is denominated in basis points 100% equals 10_000 basis points.
    pub quorum_floor: BasisPoints,
}

#[near_bindgen]
impl MpipContract {
    #[init]
    pub fn new(
        admin_id: AccountId,
        operator_id: AccountId,
        meta_token_contract_address: ContractAddress,
        meta_vote_contract_address: ContractAddress,
        voting_period: U64,
        min_voting_power_amount: U128,
        mpip_storage_near: U128,
        quorum_floor: BasisPoints,
    ) -> Self {
        require!(!env::state_exists(), "The contract is already initialized");
        require!(
            quorum_floor <= ONE_HUNDRED,
            "Incorrect quorum basis points."
        );

        Self {
            admin_id,
            operator_id,
            meta_token_contract_address,
            meta_vote_contract_address,
            proposals: UnorderedMap::new(StorageKey::Mpips),
            voting_period: voting_period.0,
            // voting_delay_millis: 0,
            min_meta_amount: 0,
            min_st_near_amount: 0,
            min_voting_power_amount: min_voting_power_amount.0,
            mpip_cost_in_meta: 0,
            mpip_storage_near: mpip_storage_near.0,
            open_for_new_mpips: true,
            quorum_floor,
            votes: UnorderedMap::new(StorageKey::MpipVotes),
            voters: UnorderedMap::new(StorageKey::Voters),
            proposers: UnorderedMap::new(StorageKey::Proposers),
        }
    }

    // *********
    // * Admin *
    // *********

    /// Stop/Re-activate the submission of new MPIPs.
    pub fn update_open_for_new_mpips(&mut self, new_value: bool) {
        self.assert_only_admin();
        self.open_for_new_mpips = new_value;
    }

    /// Update the Operator role.
    pub fn update_operator_role(&mut self, new_value: AccountId) {
        self.assert_only_admin();
        self.operator_id = new_value;
    }

    /// Update the Admin role.
    pub fn update_admin_role(&mut self, new_value: AccountId) {
        self.assert_only_admin();
        self.admin_id = new_value;
    }

    pub fn pay_to_account(&mut self, amount: U128, to: AccountId) -> Promise {
        self.assert_only_admin();
        Promise::new(to).transfer(amount.0)
    }

    // ************
    // * Operator *
    // ************

    /// Update the voting period duration in milliseconds.
    pub fn update_voting_period(&mut self, new_value: U64) {
        self.assert_only_operator();
        self.voting_period = new_value.0;
    }

    /// Not in use.
    // /// Update the voting delay duration in milliseconds.
    // pub fn update_voting_delay(&mut self, new_value: EpochMillis) {
    //     self.assert_only_operator();
    //     self.voting_delay_millis = new_value;
    // }

    /// Update minimum Meta amount to submit a MPIP.
    pub fn update_min_meta_amount(&mut self, new_value: U128) {
        self.assert_only_operator();
        self.min_meta_amount = new_value.0;
    }

    /// Update minimum voting power to submit a MPIP (proposal threshold).
    pub fn update_min_voting_power_amount(&mut self, new_value: U128) {
        self.assert_only_operator();
        self.min_voting_power_amount = new_value.0;
    }

    /// Update the storage cost in Near to submit a MPIP.
    pub fn update_mpip_storage_near(&mut self, new_value: U128) {
        self.assert_only_operator();
        self.mpip_storage_near = new_value.0;
    }

    /// Update quorum floor: percent of all voting power need to vote yes for the proposal to pass.
    pub fn update_quorum_floor(&mut self, new_value: u16) {
        self.assert_only_operator();
        require!(new_value <= ONE_HUNDRED, "Incorrect quorum basis points.");

        self.quorum_floor = new_value;
    }

    // ************
    // *  *
    // ************

    pub fn start_voting_period(&mut self, mpip_id: MpipId) {
        self.assert_only_operator_or_creator(mpip_id);
        self.assert_proposal_is_active_or_draft(mpip_id);
        ext_metavote::ext(self.meta_vote_contract_address.clone())
            .with_static_gas(GAS_FOR_GET_VOTING_POWER)
            .with_attached_deposit(1)
            .get_total_voting_power()
            .then(
                Self::ext(env::current_account_id())
                    .with_static_gas(GAS_FOR_RESOLVE_VOTE)
                    .start_voting_period_callback(mpip_id),
            );
    }

    #[private]
    pub fn start_voting_period_callback(&mut self, mpip_id: MpipId) {
        let total_voting_power = self.internal_get_total_voting_power_from_promise();
        // A zero total would snapshot a zero quorum and let a proposal pass with no votes
        require!(
            total_voting_power > 0,
            "total voting power is zero, cannot start the voting period"
        );
        let mut proposal = self.internal_get_proposal(&mpip_id);
        let now = get_current_epoch_millis();
        proposal.vote_start_timestamp = Some(now);
        proposal.vote_end_timestamp = Some(now + self.voting_period);
        proposal.draft = false;
        proposal.v_power_quorum_to_reach = Some(self.internal_get_quorum(total_voting_power));
        self.proposals.insert(&mpip_id, &proposal);
    }

    // *********
    // * Proposal creators functions *
    // *********

    #[payable]
    pub fn create_proposal(
        &mut self,
        title: String,
        short_description: String,
        body: String,
        data: String,
        extra: String,
    ) {
        self.assert_open_for_new_mpips();
        Self::assert_proposal_fields_len(&title, &short_description, &body, &data, &extra);
        self.assert_proposal_storage_is_covered();
        ext_metavote::ext(self.meta_vote_contract_address.clone())
            .with_static_gas(GAS_FOR_GET_VOTING_POWER)
            .with_attached_deposit(1)
            .get_mpip_voting_power(env::predecessor_account_id())
            .then(
                Self::ext(env::current_account_id())
                    .with_static_gas(GAS_FOR_RESOLVE_VOTE)
                    .create_proposal_callback(
                        env::predecessor_account_id(),
                        U128(env::attached_deposit()),
                        title,
                        short_description,
                        body,
                        data,
                        extra,
                    ),
            );
    }

    /// Returns the new proposal id, or `None` if the proposal was not created
    /// (Meta Vote unavailable or voting power below the threshold). In that case the
    /// whole deposit attached to `create_proposal` is refunded to the creator.
    #[private]
    pub fn create_proposal_callback(
        &mut self,
        creator_id: AccountId,
        deposit: U128,
        title: String,
        short_description: String,
        body: String,
        data: String,
        extra: String,
    ) -> Option<MpipId> {
        let total_v_power = match env::promise_result(0) {
            PromiseResult::Successful(result) => {
                near_sdk::serde_json::from_slice::<U128>(&result).ok().map(|v| v.0)
            }
            _ => None,
        };
        match total_v_power {
            Some(v_power) if self.internal_check_proposal_threshold(v_power) => {
                let id = self.proposals.len() as MpipId;
                self.internal_create_proposal(
                    id, creator_id, title, short_description, body, data, extra,
                );
                Some(id)
            }
            _ => {
                log!(
                    "Proposal not created for {}. Refunding {} yoctoNEAR",
                    creator_id,
                    deposit.0
                );
                if deposit.0 > 0 {
                    Promise::new(creator_id).transfer(deposit.0);
                }
                None
            }
        }
    }

    pub fn cancel_proposal(&mut self, mpip_id: MpipId) {
        self.assert_only_operator_or_creator(mpip_id);
        self.assert_proposal_is_active_or_draft(mpip_id);
        let mut proposal = self.internal_get_proposal(&mpip_id);
        proposal.canceled = true;
        self.proposals.insert(&mpip_id, &proposal);
    }

    pub fn update_proposal(
        &mut self,
        mpip_id: MpipId,
        title: String,
        short_description: String,
        body: String,
        data: String,
        extra: String,
    ) {
        self.assert_only_creator(mpip_id);
        self.assert_proposal_is_active_or_draft(mpip_id);
        Self::assert_proposal_fields_len(&title, &short_description, &body, &data, &extra);
        let mut proposal = self.internal_get_proposal(&mpip_id);
        proposal.title = title;
        proposal.short_description = short_description;
        proposal.body = body;
        proposal.data = data;
        proposal.extra = extra;
        self.proposals.insert(&mpip_id, &proposal);
    }

    pub fn update_meta_vote_contract_address(&mut self, new_meta_vote_contract_address: AccountId) {
        self.assert_only_admin();
        self.meta_vote_contract_address = new_meta_vote_contract_address;
    }

    pub fn get_my_proposals(&self, proposer_id: AccountId) -> Vec<MpipId> {
        self.internal_get_proposer(proposer_id)
    }

    // *********
    // * View functions *
    // *********

    /// Check proposal threshold:
    /// if account has the minimum Voting Power to participate in Governance.
    pub fn check_proposal_threshold(&self, voting_power: U128) -> bool {
        self.internal_check_proposal_threshold(voting_power.0)
    }

    pub fn get_mpip_storage_near(&self) -> U128 {
        U128::from(self.mpip_storage_near)
    }

    pub fn get_proposal_votes(&self, mpip_id: MpipId) -> ProposalVoteJson {
        let proposal_vote = self.internal_get_proposal_vote(mpip_id);
        proposal_vote.to_json()
    }

    pub fn get_quorum_reached(&self, mpip_id: MpipId) -> bool {
        self.assert_only_operator();

        self.internal_is_quorum_reached(mpip_id)
    }

    pub fn get_proposal_vote_succeeded(&self, mpip_id: MpipId) -> bool {
        let proposal_vote = self.internal_get_proposal_vote(mpip_id);
        proposal_vote.for_votes > proposal_vote.against_votes
    }

    pub fn get_proposal_state(&self, mpip_id: MpipId) -> MpipState {
        self.internal_get_proposal_state(mpip_id)
    }

    pub fn get_proposal(&self, mpip_id: MpipId) -> MpipJSON {
        let proposal = self.internal_get_proposal(&mpip_id);
        proposal.to_json()
    }

    pub fn get_proposals(&self, from_index: u32, limit: u32) -> Option<Vec<MpipJSON>> {
        let mut result = Vec::<MpipJSON>::new();

        let keys = self.proposals.keys_as_vector();
        let mpips_len = keys.len() as u64;
        let start = from_index as u64;
        let limit = limit as u64;

        if start >= mpips_len {
            return None;
        }
        for index in start..std::cmp::min(start + limit, mpips_len) {
            let mpip_id = keys.get(index).unwrap();
            let proposal = self.proposals.get(&mpip_id).unwrap();
            result.push(proposal.to_json());
        }
        Some(result)
    }

    pub fn get_user_proposals_ids(&self, proposer_id: AccountId) -> Vec<MpipId> {
        self.proposers.get(&proposer_id).unwrap_or(Vec::new())
    }

    pub fn get_last_proposal_id(&self) -> Option<MpipId> {
        if self.proposals.len() > 0 {
            Some(self.proposals.len() as MpipId - 1)
        } else {
            None
        }
    }

    pub fn get_quorum_floor(&self) -> BasisPoints {
        self.quorum_floor
    }

    pub fn get_proposal_threshold(&self) -> U128 {
        U128::from(self.min_voting_power_amount)
    }

    pub fn get_total_voters(&self) -> String {
        self.voters.len().to_string()
    }

    pub fn get_proposal_is_active_or_draft(&self, mpip_id: MpipId) -> bool {
        self.internal_proposal_is_active_or_draft(mpip_id)
    }

    // *********
    // * VOTER FUNCTIONS *
    // *********
    pub fn vote_proposal_vp_limit(
        &mut self,
        mpip_id: MpipId,
        vote: VoteType,
        vp_limit: U128,
        memo: String,
    ) {
        self.vote_proposal_internal(mpip_id, vote, vp_limit.0, memo);
    }

    pub fn vote_proposal(&mut self, mpip_id: MpipId, vote: VoteType, memo: String) {
        self.vote_proposal_internal(mpip_id, vote, 0, memo);
    }

    pub(crate) fn vote_proposal_internal(
        &mut self,
        mpip_id: MpipId,
        vote: VoteType,
        limit_vp: u128,
        memo: String,
    ) {
        Self::assert_memo_len(&memo);
        self.assert_proposal_is_on_voting(&mpip_id);
        self.assert_has_not_voted(mpip_id, env::predecessor_account_id());
        ext_metavote::ext(self.meta_vote_contract_address.clone())
            .with_static_gas(GAS_FOR_GET_VOTING_POWER)
            .with_attached_deposit(1)
            .get_mpip_voting_power(env::predecessor_account_id())
            .then(
                Self::ext(env::current_account_id())
                    .with_static_gas(GAS_FOR_RESOLVE_VOTE)
                    .vote_proposal_callback(
                        mpip_id.clone(),
                        env::predecessor_account_id(),
                        vote,
                        U128(limit_vp),
                        memo,
                    ),
            );
    }

    #[private]
    pub fn vote_proposal_callback(
        &mut self,
        mpip_id: MpipId,
        voter_id: AccountId,
        vote_type: VoteType,
        limit_vp: U128,
        memo: String,
    ) {
        // Re-validate here: the checks in vote_proposal_internal ran in an earlier receipt, so
        // two concurrent vote transactions can both pass them and would add the voter's
        // power to the tally twice. This callback runs sequentially, so this check is atomic
        // with the write below.
        self.assert_proposal_is_on_voting(&mpip_id);
        self.assert_has_not_voted(mpip_id, voter_id.clone());
        let total_v_power = self.internal_get_user_total_voting_power_from_promise();
        let mut voter = self.internal_get_voter(&voter_id);
        assert!(
            total_v_power > 0,
            "Not enough voting power to vote! You have {}",
            total_v_power
        );
        let vote_v_power = if limit_vp.0 > 0 && total_v_power >= limit_vp.0 {
            limit_vp.0
        } else {
            total_v_power
        };

        let mut proposal_vote = self.internal_get_proposal_vote(mpip_id);
        let vote = Vote::new(
            mpip_id.clone(),
            vote_type.clone(),
            vote_v_power.clone(),
            memo.clone(),
        );

        proposal_vote
            .has_voted
            .insert(&voter_id.clone(), &vote.clone());
        match vote_type {
            VoteType::For => {
                proposal_vote.for_votes += vote_v_power;
            }
            VoteType::Against => {
                proposal_vote.against_votes += vote_v_power;
            }
            VoteType::Abstain => {
                proposal_vote.abstain_votes += vote_v_power;
            }
        }
        self.votes.insert(&mpip_id.clone(), &proposal_vote);
        voter.votes.insert(&mpip_id.clone(), &vote.clone());
        self.voters.insert(&voter_id.clone(), &voter);
    }

    pub fn remove_vote_proposal(&mut self, mpip_id: MpipId) {
        let voter_id = env::predecessor_account_id();
        self.assert_proposal_is_on_voting(&mpip_id);
        self.assert_has_voted(mpip_id, voter_id.clone());
        let mut proposal_vote = self.internal_get_proposal_vote(mpip_id);
        let user_vote = proposal_vote.has_voted.get(&voter_id).unwrap();
        let mut voter = self.internal_get_voter(&voter_id);

        match user_vote.vote_type {
            VoteType::For => {
                proposal_vote.for_votes -= user_vote.voting_power;
            }
            VoteType::Against => {
                proposal_vote.against_votes -= user_vote.voting_power;
            }
            VoteType::Abstain => {
                proposal_vote.abstain_votes -= user_vote.voting_power;
            }
        }
        proposal_vote.has_voted.remove(&voter_id);
        self.votes.insert(&mpip_id, &proposal_vote);
        voter.votes.remove(&mpip_id);

        if voter.votes.is_empty() {
            self.voters.remove(&voter_id);
        } else {
            self.voters.insert(&voter_id, &voter);
        }
    }

    /// Re-read one voter's current MetaVote power and lower this vote if it fell.
    /// The recorded power is never raised. A bot calls this for a voter it already
    /// saw sell, so the tally is corrected before the ballot ends.
    pub fn adjust_vote_tally(&mut self, mpip_id: MpipId, voter_id: AccountId) {
        let proposal = self.internal_get_proposal(&mpip_id);
        require!(!proposal.executed, "Proposal is already executed");
        require!(!proposal.canceled, "Proposal is canceled");
        require!(
            !Self::internal_is_close_final(mpip_id),
            "The result of this proposal is final"
        );
        self.assert_has_voted(mpip_id, voter_id.clone());
        ext_metavote::ext(self.meta_vote_contract_address.clone())
            .with_static_gas(GAS_FOR_GET_VOTING_POWER)
            .with_attached_deposit(1)
            .get_mpip_voting_power(voter_id.clone())
            .then(
                Self::ext(env::current_account_id())
                    .with_static_gas(GAS_FOR_RESOLVE_VOTE)
                    .adjust_vote_tally_callback(mpip_id, voter_id),
            );
    }

    #[private]
    pub fn adjust_vote_tally_callback(&mut self, mpip_id: MpipId, voter_id: AccountId) {
        let current = self.internal_get_user_total_voting_power_from_promise();
        self.apply_lower_vote_power(mpip_id, &voter_id, current);
    }

    /// Lower one recorded vote to `current` MetaVote power. Never raises it.
    fn apply_lower_vote_power(&mut self, mpip_id: MpipId, voter_id: &AccountId, current: u128) {
        let proposal = self.internal_get_proposal(&mpip_id);
        if proposal.executed || proposal.canceled || !self.internal_has_voted(&mpip_id, voter_id) {
            return;
        }
        if Self::internal_is_close_final(mpip_id) {
            return;
        }
        let mut proposal_vote = self.internal_get_proposal_vote(mpip_id);
        let mut user_vote = proposal_vote.has_voted.get(voter_id).unwrap();
        if current >= user_vote.voting_power {
            return;
        }
        let delta = user_vote.voting_power - current;
        match user_vote.vote_type {
            VoteType::For => proposal_vote.for_votes -= delta,
            VoteType::Against => proposal_vote.against_votes -= delta,
            VoteType::Abstain => proposal_vote.abstain_votes -= delta,
        }
        user_vote.voting_power = current;
        proposal_vote.has_voted.insert(voter_id, &user_vote);
        self.votes.insert(&mpip_id, &proposal_vote);
        let mut voter = self.internal_get_voter(voter_id);
        voter.votes.insert(&mpip_id, &user_vote);
        self.voters.insert(voter_id, &voter);
        log!(
            "Adjusted {} vote on proposal {} down by {} to {}",
            voter_id,
            mpip_id,
            delta,
            current
        );
    }

    pub fn has_voted(&self, voter_id: AccountId, mpip_id: MpipId) -> bool {
        self.internal_has_voted(&mpip_id, &voter_id)
    }

    pub fn get_my_vote(&self, voter_id: VoterId, mpip_id: MpipId) -> Option<VoteJson> {
        let has_voted = self.internal_has_voted(&mpip_id, &voter_id);
        match has_voted {
            true => Some(
                self.internal_get_voter_vote(&mpip_id, &voter_id)
                    .to_json(voter_id),
            ),
            false => None,
        }
    }

    pub fn get_voter(&self, voter_id: VoterId) -> VoterJson {
        let voter = self.internal_get_voter(&voter_id);
        voter.to_json(voter_id)
    }

    // *********
    // * BOT FUNCTIONS *
    // *********

    /// After the ballot ends, re-read each voter's current MetaVote power, lower any
    /// vote that dropped, then mark the proposal executed if quorum still holds
    /// and for votes exceed against votes.
    /// One call covers `RECONCILE_BATCH` voters. The contract remembers how far it got, so
    /// calling this again continues with the next batch. Attach at least 130 Tgas.
    /// The last batch decides the result once: executed, or rejected for good.
    pub fn process_voting_status(&mut self, mpip_id: MpipId) {
        self.assert_only_operator();
        self.internal_reconcile_and_close(mpip_id);
    }

    /// Same as `process_voting_status`, for callers that pass the index from the log.
    /// `from_index` has to be the next voter to reconcile, so no batch can be skipped.
    pub fn process_voting_status_from(&mut self, mpip_id: MpipId, from_index: u64) {
        self.assert_only_operator();
        let next = self.get_close_next_index(mpip_id);
        require!(
            next == Some(from_index),
            format!("from_index {} is not the next voter to reconcile: {:?}", from_index, next)
        );
        self.internal_reconcile_and_close(mpip_id);
    }

    /// Index of the next voter the close has to reconcile. `None` once the result is final.
    pub fn get_close_next_index(&self, mpip_id: MpipId) -> Option<u64> {
        match Self::internal_read_close_progress(mpip_id) {
            CLOSE_FINAL => None,
            next => Some(next),
        }
    }

    fn internal_reconcile_and_close(&mut self, mpip_id: MpipId) {
        let proposal = self.internal_get_proposal(&mpip_id);
        if proposal.executed || proposal.canceled || proposal.draft {
            return;
        }
        let end = match proposal.vote_end_timestamp {
            Some(end) => end,
            None => return,
        };
        // `<=` because a vote is still accepted in the millisecond the ballot ends
        if get_current_epoch_millis() <= end {
            return;
        }
        let from_index = match self.get_close_next_index(mpip_id) {
            Some(next) => next,
            None => {
                log!("The result of proposal {} is final", mpip_id);
                return;
            }
        };
        let proposal_vote = self.internal_get_proposal_vote(mpip_id);
        let keys = proposal_vote.has_voted.keys_as_vector();
        let len = keys.len();
        if len == 0 {
            self.close_proposal_if_quorum(mpip_id);
            Self::internal_write_close_progress(mpip_id, CLOSE_FINAL);
            return;
        }
        require!(from_index < len, "from_index is past the last voter");
        let batch_end = std::cmp::min(len, from_index + RECONCILE_BATCH);
        let mut voter_ids = Vec::with_capacity((batch_end - from_index) as usize);
        let mut reads: Option<Promise> = None;
        for index in from_index..batch_end {
            let voter_id = keys.get(index).expect("voter key");
            let read = ext_metavote::ext(self.meta_vote_contract_address.clone())
                .with_static_gas(GAS_FOR_GET_VOTING_POWER)
                .with_attached_deposit(1)
                .get_mpip_voting_power(voter_id.clone());
            reads = Some(match reads {
                Some(prev) => prev.and(read),
                None => read,
            });
            voter_ids.push(voter_id);
        }
        reads.unwrap().then(
            Self::ext(env::current_account_id())
                .with_static_gas(GAS_FOR_RECONCILE_CALLBACK)
                .reconcile_votes_for_close_callback(mpip_id, voter_ids, batch_end),
        );
    }

    #[private]
    pub fn reconcile_votes_for_close_callback(
        &mut self,
        mpip_id: MpipId,
        voter_ids: Vec<AccountId>,
        next_index: u64,
    ) {
        require!(
            env::promise_results_count() == voter_ids.len() as u64,
            "Missing MetaVote results"
        );
        // Two calls can be in flight for the same batch. The first one to come back moves the
        // progress; the other one is for a batch that is already done.
        let from_index = next_index - voter_ids.len() as u64;
        if self.get_close_next_index(mpip_id) != Some(from_index) {
            log!("Batch before index {} was already reconciled", next_index);
            return;
        }
        for (index, voter_id) in voter_ids.iter().enumerate() {
            let current = match env::promise_result(index as u64) {
                PromiseResult::Successful(result) => {
                    near_sdk::serde_json::from_slice::<U128>(&result)
                        .expect("Bad voting power")
                        .0
                }
                PromiseResult::Failed => env::panic_str("Meta Vote is not available!"),
                PromiseResult::NotReady => unreachable!(),
            };
            self.apply_lower_vote_power(mpip_id, voter_id, current);
        }
        let total = self.internal_get_proposal_vote(mpip_id).has_voted.len();
        if next_index >= total {
            self.close_proposal_if_quorum(mpip_id);
            // Final for a rejection too. Closing again later would re-read voting power that
            // changed after the ballot, and against votes that went away could turn a
            // rejected proposal into an executed one.
            Self::internal_write_close_progress(mpip_id, CLOSE_FINAL);
        } else {
            Self::internal_write_close_progress(mpip_id, next_index);
            log!(
                "Reconciled votes before index {}. Call process_voting_status_from({}, {}) to continue.",
                next_index,
                mpip_id,
                next_index
            );
        }
    }

    fn close_proposal_if_quorum(&mut self, mpip_id: MpipId) {
        let mut proposal = self.internal_get_proposal(&mpip_id);
        if proposal.executed || proposal.canceled {
            return;
        }
        if !self.internal_is_quorum_reached(mpip_id) {
            log!("Proposal {} quorum not reached after reconcile", mpip_id);
            return;
        }
        if !self.get_proposal_vote_succeeded(mpip_id) {
            log!(
                "Proposal {} quorum reached but for did not exceed against",
                mpip_id
            );
            return;
        }
        proposal.executed = true;
        self.proposals.insert(&mpip_id, &proposal);
        log!("Proposal {} executed", mpip_id);
    }
}
