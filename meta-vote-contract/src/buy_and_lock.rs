use crate::*;
use near_contract_standards::fungible_token::core::ext_ft_core;
use near_sdk::json_types::{U128, U64};
use near_sdk::serde::{Deserialize, Serialize};
use near_sdk::{assert_one_yocto, near_bindgen, Promise, PromiseResult};

/// for a given token: store amount received and enable/disable in contract's state
#[near_bindgen]
#[derive(BorshSerialize, BorshDeserialize, Debug, Serialize, Deserialize)]
#[serde(crate = "near_sdk::serde")]
pub struct TokenInfo {
    pub enabled: bool,         // if token can be used to buy mpDAO
    pub token_decimals: u8,    // e.g. 24 for NEAR, 18 for ETH, 6 for USDT/USDC
    pub amount_received: u128, // amount of tokens received
}
impl TokenInfo {
    pub fn compute_mpdao_amount(&self, token_amount: u128, price: &MpdaoPrice) -> u128 {
        price.assert_valid_price();
        // mpdao_per_token_e9 is in e9, token_amount is in token_decimals, result is in e6 (mpdao has 6 decimals)
        let mpdao_amount = proportional(
            token_amount,
            price.mpdao_per_token_e9 as u128,
            // 9 decimals has the price, 6 has mpdao
            10u128.pow((self.token_decimals + 9 - 6) as u32),
        );
        assert!(mpdao_amount > 0);
        mpdao_amount
    }
}

/// Store price info in contract's state for a given token
#[near_bindgen]
#[derive(BorshSerialize, BorshDeserialize, Debug, Serialize, Deserialize)]
#[serde(crate = "near_sdk::serde")]
pub struct MpdaoPrice {
    pub mpdao_per_token_e9: u64, // price in mpDAO with 6 decimals, e.g. 1000000 = 1 mpDAO per token
    pub updated_at_ms: u64,      // price last updated timestamp in milliseconds
    pub paused: bool, // if true, buying with this token is paused -- used when price is too volatile
}
impl MpdaoPrice {
    pub fn is_fresh(&self) -> bool {
        env::block_timestamp_ms() < self.updated_at_ms + 20 * MINUTES_IN_MS
    }

    pub fn assert_valid_price(&self) {
        require!(self.is_fresh(), "price is stale");
        require!(!self.paused, "buying with this token is paused");
    }
}

/// items to receive in batch update
#[near_bindgen]
#[derive(Debug, Serialize, Deserialize)]
#[serde(crate = "near_sdk::serde")]
pub struct UpdatePriceJsonItem {
    pub token_contract: AccountId,
    pub mpdao_per_token_e9: U64,
    pub paused: bool,
}

/// this struct can be sent in msg of ft_transfer_call
/// in order to buy & lock [and vote]
#[near_bindgen]
#[derive(Debug, Serialize, Deserialize)]
#[serde(crate = "near_sdk::serde")]
pub struct ReceiveTokenOptions {
    pub days: u16,
    pub beneficiary: Option<String>, // if buy & lock for others
    pub contract_address: Option<ContractAddress>, // if buy, lock & vote
    pub votable_object_id: Option<VotableObjId>, // if buy, lock & vote
}

// internal struct to pass token and amount
pub struct TokenAndAmount {
    pub token: AccountId,
    pub amount: u128,
}

#[near_bindgen]
impl MetaVoteContract {
    // ************************************************************************
    // * Buy & Lock [and vote] mpDAO with other tokens (USDT, USDC, stNEAR)
    // * Sell received tokens to owner
    // ************************************************************************

