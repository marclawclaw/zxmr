//! How the curator's pages write amounts, ratios, times and accounts: the
//! formatters of the view's `Zxmr.js` that Curate used, on integers, so an
//! amount of any size reads exactly (the view's doubles are exact only to
//! 2^53). The strings are the ones the pages always showed.

use std::collections::BTreeMap;

use super::model::TokenMeta;

/// Piconero in one XMR.
pub const PICONERO: u128 = 1_000_000_000_000;
/// XMR's decimals.
pub const DECIMALS: usize = 12;
/// LEZ's native token as a collateral id: all zeros.
pub const NATIVE_TOKEN: &str = "0000000000000000000000000000000000000000000000000000000000000000";
const HOUR_MS: u64 = 3_600_000;
const DAY_MS: u64 = 24 * HOUR_MS;

/// The native token's symbol and decimals, as LEZ's wallet shows them.
pub fn native_meta() -> TokenMeta {
    TokenMeta { symbol: Some("LGO".into()), decimals: Some(9) }
}

/// Digits grouped by threes: `3412090` is `3,412,090`.
pub fn group(digits: &str) -> String {
    let parts: Vec<&str> = digits.as_bytes().rchunks(3).rev().map(|c| std::str::from_utf8(c).unwrap_or("")).collect();
    parts.join(",")
}

/// A whole number, grouped.
pub fn count(n: u128) -> String {
    group(&n.to_string())
}

/// `n / 10^decimals` as text with exactly `digits` decimals, rounded half up
/// (what `toFixed` does on the exact value).
pub fn fixed(n: u128, decimals: u32, digits: u32) -> String {
    let all = if decimals <= digits {
        n.saturating_mul(10u128.pow(digits - decimals))
    } else {
        match 10u128.checked_pow(decimals - digits) {
            Some(d) => n / d + u128::from(n % d >= d / 2),
            None => 0,
        }
    };
    let (whole, frac) = split_decimal(all, digits);
    if digits == 0 {
        whole
    } else {
        format!("{whole}.{frac}")
    }
}

fn split_decimal(all: u128, digits: u32) -> (String, String) {
    let s = all.to_string();
    let d = digits as usize;
    let s = if s.len() <= d { format!("{}{s}", "0".repeat(d + 1 - s.len())) } else { s };
    let cut = s.len() - d;
    (s[..cut].to_owned(), s[cut..].to_owned())
}

/// Cut trailing zeros and a bare point.
fn trim_zeros(s: &str) -> String {
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        s.to_owned()
    }
}

/// Piconero as XMR for reading: at most `digits` decimals, trailing zeros
/// cut, the whole part grouped.
pub fn xmr(piconero: u128, digits: u32) -> String {
    let s = trim_zeros(&fixed(piconero, DECIMALS as u32, digits));
    match s.split_once('.') {
        Some((w, f)) => format!("{}.{f}", group(w)),
        None => group(&s),
    }
}

/// Piconero as "1.25 XMR".
pub fn xmr_amount(piconero: u128, digits: u32) -> String {
    format!("{} XMR", xmr(piconero, digits))
}

/// "0.25" is 25 basis points; text with up to 2 decimals. `None` if the text
/// is not a percentage, or is above `max`.
pub fn parse_bps(text: &str, max: u64) -> Option<u64> {
    let t = &*ungroup(text)?;
    let (whole, frac) = match t.split_once('.') {
        Some((w, f)) => (w, f),
        None => (t, ""),
    };
    if whole.is_empty()
        || !whole.bytes().all(|b| b.is_ascii_digit())
        || frac.len() > 2
        || !frac.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    if t.contains('.') && frac.is_empty() {
        return None;
    }
    let w: u64 = whole.parse().ok()?;
    let f: u64 = if frac.is_empty() { 0 } else { format!("{frac:0<2}").parse().ok()? };
    let b = w.checked_mul(100)?.checked_add(f)?;
    (b <= max).then_some(b)
}

/// Why text whose comma does not group thousands is refused.
pub const DECIMAL_COMMA: &str =
    "Write the decimals after a point, as in 1.5: a comma only groups thousands, as in 1,000.";

