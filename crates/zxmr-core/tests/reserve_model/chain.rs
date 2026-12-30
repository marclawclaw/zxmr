//! Monero as the scenarios see it: a fixed menu of transactions, each not
//! mined, mined (and deep enough), or orphaned.

use monero_lightclient::{
    block::InclusionProof,
    chain::{BlockStatus, ChainView, Inclusion},
    key_image::KeyImageProof,
    keys::{Address, Network},
    payment::OutputProof,
    sim::{random_key_image, SimTx, SimTxBuilder, SimWallet},
    Error, Hash,
};
use zxmr_core::{deposit_message, spend_message, surplus_message, CheckRequest, Checked, Piconero, RequestId, VaultId};

use super::common::{World, XMR};

/// The fee of every transaction on the menu, within the market's `max_spend_fee`.
pub const FEE: Piconero = 1_000;

/// Who an output pays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Payee {
    /// The address every redemption asks to be paid at.
    Redeemer,
    /// The reserve of vault `0` or `1` of [`Menu::vaults`].
    Reserve(usize),
    /// The operator's own pocket.
    Thief,
}

pub struct Out {
    pub to: Payee,
    pub amount: Piconero,
    /// Made for `spend_message` of the vault the transaction spends from.
    pub proof: OutputProof,
    /// For an output to a reserve: its key image and the proof.
    pub key_image: Option<(Hash, KeyImageProof)>,
}

pub struct Tx {
    pub name: &'static str,
    /// The vault (index) whose operator justifies it.
    pub vault: usize,
    pub sim: SimTx,
    pub inputs: Vec<Hash>,
    pub outs: Vec<Out>,
    /// Proofs that output 0 pays a deposit, by deposit id; for "deposit" only.
    pub deposit_proofs: Vec<(RequestId, OutputProof)>,
    /// A proof that output 0 is a surplus; for "surplus" only.
    pub surplus_proof: Option<OutputProof>,
}

/// The transactions a scenario may mine, and the proofs made with them.
pub struct Menu {
    pub vaults: [VaultId; 2],
    pub redeemer: Address,
    pub txs: Vec<Tx>,
    /// The key image of vault 0's first output: 4 XMR, live from the start.
    pub first: Hash,
    pub checked: Checked,
}

