//! The bridge's [`Effect`]s as messages to LEZ's token program and native
//! token program, and the accounts they touch: the one place effects take
//! hold.
//!
//! The token and ATA programs are those of `lez-programs` at
//! [`LEZ_PROGRAMS_REV`] (branch `refactor/lez-v0.4.x`, LEZ v0.4.1); the
//! native token program is LEZ v0.4.1's own ([`NATIVE_TOKEN_PROGRAM`]).
//! Their messages are mirrored here ([`TokenMessage`], [`AtaMessage`],
//! [`NativeMessage`]) so that this crate needs no LEZ dependency; borsh
//! encodes them identically (tested against `token_core`, `ata_core` and
//! `lee_core::native_token` in `zxmr_program_core`).
//!
//! # Accounts
//!
//! * Each market's zXMR is a token whose definition is a PDA of this program
//!   ([`zxmr_definition`], seed [`definition_seed`]) and its own mint
//!   authority: the program mints by sending `Mint` to it with the seed.
//!   [`Message::CreateToken`](crate::Message::CreateToken) creates it.
//! * Each market keeps the collateral it holds (stakes, vault collateral,
//!   bonds) in an escrow holding per token, a PDA of this program
//!   ([`escrow`], seed [`escrow_seed`]), which pays out on the program's seed
//!   alone. A market pays only from its own escrows.
//! * A user holds tokens in their associated holdings ([`TokenPrograms::ata_holding`]): the
//!   ATA program's PDA for (token program, owner, definition). To take tokens
//!   from a user (a stake, collateral, a bond, zXMR to burn), the program asks
//!   the user's ATA actor to transfer or burn, lending it the grant the user
//!   gave by signing the transaction with `(user, ATA program)` marked as a
//!   signer. Before it credits a user, the program creates the user's holding
//!   if it is missing (the ATA's `Create` is open to anyone and keeps an
//!   existing holding), so a credit to a third party (an operator's fee, a
//!   curator's stake) cannot fail for want of a holding.
//!
//!
//! # LEZ's native token
//!
//! A market may list LEZ's native token as collateral, beside tokens or
//! alone: its collateral id is [`zxmr_core::NATIVE_TOKEN`], the native token
//! program's account. It is the chain's own asset, an account's own balance
//! (its actor state under the native token program), so it needs no token
//! program, no definition and no associated holding; the effects naming it
//! become native `Transfer`s instead (the pattern of
//! logos-monero-attestation's native stakes and bonds):
//!
//! * the market's native escrow is the native balance of the same PDA a
//!   token's escrow would be ([`escrow`] of [`zxmr_core::NATIVE_TOKEN`]);
//! * to take it from a user (a stake, collateral, a bond), the transaction
//!   marks the user's native balance actor `(user, native token program)` as
//!   a signer, and the program lends that grant to a native `Transfer` from
//!   it to the escrow. A native `Transfer` credits its recipient
//!   asynchronously, and a credit reaches only an account the transaction
//!   admits, which a new escrow is not: so first the escrow sends itself a
//!   `Transfer` of nothing on its seed, which admits it;
//! * to pay out, the escrow sends a native `Transfer` to the recipient on
//!   its seed. The recipient's native balance actor is declared for the
//!   credit; every recipient (a depositor, an operator, a curator, a
//!   reporter) has signed a transaction before, so its account exists.
//!
//! Every account the calls reach must be declared by the transaction
//! ([`TokenPlan::actors`]); a client finds them by dry-running the message
//! for its effects.

use alloc::{collections::BTreeMap, format, string::String, vec::Vec};

use borsh::{BorshDeserialize, BorshSerialize};
use sha2::{Digest, Sha256};
use zxmr_core::{Effect, MarketId, NATIVE_TOKEN};

use crate::{pda, AccountId};

/// The `lez-programs` commit whose token and ATA programs this program calls.
pub const LEZ_PROGRAMS_REV: &str = "73b901efa04129614f659b60445b2a787d6b6e6a";