/// A typed number without the commas that group its thousands ("1,000.5" is
/// "1000.5"). `None` if a comma stands anywhere else: "1,5" is somebody's one
/// and a half, and must not be read as 15.
pub fn ungroup(text: &str) -> Option<String> {
    let t = text.trim();
    if !t.contains(',') {
        return Some(t.to_owned());
    }
    let (whole, frac) = t.split_once('.').map_or((t, None), |(w, f)| (w, Some(f)));
    let mut groups = whole.split(',');
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    let first = groups.next().filter(|g| (1..=3).contains(&g.len()) && digits(g) && !g.starts_with('0'));
    if first.is_none() || !groups.all(|g| g.len() == 3 && digits(g)) || frac.is_some_and(|f| f.contains(',')) {
        return None;
    }
    Some(t.replace(',', ""))
}

/// A decimal amount of XMR ("2.5", "1,000") as piconero; `None` if it
/// is not an amount of XMR (more than 12 decimals, or above a `u64`).
pub fn parse_xmr(text: &str) -> Option<u64> {
    parse_decimal(&ungroup(text)?, DECIMALS as u32).and_then(|v| u64::try_from(v).ok())
}

/// Text as a whole number of units with `decimals` decimals: "1.5" with 6 is
/// 1,500,000. `None` if it is not one, or is above a `u128`.
pub fn parse_decimal(t: &str, decimals: u32) -> Option<u128> {
    let (whole, frac) = match t.split_once('.') {
        Some((w, f)) => (w, f),
        None => (t, ""),
    };
    if !whole.bytes().all(|b| b.is_ascii_digit()) || !frac.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if whole.is_empty() && frac.is_empty() {
        return None;
    }
    if frac.len() > decimals as usize {
        return None;
    }
    let digits = format!("{whole}{frac:0<width$}", width = decimals as usize);
    let digits = digits.trim_start_matches('0');
    if digits.is_empty() {
        return Some(0);
    }
    digits.parse().ok()
}

/// Basis points as a percentage: 1000 is "10%", 25 is "0.25%".
pub fn bps(b: u64) -> String {
    let (w, f) = (b / 100, b % 100);
    match f {
        0 => format!("{w}%"),
        f if f % 10 == 0 => format!("{w}.{}%", f / 10),
        f => format!("{w}.{f:02}%"),
    }
}

/// A ratio as a whole percent, or the dash when there is none.
pub fn percent(p: Option<u128>) -> String {
    p.map_or_else(|| "—".to_owned(), |p| format!("{p}%"))
}

/// Digits after a cut: a decimal string with its trailing zeros cut, down to
/// two decimals ("0.500000" is "0.50", "0.000040" is "0.00004").
fn keep_two(s: &str) -> String {
    let Some((whole, frac)) = s.split_once('.') else { return s.to_owned() };
    let trimmed = frac.trim_end_matches('0');
    let keep = if trimmed.len() < 2 && frac.len() >= 2 { &frac[..2] } else { trimmed };
    if keep.is_empty() {
        whole.to_owned()
    } else {
        format!("{whole}.{keep}")
    }
}

/// The least collateral of a vault for reading: the amount with its symbol,
/// or "no minimum" for 0.
pub fn minimum(v: u128, meta: Option<&TokenMeta>) -> String {
    if v == 0 {
        "no minimum".to_owned()
    } else {
        units(v, meta)
    }
}