impl Menu {
    /// Build the transactions named in `names`. Unless said otherwise each
    /// spends vault 0's first output (4 XMR) and returns the change.
    pub fn new(
        w: &mut World,
        wallets: &[SimWallet; 2],
        vaults: [VaultId; 2],
        first: Hash,
        names: &[&'static str],
    ) -> Menu {
        use Payee::{Redeemer, Reserve, Thief};
        let redeemer = SimWallet::random(&mut w.rng).address();
        let thief = SimWallet::random(&mut w.rng).address();
        let mut menu = Menu { vaults, redeemer, txs: Vec::new(), first, checked: Checked::default() };
        let mut requests = Vec::new();
        for &name in names {
            // (inputs, what it pays besides change to reserve 0)
            let outside = random_key_image(&mut w.rng);
            let (inputs, pays, change): (Vec<Hash>, Vec<(Payee, Piconero)>, bool) = match name {
                "pay 1" => (vec![first], vec![(Redeemer, XMR)], true),
                "pay 1+1" => (vec![first], vec![(Redeemer, XMR), (Redeemer, XMR)], true),
                "pay 2" => (vec![first], vec![(Redeemer, 2 * XMR)], true),
                "hand over 3" => (vec![first], vec![(Reserve(1), 3 * XMR)], true),
                "steal" => (vec![first], vec![(Thief, 2 * XMR)], true),
                "hand over 2" => (vec![first], vec![(Reserve(1), 2 * XMR)], true),
                "pay 1 and hand over 2" => (vec![first], vec![(Redeemer, XMR), (Reserve(1), 2 * XMR)], true),
                // Another transaction spending the same output: only one of the two is ever mined.
                "pay 1 instead" => (vec![first], vec![(Redeemer, XMR)], true),
                // These spend the change of "pay 1".
                "then pay 1" => (vec![menu.change_of("pay 1").0], vec![(Redeemer, XMR)], true),
                "then steal" => (vec![menu.change_of("pay 1").0], vec![(Thief, XMR)], true),
                "pay 1 from outside" => (vec![outside], vec![(Redeemer, XMR), (Thief, 1)], false),
                "hand over 2 from outside" => (vec![outside], vec![(Reserve(1), 2 * XMR), (Thief, 1)], false),
                "surplus" | "deposit 1" => (vec![outside], vec![(Reserve(0), XMR), (Thief, 1)], false),
                // The accepting operator spends what "hand over 2" paid it.
                "steal the handover" => {
                    let paid = &menu.tx("hand over 2").outs[0];
                    (vec![paid.key_image.expect("to a reserve").0], vec![(Thief, 2 * XMR - FEE)], false)
                }
                _ => panic!("no transaction {name:?} on the menu"),
            };
            let vault = usize::from(name == "steal the handover");
            let address = |p: Payee| match p {
                Redeemer => redeemer,
                Reserve(v) => wallets[v].address(),
                Thief => thief,
            };
            let mut builder = SimTxBuilder::new().fee(FEE);
            for ki in &inputs {
                builder = builder.spend(*ki);
            }
            let mut to = pays.clone();
            if change {
                let paid: Piconero = pays.iter().map(|p| p.1).sum();
                let from = if inputs[0] == first { 4 * XMR } else { menu.change_of("pay 1").1 };
                to.push((Reserve(0), from - paid - FEE));
            }
            for &(p, amount) in &to {
                builder = builder.pay(address(p), amount);
            }
            let sim = builder.build(&mut w.rng);
            let domain = w.vault_domain(vaults[vault]);
            let mut prove = |index: u32, message: Hash, p: Payee| {
                let proof = sim.prove_output(index, &message, &mut w.rng);
                requests.push(CheckRequest::Payment {
                    tx: sim.evidence.clone(),
                    output: proof,
                    to: address(p),
                    message,
                });
                proof
            };
            let spend = spend_message(&domain, vaults[vault], &sim.hash);
            let proofs: Vec<OutputProof> =
                to.iter().enumerate().map(|(i, &(p, _))| prove(i as u32, spend, p)).collect();
            let mut deposit_proofs = Vec::new();
            let mut surplus_proof = None;
            if name == "deposit 1" {
                let next = w.bridge.globals().next_id;
                for id in next..next + 8 {
                    deposit_proofs.push((id, prove(0, deposit_message(&domain, id), Reserve(0))));
                }
            }
            if name == "surplus" {
                surplus_proof = Some(prove(0, surplus_message(&domain, vaults[0]), Reserve(0)));
            }
            let outs = to
                .iter()
                .zip(proofs)
                .enumerate()
                .map(|(i, (&(to, amount), proof))| {
                    let key_image = match to {
                        Reserve(v) => {
                            let (key_image, proof) = wallets[v].key_image_proof(&sim, i as u32, &mut w.rng);
                            requests.push(CheckRequest::KeyImage {
                                one_time_key: sim.one_time_keys[i],
                                key_image,
                                proof,
                            });
                            Some((key_image, proof))
                        }
                        _ => None,
                    };
                    Out { to, amount, proof, key_image }
                })
                .collect();
            menu.txs.push(Tx { name, vault, sim, inputs, outs, deposit_proofs, surplus_proof });
        }
        // The curve arithmetic is done once, here, by the code that does it for the bridge.
        menu.checked = Checked::check(&requests).expect("the menu's own proofs");
        menu
    }

    /// The key image and amount of the change of transaction `name`.
    fn change_of(&self, name: &str) -> (Hash, Piconero) {
        let change = self.tx(name).outs.last().expect("outputs");
        (change.key_image.expect("to a reserve").0, change.amount)
    }

    pub fn tx<'a>(&'a self, name: &str) -> &'a Tx {
        self.txs.iter().find(|t| t.name == name).unwrap_or_else(|| panic!("the scenario needs {name:?} first"))
    }

    /// Every key image a reserve can have, with the transaction that made the
    /// output, if it is on the menu, and the output's name.
    pub fn reserve_outputs(&self) -> impl Iterator<Item = (Hash, Option<usize>, String)> + '_ {
        let made = self.txs.iter().enumerate().flat_map(|(t, tx)| {
            tx.outs.iter().enumerate().filter_map(move |(i, o)| {
                o.key_image.map(|(ki, _)| (ki, Some(t), format!("output {i} of {:?}", tx.name)))
            })
        });
        core::iter::once((self.first, None, "the first output".into())).chain(made)
    }
}

