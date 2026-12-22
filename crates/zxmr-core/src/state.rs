use alloc::{collections::BTreeMap, vec::Vec};
use core::cell::Cell;

use borsh::{BorshDeserialize, BorshSerialize};
use monero_lightclient::{
    block::InclusionProof,
    chain::{ChainView, Inclusion},
    store::{Misses, Partial, StoreError, StoredChange, Table},
    tx::{Tx, TxEvidence},
    wide::mul_div,
    Hash, PICONERO_PER_XMR,
};
use serde::{Deserialize, Serialize};

use crate::{
    AccountId, ChainClock, ChainSource, Challenge, Collateral, CollateralIndex, Context, Deposit, Effect, Error,
    Handover, HandoverId, HandoverStatus, Market, MarketCollateral, MarketId, MarketParams, Outcome, OutputStatus,
    Piconero, Redemption, RegisteredOutput, RequestId, Time, Vault, VaultId, VaultStatus,
};

/// The bridge's whole state: every market, vault and request.
///
/// Each kind of record is a [`Table`], so the bridge can run with only the
/// records an instruction needs loaded (see [`monero_lightclient::store`] and
/// [`crate::Program`]); the rest, [`BridgeGlobals`], is small and always at
/// hand.
#[derive(Clone, Debug, Default, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct Bridge {
    pub(crate) markets: Table<MarketId, Market>,
    pub(crate) vaults: Table<VaultId, Vault>,
    pub(crate) deposits: Table<RequestId, Deposit>,
    pub(crate) redemptions: Table<RequestId, Redemption>,
    pub(crate) handovers: Table<HandoverId, Handover>,
    /// Registered outputs, by key image.
    pub(crate) outputs: Table<Hash, RegisteredOutput>,
    /// One-time keys of every output counted as a deposit, change, surplus or
    /// handover. A one-time key identifies its transaction output, so this
    /// also stops a `(transaction, index)` from being counted twice; and two
    /// outputs sharing a one-time key share a key image, so only one of them
    /// is spendable.
    ///
    /// Keyed by the market's attestation program first, like `spent_key_images`.
    pub(crate) counted_output_keys: Table<(Hash, Hash), ()>,
    /// Spend keys of the reserves of vaults not closed.
    pub(crate) reserve_spend_keys: Table<Hash, ()>,
    /// Key images spent by any transaction shown to the bridge: proven
    /// deposits, justified or reported spends. Such an output was spent, so
    /// registering its key image would count XMR the reserve no longer
    /// holds.
    ///
    /// Keyed by the attestation program of the market whose evidence showed it
    /// ([`crate::ChainSource`]), then the key image: a market consults only
    /// what its own source attested, so a market on a weaker source cannot
    /// mark another market's outputs spent. `outputs` and
    /// `reserve_spend_keys` need no such scope: a registered output's key
    /// image comes with a proof made with the output's secret key, and a
    /// reserve's spend key with a signature by it, whatever the chain.
    pub(crate) spent_key_images: Table<(Hash, Hash), ()>,
    /// Justified spends of a vault's reserve outputs, by vault and
    /// transaction: what each spent and paid.
    pub(crate) justified: Table<(VaultId, Hash), Justification>,
    /// Justifications in progress over several calls, by vault and
    /// transaction (see [`Bridge::open_justification`]).
    pub(crate) justifying: Table<(VaultId, Hash), crate::PendingJustification>,
    /// Reported spends, by vault and transaction.
    pub(crate) challenges: Table<(VaultId, Hash), Challenge>,
    /// Deposit bonds and handover bonds held, by token.
    pub(crate) bonds: Table<AccountId, Collateral>,
    /// Each operator's latest vault in each market.
    pub(crate) operator_vaults: Table<(MarketId, AccountId), VaultId>,
    /// The zXMR in circulation or in progress over all markets trusting each
    /// attestation program ([`Bridge::exposure`]), by program.
    pub(crate) exposure: Table<Hash, u128>,
    /// The price feeds' accounts this run reads, by `(program, account)`:
    /// read-only copies of another program's accounts, which the program
    /// checks against their owner in the same transaction
    /// ([`Bridge::put_feed`], [`crate::feed`]).
    pub(crate) feeds: Table<(AccountId, AccountId), crate::feed::PriceState>,
    pub(crate) globals: BridgeGlobals,
    /// The contribution of each vault changed since the last
    /// [`Bridge::settle`] to its market's totals, as last folded.
    #[borsh(skip)]
    #[serde(skip)]
    pub(crate) folded: BTreeMap<VaultId, Contribution>,
    /// The progress of the attestation this run may consult, for deadlines
    /// ([`Bridge::set_clock`]).
    #[borsh(skip)]
    #[serde(skip)]
    pub(crate) clock: Option<ChainClock>,
    /// The attestation program this run consulted ([`Bridge::consulted`]).
    #[borsh(skip)]
    #[serde(skip)]
    pub(crate) consulted: Cell<Option<Hash>>,
    /// Proof checks made away from the bridge for this run
    /// ([`Bridge::set_checked`]).
    #[borsh(skip)]
    #[serde(skip)]
    pub(crate) checked: crate::Checked,
    /// Whether this run is proved off the root, so that its `now` may trail
    /// the block by more ([`Bridge::set_proved`]).
    #[borsh(skip)]
    #[serde(skip)]
    pub(crate) proved: bool,
}

