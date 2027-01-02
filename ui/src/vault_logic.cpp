#include "vault_logic.h"

#include <QJsonArray>
#include <QJsonDocument>
#include <QRegularExpression>

namespace zxmrvault {

namespace {

bool wholeCount(const QJsonValue &v, qulonglong *out)
{
    if (!v.isDouble()) return false;
    const double d = v.toDouble();
    if (d < 0 || d > 9007199254740992.0 || d != static_cast<double>(static_cast<qulonglong>(d))) return false;
    *out = static_cast<qulonglong>(d);
    return true;
}

bool wholeBps(const QJsonValue &v, int *out)
{
    qulonglong n = 0;
    if (!wholeCount(v, &n) || n > 10000) return false;
    *out = static_cast<int>(n);
    return true;
}

}  // namespace

QString readOrder(const QString &json, Order *out)
{
    const QJsonObject o = QJsonDocument::fromJson(json.toUtf8()).object();
    Order r;
    if (!wholeCount(o.value(QStringLiteral("market")), &r.market)) return QStringLiteral("the market is not a number");
    qulonglong index = 0;
    if (!wholeCount(o.value(QStringLiteral("index")), &index) || index > 65535)
        return QStringLiteral("the collateral is not a listed one");
    r.index = index;
    r.reserve = o.value(QStringLiteral("reserve")).toString();
    // A standard address is 95 characters: an integrated one (106) or a short one is not a reserve.
    if (r.reserve.size() != 95) return QStringLiteral("the reserve is not a standard Monero address");
    r.collateral = o.value(QStringLiteral("collateral")).toString();
    static const QRegularExpression digits(QStringLiteral("^[0-9]{1,38}$"));
    if (!digits.match(r.collateral).hasMatch()) return QStringLiteral("the collateral is not a whole number of units");
    while (r.collateral.size() > 1 && r.collateral.startsWith(QLatin1Char('0'))) r.collateral.remove(0, 1);
    if (r.collateral == QStringLiteral("0")) return QStringLiteral("the collateral is nothing");
    if (!wholeBps(o.value(QStringLiteral("bondBps")), &r.bondBps)) return QStringLiteral("the bond is not a share of a deposit");
    if (!wholeBps(o.value(QStringLiteral("feeBps")), &r.feeBps)) return QStringLiteral("the fee is not a share of a deposit");
    r.network = o.value(QStringLiteral("network")).toString();
    r.wallet = o.value(QStringLiteral("wallet")).toString();
    if (r.network.isEmpty()) return QStringLiteral("the bridge's network is not known");
    if (r.wallet.isEmpty()) return QStringLiteral("no reserve wallet is chosen");
    *out = r;
    return {};
}

QString termsJson(const Order &order)
{
    return QString::fromUtf8(QJsonDocument(QJsonObject{{QStringLiteral("bond_bps"), order.bondBps},
                                                       {QStringLiteral("operator_fee_bps"), order.feeBps}})
                                 .toJson(QJsonDocument::Compact));
}

namespace {

bool isOpen(const QJsonObject &status)
{
    const QString s = status.value(QStringLiteral("state")).toString();
    return s == QStringLiteral("ready") || s == QStringLiteral("syncing");
}

}  // namespace

QJsonObject reserveWallets(const QJsonObject &status, const QJsonObject &wallets, const QJsonObject &receiveInfo,
                           const QString &network)
{
    if (wallets.isEmpty() || wallets.value(QStringLiteral("ok")).toBool(true) == false)
        return {{QStringLiteral("state"), QStringLiteral("failed")},
                {QStringLiteral("error"), wallets.value(QStringLiteral("error"))
                                              .toString(QStringLiteral("phi_monero_wallet_backend did not answer"))},
                {QStringLiteral("open"), QString()},
                {QStringLiteral("wallets"), QJsonArray()}};
    const QString open = isOpen(status) ? status.value(QStringLiteral("wallet")).toString() : QString();
    QJsonArray out;
    for (const QJsonValue &v : wallets.value(QStringLiteral("wallets")).toArray()) {
        const QJsonObject w = v.toObject();
        if (w.value(QStringLiteral("network")).toString() != network) continue;
        if (w.value(QStringLiteral("viewOnly")).toBool()) continue;
        const QString name = w.value(QStringLiteral("name")).toString();
        out.append(QJsonObject{{QStringLiteral("name"), name},
                               {QStringLiteral("label"), w.value(QStringLiteral("label")).toString()},
                               {QStringLiteral("address"), primaryAddress(wallets, status, receiveInfo, name)},
                               {QStringLiteral("open"), !open.isEmpty() && name == open}});
    }
    return {{QStringLiteral("state"), QStringLiteral("ok")},
            {QStringLiteral("error"), QString()},
            {QStringLiteral("open"), open},
            {QStringLiteral("wallets"), out}};
}

QJsonObject reserveBalance(const QJsonObject &status, const QJsonObject &balances, const QString &wallet)
{
    auto out = [&wallet](const QString &state, const QString &error = QString(), const QString &bal = QString(),
                         const QString &unlocked = QString()) {
        return QJsonObject{{QStringLiteral("state"), state}, {QStringLiteral("wallet"), wallet},
                           {QStringLiteral("balanceXmr"), bal}, {QStringLiteral("unlockedXmr"), unlocked},
                           {QStringLiteral("error"), error}};
    };
    if (!isOpen(status) || status.value(QStringLiteral("wallet")).toString() != wallet)
        return out(QStringLiteral("closed"), QStringLiteral("%1 is not open in the Monero wallet app").arg(wallet));
    if (balances.value(QStringLiteral("busy")).toBool())
        return out(QStringLiteral("busy"), QStringLiteral("the wallet is building or sending a transaction"));
    if (!balances.value(QStringLiteral("ok")).toBool())
        return out(QStringLiteral("failed"), balances.value(QStringLiteral("error")).toString(QStringLiteral("phi_monero_wallet_backend did not answer")));
    return out(QStringLiteral("ok"), QString(), balances.value(QStringLiteral("balanceXmr")).toString(),
               balances.value(QStringLiteral("unlockedXmr")).toString());
}

QJsonObject reservePick(bool ok, const QJsonObject &data, const QString &error, const QString &network)
{
    auto out = [](const QString &state, const QString &wallet = QString(), const QString &address = QString(),
                  const QString &on = QString(), const QString &why = QString()) {
        return QJsonObject{{QStringLiteral("state"), state}, {QStringLiteral("wallet"), wallet},
                           {QStringLiteral("address"), address}, {QStringLiteral("network"), on},
                           {QStringLiteral("error"), why}};
    };
    if (!ok)
        return out(error == QStringLiteral("cancelled") ? QStringLiteral("cancelled") : QStringLiteral("failed"),
                   QString(), QString(), QString(), error);
    const QString wallet = data.value(QStringLiteral("wallet")).toString();
    const QString address = data.value(QStringLiteral("address")).toString();
    const QString on = data.value(QStringLiteral("network")).toString();
    const QString failed = QStringLiteral("failed");
    if (wallet.isEmpty() || address.isEmpty())
        return out(failed, QString(), QString(), on, QStringLiteral("the Monero wallet app named no wallet or address"));
    if (!on.isEmpty() && on != network)
        return out(failed, wallet, QString(), on,
                   QStringLiteral("%1 is on %2; this bridge is on %3").arg(wallet, on, network));
    // An answer that does not say its index cannot be told from a subaddress's.
    if (data.value(QStringLiteral("addressIndex")).toInt(-1) != 0)
        return out(failed, wallet, QString(), on,
                   QStringLiteral("That was a subaddress. The reserve is the wallet's primary address: choose it again "
                                  "and take the primary address (address 0)."));
    return out(QStringLiteral("ok"), wallet, address, on);
}

QString openProblem(const QJsonObject &status, const QString &wallet, const QString &network)
{
    if (status.isEmpty() || status.value(QStringLiteral("ok")).toBool(true) == false)
        return status.value(QStringLiteral("error")).toString(QStringLiteral("phi_monero_wallet_backend did not answer"));
    if (!isOpen(status)) return QStringLiteral("the wallet did not open");
    const QString open = status.value(QStringLiteral("wallet")).toString();
    if (open != wallet) return QStringLiteral("the open wallet is %1, not %2").arg(open, wallet);
    const QString on = status.value(QStringLiteral("network")).toString();
    if (!on.isEmpty() && on != network) return QStringLiteral("%1 is on %2; this bridge is on %3").arg(wallet, on, network);
    return {};
}

QString primaryAddress(const QJsonObject &wallets, const QJsonObject &status, const QJsonObject &receiveInfo,
                       const QString &wallet)
{
    for (const QJsonValue &v : wallets.value(QStringLiteral("wallets")).toArray()) {
        const QJsonObject w = v.toObject();
        if (w.value(QStringLiteral("name")).toString() != wallet) continue;
        const QString a = w.value(QStringLiteral("address")).toString();
        if (!a.isEmpty()) return a;
    }
    // Not in the registry: the open wallet's own, as receive_info gives it.
    if (isOpen(status) && status.value(QStringLiteral("wallet")).toString() == wallet
        && receiveInfo.value(QStringLiteral("ok")).toBool(false))
        return receiveInfo.value(QStringLiteral("address")).toString();
    return {};
}

GrantCheck grantOn(const QJsonObject &automation, const QString &module, const QString &wallet)
{
    if (automation.isEmpty() || automation.value(QStringLiteral("ok")).toBool(true) == false)
        return {GrantCheck::Unavailable,
                automation.value(QStringLiteral("error")).toString(
                    QStringLiteral("phi_monero_wallet_backend offers no automation (it needs marclawclaw's fork, branch automation)"))};
    bool granted = false;
    for (const QJsonValue &v : automation.value(QStringLiteral("grants")).toArray()) {
        const QJsonObject g = v.toObject();
        if (g.value(QStringLiteral("module")).toString() != module || g.value(QStringLiteral("wallet")).toString() != wallet)
            continue;
        granted = true;
        if (g.value(QStringLiteral("open")).toBool()) return {GrantCheck::Open, {}};
    }
    if (granted)
        return {GrantCheck::NotOpen, QStringLiteral("%1's grant on %2 is not in force: open %2 in the Monero wallet app").arg(module, wallet)};
    return {GrantCheck::None, QStringLiteral("%1 has no automation grant on %2: grant it in the Monero wallet app (that makes %2 hot)")
                                  .arg(module, wallet)};
}

QJsonObject decodeReply(const QString &value)
{
    QJsonObject r = QJsonDocument::fromJson(value.toUtf8()).object();
    if (r.isEmpty()) r = QJsonDocument::fromJson(QJsonDocument::fromJson("[" + value.toUtf8() + "]").array().at(0).toString().toUtf8()).object();
    return r;
}

Registered afterRegister(bool answered, const QJsonObject &reply)
{
    if (!answered) return {false, QStringLiteral("zxmr_module did not answer"), false, true, {}};
    if (!reply.value(QStringLiteral("ok")).toBool()) {
        const QString e = reply.value(QStringLiteral("error")).toString();
        return {false, e.isEmpty() ? QStringLiteral("not registered") : e, reply.value(QStringLiteral("sending")).toBool(),
                reply.value(QStringLiteral("unsure")).toBool(), reply.value(QStringLiteral("refusal")).toObject()};
    }
    return {true, {}, true, false, {}};
}

}  // namespace zxmrvault