    /// configure a token that can be used to buy mpDAO
    /// token_decimals: e.g. 24 for NEAR, 18 for ETH, 6 for USDT/USDC
    /// token is disabled by default
    #[payable]
    pub fn set_token_info(&mut self, token_address: &AccountId, token_decimals: u8) {
        assert_one_yocto();
        self.assert_only_owner();
        // sanity check token_decimals >= 3
        require!(
            token_decimals >= 3,
            "token_decimals should be greater than or equal to 3"
        );
        let amount_received = {
            if let Some(existent) = self.token_info.get(token_address) {
                require!(
                    existent.amount_received == 0 || existent.token_decimals == token_decimals,
                    "token_decimals cannot be changed if amount_received > 0"
                );
                existent.amount_received
            } else {
                // first setup
                0
            }
        };
        self.token_info.insert(
            token_address,
            &TokenInfo {
                enabled: false,
                token_decimals,
                amount_received,
            },
        );
    }

    /// enable/disable a token that can be used to buy mpDAO
    #[payable]
    pub fn enable_token(&mut self, token_address: &AccountId, enabled: bool) {
        assert_one_yocto();
        self.assert_only_owner();
        if let Some(mut token_info) = self.token_info.get(token_address) {
            token_info.enabled = enabled;
            self.token_info.insert(token_address, &token_info);
        } else {
            env::panic_str("Token not found");
        }
    }

    /// get all token addresses configured
    pub fn get_token_info_keys(&self) -> Vec<AccountId> {
        self.token_info.keys().collect()
    }
    /// get token info and price for a given token address
    pub fn get_token_info(&self, token_address: &AccountId) -> Option<TokenInfo> {
        self.token_info.get(token_address)
    }
    /// get all price info for all tokens configured
    pub fn get_all_token_info(&self) -> Vec<(AccountId, TokenInfo)> {
        self.token_info.to_vec()
    }
    /// get current price for a given token address
    pub fn get_token_price(&self, token_address: &AccountId) -> Option<MpdaoPrice> {
        self.mpdao_prices.get(token_address)
    }
    /// get all price info for all tokens configured
    pub fn get_all_token_prices(&self) -> Vec<(AccountId, MpdaoPrice)> {
        self.mpdao_prices.to_vec()
    }

    /// delete all price info, effectively stopping all buys
    #[payable]
    pub fn delete_all_token_prices(&mut self) {
        assert_one_yocto();
        self.assert_operator();
        self.mpdao_prices.clear();
    }
    /// batch update prices for tokens configured
    #[payable]
    pub fn update_mpdao_prices(&mut self, prices: Vec<UpdatePriceJsonItem>) {
        assert_one_yocto();
        self.assert_operator();
        for price in prices {
            // sanity check price > 0
            require!(
                price.mpdao_per_token_e9.0 > 0,
                "mpdao_per_token_e9 should be greater than 0"
            );
            // sanity check token is setup
            let token_info = self.token_info.get(&price.token_contract);
            require!(
                token_info.is_some(),
                format!("token {} is not setup", price.token_contract.as_str())
            );
            self.mpdao_prices.insert(
                &price.token_contract,
                &MpdaoPrice {
                    mpdao_per_token_e9: price.mpdao_per_token_e9.0,
                    updated_at_ms: env::block_timestamp_ms(),
                    paused: price.paused,
                },
            );
            // Buys keep this raw price. Sells keep a 7-day median that can fall
            // immediately and can rise at most 10% from the previous accepted day.
            // The operator should price mpDAO from the mpDAO/stNEAR pool.
            if crate::sell_position::is_usdt_token(&price.token_contract) {
                self.record_usdt_sell_observation(price.mpdao_per_token_e9.0);
            }
        }
    }

    /// Buy & Lock [and vote] mpDAO with NEAR
    /// if no contract_address or votable_object_id, is just buy & lock
    #[payable]
    pub fn buy_lock_and_vote(
        &mut self,
        days: u16,
        beneficiary: Option<String>,
        contract_address: Option<ContractAddress>,
        votable_object_id: Option<VotableObjId>,
    ) {
        let options = ReceiveTokenOptions {
            days,
            beneficiary,
            contract_address,
            votable_object_id,
        };
        self.receive_sell_lock_and_vote(
            env::predecessor_account_id(),
            TokenAndAmount {
                token: near_as_account_id(),
                amount: env::attached_deposit(),
            },
            options,
        )
    }