/// What a spend that was justified did, so that it can be undone if its block
/// leaves the main chain.
#[derive(Clone, Debug, Default, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct Justification {
    /// The registered outputs it spent, by key image.
    pub spent: Vec<Hash>,
    /// The redemptions it paid.
    pub paid: Vec<RequestId>,
    /// The defaulted redemptions it paid late.
    pub late: Vec<RequestId>,
}

/// The bridge's small state, kept with every instruction.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize, Serialize, Deserialize)]
pub struct BridgeGlobals {
    /// The next market, vault, request, handover or change identifier.
    pub next_id: u64,
    /// The bridge's identity (on LEZ, its program's account), part of every
    /// market's [`crate::market_domain`]. Zero unless set.
    pub bridge_id: Hash,
}

impl Default for BridgeGlobals {
    fn default() -> Self {
        BridgeGlobals { next_id: 1, bridge_id: [0; 32] }
    }
}

/// A vault's share of its market's totals.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Contribution {
    supply: u128,
    operating_liable: u128,
}

impl Contribution {
    fn of(v: Option<&Vault>) -> Self {
        v.map_or_else(Contribution::default, |v| Contribution {
            supply: u128::from(v.issued) + u128::from(v.to_be_issued),
            operating_liable: if v.status == VaultStatus::Active { v.liable() } else { 0 },
        })
    }

    fn apply(self, base: Contribution, cur: Contribution) -> Contribution {
        Contribution {
            supply: self.supply.saturating_sub(base.supply).saturating_add(cur.supply),
            operating_liable: self
                .operating_liable
                .saturating_sub(base.operating_liable)
                .saturating_add(cur.operating_liable),
        }
    }
}

/// Table tags of the bridge's records (see [`monero_lightclient::store`]); the
/// light client's are in [`monero_lightclient::chain::tags`].
pub mod tags {
    /// Markets.
    pub const MARKET: u8 = 0x10;
    /// Vaults.
    pub const VAULT: u8 = 0x11;
    /// Deposits.
    pub const DEPOSIT: u8 = 0x12;
    /// Redemptions.
    pub const REDEMPTION: u8 = 0x13;
    /// Handovers.
    pub const HANDOVER: u8 = 0x14;
    /// Registered outputs.
    pub const OUTPUT: u8 = 0x15;
    /// Counted one-time keys.
    pub const COUNTED: u8 = 0x16;
    /// Reserve spend keys.
    pub const RESERVE_KEY: u8 = 0x17;
    /// Spent key images.
    pub const SPENT: u8 = 0x18;
    /// Justified spends.
    pub const JUSTIFIED: u8 = 0x19;
    /// Reported spends.
    pub const CHALLENGE: u8 = 0x1A;
    /// Bonds held.
    pub const BOND: u8 = 0x1B;
    /// Operators' vaults.
    pub const OPERATOR_VAULT: u8 = 0x1C;
    /// Justifications in progress.
    pub const JUSTIFYING: u8 = 0x1D;
    /// Exposure per attestation program.
    pub const EXPOSURE: u8 = 0x1E;
    /// Price feeds' accounts, keyed by `(program, account)`: not the
    /// bridge's records but copies of an oracle program's accounts, which
    /// the program checks with their owner rather than storing them.
    pub const FEED: u8 = 0x1F;
}

macro_rules! each_table {
    ($self:ident, $m:ident $(, $arg:expr)*) => {{
        $self.markets.$m(tags::MARKET $(, $arg)*);
        $self.vaults.$m(tags::VAULT $(, $arg)*);
        $self.deposits.$m(tags::DEPOSIT $(, $arg)*);
        $self.redemptions.$m(tags::REDEMPTION $(, $arg)*);
        $self.handovers.$m(tags::HANDOVER $(, $arg)*);
        $self.outputs.$m(tags::OUTPUT $(, $arg)*);
        $self.counted_output_keys.$m(tags::COUNTED $(, $arg)*);
        $self.reserve_spend_keys.$m(tags::RESERVE_KEY $(, $arg)*);
        $self.spent_key_images.$m(tags::SPENT $(, $arg)*);
        $self.justified.$m(tags::JUSTIFIED $(, $arg)*);
        $self.challenges.$m(tags::CHALLENGE $(, $arg)*);
        $self.bonds.$m(tags::BOND $(, $arg)*);
        $self.operator_vaults.$m(tags::OPERATOR_VAULT $(, $arg)*);
        $self.justifying.$m(tags::JUSTIFYING $(, $arg)*);
        $self.exposure.$m(tags::EXPOSURE $(, $arg)*);
        $self.feeds.$m(tags::FEED $(, $arg)*);
    }};
}

