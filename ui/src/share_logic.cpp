#include "share_logic.h"

#include <QObject>

#include "effect_logic.h"

namespace zxmrshare {

namespace {

QJsonObject out(const QString &state, const QString &address, const QString &note, bool isError)
{
    return QJsonObject{{QStringLiteral("state"), state}, {QStringLiteral("address"), address},
                       {QStringLiteral("note"), note}, {QStringLiteral("isError"), isError}};
}

}  // namespace

QString intent() { return QStringLiteral("monero.addresses.share"); }

QString chain(const QString &network)
{
    if (network == QLatin1String("mainnet")) return QStringLiteral("monero:418015bb9ae982a1975da7d79277c270");
    if (network == QLatin1String("testnet")) return QStringLiteral("monero:48ca7cd3c8de5b6a4d53d2861fbdaedc");
    if (network == QLatin1String("stagenet")) return QStringLiteral("monero:76ee3cc98646292206cd3e86f74d88b4");
    if (network == QLatin1String("regtest")) return QStringLiteral("monero:regtest");
    return QString();
}

QJsonObject params(const QString &label, const QString &network)
{
    QString cut = label;
    while (cut.toUtf8().size() > 64) cut.chop(1);
    return QJsonObject{
        {QStringLiteral("purpose"), QStringLiteral("The Monero address your redeemed XMR is paid to.")},
        {QStringLiteral("effect"), QJsonObject{{QStringLiteral("schema"), QStringLiteral("monero.address.v1")},
                                               {QStringLiteral("chain"), chain(network)},
                                               {QStringLiteral("label"), cut},
                                               {QStringLiteral("reuse"), QStringLiteral("never")}}}};
}

QJsonObject answer(const QJsonObject &effect, const QString &network, bool ok, const QJsonObject &data, const QString &error)
{
    if (!ok) {
        if (error == QStringLiteral("cancelled"))
            return out(QStringLiteral("cancelled"), QString(), QObject::tr("Declined in the Monero wallet app."), false);
        return out(QStringLiteral("failed"), QString(),
                   QObject::tr("The Monero wallet app did not give an address (%1).").arg(error.isEmpty() ? QStringLiteral("failed") : error),
                   true);
    }
    const auto refuse = [](const QString &why) {
        return out(QStringLiteral("failed"), QString(), QObject::tr("The Monero wallet app's answer cannot be used: %1.").arg(why), true);
    };
    if (data.value(QStringLiteral("state")).toString() != QLatin1String("done")) return refuse(QObject::tr("it is not finished"));
    if (data.value(QStringLiteral("effect")).toString() != zxmreffect::digest(intent(), effect))
        return refuse(QObject::tr("it answers another request"));
    const QString prefix = effect.value(QStringLiteral("chain")).toString() + QLatin1Char(':');
    const QString ref = data.value(QStringLiteral("address")).toString();
    if (!ref.startsWith(prefix) || ref.size() == prefix.size())
        return refuse(QObject::tr("its address is not on the bridge's network (%1)").arg(network));
    if (!data.value(QStringLiteral("fresh")).toBool()) return refuse(QObject::tr("its address is not a new one"));
    return out(QStringLiteral("ok"), ref.mid(prefix.size()), QObject::tr("A new address from your Monero wallet."), false);
}

QJsonObject unknownNetwork()
{
    return out(QStringLiteral("failed"), QString(),
               QObject::tr("The bridge's Monero network is not known yet: try again, or paste an address."), true);
}

}  // namespace zxmrshare