/// The program accounts of the token and ATA programs a deployment uses,
/// fixed at `Initialize`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct TokenPrograms {
    /// The token program.
    pub token: AccountId,
    /// The associated-holding (ATA) program.
    pub ata: AccountId,
}

/// `token_core::Message`, up to the last variant this program sends: the
/// borsh tag is the variant's index.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum TokenMessage {
    /// Create a token at the receiving (authorized, empty) definition.
    NewDefinition {
        /// Its name, 1 to 64 bytes.
        name: String,
        /// The supply, credited to `holding`.
        total_supply: u128,
        /// Who may mint.
        mint_authority: Option<AccountId>,
        /// An empty account whose token actor authorizes and becomes the
        /// first holding.
        holding: AccountId,
    },
    /// Make the receiving (authorized) account a holding of `definition`;
    /// keeps an existing one.
    InitializeHolding {
        /// The token.
        definition: AccountId,
    },
    /// Move `amount` from the receiving (authorized) holding to `to`.
    Transfer {
        /// The recipient holding.
        to: AccountId,
        /// The amount.
        amount: u128,
    },
    /// Destroy `amount` from the receiving (authorized) holding.
    Burn {
        /// The amount.
        amount: u128,
    },
    /// Mint `amount` of `definition` to the holding `to`: sent to the
    /// definition (authorized) when it is its own authority.
    Mint {
        /// The token.
        definition: AccountId,
        /// The recipient holding.
        to: AccountId,
        /// The amount.
        amount: u128,
    },
}

/// `ata_core::Message`, up to the last variant this program sends.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum AtaMessage {
    /// Create `owner`'s holding of `definition` if missing (anyone may).
    Create {
        /// The token program.
        token_program_id: AccountId,
        /// The holder.
        owner: AccountId,
        /// The token.
        definition: AccountId,
    },
    /// Move `amount` from the receiving owner's holding (the owner's ATA
    /// actor must be authorized) to the holding `to`.
    Transfer {
        /// The token program.
        token_program_id: AccountId,
        /// The token.
        definition: AccountId,
        /// The recipient holding.
        to: AccountId,
        /// The amount.
        amount: u128,
    },
    /// Burn `amount` from the receiving owner's holding (authorized).
    Burn {
        /// The token program.
        token_program_id: AccountId,
        /// The token.
        definition: AccountId,
        /// The amount.
        amount: u128,
    },
}

/// LEZ's native token program's account (`lee_core::native_token::NATIVE_TOKEN_PROGRAM_ID`,
/// all zeros), which is also the native token's collateral id
/// ([`zxmr_core::NATIVE_TOKEN`]).
pub const NATIVE_TOKEN_PROGRAM: AccountId = NATIVE_TOKEN;

/// `lee_core::native_token::Message`, up to the last variant this program
/// sends.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum NativeMessage {
    /// Move `amount` from the receiving (authorized) account's native
    /// balance to `to`'s, credited asynchronously.
    Transfer {
        /// The recipient account.
        to: AccountId,
        /// The amount.
        amount: u128,
    },
}

/// An actor: an account under a program.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ActorId {
    /// The account.
    pub account: AccountId,
    /// The program.
    pub program: AccountId,
}

/// A synchronous message from the root to another program's actor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    /// The receiver.
    pub to: ActorId,
    /// The message, borsh.
    pub message: Vec<u8>,
    /// A seed of this program that authorizes (and admits) the receiver.
    pub seed: Option<[u8; 32]>,
    /// A grant the root holds (from a signature) and lends to the receiver.
    pub grant: Option<ActorId>,
}

/// An actor a transaction must declare, and whether it is marked as a
/// signer (its account signs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Declared {
    /// The actor.
    pub actor: ActorId,
    /// Marked `Authority::Signer`.
    pub signer: bool,
}

