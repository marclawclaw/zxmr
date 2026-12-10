use rand::{rngs::StdRng, SeedableRng};
use zxmr_core::{
    monero::keys::Network, reserve_message, Change, CollateralSpec, Context, DepositTerms, Instruction, MarketParams,
    Program,
};
use zxmr_monero::sim::SimWallet;
use zxmr_program_core::UncheckedPow;
use zxmr_program_core::{devnet, CLOCK_UNITS_PER_SECOND};
#[test]
/// The smoke test's flow, on the host: it registers a vault here, where the
/// guest runs out of cycles (see README.md).
fn the_smoke_flow_registers_a_vault() {
    let now_s = 1_765_000_000u64;
    let cp = devnet::checkpoint_from(now_s - 737 * 120);
    let mut relay = devnet::Relay::at(&cp);
    let mut p = Program::new(cp.chain().unwrap(), CLOCK_UNITS_PER_SECOND);
    let me = [7u8; 32];
    let ctx = Context { caller: me, now: now_s * 1000, monero_tip: None };
    for _ in 0..2 {
        p.execute(&ctx, relay.next(&[]), &UncheckedPow).unwrap();
    }
    let mut params = MarketParams::with_defaults(1000);
    params.timelock = 30_000;
    let spec = CollateralSpec { token: [9; 32], feed: me, secure_ratio_bps: 15_000, liquidation_ratio_bps: 12_000 };
    p.execute(
        &ctx,
        Instruction::OpenMarket {
            network: Network::Mainnet,
            params,
            collaterals: vec![spec],
            stake_index: 0,
            stake: 1_000_000_000,
        },
        &UncheckedPow,
    )
    .unwrap();
    let change = Change::ApproveOperator { operator: me, cap: 1_000 * 1_000_000_000_000 };
    p.execute(&ctx, Instruction::Propose { market: 1, change }, &UncheckedPow).unwrap();
    let ctx = Context { now: ctx.now + 31_000, ..ctx };
    p.execute(&ctx, Instruction::Execute { market: 1, change: 2 }, &UncheckedPow).unwrap();
    p.execute(&ctx, Instruction::SetPrice { market: 1, index: 0, collateral_per_xmr: 300_000_000 }, &UncheckedPow)
        .unwrap();
    let reserve = SimWallet::random(&mut StdRng::seed_from_u64(7));
    let domain = p.bridge.market(1).unwrap().domain;
    let ownership = reserve.sign(reserve_message(&domain, &me).as_bytes(), &mut StdRng::seed_from_u64(8));
    let o = p.execute(
        &ctx,
        Instruction::RegisterVault {
            market: 1,
            collateral_index: 0,
            reserve_address: reserve.address(),
            ownership,
            collateral: 10_000_000_000,
            terms: DepositTerms { bond_bps: 100, operator_fee_bps: 0 },
        },
        &UncheckedPow,
    );
    assert_eq!(o.unwrap().value, zxmr_core::Returned::Id(3));
}
