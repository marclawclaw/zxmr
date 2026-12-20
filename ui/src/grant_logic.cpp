#include "grant_logic.h"

#include <QDateTime>
#include <QJsonArray>
#include <QTimeZone>

namespace zxmrgrant {

namespace {

// A moment as the person reads it, in UTC and in English whatever the locale or the machine's time zone:
// "12 Jan 2027, 14:05 UTC".
QString whenText(qint64 secs)
{
    static const char *const months[] = {"Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"};
    const QDateTime t = QDateTime::fromSecsSinceEpoch(secs, QTimeZone::UTC);
    return QStringLiteral("%1 %2 %3, %4:%5 UTC")
        .arg(t.date().day())
        .arg(QLatin1String(months[t.date().month() - 1]))
        .arg(t.date().year())
        .arg(t.time().hour(), 2, 10, QLatin1Char('0'))
        .arg(t.time().minute(), 2, 10, QLatin1Char('0'));
}

struct Shown {
    bool shown = false;
    bool open = false;
    QString scope;
    // When the status says it ends (Unix seconds); not hasEnd: no end date.
    bool hasEnd = false;
    qint64 expiresAt = 0;
};

Shown grantOf(const QJsonObject &status, const QString &wallet)
{
    Shown out;
    for (const QJsonValue &v : status.value(QStringLiteral("grants")).toArray()) {
        const QJsonObject g = v.toObject();
        if (g.value(QStringLiteral("module")).toString() != module() || g.value(QStringLiteral("wallet")).toString() != wallet) continue;
        out.shown = true;
        out.open = g.value(QStringLiteral("open")).toBool();
        out.scope = g.value(QStringLiteral("scope")).toString();
        const QJsonValue end = g.value(QStringLiteral("expiresAt"));
        out.hasEnd = end.isDouble();
        out.expiresAt = out.hasEnd ? static_cast<qint64>(end.toDouble()) : 0;
        break;
    }
    return out;
}

// What the status says about access to `wallet` that is not in force: a grant the wallet app took away (`dropped`:
// it is tied to the wallet's address, so one made for another wallet under this name, or before grants carried an
// address, is gone and has to be given again), and a revoke it has not saved (`unsaved`: the access is still in
// force and comes back at the next start unless the save goes through). "" when it says nothing of it.
QString notInForce(const QJsonObject &status, const QString &wallet)
{
    QString out;
    for (const QJsonValue &v : status.value(QStringLiteral("dropped")).toArray()) {
        const QJsonObject d = v.toObject();
        if (d.value(QStringLiteral("module")).toString() != module() || d.value(QStringLiteral("wallet")).toString() != wallet) continue;
        const QString why = d.value(QStringLiteral("why")).toString();
        out += QStringLiteral(" The access your node had to %1 was taken away by the wallet app%2. Allow it again here: the wallet app asks you once more.")
                   .arg(wallet, why.isEmpty() ? QString() : QStringLiteral(": ") + why);
        break;
    }
    // Access that ended (`expired`, from a wallet app that lists it; the status of an older one has none).
    for (const QJsonValue &v : status.value(QStringLiteral("expired")).toArray()) {
        const QJsonObject e = v.toObject();
        if (e.value(QStringLiteral("module")).toString() != module() || e.value(QStringLiteral("wallet")).toString() != wallet) continue;
        out += QStringLiteral(" The access your node had to %1 ended on %2: it gives no access now. Renew it here: the wallet app asks you once more.")
                   .arg(wallet, whenText(static_cast<qint64>(e.value(QStringLiteral("expiresAt")).toDouble())));
        break;
    }
    for (const QJsonValue &v : status.value(QStringLiteral("unsaved")).toArray()) {
        const QJsonObject u = v.toObject();
        if (u.value(QStringLiteral("module")).toString() != module() || u.value(QStringLiteral("wallet")).toString() != wallet) continue;
        out += QStringLiteral(" A revoke of your node's access to %1 is not saved yet: the access is still in force and returns when the wallet app starts again, until the wallet app saves the revoke.").arg(wallet);
        break;
    }
    return out;
}

QJsonObject base(const QString &wallet, const QString &state, const QString &text)
{
    return QJsonObject{{QStringLiteral("wallet"), wallet},
                       {QStringLiteral("module"), module()},
                       {QStringLiteral("scope"), scope()},
                       {QStringLiteral("purpose"), purpose()},
                       {QStringLiteral("state"), state},
                       {QStringLiteral("error"), QString()},
                       {QStringLiteral("text"), text},
                       {QStringLiteral("checked"), false},
                       {QStringLiteral("canAsk"), state != QStringLiteral("asking")},
                       {QStringLiteral("fallback"), false},
                       {QStringLiteral("shown"), QJsonValue::Null}};
}

QJsonObject granted(const QString &wallet, const Shown &g, const QString &lead)
{
    QJsonObject o = base(wallet, QStringLiteral("granted"), QString());
    o.insert(QStringLiteral("checked"), true);
    o.insert(QStringLiteral("shown"),
             QJsonObject{{QStringLiteral("scope"), g.scope},
                         {QStringLiteral("open"), g.open},
                         {QStringLiteral("expiresAt"), g.hasEnd ? QJsonValue(static_cast<double>(g.expiresAt)) : QJsonValue()}});
    const QString what = g.scope == QStringLiteral("duties+payouts")
        ? QStringLiteral("to do the reserve's duties and to send the payouts it builds")
        : QStringLiteral("to do the reserve's duties (it sends no Monero)");
    // What the status shows, in its words: not what was asked.
    QString text = lead + QStringLiteral("Your node may use %1 %2, without your password. %1 is a hot wallet while this stands.").arg(wallet, what);
    // Until when, as the status shows it: the end the person chose in the wallet app, or none.
    text += g.hasEnd ? QStringLiteral(" It lasts until %1.").arg(whenText(g.expiresAt)) : QStringLiteral(" It has no end date.");
    if (g.scope != scope())
        text += QStringLiteral(" The wallet app shows the scope %1, not the %2 asked for.").arg(g.scope, scope());
    if (!g.open)
        text += QStringLiteral(" It acts only while the wallet is open: open %1 in the Monero wallet app.").arg(wallet);
    o.insert(QStringLiteral("text"), text);
    return o;
}

QString wordsOf(const QString &error)
{
    if (error == QStringLiteral("unavailable") || error == QStringLiteral("timeout"))
        return QStringLiteral("the Monero wallet app did not answer: is it installed and running?");
    if (error == QStringLiteral("not_declared"))
        return QStringLiteral("this Monero wallet app does not offer monero.wallet.automate (it needs the zxmr-intents-automate build)");
    return error.isEmpty() ? QStringLiteral("it gave no reason") : error;
}

}  // namespace

QString module() { return QStringLiteral("zxmr_module"); }
QString scope() { return QStringLiteral("duties"); }

QString purpose()
{
    return QStringLiteral(
        "zXMR's operator node signs the reserve message, key images and spend proofs of your vault; it sends no Monero.");
}

QJsonObject request(const QString &wallet)
{
    return QJsonObject{{QStringLiteral("wallet"), wallet},
                       {QStringLiteral("module"), module()},
                       {QStringLiteral("scope"), scope()},
                       {QStringLiteral("purpose"), purpose()}};
}

QJsonObject asking(const QString &wallet)
{
    return base(wallet, QStringLiteral("asking"),
                QStringLiteral("Waiting for you in the Monero wallet app: it shows what is asked, and you allow or decline there."));
}

bool statusUsable(const QJsonObject &status)
{
    return !status.isEmpty() && status.value(QStringLiteral("ok")).toBool(true);
}

QJsonObject outcome(const QString &wallet, bool ok, const QJsonObject &data, const QString &error, bool statusRead, const QJsonObject &status)
{
    const bool read = statusRead && statusUsable(status);
    const Shown g = read ? grantOf(status, wallet) : Shown();
    if (ok) {
        // The answer names the values granted: they must be what was asked, and the status must show them.
        const bool same = data.value(QStringLiteral("wallet")).toString() == wallet && data.value(QStringLiteral("module")).toString() == module();
        if (read && g.shown && same) return granted(wallet, g, QString());
        QJsonObject o = base(wallet, QStringLiteral("unconfirmed"), QString());
        o.insert(QStringLiteral("checked"), read);
        o.insert(QStringLiteral("canAsk"), read);
        o.insert(QStringLiteral("text"),
                 read ? QStringLiteral("The wallet app said access was allowed, but its status does not show your node's access to %1, so it is not counted.%2 Check again in a moment.").arg(wallet, notInForce(status, wallet))
                      : QStringLiteral("The wallet app said access was allowed, but its status could not be read, so it is not counted yet. Check again."));
        return o;
    }
    if (error == QStringLiteral("cancelled")) {
        QJsonObject o = base(wallet, QStringLiteral("declined"), QString());
        o.insert(QStringLiteral("checked"), read);
        // What is known: with the status read, what it shows; unread, only that you declined.
        o.insert(QStringLiteral("text"),
                 !read ? QStringLiteral("You declined this request. The wallet app's status could not be read, so whether your node already has access to %1 is not known. Check again.").arg(wallet)
                 : g.shown ? QStringLiteral("You declined this request. The access your node already had to %1 stays as it was.").arg(wallet)
                           : QStringLiteral("You declined. The wallet app's status shows no access for your node to %1, so it cannot sign for the reserve. Ask again whenever you want it.%2").arg(wallet, notInForce(status, wallet)));
        return o;
    }
    if (error == QStringLiteral("bad_request")) {
        QJsonObject o = base(wallet, QStringLiteral("refused"), QString());
        o.insert(QStringLiteral("error"), error);
        o.insert(QStringLiteral("checked"), read);
        o.insert(QStringLiteral("text"),
                 QStringLiteral("The wallet app refused the request (bad_request): it does not know %1, the wallet is not on a test network, or the request was not well formed. Nothing was granted.").arg(wallet));
        return o;
    }
    // failed, and anything else: a grant may have gone through, so the status decides.
    if (read && g.shown) return granted(wallet, g, QStringLiteral("The wallet app reported a failure (%1), but its status shows the access. ").arg(wordsOf(error)));
    QJsonObject o = base(wallet, QStringLiteral("failed"), QString());
    o.insert(QStringLiteral("error"), error);
    o.insert(QStringLiteral("checked"), read);
    o.insert(QStringLiteral("canAsk"), read);
    o.insert(QStringLiteral("fallback"), error == QStringLiteral("not_declared") || error == QStringLiteral("unavailable"));
    o.insert(QStringLiteral("text"),
             read ? QStringLiteral("The request failed: %1. The wallet app's status shows no access for your node, so nothing was granted.%2 You can ask again.").arg(wordsOf(error), notInForce(status, wallet))
                  : QStringLiteral("The request failed: %1. The wallet app's status could not be read, so whether access was granted is not known. Check before asking again.").arg(wordsOf(error)));
    return o;
}

QJsonObject checked(const QString &wallet, bool statusRead, const QJsonObject &status)
{
    const bool read = statusRead && statusUsable(status);
    if (!read) {
        QJsonObject o = base(wallet, QStringLiteral("failed"), QStringLiteral("The wallet app's status could not be read, so whether your node has access to %1 is not known. Check again.").arg(wallet));
        o.insert(QStringLiteral("canAsk"), false);
        return o;
    }
    const Shown g = grantOf(status, wallet);
    if (g.shown) return granted(wallet, g, QString());
    QJsonObject o = base(wallet, QStringLiteral("failed"), QStringLiteral("The wallet app's status shows no access for your node to %1: nothing was granted.%2 You can ask again.").arg(wallet, notInForce(status, wallet)));
    o.insert(QStringLiteral("checked"), true);
    return o;
}

QString walletOfReserve(const QJsonObject &reserves, const QString &address)
{
    if (address.isEmpty()) return QString();
    for (const QJsonValue &v : reserves.value(QStringLiteral("wallets")).toArray()) {
        const QJsonObject w = v.toObject();
        if (w.value(QStringLiteral("address")).toString() == address) return w.value(QStringLiteral("name")).toString();
    }
    return QString();
}

QJsonObject unknownWallet(const QString &address)
{
    const QString shortened = address.size() > 16 ? address.left(8) + QStringLiteral("…") + address.right(6) : address;
    QJsonObject o = base(QString(), QStringLiteral("unknown_wallet"),
                         QStringLiteral("zXMR cannot tell which Monero wallet holds the reserve %1: open it in the Monero wallet app, or select it under Open a vault.").arg(shortened));
    o.insert(QStringLiteral("fallback"), true);
    return o;
}

}  // namespace zxmrgrant