impl Partial for Bridge {
    fn load(&mut self, key: &[u8], value: Option<&[u8]>) -> Result<(), StoreError> {
        let (tag, k) = key.split_first().ok_or(StoreError::Malformed)?;
        match *tag {
            tags::MARKET => self.markets.load_stored(k, value),
            tags::VAULT => self.vaults.load_stored(k, value),
            tags::DEPOSIT => self.deposits.load_stored(k, value),
            tags::REDEMPTION => self.redemptions.load_stored(k, value),
            tags::HANDOVER => self.handovers.load_stored(k, value),
            tags::OUTPUT => self.outputs.load_stored(k, value),
            tags::COUNTED => self.counted_output_keys.load_stored(k, value),
            tags::RESERVE_KEY => self.reserve_spend_keys.load_stored(k, value),
            tags::SPENT => self.spent_key_images.load_stored(k, value),
            tags::JUSTIFIED => self.justified.load_stored(k, value),
            tags::CHALLENGE => self.challenges.load_stored(k, value),
            tags::BOND => self.bonds.load_stored(k, value),
            tags::OPERATOR_VAULT => self.operator_vaults.load_stored(k, value),
            tags::JUSTIFYING => self.justifying.load_stored(k, value),
            tags::EXPOSURE => self.exposure.load_stored(k, value),
            tags::FEED => {
                // Another program's account: LEZ's standard price account,
                // `OracleState::Price` (see `PriceAccount::from_state`).
                let key = <(AccountId, AccountId)>::try_from_slice(k).map_err(|_| StoreError::Malformed)?;
                let value = value
                    .filter(|v| !v.is_empty())
                    .map(|v| {
                        crate::PriceAccount::from_state(v).map(crate::feed::PriceState).ok_or(StoreError::Malformed)
                    })
                    .transpose()?;
                self.feeds.load(key, value)
            }
            _ => Err(StoreError::UnknownTag),
        }
    }

    fn misses(&self, out: &mut Misses) {
        each_table!(self, stored_misses, out);
    }

    fn make_strict(&mut self) {
        each_table!(self, make_strict);
    }

    fn changes(&self, out: &mut Vec<StoredChange>) {
        each_table!(self, stored_changes, out);
    }
}

impl Bridge {
    /// Add every record, as stored keys and values.
    pub fn records(&self, out: &mut Vec<StoredChange>) {
        each_table!(self, stored_records, out);
    }
}

impl Bridge {
    /// A bridge with no markets.
    pub fn new() -> Self {
        Bridge::default()
    }

    /// A bridge holding only `globals`, its records to be loaded (see
    /// [`monero_lightclient::store`]).
    pub fn partial(globals: BridgeGlobals) -> Self {
        Bridge {
            markets: Table::partial(),
            vaults: Table::partial(),
            deposits: Table::partial(),
            redemptions: Table::partial(),
            handovers: Table::partial(),
            outputs: Table::partial(),
            counted_output_keys: Table::partial(),
            reserve_spend_keys: Table::partial(),
            spent_key_images: Table::partial(),
            justified: Table::partial(),
            justifying: Table::partial(),
            challenges: Table::partial(),
            bonds: Table::partial(),
            operator_vaults: Table::partial(),
            exposure: Table::partial(),
            feeds: Table::partial(),
            globals,
            folded: BTreeMap::new(),
            clock: None,
            consulted: Cell::new(None),
            checked: crate::Checked::default(),
            proved: false,
        }
    }

    /// The small state kept with every instruction.
    pub fn globals(&self) -> &BridgeGlobals {
        &self.globals
    }

    /// The key images of `vault`'s live registered outputs.
    pub(crate) fn live_outputs(&self, vault: VaultId) -> Vec<Hash> {
        let mut keys: Vec<Hash> = self.vaults.get(&vault).map(|v| v.live_outputs.clone()).unwrap_or_default();
        keys.extend(self.outputs.changed().map(|(k, _, _)| *k));
        keys.sort_unstable();
        keys.dedup();
        keys.retain(|k| self.outputs.get(k).is_some_and(|o| o.vault == vault && o.status == OutputStatus::Live));
        keys
    }

    /// The handovers paid to `vault` whose key image is not registered yet.
    pub(crate) fn paid_handovers(&self, vault: VaultId) -> Vec<HandoverId> {
        let mut ids: Vec<HandoverId> = self.vaults.get(&vault).map(|v| v.paid_handovers.clone()).unwrap_or_default();
        ids.extend(self.handovers.changed().map(|(k, _, _)| *k));
        ids.sort_unstable();
        ids.dedup();
        ids.retain(|id| {
            self.handovers.get(id).is_some_and(|h| matches!(h.status, HandoverStatus::Paid { to, .. } if to == vault))
        });
        ids
    }