    /// buy & lock [and vote] with other tokens
    /// receiving tokens from ft_transfer_call
    pub(crate) fn internal_ft_token_received(
        &mut self,
        sender_id: AccountId,
        token_and_amount: TokenAndAmount,
        msg: String,
    ) {
        assert!(
            // it is not possible, but let's close this route anyway
            token_and_amount.token != near_as_account_id(),
            "impossible: invalid ft: near"
        );

        // `ft_transfer_call` with msg "fund-reserve" adds USDT to the sell reserve
        // and does not buy mpDAO. A plain ft_transfer does not reach this function.
        if msg == crate::constants::FUND_USDT_RESERVE_MSG {
            self.credit_usdt_reserve(&sender_id, &token_and_amount.token, token_and_amount.amount);
            return;
        }

        let options: ReceiveTokenOptions = near_sdk::serde_json::from_str(&msg)
            .unwrap_or_else(|_| env::panic_str("Invalid msg format. Must be JSON."));

        self.receive_sell_lock_and_vote(sender_id, token_and_amount, options)
    }

    // call after receiving payment
    fn receive_sell_lock_and_vote(
        &mut self,
        sender_id: AccountId,
        token_and_amount: TokenAndAmount,
        options: ReceiveTokenOptions,
    ) {
        require!(
            token_and_amount.amount > 0,
            "Amount of tokens sent must be greater than 0"
        );
        // token is setup & enabled?
        let token_info = self.token_info.get(&token_and_amount.token);
        require!(token_info.is_some(), "Token not found");
        let mut token_info = token_info.unwrap();
        require!(token_info.enabled, "Token not enabled");

        // find price for token
        let price = self.mpdao_prices.get(&token_and_amount.token);
        require!(price.is_some(), " Price for token not found");
        let price = price.unwrap();

        // compute how much mpDAO to give for token_and_amount
        let mpdao_amount = token_info.compute_mpdao_amount(token_and_amount.amount, &price);
        require!(mpdao_amount > 0, "mpDAO amount to buy is zero");
        // same minimum as the direct mpDAO deposit path
        self.assert_min_deposit_amount(mpdao_amount);
        // enough mpDAO to sell?
        require!(
            self.mpdao_avail_to_sell >= mpdao_amount,
            format!(
                "Not enough mpDAO available to sell {}, we have {}",
                mpdao_amount, self.mpdao_avail_to_sell
            )
        );
        // sold
        self.mpdao_avail_to_sell -= mpdao_amount;

        // update received amount for token
        token_info.amount_received += token_and_amount.amount;
        self.token_info.insert(&token_and_amount.token, &token_info);

        log!(
            "{} bought {} mpDAO with {} {}",
            sender_id,
            mpdao_amount,
            token_and_amount.amount,
            token_and_amount.token
        );

        self.lock_and_optionally_vote(sender_id, mpdao_amount, &options);
    }

    /// Lock mpdao_amount for the beneficiary (or sender) and optionally vote
    pub(crate) fn lock_and_optionally_vote(
        &mut self,
        sender_id: AccountId,
        mpdao_amount: u128,
        options: &ReceiveTokenOptions,
    ) {
        // lock for sender or others
        let voter_id = options.beneficiary.clone().unwrap_or(sender_id.to_string());
        self.assert_min_gift_lock(sender_id.as_str(), &voter_id, mpdao_amount);
        let mut voter = self.internal_get_voter(&voter_id);
        self.deposit_locking_position(mpdao_amount, options.days, &voter_id, &mut voter);

        log!(
            "{} locked {} mpDAO {} days",
            voter_id,
            mpdao_amount,
            options.days
        );

        // if it is also a vote command, vote
        if let (Some(contract_address), Some(votable_object_id)) = (
            options.contract_address.clone(),
            options.votable_object_id.clone(),
        ) {
            // Voting spends the voter's voting power and fills the voter's vote slots,
            // so only the voter itself can vote. Locking for others is allowed, voting for others is not.
            require!(
                voter_id == sender_id.to_string(),
                "Cannot vote on behalf of another account. Do not combine beneficiary with vote options."
            );
            let voting_power = utils::calculate_voting_power(mpdao_amount, options.days);
            self.internal_vote(
                &voter_id,
                voting_power.into(),
                contract_address,
                votable_object_id,
            );
        }
    }

