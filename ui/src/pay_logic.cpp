#include "pay_logic.h"

#include "time_logic.h"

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

QJsonObject payWallets(const QJsonObject &reserves, const QString &reserve, bool openOnDuty, const QString &last)
{
    const QString open = reserves.value(QStringLiteral("open")).toString();
    QJsonArray out;
    for (const QJsonValue &v : reserves.value(QStringLiteral("wallets")).toArray()) {
        const QJsonObject w = v.toObject();
        const QString name = w.value(QStringLiteral("name")).toString();
        const bool isOpen = w.value(QStringLiteral("open")).toBool();
        QString opening;
        if (!isOpen && !open.isEmpty())
            opening = openOnDuty ? QStringLiteral("Opening %1 closes %2; the vault's duties wait until you reopen it.").arg(name, open)
                                 : QStringLiteral("Opening %1 closes %2.").arg(name, open);
        const bool own = !reserve.isEmpty() && w.value(QStringLiteral("address")).toString() == reserve;
        out.append(QJsonObject{
            {QStringLiteral("name"), name},
            {QStringLiteral("label"), w.value(QStringLiteral("label"))},
            {QStringLiteral("open"), isOpen},
            {QStringLiteral("last"), !last.isEmpty() && name == last},
            {QStringLiteral("reason"), own ? QStringLiteral("This is the vault's reserve: paying from it to itself does nothing.") : QString()},
            {QStringLiteral("opening"), opening},
            {QStringLiteral("closes"), isOpen ? QString() : open},
        });
    }
    return {{QStringLiteral("state"), reserves.value(QStringLiteral("state"))},
            {QStringLiteral("error"), reserves.value(QStringLiteral("error"))},
            {QStringLiteral("wallets"), out}};
}