    /// Fold the instruction's changes into what is kept from them: markets'
    /// totals and vaults' indexes. [`crate::Program`] does it after each
    /// instruction; until then, reads through [`Bridge::market_supply`] and
    /// the like already count the changes.
    pub fn fold(&mut self) {
        // Vaults' indexes.
        let mut outputs: Vec<(VaultId, Hash, bool)> = Vec::new();
        for (ki, old, new) in self.outputs.changed() {
            let live = |o: Option<&RegisteredOutput>| o.filter(|o| o.status == OutputStatus::Live).map(|o| o.vault);
            if let Some(v) = live(old) {
                outputs.push((v, *ki, false));
            }
            if let Some(v) = live(new) {
                outputs.push((v, *ki, true));
            }
        }
        let mut handovers: Vec<(VaultId, HandoverId, bool)> = Vec::new();
        for (id, old, new) in self.handovers.changed() {
            let paid = |h: Option<&Handover>| match h.map(|h| h.status) {
                Some(HandoverStatus::Paid { to, .. }) => Some(to),
                _ => None,
            };
            if let Some(v) = paid(old) {
                handovers.push((v, *id, false));
            }
            if let Some(v) = paid(new) {
                handovers.push((v, *id, true));
            }
        }
        for (vault, ki, add) in outputs {
            if let Some(v) = self.vaults.get_mut(&vault) {
                v.live_outputs.retain(|k| *k != ki);
                if add {
                    v.live_outputs.push(ki);
                }
            }
        }
        for (vault, id, add) in handovers {
            if let Some(v) = self.vaults.get_mut(&vault) {
                v.paid_handovers.retain(|k| *k != id);
                if add {
                    v.paid_handovers.push(id);
                }
            }
        }
        // Markets' totals.
        let mut deltas: Vec<(MarketId, Contribution, Contribution)> = Vec::new();
        let mut now: Vec<(VaultId, Contribution)> = Vec::new();
        for (id, old, new) in self.vaults.changed() {
            let base = self.folded.get(id).copied().unwrap_or_else(|| Contribution::of(old));
            let cur = Contribution::of(new);
            if base != cur {
                let market = new.or(old).expect("a changed vault exists before or after").market;
                deltas.push((market, base, cur));
            }
            now.push((*id, cur));
        }
        for (market, base, cur) in deltas {
            if let Some(m) = self.markets.get_mut(&market) {
                let t = Contribution { supply: m.supply, operating_liable: m.operating_liable }.apply(base, cur);
                m.supply = t.supply;
                m.operating_liable = t.operating_liable;
                if base.supply != cur.supply {
                    let program = m.source.program;
                    let e = self.exposure.get(&program).copied().unwrap_or(0);
                    let e = e.saturating_sub(base.supply).saturating_add(cur.supply);
                    if e == 0 {
                        self.exposure.remove(&program);
                    } else {
                        self.exposure.insert(program, e);
                    }
                }
            }
        }
        self.folded.extend(now);
    }

    /// Forget the changes so far: what the tables hold is their new starting
    /// point. Fold first.
    pub fn forget_changes(&mut self) {
        self.markets.settle();
        self.vaults.settle();
        self.deposits.settle();
        self.redemptions.settle();
        self.handovers.settle();
        self.outputs.settle();
        self.counted_output_keys.settle();
        self.reserve_spend_keys.settle();
        self.spent_key_images.settle();
        self.justified.settle();
        self.justifying.settle();
        self.challenges.settle();
        self.bonds.settle();
        self.operator_vaults.settle();
        self.exposure.settle();
        self.feeds.settle();
        self.folded.clear();
        self.consulted.set(None);
    }

    /// A market's totals, counting the vault changes not folded yet.
    fn totals(&self, market: MarketId) -> Contribution {
        let mut t = self.markets.get(&market).map_or_else(Contribution::default, |m| Contribution {
            supply: m.supply,
            operating_liable: m.operating_liable,
        });
        for (id, old, new) in self.vaults.changed() {
            if new.or(old).is_some_and(|v| v.market == market) {
                let base = self.folded.get(id).copied().unwrap_or_else(|| Contribution::of(old));
                t = t.apply(base, Contribution::of(new));
            }
        }
        t
    }

    /// What `market`'s operating vaults owe in all.
    pub fn operating_liable(&self, market: MarketId) -> u128 {
        self.totals(market).operating_liable
    }

    /// The zXMR in circulation or in progress over all markets trusting the
    /// attestation program `program`, counting the vault changes not folded
    /// yet: what a failure of that attestation puts at risk.
    pub fn exposure(&self, program: &Hash) -> u128 {
        let mut total = self.exposure.get(program).copied().unwrap_or(0);
        for (id, old, new) in self.vaults.changed() {
            let Some(v) = new.or(old) else { continue };
            if self.markets.get(&v.market).is_some_and(|m| m.source.program == *program) {
                let base = self.folded.get(id).copied().unwrap_or_else(|| Contribution::of(old));
                total = total.saturating_sub(base.supply).saturating_add(Contribution::of(new).supply);
            }
        }
        total
    }

    /// A market.
    pub fn market(&self, id: MarketId) -> Option<&Market> {
        self.markets.get(&id)
    }
    /// All markets.
    pub fn markets(&self) -> impl Iterator<Item = &Market> {
        self.markets.values()
    }
    /// A vault.
    pub fn vault(&self, id: VaultId) -> Option<&Vault> {
        self.vaults.get(&id)
    }
    /// All vaults.
    pub fn vaults(&self) -> impl Iterator<Item = &Vault> {
        self.vaults.values()
    }
    /// A deposit.
    pub fn deposit(&self, id: RequestId) -> Option<&Deposit> {
        self.deposits.get(&id)
    }
    /// A redemption.
    pub fn redemption(&self, id: RequestId) -> Option<&Redemption> {
        self.redemptions.get(&id)
    }
    /// A handover.
    pub fn handover(&self, id: HandoverId) -> Option<&Handover> {
        self.handovers.get(&id)
    }
    /// A registered output, by key image.
    pub fn registered_output(&self, key_image: &Hash) -> Option<&RegisteredOutput> {
        self.outputs.get(key_image)
    }
    /// A reported spend of `vault`'s reserve outputs by `tx_hash`.
    pub fn challenge(&self, vault: VaultId, tx_hash: &Hash) -> Option<&Challenge> {
        self.challenges.get(&(vault, *tx_hash))
    }
    /// Whether an output with this one-time key was counted under
    /// attestation id `attestation`.
    pub fn is_counted(&self, attestation: &Hash, one_time_key: &Hash) -> bool {
        self.counted_output_keys.contains(&(*attestation, *one_time_key))
    }

