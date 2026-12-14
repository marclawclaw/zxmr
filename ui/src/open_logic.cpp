#include "open_logic.h"

#include <QObject>

namespace zxmropen {

QString appName() { return QStringLiteral("lez_wallet_ui"); }

QString intent() { return QStringLiteral("basecamp.apps.launch"); }

QJsonObject params() { return QJsonObject{{QStringLiteral("app"), appName()}}; }

QJsonObject asking()
{
    return QJsonObject{{QStringLiteral("state"), QStringLiteral("asking")}, {QStringLiteral("error"), QString()}};
}

QJsonObject answered(bool ok, const QString &code)
{
    QString error;
    if (!ok) {
        const QString tail = QObject::tr("Open LEZ Wallet in the sidebar.");
        if (code == QLatin1String("not_declared"))
            error = QObject::tr("This version of zXMR may not open other apps. %1").arg(tail);
        else if (code == QLatin1String("unavailable"))
            error = QObject::tr("Basecamp is not answering requests to open apps. %1").arg(tail);
        else if (code == QLatin1String("timeout"))
            error = QObject::tr("Basecamp did not answer in time. %1").arg(tail);
        else if (code == QLatin1String("cancelled"))
            error = QObject::tr("Opening the LEZ Wallet app was cancelled. %1").arg(tail);
        else
            error = QObject::tr("Basecamp did not open the LEZ Wallet app (%1). %2").arg(code.isEmpty() ? QStringLiteral("failed") : code, tail);
    }
    return QJsonObject{{QStringLiteral("state"), ok ? QStringLiteral("ok") : QStringLiteral("failed")},
                       {QStringLiteral("error"), error}};
}

bool walletOpen(const QVariantList &accounts) { return !accounts.isEmpty(); }

}  // namespace zxmropen
