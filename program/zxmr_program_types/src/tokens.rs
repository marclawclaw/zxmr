//! The bridge's [`Effect`]s as messages to LEZ's token program, and the
//! accounts they touch: the one place effects take hold.
//!
//! The token and ATA programs are those of `lez-programs` at
//! [`LEZ_PROGRAMS_REV`] (branch `refactor/lez-v0.4.x`, LEZ v0.4.1). Their
//! messages are mirrored here ([`TokenMessage`], [`AtaMessage`]) so that this
//! crate needs no LEZ dependency; borsh encodes them identically (tested
//! against `token_core` and `ata_core` in `zxmr_program_core`).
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
//! Every account the calls reach must be declared by the transaction
//! ([`TokenPlan::actors`]); a client finds them by dry-running the message
//! for its effects.

use alloc::{collections::BTreeMap, format, string::String, vec::Vec};

use borsh::{BorshDeserialize, BorshSerialize};
use sha2::{Digest, Sha256};
use zxmr_core::{Effect, MarketId};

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
/// market as u64 LE ‖ token)`.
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
}
