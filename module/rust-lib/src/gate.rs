//! Who may call what: one table over every method `zxmr_module` exports.
//!
//! This module holds the keys of the accounts that act in the bridge (it signs, spends gas, posts
//! prices, deploys programs, changes what it trusts), and Logos lets any installed module call any
//! other. So each call reads its caller (`logos_rust_sdk::current_caller()`, in `glue.rs`) and asks
//! this table:
//!
//! * [`Access::Open`]: a read, or a pure answer (a plan nobody sends, the words of a screen). Any
//!   caller.
//! * [`Access::Person`]: anything that signs, spends, posts, deploys, configures, or starts or
//!   stops automation, and the choice of an account. Only what acts for the person: the zXMR app's
//!   backend ([`UI_BACKEND`], which sends what the person clicked). **The host's anchor is refused
//!   by default**: it is what `logoscore` and `logosctl` present, but also what any other app's view
//!   presents on a Basecamp that gives its plugins the host's identity (the protocol pinned here
//!   seeds nothing, but the host that loads a plugin decides), and Logos does not tell the two
//!   apart. A server operator who drives the node from a shell allows the host explicitly, when
//!   the node starts, with [`ALLOW_HOST_ENV`] set to `1` (the engine's `MONERO_WALLET_CORE_ALLOW_HOST`
//!   does the same); never in the app's own run.
//!
//! A caller that cannot be named (`Unknown`: no dispatch, a document this build cannot read, an arm
//! a newer Logos added) is refused, and so is a method the table does not list: a method added
//! without a line here is refused until it has one. There is no wildcard. The test below reads the
//! contract in `glue.rs` and fails for a method that has no line, or a line with no method.

/// The zXMR app's backend module (`ui/metadata.json`: `zxmr_ui_backend`, the core module the
/// view's calls go through).
pub const UI_BACKEND: &str = "zxmr_ui_backend";

/// The environment variable that lets the host's anchor (a shell: `logoscore`, `logosctl`) call what
/// signs, spends, posts, deploys or configures. Read once, when the module starts: it is set for the
/// node's process by whoever starts the node (`1` allows; anything else, or nothing, does not).
pub const ALLOW_HOST_ENV: &str = "ZXMR_MODULE_ALLOW_HOST";

/// Whether the host is allowed, from the environment this process started with.
pub fn host_allowed() -> bool {
    static ALLOWED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ALLOWED.get_or_init(|| std::env::var(ALLOW_HOST_ENV).is_ok_and(|v| v.trim() == "1"))
}

/// Who is calling, as `logos_rust_sdk::LogosCaller` says (kept apart from the SDK so that the table
/// is tested without it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Caller {
    Unknown,
    /// The host's anchor: a shell (`logoscore`, `logosctl`), or any app's view on a host that gives
    /// plugins its identity. Not a module.
    Host,
    Module(String),
    Derived {
        parent: String,
        leaf: String,
    },
    Operator(String),
}

impl Caller {
    /// Who, in a sentence.
    pub fn describe(&self) -> String {
        match self {
            Caller::Unknown => "a caller that could not be named".to_owned(),
            Caller::Host => "the host (a shell, or another app's screen)".to_owned(),
            Caller::Module(n) => format!("the module {n}"),
            Caller::Derived { parent, leaf } => format!("{parent}'s {leaf}"),
            Caller::Operator(n) => format!("the operator token {n}"),
        }
    }

    /// Whether it acts for the person: the app's backend, or the host when the operator allowed it.
    pub fn is_person(&self, allow_host: bool) -> bool {
        match self {
            Caller::Host => allow_host,
            Caller::Module(n) => n == UI_BACKEND,
            Caller::Unknown | Caller::Derived { .. } | Caller::Operator(_) => false,
        }
    }
}

/// Who may call a method.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Open,
    Person,
}

use Access::{Open, Person};