    /// Whether evidence under attestation id `attestation` showed this key
    /// image spent.
    pub fn is_spent(&self, attestation: &Hash, key_image: &Hash) -> bool {
        self.spent_key_images.contains(&(*attestation, *key_image))
    }

    /// Set the bridge's identity ([`BridgeGlobals::bridge_id`]); markets
    /// opened since commit to it.
    pub fn set_bridge_id(&mut self, id: Hash) {
        self.globals.bridge_id = id;
    }

    /// All of `token` in escrow: vaults' collateral, bonds, curators' stakes
    /// and stake drawn into liquidations. The program's holding of the token
    /// must hold at least this.
    pub fn total_collateral(&self, token: &AccountId) -> u128 {
        let in_vaults: u128 =
            self.vaults.values().filter(|v| self.token_of(v) == Some(*token)).map(|v| v.collateral).sum();
        let in_stakes: u128 = self
            .markets
            .values()
            .filter(|m| m.collaterals[usize::from(m.stake_index)].spec.token == *token)
            .map(|m| m.stake)
            .sum();
        let drawn: u128 = self
            .vaults
            .values()
            .filter_map(|v| {
                let m = self.markets.get(&v.market)?;
                let l = v.liquidation()?;
                (m.collaterals[usize::from(m.stake_index)].spec.token == *token).then_some(l.stake_left)
            })
            .sum();
        in_vaults + in_stakes + drawn + self.bonds.get(token).copied().unwrap_or(0)
    }

    /// A market's zXMR in circulation or about to be: issued plus deposits in
    /// progress, over all its vaults. Unpaid requests count: the stake bound
    /// is checked when a deposit is requested, and must still hold when it
    /// is paid. Holding capacity with requests never paid costs their bonds,
    /// which go to the operators.
    pub fn market_supply(&self, market: MarketId) -> u128 {
        self.totals(market).supply
    }

    /// Whether the vault's collateral is below its liquidation ratio at the current price.
    pub fn is_undercollateralized(&self, vault: VaultId, now: Time) -> Result<bool, Error> {
        let v = self.vault_ref(vault)?;
        let c = self.collateral_of(v)?;
        let price = self.vault_price(v, now)?;
        Ok(v.collateral < required_collateral(v.liable(), c.spec.liquidation_ratio_bps, price)?)
    }

    /// Give the bridge the progress of the attestation it may consult in the
    /// next instruction, for deadlines that wait for Monero evidence
    /// (as a vault's payment or redemption deadline); `None`: no attestation, and no such
    /// deadline runs. [`crate::Program`] sets it from the attestation's state.
    pub fn set_clock(&mut self, clock: Option<ChainClock>) {
        self.clock = clock;
    }

    /// Set the proof checks made away from the bridge that the next
    /// instructions may use in place of making them ([`crate::checked`]):
    /// a payment proof whose transaction, output proof, address and message
    /// all match, a key image proof whose one-time key and key image match.
    /// Everything else an instruction checks, it still checks. The caller
    /// must have made them ([`crate::Checked::check`]).
    pub fn set_checked(&mut self, checked: crate::Checked) {
        self.checked = checked;
    }

    /// Say whether the next instructions are proved off the root
    /// ([`crate::Program::execute_checked`]). A price may be dated after
    /// `now` as far as the sender's `now` may trail the block's:
    /// [`crate::feed::PRICE_CLOCK_SKEW`] in the root's own transaction, and
    /// [`crate::feed::PRICE_PROVING_SKEW`] for a run proved off it, whose
    /// `now` is the proof's time. [`crate::Program`] sets it.
    pub fn set_proved(&mut self, proved: bool) {
        self.proved = proved;
    }

    /// How far after `now` a price may be dated in this run.
    fn price_skew(&self) -> Time {
        if self.proved {
            crate::feed::PRICE_PROVING_SKEW
        } else {
            crate::feed::PRICE_CLOCK_SKEW
        }
    }

    /// The attestation program the instructions since the last settle
    /// consulted, for evidence or a deadline: the program whose state they
    /// relied on, which a program must check is what it was given.
    pub fn consulted(&self) -> Option<Hash> {
        self.consulted.get()
    }

    /// Note that this run relies on `source`'s attestation program: one only.
    pub(crate) fn consult(&self, source: &ChainSource) -> Result<(), Error> {
        match self.consulted.get() {
            Some(p) if p != source.program => Err(Error::MixedAttestations),
            _ => {
                self.consulted.set(Some(source.program));
                Ok(())
            }
        }
    }

    pub(crate) fn market_ref(&self, id: MarketId) -> Result<&Market, Error> {
        self.markets.get(&id).ok_or(Error::UnknownMarket)
    }