/// A collateral amount (raw units of a token) for reading, with its symbol.
/// `meta` is what the view knows of the token. Decimals as a person wants
/// them: none from 1,000 up, two from 1 (2.50, 0.00), every digit up to six
/// below 1 (0.00004); a token with no symbol known says "units".
pub fn units(v: u128, meta: Option<&TokenMeta>) -> String {
    let sym =
        meta.and_then(|m| m.symbol.as_deref()).filter(|s| !s.is_empty()).map(|s| format!(" {s}")).unwrap_or_default();
    match meta.and_then(|m| m.decimals) {
        Some(d) if d > 0 => {
            let scale = 10u128.checked_pow(d);
            let ge = |k: u128| scale.is_some_and(|s| v / s >= k);
            let text = if ge(1000) {
                fixed(v, d, 0)
            } else if ge(1) || v == 0 {
                fixed(v, d, d.min(2))
            } else {
                keep_two(&fixed(v, d, d.min(6)))
            };
            let (whole, frac) = match text.split_once('.') {
                Some((w, f)) => (w.to_owned(), Some(f.to_owned())),
                None => (text, None),
            };
            format!("{}{}{sym}", group(&whole), frac.map(|f| format!(".{f}")).unwrap_or_default())
        }
        known => {
            let suffix = if !sym.is_empty() {
                sym
            } else if known.is_some() {
                String::new()
            } else {
                " units".to_owned()
            };
            format!("{}{suffix}", group(&v.to_string()))
        }
    }
}

/// A span in milliseconds: "3 days 4 h", "1 h 5 min", "40 min", "30 s".
pub fn duration(ms: u64) -> String {
    let s = (ms + 500) / 1000;
    let (d, mut h, m) = (s / 86_400, (s % 86_400) / 3600, (s % 3600) / 60);
    if d >= 2 {
        return if h > 0 { format!("{d} days {h} h") } else { format!("{d} days") };
    }
    if d == 1 {
        h += 24;
    }
    if h > 0 {
        return if m > 0 { format!("{h} h {m} min") } else { format!("{h} h") };
    }
    if m > 0 {
        return format!("{m} min");
    }
    format!("{s} s")
}

/// "in 3 h" or "3 h ago", from `now` (ms).
pub fn relative(when: u64, now: u64) -> String {
    if when >= now {
        format!("in {}", duration(when - now))
    } else {
        format!("{} ago", duration(now - when))
    }
}

/// "2026-12-15 11:00 CET": `ms` in the time zone chosen in Settings ([`crate::timefmt`]).
pub fn when_text(ms: u64) -> String {
    crate::timefmt::numeric(ms / 1000)
}

/// "in 3 days 4 h (2026-12-15 11:00 CET)".
pub fn when_within(ms: u64, now: u64) -> String {
    format!("{} ({})", relative(ms, now), when_text(ms))
}

/// An hour, a day: the units a period is typed in.
pub fn unit_ms(days: bool) -> u64 {
    if days {
        DAY_MS
    } else {
        HOUR_MS
    }
}

/// `abcd…wxyz`: ids are lower-cased hex, anything else (an address) keeps
/// its case.
pub fn short(v: &str, n: usize) -> String {
    let t = v.strip_prefix("0x").unwrap_or(v);
    let is_hex = t.bytes().all(|b| b.is_ascii_hexdigit());
    let h: String = if is_hex { t.to_ascii_lowercase() } else { v.to_owned() };
    let chars: Vec<char> = h.chars().collect();
    if chars.len() <= 2 * n + 1 {
        h
    } else {
        format!("{}…{}", chars[..n].iter().collect::<String>(), chars[chars.len() - n..].iter().collect::<String>())
    }
}

/// An account with its name, if the view knows one, as the LEZ App shows it: the name, then the base58
/// address cut to its first 6 and last 4 characters (`North · 7VDm7Y…oain`), or the address alone. The
/// hex of an account is never in a sentence a person reads.
pub fn name_of(account: &str, names: &BTreeMap<String, String>) -> String {
    let h = hex(account);
    let at = crate::address::account_short(&h);
    match names.get(&h).filter(|n| !n.is_empty()) {
        Some(n) => format!("{n} · {at}"),
        None => at,
    }
}

/// An account's name where the view knows one, else "Account 3eHk" (the first 4 characters of its base58
/// address): what a list of accounts calls each, with the address cut short beside it.
pub fn display_name(account: &str, names: &BTreeMap<String, String>) -> String {
    let h = hex(account);
    match names.get(&h).filter(|n| !n.is_empty()) {
        Some(n) => n.clone(),
        None => format!("Account {}", crate::address::account_address(&h).chars().take(4).collect::<String>()),
    }
}