/// Every exported method, and who may call it.
pub const METHODS: &[(&str, Access)] = &[
    // The config, and what it trusts.
    ("configure", Person),
    ("get_config", Open),
    ("verification", Open),
    ("wallet_support", Open),
    ("wallet_automation", Open),
    // Sends (jobs), which sign as an account of the bridge.
    ("job_status", Open),
    ("reserve_message", Open),
    ("attestation_choice", Open),
    ("register_vault", Person),
    ("prove_deposit", Person),
    ("register_deposit_key_image", Person),
    ("register_handover_key_image", Person),
    ("justify_spend", Person),
    ("report_spend", Person),
    ("submit", Person),
    ("encode", Open),
    // Reads of the bridge.
    ("state", Open),
    ("get", Open),
    ("list", Open),
    ("records", Open),
    ("token", Open),
    ("private_holdings", Open),
    // Sending a market's zXMR.
    ("send_plan", Open),
    ("send_zxmr", Person),
    // The names the person's wallet gives the accounts they paid.
    ("sends", Person),
    ("collateral", Open),
    ("token_info", Open),
    ("feed_check", Open),
    // The price feeds: posting is signing, keeping fresh starts the node's own posting.
    ("oracle_status", Open),
    ("feed_create", Person),
    ("feed_post", Person),
    ("oracle_keep_fresh", Person),
    ("oracle_stop_keeping", Person),
    // Holds the oracle's own posts back while a person waits for LEZ's wallet.
    ("step_aside", Person),
    // Relay · Headers: what the pages say, and the throwaway forger.
    ("headers_view", Open),
    ("headers_times", Open),
    ("headers_push_text", Open),
    ("headers_answers", Open),
    ("forge_status", Open),
    ("forge_header", Person),
    ("finalize_ready", Open),
    ("finalize_headers", Person),
    // Programs.
    ("deploy_status", Open),
    ("deploy", Person),
    // Sends nothing, but reads the file its caller names.
    ("deploy_plan", Person),
    ("initialize", Person),
    ("create_token", Person),
    // The pages' logic: plans and views that send nothing.
    ("curate_meta", Open),
    ("curate_view", Open),
    ("curate_plan", Open),
    ("curate_wizard", Open),
    ("operate_view", Open),
    ("use_view", Open),
    ("overview", Open),
    ("address_of", Open),
    ("spend_estimate", Open),
    // The accounts of the roles.
    ("role_accounts", Open),
    ("unusable_accounts", Open),
    ("account_change", Open),
    ("choose_account", Person),
];

/// The access of `method`; none for a method the table does not list.
pub fn access_of(method: &str) -> Option<Access> {
    METHODS.iter().find(|(m, _)| *m == method).map(|(_, a)| *a)
}

