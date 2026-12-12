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

}  // namespace

const QList<Method> &allowed()
{
    using A = Arg;
    static const QList<Method> list{
        // zxmr_module (module/rust-lib/src/glue.rs).
        {kZxmr, QStringLiteral("get_config"), {}},
        {kZxmr, QStringLiteral("state"), {}},
        {kZxmr, QStringLiteral("records"), {}},
        {kZxmr, QStringLiteral("token"), {A::Count, A::Text}},
        {kZxmr, QStringLiteral("wallet_automation"), {}},
        {kZxmr, QStringLiteral("verification"), {}},
        {kZxmr, QStringLiteral("configure"), {A::Text}},
        {kZxmr, QStringLiteral("submit"), {A::Text}},
        {kZxmr, QStringLiteral("prove_deposit"), {A::Count, A::Text, A::Text, A::Text, A::Text}},
        // monero_attestation_module (logos-monero-attestation v0.3.x, module/rust-lib/src/glue.rs).
        {kAttestation, QStringLiteral("get_config"), {}},
        {kAttestation, QStringLiteral("attestation"), {A::Text}},
        {kAttestation, QStringLiteral("suspicious_headers"), {A::Text}},
        {kAttestation, QStringLiteral("disputes"), {}},
        {kAttestation, QStringLiteral("configure"), {A::Text}},
        {kAttestation, QStringLiteral("challenge"), {A::Text, A::Text}},
        // monero_node_module: the node a network's Monero reads go to (Settings).
        {kNode, QStringLiteral("get_node_config"), {A::Text}},
        {kNode, QStringLiteral("set_node_config"), {A::Text, A::Text}},
        {kNode, QStringLiteral("get_info"), {A::Text}},
    };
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
        } else {
            if (!args[i].isString()) {
                call.error = QStringLiteral("%1: argument %2 is not a string").arg(name).arg(i + 1);
                return call;
            }
            call.args << args[i].toString();
        }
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