/// The calls a message makes to the token programs, and the actors they
/// reach.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TokenPlan {
    /// The calls, in order.
    pub calls: Vec<Call>,
    actors: BTreeMap<ActorId, bool>,
}

impl TokenPlan {
    /// Every actor the calls reach, to declare, in a fixed order.
    pub fn actors(&self) -> Vec<Declared> {
        self.actors.iter().map(|(actor, signer)| Declared { actor: *actor, signer: *signer }).collect()
    }

    fn declare(&mut self, account: AccountId, program: AccountId, signer: bool) {
        *self.actors.entry(ActorId { account, program }).or_default() |= signer;
    }

    fn call(&mut self, to: ActorId, message: &impl BorshSerialize, seed: Option<[u8; 32]>, grant: Option<ActorId>) {
        let message = borsh::to_vec(message).expect("borsh encodes");
        self.declare(to.account, to.program, grant == Some(to));
        if let Some(g) = grant {
            self.declare(g.account, g.program, true);
        }
        self.calls.push(Call { to, message, seed, grant });
    }
}

/// `account`'s native balance actor.
fn native_actor(account: AccountId) -> ActorId {
    ActorId { account, program: NATIVE_TOKEN_PROGRAM }
}

fn hash(parts: &[&[u8]]) -> [u8; 32] {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p);
    }
    h.finalize().into()
}

/// The seed of `market`'s zXMR definition: `SHA-256("zxmr/definition" ‖
/// market as u64 LE)`.
pub fn definition_seed(market: MarketId) -> [u8; 32] {
    hash(&[b"zxmr/definition", &market.to_le_bytes()])
}

/// `market`'s zXMR token definition: a PDA of the program at
/// `program_account`, its own mint authority.
pub fn zxmr_definition(program_account: &AccountId, market: MarketId) -> AccountId {
    pda(program_account, &definition_seed(market))
}

/// The seed of `market`'s escrow of `token`: `SHA-256("zxmr/escrow" ‖
/// market as u64 LE ‖ token)`. The native token's escrow
/// ([`zxmr_core::NATIVE_TOKEN`]) is the same account's native balance.
pub fn escrow_seed(market: MarketId, token: &AccountId) -> [u8; 32] {
    hash(&[b"zxmr/escrow", &market.to_le_bytes(), token])
}

/// `market`'s escrow holding of `token`: a PDA of the program at
/// `program_account`.
pub fn escrow(program_account: &AccountId, market: MarketId, token: &AccountId) -> AccountId {
    pda(program_account, &escrow_seed(market, token))
}

/// The ATA program's seed of `owner`'s holding of `definition`:
/// `SHA-256(token program ‖ owner ‖ definition)` (`ata_core::compute_ata_seed`).
pub fn ata_seed(token_program: &AccountId, owner: &AccountId, definition: &AccountId) -> [u8; 32] {
    hash(&[token_program, owner, definition])
}

/// The name of `market`'s zXMR token.
pub fn zxmr_name(market: MarketId) -> String {
    format!("zXMR market {market}")
}

impl TokenPrograms {
    /// `owner`'s associated holding of `definition`.
    pub fn ata_holding(&self, owner: &AccountId, definition: &AccountId) -> AccountId {
        pda(&self.ata, &ata_seed(&self.token, owner, definition))
    }

    fn token_actor(&self, account: AccountId) -> ActorId {
        ActorId { account, program: self.token }
    }

    fn ata_actor(&self, owner: AccountId) -> ActorId {
        ActorId { account: owner, program: self.ata }
    }

    /// The calls creating `market`'s zXMR token for the program at
    /// `program_account` ([`crate::Message::CreateToken`]): `holding`'s
    /// token actor, which the transaction marks as a signer, becomes an
    /// empty holding of it.
    pub fn create_token(&self, program_account: &AccountId, market: MarketId, holding: AccountId) -> TokenPlan {
        let definition = zxmr_definition(program_account, market);
        let mut plan = TokenPlan::default();
        let message = TokenMessage::NewDefinition {
            name: zxmr_name(market),
            total_supply: 0,
            mint_authority: Some(definition),
            holding,
        };
        let holding = self.token_actor(holding);
        plan.call(self.token_actor(definition), &message, Some(definition_seed(market)), Some(holding));
        plan
    }