    /// The rules that apply to `v`: those frozen when it started to wind
    /// down, or the market's.
    pub(crate) fn params_of<'a>(&'a self, v: &'a Vault) -> Result<&'a MarketParams, Error> {
        match &v.exit {
            Some(e) => Ok(&e.params),
            None => Ok(&self.market_ref(v.market)?.params),
        }
    }

    /// Refuse unless `deadline`, a deadline that waits for Monero evidence
    /// about `v`, has passed. The market's attestation must be at hand
    /// ([`Bridge::set_clock`]). While its chain trails LEZ time by more than
    /// `max_chain_lag`, nobody could show that evidence, so no such deadline
    /// is enforced; once it catches up, each is pushed back to at least
    /// `payment_grace` after that moment.
    pub(crate) fn check_deadline(&self, ctx: &Context, v: &Vault, deadline: Time) -> Result<(), Error> {
        let p = self.params_of(v)?;
        let clock = self.clock_of(v)?;
        if ctx.now.saturating_sub(clock.tip) > p.max_chain_lag {
            return Err(Error::ChainBehind);
        }
        let resumed = clock.stalls.caught_up_since(p.max_chain_lag);
        let deadline = deadline.max(resumed.saturating_add(p.payment_grace));
        if ctx.now <= deadline {
            return Err(Error::DeadlineNotPassed);
        }
        Ok(())
    }

    /// Refuse to pay out of a liquidated vault while a spend report against
    /// it is open, or may still be opened ([`Bridge::reports_open`]): if the
    /// spend turns out a theft, the liquidation becomes a slash and its rate
    /// changes.
    pub(crate) fn check_payouts(&self, v: &Vault, now: Time) -> Result<(), Error> {
        let Some(l) = v.liquidation() else { return Ok(()) };
        // A theft liquidation is final: another report changes nothing, and
        // can no longer be slashed.
        if v.open_challenges > 0 && l.cap_per_xmr.is_some() {
            return Err(Error::OpenChallenge);
        }
        if self.reports_open(v, l, now)? {
            return Err(Error::DeadlineNotPassed);
        }
        Ok(())
    }

    /// Whether spends of the reserve of `v`, liquidated as `l`, may still be
    /// reported. A spend can only be reported once its block is attested and
    /// deep enough, so a thief could otherwise have its vault liquidated at
    /// a capped rate first, and get the rest of its collateral back.
    ///
    /// They may for `max_chain_lag` (to attest the blocks up to the
    /// liquidation) plus `payment_grace` (to confirm and prove) after a
    /// capped liquidation, and if the attestation was behind when that ended,
    /// until `payment_grace` after it caught up. A stall that starts later
    /// does not open it again. An attestation that never catches up holds it
    /// open for `removal_notice` more at most, so the collateral is not
    /// locked for good.
    pub fn reports_open(&self, v: &Vault, l: &crate::Liquidation, now: Time) -> Result<bool, Error> {
        Ok(!l.swept && l.cap_per_xmr.is_some() && now <= self.reports_end(v, l, now)?)
    }

    /// When the reports of [`Bridge::reports_open`] end, as far as `now` can
    /// tell: later, if the attestation turns out to be behind at the end.
    /// After a theft, when it was liquidated.
    pub(crate) fn reports_end(&self, v: &Vault, l: &crate::Liquidation, now: Time) -> Result<Time, Error> {
        if l.cap_per_xmr.is_none() {
            return Ok(l.at);
        }
        let p = l.reports;
        let end = l.at.saturating_add(p.max_chain_lag).saturating_add(p.payment_grace);
        if now <= end {
            return Ok(end);
        }
        let last = end.saturating_add(p.removal_notice);
        let clock = match self.clock_of(v) {
            Err(_) if now > last => return Ok(last),
            clock => clock?,
        };
        // Behind at `end`: the tip was then more than `max_chain_lag` older.
        let behind = |tip: Time| tip.saturating_add(p.max_chain_lag) < end;
        if behind(clock.tip) {
            return Ok(last);
        }
        let stalls = clock.stalls.stalls.iter();
        let resumed = stalls
            .filter(|&&(at, stalled)| stalled > p.max_chain_lag && behind(at.saturating_sub(stalled)))
            .map(|&(at, _)| at.saturating_add(p.payment_grace))
            .max();
        Ok(resumed.map_or(end, |r| r.clamp(end, last)))
    }

    /// The clock of the attestation of `v`'s market.
    fn clock_of(&self, v: &Vault) -> Result<&crate::ChainClock, Error> {
        let source = self.market_ref(v.market)?.source;
        let clock = self.clock.as_ref().ok_or(Error::AttestationMissing)?;
        if clock.config != source.config {
            return Err(Error::WrongAttestation);
        }
        self.consult(&source)?;
        Ok(clock)
    }

    pub(crate) fn collateral_of(&self, v: &Vault) -> Result<&MarketCollateral, Error> {
        self.market_ref(v.market)?.collaterals.get(usize::from(v.collateral_index)).ok_or(Error::UnknownCollateral)
    }

    /// Check `chain` is the source of `v`'s market.
    pub(crate) fn check_source(&self, v: &Vault, chain: &impl ChainView) -> Result<(), Error> {
        let source = self.market_ref(v.market)?.source;
        if chain.attestation() != source.config {
            return Err(Error::WrongAttestation);
        }
        if chain.network() != source.network {
            return Err(Error::WrongNetwork);
        }
        self.consult(&source)
    }

