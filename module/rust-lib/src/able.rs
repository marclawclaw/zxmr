//! Whether an account can do what its role's buttons offer, known before one is pressed: the wallet can sign as
//! it, and it holds enough LGO for each fee. What is refused here would be refused on sending.

use serde_json::{json, Map, Value};

use crate::curate::fmt::{native_meta, units};
use crate::spending::{estimate, kept_for, lgo, FeeState, Spend};

/// What the role's buttons are greyed out for when the wallet cannot sign as its account.
pub const CANNOT_SIGN: &str = "Your LEZ wallet can't sign as this account. Select another (top of this page).";

/// `{ account, reason, short }` of a role's `account` (hex). `reason` stops every send of the role; `short` has,
/// for each kind of send whose fee the account does not cover, why. What was not read (`held`, `fees`) says nothing.
pub fn view(account: &str, signs: bool, held: Option<u128>, fees: Option<&FeeState>) -> Value {
    let mut short = Map::new();
    if let (Some(held), Some(fees)) = (held, fees) {
        for &spend in Spend::ALL {
            let fee = estimate(spend, 1, fees);
            if held < kept_for(fee) {
                let name = serde_json::to_value(spend).expect("a spend is a name");
                short.insert(name.as_str().expect("a spend is a name").to_owned(), needs(held, fee).into());
            }
        }
    }
    json!({ "account": account, "reason": if signs { "" } else { CANNOT_SIGN }, "short": short })
}

fn needs(held: u128, fee: u128) -> String {
    format!(
        "Your account has {}; this costs about {} in fees. Fund it first.",
        if held == 0 { "no LGO".to_owned() } else { units(held, Some(&native_meta())) },
        lgo(fee, 2)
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
            "Your account has no LGO; this costs about 0.0029 LGO in fees. Fund it first."
        );
        // A deposit's fee is 2,879,136 and its proof's 26,810,256: this covers the first alone.
        let some = short(Some(10_000_000), Some(&fees));
        assert_eq!(some.get("request_deposit"), None);
        assert_eq!(
            some["prove_deposit"],
            "Your account has 0.01 LGO; this costs about 0.027 LGO in fees. Fund it first."
        );
        assert_eq!(short(Some(1_000_000_000_000), Some(&fees)), json!({}));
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