    /// The calls carrying out `effects`, in order, for the program at
    /// `program_account`.
    pub fn effects(&self, program_account: &AccountId, effects: &[Effect]) -> TokenPlan {
        let mut plan = TokenPlan::default();
        for e in effects {
            self.effect(program_account, e, &mut plan);
        }
        plan
    }

    fn effect(&self, program: &AccountId, effect: &Effect, plan: &mut TokenPlan) {
        let t = self.token;
        match *effect {
            Effect::LockCollateral { market, token, from, amount } if token == NATIVE_TOKEN => {
                // Admits the escrow, which may not exist yet, so the
                // transfer's credit lands: a transfer of nothing to itself,
                // on its seed.
                let (escrow, seed) = (escrow(program, market, &token), escrow_seed(market, &token));
                let admit = NativeMessage::Transfer { to: escrow, amount: 0 };
                plan.call(native_actor(escrow), &admit, Some(seed), None);
                let owner = native_actor(from);
                plan.call(owner, &NativeMessage::Transfer { to: escrow, amount }, None, Some(owner));
            }
            Effect::PayCollateral { market, token, to, amount } if token == NATIVE_TOKEN => {
                let (escrow, seed) = (escrow(program, market, &token), escrow_seed(market, &token));
                plan.call(native_actor(escrow), &NativeMessage::Transfer { to, amount }, Some(seed), None);
                plan.declare(to, NATIVE_TOKEN_PROGRAM, false);
            }
            Effect::MintZxmr { market, to, amount } => {
                let definition = zxmr_definition(program, market);
                let holding = self.credit(plan, to, definition);
                let mint = TokenMessage::Mint { definition, to: holding, amount: u128::from(amount) };
                plan.call(self.token_actor(definition), &mint, Some(definition_seed(market)), None);
            }
            Effect::BurnZxmr { market, from, amount } => {
                let definition = zxmr_definition(program, market);
                let owner = self.ata_actor(from);
                let burn = AtaMessage::Burn { token_program_id: t, definition, amount: u128::from(amount) };
                plan.call(owner, &burn, None, Some(owner));
                plan.declare(self.ata_holding(&from, &definition), t, false);
                plan.declare(definition, t, false);
            }
            Effect::LockCollateral { market, token, from, amount } => {
                // Pins the escrow into the transaction (and creates it the
                // first time), so the transfer's credit lands at once.
                let escrow = escrow(program, market, &token);
                let init = TokenMessage::InitializeHolding { definition: token };
                plan.call(self.token_actor(escrow), &init, Some(escrow_seed(market, &token)), None);
                plan.declare(token, t, false);
                let owner = self.ata_actor(from);
                let transfer = AtaMessage::Transfer { token_program_id: t, definition: token, to: escrow, amount };
                plan.call(owner, &transfer, None, Some(owner));
                plan.declare(self.ata_holding(&from, &token), t, false);
            }
            Effect::PayCollateral { market, token, to, amount } => {
                let holding = self.credit(plan, to, token);
                let transfer = TokenMessage::Transfer { to: holding, amount };
                let escrow = escrow(program, market, &token);
                plan.call(self.token_actor(escrow), &transfer, Some(escrow_seed(market, &token)), None);
            }
        }
    }

