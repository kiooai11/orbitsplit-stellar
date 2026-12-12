//! OrbitSplit — escrow + split payments on Stellar (Soroban).
//!
//! One contract, one idea: lock funds once, pay many people atomically.
//!
//! A payer creates an escrow naming recipients and their shares in basis
//! points (must sum to 10_000). The full amount is pulled into the contract
//! up front. The payer can then release funds in milestone tranches; every
//! release is split across all recipients in a single transaction, so nobody
//! can be paid "later" or quietly skipped. Whatever is still locked after
//! the deadline can be refunded to the payer — funds can never get stuck.
//!
//! Built for the flows Stellar already carries at scale: remittances that
//! fan out to a household, freelancer payouts with a platform fee and a tax
//! slice, agent-to-agent payments where an AI agent pays a team, not a
//! single address.

#![no_std]

use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, symbol_short, token, Address, Env, Vec,
};

/// Basis-point denominator: shares must sum to exactly this.
const BPS_TOTAL: u32 = 10_000;
/// Sanity cap so a single release stays cheap and predictable.
const MAX_RECIPIENTS: u32 = 20;
/// ~30 days of ledgers (5s/ledger) for persistent-entry TTL bumps.
const TTL_LEDGERS: u32 = 518_400;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    NotInitialized = 1,
    EscrowNotFound = 2,
    InvalidShares = 3,
    InvalidAmount = 4,
    DeadlinePassed = 5,
    DeadlineNotReached = 6,
    InsufficientLocked = 7,
    TooManyRecipients = 8,
    EmptyRecipients = 9,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Recipient {
    pub address: Address,
    /// Share in basis points (100 = 1%).
    pub bps: u32,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Escrow {
    pub payer: Address,
    pub token: Address,
    pub recipients: Vec<Recipient>,
    /// Total amount locked at creation.
    pub total: i128,
    /// Amount already released to recipients.
    pub released: i128,
    /// Amount refunded to the payer (only after deadline).
    pub refunded: i128,
    /// Unix timestamp after which unreleased funds are refundable.
    pub deadline: u64,
}

#[contracttype]
enum DataKey {
    Admin,
    NextId,
    Escrow(u64),
}

#[contract]
pub struct OrbitSplit;

#[contractimpl]
impl OrbitSplit {
    /// One-time setup. Admin is recorded for future upgrades; escrow
    /// creation itself is permissionless.
    pub fn init(env: Env, admin: Address) -> Result<(), Error> {
        if env.storage().instance().has(&DataKey::Admin) {
            return Err(Error::NotInitialized);
        }
        admin.require_auth();
        env.storage().instance().set(&DataKey::Admin, &admin);
        env.storage().instance().set(&DataKey::NextId, &0u64);
        Ok(())
    }

    /// Create and fund an escrow. Pulls `total` of `token` from `payer`
    /// into the contract immediately. Returns the escrow id.
    pub fn create_escrow(
        env: Env,
        payer: Address,
        token: Address,
        recipients: Vec<Recipient>,
        total: i128,
        deadline: u64,
    ) -> Result<u64, Error> {
        payer.require_auth();

        if recipients.is_empty() {
            return Err(Error::EmptyRecipients);
        }
        if recipients.len() > MAX_RECIPIENTS {
            return Err(Error::TooManyRecipients);
        }
        if total <= 0 {
            return Err(Error::InvalidAmount);
        }
        if deadline <= env.ledger().timestamp() {
            return Err(Error::DeadlinePassed);
        }
        let mut bps_sum: u32 = 0;
        for r in recipients.iter() {
            if r.bps == 0 {
                return Err(Error::InvalidShares);
            }
            bps_sum += r.bps;
        }
        if bps_sum != BPS_TOTAL {
            return Err(Error::InvalidShares);
        }

        // Pull the full amount in now — an escrow that is not funded
        // is just a promise, and promises are what this replaces.
        let token_client = token::Client::new(&env, &token);
        token_client.transfer(&payer, &env.current_contract_address(), &total);

        let id: u64 = env
            .storage()
            .instance()
            .get(&DataKey::NextId)
            .unwrap_or(0);
        let escrow = Escrow {
            payer: payer.clone(),
            token,
            recipients,
            total,
            released: 0,
            refunded: 0,
            deadline,
        };
        env.storage()
            .persistent()
            .set(&DataKey::Escrow(id), &escrow);
        env.storage()
            .persistent()
            .extend_ttl(&DataKey::Escrow(id), TTL_LEDGERS, TTL_LEDGERS);
        env.storage().instance().set(&DataKey::NextId, &(id + 1));

        env.events()
            .publish((symbol_short!("created"), id), (payer, total, deadline));
        Ok(id)
    }

    /// Release `amount` of the locked funds, split across all recipients
    /// by their basis-point shares, atomically in this one transaction.
    /// Rounding dust goes to the last recipient so the released total
    /// always matches `amount` exactly.
    pub fn release(env: Env, id: u64, amount: i128) -> Result<(), Error> {
        let mut escrow = Self::load(&env, id)?;
        escrow.payer.require_auth();

        if amount <= 0 {
            return Err(Error::InvalidAmount);
        }
        let locked = escrow.total - escrow.released - escrow.refunded;
        if amount > locked {
            return Err(Error::InsufficientLocked);
        }

        let token_client = token::Client::new(&env, &escrow.token);
        let contract = env.current_contract_address();
        let n = escrow.recipients.len();
        let mut paid: i128 = 0;
        for (i, r) in escrow.recipients.iter().enumerate() {
            let share = if i as u32 == n - 1 {
                amount - paid
            } else {
                amount * r.bps as i128 / BPS_TOTAL as i128
            };
            if share > 0 {
                token_client.transfer(&contract, &r.address, &share);
            }
            paid += share;
        }

        escrow.released += amount;
        Self::save(&env, id, &escrow);
        env.events()
            .publish((symbol_short!("released"), id), amount);
        Ok(())
    }

    /// Release everything still locked.
    pub fn release_all(env: Env, id: u64) -> Result<(), Error> {
        let escrow = Self::load(&env, id)?;
        let locked = escrow.total - escrow.released - escrow.refunded;
        if locked <= 0 {
            return Err(Error::InsufficientLocked);
        }
        Self::release(env, id, locked)
    }

    /// After the deadline, the payer reclaims whatever was never released.
    /// Permissionless to call, but funds only ever go back to the payer.
    pub fn refund(env: Env, id: u64) -> Result<i128, Error> {
        let mut escrow = Self::load(&env, id)?;
        if env.ledger().timestamp() < escrow.deadline {
            return Err(Error::DeadlineNotReached);
        }
        let locked = escrow.total - escrow.released - escrow.refunded;
        if locked <= 0 {
            return Err(Error::InsufficientLocked);
        }
        let token_client = token::Client::new(&env, &escrow.token);
        token_client.transfer(
            &env.current_contract_address(),
            &escrow.payer,
            &locked,
        );
        escrow.refunded += locked;
        Self::save(&env, id, &escrow);
        env.events()
            .publish((symbol_short!("refunded"), id), locked);
        Ok(locked)
    }

    /// Read one escrow.
    pub fn get_escrow(env: Env, id: u64) -> Result<Escrow, Error> {
        Self::load(&env, id)
    }

    /// How many escrows have ever been created.
    pub fn escrow_count(env: Env) -> u64 {
        env.storage()
            .instance()
            .get(&DataKey::NextId)
            .unwrap_or(0)
    }

    fn load(env: &Env, id: u64) -> Result<Escrow, Error> {
        env.storage()
            .persistent()
            .get(&DataKey::Escrow(id))
            .ok_or(Error::EscrowNotFound)
    }

    fn save(env: &Env, id: u64, escrow: &Escrow) {
        env.storage()
            .persistent()
            .set(&DataKey::Escrow(id), escrow);
        env.storage()
            .persistent()
            .extend_ttl(&DataKey::Escrow(id), TTL_LEDGERS, TTL_LEDGERS);
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use soroban_sdk::testutils::{Address as _, Ledger as _};
    use soroban_sdk::{token, vec};

    fn setup() -> (Env, OrbitSplitClient<'static>, Address, Address) {
        let env = Env::default();
        env.mock_all_auths();
        let contract_id = env.register(OrbitSplit, ());
        let client = OrbitSplitClient::new(&env, &contract_id);
        let admin = Address::generate(&env);
        client.init(&admin);

        let token_admin = Address::generate(&env);
        let token_id = env
            .register_stellar_asset_contract_v2(token_admin)
            .address();
        (env, client, contract_id, token_id)
    }

    fn mint(env: &Env, token_id: &Address, to: &Address, amount: i128) {
        token::StellarAssetClient::new(env, token_id).mint(to, &amount);
    }

    fn balance(env: &Env, token_id: &Address, who: &Address) -> i128 {
        token::Client::new(env, token_id).balance(who)
    }

    #[test]
    fn milestone_release_splits_atomically() {
        let (env, client, _cid, token_id) = setup();
        let payer = Address::generate(&env);
        let a = Address::generate(&env);
        let b = Address::generate(&env);
        let c = Address::generate(&env);
        mint(&env, &token_id, &payer, 1_000);

        let recipients = vec![
            &env,
            Recipient { address: a.clone(), bps: 6_000 },
            Recipient { address: b.clone(), bps: 3_000 },
            Recipient { address: c.clone(), bps: 1_000 },
        ];
        let deadline = env.ledger().timestamp() + 86_400;
        let id = client.create_escrow(&payer, &token_id, &recipients, &1_000, &deadline);
        assert_eq!(balance(&env, &token_id, &payer), 0);

        // Milestone 1: release 400 -> 240 / 120 / 40
        client.release(&id, &400);
        assert_eq!(balance(&env, &token_id, &a), 240);
        assert_eq!(balance(&env, &token_id, &b), 120);
        assert_eq!(balance(&env, &token_id, &c), 40);

        // Milestone 2: release the rest -> +360 / +180 / +60
        client.release_all(&id);
        assert_eq!(balance(&env, &token_id, &a), 600);
        assert_eq!(balance(&env, &token_id, &b), 300);
        assert_eq!(balance(&env, &token_id, &c), 100);

        let escrow = client.get_escrow(&id);
        assert_eq!(escrow.released, 1_000);
        assert_eq!(client.escrow_count(), 1);
    }

    #[test]
    fn refund_after_deadline_returns_unreleased() {
        let (env, client, _cid, token_id) = setup();
        let payer = Address::generate(&env);
        let a = Address::generate(&env);
        mint(&env, &token_id, &payer, 500);

        let recipients = vec![&env, Recipient { address: a.clone(), bps: 10_000 }];
        let deadline = env.ledger().timestamp() + 3_600;
        let id = client.create_escrow(&payer, &token_id, &recipients, &500, &deadline);
        client.release(&id, &200);

        // Too early: refund must fail.
        assert!(client.try_refund(&id).is_err());

        env.ledger().set_timestamp(deadline + 1);
        let refunded = client.refund(&id);
        assert_eq!(refunded, 300);
        assert_eq!(balance(&env, &token_id, &payer), 300);
        assert_eq!(balance(&env, &token_id, &a), 200);
    }

    #[test]
    fn rejects_bad_shares_and_overrelease() {
        let (env, client, _cid, token_id) = setup();
        let payer = Address::generate(&env);
        let a = Address::generate(&env);
        mint(&env, &token_id, &payer, 100);
        let deadline = env.ledger().timestamp() + 3_600;

        // Shares sum to 9_999, not 10_000.
        let bad = vec![&env, Recipient { address: a.clone(), bps: 9_999 }];
        assert!(client
            .try_create_escrow(&payer, &token_id, &bad, &100, &deadline)
            .is_err());

        let good = vec![&env, Recipient { address: a.clone(), bps: 10_000 }];
        let id = client.create_escrow(&payer, &token_id, &good, &100, &deadline);
        // Cannot release more than locked.
        assert!(client.try_release(&id, &101).is_err());
    }

    #[test]
    fn rounding_dust_goes_to_last_recipient() {
        let (env, client, _cid, token_id) = setup();
        let payer = Address::generate(&env);
        let a = Address::generate(&env);
        let b = Address::generate(&env);
        let c = Address::generate(&env);
        mint(&env, &token_id, &payer, 100);

        let recipients = vec![
            &env,
            Recipient { address: a.clone(), bps: 3_333 },
            Recipient { address: b.clone(), bps: 3_333 },
            Recipient { address: c.clone(), bps: 3_334 },
        ];
        let deadline = env.ledger().timestamp() + 3_600;
        let id = client.create_escrow(&payer, &token_id, &recipients, &100, &deadline);
        client.release_all(&id);
        // 33 + 33 + 34 = 100 exactly; nothing stranded in the contract.
        assert_eq!(balance(&env, &token_id, &a), 33);
        assert_eq!(balance(&env, &token_id, &b), 33);
        assert_eq!(balance(&env, &token_id, &c), 34);
    }
}
