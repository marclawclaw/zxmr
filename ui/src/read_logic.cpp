#include "read_logic.h"

#include <QJsonDocument>
#include <QObject>
#include <QRegularExpression>

#include <algorithm>

namespace zxmrread {

namespace {

struct Answerer { const char *module; const char *name; const char *waitsOn; };
const Answerer kAnswerers[] = {
    {"zxmr_module", "the zXMR module", "it may be waiting on LEZ"},
    {"monero_attestation_module", "the attestation module", "it may be waiting on LEZ"},
    {"monero_node_module", "the Monero node module", "it may be waiting on your node"},
    {"lez_core", "the LEZ wallet", "it may be syncing"},
};

bool sameRead(const Read &a, const Read &b) { return a.module == b.module && a.method == b.method && a.argsJson == b.argsJson; }

QString seconds(qint64 ms) { return QString::number(ms / 1000); }

// `error` is the answer to `read` that said so (isNoAnswer).
QString unansweredText(const Step &s, const Read &read, const QString &error, qint64 waitedMs)
{
    // The module asked did answer, that another one did not: its words name that one.
    if (!error.startsWith(read.module + QLatin1Char('.') + read.method + QLatin1String(" did not answer (")))
        return QObject::tr("Could not read %1: %2. Trying again.").arg(s.what, error);
    // A module that is not there fails at once: no wait to speak of.
    const QString wait = waitedMs < 1000 ? QString() : QObject::tr(" in %1 s").arg(seconds(waitedMs));
    return QObject::tr("Could not read %1: %2 did not answer%3 (%4). Trying again.").arg(s.what, s.answerer, wait, s.waitsOn);
}

}  // namespace

Step describe(const QString &module, const QString &method)
{
    struct Row { const char *module; const char *method; const char *group; const char *what; };
    static const Row rows[] = {
        {"zxmr_module", "get_config", "config", "zXMR's settings"},
        {"zxmr_module", "state", "state", "the bridge program on LEZ"},
        {"zxmr_module", "records", "records", "the bridge's records on LEZ"},
        {"zxmr_module", "token", "markets", "markets"},
        {"zxmr_module", "private_holdings", "markets", "what your private accounts hold"},
        {"zxmr_module", "collateral", "collaterals", "collateral balances"},
        {"zxmr_module", "oracle_status", "oracle", "the price feeds on LEZ"},
        {"zxmr_module", "wallet_automation", "automation", "your reserve wallet's automation"},
        {"zxmr_module", "verification", "verification", "the programs on LEZ"},
        {"zxmr_module", "deploy_status", "deploy", "the programs deployed on LEZ"},
        {"zxmr_module", "forge_status", "forge", "what the test header costs"},
        {"zxmr_module", "spend_estimate", "fees", "LEZ's fees"},
        {"zxmr_module", "finalize_ready", "finalize", "the headers you can finalize"},
        {"zxmr_module", "headers_rows", "headers", "the headers"},
        {"zxmr_module", "headers_plan", "headers", "the headers"},
        {"zxmr_module", "headers_times", "headers", "the headers' times"},
        {"zxmr_module", "headers_answers", "headers", "what the headers answer"},
        {"zxmr_module", "curate_view", "curate", "the market's curation"},
        {"zxmr_module", "curate_meta", "curate", "the curation's setup"},
        {"zxmr_module", "operate_view", "operate", "your vaults and the markets' minimums"},
        {"zxmr_module", "use_view", "use", "the liquidated vaults you can redeem from"},
        {"zxmr_module", "send_plan", "send", "what the send would do"},
        {"zxmr_module", "sends", "sends", "what you sent"},
        {"zxmr_module", "overview", "overview", "the overview of every market"},
        {"zxmr_module", "role_accounts", "roles", "the account of each role"},
        {"zxmr_module", "account_change", "roles", "what changing an account does"},
        {"zxmr_module", "token_info", "token_info", "the token on LEZ"},
        {"monero_attestation_module", "get_config", "attestation_config", "the attestation's settings"},
        {"monero_attestation_module", "attestation", "attestation", "the attestation program on LEZ"},
        {"monero_attestation_module", "suspicious_headers", "suspicious", "the headers to check"},
        {"monero_attestation_module", "disputes", "disputes", "the disputes on LEZ"},
        {"monero_attestation_module", "awaiting", "awaiting", "the disputes that await you"},
        {"monero_attestation_module", "relayer", "relayer", "your stake on LEZ"},
        {"monero_attestation_module", "headers", "headers", "Monero's headers"},
        {"monero_node_module", "get_info", "node", "your Monero node"},
        {"monero_node_module", "get_node_config", "node", "your Monero node's settings"},
        {"lez_core", "list_accounts", "accounts", "the wallet's accounts"},
        {"lez_core", "get_balance", "balance", "your account"},
    };
    for (const Row &r : rows)
        if (module == QLatin1String(r.module) && method == QLatin1String(r.method))
            for (const Answerer &a : kAnswerers)
                if (module == QLatin1String(a.module))
                    return Step{QString::fromLatin1(r.group), QString::fromUtf8(r.what), QString::fromLatin1(a.name), QString::fromLatin1(a.waitsOn)};
    return {};
}

QString noAnswer(const QString &name, const QString &code, const QString &why)
{
    return QStringLiteral("%1 did not answer (%2%3)").arg(name, code, why.isEmpty() ? QString() : QStringLiteral(": ") + why);
}

bool isNoAnswer(const QString &error)
{
    static const QRegularExpression silent(QStringLiteral(
        "did not answer|timed out|: timeout\\b|no answer within|not answering|was lost|in flight for over|object_unavailable"));
    return silent.match(error).hasMatch();
}

bool isSetupState(const QString &error)
{
    static const QRegularExpression setup(QStringLiteral("^(?:attestation_)?(?:not_deployed|not_initialized|wallet_closed)(?:: |$)"));
    return setup.match(error).hasMatch() || error.contains(QLatin1String("Null wallet handle"), Qt::CaseInsensitive)
           || error.endsWith(QLatin1String("is not initialized"));
}

void Tracker::begin(const QString &callId, const Read &read, qint64 nowMs)
{
    const Step s = describe(read.module, read.method);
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
    m_flight.insert(callId, Flight{s, read, nowMs});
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
    const bool failed = !r.value(QStringLiteral("ok")).toBool(true) || r.contains(QStringLiteral("error"));
    const QString error = r.value(QStringLiteral("error")).toString();
    const auto known = std::find_if(m_unanswered.begin(), m_unanswered.end(), [&f](const Unanswered &u) { return sameRead(u.read, f.read); });
    if (failed && isNoAnswer(error)) {
        const Unanswered u{f.read, unansweredText(f.step, f.read, error, nowMs - f.since)};
        if (known == m_unanswered.end()) m_unanswered.append(u);
        else *known = u;
        return;
    }
    if (known != m_unanswered.end()) m_unanswered.erase(known);
    if (!failed || isSetupState(error) || !m_failed.isEmpty()) return;
    m_failed = QObject::tr("Could not read %1: %2").arg(f.step.what, error.isEmpty() ? QObject::tr("it failed") : error);
}

std::optional<int> Tracker::settled()
{
    if (m_again) {
        m_again = false;
        m_unanswered.removeIf([](const Unanswered &u) { return u.old; });
        m_retryMs = qMin(m_retryMs * 2, kRetryMostMs);
    }
    if (m_unanswered.isEmpty()) {
        m_retryMs = kRetryFirstMs;
        return std::nullopt;
    }
    return m_retryMs;
}

QStringList Tracker::readingAgain()
{
    m_again = true;
    QStringList reads;
    for (Unanswered &u : m_unanswered) {
        u.old = true;
        reads.append(u.read.module + QLatin1Char('.') + u.read.method);
    }
    reads.removeDuplicates();
    return reads;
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
    const QString unanswered = m_unanswered.isEmpty() ? QString() : m_unanswered.first().text;
    o.insert(QStringLiteral("unanswered"), unanswered);
    if (m_flight.isEmpty()) {
        const QString failed = unanswered.isEmpty() ? m_failed : unanswered;
        if (!failed.isEmpty()) {
            o.insert(QStringLiteral("state"), QStringLiteral("failed"));
            o.insert(QStringLiteral("text"), failed);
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
        o.insert(QStringLiteral("text"), QObject::tr("Waiting for %1 to answer (%2 s)").arg(oldest.step.answerer, seconds(waited)));
    } else if (g.issued > 1) {
        o.insert(QStringLiteral("text"), QObject::tr("Reading %1 (%2 of %3)…").arg(oldest.step.what).arg(g.completed).arg(g.issued));
    } else {
        o.insert(QStringLiteral("text"), QObject::tr("Reading %1…").arg(oldest.step.what));
    }
    return o;
}

}  // namespace zxmrread
