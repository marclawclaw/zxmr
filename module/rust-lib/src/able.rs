//! Whether an account can do what its role's buttons offer, known before one is pressed: the wallet can sign as
//! it, and it holds enough LGO for each fee. What is refused here would be refused on sending.

use serde_json::{json, Map, Value};

use crate::curate::fmt::{native_meta, units};
use crate::spending::{estimate, lgo, needed_for, FeeState, Spend};

/// What the role's buttons are greyed out for when the wallet cannot sign as its account.
pub const CANNOT_SIGN: &str = "Your LEZ wallet can't sign as this account. Select another (top of this page).";

/// `{ account, reason, short, fees }` of a role's `account` (hex). `reason` stops every send of the role; `short` has,
/// for each kind of send whose fee the account does not cover, why. `fees` is each kind's fee, for a send that takes
/// an amount too: `needed` (base units) has to be left beside the amount, `amount` says the fee. What was not read
/// (`held`, `fees`) says nothing.
pub fn view(account: &str, signs: bool, held: Option<u128>, fees: Option<&FeeState>) -> Value {
    let (mut short, mut each) = (Map::new(), Map::new());
    if let Some(fees) = fees {
        for &spend in Spend::ALL {
            // A market's token is made first, in a transaction of its own: the account has to hold both fees, or the
            // token is paid for and the market does not open.
            let token = if spend == Spend::OpenMarket { estimate(Spend::CreateToken, 1, fees) } else { 0 };
            let fee = estimate(spend, 1, fees) + token;
            let needed = needed_for(fee);
            let name = serde_json::to_value(spend).expect("a spend is a name");
            let name = name.as_str().expect("a spend is a name");
            each.insert(name.to_owned(), json!({ "needed": needed.to_string(), "amount": lgo(fee, 2) }));
            if let Some(held) = held.filter(|held| *held < needed) {
                short.insert(name.to_owned(), needs("Your account", held, fee).into());
            }
        }
    }
    json!({ "account": account, "reason": if signs { "" } else { CANNOT_SIGN }, "short": short, "fees": each })
}

/// That `who`, which holds `held`, does not cover `fee`.
pub fn needs(who: &str, held: u128, fee: u128) -> String {
    format!(
        "{who} has {}; this needs about {} for fees. Fund it first.",
        if held == 0 { "no LGO".to_owned() } else { units(held, Some(&native_meta())) },
        lgo(needed_for(fee), 2)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn short(held: Option<u128>, fees: Option<&FeeState>) -> Value {
        view("aa", true, held, fees)["short"].clone()
    }

    #[test]
    fn an_account_is_short_of_only_the_fees_it_cannot_pay() {
        let fees = FeeState { exec: 8, stor: 8 };
        let none = short(Some(0), Some(&fees));
        assert_eq!(none.as_object().unwrap().len(), Spend::ALL.len());
        assert_eq!(
            none["request_deposit"],
            "Your account has no LGO; this needs about 0.0036 LGO for fees. Fund it first."
        );
        // A deposit's fee is 2,879,136 and its proof's 26,810,256: this covers the first alone.
        let some = short(Some(10_000_000), Some(&fees));
        assert_eq!(some.get("request_deposit"), None);
        assert_eq!(
            some["prove_deposit"],
            "Your account has 0.01 LGO; this needs about 0.034 LGO for fees. Fund it first."
        );
        assert_eq!(short(Some(1_000_000_000_000), Some(&fees)), json!({}));
        // A fee is said whatever the account holds: a quarter more has to be there for it.
        let fee = &view("aa", true, None, Some(&fees))["fees"]["request_deposit"];
        assert_eq!(*fee, json!({ "needed": "3598920", "amount": "0.0029 LGO" }));
    }

    #[test]
    fn opening_a_market_has_to_pay_for_its_token_too() {
        let fees = FeeState { exec: 8, stor: 8 };
        let open = estimate(Spend::OpenMarket, 1, &fees);
        let both = open + estimate(Spend::CreateToken, 1, &fees);
        assert!(short(Some(needed_for(both) - 1), Some(&fees))["open_market"].is_string());
        assert_eq!(short(Some(needed_for(both)), Some(&fees)).get("open_market"), None);
    }

    #[test]
    fn what_was_not_read_stops_nothing() {
        assert_eq!(short(None, Some(&FeeState { exec: 8, stor: 8 })), json!({}));
        assert_eq!(short(Some(0), None), json!({}));
    }

    #[test]
    fn an_account_the_wallet_cannot_sign_as_says_what_to_do() {
        assert_eq!(view("aa", false, None, None)["reason"], CANNOT_SIGN);
        assert_eq!(view("aa", true, None, None)["reason"], "");
    }

    #[test]
    fn every_spend_is_listed_once() {
        for &spend in Spend::ALL {
            assert_eq!(Spend::ALL.iter().filter(|&&s| s == spend).count(), 1, "{spend:?}");
        }
    }
}
