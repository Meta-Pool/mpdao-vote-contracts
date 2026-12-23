use near_sdk::borsh::{self, BorshDeserialize, BorshSerialize};
use near_sdk::{AccountId, BorshStorageKey, CryptoHash, Gas};

pub const ONE_MPDAO: u128 = 1_000_000; // MPDAO has 6 decimals
/// `contract_address` and `votable_object_id` on a vote. Real targets are account
/// ids, app names, and proposal ids. A longer string only adds storage.
pub const MAX_VOTE_TARGET_BYTES: usize = 128;
/// Distinct votable ids stored under one contract address. The number of
/// addresses stays `max_voting_positions`.
pub const MAX_VOTE_OBJECTS_PER_ADDRESS: u64 = 256;
/// `update_airdrop_user_data` charges a fixed fee, so the payload has to be bounded.
pub const MAX_AIRDROP_DATA_BYTES: usize = 4_096;
/// Entries in one `for-claims:` transfer. ft_on_transfer takes no attached deposit, so a key
/// has no registration fee: each entry must be cheap to validate and bounded in number, and
/// (see distribute_for_claims) each account string is checked as a real AccountId, which also
/// caps its byte length far below an arbitrary string.
pub const MAX_FOR_CLAIMS_ENTRIES: usize = 200;
/// A lock paid by someone other than the recipient. 1,000 whole mpDAO.
pub const MIN_GIFT_LOCK: u128 = 1_000 * ONE_MPDAO;
pub const E18: u128 = 1_000_000_000_000_000_000; // to convert 6 decimals to 24 decimals
/// One displayed VP. Voting power has 24 decimals; 1 mpDAO locked for 60 days is 1 VP.
pub const ONE_VP: u128 = ONE_MPDAO * E18;
/// A vote() must allocate at least this much. Smaller changes still go through rebalance.
pub const MIN_VOTE_POWER: u128 = 100 * ONE_VP;
pub const TGAS: u64 = 1_000_000_000_000;

pub fn near_as_account_id() -> AccountId {
    AccountId::new_unchecked("near".into())
}

pub const SECONDS_IN_MS: u64 = 1000;
pub const MINUTES_IN_MS: u64 = 60 * SECONDS_IN_MS;

/// Amount of gas for fungible token transfers.
pub const GAS_FOR_FT_TRANSFER: Gas = Gas(47 * TGAS);
pub const GAS_FOR_RESOLVE_TRANSFER: Gas = Gas(11 * TGAS);
/// Restoring a sold position touches voter storage, so the callback needs more than a balance refund.
/// The success path also schedules `ft_burn` and `after_burn_sold_mpdao`.
pub const GAS_FOR_SELL_CALLBACK: Gas = Gas(60 * TGAS);
pub const GAS_FOR_MPDAO_BURN: Gas = Gas(10 * TGAS);
pub const GAS_FOR_BURN_SOLD_CALLBACK: Gas = Gas(15 * TGAS);

/// Lock length at which selling a position keeps 10% of the free-mpDAO USDT price.
pub const SELL_DISCOUNT_ANCHOR_DAYS: u16 = 300;
/// Discount versus free mpDAO at `SELL_DISCOUNT_ANCHOR_DAYS`. 9000 bps = 90%.
pub const SELL_DISCOUNT_AT_ANCHOR_BPS: u16 = 9_000;
/// Short locks never keep more than 60% of the protected USDT price. 4000 bps = 40%.
pub const SELL_DISCOUNT_FLOOR_BPS: u16 = 4_000;
/// Daily observations kept for the sell price. The payout uses the median.
pub const SELL_PRICE_HISTORY_DAYS: usize = 7;
/// The USDT price used for sells may rise at most this much from one accepted day to the next.
pub const SELL_PRICE_MAX_DAILY_RISE_BPS: u16 = 1_000;
/// Hard cap on USDT paid out for sold positions per UTC day. 6 decimals, so this is $2,000.
pub const SELL_DAILY_USDT_CAP: u128 = 2_000_000_000;
pub const MS_PER_DAY: u64 = 24 * 60 * MINUTES_IN_MS;
/// `ft_transfer_call` msg that credits the USDT sell reserve without buying mpDAO.
pub const FUND_USDT_RESERVE_MSG: &str = "fund-reserve";

/// IMPORTANT 🚨: DO NOT REORDER OR REMOVE VARIANTS.
/// APPEND NEW VARIANTS ONLY AT THE END.
/// Breaking this will corrupt mainnet state.
#[derive(BorshSerialize, BorshDeserialize, BorshStorageKey)]
pub enum StorageKey {
    LockingPosition { hash_id: CryptoHash },
    VotePosition { hash_id: CryptoHash },
    Voters,
    Votes,
    ContractVotes { hash_id: CryptoHash },
    VoterVotes { hash_id: CryptoHash },
    Claimable,
    ClaimableStNear,
    AirdropData,
    EvmDelegates,
    EvmDelegationSignatures,
    EvmPreDelegation,
    TimestampStorage,
    TokenInfo,
    MpdaoPrices,
    ClaimableUnlockedMpdao,
    RealizedEthMirrors,
}