/// Whether `caller` may call `method`; the refusal, in words, when not.
pub fn admit(method: &str, caller: &Caller, allow_host: bool) -> Result<(), String> {
    match access_of(method) {
        Some(Open) => Ok(()),
        Some(Person) if caller.is_person(allow_host) => Ok(()),
        Some(Person) if *caller == Caller::Host => Err(format!(
            "zxmr_module refused {method}: it signs or changes what the person set, so only the zXMR app may call it, not the host (a shell, or another app's screen). \
             On a server driven from a shell, whoever starts the node allows the host with {ALLOW_HOST_ENV}=1."
        )),
        Some(Person) => Err(format!(
            "zxmr_module refused {method}: it signs or changes what the person set, so only the zXMR app may call it, not {}.",
            caller.describe()
        )),
        None => Err(format!("zxmr_module refused {method}: it is not a method this module lists for any caller.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn module(n: &str) -> Caller {
        Caller::Module(n.to_owned())
    }

    /// The method names of the contract in `glue.rs` (the trait's, in order).
    fn contract() -> Vec<String> {
        let src = include_str!("glue.rs");
        let from = src.find("pub trait ZxmrModule").expect("the trait");
        let to = src[from..].find("fn on_context_ready").expect("its last method") + from;
        src[from..to]
            .lines()
            .filter_map(|l| l.strip_prefix("    fn "))
            .filter_map(|l| l.split('(').next())
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn every_exported_method_has_exactly_one_line_and_every_line_a_method() {
        let methods = contract();
        assert!(methods.len() > 40, "the contract was read: {methods:?}");
        for m in &methods {
            assert_eq!(METHODS.iter().filter(|(n, _)| n == m).count(), 1, "{m} has no single line in gate::METHODS");
        }
        for (n, _) in METHODS {
            assert!(methods.contains(&(*n).to_owned()), "gate::METHODS names {n}, which the module does not export");
        }
    }

    #[test]
    fn every_method_of_the_glue_asks_the_table_first() {
        let src = include_str!("glue.rs");
        let from = src.find("impl ZxmrModule for ZxmrModuleImpl").expect("the impl");
        let body = &src[from..];
        for m in contract() {
            assert!(body.contains(&format!("gate!(\"{m}\")")), "{m} does not start with gate!(\"{m}\") in the glue");
        }
    }

    #[test]
    fn a_read_is_open_to_any_caller_even_one_that_cannot_be_named() {
        for caller in [Caller::Unknown, Caller::Host, module("some_module"), Caller::Operator("x".into())] {
            for m in [
                "get_config",
                "records",
                "oracle_status",
                "curate_plan",
                "operate_view",
                "role_accounts",
                "unusable_accounts",
                "account_change",
            ] {
                assert_eq!(admit(m, &caller, false), Ok(()), "{m} for {caller:?}");
            }
        }
    }

    #[test]
    fn what_signs_spends_posts_deploys_or_configures_is_for_the_app_and_the_shell_only() {
        let person: Vec<&str> = METHODS.iter().filter(|(_, a)| *a == Person).map(|(m, _)| *m).collect();
        for m in [
            "configure",
            "submit",
            "send_zxmr",
            "sends",
            "register_vault",
            "prove_deposit",
            "register_deposit_key_image",
            "register_handover_key_image",
            "justify_spend",
            "report_spend",
            "feed_create",
            "feed_post",
            "oracle_keep_fresh",
            "oracle_stop_keeping",
            "step_aside",
            "forge_header",
            "finalize_headers",
            "deploy",
            "deploy_plan",
            "initialize",
            "create_token",
            "choose_account",
        ] {
            assert!(person.contains(&m), "{m} is a Person method");
            assert_eq!(admit(m, &module(UI_BACKEND), false), Ok(()), "{m} for the app");
            // The host is refused unless the operator allowed it when starting the node.
            let refused = admit(m, &Caller::Host, false).expect_err(&format!("{m} for the host"));
            assert!(refused.contains("not the host") && refused.contains("ZXMR_MODULE_ALLOW_HOST=1"), "{refused}");
            assert_eq!(admit(m, &Caller::Host, true), Ok(()), "{m} for the host the operator allowed");
            for other in [
                module("monero_attestation_module"),
                module("zxmr_ui"),
                module("zxmr_ui_backend_x"),
                module(""),
                Caller::Unknown,
                Caller::Operator(UI_BACKEND.into()),
                Caller::Derived { parent: UI_BACKEND.into(), leaf: "x".into() },
            ] {
                for allow in [false, true] {
                    // Allowing the host admits no other kind of caller.
                    let refused = admit(m, &other, allow).expect_err(&format!("{m} for {other:?}"));
                    assert!(refused.starts_with(&format!("zxmr_module refused {m}:")), "{refused}");
                }
            }
        }
        assert_eq!(person.len(), 22, "a new Person method is a decision: {person:?}");
    }

    #[test]
    fn a_method_the_table_does_not_list_is_refused_to_everyone() {
        for caller in [Caller::Host, module(UI_BACKEND)] {
            assert!(admit("a_new_method", &caller, true).unwrap_err().contains("not a method this module lists"));
        }
    }
}