/// Where a menu transaction is. `u8`: how many blocks it has been in, so that
/// one mined again after a reorganisation is in another block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Unmined,
    Mined(u8),
    Orphaned(u8),
}

/// The chain the attestation shows the bridge.
#[derive(Clone)]
pub struct ModelChain<'a> {
    pub menu: &'a Menu,
    pub at: Vec<Place>,
    pub attestation: Hash,
}

impl ModelChain<'_> {
    pub fn mined(&self, t: usize) -> bool {
        matches!(self.at[t], Place::Mined(_))
    }

    /// Whether Monero would take transaction `t` now: not mined, no input
    /// spent, and every reserve output it spends exists.
    pub fn can_mine(&self, t: usize) -> bool {
        let tx = &self.menu.txs[t];
        let spent = |ki: &Hash| (0..self.at.len()).any(|u| self.mined(u) && self.menu.txs[u].inputs.contains(ki));
        !self.mined(t)
            && tx.inputs.iter().all(|ki| {
                let made_by = self.menu.reserve_outputs().find(|(k, _, _)| k == ki).and_then(|(_, by, _)| by);
                !spent(ki) && made_by.is_none_or(|u| self.mined(u))
            })
    }

    /// Whether no mined transaction spends an output of `t`.
    pub fn is_leaf(&self, t: usize) -> bool {
        let made: Vec<Hash> = self.menu.txs[t].outs.iter().filter_map(|o| o.key_image.map(|k| k.0)).collect();
        !(0..self.at.len()).any(|u| self.mined(u) && self.menu.txs[u].inputs.iter().any(|ki| made.contains(ki)))
    }

    fn block(t: usize, times: u8) -> Hash {
        let mut hash = [0xB0; 32];
        (hash[0], hash[1]) = (t as u8, times);
        hash
    }
}

impl ChainView for ModelChain<'_> {
    fn verify_inclusion(&self, tx_hash: &Hash, _: &InclusionProof) -> Result<Inclusion, Error> {
        let t = self.menu.txs.iter().position(|t| t.sim.hash == *tx_hash).ok_or(Error::NotInMainChain)?;
        match self.at[t] {
            Place::Mined(n) => {
                Ok(Inclusion { block_hash: Self::block(t, n), height: 1, timestamp: 1, confirmations: 1_000 })
            }
            _ => Err(Error::NotInMainChain),
        }
    }

    fn block_status(&self, hash: &Hash) -> BlockStatus {
        let (t, n) = (usize::from(hash[0]), hash[1]);
        match self.at.get(t) {
            Some(Place::Mined(m)) if *m == n => BlockStatus::Main,
            Some(Place::Mined(m) | Place::Orphaned(m)) if n <= *m => BlockStatus::Orphaned,
            _ => BlockStatus::Unknown,
        }
    }

    fn attestation(&self) -> Hash {
        self.attestation
    }

    fn network(&self) -> Network {
        Network::Mainnet
    }

    fn max_fork_depth(&self) -> u64 {
        50
    }
}
