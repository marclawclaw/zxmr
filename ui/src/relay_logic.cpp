#include "relay_logic.h"

#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QRegularExpression>

namespace zxmrrelay {

namespace {

const QString kZxmr = QStringLiteral("zxmr_module");
const QString kAttestation = QStringLiteral("monero_attestation_module");
const QString kNode = QStringLiteral("monero_node_module");
const QString kLez = QStringLiteral("lez_core");

// A whole number a double holds exactly.
constexpr double kMaxExact = 9007199254740992.0;  // 2^53

bool readCount(const QJsonValue &v, qulonglong *out)
{
    if (v.isDouble()) {
        const double d = v.toDouble();
        if (d < 0 || d > kMaxExact || d != static_cast<double>(static_cast<qulonglong>(d))) return false;
        *out = static_cast<qulonglong>(d);
        return true;
    }
    if (v.isString()) {
        static const QRegularExpression digits(QStringLiteral("^[0-9]{1,20}$"));
        const QString s = v.toString();
        if (!digits.match(s).hasMatch()) return false;
        bool ok = false;
        *out = s.toULongLong(&ok);
        return ok;
    }
    return false;
}

// The calls ZxmrClient.qml makes, but the oracle's.
QList<Method> core()
{
    using A = Arg;
    return QList<Method>{
        // zxmr_module (module/rust-lib/src/glue.rs).
        {kZxmr, QStringLiteral("get_config"), {}},
        {kZxmr, QStringLiteral("state"), {}},
        {kZxmr, QStringLiteral("records"), {}},
        {kZxmr, QStringLiteral("token"), {A::Count, A::Text}},
        {kZxmr, QStringLiteral("private_holdings"), {}},
        {kZxmr, QStringLiteral("collateral"), {A::Count, A::Count, A::Text}},
        {kZxmr, QStringLiteral("wallet_automation"), {}},
        {kZxmr, QStringLiteral("verification"), {}},
        {kZxmr, QStringLiteral("configure"), {A::Text}},
        // The calls that send to LEZ or build a proof (submit, prove_deposit, create_token, initialize,
        // feed_create, feed_post, forge_header, register_deposit_key_image...) answer at once with a
        // background job; `job_status(job)` reads how far it is and, once over, what it returned.
        {kZxmr, QStringLiteral("submit"), {A::Text}},
        {kZxmr, QStringLiteral("job_status"), {A::Count}},
        // The `attestation` field of an OpenMarket (Curate · Dashboard): program, image id, exposure cap. A read.
        {kZxmr, QStringLiteral("attestation_choice"), {A::Text, A::Text, A::Text}},
        {kZxmr, QStringLiteral("prove_deposit"), {A::Count, A::Text, A::Text, A::Text, A::Text}},
        // The text a reserve wallet signs to open a vault in a market: read only. register_vault is
        // not relayed: the backend's openVault makes it (a job it follows with job_status itself),
        // after its checks of the wallet.
        {kZxmr, QStringLiteral("reserve_message"), {A::Count}},
        // The operator's duty the person may do by hand: register a deposit's key image, signed by
        // the reserve wallet through its automation grant (the password stays empty).
        {kZxmr, QStringLiteral("register_deposit_key_image"), {A::Count, A::Text}},
        // Proving a redemption's payment (vault, txid, payments, transaction key, wallet password): signed
        // through the same grant, so the last two stay empty.
        {kZxmr, QStringLiteral("justify_spend"), {A::Count, A::Text, A::Text, A::Text, A::Text}},
        // A market's zXMR token, made before its OpenMarket (Curate · Dashboard, Open a market).
        {kZxmr, QStringLiteral("create_token"), {A::Count}},
        // monero_attestation_module (logos-monero-attestation v0.3.x, module/rust-lib/src/glue.rs).
        {kAttestation, QStringLiteral("get_config"), {}},
        {kAttestation, QStringLiteral("attestation"), {A::Text}},
        {kAttestation, QStringLiteral("suspicious_headers"), {A::Text}},
        {kAttestation, QStringLiteral("disputes"), {}},
        // How deep the attestation places a transaction (`attested`), a read: when a payment can be proven.
        {kAttestation, QStringLiteral("evidence"), {A::Text}},
        {kAttestation, QStringLiteral("configure"), {A::Text}},
        {kAttestation, QStringLiteral("challenge"), {A::Text, A::Text}},
        // v0.3.7: no transaction for a dispute without the person's agreement. `awaiting` lists the
        // disputes that await the account's move; `respond(program, claim, challenger)` makes one
        // (a person's call, after a confirmation; `program` and `challenger` may be empty);
        // `set_auto_defend(enabled)` is the person's choice to let the node answer on its own.
        {kAttestation, QStringLiteral("awaiting"), {}},
        {kAttestation, QStringLiteral("respond"), {A::Text, A::Text, A::Text}},
        {kAttestation, QStringLiteral("set_auto_defend"), {A::Flag}},
        // Where the attestation places a block's miner transaction: the Headers table.
        {kAttestation, QStringLiteral("place"), {A::Text, A::Text}},
        // v0.3.4: what the attestation holds at each height (at most 32).
        {kAttestation, QStringLiteral("headers"), {A::Text, A::Count, A::Count}},
        // Relay · Headers: pushing headers by hand, and the stake it needs (Stakes manages it).
        {kAttestation, QStringLiteral("push_headers"), {A::Count}},
        // v0.3.8: push_headers starts a job and answers at once; the view reads its progress every 2 s
        // (`push_status`) and can stop it after the transaction in flight (`push_cancel`).
        {kAttestation, QStringLiteral("push_status"), {}},
        {kAttestation, QStringLiteral("push_cancel"), {}},
        {kAttestation, QStringLiteral("relayer"), {A::Text, A::Text}},
        {kAttestation, QStringLiteral("stake"), {}},
        // Relay · Stakes: start leaving (no new claims), then take the stake back once the wait has run.
        {kAttestation, QStringLiteral("unstake"), {}},
        {kAttestation, QStringLiteral("withdraw"), {}},
        // lez_core, reads only: the wallet's accounts, for the account picker (a role's own
        // account) and each one's balance (account hex, is_public). It never signs or sends here.
        {kLez, QStringLiteral("list_accounts"), {}},
        {kLez, QStringLiteral("get_balance"), {A::Text, A::Flag}},
        // The names the person gave an account in the LEZ App (account hex, is_private), shown beside it.
        {kLez, QStringLiteral("get_all_labels_for_account"), {A::Text, A::Flag}},
        // monero_node_module: the node a network's Monero reads go to (Settings).
        {kNode, QStringLiteral("get_node_config"), {A::Text}},
        {kNode, QStringLiteral("set_node_config"), {A::Text, A::Text}},
        {kNode, QStringLiteral("get_info"), {A::Text}},
        // Its escape hatch, for one read only: the last blocks' headers (readHeaderRange).
        {kNode, QStringLiteral("raw_json_rpc"), {A::Text, A::Text, A::Text}},
    };
}

// The Deploy page's calls (qml/DeployPage.qml), grouped apart: it is outside the four roles. Which
// programs are on LEZ, deploying one from a file on this machine, starting the bridge, and starting
// the attestation from a checkpoint (hex, or empty for Monero's last block) with a proof-of-work mode.
QList<Method> deployCalls()
{
    using A = Arg;
    return {
        {kZxmr, QStringLiteral("deploy_status"), {}},
        {kZxmr, QStringLiteral("deploy"), {A::Text, A::Text}},
        {kZxmr, QStringLiteral("initialize"), {A::Text, A::Text}},
        {kAttestation, QStringLiteral("initialize"), {A::Text, A::Text}},
    };
}

// The testnet price oracle's calls (zxmr_module's oracle.rs), grouped apart: the oracle is to
// become an app of its own, and these go with it.
QList<Method> oracleCalls()
{
    using A = Arg;
    return {
        // Reads.
        {kZxmr, QStringLiteral("oracle_status"), {}},
        {kZxmr, QStringLiteral("token_info"), {A::Text}},
        {kZxmr, QStringLiteral("feed_check"), {A::Text, A::Text}},
        // Writes (testnet only): a feed is an account, named by its 64 hex digits.
        {kZxmr, QStringLiteral("feed_create"), {A::Text}},
        {kZxmr, QStringLiteral("feed_post"), {A::Text, A::Text}},
        {kZxmr, QStringLiteral("oracle_keep_fresh"), {A::Text, A::Text}},
        {kZxmr, QStringLiteral("oracle_stop_keeping"), {A::Text}},
    };
}

// The curator's logic (zxmr_module's curate/): what the Curate pages and the Open a market wizard show,
// computed by the module from the records it last read: parameters' labels, a market's pending changes,
// health and duties, each instruction a curator may send (built, never sent: `submit` sends) and the
// wizard's rules. Reads only. The last argument of each is the view's context (`{ now, names, meta,
// oracle }`), the others what was typed; each is checked here to be a JSON object.
QList<Method> curateCalls()
{
    using A = Arg;
    return {
        {kZxmr, QStringLiteral("curate_meta"), {}},
        {kZxmr, QStringLiteral("curate_view"), {A::Count, A::Text}},
        {kZxmr, QStringLiteral("curate_plan"), {A::Text, A::Count, A::Text, A::Text}},
        {kZxmr, QStringLiteral("curate_wizard"), {A::Text, A::Text}},
        // The id a text names (address.rs): LEZ's base58 text of an account or program id, or 64 hex digits.
        // A pure function of the text; the context argument is not read.
        {kZxmr, QStringLiteral("address_of"), {A::Text, A::Text}},
    };
}

// The operator's logic (zxmr_module's operate.rs): what the Operate pages show of the markets' minimum
// collateral, the account's vaults (waiting for the curator's approval, or approved, and whether one closes
// at once) and the amount typed to register. Reads only. `operate_view(request, env)`: the request is a
// JSON object, the context as for the curator's calls.
QList<Method> operateCalls()
{
    using A = Arg;
    return {
        {kZxmr, QStringLiteral("operate_view"), {A::Text, A::Text}},
        // The holder's side (exits.rs): the liquidated vaults a holder may redeem from and when payouts start.
        {kZxmr, QStringLiteral("use_view"), {A::Text, A::Text}},
        // The Overview page (overview.rs): the whole bridge at a glance, for anyone. `overview(env)`.
        {kZxmr, QStringLiteral("overview"), {A::Text}},
    };
}

// Sending a market's zXMR (Use, zXMR Balances; zxmr_module's sends.rs): what a send would do (the request is a JSON
// object, the context as for the curator's calls), the send itself (a job, made once the person confirmed the plan),
// and the sends made from this node.
QList<Method> sendCalls()
{
    using A = Arg;
    return {
        {kZxmr, QStringLiteral("send_plan"), {A::Text, A::Text}},
        {kZxmr, QStringLiteral("send_zxmr"), {A::Text}},
        {kZxmr, QStringLiteral("sends"), {}},
    };
}

// The account each role acts as (zxmr_module's roles.rs): what each of curator, operator, oracle and user
// acts as, what choosing another would do (account_change: refused with a reason, or what stays behind)
// and the choice itself (choose_account). `role` is curator, operator, oracle, user or relayer (the
// attestation module's own account, which zxmr_module sets through its configure). The account is one
// the person picked in the LEZ wallet (zxmr_ui_backend.cpp's selectAccount), as 64 hex digits.
QList<Method> roleCalls()
{
    using A = Arg;
    return {
        {kZxmr, QStringLiteral("role_accounts"), {}},
        {kZxmr, QStringLiteral("account_change"), {A::Text, A::Text}},
        // The third: the person saw what the change leaves behind (account_change's warnings) and chose to go on.
        {kZxmr, QStringLiteral("choose_account"), {A::Text, A::Text, A::Text}},
    };
}

// Relay · Headers' logic (zxmr_module's headers_store.rs, headers.rs). headers_view: the list of heights,
// a row for each with what LEZ holds and the words for it, from what the module has read and keeps (its
// worker reads, so the call itself sends nothing); a time put in words, and what a push says. Each takes
// JSON, which is checked here to be of the shape it names.
QList<Method> headersCalls()
{
    using A = Arg;
    return {
        {kZxmr, QStringLiteral("headers_view"), {A::Text}},
        {kZxmr, QStringLiteral("headers_times"), {A::Count, A::Text}},
        {kZxmr, QStringLiteral("headers_push_text"), {A::Text}},
        // Answering disputes (answers.rs): the Respond buttons' words, the attention line, the toggle's
        // confirmation and the sentences that depend on who answers.
        {kZxmr, QStringLiteral("headers_answers"), {A::Text}},
    };
}

// Relay · Headers' "Try the protocol" (zxmr_module's forge.rs): `forge_status()` is a read (whether a
// false header may be pushed now, what it costs and what the confirmation says; `hidden` on mainnet,
// where the view shows nothing); `forge_header()` pushes one, from a new throwaway relayer account
// funded by this account, refused on mainnet and on an attestation that is not FraudProof. Neither
// takes an argument: the module reads everything itself. A person's click, after a confirmation.
QList<Method> forgeCalls()
{
    return {
        {kZxmr, QStringLiteral("forge_status"), {}},
        {kZxmr, QStringLiteral("forge_header"), {}},
    };
}

// What a transaction costs and the headers the person finalizes (zxmr_module's spending.rs, finalize.rs,
// deploy.rs). `spend_estimate(request)`: the LEZ fees of `{ items: [{ spend, count }] }` at the current
// price, read when a confirmation is asked. `deploy_plan(path)`: how many transactions a program's file
// takes. `finalize_ready()`: the headers of yours whose window has passed. Reads, all three.
// `finalize_headers()` finalizes them: a person's click, after a confirmation.
QList<Method> spendCalls()
{
    using A = Arg;
    return {
        {kZxmr, QStringLiteral("spend_estimate"), {A::Text}},
        {kZxmr, QStringLiteral("deploy_plan"), {A::Text}},
        {kZxmr, QStringLiteral("finalize_ready"), {}},
        {kZxmr, QStringLiteral("finalize_headers"), {}},
    };
}

// A feed (an account) is 64 hexadecimal digits.
bool isAccount(const QString &s)
{
    static const QRegularExpression hex(QStringLiteral("^[0-9a-fA-F]{64}$"));
    return hex.match(s).hasMatch();
}

// A token: `native` (LEZ's native token) or a token definition, 64 hexadecimal digits.
bool isToken(const QString &s)
{
    return s == QStringLiteral("native") || isAccount(s);
}

// A price: base units of a collateral per XMR, a decimal number of at most 39 digits (a u128),
// more than zero. `emptyOk`: oracle_keep_fresh keeps the price already configured when it is empty.
bool isPrice(const QString &s, bool emptyOk)
{
    if (s.isEmpty()) return emptyOk;
    static const QRegularExpression digits(QStringLiteral("^[0-9]{1,39}$"));
    static const QRegularExpression zero(QStringLiteral("^0+$"));
    return digits.match(s).hasMatch() && !zero.match(s).hasMatch();
}

}  // namespace

QString readHeaderRange(const QString &rpcMethod, const QString &paramsJson)
{
    if (rpcMethod != QStringLiteral("get_block_headers_range"))
        return QStringLiteral("only get_block_headers_range goes out, not %1").arg(rpcMethod);
    const QJsonDocument doc = QJsonDocument::fromJson(paramsJson.toUtf8());
    if (!doc.isObject()) return QStringLiteral("its parameters are not a JSON object");
    const QJsonObject o = doc.object();
    if (o.size() != 2 || !o.contains(QStringLiteral("start_height")) || !o.contains(QStringLiteral("end_height")))
        return QStringLiteral("its parameters are start_height and end_height, nothing else");
    qulonglong start = 0, end = 0;
    if (!o.value(QStringLiteral("start_height")).isDouble() || !readCount(o.value(QStringLiteral("start_height")), &start)
        || !o.value(QStringLiteral("end_height")).isDouble() || !readCount(o.value(QStringLiteral("end_height")), &end))
        return QStringLiteral("its heights are not whole numbers");
    if (end < start || end - start + 1 > kMaxHeaderRange)
        return QStringLiteral("it reads 1 to %1 headers, not %2 to %3").arg(kMaxHeaderRange).arg(start).arg(end);
    return QString();
}

const QList<Method> &allowed()
{
    static const QList<Method> list = [] {
        QList<Method> l = core();
        l += oracleCalls();
        l += curateCalls();
        l += operateCalls();
        l += sendCalls();
        l += roleCalls();
        l += headersCalls();
        l += forgeCalls();
        l += spendCalls();
        l += deployCalls();
        return l;
    }();
    return list;
}

Call read(const QString &module, const QString &method, const QString &argsJson)
{
    Call call;
    for (const Method &m : allowed()) {
        if (m.module == module && m.method == method) {
            call.method = &m;
            break;
        }
    }
    const QString name = module + QLatin1Char('.') + method;
    if (!call.method) {
        call.error = QStringLiteral("%1 is not a call zXMR's view makes").arg(name);
        return call;
    }
    const QJsonDocument doc = QJsonDocument::fromJson(argsJson.isEmpty() ? QByteArrayLiteral("[]") : argsJson.toUtf8());
    if (!doc.isArray()) {
        call.error = QStringLiteral("%1: the arguments are not a JSON array").arg(name);
        return call;
    }
    const QJsonArray args = doc.array();
    const QList<Arg> &types = call.method->args;
    if (args.size() != types.size()) {
        call.error = QStringLiteral("%1 takes %2 arguments, not %3").arg(name).arg(types.size()).arg(args.size());
        return call;
    }
    for (int i = 0; i < types.size(); ++i) {
        if (types[i] == Arg::Count) {
            qulonglong n = 0;
            if (!readCount(args[i], &n)) {
                call.error = QStringLiteral("%1: argument %2 is not a whole number").arg(name).arg(i + 1);
                return call;
            }
            call.args << QVariant::fromValue(n);
        } else if (types[i] == Arg::Flag) {
            if (!args[i].isBool()) {
                call.error = QStringLiteral("%1: argument %2 is not true or false").arg(name).arg(i + 1);
                return call;
            }
            call.args << args[i].toBool();
        } else {
            if (!args[i].isString()) {
                call.error = QStringLiteral("%1: argument %2 is not a string").arg(name).arg(i + 1);
                return call;
            }
            call.args << args[i].toString();
        }
    }
    if (module == kNode && method == QStringLiteral("raw_json_rpc")) {
        const QString why = readHeaderRange(call.args[1].toString(), call.args[2].toString());
        if (!why.isEmpty()) {
            call.error = QStringLiteral("%1: %2").arg(name, why);
            call.args.clear();
            return call;
        }
    }
    if (module == kZxmr) {
        // The oracle's arguments, checked here too: a feed is an account, a token is `native` or
        // an account, a price is whole base units above zero (empty keeps the configured one).
        const QString bad = [&]() -> QString {
            if (method == QStringLiteral("feed_post") || method == QStringLiteral("oracle_keep_fresh")
                || method == QStringLiteral("oracle_stop_keeping")) {
                if (!isAccount(call.args[0].toString())) return QStringLiteral("the feed is an account of 64 hexadecimal digits");
            }
            if (method == QStringLiteral("feed_post") || method == QStringLiteral("oracle_keep_fresh")) {
                if (!isPrice(call.args[1].toString(), method == QStringLiteral("oracle_keep_fresh")))
                    return QStringLiteral("the price is a whole number of base units, more than zero");
            }
            if (method == QStringLiteral("feed_create") || method == QStringLiteral("token_info")) {
                if (!isToken(call.args[0].toString())) return QStringLiteral("the token is \"native\" or a token definition of 64 hexadecimal digits");
            }
            if (method == QStringLiteral("feed_check")) {
                if (!isAccount(call.args[0].toString())) return QStringLiteral("the feed is an account of 64 hexadecimal digits");
                if (!isToken(call.args[1].toString())) return QStringLiteral("the token is \"native\" or a token definition of 64 hexadecimal digits");
            }
            return QString();
        }();
        if (!bad.isEmpty()) {
            call.error = QStringLiteral("%1: %2").arg(name, bad);
            call.args.clear();
            return call;
        }
    }
    if (module == kZxmr && method.startsWith(QStringLiteral("curate_"))) {
        // What the module builds an instruction from is a JSON object (or nothing, for the context), and
        // a plan is of an action it knows.
        static const QStringList actions{QStringLiteral("param"), QStringLiteral("lower_max"), QStringLiteral("approve"),
                                         QStringLiteral("remove"), QStringLiteral("add_stake"), QStringLiteral("unstake"),
                                         QStringLiteral("retire"), QStringLiteral("list"), QStringLiteral("minimum"),
                                         QStringLiteral("feed"),
                                         QStringLiteral("cancel"), QStringLiteral("execute"), QStringLiteral("flag"),
                                         QStringLiteral("liquidate"), QStringLiteral("liquidate_exited")};
        auto isObject = [](const QString &text, bool emptyOk) {
            if (text.trimmed().isEmpty()) return emptyOk;
            return QJsonDocument::fromJson(text.toUtf8()).isObject();
        };
        const QString bad = [&]() -> QString {
            if (method == QStringLiteral("curate_plan")) {
                if (!actions.contains(call.args[0].toString())) return QStringLiteral("%1 is not an action").arg(call.args[0].toString());
                if (!isObject(call.args[2].toString(), true)) return QStringLiteral("the arguments are not a JSON object");
                if (!isObject(call.args[3].toString(), true)) return QStringLiteral("the context is not a JSON object");
            } else if (method == QStringLiteral("curate_view")) {
                if (!isObject(call.args[1].toString(), true)) return QStringLiteral("the context is not a JSON object");
            } else if (method == QStringLiteral("curate_wizard")) {
                if (!isObject(call.args[0].toString(), false)) return QStringLiteral("the request is not a JSON object");
                if (!isObject(call.args[1].toString(), true)) return QStringLiteral("the context is not a JSON object");
            }
            return QString();
        }();
        if (!bad.isEmpty()) {
            call.error = QStringLiteral("%1: %2").arg(name, bad);
            call.args.clear();
            return call;
        }
    }
    if (module == kZxmr && (method == QStringLiteral("operate_view") || method == QStringLiteral("use_view") || method == QStringLiteral("overview")
                            || method == QStringLiteral("send_plan") || method == QStringLiteral("send_zxmr"))) {
        // The request is a JSON object (or nothing), and so is the context, which is overview's only argument (send_zxmr
        // has its request alone).
        auto isObject = [](const QString &text) {
            return text.trimmed().isEmpty() || QJsonDocument::fromJson(text.toUtf8()).isObject();
        };
        const QString bad = call.args.size() > 1 && !isObject(call.args.first().toString()) ? QStringLiteral("the request is not a JSON object")
                          : !isObject(call.args.last().toString()) ? QStringLiteral("the context is not a JSON object")
                                                               : QString();
        if (!bad.isEmpty()) {
            call.error = QStringLiteral("%1: %2").arg(name, bad);
            call.args.clear();
            return call;
        }
    }
    if (module == kZxmr && method.startsWith(QStringLiteral("headers_"))) {
        // The logic's input is a JSON object (a list of times, for headers_times).
        const QString &text = call.args.last().toString();
        const QJsonDocument doc = QJsonDocument::fromJson(text.toUtf8());
        const bool list = method == QStringLiteral("headers_times");
        if (list ? !doc.isArray() : !doc.isObject()) {
            call.error = QStringLiteral("%1: %2").arg(name, list ? QStringLiteral("the times are not a JSON list")
                                                                  : QStringLiteral("the question is not a JSON object"));
            call.args.clear();
            return call;
        }
    }
    if (module == kAttestation && method == QStringLiteral("respond")) {
        // A dispute is named by its claim (64 hexadecimal digits) and, if the claim has several, its
        // challenger (the same); the program is the configured one if empty.
        const QString bad = [&]() -> QString {
            if (!call.args[0].toString().isEmpty() && !isAccount(call.args[0].toString()))
                return QStringLiteral("the program is 64 hexadecimal digits, or empty");
            if (!isAccount(call.args[1].toString())) return QStringLiteral("the claim is 64 hexadecimal digits");
            if (!call.args[2].toString().isEmpty() && !isAccount(call.args[2].toString()))
                return QStringLiteral("the challenger is 64 hexadecimal digits, or empty");
            return QString();
        }();
        if (!bad.isEmpty()) {
            call.error = QStringLiteral("%1: %2").arg(name, bad);
            call.args.clear();
            return call;
        }
    }
    if (module == kZxmr && method == QStringLiteral("register_deposit_key_image") && !call.args[1].toString().isEmpty()) {
        call.error = QStringLiteral("%1: no wallet password crosses zXMR's view").arg(name);
        call.args.clear();
        return call;
    }
    if (module == kZxmr && method == QStringLiteral("justify_spend")
        && (!call.args[3].toString().isEmpty() || !call.args[4].toString().isEmpty())) {
        call.error = QStringLiteral("%1: no transaction key and no wallet password crosses zXMR's view").arg(name);
        call.args.clear();
        return call;
    }
    if (module == kZxmr && method == QStringLiteral("prove_deposit") && !call.args[4].toString().isEmpty()) {
        call.error = QStringLiteral("%1: no wallet password crosses zXMR's view").arg(name);
        call.args.clear();
        return call;
    }
    return call;
}

QString refusal(const QString &error)
{
    return QString::fromUtf8(QJsonDocument(QJsonObject{{QStringLiteral("ok"), false}, {QStringLiteral("error"), error}})
                                 .toJson(QJsonDocument::Compact));
}

}  // namespace zxmrrelay