    /// The attestation program of `v`'s market.
    pub(crate) fn attestation_of(&self, v: &Vault) -> Hash {
        self.markets.get(&v.market).map(|m| m.source.program).unwrap_or_default()
    }

    /// The domain of `v`'s market's messages.
    pub(crate) fn domain_of(&self, v: &Vault) -> Hash {
        self.markets.get(&v.market).map(|m| m.domain).unwrap_or_default()
    }

    pub(crate) fn token_of(&self, v: &Vault) -> Option<AccountId> {
        let m = self.markets.get(&v.market)?;
        Some(m.collaterals.get(usize::from(v.collateral_index))?.spec.token)
    }

    /// The price of XMR in collateral token `index` of `market`, if fresh.
    pub(crate) fn fresh_price(&self, market: MarketId, index: CollateralIndex, now: Time) -> Result<u128, Error> {
        let max_age = self.market_ref(market)?.params.max_price_age;
        self.price_within(market, index, now, max_age).map(|(p, _)| p)
    }

    /// The price of `v`'s collateral, if fresh under the rules that apply to it.
    pub(crate) fn vault_price(&self, v: &Vault, now: Time) -> Result<u128, Error> {
        self.price_within(v.market, v.collateral_index, now, self.params_of(v)?.max_price_age).map(|(p, _)| p)
    }

    /// The price of `v`'s collateral and when it was observed, fresh or not.
    pub(crate) fn last_vault_price(&self, v: &Vault) -> Result<(u128, Time), Error> {
        self.feed_price(v.market, v.collateral_index)
    }

    /// The price of collateral `index` of `market` and when it was
    /// observed, read from the feed the market names, if it is no older than
    /// `max_age` and not dated after `now` by more than the run's price skew
    /// ([`Bridge::set_proved`]).
    fn price_within(
        &self,
        market: MarketId,
        index: CollateralIndex,
        now: Time,
        max_age: Time,
    ) -> Result<(u128, Time), Error> {
        let (price, at) = self.feed_price(market, index)?;
        if now.saturating_sub(at) > max_age || at.saturating_sub(now) > self.price_skew() {
            return Err(Error::StalePrice);
        }
        Ok((price, at))
    }

    /// The price of collateral `index` of `market` in its units per XMR, and
    /// when it was observed, as its feed has it: the feed must price XMR
    /// ([`crate::XMR_ASSET_ID`]) in that very token, and hold a price. The
    /// feed is the market's pinned `(feed_program, feed)`: only that
    /// actor's price is looked up (see [`Bridge::put_feed`]).
    pub(crate) fn feed_price(&self, market: MarketId, index: CollateralIndex) -> Result<(u128, Time), Error> {
        let m = self.market_ref(market)?;
        let spec = &m.collaterals.get(usize::from(index)).ok_or(Error::UnknownCollateral)?.spec;
        let feed = &self.feeds.get(&(spec.feed_program, spec.feed)).ok_or(Error::NoPrice)?.0;
        if feed.base_asset != crate::XMR_ASSET_ID || feed.quote_asset != spec.token {
            return Err(Error::WrongFeed);
        }
        let price = feed.collateral_per_xmr().ok_or(Error::NoPrice)?;
        Ok((price, feed.timestamp))
    }

    /// Put the price of the feed `account` of the oracle program `program`
    /// where the bridge reads prices from. On LEZ the program puts there
    /// what the feed's actor replied to `ReadPrice`, and only that (a reply
    /// is taken from the actor asked, which the market pins, or from no
    /// one); a client's dry run puts what it read off the account, and tests
    /// and simulations put it here.
    pub fn put_feed(&mut self, program: AccountId, account: AccountId, data: crate::PriceAccount) {
        let (key, data) = ((program, account), crate::feed::PriceState(data));
        if self.feeds.is_partial() {
            // Known, not changed: a feed's price is never the bridge's to write.
            self.feeds.load(key, Some(data)).expect("a partial table loads");
        } else {
            self.feeds.insert(key, data);
        }
    }

    pub(crate) fn vault_ref(&self, id: VaultId) -> Result<&Vault, Error> {
        self.vaults.get(&id).ok_or(Error::UnknownVault)
    }

    pub(crate) fn active_vault(&self, id: VaultId) -> Result<&Vault, Error> {
        let v = self.vault_ref(id)?;
        match v.status {
            VaultStatus::Active => Ok(v),
            _ => Err(Error::VaultNotActive),
        }
    }

    pub(crate) fn alloc_id(&mut self) -> u64 {
        let id = self.globals.next_id;
        self.globals.next_id += 1;
        id
    }

    pub(crate) fn add_bond(&mut self, token: AccountId, amount: Collateral) -> Result<(), Error> {
        let b = self.bonds.get(&token).copied().unwrap_or(0).checked_add(amount).ok_or(Error::Overflow)?;
        self.bonds.insert(token, b);
        Ok(())
    }

    pub(crate) fn take_bond(&mut self, token: AccountId, amount: Collateral) {
        if let Some(b) = self.bonds.get_mut(&token) {
            *b = b.saturating_sub(amount);
        }
    }

