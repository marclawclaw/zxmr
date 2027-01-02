//! A depositor whose LEZ account is private (docs/private-accounts.md): with
//! `ZXMR_PRIVATE=<a private account of the wallet, holding native tokens>`,
//! it deposits into market 2 and redeems, signing nothing as a public
//! account. Its bond leaves its private balance and comes back to it, and
//! its zXMR lands in, and is burned from, its associated holding.

use monero_lightclient::sim::{random_key_image, SimTxBuilder, SimWallet};

use super::*;

/// Market 2 as the run left it, for the private depositor.
pub struct Setting<'a> {
    pub market: u64,
    pub vault: u64,
    /// The next id the bridge gives.
    pub next: u64,
    pub terms: DepositTerms,
    pub reserve: &'a SimWallet,
    pub domain: [u8; 32],
    pub catalog: &'a ProgramCatalog,
    pub depositor: AccountId,
}

/// A deposit and a redemption by `at.depositor`: each private transaction's measurements.
pub async fn run(
    s: &mut Smoke,
    relay: &mut devnet::Relay,
    rng: &mut StdRng,
    at: Setting<'_>,
) -> Result<Vec<proven::Proven>> {
    let me = at.depositor;
    let mut proven = Vec::new();
    let zxmr = AccountId::new(zxmr_definition(s.zxmr.value(), at.market));
    let holding = s.ata_holding(&me, &zxmr);
    let escrow = AccountId::new(escrow(s.zxmr.value(), at.market, &NATIVE_TOKEN));
    let held = s.native_balance(escrow).await?;
    println!("private depositor {me}: zXMR in {holding}");

    let request = Instruction::RequestDeposit { vault: at.vault, amount: XMR, terms: at.terms, curator_fee_bps: 0 };
    proven.push(s.execute_private(me, me, at.catalog, "request deposit (private depositor)", request, vec![]).await?);
    assert!(s.native_balance(escrow).await? > held, "the bond left the private balance");

    let tx = SimTxBuilder::new().spend(random_key_image(rng)).pay(at.reserve.address(), XMR).build(rng);
    let h = relay.next(&[tx.hash]);
    let block = relay.last;
    s.submit_header("header with the private depositor's payment", &h).await?;
    let h = relay.next(&[]);
    s.submit_header("header confirming it", &h).await?;
    let inclusion = relay.prove_in(&block, &tx.hash).ok_or(anyhow!("payment not in its block"))?;
    let message = deposit_message(&at.domain, at.next);
    let output = tx.prove_output(0, &message, rng);
    let check = CheckRequest::Payment { tx: tx.evidence.clone(), output, to: at.reserve.address(), message };
    let prove = Instruction::ProveDeposit { deposit: at.next, tx: tx.evidence.clone(), inclusion, output };
    proven.push(s.execute_private(me, me, at.catalog, "prove deposit (private depositor)", prove, vec![check]).await?);
    assert_eq!(s.native_balance(escrow).await?, held, "the bond left the escrow");

    // The operator's message, public as ever: it credits the private owner's associated holding.
    let (key_image, proof) = at.reserve.key_image_proof(&tx, 0, rng);
    let register = Instruction::RegisterDepositKeyImage { deposit: at.next, key_image, proof };
    s.execute("register key image (the private depositor's zXMR minted)", register).await?;
    assert_eq!(s.balance(holding).await?, u128::from(XMR), "the private depositor holds its zXMR");

    let address = SimWallet::random(rng).address();
    let redeem = Instruction::RequestRedemption { vault: at.vault, amount: XMR, address };
    proven.push(s.execute_private(me, me, at.catalog, "request redemption (private)", redeem, vec![]).await?);
    assert_eq!(s.balance(holding).await?, 0, "its zXMR is burned");
    Ok(proven)
}