    /// Cap on mpDAO the buy path may lock. The owner or the operator sets it.
    /// The contract does not check this number against the token balance.
    #[payable]
    pub fn update_mpdao_avail_to_sell(&mut self, mpdao_avail_to_sell: U128String) {
        assert_one_yocto();
        let caller = env::predecessor_account_id();
        require!(
            caller == self.owner_id || caller == self.operator_id,
            "Only the owner or the operator can call this function."
        );
        self.mpdao_avail_to_sell = mpdao_avail_to_sell.0;
    }

    // If extra NEAR balance (from buy_lock_and_vote with NEAR)
    // transfer to owner
    pub fn transfer_extra_near_balance(&mut self) -> U128String {
        let storage_cost = env::storage_usage() as u128 * env::storage_byte_cost();
        let extra_balance = env::account_balance() - storage_cost;
        if extra_balance >= 6 * ONE_NEAR {
            // only if there's more than 6 NEAR to transfer, and leave 5 extra NEAR to backup the storage an extra 500kb
            let extra = extra_balance - 5 * ONE_NEAR;
            // update amount_received for NEAR
            let mut token = self
                .token_info
                .get(&near_as_account_id())
                .expect("NEAR token not configured");
            token.amount_received = token.amount_received.saturating_sub(extra);
            self.token_info.insert(&near_as_account_id(), &token);
            Promise::new(self.owner_id.clone()).transfer(extra);
            extra.into()
        } else {
            0.into()
        }
    }

    /// `amount` is the exact amount `transfer_received_tokens` already took out of
    /// `amount_received` when it started the transfer. On success there is nothing left to
    /// do. On failure the amount is given back, so the tokens can be swept again.
    /// The counter is debited up front (not in this callback) because it is also the sell
    /// reserve: a sell landing while the sweep is in flight must not be quoted, or paid,
    /// against tokens that are already leaving. Credits and sells that land in flight are
    /// preserved either way.
    #[private]
    pub fn resolve_transfer_received_tokens(&mut self, token_address: &AccountId, amount: U128) {
        match env::promise_result(0) {
            PromiseResult::Successful(_) => {}
            _ => {
                let mut token_info = self
                    .token_info
                    .get(&token_address)
                    .expect("Token not found");
                token_info.amount_received = token_info
                    .amount_received
                    .checked_add(amount.0)
                    .expect("amount_received overflow");
                self.token_info.insert(&token_address, &token_info);
                log!(
                    "FAILED: transfer of {} {} to the owner failed, amount_received restored",
                    amount.0,
                    token_address
                );
            }
        }
    }

    // transfer any received tokens (stNEAR, USDT, USDC) to owner
    pub fn transfer_received_tokens(&mut self, token_address: &AccountId) -> Promise {
        self.assert_operator();
        let token_info = self
            .token_info
            .get(&token_address)
            .expect("Token not found");
        require!(
            token_info.amount_received >= 1000,
            "Not enough received tokens to transfer"
        );
        // Debit the counter now (restored by the callback if the transfer fails), so the
        // sell reserve can not be spent twice while the sweep is in flight.
        let mut token_info = token_info;
        let amount = token_info.amount_received;
        token_info.amount_received = 0;
        self.token_info.insert(&token_address, &token_info);
        ext_ft_core::ext(token_address.clone())
            .with_static_gas(GAS_FOR_FT_TRANSFER)
            .with_attached_deposit(1)
            .ft_transfer(
                self.owner_id.clone(),
                amount.into(),
                Some("Transfer received tokens".to_string()),
            )
            .then(
                Self::ext(env::current_account_id())
                    .with_static_gas(GAS_FOR_RESOLVE_TRANSFER)
                    .resolve_transfer_received_tokens(token_address, amount.into()),
            )
    }
}
