#include "payout_logic.h"

#include <QJsonDocument>
#include <QRegularExpression>

#include "pay_logic.h"

namespace zxmrpayout {

namespace {

QString keyOf(const Order &order) {
    return order.program + QLatin1Char('/') + QString::number(order.redemption);
}

}  // namespace

QString readOrder(const QString &json, Order *out) {
    const QJsonObject o = QJsonDocument::fromJson(json.toUtf8()).object();
    static const QRegularExpression hex64(QStringLiteral("^[0-9a-f]{64}$"));
    Order order;
    const double id = o.value(QStringLiteral("redemption")).toDouble(-1);
    if (id < 1 || id > 9007199254740991.0) return QStringLiteral("no redemption is named");
    order.redemption = static_cast<qulonglong>(id);
    order.program = o.value(QStringLiteral("program")).toString().toLower();
    if (!hex64.match(order.program).hasMatch()) return QStringLiteral("the zXMR program is not set");
    order.reserve = o.value(QStringLiteral("reserve")).toString();
    if (order.reserve.isEmpty()) return QStringLiteral("the vault's reserve address is not known");
    order.address = o.value(QStringLiteral("address")).toString();
    if (order.address.isEmpty()) return QStringLiteral("the redemption's address is not known");
    order.amount = o.value(QStringLiteral("amount")).toString();
    if (zxmrpay::xmrOf(order.amount).isEmpty()) return QStringLiteral("the redemption's amount is not known");
    order.network = o.value(QStringLiteral("network")).toString();
    if (order.network.isEmpty()) return QStringLiteral("the Monero network is not set");
    *out = order;
    return {};
}

Records readRecords(bool exists, const QByteArray &bytes) {
    if (!exists) return {};
    QJsonParseError error;
    const QJsonDocument doc = QJsonDocument::fromJson(bytes, &error);
    if (error.error != QJsonParseError::NoError || !doc.isObject()) return {false, {}};
    return {true, doc.object()};
}

QByteArray writeRecords(const QJsonObject &all) { return QJsonDocument(all).toJson(QJsonDocument::Compact); }

QJsonObject recordOf(const QJsonObject &all, const Order &order) { return all.value(keyOf(order)).toObject(); }

QJsonObject withAsked(QJsonObject all, const Order &order) {
    all.insert(keyOf(order), QJsonObject{{QStringLiteral("state"), QStringLiteral("asked")}, {QStringLiteral("txid"), QString()}});
    return all;
}

QJsonObject withPaid(QJsonObject all, const Order &order, const QString &txid, qint64 at) {
    all.insert(keyOf(order), QJsonObject{{QStringLiteral("state"), QStringLiteral("paid")}, {QStringLiteral("txid"), txid},
                                          {QStringLiteral("at"), at}});
    return all;
}

QJsonObject without(QJsonObject all, const Order &order) {
    all.remove(keyOf(order));
    return all;
}

QString payProblem(const Records &records, const Order &order) {
    if (!records.ok) return QStringLiteral("zXMR's record of the payments made cannot be read, so it cannot tell whether this one was made");
    const QJsonObject r = recordOf(records.all, order);
    if (r.isEmpty()) return {};
    if (r.value(QStringLiteral("state")).toString() == QStringLiteral("paid"))
        return QStringLiteral("it is already paid, in %1").arg(r.value(QStringLiteral("txid")).toString());
    return QStringLiteral("the wallet was already asked to pay it, and it may have gone out");
}

bool sameSend(const QJsonObject &status, const Order &order, bool sure) {
    const QJsonObject preview = status.value(QStringLiteral("preview")).toObject();
    if (preview.isEmpty()) return !sure;
    return preview.value(QStringLiteral("destination")).toString() == order.address
           && preview.value(QStringLiteral("amount")).toVariant().toString() == order.amount;
}

QJsonObject ofProgram(const QJsonObject &all, const QString &program) {
    QJsonObject out;
    const QString prefix = program.toLower() + QLatin1Char('/');
    for (auto it = all.begin(); it != all.end(); ++it)
        if (it.key().startsWith(prefix)) out.insert(it.key().mid(prefix.size()), it.value());
    return out;
}

}  // namespace zxmrpayout