/// What `v` names as an id in lower-case hex: an address (base58, as the LEZ App shows it) or 64 hexadecimal digits
/// are both taken; any other text is returned as `hex` leaves it, for the caller to refuse.
pub fn account_hex(v: &str) -> String {
    crate::address::hex_of(v).unwrap_or_else(|_| hex(v))
}

/// An account or token id as lower-case hex with no prefix.
pub fn hex(v: &str) -> String {
    v.trim().strip_prefix("0x").unwrap_or(v.trim()).to_ascii_lowercase()
}

/// 64 hexadecimal digits.
pub fn is_account(v: &str) -> bool {
    v.len() == 64 && v.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A token as an id: `native` (and `lgo`) is the all-zero id.
pub fn token_id(token: &str) -> String {
    let t = account_hex(token);
    if t == "native" || t == "lgo" {
        NATIVE_TOKEN.to_owned()
    } else {
        t
    }
}

/// How a call names a token: `native` for LEZ's, else its hex.
pub fn token_arg(token: &str) -> String {
    if hex(token) == NATIVE_TOKEN {
        "native".to_owned()
    } else {
        hex(token)
    }
}

/// What the view knows of a token: the native token's, or `metas[token]`.
pub fn token_meta(token: &str, metas: &BTreeMap<String, TokenMeta>) -> Option<TokenMeta> {
    if hex(token) == NATIVE_TOKEN {
        return Some(native_meta());
    }
    metas.get(&hex(token)).cloned()
}

/// A collateral's name: the native token's symbol, marked native; a token's
/// symbol, or its short id.
pub fn token_label(token: &str, metas: &BTreeMap<String, TokenMeta>) -> String {
    if hex(token) == NATIVE_TOKEN {
        return "LGO (native)".to_owned();
    }
    match metas.get(&hex(token)).and_then(|m| m.symbol.as_deref()).filter(|s| !s.is_empty()) {
        Some(s) => s.to_owned(),
        None => format!("token {}", crate::address::account_short(&hex(token))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usdl() -> TokenMeta {
        TokenMeta { symbol: Some("USDL".into()), decimals: Some(6) }
    }

    #[test]
    fn groups_and_xmr() {
        assert_eq!(group("3412090"), "3,412,090");
        assert_eq!(group("12"), "12");
        assert_eq!(xmr(1_250_000_000_000, 4), "1.25");
        assert_eq!(xmr(600_000_000_000_000, 2), "600");
        assert_eq!(xmr(1_000_000_000_000_000_000, 2), "1,000,000");
        assert_eq!(xmr(1, 12), "0.000000000001");
        assert_eq!(xmr(1, 4), "0");
        // Rounded half up, as toFixed does on the exact value.
        assert_eq!(xmr(1_235_000_000_000, 2), "1.24");
        assert_eq!(xmr(1_234_999_999_999, 2), "1.23");
        assert_eq!(xmr(18_000_000_000_000_001, 12), "18,000.000000000001");
    }

    #[test]
    fn parses_amounts_and_percentages() {
        assert_eq!(parse_xmr("2.5"), Some(2_500_000_000_000));
        assert_eq!(parse_xmr("10,000"), Some(10_000_000_000_000_000));
        assert_eq!(parse_xmr("1,234,567.5"), Some(1_234_567_500_000_000_000));
        // A comma for the decimals is refused, never dropped: "1,5" is not 15.
        for t in ["1,5", "0,5", "0,500", "1,50", "1,5000", "1000,000", ",5", "1,", "1,,000", "1.000,5"] {
            assert_eq!(parse_xmr(t), None, "{t}");
        }
        assert_eq!(parse_xmr(".5"), Some(500_000_000_000));
        assert_eq!(parse_xmr("5."), Some(5_000_000_000_000));
        assert_eq!(parse_xmr("18000.000000000001"), Some(18_000_000_000_000_001));
        assert_eq!(parse_xmr("1.0000000000001"), None);
        assert_eq!(parse_xmr(""), None);
        assert_eq!(parse_xmr("."), None);
        assert_eq!(parse_xmr("abc"), None);
        assert_eq!(parse_xmr("20000000"), None, "above a u64 of piconero");
        assert_eq!(parse_bps("0.25", 1_000_000), Some(25));
        assert_eq!(parse_bps("150", 1_000_000), Some(15_000));
        assert_eq!(parse_bps("0.123", 1_000_000), None);
        assert_eq!(parse_bps("abc", 1_000_000), None);
        assert_eq!(parse_bps("0,25", 1_000_000), None);
        assert_eq!(parse_bps("1,000", 1_000_000), Some(100_000));
        assert_eq!(parse_bps("10001", 1_000_000), None);
    }

    #[test]
    fn writes_ratios_and_times() {
        assert_eq!(bps(1000), "10%");
        assert_eq!(bps(25), "0.25%");
        assert_eq!(bps(1250), "12.5%");
        assert_eq!(bps(15_000), "150%");
        assert_eq!(duration(3 * 86_400_000 + 4 * 3_600_000), "3 days 4 h");
        assert_eq!(duration(86_400_000), "24 h");
        assert_eq!(duration(90 * 60_000), "1 h 30 min");
        assert_eq!(duration(40 * 60_000), "40 min");
        assert_eq!(duration(0), "0 s");
        assert_eq!(relative(10_000_000, 4_000_000), "in 1 h 40 min");
        assert_eq!(relative(0, 3_600_000), "1 h ago");
        // The fixture's clock, 12 December 2026 10:00 UTC.
        crate::timefmt::with_zone("UTC", || {
            assert_eq!(when_text(1_797_069_600_000), "2026-12-12 10:00 UTC");
            assert_eq!(when_text(0), "1970-01-01 00:00 UTC");
        });
        crate::timefmt::with_zone("Europe/Paris", || {
            assert_eq!(when_text(1_797_069_600_000), "2026-12-12 11:00 CET");
            assert_eq!(when_within(1_797_069_600_000 + 3_600_000, 1_797_069_600_000), "in 1 h (2026-12-12 12:00 CET)");
        });
        assert_eq!(
            when_within(1_797_069_600_000 + 9 * 86_400_000, 1_797_069_600_000),
            "in 9 days (2026-12-21 10:00 UTC)"
        );
    }

    #[test]
    fn writes_amounts_of_a_token() {
        let m = usdl();
        assert_eq!(units(5_000_000_000, Some(&m)), "5,000 USDL");
        assert_eq!(units(2_500_000, Some(&m)), "2.50 USDL");
        assert_eq!(units(500_000, Some(&m)), "0.50 USDL");
        assert_eq!(units(40, Some(&m)), "0.00004 USDL");
        assert_eq!(units(0, Some(&m)), "0.00 USDL");
        assert_eq!(units(1_250_500_000, Some(&m)), "1,251 USDL");
        assert_eq!(units(12_345, None), "12,345 units");
        assert_eq!(units(12_345, Some(&TokenMeta { symbol: None, decimals: Some(0) })), "12,345");
        assert_eq!(units(5_000, Some(&native_meta())), "0.000005 LGO");
        assert_eq!(units(5, Some(&native_meta())), "0.00 LGO");
    }

    #[test]
    fn names_accounts_and_tokens() {
        let id = "ab".repeat(32);
        assert_eq!(short(&id, 4), "abab…abab");
        let mut names = BTreeMap::new();
        names.insert(id.clone(), "North".to_owned());
        let at = crate::address::account_short(&id);
        assert_eq!(name_of(&id, &names), format!("North · {at}"));
        assert_eq!(name_of(&id, &BTreeMap::new()), at);
        assert!(!at.contains("abab"), "base58, not hex: {at}");
        assert_eq!(display_name(&id, &names), "North");
        assert_eq!(
            display_name(&id, &BTreeMap::new()),
            format!("Account {}", crate::address::account_address(&id).chars().take(4).collect::<String>())
        );
        assert_eq!(token_label(NATIVE_TOKEN, &BTreeMap::new()), "LGO (native)");
        assert_eq!(token_label(&id, &BTreeMap::new()), format!("token {}", crate::address::account_short(&id)));
        assert_eq!(token_id("native"), NATIVE_TOKEN);
        assert_eq!(token_arg(NATIVE_TOKEN), "native");
    }
}