    /// Create `owner`'s holding of `definition` if missing: the holding a
    /// credit goes to.
    fn credit(&self, plan: &mut TokenPlan, owner: AccountId, definition: AccountId) -> AccountId {
        let create = AtaMessage::Create { token_program_id: self.token, owner, definition };
        plan.call(self.ata_actor(owner), &create, None, None);
        let holding = self.ata_holding(&owner, &definition);
        plan.declare(holding, self.token, false);
        plan.declare(definition, self.token, false);
        holding
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn a_debit_lends_the_signers_grant_and_declares_it_signing() {
        let tokens = TokenPrograms { token: [1; 32], ata: [2; 32] };
        let program = [3; 32];
        let effects = [Effect::LockCollateral { market: 1, token: [4; 32], from: [5; 32], amount: 7 }];
        let plan = tokens.effects(&program, &effects);
        assert_eq!(plan.calls.len(), 2);
        let owner = ActorId { account: [5; 32], program: [2; 32] };
        assert_eq!(plan.calls[1].grant, Some(owner));
        let signers: Vec<_> = plan.actors().into_iter().filter(|d| d.signer).map(|d| d.actor).collect();
        assert_eq!(signers, vec![owner]);
    }

    #[test]
    fn a_native_lock_admits_the_escrow_then_lends_the_signers_native_grant() {
        let tokens = TokenPrograms { token: [1; 32], ata: [2; 32] };
        let program = [3; 32];
        let effects = [Effect::LockCollateral { market: 1, token: NATIVE_TOKEN, from: [5; 32], amount: 7 }];
        let plan = tokens.effects(&program, &effects);
        let escrow = escrow(&program, 1, &NATIVE_TOKEN);
        let owner = ActorId { account: [5; 32], program: NATIVE_TOKEN_PROGRAM };
        let at_escrow = ActorId { account: escrow, program: NATIVE_TOKEN_PROGRAM };
        assert_eq!(plan.calls.len(), 2);
        assert_eq!(
            (plan.calls[0].to, plan.calls[0].seed, plan.calls[0].grant),
            (at_escrow, Some(escrow_seed(1, &NATIVE_TOKEN)), None)
        );
        let admit: NativeMessage = borsh::from_slice(&plan.calls[0].message).unwrap();
        assert_eq!(admit, NativeMessage::Transfer { to: escrow, amount: 0 });
        assert_eq!((plan.calls[1].to, plan.calls[1].seed, plan.calls[1].grant), (owner, None, Some(owner)));
        let take: NativeMessage = borsh::from_slice(&plan.calls[1].message).unwrap();
        assert_eq!(take, NativeMessage::Transfer { to: escrow, amount: 7 });
        let declared: Vec<_> = plan.actors().into_iter().map(|d| (d.actor, d.signer)).collect();
        assert_eq!(declared.len(), 2);
        assert!(declared.contains(&(owner, true)) && declared.contains(&(at_escrow, false)));
        // No token or ATA program is reached.
        assert!(plan.calls.iter().all(|c| c.to.program == NATIVE_TOKEN_PROGRAM));
    }

    #[test]
    fn a_native_payout_leaves_the_escrow_on_its_seed() {
        let tokens = TokenPrograms { token: [1; 32], ata: [2; 32] };
        let program = [3; 32];
        let effects = [Effect::PayCollateral { market: 1, token: NATIVE_TOKEN, to: [6; 32], amount: 7 }];
        let plan = tokens.effects(&program, &effects);
        let escrow = escrow(&program, 1, &NATIVE_TOKEN);
        assert_eq!(plan.calls.len(), 1);
        assert_eq!(plan.calls[0].to, ActorId { account: escrow, program: NATIVE_TOKEN_PROGRAM });
        assert_eq!((plan.calls[0].seed, plan.calls[0].grant), (Some(escrow_seed(1, &NATIVE_TOKEN)), None));
        let pay: NativeMessage = borsh::from_slice(&plan.calls[0].message).unwrap();
        assert_eq!(pay, NativeMessage::Transfer { to: [6; 32], amount: 7 });
        let payee = ActorId { account: [6; 32], program: NATIVE_TOKEN_PROGRAM };
        assert!(plan.actors().iter().any(|d| d.actor == payee && !d.signer));
    }
}