    /// Parse `tx` and check it is in the main chain of `v`'s market's source
    /// with the confirmations `v`'s rules ask.
    pub(crate) fn confirmed_tx(
        &self,
        chain: &impl ChainView,
        v: &Vault,
        tx: &TxEvidence,
        inclusion: &InclusionProof,
    ) -> Result<(Tx, Inclusion), Error> {
        self.check_source(v, chain)?;
        let min_confirmations = self.params_of(v)?.min_confirmations;
        let parsed = tx.parse()?;
        let at = chain.verify_inclusion(&parsed.hash, inclusion)?;
        if at.confirmations < min_confirmations {
            return Err(Error::NotEnoughConfirmations);
        }
        Ok((parsed, at))
    }

    /// What a user gets from `vault` for `amount` of XMR the operator failed
    /// to deliver: `(collateral, stake)`, the second in the market's stake
    /// token.
    ///
    /// An active vault pays the XMR value plus the penalty, at the current
    /// price (or the last one, if its feed has gone quiet: a dead feed must
    /// not let an operator ignore what it owes), capped at its collateral; a
    /// liquidated one pays its fixed pro-rata rate.
    pub(crate) fn default_payout(
        &self,
        vault: &Vault,
        amount: Piconero,
        now: Time,
    ) -> Result<(Collateral, Collateral), Error> {
        match &vault.status {
            VaultStatus::Liquidated(l) => {
                self.check_payouts(vault, now)?;
                liquidation_share(l, amount, vault.collateral)
            }
            _ => {
                let price = match self.vault_price(vault, now) {
                    Err(Error::StalePrice) => self.last_vault_price(vault)?.0,
                    p => p?,
                };
                let penalty = self.params_of(vault)?.penalty_bps;
                Ok((value(amount, penalised(price, penalty)?, false)?.min(vault.collateral), 0))
            }
        }
    }

    /// Take a payout `(collateral, stake)` out of `vault`.
    pub(crate) fn settle(&mut self, vault: VaultId, paid: (Collateral, Collateral)) {
        let v = self.vaults.get_mut(&vault).expect("vault");
        v.collateral -= paid.0;
        if let VaultStatus::Liquidated(l) = &mut v.status {
            l.stake_left -= paid.1;
        }
    }

    /// The effects paying `(collateral, stake)` from `vault` to `to`.
    pub(crate) fn pay_out(
        &self,
        vault: &Vault,
        to: AccountId,
        paid: (Collateral, Collateral),
    ) -> alloc::vec::Vec<Effect> {
        let mut effects = alloc::vec::Vec::new();
        if paid.0 > 0 {
            effects.push(Effect::PayCollateral {
                market: vault.market,
                token: self.token_of(vault).expect("vault's token"),
                to,
                amount: paid.0,
            });
        }
        if paid.1 > 0 {
            let m = &self.markets[&vault.market];
            let token = m.collaterals[usize::from(m.stake_index)].spec.token;
            effects.push(Effect::PayCollateral { market: vault.market, token, to, amount: paid.1 });
        }
        effects
    }
}

/// Collateral needed to back `obligations` at `ratio_bps`, rounded up.
pub(crate) fn required_collateral(obligations: u128, ratio_bps: u32, price: u128) -> Result<Collateral, Error> {
    mul_div(obligations * u128::from(ratio_bps), price, u128::from(PICONERO_PER_XMR) * 10_000, true)
        .ok_or(Error::Overflow)
}

/// The value of `amount` piconero at `price` collateral units per XMR.
pub(crate) fn value(amount: impl Into<u128>, price: u128, round_up: bool) -> Result<Collateral, Error> {
    mul_div(amount.into(), price, u128::from(PICONERO_PER_XMR), round_up).ok_or(Error::Overflow)
}

/// `price` increased by `bps`.
pub(crate) fn penalised(price: u128, bps: u32) -> Result<u128, Error> {
    mul_div(price, 10_000 + u128::from(bps), 10_000, false).ok_or(Error::Overflow)
}

/// A liquidated vault's payout for `amount`: its pro-rata share of the
/// collateral (capped after an under-collateralised or removal liquidation,
/// and at what is left) and of the stake drawn. Rounded down.
pub(crate) fn liquidation_share(
    l: &crate::Liquidation,
    amount: Piconero,
    collateral_left: Collateral,
) -> Result<(Collateral, Collateral), Error> {
    if l.obligations == 0 {
        return Ok((0, 0));
    }
    let share = mul_div(u128::from(amount), l.collateral, l.obligations, false).ok_or(Error::Overflow)?;
    let share = match l.cap_per_xmr {
        Some(cap) => share.min(value(amount, cap, false)?),
        None => share,
    };
    let stake = mul_div(u128::from(amount), l.stake_drawn, l.obligations, false).ok_or(Error::Overflow)?;
    Ok((share.min(collateral_left), stake.min(l.stake_left)))
}

/// `x` as a `u64`, at most `u64::MAX`.
pub(crate) fn saturating_u64(x: u128) -> u64 {
    u64::try_from(x).unwrap_or(u64::MAX)
}

pub(crate) fn done<T>(value: T) -> Outcome<T> {
    Outcome { value, effects: alloc::vec::Vec::new() }
}
