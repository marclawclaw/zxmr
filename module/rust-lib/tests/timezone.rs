//! The time zone setting at the process level: the machine's own zone is the default, and what `apply` sets
//! is what the next text uses, with no restart. (Its own test binary, one test: it changes the process's
//! zone and environment.)

use zxmr_module::timefmt;

/// 2027-01-12 14:05:00 UTC.
const WINTER: u64 = 1_799_762_700;
/// 2026-07-12 14:05:00 UTC.
const SUMMER: u64 = 1_783_865_100;

#[test]
fn local_is_the_default_and_what_was_applied_is_what_the_next_text_uses() {
    // The machine's zone as any program reads it (`TZ`), so the test does not depend on the machine's.
    std::env::set_var("TZ", "Europe/Paris");
    assert!(matches!(timefmt::parse("").unwrap(), timefmt::Zone::Local));
    timefmt::apply("");
    assert_eq!(timefmt::local_name(), "Europe/Paris");
    // The zone of the date shown, not of today.
    assert_eq!(timefmt::moment(WINTER), "12 Jan 2027, 15:05 CET");
    assert_eq!(timefmt::moment(SUMMER), "12 Jul 2026, 16:05 CEST");

    timefmt::apply("UTC");
    assert_eq!(timefmt::moment(WINTER), "12 Jan 2027, 14:05 UTC");
    timefmt::apply("Asia/Kolkata");
    assert_eq!(timefmt::moment(WINTER), "12 Jan 2027, 19:35 IST");
    // A setting written by hand that means nothing leaves the machine's zone, and the times still show.
    timefmt::apply("Nowhere/Atall");
    assert_eq!(timefmt::moment(WINTER), "12 Jan 2027, 15:05 CET");
}
