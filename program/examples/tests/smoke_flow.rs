use monero_lightclient::sim::SimWallet;
use rand::{rngs::StdRng, SeedableRng};
use zxmr_core::{
    monero::keys::Network, reserve_message, AttestationChoice, Change, CollateralSpec, Context, DepositTerms,
    Instruction, MarketParams, Program,
};
use zxmr_program_core::{attestation::PowMode, devnet, CLOCK_UNITS_PER_SECOND};

#[test]
/// The smoke test's flow, on the host.
fn the_smoke_flow_registers_a_vault() {
    let now_s = 1_765_000_000u64;
    let cp = devnet::checkpoint_from(now_s - 737 * 120);
    let mut relay = devnet::Relay::at(&cp);
    let mut att = cp.start(PowMode::Unchecked, now_s * 1000).unwrap();
    let mut p = Program::new(CLOCK_UNITS_PER_SECOND);
    let me = [7u8; 32];
    let ctx = Context { caller: me, now: now_s * 1000 };
    for _ in 0..2 {
        let h = relay.next(&[]);
        att.submit_header(&h.header, &h.tx_root, h.tx_count, ctx.now).unwrap();
    }
    let mut params = MarketParams::with_defaults(1000);
    params.timelock = 30_000;
    let spec = CollateralSpec {
        token: [9; 32],
        feed: [0xfe; 32],
        feed_program: [0xf0; 32],
        secure_ratio_bps: 15_000,
        liquidation_ratio_bps: 12_000,
        min_collateral: 0,
    };
    let choice =
        AttestationChoice { program: [0xa5; 32], config: att.config_hash(), image_id: [0; 32], exposure_cap: None };
    let a = Some(&att);
    p.execute(
        &ctx,
        Instruction::OpenMarket {
            attestation: choice,
            network: Network::Mainnet,
            params,
            collaterals: vec![spec],
            stake_index: 0,
            stake: 1_000_000_000,
        },
        a,
    )
    .unwrap();
    let change = Change::ApproveOperator { operator: me, cap: 1_000 * 1_000_000_000_000 };
    p.execute(&ctx, Instruction::Propose { market: 1, change }, None).unwrap();
    let ctx = Context { now: ctx.now + 31_000, ..ctx };
    p.execute(&ctx, Instruction::Execute { market: 1, change: 2 }, None).unwrap();
    let price = zxmr_core::PriceAccount {
        price: zxmr_core::feed::price_of(300_000_000).unwrap(),
        timestamp: ctx.now,
        ..zxmr_core::PriceAccount::new_xmr([9; 32], me)
    };
    p.bridge.put_feed([0xf0; 32], [0xfe; 32], price);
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
        None,
    );
    assert_eq!(o.unwrap().value, zxmr_core::Returned::Id(3));
}
