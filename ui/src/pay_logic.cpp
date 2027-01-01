#include "pay_logic.h"

#include <QRegularExpression>
#include <QStringList>

namespace zxmrpay {

QString xmrOf(const QString &atomic) {
    static const QRegularExpression digits(QStringLiteral("^[0-9]{1,20}$"));
    if (!digits.match(atomic).hasMatch()) return {};
    QString a = atomic;
    while (a.size() > 1 && a.startsWith(QLatin1Char('0'))) a.remove(0, 1);
    if (a == QStringLiteral("0")) return {};
    a = a.rightJustified(13, QLatin1Char('0'));
    QString whole = a.left(a.size() - 12), frac = a.right(12);
    while (frac.endsWith(QLatin1Char('0'))) frac.chop(1);
    return frac.isEmpty() ? whole : whole + QLatin1Char('.') + frac;
}

QString txidOf(const QString &s) {
    static const QRegularExpression hex64(QStringLiteral("^[0-9a-fA-F]{64}$"));
    const QString t = s.trimmed();
    return hex64.match(t).hasMatch() ? t.toLower() : QString();
}

QString firstTxid(const QJsonValue &txids) {
    QStringList all;
    if (txids.isArray())
        for (const QJsonValue &v : txids.toArray()) all << v.toString();
    else
        all = txids.toString().split(QLatin1Char(','), Qt::SkipEmptyParts);
    for (const QString &t : all)
        if (!txidOf(t).isEmpty()) return txidOf(t);
    return {};
}

bool isTxKey(const QString &key) {
    static const QRegularExpression hex(QStringLiteral("^[0-9a-fA-F]+$"));
    return !key.isEmpty() && key.size() % 64 == 0 && hex.match(key).hasMatch();
}

WalletChoice chooseWallet(const QJsonObject &status, const QJsonObject &wallets, const QString &network,
                          const QString &preferred) {
    if (status.isEmpty() || status.value(QStringLiteral("ok")).toBool(true) == false)
        return {WalletChoice::Unavailable, {},
                status.value(QStringLiteral("error")).toString(QStringLiteral("phi_monero_wallet_backend did not answer"))};
    const QString state = status.value(QStringLiteral("state")).toString();
    const QString open = status.value(QStringLiteral("wallet")).toString();
    if (state == QStringLiteral("ready") || state == QStringLiteral("syncing")) {
        const QString on = status.value(QStringLiteral("network")).toString();
        if (!on.isEmpty() && on != network)
            return {WalletChoice::WrongNetwork, open,
                    QStringLiteral("the open wallet, %1, is on %2; this bridge is on %3").arg(open, on, network)};
        return {WalletChoice::Ready, open, {}};
    }
    // None open: the one on this network, if there is exactly one (or the one picked before).
    QStringList onNetwork;
    for (const QJsonValue &v : wallets.value(QStringLiteral("wallets")).toArray()) {
        const QJsonObject w = v.toObject();
        if (w.value(QStringLiteral("network")).toString() != network) continue;
        if (w.value(QStringLiteral("viewOnly")).toBool()) continue;
        onNetwork << w.value(QStringLiteral("name")).toString();
    }
    if (!preferred.isEmpty() && onNetwork.contains(preferred)) return {WalletChoice::Unlock, preferred, {}};
    if (onNetwork.size() == 1) return {WalletChoice::Unlock, onNetwork.first(), {}};
    return {WalletChoice::Manage, {},
            onNetwork.isEmpty() ? QStringLiteral("no %1 wallet that can spend in the Monero wallet app").arg(network)
                                : QStringLiteral("%1 %2 wallets to choose from").arg(onNetwork.size()).arg(network)};
}

ReviewOutcome afterReview(bool ok, const QJsonValue &txids, const QString &error, const QJsonObject &sendStatus) {
    if (ok) {
        const QString t = firstTxid(txids);
        if (!t.isEmpty()) return {ReviewOutcome::Sent, t, {}};
        // Answered ok but with no transaction id: it went out, as far as the wallet knows.
        return {ReviewOutcome::Uncertain, {}, QStringLiteral("the wallet answered without a transaction id")};
    }
    // `failed` is no proof nothing was sent: the send's own state says.
    const bool known = sendStatus.value(QStringLiteral("ok")).toBool();
    const QString state = sendStatus.value(QStringLiteral("state")).toString();
    const QString why = error.isEmpty() ? QStringLiteral("failed") : error;
    if (known && state == QStringLiteral("sent")) {
        const QString t = firstTxid(sendStatus.value(QStringLiteral("txids")));
        if (!t.isEmpty()) return {ReviewOutcome::Sent, t, {}};
        return {ReviewOutcome::Uncertain, {}, QStringLiteral("sent, but the wallet gives no transaction id")};
    }
    if (known && (state == QStringLiteral("preparing") || state == QStringLiteral("previewed"))) {
        ReviewOutcome o{ReviewOutcome::NotSent, {}, why};
        o.cancel = true;
        return o;
    }
    if (known && (state == QStringLiteral("cancelled") || state == QStringLiteral("failed"))) {
        const QString detail = sendStatus.value(QStringLiteral("error")).toString();
        return {ReviewOutcome::NotSent, {}, detail.isEmpty() ? why : why + QStringLiteral(": ") + detail};
    }
    // committing (it may be broadcasting now), unknown, or a send the backend no longer knows.
    return {ReviewOutcome::Uncertain, {},
            known ? QStringLiteral("the send is %1").arg(state.isEmpty() ? QStringLiteral("in an unknown state") : state)
                  : QStringLiteral("the wallet no longer knows the send")};
}

Depth depthOf(bool answered, const QJsonObject &reply, int needed) {
    if (!answered) return {false, -1, QStringLiteral("the attestation module did not answer")};
    if (!reply.value(QStringLiteral("ok")).toBool()) {
        const QString why = reply.value(QStringLiteral("error")).toString();
        // The module's words for a transaction still in the pool: what is being waited for, not a problem.
        return {false, -1, why.contains(QStringLiteral("not in a block yet")) ? QString() : why};
    }
    const QJsonObject evidence = reply.value(QStringLiteral("result")).toObject();
    if (!evidence.contains(QStringLiteral("attested"))) return {true, 0, {}};
    // null: the attestation does not place it, for the reason in attestedError. UnknownBlock is the one that
    // passes by itself: its block is not final there yet.
    const QString refused = evidence.value(QStringLiteral("attestedError")).toString();
    if (!refused.isEmpty() && !refused.contains(QStringLiteral("UnknownBlock"))) return {false, -1, refused};
    const int have = evidence.value(QStringLiteral("attested")).toObject().value(QStringLiteral("confirmations")).toInt(0);
    return {have > 0 && have >= needed, have, {}};
}

}  // namespace zxmrpay
