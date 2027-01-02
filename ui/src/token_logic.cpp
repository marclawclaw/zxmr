#include "token_logic.h"

#include <QJsonDocument>
#include <QObject>
#include <QStringList>

#include "select_logic.h"

namespace zxmrtoken {

namespace {

// zXMR counts piconero, as Monero does.
constexpr int kDecimals = 12;

QJsonObject shown(const Token &token, const QString &state, const QString &text)
{
    return QJsonObject{{QStringLiteral("definition"), token.definition}, {QStringLiteral("state"), state}, {QStringLiteral("text"), text}};
}

}  // namespace

QString intent() { return QStringLiteral("lez.tokens.watch"); }

QString readToken(const QString &json, Token *out)
{
    const QJsonObject o = QJsonDocument::fromJson(json.toUtf8()).object();
    const auto text = [&o](const QString &field) { return o.value(field).toString(); };
    *out = Token{text(QStringLiteral("symbol")), text(QStringLiteral("definition")), text(QStringLiteral("tokenProgram")), text(QStringLiteral("ataProgram"))};
    QStringList missing;
    if (out->symbol.isEmpty()) missing.append(QStringLiteral("symbol"));
    for (const QString &id : {QStringLiteral("definition"), QStringLiteral("tokenProgram"), QStringLiteral("ataProgram")})
        if (zxmrselect::address(text(id)).isEmpty()) missing.append(id);
    if (missing.isEmpty()) return {};
    return QObject::tr("zXMR could not read all of the token's details (%1), so it did not ask the LEZ App. Refresh, then try again.")
        .arg(missing.join(QStringLiteral(", ")));
}

QJsonObject params(const Token &token, const QString &network)
{
    return QJsonObject{
        {QStringLiteral("purpose"), QObject::tr("Show %1, Monero bridged to LEZ by zXMR, with your accounts' tokens.").arg(token.symbol).left(256)},
        {QStringLiteral("token"), QJsonObject{{QStringLiteral("schema"), QStringLiteral("lez.token.v1")},
                                              {QStringLiteral("chain"), zxmrselect::chain(network)},
                                              {QStringLiteral("definition"), token.definition},
                                              {QStringLiteral("program"), token.tokenProgram},
                                              {QStringLiteral("holdingProgram"), token.ataProgram},
                                              {QStringLiteral("symbol"), token.symbol},
                                              {QStringLiteral("decimals"), kDecimals}}}};
}

QJsonObject asking(const Token &token)
{
    return shown(token, QStringLiteral("asking"), QObject::tr("Approve it in the LEZ App."));
}

QJsonObject failed(const Token &token, const QString &why)
{
    return shown(token, QStringLiteral("failed"), why);
}

QJsonObject answered(const Token &token, const QString &network, bool ok, const QJsonObject &data, const QString &error)
{
    if (ok && data.value(QStringLiteral("state")).toString() == QLatin1String("done"))
        return shown(token, QStringLiteral("listed"), QObject::tr("The LEZ App lists %1, under each account that holds it.").arg(token.symbol));
    if (ok) return failed(token, QObject::tr("The LEZ App's answer does not say that it lists %1. Look for it there, or try again.").arg(token.symbol));
    if (zxmrselect::noProvider(ok, error))
        return shown(token, QStringLiteral("no_app"),
                     QObject::tr("The LEZ App is missing or too old to be asked. To add %1 to a wallet by hand, use its ids under Technical details.").arg(token.symbol));
    if (error == QLatin1String("cancelled"))
        return shown(token, QStringLiteral("cancelled"), QObject::tr("Cancelled: the LEZ App was not told to show %1.").arg(token.symbol));
    if (error == QLatin1String("timeout")) return failed(token, QObject::tr("The LEZ App did not answer in time. Try again."));
    if (error == QLatin1String("bad_request"))
        return failed(token, QObject::tr("The LEZ App did not understand the request (bad_request): its version may not fit this zXMR."));
    return failed(token, QObject::tr("The LEZ App could not list %1 (%2): it may be on another network than %3, or find no such token there.")
                             .arg(token.symbol, error.isEmpty() ? QStringLiteral("failed") : error, zxmrselect::chain(network)));
}

}  // namespace zxmrtoken