WalletChoice chooseWallet(const QJsonObject &wallets, const QString &wallet)
{
    if (wallets.value(QStringLiteral("state")).toString() != QStringLiteral("ok"))
        return {WalletChoice::Refused, QStringLiteral("the Monero wallet did not answer (%1): is the Monero wallet app installed?")
                                           .arg(wallets.value(QStringLiteral("error")).toString())};
    for (const QJsonValue &v : wallets.value(QStringLiteral("wallets")).toArray()) {
        const QJsonObject w = v.toObject();
        if (wallet.isEmpty() || w.value(QStringLiteral("name")).toString() != wallet) continue;
        const QString reason = w.value(QStringLiteral("reason")).toString();
        if (!reason.isEmpty()) return {WalletChoice::Refused, reason};
        if (w.value(QStringLiteral("open")).toBool()) return {WalletChoice::Ready, {}};
        return {w.value(QStringLiteral("closes")).toString().isEmpty() ? WalletChoice::Unlock : WalletChoice::Switch, {}};
    }
    return {WalletChoice::Refused, wallet.isEmpty() ? QStringLiteral("no wallet was chosen")
                                                    : QStringLiteral("the Monero wallet app no longer has %1").arg(wallet)};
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

QString walletProblem(const QString &error)
{
    if (error == QStringLiteral("timeout")) return QStringLiteral("nobody answered it in the Monero wallet app in time");
    if (error == QStringLiteral("unavailable")) return QStringLiteral("the Monero wallet app could not be reached: is it installed?");
    // intents_module passes none of the wallet's reasons on.
    if (error == QStringLiteral("failed"))
        return QStringLiteral("the Monero wallet app refused it: if it still shows an earlier payment or request, press Done or answer it there first");
    return error;
}

Payment paymentOf(bool answered, const QJsonObject &reply)
{
    Payment p;
    if (!answered) {
        p.error = QStringLiteral("the attestation module did not answer");
        return p;
    }
    if (!reply.value(QStringLiteral("ok")).toBool()) {
        const QString why = reply.value(QStringLiteral("error")).toString();
        // The module's words for a transaction still in the pool: what is being waited for, not a problem.
        if (!why.contains(QStringLiteral("not in a block yet")))
            p.error = why.isEmpty() ? QStringLiteral("the payment could not be read") : why;
        return p;
    }
    const QJsonObject evidence = reply.value(QStringLiteral("result")).toObject();
    p.inBlock = true;
    p.height = evidence.value(QStringLiteral("height")).toInteger();
    p.monero = evidence.value(QStringLiteral("confirmations")).toInt();
    // With no attestation configured the module says nothing of `attested`: the proof itself finds out.
    p.counted = evidence.contains(QStringLiteral("attested"))
                    ? evidence.value(QStringLiteral("attested")).toObject().value(QStringLiteral("confirmations")).toInt()
                    : p.monero;
    // UnknownBlock passes by itself: the payment's block is not final on LEZ yet.
    const QString refused = evidence.value(QStringLiteral("attestedError")).toString();
    if (!refused.isEmpty() && !refused.contains(QStringLiteral("UnknownBlock"))) p.error = refused;
    return p;
}

Heights heightsOf(const Payment &p, int needed, const QJsonObject &attestation)
{
    constexpr int most = 32;
    const QJsonValue tip = attestation.value(QStringLiteral("result")).toObject().value(QStringLiteral("chain")).toObject()
                               .value(QStringLiteral("tip"));
    const qint64 from = tip.isDouble() ? tip.toInteger() + 1 : p.height + p.counted;
    return {from, qMin(p.height + needed - 1, from + most - 1)};
}

namespace {

QString minutes(qint64 ms)
{
    const qint64 m = qMax<qint64>(1, (ms + 59999) / 60000);
    if (m < 60) return QStringLiteral("%1 min").arg(m);
    return m % 60 == 0 ? QStringLiteral("%1 h").arg(m / 60) : QStringLiteral("%1 h %2 min").arg(m / 60).arg(m % 60);
}

}  // namespace

Progress progressOf(const Payment &p, int needed, const QString &network, const QJsonObject &attestation,
                    const QJsonObject &headers, qint64 now)
{
    Progress out;
    if (!p.inBlock) {
        out.monero = QStringLiteral("Waiting for a Monero block");
        out.counted = QStringLiteral("0 of %1").arg(needed);
    } else {
        out.monero = QStringLiteral("Block %1 · %2 %3").arg(p.height).arg(p.monero)
                         .arg(p.monero == 1 ? QStringLiteral("confirmation") : QStringLiteral("confirmations"));
        out.ready = p.counted > 0 && p.counted >= needed;
        out.counted = out.ready ? QStringLiteral("%1 of %1 · ready to prove").arg(needed)
                                : QStringLiteral("%1 of %2").arg(p.counted).arg(needed);
    }

    const QJsonObject root = attestation.value(QStringLiteral("result")).toObject();
    const QJsonObject config = root.value(QStringLiteral("config")).toObject();
    const double second = config.value(QStringLiteral("second")).toDouble(1000);
    const auto ms = [second](const QJsonValue &units) { return static_cast<qint64>(units.toDouble() * 1000 / second); };
    const qint64 window = ms(config.value(QStringLiteral("pow")).toObject().value(QStringLiteral("FraudProof"))
                                 .toObject().value(QStringLiteral("challenge_window")));
    out.hint = window > 0 ? QStringLiteral("zXMR counts a block once it's attested on LEZ, about %1 after it's mined. "
                                           "Your Monero wallet's own count, out of 10, is for spending.").arg(minutes(window))
                          : QStringLiteral("zXMR counts a block once it's attested on LEZ. "
                                           "Your Monero wallet's own count, out of 10, is for spending.");
    if (out.ready || !p.inBlock || root.isEmpty() || !headers.value(QStringLiteral("ok")).toBool()) return out;

    // The heights still to count: a pushed one is final once its window ends and a relayer finalizes it; the first that
    // nobody pushed waits for a relayer, or for Monero to mine it.
    constexpr qint64 quietMs = 5 * 60000;
    const qint64 last = p.height + needed - 1, mined = p.height + p.monero - 1;
    // The tip was pushed a window before it became final.
    qint64 readyAt = now, missing = 0;
    qint64 pushed = ms(root.value(QStringLiteral("stalls")).toObject().value(QStringLiteral("advanced_at"))) - window;
    bool overdue = false;
    const QJsonArray heights = headers.value(QStringLiteral("result")).toArray();
    qint64 read = heights.isEmpty() ? p.height + p.counted - 1 : 0;
    for (const QJsonValue &v : heights) {
        const QJsonObject h = v.toObject();
        read = h.value(QStringLiteral("height")).toInteger();
        if (h.value(QStringLiteral("block")).isObject()) continue;
        qint64 ends = 0, claimed = 0;
        const QJsonArray claims = h.value(QStringLiteral("claims")).toArray();
        for (const QJsonValue &c : claims) {
            const qint64 at = ms(c.toObject().value(QStringLiteral("claimedAt")));
            const qint64 e = ms(c.toObject().value(QStringLiteral("windowEndsAt")));
            pushed = qMax(pushed, at);
            if (e > 0 && (ends == 0 || e < ends)) { ends = e; claimed = at; }
        }
        if (claims.isEmpty()) {
            if (missing == 0) missing = read;
        } else if (ends == 0) {
            out.counted += QStringLiteral(" · waiting for a dispute over a header to end");
            return out;
        } else {
            readyAt = qMax(readyAt, ends);
            // `windowEndsAt` is never in the past: when it was pushed says that its window is long over.
            overdue = overdue || now - claimed > window + quietMs;
        }
    }
    if (missing == 0 && read < last) missing = read + 1;
    if (overdue) {
        out.counted += QStringLiteral(" · waiting for a relayer to confirm the blocks pushed");
        return out;
    }
    if (missing > 0) {
        // One block may have just been mined; more left unpushed for this long mean nobody is pushing.
        if (mined - missing >= 1 && now - pushed > quietMs) {
            out.counted += QStringLiteral(" · waiting for headers: no relayer has pushed Monero blocks since %1")
                               .arg(zxmrtime::moment(pushed / 1000));
            return out;
        }
        // docs/timing.md: Monero's target, and the minute the regtest devnet mines at.
        const qint64 block = network == QStringLiteral("regtest") ? 60000 : 120000;
        readyAt = qMax(readyAt, now + qMax<qint64>(0, last - mined) * block + window);
    }
    out.counted += readyAt > now ? QStringLiteral(" · ready in about %1").arg(minutes(readyAt - now))
                                 : QStringLiteral(" · ready in a moment");
    return out;
}

}  // namespace zxmrpay
