#include "read_logic.h"

#include <QJsonDocument>
#include <QObject>
#include <QRegularExpression>

namespace zxmrread {

namespace {

const QString kLez = QStringLiteral("LEZ");
const QString kMonero = QStringLiteral("your Monero node");

Step step(const char *group, const QString &what, const QString &waitsFor = kLez)
{
    return Step{QString::fromLatin1(group), what, waitsFor};
}

QString seconds(qint64 ms) { return QString::number(ms / 1000); }

}  // namespace

Step describe(const QString &module, const QString &method)
{
    struct Row { const char *module; const char *method; const char *group; const char *what; bool monero; };
    static const Row rows[] = {
        {"zxmr_module", "get_config", "config", "zXMR's settings", false},
        {"zxmr_module", "state", "state", "the bridge program on LEZ", false},
        {"zxmr_module", "records", "records", "the bridge's records on LEZ", false},
        {"zxmr_module", "token", "markets", "markets", false},
        {"zxmr_module", "collateral", "collaterals", "collateral balances", false},
        {"zxmr_module", "oracle_status", "oracle", "the price feeds on LEZ", false},
        {"zxmr_module", "wallet_automation", "automation", "your reserve wallet's automation", false},
        {"zxmr_module", "verification", "verification", "the programs on LEZ", false},
        {"zxmr_module", "deploy_status", "deploy", "the programs deployed on LEZ", false},
        {"zxmr_module", "forge_status", "forge", "what the test header costs", false},
        {"zxmr_module", "spend_estimate", "fees", "LEZ's fees", false},
        {"zxmr_module", "finalize_ready", "finalize", "the headers you can finalize", false},
        {"zxmr_module", "headers_rows", "headers", "the headers", false},
        {"zxmr_module", "headers_plan", "headers", "the headers", false},
        {"zxmr_module", "headers_times", "headers", "the headers' times", false},
        {"zxmr_module", "headers_answers", "headers", "what the headers answer", false},
        {"zxmr_module", "curate_view", "curate", "the market's curation", false},
        {"zxmr_module", "curate_meta", "curate", "the curation's setup", false},
        {"zxmr_module", "operate_view", "operate", "your vaults and the markets' minimums", false},
        {"zxmr_module", "use_view", "use", "the liquidated vaults you can redeem from", false},
        {"zxmr_module", "overview", "overview", "the overview of every market", false},
        {"zxmr_module", "role_accounts", "roles", "the account of each role", false},
        {"zxmr_module", "account_change", "roles", "what changing an account does", false},
        {"zxmr_module", "token_info", "token_info", "the token on LEZ", false},
        {"monero_attestation_module", "get_config", "attestation_config", "the attestation's settings", false},
        {"monero_attestation_module", "attestation", "attestation", "the attestation program on LEZ", false},
        {"monero_attestation_module", "suspicious_headers", "suspicious", "the headers to check", false},
        {"monero_attestation_module", "disputes", "disputes", "the disputes on LEZ", false},
        {"monero_attestation_module", "awaiting", "awaiting", "the disputes that await you", false},
        {"monero_attestation_module", "relayer", "relayer", "your stake on LEZ", false},
        {"monero_attestation_module", "headers", "headers", "Monero's headers", false},
        {"monero_node_module", "get_info", "node", "your Monero node", true},
        {"monero_node_module", "get_node_config", "node", "your Monero node's settings", true},
        {"lez_core", "list_accounts", "accounts", "the wallet's accounts", false},
        {"lez_core", "get_balance", "balance", "your account", false},
    };
    for (const Row &r : rows)
        if (module == QLatin1String(r.module) && method == QLatin1String(r.method))
            return step(r.group, QString::fromUtf8(r.what), r.monero ? kMonero : kLez);
    return {};
}

QString noAnswer(const QString &name, const QString &code, const QString &why)
{
    return QStringLiteral("%1 did not answer (%2%3)").arg(name, code, why.isEmpty() ? QString() : QStringLiteral(": ") + why);
}

bool isNoAnswer(const QString &error) { return error.contains(QLatin1String(" did not answer (")); }

bool isSetupState(const QString &error)
{
    static const QRegularExpression setup(QStringLiteral("^(?:attestation_)?(?:not_deployed|not_initialized|wallet_closed)(?:: |$)"));
    return setup.match(error).hasMatch() || error.contains(QLatin1String("Null wallet handle"), Qt::CaseInsensitive)
           || error.endsWith(QLatin1String("is not initialized"));
}

void Tracker::begin(const QString &callId, const QString &module, const QString &method, qint64 nowMs)
{
    const Step s = describe(module, method);
    if (s.group.isEmpty()) return;
    // A new burst, after the reads had settled for a while: what failed before is not this read's.
    // (A refresh asks one read after another, with a moment between each; that is one burst.)
    if (m_flight.isEmpty() && nowMs - m_settledAt > kBurstGapMs) {
        m_failed.clear();
        m_groups.clear();
        m_last = m_current = 0;
    }
    Group &g = m_groups[s.group];
    if (g.inFlight == 0) { g.issued = 0; g.completed = 0; }
    ++g.issued;
    ++g.inFlight;
    m_flight.insert(callId, Flight{s, nowMs});
    m_order.append(callId);
}

void Tracker::finish(const QString &callId, const QString &payload, qint64 nowMs)
{
    const auto it = m_flight.find(callId);
    if (it == m_flight.end()) return;
    const Flight f = it.value();
    m_flight.erase(it);
    m_order.removeAll(callId);
    Group &g = m_groups[f.step.group];
    --g.inFlight;
    ++g.completed;
    if (m_flight.isEmpty()) m_settledAt = nowMs;

    const QJsonObject r = QJsonDocument::fromJson(payload.toUtf8()).object();
    if (r.value(QStringLiteral("ok")).toBool(true) && !r.contains(QStringLiteral("error"))) return;
    const QString error = r.value(QStringLiteral("error")).toString();
    if (isSetupState(error) || !m_failed.isEmpty()) return;
    if (isNoAnswer(error))
        m_failed = QObject::tr("%1 did not answer: %2 was not read (waited %3 s)")
                       .arg(f.step.waitsFor, f.step.what, seconds(nowMs - f.since));
    else
        m_failed = QObject::tr("Could not read %1: %2").arg(f.step.what, error.isEmpty() ? QObject::tr("it failed") : error);
}

void Tracker::setSync(qint64 lastSynced, qint64 currentHeight)
{
    m_last = lastSynced;
    m_current = currentHeight;
}

qint64 Tracker::oldestMs(qint64 nowMs) const
{
    return m_order.isEmpty() ? 0 : nowMs - m_flight.value(m_order.first()).since;
}

QJsonObject Tracker::status(qint64 nowMs) const
{
    QJsonObject o{{QStringLiteral("state"), QStringLiteral("idle")}, {QStringLiteral("text"), QString()},
                  {QStringLiteral("done"), 0}, {QStringLiteral("total"), 0}, {QStringLiteral("waitedSec"), 0},
                  {QStringLiteral("syncing"), false}};
    if (m_flight.isEmpty()) {
        if (!m_failed.isEmpty()) {
            o.insert(QStringLiteral("state"), QStringLiteral("failed"));
            o.insert(QStringLiteral("text"), m_failed);
        }
        return o;
    }
    o.insert(QStringLiteral("state"), QStringLiteral("reading"));
    const Flight oldest = m_flight.value(m_order.first());
    const qint64 waited = nowMs - oldest.since;
    o.insert(QStringLiteral("waitedSec"), static_cast<int>(waited / 1000));
    const Group g = m_groups.value(oldest.step.group);
    o.insert(QStringLiteral("done"), g.completed);
    o.insert(QStringLiteral("total"), g.issued);

    // The wallet catching up is the likeliest reason a read is slow, and what the person can see.
    if (m_current > 0 && m_last < m_current) {
        o.insert(QStringLiteral("syncing"), true);
        o.insert(QStringLiteral("text"), QObject::tr("LEZ wallet syncing: block %1 of %2").arg(m_last).arg(m_current));
    } else if (waited >= kSlowMs) {
        o.insert(QStringLiteral("text"), QObject::tr("Waiting for %1 to answer (%2 s)").arg(oldest.step.waitsFor, seconds(waited)));
    } else if (g.issued > 1) {
        o.insert(QStringLiteral("text"), QObject::tr("Reading %1 (%2 of %3)…").arg(oldest.step.what).arg(g.completed).arg(g.issued));
    } else {
        o.insert(QStringLiteral("text"), QObject::tr("Reading %1…").arg(oldest.step.what));
    }
    return o;
}

}  // namespace zxmrread
